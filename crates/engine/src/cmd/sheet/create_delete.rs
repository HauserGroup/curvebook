//! Sheet creation, renaming, and deletion commands (`sheet.createData`, `sheet.rename`, `sheet.delete`).

use std::collections::{HashMap, HashSet};

use curvebook_doc::{
    AnalysisKind, ColumnDesignHint, ColumnTable, ContingencyTable, DataSheet, DocError, ErrorCode, GraphAnnotation, GraphSheet, GroupedTable,
    HookSource, InfoSheet, LayoutItem, LayoutSheet, MultipleVariablesTable, NestedTable, PartsOfWholeTable, ProjectDocument, ResultSheet, SheetId,
    SheetSection, SubcolumnMode, SurvivalTable, TableArchetype, TableKind, XyTable, validate_cell_grid, validate_data_sets, validate_project_cells,
    validate_rows, validate_sheet_cells, validate_subcolumns, validate_title,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::create_validate::{parse_column_design_hint, parse_x_mode, validate_column_design_submode_compat, validate_create_data_params};

use crate::cmd::Ctx;
use crate::cmd::helpers::{
    bad_input, bad_input_ptr, ensure_sheet_not_frozen, link_data_sheet_to_info, parse_sheet_id, parse_subcolumn_mode, parse_table_kind,
    parse_variable_role, require_data_sheet_mut, sheet_id_exists, sync_info_linked_data_sheets,
};
use crate::cmd::project::recalculate_dirty_with_links_and_warnings;
use crate::{CommandOutcome, EngineError};

pub(super) fn next_unique_id_with_reserved(doc: &ProjectDocument, base: &str, reserved: &HashSet<String>) -> Result<SheetId, EngineError> {
    let sanitized: String =
        base.trim().chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c.to_ascii_lowercase() } else { '-' }).collect();
    let clean_base = sanitized.trim_matches('-');
    let prefix = if clean_base.is_empty() { "sheet" } else { clean_base };
    let truncated = if prefix.len() > 40 { prefix.get(..40).unwrap_or(prefix) } else { prefix };

    for n in 1..10_000_usize {
        let candidate_str = format!("{truncated}-{n}");
        if reserved.contains(&candidate_str) {
            continue;
        }
        let Ok(candidate) = SheetId::try_new(candidate_str) else {
            continue;
        };
        if !sheet_id_exists(doc, &candidate) {
            return Ok(candidate);
        }
    }
    Err(EngineError::with_code(ErrorCode::ResourceLimit, "unable to allocate unique sheet identifier"))
}

