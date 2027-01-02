//! Sheet freezing, reordering, selection, result-tab extraction, and origin-clearing commands.

use std::collections::{HashMap, HashSet};

use curvebook_doc::{
    AnalysisKind, CellCoord, ColumnDesignHint, ColumnTable, DataSheet, DocError, ErrorCode, GraphSheet, GroupedTable, ImportFilterSpec,
    ImportLinkSpec, ImportPlacementSpec, InternalLinkKind, LinkSource, MultipleVariablesTable, PlacementMode, ProjectDocument, ResultCell,
    ResultProvenance, ResultStatus, ResultTab, SheetCellRange, SheetFolderKind, SheetId, SheetOrigin, SheetSection, SubcolumnMode, TableArchetype,
    TableKind, validate_project_cells, validate_title,
};
use curvebook_palette::Rgba8;
use curvebook_transform::{ImportPipelineOptions, ImportSourcePayload, apply_import_link_pipeline};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::clone_family::allocate_new_sheet_id;
use super::create_delete::{next_unique_id_with_reserved, validate_sheet_and_project_budget};
use crate::cmd::Ctx;
use crate::cmd::helpers::{
    apply_result_tab_metadata_to_sheet, bad_input, bad_input_ptr, clip_safe_title, parse_color_string, parse_sheet_id, require_data_sheet_mut,
    require_result_sheet, sanitize_title_controls, select_result_tab, sheet_id_exists,
};
use crate::cmd::params::NonEmptyStrSchema;
use crate::cmd::project::RecalcSummary;
use crate::cmd::table::convert::remap_dependents_of_unfrozen_result;
use crate::{CommandOutcome, EngineError};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SheetIdParams {
    /// Target DataSheet or ResultSheet ID.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetSheetColorTagParams {
    /// Target sheet ID in any project section (`Data`, `Info`, `Analyses`, `Graphs`, or `Layouts`).
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Optional highlight colour tag (`#RRGGBB`, `#RRGGBBAA`, `rgb(...)`, named colour, or `{ r, g, b, a }` `Rgba8` object); pass `null` or omit to clear.
    #[serde(default)]
    pub color: Option<Value>,
}

fn parse_optional_color_tag(raw: Option<&Value>) -> Result<Option<Rgba8>, EngineError> {
    let Some(val) = raw else {
        return Ok(None);
    };
    match val {
        Value::Null => Ok(None),
        Value::String(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("none") || trimmed.eq_ignore_ascii_case("clear") {
                Ok(None)
            } else {
                parse_color_string(trimmed).map(Some).map_err(|err| bad_input_ptr("/color", err.into_message()))
            }
        }
        Value::Object(_) => crate::cmd::params::deserialize_strict::<Rgba8>(val, "/color")
            .map(Some)
            .map_err(|err| bad_input_ptr("/color", format!("invalid `color` Rgba8 object: {}", err.message))),
        _ => Err(bad_input_ptr("/color", "`color` must be null, a color string (`#RRGGBB`), or an `{ r, g, b, a }` object")),
    }
}

pub(crate) fn exec_sheet_set_color_tag(ctx: &mut Ctx<'_>, parsed: SetSheetColorTagParams) -> Result<CommandOutcome, EngineError> {
    let id = parse_sheet_id(&parsed.sheet_id)?;
    let color = parse_optional_color_tag(parsed.color.as_ref())?;
    if ctx.session.doc.is_sheet_frozen(&id) {
        return Err(EngineError::with_code(ErrorCode::FrozenSheet, format!("sheet `{id}` is frozen and cannot change its color tag"))
            .with_remediation("Unfreeze the sheet via `sheet.unfreeze` before changing its color tag."));
    }
    let previous_color = ctx.session.doc.set_sheet_color_tag(&id, color)?;
    let message = if color.is_some() { "set sheet color tag" } else { "cleared sheet color tag" };
    Ok(CommandOutcome::mutated(
        "sheet.setColorTag",
        message,
        json!({
            "sheet_id": id.as_str(),
            "color": color,
            "previous_color": previous_color,
        }),
    ))
}

pub(crate) fn exec_sheet_freeze(ctx: &mut Ctx<'_>, parsed: SheetIdParams) -> Result<CommandOutcome, EngineError> {
    set_sheet_frozen_typed(ctx, "sheet.freeze", parsed, true)
}

