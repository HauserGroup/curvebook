//! Sheet duplication and family/pipeline cloning commands (`sheet.duplicate`, `sheet.duplicateFamily`, `sheet.clonePipeline`).

use std::collections::{BTreeMap, BTreeSet, HashSet};

use curvebook_doc::{
    CloneDataSheetOptions, DataSheet, ErrorCode, GraphAnnotation, GraphSheet, LayoutItem, ProjectDocument, ResultSheet, ResultStatus, SheetId,
    SheetSection, SubcolumnMode, extract_template_hooks, validate_project_cells, validate_sheet_cells, validate_title,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::create_delete::{next_unique_id_with_reserved, next_unique_sheet_id_hyphen, projected_cloned_sheet_cells};
use crate::cmd::Ctx;
use crate::cmd::helpers::{bad_input, link_data_sheet_to_info, parse_sheet_id, parse_subcolumn_mode, sheet_id_exists};
use crate::cmd::project::recalculate_dirty_with_links_and_warnings;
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
    let mut cloned_ds = src_ds.clone_structure(new_data_id.clone(), &clone_opts)?;

    let mut id_map: BTreeMap<SheetId, SheetId> = BTreeMap::new();
    id_map.insert(root_data_id.clone(), new_data_id.clone());

    let src_info = src_ds.info_sheet_id.as_ref().and_then(|iid| ext_doc_opt.unwrap_or(doc).info_sheet(iid).cloned());
    let new_info_id = clone_paired_info(doc, src_info.as_ref(), &mut cloned_ds, &mut reserved, id_prefix, req.prefix.is_some())?;
    if let (Some(old_info), Some(new_info)) = (&src_ds.info_sheet_id, &new_info_id) {
        id_map.insert(old_info.clone(), new_info.clone());
    }
    doc.add_data_sheet(cloned_ds)?;

    let title_naming = TitleNaming::Suffix(req.suffix_label);
    let result_ids = if req.clone_analyses {
        if let Some(ext_doc) = ext_doc_opt {
            clone_downstream_results_from_slice(doc, &ext_doc.result_sheets, &mut id_map, &mut reserved, id_prefix, req.clear_results, title_naming)?
        } else {
            clone_downstream_results(doc, &mut id_map, &mut reserved, id_prefix, req.clear_results, title_naming)?
        }
    } else {
        Vec::new()
    };
    if let Some(ref info_id) = new_info_id
        && let Some(cloned_info) = doc.info_sheet_mut(info_id)
    {
        curvebook_doc::remap_inline_hook_tokens(&mut cloned_info.notes_markdown, &id_map);
        for note in &mut cloned_info.floating_notes {
            curvebook_doc::remap_inline_hook_tokens(&mut note.body_markdown, &id_map);
        }
    }
    let graph_ids = if req.clone_graphs {
        if let Some(ext_doc) = ext_doc_opt {
            clone_downstream_graphs_from_slice(doc, &ext_doc.graph_sheets, &mut id_map, &mut reserved, id_prefix, title_naming)?
        } else {
            clone_downstream_graphs(doc, &mut id_map, &mut reserved, id_prefix, title_naming)?
        }
    } else {
        Vec::new()
    };
    let layout_ids = if req.clone_layouts {
        if let Some(ext_doc) = ext_doc_opt {
            clone_downstream_layouts_from_slice(doc, &ext_doc.layout_sheets, &id_map, &mut reserved, id_prefix, title_naming)?
        } else {
            clone_downstream_layouts(doc, &id_map, &mut reserved, id_prefix, title_naming)?
        }
    } else {
        Vec::new()
    };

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
    if let Some((recalc, link_warnings)) = recalc_result {
        recalc.attach_to_outcome(&mut outcome, link_warnings);
    }
    Ok(outcome)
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
    let src_info_id = &src_info.id;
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
    let info_remap = BTreeMap::from([(src_info_id.clone(), new_info_id.clone())]);
    curvebook_doc::remap_inline_hook_tokens(&mut cloned_info.notes_markdown, &info_remap);
    for note in &mut cloned_info.floating_notes {
        curvebook_doc::remap_inline_hook_tokens(&mut note.body_markdown, &info_remap);
    }
    doc.add_info_sheet(cloned_info)?;
    cloned_ds.info_sheet_id = Some(new_info_id.clone());
    Ok(Some(new_info_id))
}