pub(super) fn next_unique_sheet_id_hyphen(doc: &ProjectDocument, prefix: &str) -> Result<SheetId, EngineError> {
    next_unique_id_with_reserved(doc, prefix, &HashSet::new())
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum VariableInitInput {
    Name(String),
    Object { title: Option<String>, role: Option<String> },
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateDataParams {
    /// Optional explicit DataSheet ID (auto-generated if omitted).
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet_id: Option<String>,
    /// Optional human-readable table title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Table archetype (`xy`, `column`, `grouped`, `contingency`, `survival`, `parts_of_whole`, `multiple_variables`, `nested`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// Initial row count.
    #[schemars(range(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<usize>,
    /// Initial column / data-set count.
    #[schemars(range(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cols: Option<usize>,
    /// Raw replicate subcolumns (or biological units for nested).
    #[schemars(range(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replicates: Option<usize>,
    /// Replicate subcolumn mode string or structured SubcolumnMode object.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subcolumn_mode: Option<Value>,
    /// Optional X-column mode string or structured XColumnMode object.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x_mode: Option<Value>,
    /// Optional X-axis column title for XY tables.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x_title: Option<String>,
    /// Column table design hint (`unpaired`, `paired`, `precomputed`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub design_hint: Option<Value>,
    /// Row factor title for Grouped/Contingency tables.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row_factor_title: Option<String>,
    /// Column factor title for Grouped/Contingency tables.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub column_factor_title: Option<String>,
    /// Elapsed time title for Survival tables.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_title: Option<String>,
    /// Numeric status code denoting Event rows on Survival tables.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event_code: Option<i64>,
    /// Numeric status code denoting Censored rows on Survival tables.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub censored_code: Option<i64>,
    /// Variable definitions for MultipleVariables tables.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variables: Option<Vec<VariableInitInput>>,
    /// Auto-create both linked InfoSheet and uninitialized GraphSheet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_family: Option<bool>,
    /// Auto-create or attach paired InfoSheet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_info: Option<bool>,
    /// Auto-create uninitialized GraphSheet for this table.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_graph: Option<bool>,
    /// Optional explicit InfoSheet ID to link or create.
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub info_sheet_id: Option<String>,
    /// Optional explicit GraphSheet ID to create.
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub graph_sheet_id: Option<String>,
}

pub(super) fn validate_sheet_and_project_budget(
    existing_cells: usize,
    rows: usize,
    cols: usize,
    subcolumns: usize,
    extra_cols_per_row: usize,
) -> Result<(), EngineError> {
    validate_rows(rows)?;
    validate_data_sets(cols)?;
    let sheet_cells = validate_cell_grid(rows, cols, subcolumns, extra_cols_per_row)?;
    validate_project_cells(existing_cells, sheet_cells)?;
    Ok(())
}

pub(super) fn projected_cloned_sheet_cells(arch: &TableArchetype, override_subcolumns: Option<usize>) -> Result<usize, DocError> {
    if let Some(n) = override_subcolumns {
        validate_subcolumns(n)?;
        return match arch {
            TableArchetype::Xy(t) => {
                let rows = t.x_cells.len().max(t.data_sets.first().map_or(0, |d| d.cells.len()));
                validate_cell_grid(rows, t.data_sets.len(), n, t.x_mode.subcolumn_count())
            }
            TableArchetype::Column(t) => {
                let rows = t.data_sets.first().map_or(0, |d| d.cells.len());
                validate_cell_grid(rows, t.data_sets.len(), n, 0)
            }
            TableArchetype::Grouped(t) => {
                let rows = t.data_sets.first().map_or(0, |d| d.cells.len());
                validate_cell_grid(rows, t.data_sets.len(), n, 0)
            }
            TableArchetype::Nested(t) => {
                let rows = t.groups.first().map_or(0, |g| g.cells.len());
                validate_cell_grid(rows, t.groups.len(), n, 0)
            }
            _ => {
                let cells = arch.allocated_cell_slots();
                validate_sheet_cells(cells)?;
                Ok(cells)
            }
        };
    }
    let cells = arch.allocated_cell_slots();
    validate_sheet_cells(cells)?;
    Ok(cells)
}

fn validate_create_subcolumn_mode(kind: TableKind, mode: SubcolumnMode) -> Result<(), EngineError> {
    mode.validate()?;
    if !kind.allows_subcolumn_mode(mode) {
        return Err(DocError::IncompatibleSubcolumnMode { archetype: kind, mode }.into());
    }
    Ok(())
}

fn build_archetype_from_params(parsed: &CreateDataParams, existing_cells: usize) -> Result<TableArchetype, EngineError> {
    let kind = parse_table_kind(parsed.kind.as_deref().unwrap_or("xy"))?;
    validate_create_data_params(parsed, kind)?;
    let default_rows = match kind {
        TableKind::Contingency => 2,
        TableKind::PartsOfWhole => 6,
        _ => 12,
    };
    let rows = parsed.rows.unwrap_or(default_rows);
    let default_cols = match kind {
        TableKind::PartsOfWhole => 1,
        TableKind::MultipleVariables => parsed.variables.as_ref().map_or(2, |v| v.len().max(1)),
        _ => 2,
    };
    let cols = parsed.cols.unwrap_or(default_cols);
    let has_explicit_submode = parsed.subcolumn_mode.as_ref().is_some_and(|v| !v.is_null());
    let replicates = parsed.replicates.or((kind == TableKind::Nested && !has_explicit_submode).then_some(3));

    match kind {
        TableKind::Xy => {
            let submode = parse_subcolumn_mode(parsed.subcolumn_mode.as_ref(), replicates, Some(TableKind::Xy))?;
            validate_create_subcolumn_mode(TableKind::Xy, submode)?;
            let x_mode = parse_x_mode(parsed.x_mode.as_ref())?;
            validate_sheet_and_project_budget(existing_cells, rows, cols, submode.subcolumn_count(), x_mode.subcolumn_count())?;
            let mut xy = XyTable::new_with_x_mode(x_mode, submode, cols, rows)?;
            if let Some(ref xt) = parsed.x_title {
                validate_title(xt)?;
                xy.x_title = xt.clone();
            }
            Ok(TableArchetype::Xy(xy))
        }
        TableKind::Column => {
            let has_explicit_design = parsed.design_hint.as_ref().is_some_and(|v| !v.is_null());
            let mut design = parse_column_design_hint(parsed.design_hint.as_ref())?;
            let submode = if has_explicit_submode || replicates.is_some_and(|n| n != 1) {
                parse_subcolumn_mode(parsed.subcolumn_mode.as_ref(), replicates, Some(TableKind::Column))?
            } else {
                match design {
                    ColumnDesignHint::PrecomputedError => SubcolumnMode::MeanSdN,
                    ColumnDesignHint::UnpairedReplicates | ColumnDesignHint::PairedRepeatedMeasures => SubcolumnMode::Single,
                }
            };
            validate_create_subcolumn_mode(TableKind::Column, submode)?;
            validate_column_design_submode_compat(has_explicit_design, has_explicit_submode, &mut design, submode)?;
            validate_sheet_and_project_budget(existing_cells, rows, cols, submode.subcolumn_count(), 0)?;
            let col = ColumnTable::new_with_subcolumns(design, submode, cols, rows)?;
            Ok(TableArchetype::Column(col))
        }
        TableKind::Grouped => {
            let submode = parse_subcolumn_mode(parsed.subcolumn_mode.as_ref(), replicates, Some(TableKind::Grouped))?;
            validate_create_subcolumn_mode(TableKind::Grouped, submode)?;
            validate_sheet_and_project_budget(existing_cells, rows, cols, submode.subcolumn_count(), 0)?;
            let mut grp = GroupedTable::new(submode, cols, rows)?;
            if let Some(ref rf) = parsed.row_factor_title {
                validate_title(rf)?;
                grp.row_factor_title = rf.clone();
            }
            if let Some(ref cf) = parsed.column_factor_title {
                validate_title(cf)?;
                grp.column_factor_title = cf.clone();
            }
            Ok(TableArchetype::Grouped(grp))
        }
        TableKind::Contingency => {
            let submode = parse_subcolumn_mode(parsed.subcolumn_mode.as_ref(), replicates, Some(TableKind::Contingency))?;
            validate_create_subcolumn_mode(TableKind::Contingency, submode)?;
            validate_sheet_and_project_budget(existing_cells, rows, cols, 1, 0)?;
            let mut cont = ContingencyTable::new(cols, rows)?;
            if let Some(ref rf) = parsed.row_factor_title {
                validate_title(rf)?;
                cont.row_factor_title = rf.clone();
            }
            if let Some(ref cf) = parsed.column_factor_title {
                validate_title(cf)?;
                cont.column_factor_title = cf.clone();
            }
            Ok(TableArchetype::Contingency(cont))
        }
        TableKind::Survival => {
            let submode = parse_subcolumn_mode(parsed.subcolumn_mode.as_ref(), replicates, Some(TableKind::Survival))?;
            validate_create_subcolumn_mode(TableKind::Survival, submode)?;
            validate_sheet_and_project_budget(existing_cells, rows, cols, 1, 1)?;
            let mut surv = SurvivalTable::new(cols, rows)?;
            if let Some(ref tt) = parsed.time_title {
                validate_title(tt)?;
                surv.time_title = tt.clone();
            }
            if let Some(ev) = parsed.event_code {
                surv.event_code = ev;
            }
            if let Some(cen) = parsed.censored_code {
                surv.censored_code = cen;
            }
            if surv.event_code == surv.censored_code {
                return Err(bad_input_ptr(
                    "/censored_code",
                    format!("Survival `event_code` ({}) and `censored_code` ({}) must be distinct", surv.event_code, surv.censored_code),
                )
                .with_remediation("Supply distinct integer codes for `event_code` and `censored_code` (for example `1` and `0`)."));
            }
            Ok(TableArchetype::Survival(surv))
        }
        TableKind::PartsOfWhole => {
            let submode = parse_subcolumn_mode(parsed.subcolumn_mode.as_ref(), replicates, Some(TableKind::PartsOfWhole))?;
            validate_create_subcolumn_mode(TableKind::PartsOfWhole, submode)?;
            validate_sheet_and_project_budget(existing_cells, rows, cols, 1, 0)?;
            Ok(TableArchetype::PartsOfWhole(PartsOfWholeTable::new(cols, rows)?))
        }
        TableKind::MultipleVariables => {
            let submode = parse_subcolumn_mode(parsed.subcolumn_mode.as_ref(), replicates, Some(TableKind::MultipleVariables))?;
            validate_create_subcolumn_mode(TableKind::MultipleVariables, submode)?;
            build_multivariate_archetype(cols, rows, parsed.variables.as_deref(), existing_cells)
        }
        TableKind::Nested => {
            let submode = parse_subcolumn_mode(parsed.subcolumn_mode.as_ref(), replicates, Some(TableKind::Nested))?;
            validate_create_subcolumn_mode(TableKind::Nested, submode)?;
            let nested_replicates = submode.subcolumn_count();
            validate_subcolumns(nested_replicates)?;
            validate_sheet_and_project_budget(existing_cells, rows, cols, nested_replicates, 0)?;
            Ok(TableArchetype::Nested(NestedTable::new(cols, nested_replicates, rows)?))
        }
    }
}

fn build_multivariate_archetype(
    cols: usize,
    rows: usize,
    vars: Option<&[VariableInitInput]>,
    existing_cells: usize,
) -> Result<TableArchetype, EngineError> {
    let count = vars.map_or(cols, |v| cols.max(v.len()));
    validate_sheet_and_project_budget(existing_cells, rows, count, 1, 0)?;
    let mut mv = MultipleVariablesTable::new(count, rows)?;
    if let Some(items) = vars {
        for (idx, item) in items.iter().enumerate() {
            if let Some(slot) = mv.variables.get_mut(idx) {
                match item {
                    VariableInitInput::Name(name) => {
                        validate_title(name)?;
                        slot.title = name.clone();
                    }
                    VariableInitInput::Object { title, role } => {
                        if let Some(t) = title {
                            validate_title(t)?;
                            slot.title = t.clone();
                        }
                        if let Some(r) = role {
                            slot.lock_role(parse_variable_role(r)?);
                        }
                    }
                }
            }
        }
    }
    Ok(TableArchetype::MultipleVariables(mv))
}

pub(super) fn provision_paired_info_sheet(
    doc: &mut ProjectDocument,
    reserved: &mut HashSet<String>,
    explicit_id: Option<&str>,
    data_id: &SheetId,
    data_title: &str,
) -> Result<(SheetId, Option<InfoSheet>), EngineError> {
    if let Some(raw) = explicit_id {
        let iid = parse_sheet_id(raw)?;
        if reserved.contains(iid.as_str()) {
            return Err(EngineError::with_code(ErrorCode::AlreadyExists, format!("info_sheet_id `{}` conflicts with new sheet ID", iid.as_str())));
        }
        if doc.info_sheet(&iid).is_some() {
            return Ok((iid, None));
        }
        if sheet_id_exists(doc, &iid) {
            return Err(EngineError::with_code(ErrorCode::AlreadyExists, format!("sheet id `{}` already exists in another section", iid.as_str())));
        }
        let info_title = crate::cmd::helpers::clip_safe_title(&format!("{data_title} Info"));
        validate_title(&info_title)?;
        let info = InfoSheet::new_preseeded(iid.clone(), info_title)?;
        reserved.insert(iid.as_str().to_owned());
        return Ok((iid, Some(info)));
    }
    let iid = next_unique_id_with_reserved(doc, &format!("info-{}", data_id.as_str()), reserved)?;
    let info_title = crate::cmd::helpers::clip_safe_title(&format!("{data_title} Info"));
    validate_title(&info_title)?;
    let info = InfoSheet::new_preseeded(iid.clone(), info_title)?;
    reserved.insert(iid.as_str().to_owned());
    Ok((iid, Some(info)))
}

pub(crate) fn exec_sheet_create_data(ctx: &mut Ctx<'_>, parsed: CreateDataParams) -> Result<CommandOutcome, EngineError> {
    let id = match parsed.sheet_id.as_deref() {
        Some(raw) => {
            let sid = parse_sheet_id(raw)?;
            if sheet_id_exists(&ctx.session.doc, &sid) {
                return Err(EngineError::with_code(ErrorCode::AlreadyExists, format!("sheet `{}` already exists", sid.as_str()))
                    .with_remediation("Choose a distinct `sheet_id` or omit it to auto-generate."));
            }
            sid
        }
        None => next_unique_sheet_id_hyphen(&ctx.session.doc, "data")?,
    };

    let default_title = format!("Data {}", ctx.session.doc.data_sheets.len() + 1);
    let title = parsed.title.as_deref().unwrap_or(&default_title).to_owned();
    let existing_cells = ctx.session.doc.total_allocated_cells()?;
    let archetype = build_archetype_from_params(&parsed, existing_cells)?;
    let mut sheet = DataSheet::new(id.clone(), title.clone(), archetype)?;

    let mut reserved = HashSet::new();
    reserved.insert(id.as_str().to_owned());

    let auto_family = parsed.auto_family.unwrap_or(false);
    let auto_info = parsed.auto_info.unwrap_or(auto_family || parsed.info_sheet_id.is_some());
    let auto_graph = parsed.auto_graph.unwrap_or(auto_family || parsed.graph_sheet_id.is_some());

    let mut new_info: Option<InfoSheet> = None;
    let attached_info_id = if auto_info {
        let (iid, info_opt) = provision_paired_info_sheet(&mut ctx.session.doc, &mut reserved, parsed.info_sheet_id.as_deref(), &id, &title)?;
        sheet.info_sheet_id = Some(iid.clone());
        new_info = info_opt;
        Some(iid)
    } else {
        None
    };

    let new_graph = if auto_graph {
        let gid = match parsed.graph_sheet_id.as_deref() {
            Some(raw) => {
                let g = parse_sheet_id(raw)?;
                if reserved.contains(g.as_str()) || sheet_id_exists(&ctx.session.doc, &g) {
                    return Err(EngineError::with_code(ErrorCode::AlreadyExists, format!("graph sheet `{}` already exists", g.as_str())));
                }
                g
            }
            None => next_unique_id_with_reserved(&ctx.session.doc, &format!("graph-{}", id.as_str()), &reserved)?,
        };
        reserved.insert(gid.as_str().to_owned());
        Some(GraphSheet::new_uninitialized_for_data(gid, &sheet)?)
    } else {
        None
    };

    let kind_label = format!("{:?}", sheet.kind());
    if let Some(info) = new_info {
        ctx.session.doc.add_info_sheet(info)?;
    }
    ctx.session.doc.add_data_sheet(sheet)?;
    if let Some(ref iid) = attached_info_id {
        link_data_sheet_to_info(&mut ctx.session.doc, iid, &id);
    }
    let created_graph_id = if let Some(graph) = new_graph {
        let gid = graph.id.clone();
        ctx.session.doc.add_graph_sheet(graph)?;
        Some(gid)
    } else {
        None
    };
    ctx.session.doc.select_in_navigator(&id)?;

    Ok(CommandOutcome::mutated(
        "sheet.createData",
        "created data table sheet",
        json!({
            "sheet_id": id.as_str(),
            "title": title,
            "kind": kind_label,
            "info_sheet_id": attached_info_id.as_ref().map(SheetId::as_str),
            "graph_sheet_id": created_graph_id.as_ref().map(SheetId::as_str),
        }),
    ))
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RenameSheetParams {
    /// ID of sheet to rename.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// New title for the sheet.
    #[schemars(length(min = 1))]
    pub title: String,
}

fn rewrite_embedded_source_title(current: &str, old_source: &str, new_source: &str) -> Option<String> {
    if current == old_source {
        return Some(new_source.to_owned());
    }
    for sep in [" of ", ": "] {
        if let Some(prefix) = current.strip_suffix(old_source).and_then(|head| head.strip_suffix(sep)) {
            return Some(format!("{prefix}{sep}{new_source}"));
        }
    }
    for sep in [" - ", " — ", ": "] {
        if let Some(suffix) = current.strip_prefix(old_source).and_then(|tail| tail.strip_prefix(sep)) {
            return Some(format!("{new_source}{sep}{suffix}"));
        }
    }
    None
}

fn propagate_auto_titles_on_rename(doc: &mut ProjectDocument, root_id: &SheetId, old_title: &str, new_title: &str) -> Vec<String> {
    if old_title == new_title {
        return Vec::new();
    }
    let mut cascaded_ids: Vec<String> = Vec::new();
    let mut visited: HashSet<SheetId> = HashSet::new();
    visited.insert(root_id.clone());
    let mut queue: Vec<(SheetId, String, String)> = vec![(root_id.clone(), old_title.to_owned(), new_title.to_owned())];

    while let Some((src_id, cur_old, cur_new)) = queue.pop() {
        for gs in &mut doc.graph_sheets {
            if gs.spec.primary_source_sheet_id != src_id || gs.spec.custom_title {
                continue;
            }
            let mut changed = false;
            if let Some(next_title) = rewrite_embedded_source_title(&gs.title, &cur_old, &cur_new)
                && validate_title(&next_title).is_ok()
                && next_title != gs.title
            {
                gs.title = next_title;
                changed = true;
            }
            if let Some(next_spec_title) = rewrite_embedded_source_title(&gs.spec.title, &cur_old, &cur_new)
                && validate_title(&next_spec_title).is_ok()
                && next_spec_title != gs.spec.title
            {
                gs.spec.title = next_spec_title;
                changed = true;
            }
            if changed {
                cascaded_ids.push(gs.id.as_str().to_owned());
            }
        }

        for rs in &mut doc.result_sheets {
            if rs.frozen || rs.analysis.source_sheet_id.as_ref() != Some(&src_id) || rs.analysis.custom_title.is_some() {
                continue;
            }
            let prev_auto = rs.analysis.auto_title.clone();
            if let Some(next_auto) = rewrite_embedded_source_title(&prev_auto, &cur_old, &cur_new)
                && validate_title(&next_auto).is_ok()
                && next_auto != prev_auto
            {
                rs.analysis.auto_title.clone_from(&next_auto);
                cascaded_ids.push(rs.id.as_str().to_owned());
                if visited.insert(rs.id.clone()) {
                    queue.push((rs.id.clone(), prev_auto, next_auto));
                }
            }
        }
    }

    cascaded_ids
}

pub(crate) fn exec_sheet_rename(ctx: &mut Ctx<'_>, parsed: RenameSheetParams) -> Result<CommandOutcome, EngineError> {
    let id = parse_sheet_id(&parsed.sheet_id)?;
    let title = parsed.title.trim().to_owned();
    if title.is_empty() {
        return Err(bad_input("sheet `title` must not be empty").with_remediation("Provide a non-empty sheet title."));
    }
    validate_title(&title)?;

    let section = ctx
        .session
        .doc
        .sheet_section(&id)
        .ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("sheet `{}` not found", id.as_str())))?;

    let mut cascaded_sheet_ids: Vec<String> = Vec::new();
    let mut recalc_result = None;
    match section {
        SheetSection::Data => {
            let old_title = {
                let ds = require_data_sheet_mut(&mut ctx.session.doc, &id)?;
                ensure_sheet_not_frozen(ds)?;
                let prev = ds.title.clone();
                ds.set_title(title.clone())?;
                prev
            };
            cascaded_sheet_ids = propagate_auto_titles_on_rename(&mut ctx.session.doc, &id, &old_title, &title);
            let session = &mut *ctx.session;
            recalc_result = Some(recalculate_dirty_with_links_and_warnings(
                &mut session.doc,
                std::slice::from_ref(&id),
                None,
                Some(ctx.cancelled),
                &mut session.recalc_fingerprints,
            )?);
        }
        SheetSection::Info => {
            let info = ctx
                .session
                .doc
                .info_sheet_mut(&id)
                .ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("info sheet `{}` not found", id.as_str())))?;
            info.title.clone_from(&title);
        }
        SheetSection::Analyses => {
            let old_title = {
                let rs = ctx
                    .session
                    .doc
                    .result_sheet_mut(&id)
                    .ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("result sheet `{}` not found", id.as_str())))?;
                if rs.frozen {
                    return Err(EngineError::from(DocError::SheetFrozen { sheet_id: id }));
                }
                let prev = rs.title().to_owned();
                rs.analysis.set_custom_title(Some(title.clone()))?;
                if let Some(ref mut ad) = rs.analyzable_data {
                    ad.set_title(title.clone())?;
                }
                prev
            };
            cascaded_sheet_ids = propagate_auto_titles_on_rename(&mut ctx.session.doc, &id, &old_title, &title);
            let session = &mut *ctx.session;
            recalc_result = Some(recalculate_dirty_with_links_and_warnings(
                &mut session.doc,
                std::slice::from_ref(&id),
                None,
                Some(ctx.cancelled),
                &mut session.recalc_fingerprints,
            )?);
        }
        SheetSection::Graphs => {
            let gs = ctx
                .session
                .doc
                .graph_sheet_mut(&id)
                .ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("graph sheet `{}` not found", id.as_str())))?;
            gs.title.clone_from(&title);
            gs.spec.custom_title = true;
        }
        SheetSection::Layouts => {
            let ls = ctx
                .session
                .doc
                .layout_sheet_mut(&id)
                .ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("layout sheet `{}` not found", id.as_str())))?;
            ls.title.clone_from(&title);
        }
    }

    let mut outcome = CommandOutcome::mutated(
        "sheet.rename",
        "renamed sheet",
        json!({
            "sheet_id": id.as_str(),
            "title": title,
            "section": format!("{section:?}"),
            "cascaded_sheet_ids": cascaded_sheet_ids,
        }),
    );
    if let Some((recalc, link_warnings)) = recalc_result {
        recalc.attach_to_outcome(&mut outcome, link_warnings);
    }
    Ok(outcome)
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeleteSheetParams {
    /// ID of the sheet to delete.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Delete downstream dependents (true) or refuse when dependents exist (false).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cascade: Option<bool>,
}