pub(crate) fn exec_sheet_unfreeze(ctx: &mut Ctx<'_>, parsed: SheetIdParams) -> Result<CommandOutcome, EngineError> {
    set_sheet_frozen_typed(ctx, "sheet.unfreeze", parsed, false)
}

fn set_sheet_frozen_typed(ctx: &mut Ctx<'_>, command_id: &str, parsed: SheetIdParams, frozen: bool) -> Result<CommandOutcome, EngineError> {
    let id = parse_sheet_id(&parsed.sheet_id)?;
    let section = ctx.session.doc.sheet_section(&id).ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("sheet `{id}` not found")))?;
    if !matches!(section, SheetSection::Data | SheetSection::Analyses) {
        return Err(EngineError::with_code(
            ErrorCode::BadInput,
            format!("freezing is only supported for data and result sheets, got {section:?} sheet `{id}`"),
        )
        .with_remediation("Target a data sheet or result sheet with `sheet.freeze` or `sheet.unfreeze`.")
        .with_details(json!({ "sheet_id": id.as_str(), "section": format!("{section:?}") })));
    }
    let mut frozen_table: Option<DataSheet> = None;
    match section {
        SheetSection::Data => {
            let ds = require_data_sheet_mut(&mut ctx.session.doc, &id)?;
            ds.frozen = frozen;
        }
        SheetSection::Analyses => {
            let rs = ctx
                .session
                .doc
                .result_sheet_mut(&id)
                .ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("result sheet `{id}` not found")))?;
            if frozen && rs.frozen {
                let mut outcome = CommandOutcome::read_only(
                    command_id,
                    "result sheet is already frozen",
                    json!({
                        "sheet_id": id.as_str(),
                        "section": format!("{section:?}"),
                        "frozen": true,
                    }),
                );
                RecalcSummary::default().attach_to_outcome(&mut outcome, Vec::new());
                return Ok(outcome);
            }
            if frozen && !rs.is_imported() && rs.status != ResultStatus::UpToDate {
                return Err(EngineError::with_code(
                    ErrorCode::Conflict,
                    format!("cannot freeze result sheet `{id}` while its status is `{:?}`", rs.status),
                )
                .with_remediation("Recalculate the result sheet until it is up to date before freezing it."));
            }
            if rs.frozen && !frozen {
                frozen_table = rs.analyzable_data.clone();
            }
            rs.frozen = frozen;
            if !frozen {
                ctx.session.recalc_fingerprints.remove(&id);
                if !rs.is_imported() && matches!(rs.status, ResultStatus::FrozenStale | ResultStatus::Dirty | ResultStatus::UpToDate) {
                    rs.status = ResultStatus::Dirty;
                }
            }
        }
        _ => {}
    }

    let (recalc, link_warnings) = if frozen {
        (RecalcSummary::default(), Vec::new())
    } else {
        let session = &mut *ctx.session;
        let cancelled = ctx.cancelled;
        let recalculate = |session: &mut crate::Session| {
            crate::dag::recalculate_dirty_with_links_report_force_seed_links(
                &mut session.doc,
                std::slice::from_ref(&id),
                &id,
                None,
                Some(cancelled),
                true,
                &mut session.recalc_fingerprints,
            )
        };
        let (mut report, refreshed_links) = recalculate(session)?;
        let mut warnings = report.warning_messages();
        if let Some(before) = frozen_table {
            let (moved, remap_warnings) = remap_dependents_of_unfrozen_result(&mut session.doc, &id, &before);
            warnings.extend(remap_warnings);
            if moved {
                session.recalc_fingerprints.remove(&id);
                report = recalculate(session)?.0;
            }
        }
        let failed = crate::dag::collect_failed_result_sheets_for_ids(&ctx.session.doc, &report.failed_result_sheets);
        (RecalcSummary { recalculated_sheets: report.total_updated(), refreshed_links, failed_result_sheets: failed }, warnings)
    };
    let message = match (section, frozen) {
        (SheetSection::Analyses, true) => "froze result sheet",
        (SheetSection::Analyses, false) => "unfroze result sheet",
        (_, true) => "froze data sheet",
        (_, false) => "unfroze data sheet",
    };
    let mut outcome = CommandOutcome::mutated(
        command_id,
        message,
        json!({
            "sheet_id": id.as_str(),
            "section": format!("{section:?}"),
            "frozen": frozen,
        }),
    );
    recalc.attach_to_outcome(&mut outcome, link_warnings);
    Ok(outcome)
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReorderSheetParams {
    /// Sheet folder (`data`, `info`, `results`, `graphs`, `layouts`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// Navigator section name (`data`, `info`, `results`, `analyses`, `graphs`, `layouts`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
    /// Source zero-based index for index swap/move.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_index: Option<usize>,
    /// Destination zero-based index.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_index: Option<usize>,
    /// Target sheet ID to move to `index`.
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet_id: Option<String>,
    /// Target zero-based index when reordering by `sheet_id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub index: Option<usize>,
    /// Complete ordered list of sheet IDs for `section`.
    #[schemars(with = "Option<Vec<NonEmptyStrSchema>>")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<Vec<String>>,
}