pub(super) fn clone_downstream_results(
    doc: &mut ProjectDocument,
    id_map: &mut BTreeMap<SheetId, SheetId>,
    reserved: &mut HashSet<String>,
    id_prefix: &str,
    clear_results: bool,
    title_naming: TitleNaming<'_>,
) -> Result<Vec<String>, EngineError> {
    let orig_len = doc.result_sheets.len();
    let mut created = Vec::new();
    loop {
        let mut progress = false;
        for idx in 0..orig_len {
            let matches_family = doc.result_sheets.get(idx).is_some_and(|rs| {
                !rs.is_imported() && !id_map.contains_key(&rs.id) && rs.analysis.source_sheet_id.as_ref().is_some_and(|src| id_map.contains_key(src))
            });
            if !matches_family {
                continue;
            }
            let new_res_id = next_unique_id_with_reserved(doc, &format!("{id_prefix}-res"), reserved)?;
            reserved.insert(new_res_id.as_str().to_owned());
            let Some(rs) = doc.result_sheets.get(idx).cloned() else {
                continue;
            };
            let orig_id = rs.id.clone();
            let new_rs = remap_result_sheet(rs, new_res_id.clone(), id_map, clear_results, title_naming)?;
            id_map.insert(orig_id, new_res_id.clone());
            created.push(new_res_id.as_str().to_owned());
            doc.add_result_sheet(new_rs)?;
            progress = true;
        }
        if !progress {
            break;
        }
    }
    for created_id_str in &created {
        let created_id = SheetId::new(created_id_str.as_str());
        if let Some(rs) = doc.result_sheets.iter_mut().find(|r| r.id == created_id) {
            curvebook_doc::remap_analysis_kind_references(&mut rs.analysis.kind, id_map);
            for note in &mut rs.floating_notes {
                curvebook_doc::remap_inline_hook_tokens(&mut note.body_markdown, id_map);
            }
            if let Some(analyzable) = &mut rs.analyzable_data {
                remap_analyzable_data_references(analyzable, id_map);
            }
        }
    }
    Ok(created)
}