fn has_live_dependents(doc: &ProjectDocument, id: &SheetId, section: SheetSection) -> Result<(), EngineError> {
    let dependent_data =
        doc.data_sheets.iter().find(|ds| ds.id != *id && ds.linked_regions.iter().any(|r| r.spec.source.upstream_sheet_id() == Some(id)));
    if let Some(ds) = dependent_data {
        let code = if ds.frozen { ErrorCode::FrozenSheet } else { ErrorCode::Conflict };
        return Err(EngineError::with_code(code, format!("cannot delete `{}` while data sheet `{}` links to it", id.as_str(), ds.id.as_str()))
            .with_remediation("Delete or unlink dependent sheets first, or pass `cascade: true` on unfrozen sheets."));
    }
    if matches!(section, SheetSection::Data | SheetSection::Analyses)
        && let Some(rs) = doc
            .result_sheets
            .iter()
            .find(|r| r.id != *id && (r.analysis.source_sheet_id.as_ref() == Some(id) || result_hooks_data_or_result_sheet(r, id)))
    {
        return Err(EngineError::with_code(
            ErrorCode::Conflict,
            format!("cannot delete `{}` while analysis `{}` depends on it", id.as_str(), rs.id.as_str()),
        )
        .with_remediation("Pass `cascade: true` or remove dependent analyses first."));
    }
    if let Some(gs) = doc.graph_sheets.iter().find(|g| g.id != *id && graph_references_sheet(doc, g, id)) {
        return Err(EngineError::with_code(
            ErrorCode::Conflict,
            format!("cannot delete `{}` while graph `{}` depends on it", id.as_str(), gs.id.as_str()),
        ));
    }
    if let Some(ls) = doc.layout_sheets.iter().find(|l| l.id != *id && layout_references_sheet(doc, l, id)) {
        return Err(EngineError::with_code(
            ErrorCode::Conflict,
            format!("cannot delete `{}` while layout `{}` embeds it", id.as_str(), ls.id.as_str()),
        ));
    }
    if section == SheetSection::Info {
        if let Some(ds) = doc.data_sheets.iter().find(|d| d.info_sheet_id.as_ref() == Some(id)) {
            return Err(EngineError::with_code(
                ErrorCode::Conflict,
                format!("cannot delete info sheet `{}` while data sheet `{}` references it", id.as_str(), ds.id.as_str()),
            ));
        }
        if let Some(rs) = doc.result_sheets.iter().find(|r| result_hooks_info_sheet(doc, r, id)) {
            return Err(EngineError::with_code(
                ErrorCode::Conflict,
                format!("cannot delete info sheet `{}` while analysis `{}` hooks constants from it", id.as_str(), rs.id.as_str()),
            ));
        }
    }
    Ok(())
}