fn parse_sheet_folder_str(raw: &str) -> Result<SheetFolderKind, EngineError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "data" | "tables" => Ok(SheetFolderKind::Data),
        "info" => Ok(SheetFolderKind::Info),
        "results" | "analyses" | "analysis" => Ok(SheetFolderKind::Results),
        "graphs" | "graph" => Ok(SheetFolderKind::Graphs),
        "layouts" | "layout" => Ok(SheetFolderKind::Layouts),
        other => Err(bad_input(format!("unsupported sheet folder `{other}`")).with_remediation("Use one of: data, info, results, graphs, layouts.")),
    }
}

fn reorder_by_explicit_order(doc: &mut ProjectDocument, folder: SheetFolderKind, order_strs: &[String]) -> Result<Vec<SheetId>, EngineError> {
    let mut parsed_order = Vec::with_capacity(order_strs.len());
    for raw in order_strs {
        parsed_order.push(parse_sheet_id(raw)?);
    }
    match folder {
        SheetFolderKind::Data => apply_id_permutation(&mut doc.data_sheets, &parsed_order, |ds| &ds.id)?,
        SheetFolderKind::Info => apply_id_permutation(&mut doc.info_sheets, &parsed_order, |info| &info.id)?,
        SheetFolderKind::Results => apply_id_permutation(&mut doc.result_sheets, &parsed_order, |rs| &rs.id)?,
        SheetFolderKind::Graphs => apply_id_permutation(&mut doc.graph_sheets, &parsed_order, |gs| &gs.id)?,
        SheetFolderKind::Layouts => apply_id_permutation(&mut doc.layout_sheets, &parsed_order, |ls| &ls.id)?,
    }
    Ok(parsed_order)
}

fn apply_id_permutation<T>(items: &mut Vec<T>, order: &[SheetId], id_of: fn(&T) -> &SheetId) -> Result<(), EngineError> {
    if order.len() != items.len() {
        return Err(bad_input(format!("`order` length ({}) does not match section sheet count ({})", order.len(), items.len())));
    }
    let mut by_id: HashMap<SheetId, T> = HashMap::with_capacity(items.len());
    for item in items.drain(..) {
        by_id.insert(id_of(&item).clone(), item);
    }
    for sid in order {
        let Some(item) = by_id.remove(sid) else {
            // Restore drained items on error isn't needed (session rolls back), return structured error cleanly.
            return Err(bad_input(format!("`order` references unknown or duplicate sheet `{}`", sid.as_str())));
        };
        items.push(item);
    }
    Ok(())
}

fn move_sheet_id_to_index(doc: &mut ProjectDocument, id: &SheetId, section: SheetSection, target_index: usize) -> Result<(), EngineError> {
    match section {
        SheetSection::Data => move_item_to_index(&mut doc.data_sheets, id, target_index, |ds| &ds.id),
        SheetSection::Info => move_item_to_index(&mut doc.info_sheets, id, target_index, |info| &info.id),
        SheetSection::Analyses => move_item_to_index(&mut doc.result_sheets, id, target_index, |rs| &rs.id),
        SheetSection::Graphs => move_item_to_index(&mut doc.graph_sheets, id, target_index, |gs| &gs.id),
        SheetSection::Layouts => move_item_to_index(&mut doc.layout_sheets, id, target_index, |ls| &ls.id),
    }
}