pub(super) fn clone_downstream_results_from_slice(
    doc: &mut ProjectDocument,
    source_results: &[ResultSheet],
    id_map: &mut BTreeMap<SheetId, SheetId>,
    reserved: &mut HashSet<String>,
    id_prefix: &str,
    clear_results: bool,
    title_naming: TitleNaming<'_>,
) -> Result<Vec<String>, EngineError> {
    let mut created = Vec::new();
    loop {
        let mut progress = false;
        for rs in source_results {
            if rs.is_imported() || id_map.contains_key(&rs.id) || !rs.analysis.source_sheet_id.as_ref().is_some_and(|src| id_map.contains_key(src)) {
                continue;
            }
            let new_res_id = next_unique_id_with_reserved(doc, &format!("{id_prefix}-res"), reserved)?;
            reserved.insert(new_res_id.as_str().to_owned());
            let new_rs = remap_result_sheet(rs.clone(), new_res_id.clone(), id_map, clear_results, title_naming)?;
            id_map.insert(rs.id.clone(), new_res_id.clone());
            created.push(new_res_id.as_str().to_owned());
            doc.add_result_sheet(new_rs)?;
            progress = true;
        }
        if !progress {
            break;
        }
    }
    for created_id_str in &created {
        let created_id = SheetId::new(created_id_str.as_str());
        if let Some(rs) = doc.result_sheets.iter_mut().find(|r| r.id == created_id) {
            curvebook_doc::remap_analysis_kind_references(&mut rs.analysis.kind, id_map);
            for note in &mut rs.floating_notes {
                curvebook_doc::remap_inline_hook_tokens(&mut note.body_markdown, id_map);
            }
            if let Some(analyzable) = &mut rs.analyzable_data {
                remap_analyzable_data_references(analyzable, id_map);
            }
        }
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
    let orig_len = doc.graph_sheets.len();
    let mut created = Vec::new();
    for idx in 0..orig_len {
        let matches_family = doc.graph_sheets.get(idx).is_some_and(|gs| graph_references_family(gs, id_map));
        if !matches_family {
            continue;
        }
        let new_graph_id = next_unique_id_with_reserved(doc, &format!("{id_prefix}-graph"), reserved)?;
        reserved.insert(new_graph_id.as_str().to_owned());
        let Some(mut cloned) = doc.graph_sheets.get(idx).cloned() else {
            continue;
        };
        let orig_id = cloned.id.clone();
        let orig_title = cloned.title.clone();
        cloned.id = new_graph_id.clone();
        cloned.origin = None;
        cloned.title = title_naming.format_title(&orig_title)?;
        curvebook_doc::remap_graph_spec_references(&mut cloned.spec, id_map);
        for note in &mut cloned.floating_notes {
            curvebook_doc::remap_inline_hook_tokens(&mut note.body_markdown, id_map);
        }
        id_map.insert(orig_id, new_graph_id.clone());
        doc.add_graph_sheet(cloned)?;
        created.push(new_graph_id.as_str().to_owned());
    }
    Ok(created)
}

pub(super) fn clone_downstream_graphs_from_slice(
    doc: &mut ProjectDocument,
    source_graphs: &[GraphSheet],
    id_map: &mut BTreeMap<SheetId, SheetId>,
    reserved: &mut HashSet<String>,
    id_prefix: &str,
    title_naming: TitleNaming<'_>,
) -> Result<Vec<String>, EngineError> {
    let mut created = Vec::new();
    for gs in source_graphs {
        if !graph_references_family(gs, id_map) {
            continue;
        }
        let new_graph_id = next_unique_id_with_reserved(doc, &format!("{id_prefix}-graph"), reserved)?;
        reserved.insert(new_graph_id.as_str().to_owned());
        let mut cloned = gs.clone();
        cloned.id = new_graph_id.clone();
        cloned.origin = None;
        cloned.title = title_naming.format_title(&gs.title)?;
        curvebook_doc::remap_graph_spec_references(&mut cloned.spec, id_map);
        for note in &mut cloned.floating_notes {
            curvebook_doc::remap_inline_hook_tokens(&mut note.body_markdown, id_map);
        }
        id_map.insert(gs.id.clone(), new_graph_id.clone());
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
    clone_downstream_layouts_from_slice(doc, &original_layouts, id_map, reserved, id_prefix, title_naming)
}

pub(super) fn clone_downstream_layouts_from_slice(
    doc: &mut ProjectDocument,
    source_layouts: &[curvebook_doc::LayoutSheet],
    id_map: &BTreeMap<SheetId, SheetId>,
    reserved: &mut HashSet<String>,
    id_prefix: &str,
    title_naming: TitleNaming<'_>,
) -> Result<Vec<String>, EngineError> {
    let mut created = Vec::new();
    for ls in source_layouts {
        let references_items = ls.spec.items.iter().any(|item| match item {
            LayoutItem::LiveGraph { graph_sheet_id, .. } => id_map.contains_key(graph_sheet_id),
            LayoutItem::LiveTable { source_sheet_id, .. } => id_map.contains_key(source_sheet_id),
            LayoutItem::TextCallout { .. } | LayoutItem::EmbeddedImage { .. } => false,
        });
        let references_hooks = ls.spec.inline_hooks().iter().any(|hook| hook.upstream_sheet_id().is_some_and(|id| id_map.contains_key(id)));
        if !references_items && !references_hooks {
            continue;
        }
        let new_layout_id = next_unique_id_with_reserved(doc, &format!("{id_prefix}-layout"), reserved)?;
        reserved.insert(new_layout_id.as_str().to_owned());
        let mut cloned = ls.clone();
        cloned.id = new_layout_id.clone();
        cloned.origin = None;
        cloned.title = title_naming.format_title(&ls.title)?;
        curvebook_doc::remap_layout_spec_references(&mut cloned.spec, id_map);
        for note in &mut cloned.floating_notes {
            curvebook_doc::remap_inline_hook_tokens(&mut note.body_markdown, id_map);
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
    let (keep_x, clear_y) = match parsed.clear_data {
        Some(clear_all) => (!clear_all, clear_all),
        None => (parsed.keep_x_values.unwrap_or(true), parsed.clear_y_values.unwrap_or(true)),
    };
    let external_donor = match parsed.donor_path.as_deref() {
        Some(donor_path) => Some(ctx.session.path_policy.open_donor_document_via_policy(donor_path)?),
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
    let override_subcolumn_mode = match parsed.override_subcolumn_mode.as_ref() {
        Some(v) if !v.is_null() => Some(parse_subcolumn_mode(Some(v), parsed.override_replicates.unwrap_or(1), source_kind)?),
        _ => None,
    };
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
        override_replicates: parsed.override_replicates,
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