fn result_origin_info_sheet_id<'a>(doc: &'a ProjectDocument, rs: &'a ResultSheet) -> Option<&'a SheetId> {
    let mut cursor = rs.analysis.source_sheet_id.as_ref()?;
    let mut seen: HashSet<&SheetId> = HashSet::new();
    while seen.insert(cursor) {
        if let Some(ds) = doc.data_sheet(cursor) {
            return ds.info_sheet_id.as_ref();
        }
        if let Some(upstream) = doc.result_sheet(cursor) {
            let Some(next) = upstream.analysis.source_sheet_id.as_ref() else {
                break;
            };
            cursor = next;
        } else {
            break;
        }
    }
    None
}

fn result_hooks_data_or_result_sheet(rs: &ResultSheet, target_id: &SheetId) -> bool {
    rs.analysis.kind.upstream_sheet_ids().iter().any(|id| id == target_id)
}

fn result_hooks_info_sheet(doc: &ProjectDocument, rs: &ResultSheet, info_id: &SheetId) -> bool {
    if let AnalysisKind::PowerAnalysis(p) = &rs.analysis.kind
        && p.info_sheet_id.as_ref() == Some(info_id)
    {
        return true;
    }
    rs.analysis.kind.hooked_sources().into_iter().any(|hook| match hook {
        HookSource::InfoConstant { info_sheet_id: Some(iid), .. } => &iid == info_id,
        HookSource::InfoConstant { info_sheet_id: None, .. } => result_origin_info_sheet_id(doc, rs) == Some(info_id),
        _ => false,
    })
}