fn move_item_to_index<T>(items: &mut Vec<T>, id: &SheetId, target_index: usize, id_of: fn(&T) -> &SheetId) -> Result<(), EngineError> {
    let from = items
        .iter()
        .position(|item| id_of(item) == id)
        .ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("sheet `{}` not found in section", id.as_str())))?;
    if target_index >= items.len() {
        return Err(bad_input(format!("target index {target_index} out of bounds for {} sheets", items.len())));
    }
    let item =
        items.try_remove(from).ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("sheet `{}` not found in section", id.as_str())))?;
    items.insert(target_index, item);
    Ok(())
}

pub(crate) fn exec_sheet_reorder(ctx: &mut Ctx<'_>, parsed: ReorderSheetParams) -> Result<CommandOutcome, EngineError> {
    let section_folder = match (parsed.folder.as_deref(), parsed.section.as_deref()) {
        (Some(f), Some(s)) => {
            let pf = parse_sheet_folder_str(f)?;
            let ps = parse_sheet_folder_str(s)?;
            if pf != ps {
                return Err(bad_input_ptr("/section", format!("conflicting `folder` (`{f}`) and `section` (`{s}`)")));
            }
            Some(pf)
        }
        (Some(f), None) => Some(parse_sheet_folder_str(f)?),
        (None, Some(s)) => Some(parse_sheet_folder_str(s)?),
        (None, None) => None,
    };
    let prev_first_info = ctx.session.doc.info_sheets.first().map(|i| i.id.clone());

    let mut outcome = if let Some(ref order_strs) = parsed.order {
        for (present, ptr, name) in [
            (parsed.sheet_id.is_some(), "/sheet_id", "sheet_id"),
            (parsed.from_index.is_some(), "/from_index", "from_index"),
            (parsed.to_index.is_some(), "/to_index", "to_index"),
            (parsed.index.is_some(), "/index", "index"),
        ] {
            if present {
                return Err(bad_input_ptr(ptr, format!("`{name}` cannot be combined with explicit `order`")));
            }
        }
        let folder = section_folder.ok_or_else(|| bad_input("`sheet.reorder` with `order` requires `section` or `folder`"))?;
        let ordered = reorder_by_explicit_order(&mut ctx.session.doc, folder, order_strs)?;
        let section = folder.section();
        let ordered_strs: Vec<&str> = ordered.iter().map(SheetId::as_str).collect();
        CommandOutcome::mutated("sheet.reorder", "reordered section sheets", json!({ "section": format!("{section:?}"), "order": ordered_strs }))
    } else if parsed.sheet_id.is_none() && (section_folder.is_some() || parsed.from_index.is_some()) {
        if let (Some(ti), Some(ix)) = (parsed.to_index, parsed.index)
            && ti != ix
        {
            return Err(bad_input_ptr("/index", format!("conflicting `to_index` ({ti}) and `index` ({ix})")));
        }
        let folder = section_folder.ok_or_else(|| bad_input("`sheet.reorder` missing `folder`"))?;
        let from_index = parsed.from_index.ok_or_else(|| bad_input("`sheet.reorder` requires `from_index`"))?;
        let to_index = parsed.to_index.or(parsed.index).ok_or_else(|| bad_input("`sheet.reorder` requires `to_index`"))?;
        ctx.session.doc.reorder_sheet(folder, from_index, to_index)?;
        CommandOutcome::mutated(
            "sheet.reorder",
            "reordered sheet",
            json!({ "folder": format!("{folder:?}"), "from_index": from_index, "to_index": to_index }),
        )
    } else {
        if parsed.from_index.is_some() {
            return Err(bad_input_ptr("/from_index", "`from_index` cannot be combined with `sheet_id`"));
        }
        if let (Some(ix), Some(ti)) = (parsed.index, parsed.to_index)
            && ix != ti
        {
            return Err(bad_input_ptr("/to_index", format!("conflicting `index` ({ix}) and `to_index` ({ti})")));
        }
        let raw_sheet =
            parsed.sheet_id.as_deref().ok_or_else(|| bad_input("`sheet.reorder` requires `sheet_id` or (`folder`, `from_index`, `to_index`)"))?;
        let id = parse_sheet_id(raw_sheet)?;
        let target_index = parsed.index.or(parsed.to_index).ok_or_else(|| bad_input("`sheet.reorder` requires `index` or `to_index`"))?;
        let section = ctx
            .session
            .doc
            .sheet_section(&id)
            .ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("sheet `{}` not found", id.as_str())))?;

        if let Some(folder) = section_folder {
            let expected_section = folder.section();
            if expected_section != section {
                return Err(bad_input(format!("sheet `{}` belongs to `{section:?}`, not `{expected_section:?}`", id.as_str())));
            }
        }

        move_sheet_id_to_index(&mut ctx.session.doc, &id, section, target_index)?;
        CommandOutcome::mutated(
            "sheet.reorder",
            "reordered sheet",
            json!({ "sheet_id": id.as_str(), "section": format!("{section:?}"), "index": target_index }),
        )
    };

    let next_first_info = ctx.session.doc.info_sheets.first().map(|i| i.id.clone());
    if prev_first_info != next_first_info {
        let mut seeds = Vec::with_capacity(2);
        if let Some(id) = prev_first_info {
            seeds.push(id);
        }
        if let Some(id) = next_first_info {
            seeds.push(id);
        }
        let session = &mut *ctx.session;
        let (recalc, link_warnings) = crate::cmd::project::recalculate_dirty_with_links_and_warnings(
            &mut session.doc,
            &seeds,
            None,
            Some(ctx.cancelled),
            &mut session.recalc_fingerprints,
        )?;
        recalc.attach_to_outcome(&mut outcome, link_warnings);
    }

    Ok(outcome)
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SelectSheetParams {
    /// Sheet ID to select.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Selection pane (`navigator` or `family`, defaults to `navigator`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
}

pub(crate) fn exec_sheet_select(ctx: &mut Ctx<'_>, parsed: SelectSheetParams) -> Result<CommandOutcome, EngineError> {
    let id = parse_sheet_id(&parsed.sheet_id)?;
    let mode = parsed.mode.as_deref().unwrap_or("navigator").trim();
    if mode.eq_ignore_ascii_case("family") {
        ctx.session.doc.select_in_family_pane(&id)?;
    } else if mode.eq_ignore_ascii_case("navigator") {
        ctx.session.doc.select_in_navigator(&id)?;
    } else {
        return Err(bad_input(format!("unsupported selection mode `{mode}`")).with_remediation("Use `navigator` or `family`."));
    }

    Ok(CommandOutcome::read_only(
        "sheet.select",
        "selected sheet",
        json!({
            "sheet_id": id.as_str(),
            "mode": mode,
            "active_sheet_id": ctx.session.doc.active_sheet_id.as_ref().map(SheetId::as_str),
            "family_anchor_sheet_id": ctx.session.doc.family_anchor_sheet_id.as_ref().map(SheetId::as_str),
        }),
    ))
}

fn extract_archetype_schema(_gen: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "anyOf": [
            { "type": "string", "enum": ["auto", "column", "multiple_variables", "grouped"] },
            { "type": "null" }
        ]
    })
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExtractResultTabParams {
    /// Source ResultSheet ID whose tab should be extracted.
    #[schemars(length(min = 1))]
    pub result_sheet_id: String,
    /// ResultTab ID or exact title (defaults to first tab).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tab_id: Option<String>,
    /// Optional destination DataSheet ID (auto-generated when omitted).
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet_id: Option<String>,
    /// Optional title for the extracted linked DataSheet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Target table archetype: auto (default), column, multiple_variables, or grouped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(schema_with = "extract_archetype_schema")]
    pub archetype: Option<String>,
    /// When true, also create an uninitialized GraphSheet linked to the extracted DataSheet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_graph: Option<bool>,
}

fn tab_has_non_numeric_cells(tab: &ResultTab) -> bool {
    tab.rows.iter().flatten().any(|cell| matches!(cell, ResultCell::Text(_) | ResultCell::Boolean(_) | ResultCell::ConfidenceInterval { .. }))
}