fn graph_references_sheet(doc: &ProjectDocument, gs: &GraphSheet, id: &SheetId) -> bool {
    doc.upstream_dependencies(&gs.id).contains(id)
}

fn layout_references_sheet(doc: &ProjectDocument, ls: &LayoutSheet, id: &SheetId) -> bool {
    doc.upstream_dependencies(&ls.id).contains(id)
}

fn collect_downstream_for_delete(doc: &ProjectDocument, root_id: &SheetId, include_paired_info: bool, to_delete: &mut HashSet<SheetId>) {
    let mut changed = true;
    while changed {
        changed = false;
        for rs in &doc.result_sheets {
            if !to_delete.contains(&rs.id) && rs.analysis.source_sheet_id.as_ref().is_some_and(|src| to_delete.contains(src)) {
                to_delete.insert(rs.id.clone());
                changed = true;
            }
        }
        for ds in &doc.data_sheets {
            if !to_delete.contains(&ds.id)
                && ds.linked_regions.iter().any(|r| r.spec.source.upstream_sheet_id().is_some_and(|u| to_delete.contains(u)))
            {
                to_delete.insert(ds.id.clone());
                changed = true;
            }
        }
    }

    for gs in &doc.graph_sheets {
        if !to_delete.contains(&gs.id)
            && (to_delete.contains(&gs.spec.primary_source_sheet_id) || gs.spec.series.iter().any(|s| to_delete.contains(&s.source_sheet_id)))
        {
            to_delete.insert(gs.id.clone());
        }
    }

    if include_paired_info {
        for ds in &doc.data_sheets {
            if to_delete.contains(&ds.id)
                && let Some(ref iid) = ds.info_sheet_id
            {
                let shared_elsewhere =
                    doc.data_sheets.iter().any(|other| !to_delete.contains(&other.id) && other.info_sheet_id.as_ref() == Some(iid))
                        || doc.result_sheets.iter().any(|rs| {
                            !to_delete.contains(&rs.id) && (result_hooks_info_sheet(doc, rs, iid) || doc.upstream_dependencies(&rs.id).contains(iid))
                        })
                        || doc.graph_sheets.iter().any(|gs| !to_delete.contains(&gs.id) && graph_references_sheet(doc, gs, iid))
                        || doc.layout_sheets.iter().any(|ls| !to_delete.contains(&ls.id) && layout_references_sheet(doc, ls, iid));
                if !shared_elsewhere && !to_delete.contains(iid) && iid != root_id {
                    to_delete.insert(iid.clone());
                }
            }
        }
    }
}