fn resolve_extracted_table_kind(tab: &ResultTab, raw: Option<&str>) -> Result<TableKind, EngineError> {
    match raw.unwrap_or("auto").trim().to_ascii_lowercase().as_str() {
        "auto" => {
            if tab_has_non_numeric_cells(tab) {
                Ok(TableKind::MultipleVariables)
            } else {
                Ok(TableKind::Column)
            }
        }
        "column" => Ok(TableKind::Column),
        "multiple_variables" | "multivariate" => Ok(TableKind::MultipleVariables),
        "grouped" => Ok(TableKind::Grouped),
        other => Err(bad_input(format!(
            "unsupported `sheet.extractResultTab` archetype `{other}` (expected auto, column, multiple_variables, or grouped)"
        ))),
    }
}

pub(crate) fn exec_sheet_extract_result_tab(ctx: &mut Ctx<'_>, parsed: ExtractResultTabParams) -> Result<CommandOutcome, EngineError> {
    let res_id = parse_sheet_id(&parsed.result_sheet_id)?;

    let (res, tab) = {
        let doc = &ctx.session.doc;
        let res = require_result_sheet(doc, &res_id)?;
        let tab = select_result_tab(res, parsed.tab_id.as_deref())?;
        (res.clone(), tab.clone())
    };

    if tab.rows.is_empty() {
        return Err(EngineError::with_code(ErrorCode::Conflict, format!("result tab `{}` on `{res_id}` has no rows to extract", tab.id))
            .with_remediation("Select a tabular ResultTab with at least one data row."));
    }

    let row_count = tab.rows.len();
    let col_count = tab.rows.iter().map(Vec::len).max().unwrap_or(0).max(tab.column_headers.len()).max(1);
    let target_kind = resolve_extracted_table_kind(&tab, parsed.archetype.as_deref())?;
    let existing_cells = ctx.session.doc.total_allocated_cells()?;
    validate_sheet_and_project_budget(existing_cells, row_count, col_count, 1, 0)?;

    let target_id = allocate_new_sheet_id(&ctx.session.doc, parsed.sheet_id.as_deref(), "data")?;
    let title = match parsed.title.as_deref() {
        Some(t) => {
            let clean = sanitize_title_controls(t);
            validate_title(&clean)?;
            clean
        }
        None => clip_safe_title(&format!("{} - {}", res.title(), tab.title)),
    };

    let archetype = match target_kind {
        TableKind::Column => TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, col_count, row_count)?),
        TableKind::Grouped => TableArchetype::Grouped(GroupedTable::new(SubcolumnMode::RawReplicates(1), col_count, row_count)?),
        TableKind::MultipleVariables => TableArchetype::MultipleVariables(MultipleVariablesTable::new(col_count, row_count)?),
        other => {
            return Err(bad_input(format!("unsupported target archetype `{other:?}` for `sheet.extractResultTab`")));
        }
    };

    let mut sheet = DataSheet::new(target_id.clone(), title.clone(), archetype)?;
    let is_imported_snapshot = res.is_imported()
        || matches!(res.status, ResultStatus::Imported | ResultStatus::ImportedStale)
        || matches!(res.analysis.kind, AnalysisKind::ImportedSnapshot(_));
    let link_kind = if res.analyzable_data.is_some() { InternalLinkKind::AnalyzableResultSheet } else { InternalLinkKind::TerminalResultSheet };
    let link_spec = ImportLinkSpec {
        source: LinkSource::InternalSheet {
            sheet_id: res_id.clone(),
            kind: link_kind,
            tab_id: Some(tab.id.clone()),
            range: SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(1_000_000, 1_000_000, 0)),
        },
        filter: ImportFilterSpec { parse_asterisk_exclusions: false, ..ImportFilterSpec::default() },
        placement: ImportPlacementSpec {
            mode: PlacementMode::Overwrite,
            anchor: CellCoord::new(0, 0, 0),
            propagate_title_header: false,
            skip_contiguous_blanks: false,
            transpose: false,
            ..ImportPlacementSpec::default()
        },
    };
    let opts = ImportPipelineOptions {
        link_id: Some(format!("result-tab-{}-{}", res_id.as_str(), target_id.as_str())),
        provenance_summary: Some(format!("Linked tab `{}` from {}", tab.title, res_id)),
        ..ImportPipelineOptions::default()
    };
    let report = apply_import_link_pipeline(&mut sheet, &link_spec, ImportSourcePayload::InternalResult(&res), &opts, None)?;
    sheet.prune_stale_exclusion_notes();
    sheet.prune_stale_cell_metadata();
    apply_result_tab_metadata_to_sheet(&mut sheet, &tab);
    let mut warnings = Vec::new();
    if is_imported_snapshot {
        // Imported snapshots cannot supply reactive DAG inputs (`check_upstream_result_status`), so
        // extract them as static copies with explicit provenance and no live `LinkedDataRegion`.
        sheet.linked_regions.clear();
        sheet.origin = res.origin.clone().or_else(|| match &res.provenance {
            ResultProvenance::Imported { source_format, .. } => SheetOrigin::new(res_id.as_str(), source_format, "").ok(),
            ResultProvenance::Computed => None,
        });
        warnings.push(format!("extracted imported result snapshot `{res_id}` as a static copy without a live link"));
    }

    let mut reserved = HashSet::new();
    reserved.insert(target_id.as_str().to_owned());
    let new_graph = if parsed.auto_graph.unwrap_or(false) {
        let gid = next_unique_id_with_reserved(&ctx.session.doc, "graph", &reserved)?;
        Some(GraphSheet::new_uninitialized_for_data(gid, &sheet)?)
    } else {
        None
    };
    let graph_id = new_graph.as_ref().map(|g| g.id.as_str().to_owned());

    validate_project_cells(existing_cells, sheet.archetype.allocated_cell_slots())?;
    ctx.session.doc.add_data_sheet(sheet)?;
    if let Some(graph) = new_graph {
        ctx.session.doc.add_graph_sheet(graph)?;
    }
    let _ = crate::dag::topological_order(&ctx.session.doc)?;

    let mut outcome = CommandOutcome::mutated(
        "sheet.extractResultTab",
        format!("extracted tab `{}` from `{res_id}` into `{target_id}`", tab.id),
        json!({
            "sheet_id": target_id.as_str(),
            "title": title,
            "result_sheet_id": res_id.as_str(),
            "tab_id": tab.id,
            "tab_title": tab.title,
            "archetype": target_kind,
            "rows_placed": report.rows_placed,
            "cols_placed": report.cols_placed,
            "graph_sheet_id": graph_id,
            "linked": !is_imported_snapshot,
            "static_copy": is_imported_snapshot,
        }),
    );
    outcome.warnings = warnings;
    Ok(outcome)
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ClearOriginParams {
    /// Target sheet ID whose origin badge should be cleared (mutually exclusive with `source_label`).
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet_id: Option<String>,
    /// When true alongside `sheet_id`, clear origin badges on every sheet sharing that sheet's `source_label` (default false).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub all_from_same_source: Option<bool>,
    /// Clear origin badges on every sheet whose `origin.source_label` equals this filename (mutually exclusive with `sheet_id`).
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_label: Option<String>,
}