/// Complete deletion plan for one or more explicitly selected root sheets under `sheet.delete { cascade: true }`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SheetDeletePlan {
    /// Deduplicated root sheet IDs to pass to `sheet.delete { cascade: true }` in execution order.
    /// Only sheets actually deleted by another selected root's cascade are omitted; surviving sheets
    /// (such as layouts whose panels would merely be detached) remain in `roots`.
    pub roots: Vec<SheetId>,
    /// All sheets that will actually be deleted across the batch (both selected roots and cascade-deleted
    /// dependents), in deterministic document order.
    pub deleted_sheets: Vec<SheetId>,
    /// Additional sheets not in the requested selection that will be cascade-deleted,
    /// in deterministic document order.
    pub deleted_dependents: Vec<SheetId>,
    /// Surviving sheets (not in `deleted_sheets`) that will lose associations or have references,
    /// overlays, hooks, or panels detached or recalculated when the deletion runs, in deterministic
    /// document order.
    pub affected_surviving: Vec<SheetId>,
}

fn all_sheet_ids_in_doc_order(doc: &ProjectDocument) -> impl Iterator<Item = &SheetId> {
    doc.data_sheets
        .iter()
        .map(|s| &s.id)
        .chain(doc.info_sheets.iter().map(|s| &s.id))
        .chain(doc.result_sheets.iter().map(|s| &s.id))
        .chain(doc.graph_sheets.iter().map(|s| &s.id))
        .chain(doc.layout_sheets.iter().map(|s| &s.id))
}

fn single_root_cascade_set(doc: &ProjectDocument, root_id: &SheetId) -> HashSet<SheetId> {
    let mut to_delete = HashSet::new();
    let Some(section) = doc.sheet_section(root_id) else {
        return to_delete;
    };
    to_delete.insert(root_id.clone());
    if matches!(section, SheetSection::Data | SheetSection::Analyses) {
        collect_downstream_for_delete(doc, root_id, true, &mut to_delete);
    }
    to_delete
}

fn sheet_is_affected_by_deletion(doc: &ProjectDocument, id: &SheetId, deleted_set: &HashSet<SheetId>) -> bool {
    if let Some(ds) = doc.data_sheet(id) {
        return ds.info_sheet_id.as_ref().is_some_and(|iid| deleted_set.contains(iid))
            || ds.linked_regions.iter().any(|r| r.spec.source.upstream_sheet_id().is_some_and(|up| deleted_set.contains(up)));
    }
    if let Some(rs) = doc.result_sheet(id) {
        if rs.analysis.source_sheet_id.as_ref().is_some_and(|src| deleted_set.contains(src)) {
            return true;
        }
        if deleted_set.iter().any(|del_id| {
            result_hooks_data_or_result_sheet(rs, del_id) || (doc.info_sheet(del_id).is_some() && result_hooks_info_sheet(doc, rs, del_id))
        }) {
            return true;
        }
        if let AnalysisKind::MonteCarloSimulation(mc) = &rs.analysis.kind {
            if mc.downstream_result_sheet_id.as_ref().is_some_and(|down| deleted_set.contains(down)) {
                return true;
            }
            if mc.tracked_scalars.iter().any(|s| s.result_sheet_id.as_ref().is_some_and(|rid| deleted_set.contains(rid))) {
                return true;
            }
        }
        return false;
    }
    if let Some(gs) = doc.graph_sheet(id) {
        return deleted_set.iter().any(|del_id| graph_references_sheet(doc, gs, del_id));
    }
    if let Some(ls) = doc.layout_sheet(id) {
        return deleted_set.iter().any(|del_id| layout_references_sheet(doc, ls, del_id));
    }
    false
}

/// Preview the exact deletion plan for `targets` under `sheet.delete { cascade: true }`.
///
/// Unlike UI-side dependency graphs, this distinguishes sheets actually deleted by cascade
/// (including unshared paired Info sheets) from surviving sheets whose references, associations,
/// overlays, or panels are detached (such as Layouts embedding deleted Graphs, or Data/Analysis
/// sheets bound to a deleted Info sheet).
#[must_use]
pub fn preview_sheet_delete_plan(doc: &ProjectDocument, targets: &[SheetId]) -> SheetDeletePlan {
    let mut seen_targets: HashSet<SheetId> = HashSet::new();
    let mut unique_targets: Vec<SheetId> = Vec::new();
    for id in targets {
        if doc.sheet_section(id).is_some() && seen_targets.insert(id.clone()) {
            unique_targets.push(id.clone());
        }
    }
    if unique_targets.is_empty() {
        return SheetDeletePlan::default();
    }

    let single_cascades: HashMap<SheetId, HashSet<SheetId>> =
        unique_targets.iter().map(|id| (id.clone(), single_root_cascade_set(doc, id))).collect();
    let candidate_roots: Vec<SheetId> = unique_targets
        .iter()
        .filter(|id| {
            !unique_targets.iter().any(|other| {
                other != *id
                    && single_cascades.get(other).is_some_and(|set| set.contains(*id))
                    && !single_cascades.get(*id).is_some_and(|set| set.contains(other))
            })
        })
        .cloned()
        .collect();

    // Order non-Info roots before Info roots so a shared Info sheet whose only remaining Data
    // owners are also in the batch is cleaned up by the final Data root rather than causing a
    // redundant `NotFound` delete call.
    let mut ordered_candidates: Vec<SheetId> =
        candidate_roots.iter().filter(|id| doc.sheet_section(id) != Some(SheetSection::Info)).cloned().collect();
    ordered_candidates.extend(candidate_roots.iter().filter(|id| doc.sheet_section(id) == Some(SheetSection::Info)).cloned());

    let mut roots: Vec<SheetId> = Vec::new();
    let mut deleted_set: HashSet<SheetId> = HashSet::new();
    for root_id in ordered_candidates {
        if deleted_set.contains(&root_id) {
            continue;
        }
        roots.push(root_id.clone());
        deleted_set.insert(root_id.clone());
        if matches!(doc.sheet_section(&root_id), Some(SheetSection::Data | SheetSection::Analyses)) {
            collect_downstream_for_delete(doc, &root_id, true, &mut deleted_set);
        }
    }

    let mut deleted_sheets = Vec::new();
    let mut deleted_dependents = Vec::new();
    let mut affected_surviving = Vec::new();
    for id in all_sheet_ids_in_doc_order(doc) {
        if deleted_set.contains(id) {
            deleted_sheets.push(id.clone());
            if !seen_targets.contains(id) {
                deleted_dependents.push(id.clone());
            }
        } else if sheet_is_affected_by_deletion(doc, id, &deleted_set) {
            affected_surviving.push(id.clone());
        }
    }

    SheetDeletePlan { roots, deleted_sheets, deleted_dependents, affected_surviving }
}

/// Return the exact set of additional sheets deleted alongside `root_id` by
/// `sheet.delete { sheet_id: root_id, cascade: true }`, in deterministic document order.
///
/// Includes downstream results, linked-region data sheets, dependent graphs, and unshared
/// paired Info sheets, while excluding `root_id` itself and surviving layouts or graphs whose
/// references are merely detached.
#[must_use]
pub fn preview_sheet_delete_dependents(doc: &ProjectDocument, root_id: &SheetId) -> Vec<SheetId> {
    preview_sheet_delete_plan(doc, std::slice::from_ref(root_id)).deleted_dependents
}

pub(crate) fn exec_sheet_delete(ctx: &mut Ctx<'_>, parsed: DeleteSheetParams) -> Result<CommandOutcome, EngineError> {
    let id = parse_sheet_id(&parsed.sheet_id)?;
    let section = ctx
        .session
        .doc
        .sheet_section(&id)
        .ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("sheet `{}` not found", id.as_str())))?;

    if section == SheetSection::Data
        && let Some(ds) = ctx.session.doc.data_sheet(&id)
    {
        ds.ensure_mutable()?;
    }

    let mut to_delete: HashSet<SheetId> = HashSet::new();
    to_delete.insert(id.clone());

    if parsed.cascade == Some(false) {
        has_live_dependents(&ctx.session.doc, &id, section)?;
    } else if matches!(section, SheetSection::Data | SheetSection::Analyses) {
        collect_downstream_for_delete(&ctx.session.doc, &id, true, &mut to_delete);
    }

    for ds in &ctx.session.doc.data_sheets {
        if !ds.frozen {
            continue;
        }
        let mutates_frozen_sheet = to_delete.contains(&ds.id)
            || ds.info_sheet_id.as_ref().is_some_and(|iid| to_delete.contains(iid))
            || ds.linked_regions.iter().any(|r| r.spec.source.upstream_sheet_id().is_some_and(|up| to_delete.contains(up)));
        if mutates_frozen_sheet {
            return Err(EngineError::from(DocError::SheetFrozen { sheet_id: ds.id.clone() }));
        }
    }
    for rs in &ctx.session.doc.result_sheets {
        if rs.frozen && to_delete.contains(&rs.id) {
            return Err(EngineError::from(DocError::SheetFrozen { sheet_id: rs.id.clone() }));
        }
    }

    let deleted_any_info = to_delete.iter().any(|sid| ctx.session.doc.info_sheet(sid).is_some());
    let surviving_dependents: Vec<SheetId> = ctx
        .session
        .doc
        .data_sheets
        .iter()
        .map(|s| &s.id)
        .chain(ctx.session.doc.result_sheets.iter().map(|s| &s.id))
        .filter(|sid| !to_delete.contains(*sid))
        .filter(|sid| ctx.session.doc.upstream_dependencies(sid).iter().any(|up| to_delete.contains(up)))
        .cloned()
        .collect();
    let session = &mut *ctx.session;
    let (deleted_ids, prune_warnings) = prune_deleted_sheets_with_warnings(&mut session.doc, &to_delete);
    crate::cmd::graph::poison_deleted_sheet_caption_bindings(&mut session.doc);
    let deleted_sheet_ids: Vec<SheetId> = deleted_ids.iter().map(SheetId::new).collect();
    for ds in &mut session.doc.data_sheets {
        if let Some(sd) = &mut ds.study_design {
            sd.poison_deleted_sheet_ids(&deleted_sheet_ids);
        }
    }
    let recalc_result = if deleted_any_info || matches!(section, SheetSection::Data | SheetSection::Analyses) {
        Some(recalculate_dirty_with_links_and_warnings(
            &mut session.doc,
            &surviving_dependents,
            None,
            Some(ctx.cancelled),
            &mut session.recalc_fingerprints,
        )?)
    } else {
        None
    };

    let mut outcome = CommandOutcome::mutated(
        "sheet.delete",
        "deleted sheet",
        json!({
            "sheet_id": id.as_str(),
            "deleted_ids": deleted_ids,
        }),
    );
    outcome.warnings.extend(prune_warnings);
    if let Some((recalc, link_warnings)) = recalc_result {
        recalc.attach_to_outcome(&mut outcome, link_warnings);
    }
    Ok(outcome)
}

#[cfg(test)]
pub(super) fn prune_deleted_sheets(doc: &mut ProjectDocument, to_delete: &HashSet<SheetId>) -> Vec<String> {
    prune_deleted_sheets_with_warnings(doc, to_delete).0
}