fn find_sheet_origin_label(doc: &ProjectDocument, id: &SheetId) -> Option<String> {
    doc.data_sheet(id)
        .and_then(|s| s.origin.as_ref())
        .or_else(|| doc.info_sheet(id).and_then(|s| s.origin.as_ref()))
        .or_else(|| doc.result_sheet(id).and_then(|s| s.origin.as_ref()))
        .or_else(|| doc.graph_sheet(id).and_then(|s| s.origin.as_ref()))
        .or_else(|| doc.layout_sheet(id).and_then(|s| s.origin.as_ref()))
        .map(|o| o.source_label.clone())
}

fn clear_single_sheet_origin(doc: &mut ProjectDocument, id: &SheetId) -> Option<String> {
    if let Some(ds) = doc.data_sheet_mut(id) {
        return ds.origin.take().map(|o| o.source_label);
    }
    if let Some(info) = doc.info_sheet_mut(id) {
        return info.origin.take().map(|o| o.source_label);
    }
    if let Some(rs) = doc.result_sheet_mut(id) {
        return rs.origin.take().map(|o| o.source_label);
    }
    if let Some(gs) = doc.graph_sheet_mut(id) {
        return gs.origin.take().map(|o| o.source_label);
    }
    if let Some(ls) = doc.layout_sheet_mut(id) {
        return ls.origin.take().map(|o| o.source_label);
    }
    None
}