pub(super) fn prune_deleted_sheets_with_warnings(doc: &mut ProjectDocument, to_delete: &HashSet<SheetId>) -> (Vec<String>, Vec<String>) {
    let mut deleted_ids: Vec<String> = to_delete.iter().map(|sid| sid.as_str().to_owned()).collect();
    deleted_ids.sort();
    let mut warnings = Vec::new();

    doc.data_sheets.retain(|ds| !to_delete.contains(&ds.id));
    doc.info_sheets.retain(|info| !to_delete.contains(&info.id));
    doc.result_sheets.retain(|rs| !to_delete.contains(&rs.id));
    doc.graph_sheets.retain(|gs| !to_delete.contains(&gs.id));
    doc.prune_dangling_axis_link_members();
    doc.layout_sheets.retain(|ls| !to_delete.contains(&ls.id));
    doc.legacy_unverified_links.retain(|l| !to_delete.contains(&l.sheet_id));

    for ds in &mut doc.data_sheets {
        ds.info_sheet_id.take_if(|iid| to_delete.contains(iid));
        ds.linked_regions.retain(|r| r.spec.source.upstream_sheet_id().is_none_or(|up| !to_delete.contains(up)));
    }
    sync_info_linked_data_sheets(doc, to_delete);
    for rs in &mut doc.result_sheets {
        if let Some(ad) = rs.analyzable_data.as_mut() {
            ad.info_sheet_id.take_if(|iid| to_delete.contains(iid));
        }
        match &mut rs.analysis.kind {
            AnalysisKind::PowerAnalysis(p) => {
                p.info_sheet_id.take_if(|iid| to_delete.contains(iid));
            }
            AnalysisKind::MonteCarloSimulation(mc) => {
                let deleted_downstream = mc.downstream_result_sheet_id.as_ref().filter(|down| to_delete.contains(*down)).cloned();
                if deleted_downstream.is_some() {
                    mc.downstream_result_sheet_id = None;
                }
                if mc.downstream_result_sheet_id.is_some() {
                    let mut index_map: Vec<Option<usize>> = Vec::with_capacity(mc.tracked_scalars.len());
                    let mut kept = Vec::with_capacity(mc.tracked_scalars.len());
                    let mut dropped_scalars = Vec::new();
                    for mut scalar in std::mem::take(&mut mc.tracked_scalars) {
                        if scalar.result_sheet_id.as_ref().is_some_and(|rid| to_delete.contains(rid)) {
                            index_map.push(None);
                            scalar.result_sheet_id = None;
                            dropped_scalars.push(scalar);
                        } else {
                            index_map.push(Some(kept.len()));
                            kept.push(scalar);
                        }
                    }
                    if kept.is_empty() && !dropped_scalars.is_empty() {
                        // Never let deleting the last explicit tracked scalar leave `tracked_scalars`
                        // empty (which would silently fall back to auto-discovering `downstream_result_sheet_id`
                        // or builtin summary statistics); clear `downstream_result_sheet_id` and keep
                        // the dropped scalar specs with `result_sheet_id: None` so recalculation fails cleanly.
                        let dropped_labels: Vec<String> = dropped_scalars.iter().map(|s| s.label.clone()).collect();
                        mc.downstream_result_sheet_id = None;
                        mc.tracked_scalars = dropped_scalars;
                        warnings.push(format!(
                            "simulation `{}` lost all tracked scalar target(s) [{}] because their target analysis was deleted",
                            rs.id.as_str(),
                            dropped_labels.join(", "),
                        ));
                    } else {
                        mc.tracked_scalars = kept;
                        if !dropped_scalars.is_empty() {
                            let dropped_labels: Vec<String> = dropped_scalars.iter().map(|s| s.label.clone()).collect();
                            let rules_before = mc.hit_rules.len();
                            mc.hit_rules.retain_mut(|rule| match index_map.get(rule.scalar_index).copied().flatten() {
                                Some(new_idx) => {
                                    rule.scalar_index = new_idx;
                                    true
                                }
                                None => false,
                            });
                            let dropped_rules = rules_before.saturating_sub(mc.hit_rules.len());
                            warnings.push(format!(
                                "removed tracked scalar(s) [{}] and {dropped_rules} hit rule(s) from simulation `{}` because their target analysis was deleted",
                                dropped_labels.join(", "),
                                rs.id.as_str()
                            ));
                        }
                    }
                } else {
                    for scalar in &mut mc.tracked_scalars {
                        if scalar.result_sheet_id.as_ref().is_some_and(|rid| to_delete.contains(rid)) {
                            scalar.result_sheet_id = None;
                        }
                    }
                    if let Some(down_id) = deleted_downstream
                        && mc.tracked_scalars.is_empty()
                    {
                        // Deleting the downstream analysis of an auto-discover Monte Carlo simulation
                        // must not silently switch it to builtin summary statistics.
                        mc.tracked_scalars.push(curvebook_doc::MonteCarloTrackedScalar {
                            label: format!("deleted:{down_id}"),
                            parameter_key: String::from("<deleted>"),
                            data_set_index: None,
                            result_sheet_id: None,
                        });
                        warnings.push(format!("simulation `{}` lost its downstream analysis `{down_id}` because it was deleted", rs.id.as_str()));
                    }
                }
            }
            _ => {}
        }
    }
    for gs in &mut doc.graph_sheets {
        gs.spec.series.retain(|s| !to_delete.contains(&s.source_sheet_id));
        for series in &mut gs.spec.series {
            if series.regression_overlay.as_ref().is_some_and(|ov| to_delete.contains(&ov.result_sheet_id)) {
                series.regression_overlay = None;
            }
        }
        gs.spec.comparisons.retain(|cmp| !to_delete.contains(&cmp.result_sheet_id));
        if gs.spec.compact_letter_display.as_ref().is_some_and(|cld| to_delete.contains(&cld.result_sheet_id)) {
            gs.spec.compact_letter_display = None;
            gs.spec.pairwise_display_mode = curvebook_doc::PairwiseDisplayMode::BracketsOnly;
        }
        gs.spec.annotations.retain(|ann| match ann {
            GraphAnnotation::EmbeddedResultTable { result_sheet_id, .. } | GraphAnnotation::ModelEquation { result_sheet_id, .. } => {
                !to_delete.contains(result_sheet_id)
            }
            GraphAnnotation::TextBox { .. }
            | GraphAnnotation::LineOrArrow { .. }
            | GraphAnnotation::Shape { .. }
            | GraphAnnotation::EmbeddedImage { .. } => true,
        });
    }
    for ls in &mut doc.layout_sheets {
        let mut removed_item_ids: HashSet<String> = HashSet::new();
        ls.spec.items.retain(|item| {
            let keep = match item {
                LayoutItem::LiveGraph { graph_sheet_id, .. } => !to_delete.contains(graph_sheet_id),
                LayoutItem::LiveTable { source_sheet_id, .. } => !to_delete.contains(source_sheet_id),
                LayoutItem::TextCallout { .. } | LayoutItem::EmbeddedImage { .. } => true,
            };
            if !keep {
                removed_item_ids.insert(item.id().to_owned());
            }
            keep
        });
        if !removed_item_ids.is_empty() {
            ls.spec.protrusion_grid.placements.retain(|p| !removed_item_ids.contains(&p.item_id));
            ls.spec.keep_own_axis_label_panel_ids.retain(|id| !removed_item_ids.contains(id));
        }
    }
    if doc.active_sheet_id.as_ref().is_some_and(|sid| to_delete.contains(sid)) {
        doc.active_sheet_id = None;
    }
    if doc.family_anchor_sheet_id.as_ref().is_some_and(|sid| to_delete.contains(sid)) {
        doc.family_anchor_sheet_id = doc.active_sheet_id.clone();
    }
    (deleted_ids, warnings)
}