fn clear_all_origins_matching_source(doc: &mut ProjectDocument, label: &str) -> Vec<String> {
    let mut cleared = Vec::new();
    for ds in &mut doc.data_sheets {
        if !ds.frozen && ds.origin.as_ref().is_some_and(|o| o.source_label == label) {
            ds.origin = None;
            cleared.push(ds.id.as_str().to_owned());
        }
    }
    for info in &mut doc.info_sheets {
        if info.origin.as_ref().is_some_and(|o| o.source_label == label) {
            info.origin = None;
            cleared.push(info.id.as_str().to_owned());
        }
    }
    for rs in &mut doc.result_sheets {
        if !rs.frozen && rs.origin.as_ref().is_some_and(|o| o.source_label == label) {
            rs.origin = None;
            cleared.push(rs.id.as_str().to_owned());
        }
    }
    for gs in &mut doc.graph_sheets {
        if gs.origin.as_ref().is_some_and(|o| o.source_label == label) {
            gs.origin = None;
            cleared.push(gs.id.as_str().to_owned());
        }
    }
    for ls in &mut doc.layout_sheets {
        if ls.origin.as_ref().is_some_and(|o| o.source_label == label) {
            ls.origin = None;
            cleared.push(ls.id.as_str().to_owned());
        }
    }
    cleared
}

pub(crate) fn exec_sheet_clear_origin(ctx: &mut Ctx<'_>, parsed: ClearOriginParams) -> Result<CommandOutcome, EngineError> {
    let all_from_same_source = parsed.all_from_same_source.unwrap_or(false);

    if parsed.sheet_id.is_some() && parsed.source_label.is_some() {
        return Err(bad_input("sheet.clearOrigin accepts either `sheet_id` or `source_label`, not both")
            .with_remediation("Provide `sheet_id` (optionally with `all_from_same_source: true`) or `source_label`."));
    }

    let (cleared_ids, cleared_label): (Vec<String>, Option<String>) = if let Some(ref raw_label) = parsed.source_label {
        if parsed.all_from_same_source.is_some() {
            return Err(bad_input_ptr(
                "/all_from_same_source",
                "`all_from_same_source` applies only when targeting by `sheet_id`, not `source_label`",
            ));
        }
        let label = raw_label.trim();
        if label.is_empty() {
            return Err(bad_input_ptr("/source_label", "sheet.clearOrigin `source_label` must not be empty"));
        }
        validate_title(label)?;
        let cleared = clear_all_origins_matching_source(&mut ctx.session.doc, label);
        (cleared, Some(label.to_owned()))
    } else if let Some(ref raw_id) = parsed.sheet_id {
        let sid = parse_sheet_id(raw_id)?;
        if !sheet_id_exists(&ctx.session.doc, &sid) {
            return Err(EngineError::from(DocError::SheetNotFound { sheet_id: sid }));
        }
        if ctx.session.doc.is_sheet_frozen(&sid) {
            return Err(EngineError::with_code(ErrorCode::FrozenSheet, format!("sheet `{sid}` is frozen and cannot clear its origin badge"))
                .with_remediation("Unfreeze the sheet via `sheet.unfreeze` before clearing its origin badge."));
        }
        if all_from_same_source {
            match find_sheet_origin_label(&ctx.session.doc, &sid) {
                Some(label) => {
                    let cleared = clear_all_origins_matching_source(&mut ctx.session.doc, &label);
                    (cleared, Some(label))
                }
                None => (Vec::new(), None),
            }
        } else {
            match clear_single_sheet_origin(&mut ctx.session.doc, &sid) {
                Some(label) => (vec![sid.as_str().to_owned()], Some(label)),
                None => (Vec::new(), None),
            }
        }
    } else {
        return Err(bad_input("sheet.clearOrigin requires `sheet_id` or `source_label`")
            .with_remediation("Pass a target `sheet_id` or `source_label` to clear origin badges."));
    };

    let cleared_count = cleared_ids.len();
    let payload = json!({
        "cleared_count": cleared_count,
        "cleared_sheet_ids": cleared_ids,
        "source_label": cleared_label,
    });
    if cleared_count == 0 {
        Ok(CommandOutcome::read_only("sheet.clearOrigin", "no origin badges to clear", payload))
    } else {
        Ok(CommandOutcome::mutated("sheet.clearOrigin", format!("cleared origin badge on {cleared_count} sheet(s)"), payload))
    }
}
