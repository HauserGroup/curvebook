//! Sheet creation, renaming, deletion, duplication, pipeline cloning, freezing, reordering, and selection commands.

use std::collections::{BTreeSet, HashMap, HashSet};

use curvebook_doc::ids::{MAX_FLOATING_NOTE_BODY_BYTES, MAX_FLOATING_NOTES_PER_SHEET};
use curvebook_doc::{
    AnalysisKind, CellCoord, CloneDataSheetOptions, ColumnDesignHint, ColumnTable, ContingencyTable, DataSheet, DocError, ErrorCode, FloatingNote,
    GraphAnnotation, GraphSheet, GroupedTable, HookSource, ImportFilterSpec, ImportLinkSpec, ImportPlacementSpec, InfoSheet, InternalLinkKind,
    LayoutItem, LayoutSheet, LinkSource, MultipleVariablesTable, NestedTable, NoteId, PartsOfWholeTable, PlacementMode, ProjectDocument, RectPt,
    ResultCell, ResultSheet, ResultStatus, ResultTab, SheetCellRange, SheetFolderKind, SheetId, SheetSection, SubcolumnMode, SurvivalTable,
    TableArchetype, TableKind, VariableRole, XColumnMode, XyTable, extract_template_hooks, validate_cell_grid, validate_data_sets,
    validate_project_cells, validate_rows, validate_sheet_cells, validate_subcolumns, validate_title,
};
use curvebook_palette::Rgba8;
use curvebook_transform::{ImportPipelineOptions, ImportSourcePayload, apply_import_link_pipeline};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::cmd::graph::parse_rgba8;
use crate::cmd::helpers::{
    always_enabled, apply_result_tab_metadata_to_sheet, bad_input, bad_input_ptr, clip_safe_title, ensure_sheet_not_frozen, has_result_sheet,
    link_data_sheet_to_info, parse_color_string, parse_sheet_id, remap_analysis_hooks, remap_graph_spec_references, remap_layout_spec_references,
    require_data_sheet_mut, require_result_sheet, sanitize_title_controls, select_result_tab, sheet_id_exists, sync_info_linked_data_sheets,
};
use crate::cmd::params::{NonEmptyStrSchema, command_schema, command_schema_with_aliases, parse_params};
use crate::cmd::project::{RecalcSummary, recalculate_dirty_with_links};
use crate::cmd::{CommandGroup, CommandSpec, Ctx, Effects, command_specs};
use crate::{CommandOutcome, EngineError};

fn next_unique_id_with_reserved(doc: &ProjectDocument, base: &str, reserved: &HashSet<String>) -> Result<SheetId, EngineError> {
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

fn next_unique_sheet_id_hyphen(doc: &ProjectDocument, prefix: &str) -> Result<SheetId, EngineError> {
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

fn create_data_schema() -> Value {
    // Retained until Stage 4 retires r16_5_cli_and_callers.rs
    command_schema_with_aliases::<CreateDataParams>(&[("kind", &["archetype"])])
}

fn parse_table_kind(raw: &str) -> Result<TableKind, EngineError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "xy" => Ok(TableKind::Xy),
        "column" | "col" => Ok(TableKind::Column),
        "grouped" | "group" => Ok(TableKind::Grouped),
        "contingency" => Ok(TableKind::Contingency),
        "survival" | "kaplan_meier" | "kaplanmeier" => Ok(TableKind::Survival),
        "parts_of_whole" | "partsofwhole" | "parts-of-whole" | "pie" => Ok(TableKind::PartsOfWhole),
        "multiple_variables" | "multiplevariables" | "multiple-variables" | "multi" | "multivariate" => Ok(TableKind::MultipleVariables),
        "nested" => Ok(TableKind::Nested),
        other => Err(bad_input(format!("unsupported table archetype `{other}`"))
            .with_remediation("Use one of: xy, column, grouped, contingency, survival, parts_of_whole, multiple_variables, nested.")),
    }
}

fn parse_subcolumn_mode(raw: Option<&Value>, replicates: usize) -> Result<SubcolumnMode, EngineError> {
    let Some(val) = raw else {
        return Ok(if replicates <= 1 { SubcolumnMode::Single } else { SubcolumnMode::RawReplicates(replicates) });
    };
    if val.is_null() {
        return Ok(if replicates <= 1 { SubcolumnMode::Single } else { SubcolumnMode::RawReplicates(replicates) });
    }
    if let Some(s) = val.as_str() {
        return match s.trim().to_ascii_lowercase().as_str() {
            "single" => Ok(SubcolumnMode::Single),
            "raw" | "raw_replicates" | "rawreplicates" | "replicate" | "replicates" => {
                Ok(if replicates <= 1 { SubcolumnMode::Single } else { SubcolumnMode::RawReplicates(replicates) })
            }
            "mean_sd" | "meansd" => Ok(SubcolumnMode::MeanSd),
            "mean_sem" | "meansem" => Ok(SubcolumnMode::MeanSem),
            "mean_sd_n" | "meansdn" => Ok(SubcolumnMode::MeanSdN),
            "mean_sem_n" | "meansemn" => Ok(SubcolumnMode::MeanSemN),
            "mean_cv" | "mean_cv_n" | "meancvn" => Ok(SubcolumnMode::MeanCvN),
            "mean_low_high" | "meanlowhigh" => Ok(SubcolumnMode::MeanLowHigh),
            "upper_lower" | "upper_lower_limits" | "upperlowerlimits" | "mean_upper_lower" | "meanupperlower" => Ok(SubcolumnMode::UpperLowerLimits),
            "median_iqr" | "medianiqr" => Ok(SubcolumnMode::MedianIqr),
            other => Err(bad_input(format!("unsupported subcolumn mode `{other}`"))),
        };
    }
    serde_json::from_value::<SubcolumnMode>(val.clone()).map_err(|err| bad_input(format!("invalid subcolumn_mode: {err}")))
}

fn parse_column_design_hint(raw: Option<&Value>) -> Result<ColumnDesignHint, EngineError> {
    let Some(val) = raw else {
        return Ok(ColumnDesignHint::UnpairedReplicates);
    };
    if val.is_null() {
        return Ok(ColumnDesignHint::UnpairedReplicates);
    }
    if let Some(s) = val.as_str() {
        return match s.trim().to_ascii_lowercase().as_str() {
            "unpaired" | "unpaired_replicates" | "unpairedreplicates" => Ok(ColumnDesignHint::UnpairedReplicates),
            "paired" | "repeated" | "paired_repeated_measures" | "pairedrepeatedmeasures" => Ok(ColumnDesignHint::PairedRepeatedMeasures),
            "precomputed" | "precomputed_error" | "precomputederror" => Ok(ColumnDesignHint::PrecomputedError),
            other => Err(bad_input(format!("unsupported design_hint `{other}`"))),
        };
    }
    serde_json::from_value::<ColumnDesignHint>(val.clone()).map_err(|err| bad_input(format!("invalid design_hint: {err}")))
}

fn parse_x_mode(raw: Option<&Value>) -> Result<XColumnMode, EngineError> {
    let Some(val) = raw else {
        return Ok(XColumnMode::default());
    };
    if val.is_null() {
        return Ok(XColumnMode::default());
    }
    if let Some(s) = val.as_str() {
        return match s.trim().to_ascii_lowercase().as_str() {
            "numbers" | "numeric" => Ok(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }),
            "date" | "time" | "elapsed" | "date_or_elapsed_time" | "dateorelapsedtime" => {
                Ok(XColumnMode::DateOrElapsedTime { unit_label: String::from("Time") })
            }
            "sequence" | "generated" | "generated_sequence" => {
                Ok(XColumnMode::GeneratedSequence { start: 0.0, step: 1.0, progression: curvebook_doc::SequenceProgression::Arithmetic })
            }
            other => Err(bad_input(format!("unsupported x_mode `{other}`"))),
        };
    }
    serde_json::from_value::<XColumnMode>(val.clone()).map_err(|err| bad_input(format!("invalid x_mode: {err}")))
}

fn parse_variable_role(raw: &str) -> Result<VariableRole, EngineError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "continuous" | "numeric" | "number" => Ok(VariableRole::Continuous),
        "categorical" | "category" | "factor" => Ok(VariableRole::Categorical),
        "label" | "identifier" | "id" | "text" => Ok(VariableRole::Label),
        "calculated" | "formula" => Ok(VariableRole::Calculated),
        other => Err(bad_input(format!("unsupported variable role `{other}`"))),
    }
}

fn document_used_cells(doc: &ProjectDocument) -> usize {
    doc.data_sheets.iter().fold(0usize, |acc, sheet| acc.saturating_add(sheet.archetype.allocated_cell_slots()))
}

fn validate_sheet_and_project_budget(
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

fn projected_cloned_sheet_cells(arch: &TableArchetype, override_replicates: Option<usize>) -> Result<usize, DocError> {
    if let Some(n) = override_replicates {
        validate_subcolumns(n)?;
        return match arch {
            TableArchetype::Xy(t) => {
                let rows = t.x_cells.len().max(t.data_sets.first().map_or(0, |d| d.cells.len()));
                validate_cell_grid(rows, t.data_sets.len(), n, t.x_mode.subcolumn_count())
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

fn build_archetype_from_params(parsed: &CreateDataParams, existing_cells: usize) -> Result<TableArchetype, EngineError> {
    let kind = parse_table_kind(parsed.kind.as_deref().unwrap_or("xy"))?;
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
    let replicates = parsed.replicates.unwrap_or(if kind == TableKind::Nested { 3 } else { 1 });

    match kind {
        TableKind::Xy => {
            let submode = parse_subcolumn_mode(parsed.subcolumn_mode.as_ref(), replicates)?;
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
            let design = parse_column_design_hint(parsed.design_hint.as_ref())?;
            let col = if parsed.subcolumn_mode.is_some() || replicates > 1 {
                let submode = parse_subcolumn_mode(parsed.subcolumn_mode.as_ref(), replicates)?;
                validate_sheet_and_project_budget(existing_cells, rows, cols, submode.subcolumn_count(), 0)?;
                ColumnTable::new_with_subcolumns(design, submode, cols, rows)?
            } else {
                validate_sheet_and_project_budget(existing_cells, rows, cols, 1, 0)?;
                ColumnTable::new(design, cols, rows)?
            };
            Ok(TableArchetype::Column(col))
        }
        TableKind::Grouped => {
            let submode = parse_subcolumn_mode(parsed.subcolumn_mode.as_ref(), replicates)?;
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
            validate_sheet_and_project_budget(existing_cells, rows, cols, 1, 0)?;
            Ok(TableArchetype::PartsOfWhole(PartsOfWholeTable::new(cols, rows)?))
        }
        TableKind::MultipleVariables => build_multivariate_archetype(cols, rows, parsed.variables.as_deref(), existing_cells),
        TableKind::Nested => {
            validate_subcolumns(replicates)?;
            validate_sheet_and_project_budget(existing_cells, rows, cols, replicates, 0)?;
            Ok(TableArchetype::Nested(NestedTable::new(cols, replicates, rows)?))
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

fn provision_paired_info_sheet(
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
        let info_title = format!("{data_title} Info");
        validate_title(&info_title)?;
        let info = InfoSheet::new_preseeded(iid.clone(), info_title)?;
        reserved.insert(iid.as_str().to_owned());
        return Ok((iid, Some(info)));
    }
    let iid = next_unique_id_with_reserved(doc, &format!("info-{}", data_id.as_str()), reserved)?;
    let info_title = format!("{data_title} Info");
    validate_title(&info_title)?;
    let info = InfoSheet::new_preseeded(iid.clone(), info_title)?;
    reserved.insert(iid.as_str().to_owned());
    Ok((iid, Some(info)))
}

fn run_sheet_create_data(ctx: &mut Ctx<'_>, params: Value) -> Result<CommandOutcome, EngineError> {
    let parsed: CreateDataParams = parse_params(&create_data_schema(), params)?;
    exec_sheet_create_data(ctx, parsed)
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
    let existing_cells = document_used_cells(&ctx.session.doc);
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

fn rename_sheet_schema() -> Value {
    // Retained until Stage 4 retires r16_5_cli_and_callers.rs
    command_schema_with_aliases::<RenameSheetParams>(&[("sheet_id", &["id"]), ("title", &["new_title"])])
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
            if rs.analysis.source_sheet_id.as_ref() != Some(&src_id) || rs.analysis.custom_title.is_some() {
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

fn run_sheet_rename(ctx: &mut Ctx<'_>, params: Value) -> Result<CommandOutcome, EngineError> {
    let parsed: RenameSheetParams = parse_params(&rename_sheet_schema(), params)?;
    exec_sheet_rename(ctx, parsed)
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
            let _ = recalculate_dirty_with_links(&mut ctx.session.doc, std::slice::from_ref(&id), None, Some(ctx.cancelled))?;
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
                let prev = rs.title().to_owned();
                rs.analysis.set_custom_title(Some(title.clone()))?;
                prev
            };
            cascaded_sheet_ids = propagate_auto_titles_on_rename(&mut ctx.session.doc, &id, &old_title, &title);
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

    Ok(CommandOutcome::mutated(
        "sheet.rename",
        "renamed sheet",
        json!({
            "sheet_id": id.as_str(),
            "title": title,
            "section": format!("{section:?}"),
            "cascaded_sheet_ids": cascaded_sheet_ids,
        }),
    ))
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

/// Return the exact set of additional sheets deleted alongside `root_id` by
/// `sheet.delete { sheet_id: root_id, cascade: true }`, in deterministic document order.
///
/// Includes downstream results, linked-region data sheets, dependent graphs, and unshared
/// paired Info sheets, while excluding `root_id` itself and surviving layouts or graphs whose
/// references are merely detached.
#[must_use]
pub fn preview_sheet_delete_dependents(doc: &ProjectDocument, root_id: &SheetId) -> Vec<SheetId> {
    let Some(section) = doc.sheet_section(root_id) else {
        return Vec::new();
    };
    if !matches!(section, SheetSection::Data | SheetSection::Analyses) {
        return Vec::new();
    }
    let mut to_delete: HashSet<SheetId> = HashSet::new();
    to_delete.insert(root_id.clone());
    collect_downstream_for_delete(doc, root_id, true, &mut to_delete);
    to_delete.remove(root_id);
    if to_delete.is_empty() {
        return Vec::new();
    }
    doc.data_sheets
        .iter()
        .map(|s| &s.id)
        .chain(doc.info_sheets.iter().map(|s| &s.id))
        .chain(doc.result_sheets.iter().map(|s| &s.id))
        .chain(doc.graph_sheets.iter().map(|s| &s.id))
        .chain(doc.layout_sheets.iter().map(|s| &s.id))
        .filter(|id| to_delete.contains(*id))
        .cloned()
        .collect()
}

fn run_sheet_delete(ctx: &mut Ctx<'_>, params: Value) -> Result<CommandOutcome, EngineError> {
    let parsed: DeleteSheetParams = parse_params(&command_schema::<DeleteSheetParams>(), params)?;
    exec_sheet_delete(ctx, parsed)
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
        collect_downstream_for_delete(&ctx.session.doc, &id, parsed.cascade == Some(true), &mut to_delete);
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
    let deleted_ids = prune_deleted_sheets(&mut ctx.session.doc, &to_delete);
    if deleted_any_info || matches!(section, SheetSection::Data | SheetSection::Analyses) {
        let _ = recalculate_dirty_with_links(&mut ctx.session.doc, &surviving_dependents, None, Some(ctx.cancelled))?;
    }

    Ok(CommandOutcome::mutated(
        "sheet.delete",
        "deleted sheet",
        json!({
            "sheet_id": id.as_str(),
            "deleted_ids": deleted_ids,
        }),
    ))
}

fn prune_deleted_sheets(doc: &mut ProjectDocument, to_delete: &HashSet<SheetId>) -> Vec<String> {
    let mut deleted_ids: Vec<String> = to_delete.iter().map(|sid| sid.as_str().to_owned()).collect();
    deleted_ids.sort();

    doc.data_sheets.retain(|ds| !to_delete.contains(&ds.id));
    doc.info_sheets.retain(|info| !to_delete.contains(&info.id));
    doc.result_sheets.retain(|rs| !to_delete.contains(&rs.id));
    doc.graph_sheets.retain(|gs| !to_delete.contains(&gs.id));
    doc.layout_sheets.retain(|ls| !to_delete.contains(&ls.id));

    for ds in &mut doc.data_sheets {
        if ds.info_sheet_id.as_ref().is_some_and(|iid| to_delete.contains(iid)) {
            ds.info_sheet_id = None;
        }
        ds.linked_regions.retain(|r| r.spec.source.upstream_sheet_id().is_none_or(|up| !to_delete.contains(up)));
    }
    sync_info_linked_data_sheets(doc, to_delete);
    for rs in &mut doc.result_sheets {
        if let AnalysisKind::PowerAnalysis(p) = &mut rs.analysis.kind
            && p.info_sheet_id.as_ref().is_some_and(|iid| to_delete.contains(iid))
        {
            p.info_sheet_id = None;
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
        ls.spec.items.retain(|item| match item {
            LayoutItem::LiveGraph { graph_sheet_id, .. } => !to_delete.contains(graph_sheet_id),
            LayoutItem::LiveTable { source_sheet_id, .. } => !to_delete.contains(source_sheet_id),
            LayoutItem::TextCallout { .. } | LayoutItem::EmbeddedImage { .. } => true,
        });
    }
    if doc.active_sheet_id.as_ref().is_some_and(|sid| to_delete.contains(sid)) {
        doc.active_sheet_id = None;
    }
    if doc.family_anchor_sheet_id.as_ref().is_some_and(|sid| to_delete.contains(sid)) {
        doc.family_anchor_sheet_id = None;
    }
    deleted_ids
}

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

fn allocate_new_sheet_id(doc: &ProjectDocument, explicit: Option<&str>, fallback_prefix: &str) -> Result<SheetId, EngineError> {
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

fn run_sheet_duplicate(ctx: &mut Ctx<'_>, params: Value) -> Result<CommandOutcome, EngineError> {
    let parsed: DuplicateSheetParams = parse_params(&command_schema::<DuplicateSheetParams>(), params)?;
    exec_sheet_duplicate(ctx, parsed)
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

    match section {
        SheetSection::Data => {
            let existing_cells = document_used_cells(&ctx.session.doc);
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
            let title = parsed.title.unwrap_or_else(|| format!("{} (Copy)", copy.title));
            validate_title(&title)?;
            copy.title = title;
            copy.frozen = parsed.frozen.unwrap_or(false);
            let linked_info = copy.info_sheet_id.clone();
            ctx.session.doc.add_data_sheet(copy)?;
            if let Some(ref iid) = linked_info {
                link_data_sheet_to_info(&mut ctx.session.doc, iid, &new_id);
            }
            let _ = recalculate_dirty_with_links(&mut ctx.session.doc, std::slice::from_ref(&new_id), None, Some(ctx.cancelled))?;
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
            let title = parsed.title.unwrap_or_else(|| format!("{} (Copy)", copy.title));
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
            let title = parsed.title.unwrap_or_else(|| format!("{} (Copy)", copy.analysis.effective_title()));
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
            let title = parsed.title.unwrap_or_else(|| format!("{} (Copy)", copy.title));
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
            let title = parsed.title.unwrap_or_else(|| format!("{} (Copy)", copy.title));
            validate_title(&title)?;
            copy.title = title;
            ctx.session.doc.add_layout_sheet(copy)?;
        }
    }

    ctx.session.doc.select_in_navigator(&new_id)?;
    Ok(CommandOutcome::mutated(
        "sheet.duplicate",
        "duplicated sheet",
        json!({
            "source_sheet_id": id.as_str(),
            "sheet_id": new_id.as_str(),
            "section": format!("{section:?}"),
        }),
    ))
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
    clone_analyses: bool,
    clone_graphs: bool,
    clone_layouts: bool,
    clear_results: bool,
}

fn resolve_family_root_data_id(doc: &ProjectDocument, raw_id: &SheetId) -> Result<SheetId, EngineError> {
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
    req: &FamilyCloneOptions<'_>,
    cancelled: &std::sync::atomic::AtomicBool,
) -> Result<CommandOutcome, EngineError> {
    let raw_id = parse_sheet_id(req.raw_sheet_id)?;
    let root_data_id = resolve_family_root_data_id(doc, &raw_id)?;
    let existing_cells = document_used_cells(doc);
    let src_ds = {
        let src_ref = doc
            .data_sheet(&root_data_id)
            .ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("data sheet `{}` not found", root_data_id.as_str())))?;
        let projected_cells = projected_cloned_sheet_cells(&src_ref.archetype, req.override_replicates)?;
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

    let new_title = req.title.map_or_else(|| format!("{} ({})", src_ds.title, req.suffix_label), str::to_owned);
    let clone_opts = CloneDataSheetOptions {
        title: new_title.clone(),
        keep_x_values: req.keep_x_values,
        clear_y_values: req.clear_y_values,
        clear_column_titles: req.clear_column_titles,
        clear_row_titles: req.clear_row_titles,
        override_replicates: req.override_replicates,
    };
    let mut cloned_ds = src_ds.clone_structure(new_data_id.clone(), &clone_opts)?;

    let mut id_map: HashMap<SheetId, SheetId> = HashMap::new();
    id_map.insert(root_data_id.clone(), new_data_id.clone());

    let new_info_id = clone_paired_info(doc, &src_ds, &mut cloned_ds, &mut reserved, id_prefix, req.prefix.is_some())?;
    if let (Some(old_info), Some(new_info)) = (&src_ds.info_sheet_id, &new_info_id) {
        id_map.insert(old_info.clone(), new_info.clone());
    }
    doc.add_data_sheet(cloned_ds)?;

    let result_ids = if req.clone_analyses {
        clone_downstream_results(doc, &mut id_map, &mut reserved, id_prefix, req.clear_results, req.suffix_label)?
    } else {
        Vec::new()
    };
    let graph_ids =
        if req.clone_graphs { clone_downstream_graphs(doc, &mut id_map, &mut reserved, id_prefix, req.suffix_label)? } else { Vec::new() };
    let layout_ids = if req.clone_layouts { clone_downstream_layouts(doc, &id_map, &mut reserved, id_prefix, req.suffix_label)? } else { Vec::new() };

    if !req.clear_results {
        let dirty_seeds: Vec<SheetId> = id_map.values().cloned().collect();
        let _ = recalculate_dirty_with_links(doc, &dirty_seeds, None, Some(cancelled))?;
    }
    doc.select_in_navigator(&new_data_id)?;

    Ok(CommandOutcome::mutated(
        req.command_id,
        "cloned sheet pipeline",
        json!({
            "source_sheet_id": root_data_id.as_str(),
            "sheet_id": new_data_id.as_str(),
            "title": new_title,
            "info_sheet_id": new_info_id.as_ref().map(SheetId::as_str),
            "result_sheet_ids": result_ids,
            "graph_sheet_ids": graph_ids,
            "layout_sheet_ids": layout_ids,
        }),
    ))
}

fn clone_paired_info(
    doc: &mut ProjectDocument,
    src_ds: &DataSheet,
    cloned_ds: &mut DataSheet,
    reserved: &mut HashSet<String>,
    id_prefix: &str,
    has_custom_prefix: bool,
) -> Result<Option<SheetId>, EngineError> {
    let Some(ref src_info_id) = src_ds.info_sheet_id else {
        cloned_ds.info_sheet_id = None;
        return Ok(None);
    };
    let Some(mut cloned_info) = doc.info_sheet(src_info_id).cloned() else {
        cloned_ds.info_sheet_id = None;
        return Ok(None);
    };
    let candidate = if has_custom_prefix { format!("{id_prefix}-info") } else { format!("info-{}", cloned_ds.id.as_str()) };
    let new_info_id = next_unique_id_with_reserved(doc, &candidate, reserved)?;
    reserved.insert(new_info_id.as_str().to_owned());
    cloned_info.id = new_info_id.clone();
    cloned_info.origin = None;
    cloned_info.linked_data_sheets = vec![cloned_ds.id.clone()];
    let info_title = format!("{} Info", cloned_ds.title);
    validate_title(&info_title)?;
    cloned_info.title = info_title;
    let info_remap = HashMap::from([(src_info_id.clone(), new_info_id.clone())]);
    crate::cmd::helpers::remap_inline_hook_tokens(&mut cloned_info.notes_markdown, &info_remap);
    for note in &mut cloned_info.floating_notes {
        crate::cmd::helpers::remap_inline_hook_tokens(&mut note.body_markdown, &info_remap);
    }
    doc.add_info_sheet(cloned_info)?;
    cloned_ds.info_sheet_id = Some(new_info_id.clone());
    Ok(Some(new_info_id))
}

fn clone_downstream_results(
    doc: &mut ProjectDocument,
    id_map: &mut HashMap<SheetId, SheetId>,
    reserved: &mut HashSet<String>,
    id_prefix: &str,
    clear_results: bool,
    suffix_label: &str,
) -> Result<Vec<String>, EngineError> {
    let mut created = Vec::new();
    let original_results = doc.result_sheets.clone();
    loop {
        let mut progress = false;
        for rs in &original_results {
            if rs.is_imported() || id_map.contains_key(&rs.id) || !rs.analysis.source_sheet_id.as_ref().is_some_and(|src| id_map.contains_key(src)) {
                continue;
            }
            let new_res_id = next_unique_id_with_reserved(doc, &format!("{id_prefix}-res"), reserved)?;
            reserved.insert(new_res_id.as_str().to_owned());
            let new_rs = remap_result_sheet(rs.clone(), new_res_id.clone(), id_map, clear_results, suffix_label)?;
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
            remap_analysis_hooks(&mut rs.analysis, id_map);
        }
    }
    Ok(created)
}

fn remap_result_sheet(
    mut res: ResultSheet,
    new_id: SheetId,
    id_map: &HashMap<SheetId, SheetId>,
    clear_results: bool,
    suffix_label: &str,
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
    let next_title = if let Some(custom) = res.analysis.custom_title.take() {
        format!("{custom} ({suffix_label})")
    } else {
        format!("{orig_title} ({suffix_label})")
    };
    validate_title(&next_title)?;
    res.analysis.custom_title = Some(next_title);
    remap_analysis_hooks(&mut res.analysis, id_map);
    for outlier in &mut res.eliminated_outliers {
        if let Some(mapped) = id_map.get(&outlier.sheet_id) {
            outlier.sheet_id = mapped.clone();
        }
    }
    if clear_results {
        res.status = ResultStatus::Dirty;
        res.analyzable_data = None;
        res.tabs.clear();
        res.scalars.clear();
        res.pairwise_comparisons.clear();
        res.fitted_curves.clear();
        res.eliminated_outliers.clear();
        res.checklist.clear();
        res.cell_details.clear();
        res.observation_accounting = None;
    } else if let Some(analyzable) = &mut res.analyzable_data {
        analyzable.id = res.id.clone();
    }
    Ok(res)
}

fn text_hooks_any_sheet(text: &str, id_map: &HashMap<SheetId, SheetId>) -> bool {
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

fn graph_references_family(gs: &GraphSheet, id_map: &HashMap<SheetId, SheetId>) -> bool {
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

fn clone_downstream_graphs(
    doc: &mut ProjectDocument,
    id_map: &mut HashMap<SheetId, SheetId>,
    reserved: &mut HashSet<String>,
    id_prefix: &str,
    suffix_label: &str,
) -> Result<Vec<String>, EngineError> {
    let mut created = Vec::new();
    let original_graphs = doc.graph_sheets.clone();
    for gs in &original_graphs {
        if !graph_references_family(gs, id_map) {
            continue;
        }
        let new_graph_id = next_unique_id_with_reserved(doc, &format!("{id_prefix}-graph"), reserved)?;
        reserved.insert(new_graph_id.as_str().to_owned());
        let mut cloned = gs.clone();
        cloned.id = new_graph_id.clone();
        cloned.origin = None;
        let next_title = format!("{} ({suffix_label})", gs.title);
        validate_title(&next_title)?;
        cloned.title = next_title;
        remap_graph_spec_references(&mut cloned.spec, id_map);
        for note in &mut cloned.floating_notes {
            crate::cmd::helpers::remap_inline_hook_tokens(&mut note.body_markdown, id_map);
        }
        id_map.insert(gs.id.clone(), new_graph_id.clone());
        created.push(new_graph_id.as_str().to_owned());
        doc.add_graph_sheet(cloned)?;
    }
    Ok(created)
}

fn clone_downstream_layouts(
    doc: &mut ProjectDocument,
    id_map: &HashMap<SheetId, SheetId>,
    reserved: &mut HashSet<String>,
    id_prefix: &str,
    suffix_label: &str,
) -> Result<Vec<String>, EngineError> {
    let mut created = Vec::new();
    let original_layouts = doc.layout_sheets.clone();
    for ls in &original_layouts {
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
        let next_title = format!("{} ({suffix_label})", ls.title);
        validate_title(&next_title)?;
        cloned.title = next_title;
        remap_layout_spec_references(&mut cloned.spec, id_map);
        for note in &mut cloned.floating_notes {
            crate::cmd::helpers::remap_inline_hook_tokens(&mut note.body_markdown, id_map);
        }
        created.push(new_layout_id.as_str().to_owned());
        doc.add_layout_sheet(cloned)?;
    }
    Ok(created)
}

fn run_sheet_duplicate_family(ctx: &mut Ctx<'_>, params: Value) -> Result<CommandOutcome, EngineError> {
    let parsed: DuplicateFamilyParams = parse_params(&command_schema::<DuplicateFamilyParams>(), params)?;
    exec_sheet_duplicate_family(ctx, parsed)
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
        clone_analyses: true,
        clone_graphs: true,
        clone_layouts: true,
        clear_results: clear_data,
    };
    clone_family_into_doc(&mut ctx.session.doc, &req, ctx.cancelled)
}

fn run_sheet_clone_pipeline(ctx: &mut Ctx<'_>, params: Value) -> Result<CommandOutcome, EngineError> {
    let parsed: ClonePipelineParams = parse_params(&command_schema::<ClonePipelineParams>(), params)?;
    exec_sheet_clone_pipeline(ctx, parsed)
}

pub(crate) fn exec_sheet_clone_pipeline(ctx: &mut Ctx<'_>, parsed: ClonePipelineParams) -> Result<CommandOutcome, EngineError> {
    let (keep_x, clear_y) = match parsed.clear_data {
        Some(clear_all) => (!clear_all, clear_all),
        None => (parsed.keep_x_values.unwrap_or(true), parsed.clear_y_values.unwrap_or(true)),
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
        clone_analyses: parsed.clone_analyses.unwrap_or(true),
        clone_graphs: parsed.clone_graphs.unwrap_or(true),
        clone_layouts: parsed.clone_layouts.unwrap_or(true),
        clear_results: parsed.clear_results.unwrap_or(clear_y),
    };
    clone_family_into_doc(&mut ctx.session.doc, &req, ctx.cancelled)
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SheetIdParams {
    /// Target DataSheet ID.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
}

fn run_sheet_freeze(ctx: &mut Ctx<'_>, params: Value) -> Result<CommandOutcome, EngineError> {
    let parsed: SheetIdParams = parse_params(&command_schema::<SheetIdParams>(), params)?;
    exec_sheet_freeze(ctx, parsed)
}

fn run_sheet_unfreeze(ctx: &mut Ctx<'_>, params: Value) -> Result<CommandOutcome, EngineError> {
    let parsed: SheetIdParams = parse_params(&command_schema::<SheetIdParams>(), params)?;
    exec_sheet_unfreeze(ctx, parsed)
}

pub(crate) fn exec_sheet_freeze(ctx: &mut Ctx<'_>, parsed: SheetIdParams) -> Result<CommandOutcome, EngineError> {
    set_sheet_frozen_typed(ctx, "sheet.freeze", parsed, true)
}

pub(crate) fn exec_sheet_unfreeze(ctx: &mut Ctx<'_>, parsed: SheetIdParams) -> Result<CommandOutcome, EngineError> {
    set_sheet_frozen_typed(ctx, "sheet.unfreeze", parsed, false)
}

fn set_sheet_frozen_typed(ctx: &mut Ctx<'_>, command_id: &str, parsed: SheetIdParams, frozen: bool) -> Result<CommandOutcome, EngineError> {
    let id = parse_sheet_id(&parsed.sheet_id)?;
    {
        let ds = require_data_sheet_mut(&mut ctx.session.doc, &id)?;
        ds.frozen = frozen;
    }

    let recalc = if frozen {
        RecalcSummary::default()
    } else {
        recalculate_dirty_with_links(&mut ctx.session.doc, std::slice::from_ref(&id), None, Some(ctx.cancelled))?
    };
    let message = if frozen { "froze data sheet" } else { "unfroze data sheet" };
    Ok(CommandOutcome::mutated(
        command_id,
        message,
        json!({
            "sheet_id": id.as_str(),
            "frozen": frozen,
            "recalculated_sheets": recalc.recalculated_sheets,
            "refreshed_links": recalc.refreshed_links,
        }),
    ))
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
    let item = items.remove(from);
    items.insert(target_index, item);
    Ok(())
}

fn run_sheet_reorder(ctx: &mut Ctx<'_>, params: Value) -> Result<CommandOutcome, EngineError> {
    let parsed: ReorderSheetParams = parse_params(&command_schema::<ReorderSheetParams>(), params)?;
    exec_sheet_reorder(ctx, parsed)
}

pub(crate) fn exec_sheet_reorder(ctx: &mut Ctx<'_>, parsed: ReorderSheetParams) -> Result<CommandOutcome, EngineError> {
    let section_raw = parsed.folder.as_deref().or(parsed.section.as_deref());

    if let Some(ref order_strs) = parsed.order {
        let raw_folder = section_raw.ok_or_else(|| bad_input("`sheet.reorder` with `order` requires `section` or `folder`"))?;
        let folder = parse_sheet_folder_str(raw_folder)?;
        let ordered = reorder_by_explicit_order(&mut ctx.session.doc, folder, order_strs)?;
        let section = folder.section();
        let ordered_strs: Vec<&str> = ordered.iter().map(SheetId::as_str).collect();
        return Ok(CommandOutcome::mutated(
            "sheet.reorder",
            "reordered section sheets",
            json!({ "section": format!("{section:?}"), "order": ordered_strs }),
        ));
    }

    if parsed.sheet_id.is_none() && (parsed.folder.is_some() || parsed.from_index.is_some()) {
        let raw_folder = section_raw.ok_or_else(|| bad_input("`sheet.reorder` missing `folder`"))?;
        let folder = parse_sheet_folder_str(raw_folder)?;
        let from_index = parsed.from_index.ok_or_else(|| bad_input("`sheet.reorder` requires `from_index`"))?;
        let to_index = parsed.to_index.or(parsed.index).ok_or_else(|| bad_input("`sheet.reorder` requires `to_index`"))?;
        ctx.session.doc.reorder_sheet(folder, from_index, to_index)?;
        return Ok(CommandOutcome::mutated(
            "sheet.reorder",
            "reordered sheet",
            json!({ "folder": format!("{folder:?}"), "from_index": from_index, "to_index": to_index }),
        ));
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

    if let Some(raw_folder) = section_raw {
        let expected_section = parse_sheet_folder_str(raw_folder)?.section();
        if expected_section != section {
            return Err(bad_input(format!("sheet `{}` belongs to `{section:?}`, not `{expected_section:?}`", id.as_str())));
        }
    }

    move_sheet_id_to_index(&mut ctx.session.doc, &id, section, target_index)?;
    Ok(CommandOutcome::mutated(
        "sheet.reorder",
        "reordered sheet",
        json!({ "sheet_id": id.as_str(), "section": format!("{section:?}"), "index": target_index }),
    ))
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

fn run_sheet_select(ctx: &mut Ctx<'_>, params: Value) -> Result<CommandOutcome, EngineError> {
    let parsed: SelectSheetParams = parse_params(&command_schema::<SelectSheetParams>(), params)?;
    exec_sheet_select(ctx, parsed)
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

fn run_sheet_extract_result_tab(ctx: &mut Ctx<'_>, params: Value) -> Result<CommandOutcome, EngineError> {
    let parsed: ExtractResultTabParams = parse_params(&command_schema::<ExtractResultTabParams>(), params)?;
    exec_sheet_extract_result_tab(ctx, parsed)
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
    let existing_cells = document_used_cells(&ctx.session.doc);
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
        },
    };
    let opts = ImportPipelineOptions {
        link_id: Some(format!("result-tab-{}-{}", res_id.as_str(), target_id.as_str())),
        provenance_summary: Some(format!("Linked tab `{}` from {}", tab.title, res_id)),
        ..ImportPipelineOptions::default()
    };
    let report = apply_import_link_pipeline(&mut sheet, &link_spec, ImportSourcePayload::InternalResult(&res), &opts, None)?;
    sheet.prune_stale_exclusion_notes();
    sheet.prune_stale_plate_well_origins();
    apply_result_tab_metadata_to_sheet(&mut sheet, &tab);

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

    Ok(CommandOutcome::mutated(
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
        }),
    ))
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
        if ds.origin.as_ref().is_some_and(|o| o.source_label == label) {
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
        if rs.origin.as_ref().is_some_and(|o| o.source_label == label) {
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

fn run_sheet_clear_origin(ctx: &mut Ctx<'_>, params: Value) -> Result<CommandOutcome, EngineError> {
    let parsed: ClearOriginParams = parse_params(&command_schema::<ClearOriginParams>(), params)?;
    exec_sheet_clear_origin(ctx, parsed)
}

pub(crate) fn exec_sheet_clear_origin(ctx: &mut Ctx<'_>, parsed: ClearOriginParams) -> Result<CommandOutcome, EngineError> {
    let all_from_same_source = parsed.all_from_same_source.unwrap_or(false);

    if parsed.sheet_id.is_some() && parsed.source_label.is_some() {
        return Err(bad_input("sheet.clearOrigin accepts either `sheet_id` or `source_label`, not both")
            .with_remediation("Provide `sheet_id` (optionally with `all_from_same_source: true`) or `source_label`."));
    }

    let (cleared_ids, cleared_label): (Vec<String>, Option<String>) = if let Some(ref raw_label) = parsed.source_label {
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

// ---------------------------------------------------------------------------
// Floating Note Commands (`sheet.addFloatingNote`, `sheet.updateFloatingNote`, `sheet.deleteFloatingNote`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RectPtInput {
    /// Left origin coordinate in typographic points.
    pub x: f64,
    /// Top origin coordinate in typographic points.
    pub y: f64,
    /// Horizontal width in typographic points (>= 0).
    #[schemars(range(min = 0.0))]
    pub width: f64,
    /// Vertical height in typographic points (>= 0).
    #[schemars(range(min = 0.0))]
    pub height: f64,
}

impl RectPtInput {
    fn into_rect_pt(self) -> Result<RectPt, EngineError> {
        if !self.x.is_finite() || !self.y.is_finite() || !self.width.is_finite() || !self.height.is_finite() {
            return Err(bad_input_ptr("/bounds_pt", "floating note `bounds_pt` coordinates and dimensions must be finite"));
        }
        if self.width < 0.0 || self.height < 0.0 {
            return Err(bad_input_ptr("/bounds_pt", "floating note `bounds_pt` width and height must be >= 0"));
        }
        Ok(RectPt { x: self.x, y: self.y, width: self.width, height: self.height })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AddFloatingNoteParams {
    /// Target sheet ID in Data, Info, Analyses, Graphs, or Layouts.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Optional explicit note identifier unique within the sheet (auto-generates `note-N` when omitted).
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note_id: Option<String>,
    /// Markdown body text of the floating note (defaults to empty string).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body_markdown: Option<String>,
    /// Optional explicit placement rectangle `{ x, y, width, height }` in typographic points.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bounds_pt: Option<RectPtInput>,
    /// Fill color preset (`"yellow"`, `"blue"`, `"green"`, `"red"`, `"gray"`), `#RRGGBB` hex, or `Rgba8` object/array.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill_color: Option<Value>,
    /// Start collapsed as a compact badge when true (defaults to false).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minimized: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateFloatingNoteParams {
    /// Target sheet ID in Data, Info, Analyses, Graphs, or Layouts.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Identifier of the floating note to update.
    #[schemars(length(min = 1))]
    pub note_id: String,
    /// Updated Markdown body text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body_markdown: Option<String>,
    /// Updated placement rectangle `{ x, y, width, height }` in typographic points.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bounds_pt: Option<RectPtInput>,
    /// Updated fill color preset (`"yellow"`, `"blue"`, `"green"`, `"red"`, `"gray"`), `#RRGGBB` hex, or `Rgba8` object/array.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill_color: Option<Value>,
    /// Updated collapsed state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minimized: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeleteFloatingNoteParams {
    /// Target sheet ID in Data, Info, Analyses, Graphs, or Layouts.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Identifier of the floating note to delete.
    #[schemars(length(min = 1))]
    pub note_id: String,
}

fn parse_floating_note_fill(val: &Value) -> Result<Rgba8, EngineError> {
    if let Some(raw) = val.as_str() {
        let trimmed = raw.trim();
        return match trimmed.to_ascii_lowercase().as_str() {
            "yellow" | "default" => Ok(FloatingNote::DEFAULT_FILL),
            "blue" => Ok(FloatingNote::BLUE_FILL),
            "green" => Ok(FloatingNote::GREEN_FILL),
            "red" => Ok(FloatingNote::RED_FILL),
            "gray" | "grey" => Ok(FloatingNote::GRAY_FILL),
            _ if trimmed.starts_with('#') => parse_color_string(trimmed).map_err(|err| {
                bad_input_ptr("/fill_color", err.message())
                    .with_remediation("Use `yellow`, `blue`, `green`, `red`, `gray`, `#RRGGBB`, or `{ r, g, b, a }`.")
            }),
            _ => Err(bad_input_ptr("/fill_color", format!("unsupported floating note `fill_color` `{raw}`"))
                .with_remediation("Use `yellow`, `blue`, `green`, `red`, `gray`, `#RRGGBB`, or `{ r, g, b, a }`.")),
        };
    }
    parse_rgba8(val).map_err(|err| {
        bad_input_ptr("/fill_color", err.message()).with_remediation("Use `yellow`, `blue`, `green`, `red`, `gray`, `#RRGGBB`, or `{ r, g, b, a }`.")
    })
}

fn validate_floating_note_body(body: &str) -> Result<(), EngineError> {
    if body.len() > MAX_FLOATING_NOTE_BODY_BYTES {
        return Err(EngineError::with_code(
            ErrorCode::ResourceLimit,
            format!("floating note `body_markdown` length {} bytes exceeds maximum {MAX_FLOATING_NOTE_BODY_BYTES} bytes", body.len()),
        )
        .with_details(json!({ "pointer": "/body_markdown", "byte_len": body.len(), "max": MAX_FLOATING_NOTE_BODY_BYTES })));
    }
    Ok(())
}

fn next_unique_floating_note_id(notes: &[FloatingNote]) -> Result<NoteId, EngineError> {
    for n in 1..=10_000_usize {
        let candidate = format!("note-{n}");
        if !notes.iter().any(|existing| existing.id.as_str() == candidate) {
            return Ok(NoteId::new(candidate));
        }
    }
    Err(EngineError::with_code(ErrorCode::ResourceLimit, "unable to allocate unique floating note identifier"))
}

fn sheet_floating_notes_mut<'a>(doc: &'a mut ProjectDocument, id: &SheetId) -> Result<(SheetSection, &'a mut Vec<FloatingNote>), EngineError> {
    let section = doc.sheet_section(id).ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("sheet `{}` not found", id.as_str())))?;
    match section {
        SheetSection::Data => {
            let ds = require_data_sheet_mut(doc, id)?;
            ensure_sheet_not_frozen(ds)?;
            Ok((section, &mut ds.floating_notes))
        }
        SheetSection::Info => {
            let info = doc
                .info_sheet_mut(id)
                .ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("info sheet `{}` not found", id.as_str())))?;
            Ok((section, &mut info.floating_notes))
        }
        SheetSection::Analyses => {
            let rs = doc
                .result_sheet_mut(id)
                .ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("result sheet `{}` not found", id.as_str())))?;
            Ok((section, &mut rs.floating_notes))
        }
        SheetSection::Graphs => {
            let gs = doc
                .graph_sheet_mut(id)
                .ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("graph sheet `{}` not found", id.as_str())))?;
            Ok((section, &mut gs.floating_notes))
        }
        SheetSection::Layouts => {
            let ls = doc
                .layout_sheet_mut(id)
                .ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("layout sheet `{}` not found", id.as_str())))?;
            Ok((section, &mut ls.floating_notes))
        }
    }
}

#[allow(clippy::cast_precision_loss)]
fn default_floating_note_bounds(existing_count: usize) -> RectPt {
    let offset = 24.0 + 20.0 * (existing_count as f64);
    RectPt::new(offset, offset, 240.0, 120.0)
}

fn run_sheet_add_floating_note(ctx: &mut Ctx<'_>, params: Value) -> Result<CommandOutcome, EngineError> {
    let parsed: AddFloatingNoteParams = parse_params(&command_schema::<AddFloatingNoteParams>(), params)?;
    exec_sheet_add_floating_note(ctx, parsed)
}

pub(crate) fn exec_sheet_add_floating_note(ctx: &mut Ctx<'_>, parsed: AddFloatingNoteParams) -> Result<CommandOutcome, EngineError> {
    let sheet_id = parse_sheet_id(&parsed.sheet_id)?;
    let body_markdown = parsed.body_markdown.unwrap_or_default();
    validate_floating_note_body(&body_markdown)?;
    let fill_color = match parsed.fill_color.as_ref() {
        Some(v) => parse_floating_note_fill(v)?,
        None => FloatingNote::DEFAULT_FILL,
    };
    let explicit_bounds = parsed.bounds_pt.map(RectPtInput::into_rect_pt).transpose()?;
    let minimized = parsed.minimized.unwrap_or(false);

    let (section, notes) = sheet_floating_notes_mut(&mut ctx.session.doc, &sheet_id)?;
    if notes.len() >= MAX_FLOATING_NOTES_PER_SHEET {
        return Err(EngineError::with_code(
            ErrorCode::ResourceLimit,
            format!("sheet `{}` already has the maximum of {MAX_FLOATING_NOTES_PER_SHEET} floating notes", sheet_id.as_str()),
        )
        .with_details(json!({ "sheet_id": sheet_id.as_str(), "count": notes.len(), "max": MAX_FLOATING_NOTES_PER_SHEET })));
    }

    let note_id = match parsed.note_id {
        Some(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Err(bad_input_ptr("/note_id", "floating note `note_id` must not be empty"));
            }
            if notes.iter().any(|existing| existing.id.as_str() == trimmed) {
                return Err(EngineError::with_code(
                    ErrorCode::AlreadyExists,
                    format!("floating note `{trimmed}` already exists on sheet `{}`", sheet_id.as_str()),
                )
                .with_details(json!({ "sheet_id": sheet_id.as_str(), "note_id": trimmed })));
            }
            NoteId::new(trimmed)
        }
        None => next_unique_floating_note_id(notes)?,
    };

    let bounds_pt = explicit_bounds.unwrap_or_else(|| default_floating_note_bounds(notes.len()));
    let note = FloatingNote { id: note_id, fill_color, bounds_pt, minimized, body_markdown };
    note.validate()?;

    let out_id = note.id.as_str().to_owned();
    let out_bounds = note.bounds_pt;
    let out_fill = note.fill_color;
    let out_min = note.minimized;
    notes.push(note);
    let note_count = notes.len();

    Ok(CommandOutcome::mutated(
        "sheet.addFloatingNote",
        "added floating note",
        json!({
            "sheet_id": sheet_id.as_str(),
            "section": format!("{section:?}"),
            "note_id": out_id,
            "bounds_pt": out_bounds,
            "fill_color": out_fill,
            "minimized": out_min,
            "note_count": note_count,
        }),
    ))
}

fn run_sheet_update_floating_note(ctx: &mut Ctx<'_>, params: Value) -> Result<CommandOutcome, EngineError> {
    let parsed: UpdateFloatingNoteParams = parse_params(&command_schema::<UpdateFloatingNoteParams>(), params)?;
    exec_sheet_update_floating_note(ctx, parsed)
}

pub(crate) fn exec_sheet_update_floating_note(ctx: &mut Ctx<'_>, parsed: UpdateFloatingNoteParams) -> Result<CommandOutcome, EngineError> {
    let sheet_id = parse_sheet_id(&parsed.sheet_id)?;
    if parsed.body_markdown.is_none() && parsed.bounds_pt.is_none() && parsed.fill_color.is_none() && parsed.minimized.is_none() {
        return Err(bad_input("sheet.updateFloatingNote requires at least one of `body_markdown`, `bounds_pt`, `fill_color`, or `minimized`")
            .with_remediation("Provide at least one floating note field to update."));
    }
    if let Some(ref body) = parsed.body_markdown {
        validate_floating_note_body(body)?;
    }
    let next_bounds = parsed.bounds_pt.map(RectPtInput::into_rect_pt).transpose()?;
    let next_fill = parsed.fill_color.as_ref().map(parse_floating_note_fill).transpose()?;

    let (section, notes) = sheet_floating_notes_mut(&mut ctx.session.doc, &sheet_id)?;
    let note = notes.iter_mut().find(|n| n.id.as_str() == parsed.note_id).ok_or_else(|| {
        EngineError::with_code(ErrorCode::NotFound, format!("floating note `{}` not found on sheet `{}`", parsed.note_id, sheet_id.as_str()))
            .with_details(json!({ "sheet_id": sheet_id.as_str(), "note_id": parsed.note_id }))
    })?;

    if let Some(body) = parsed.body_markdown {
        note.body_markdown = body;
    }
    if let Some(bounds) = next_bounds {
        note.bounds_pt = bounds;
    }
    if let Some(fill) = next_fill {
        note.fill_color = fill;
    }
    if let Some(minimized) = parsed.minimized {
        note.minimized = minimized;
    }
    note.validate()?;

    Ok(CommandOutcome::mutated(
        "sheet.updateFloatingNote",
        "updated floating note",
        json!({
            "sheet_id": sheet_id.as_str(),
            "section": format!("{section:?}"),
            "note_id": note.id.as_str(),
            "bounds_pt": note.bounds_pt,
            "fill_color": note.fill_color,
            "minimized": note.minimized,
        }),
    ))
}

fn run_sheet_delete_floating_note(ctx: &mut Ctx<'_>, params: Value) -> Result<CommandOutcome, EngineError> {
    let parsed: DeleteFloatingNoteParams = parse_params(&command_schema::<DeleteFloatingNoteParams>(), params)?;
    exec_sheet_delete_floating_note(ctx, parsed)
}

pub(crate) fn exec_sheet_delete_floating_note(ctx: &mut Ctx<'_>, parsed: DeleteFloatingNoteParams) -> Result<CommandOutcome, EngineError> {
    let sheet_id = parse_sheet_id(&parsed.sheet_id)?;

    let (section, notes) = sheet_floating_notes_mut(&mut ctx.session.doc, &sheet_id)?;
    let pos = notes.iter().position(|n| n.id.as_str() == parsed.note_id).ok_or_else(|| {
        EngineError::with_code(ErrorCode::NotFound, format!("floating note `{}` not found on sheet `{}`", parsed.note_id, sheet_id.as_str()))
            .with_details(json!({ "sheet_id": sheet_id.as_str(), "note_id": parsed.note_id }))
    })?;
    let _ = notes.remove(pos);
    let remaining_notes = notes.len();

    Ok(CommandOutcome::mutated(
        "sheet.deleteFloatingNote",
        "deleted floating note",
        json!({
            "sheet_id": sheet_id.as_str(),
            "section": format!("{section:?}"),
            "note_id": parsed.note_id,
            "remaining_notes": remaining_notes,
        }),
    ))
}

static SPECS: &[CommandSpec] = &command_specs!(
    CommandGroup::Sheet;
    {
        id: "sheet.createData",
        label: "New Data Table",
        menu_path: "Insert/New Data Table",
        shortcut: "Cmd+Shift+T",
        summary: "Create a typed data table sheet and optional paired info/graph sheets.",
        beginner: "Creates one of the eight scientific table archetypes (XY, Column, Grouped, Contingency, Survival, Parts of Whole, Multiple Variables, or Nested).",
        effects: Effects::MUTATES_DOCUMENT,
        input_schema: create_data_schema,
        enabled: always_enabled,
        run: run_sheet_create_data,
    },
    {
        id: "sheet.rename",
        label: "Rename Sheet",
        menu_path: "Change/Rename Sheet",
        summary: "Rename any sheet in Data, Info, Results, Graphs, or Layouts.",
        beginner: "Updates the display title of a sheet (refusing frozen DataSheets) and refreshes dependent labels.",
        effects: Effects::MUTATES_DOCUMENT.with(Effects::IDEMPOTENT),
        input_schema: rename_sheet_schema,
        enabled: always_enabled,
        run: run_sheet_rename,
    },
    {
        id: "sheet.delete",
        label: "Delete Sheet",
        menu_path: "Edit/Delete Sheet",
        summary: "Delete a sheet and optionally cascade to its dependent family.",
        beginner: "Removes a sheet from the project, blocking deletion on frozen sheets or when `cascade: false` with active dependents.",
        effects: Effects::MUTATES_DOCUMENT.with(Effects::MAY_DISCARD_DATA),
        input_schema: command_schema::<DeleteSheetParams>,
        enabled: always_enabled,
        run: run_sheet_delete,
    },
    {
        id: "sheet.duplicate",
        label: "Duplicate Sheet",
        menu_path: "Edit/Duplicate Sheet",
        summary: "Duplicate a single sheet within its section.",
        beginner: "Creates an independent copy of one Data, Info, Result, Graph, or Layout sheet.",
        effects: Effects::MUTATES_DOCUMENT,
        input_schema: command_schema::<DuplicateSheetParams>,
        enabled: always_enabled,
        run: run_sheet_duplicate,
    },
    {
        id: "sheet.duplicateFamily",
        label: "Duplicate Family",
        menu_path: "Edit/Duplicate Family",
        summary: "Duplicate a data sheet together with its paired info, analyses, graphs, and layouts.",
        beginner: "Clones a complete linked family of sheets so all formulas, analyses, and figures remain wired to the copied table.",
        effects: Effects::MUTATES_DOCUMENT,
        input_schema: command_schema::<DuplicateFamilyParams>,
        enabled: always_enabled,
        run: run_sheet_duplicate_family,
    },
    {
        id: "sheet.clonePipeline",
        label: "Clone Pipeline",
        menu_path: "Change/Clone Pipeline",
        summary: "Clone a table structure and downstream analysis/graph/layout pipeline for a new experimental run.",
        beginner: "Creates a new table preserving X coordinates, analyses, graphs, and layouts while clearing Y replicates for new measurements.",
        effects: Effects::MUTATES_DOCUMENT,
        input_schema: command_schema::<ClonePipelineParams>,
        enabled: always_enabled,
        run: run_sheet_clone_pipeline,
    },
    {
        id: "sheet.freeze",
        label: "Freeze Sheet",
        menu_path: "Change/Freeze Sheet",
        summary: "Lock a DataSheet against accidental cell, link, or structural edits.",
        beginner: "Prevents mutations, link refreshes, renaming, and deletion on a DataSheet while allowing downstream reads and graphs.",
        effects: Effects::MUTATES_DOCUMENT.with(Effects::IDEMPOTENT),
        input_schema: command_schema::<SheetIdParams>,
        enabled: always_enabled,
        run: run_sheet_freeze,
    },
    {
        id: "sheet.unfreeze",
        label: "Unfreeze Sheet",
        menu_path: "Change/Unfreeze Sheet",
        summary: "Unlock a frozen DataSheet and recalculate linked dependents.",
        beginner: "Restores mutability to a frozen DataSheet and triggers immediate link/DAG recalculation.",
        effects: Effects::MUTATES_DOCUMENT.with(Effects::IDEMPOTENT),
        input_schema: command_schema::<SheetIdParams>,
        enabled: always_enabled,
        run: run_sheet_unfreeze,
    },
    {
        id: "sheet.reorder",
        label: "Reorder Sheet",
        menu_path: "Change/Reorder Sheet",
        summary: "Reorder sheets within a project navigator folder.",
        beginner: "Moves a sheet to a new index by (`sheet_id`, `index`), by (`folder`, `from_index`, `to_index`), or by explicit `order` array.",
        effects: Effects::MUTATES_DOCUMENT.with(Effects::IDEMPOTENT),
        input_schema: command_schema::<ReorderSheetParams>,
        enabled: always_enabled,
        run: run_sheet_reorder,
    },
    {
        id: "sheet.select",
        label: "Select Sheet",
        menu_path: "View/Select Sheet",
        summary: "Select the active sheet in the navigator or family pane.",
        beginner: "Focuses a sheet in the navigator (`mode: \"navigator\"`) or sub-sheet family view (`mode: \"family\"`).",
        effects: Effects::CHANGES_UI_STATE.with(Effects::IDEMPOTENT),
        input_schema: command_schema::<SelectSheetParams>,
        enabled: always_enabled,
        run: run_sheet_select,
    },
    {
        id: "sheet.extractResultTab",
        label: "Extract Result Tab",
        menu_path: "Insert/Extract Result Tab",
        summary: "Create a reactive linked DataSheet from a ResultSheet sub-tab (such as PC scores, residuals, or cleaned data).",
        beginner: "Copies a computed result table tab into a new linked data table so you can analyze or graph it.",
        effects: Effects::MUTATES_DOCUMENT,
        input_schema: command_schema::<ExtractResultTabParams>,
        enabled: has_result_sheet,
        run: run_sheet_extract_result_tab,
    },
    {
        id: "sheet.clearOrigin",
        label: "Clear Origin Badge",
        menu_path: "Change/Clear Origin Badge",
        summary: "Clear the merge/import origin badge from one sheet or every sheet from the same source file.",
        beginner: "Removes the navigator provenance badge from a single sheet or from all sheets merged from the same source file without changing titles or data.",
        effects: Effects::MUTATES_DOCUMENT.with(Effects::IDEMPOTENT),
        input_schema: command_schema::<ClearOriginParams>,
        enabled: always_enabled,
        run: run_sheet_clear_origin,
    },
    {
        id: "sheet.addFloatingNote",
        label: "Add Floating Note",
        menu_path: "Insert/Floating Note",
        summary: "Attach a collapsible Markdown floating note callout to any Data, Info, Analysis, Graph, or Layout sheet.",
        beginner: "Adds a movable sticky note with Markdown text and color presets to the active sheet.",
        effects: Effects::MUTATES_DOCUMENT,
        input_schema: command_schema::<AddFloatingNoteParams>,
        enabled: always_enabled,
        run: run_sheet_add_floating_note,
    },
    {
        id: "sheet.updateFloatingNote",
        label: "Update Floating Note",
        menu_path: "Format/Floating Note",
        summary: "Update the Markdown text, bounds, fill color, or minimized state of an existing floating note on a sheet.",
        beginner: "Edits an existing sticky note's text, position, size, background color, or collapsed state.",
        effects: Effects::MUTATES_DOCUMENT.with(Effects::IDEMPOTENT),
        input_schema: command_schema::<UpdateFloatingNoteParams>,
        enabled: always_enabled,
        run: run_sheet_update_floating_note,
    },
    {
        id: "sheet.deleteFloatingNote",
        label: "Delete Floating Note",
        menu_path: "Edit/Delete Floating Note",
        summary: "Delete a floating note callout from a Data, Info, Analysis, Graph, or Layout sheet.",
        beginner: "Removes a sticky note from its owning sheet.",
        effects: Effects::MUTATES_DOCUMENT.with(Effects::MAY_DISCARD_DATA),
        input_schema: command_schema::<DeleteFloatingNoteParams>,
        enabled: always_enabled,
        run: run_sheet_delete_floating_note,
    },
);

/// Registered command specifications for the `sheet` group.
#[must_use]
pub fn specs() -> &'static [CommandSpec] {
    SPECS
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;

    use serde_json::json;

    use crate::{Session, cmd::Caller};

    use super::*;

    fn find_spec(id: &str) -> &'static CommandSpec {
        specs().iter().find(|s| s.id == id).unwrap()
    }

    fn new_session(title: &str) -> Session {
        Session::from_document(ProjectDocument::new(title).unwrap())
    }

    fn exec_cmd(session: &mut Session, id: &str, caller: Caller, params: Value) -> Result<CommandOutcome, EngineError> {
        let cancel = AtomicBool::new(false);
        session.execute_registered_spec(find_spec(id), params, caller, &cancel)
    }

    #[test]
    fn create_select_rename_freeze_unfreeze_duplicate_and_reorder() {
        let mut session = new_session("Sheet Ops");
        let created = exec_cmd(
            &mut session,
            "sheet.createData",
            Caller::Ui,
            json!({ "sheet_id": "d1", "title": "Dose", "archetype": "xy", "cols": 2, "rows": 4, "auto_family": true }),
        )
        .unwrap();
        assert!(created.mutated);
        assert_eq!(created.payload["kind"], json!("Xy"));
        let info_id = created.payload["info_sheet_id"].as_str().unwrap().to_owned();
        let graph_id = created.payload["graph_sheet_id"].as_str().unwrap().to_owned();
        assert_eq!(session.document().family_anchor_sheet_id.as_ref().map(SheetId::as_str), Some("d1"));

        exec_cmd(&mut session, "sheet.select", Caller::Ui, json!({ "sheet_id": graph_id, "mode": "family" })).unwrap();
        assert_eq!(session.document().active_sheet_id.as_ref().map(SheetId::as_str), Some(graph_id.as_str()));
        assert_eq!(session.document().family_anchor_sheet_id.as_ref().map(SheetId::as_str), Some("d1"));

        exec_cmd(&mut session, "sheet.freeze", Caller::Ui, json!({ "sheet_id": "d1" })).unwrap();
        let frozen_rename = exec_cmd(&mut session, "sheet.rename", Caller::Mcp, json!({ "sheet_id": "d1", "title": "Nope" })).unwrap_err();
        assert_eq!(frozen_rename.code, ErrorCode::FrozenSheet);
        let frozen_delete = exec_cmd(&mut session, "sheet.delete", Caller::Mcp, json!({ "sheet_id": "d1" })).unwrap_err();
        assert_eq!(frozen_delete.code, ErrorCode::FrozenSheet);

        exec_cmd(&mut session, "sheet.unfreeze", Caller::Ui, json!({ "sheet_id": "d1" })).unwrap();
        exec_cmd(&mut session, "sheet.rename", Caller::Ui, json!({ "sheet_id": "d1", "title": "Renamed Dose" })).unwrap();
        assert_eq!(session.document().data_sheet(&SheetId::new("d1")).unwrap().title, "Renamed Dose");

        let fam = exec_cmd(&mut session, "sheet.duplicateFamily", Caller::Ui, json!({ "sheet_id": "d1", "prefix": "fam" })).unwrap();
        let fam_id = fam.payload["sheet_id"].as_str().unwrap().to_owned();
        assert!(fam_id.starts_with("fam"));
        assert_eq!(fam.payload["graph_sheet_ids"].as_array().unwrap().len(), 1);

        exec_cmd(&mut session, "sheet.reorder", Caller::Ui, json!({ "folder": SheetFolderKind::Data, "from_index": 0, "to_index": 1 })).unwrap();
        assert_eq!(session.document().data_sheets[1].id, SheetId::new("d1"));

        exec_cmd(&mut session, "sheet.reorder", Caller::Mcp, json!({ "section": "data", "order": ["d1", fam_id] })).unwrap();
        assert_eq!(session.document().data_sheets[0].id, SheetId::new("d1"));

        exec_cmd(&mut session, "sheet.delete", Caller::Ui, json!({ "sheet_id": "d1", "cascade": true })).unwrap();
        assert!(session.document().data_sheet(&SheetId::new("d1")).is_none());
        assert!(session.document().info_sheet(&SheetId::new(&info_id)).is_none());
        assert!(session.document().graph_sheet(&SheetId::new(&graph_id)).is_none());
    }

    #[test]
    fn duplicate_and_clone_pipeline_handle_multivariate_and_cascade_refusal() {
        let mut session = new_session("Pipeline Ops");
        exec_cmd(
            &mut session,
            "sheet.createData",
            Caller::Mcp,
            json!({
                "sheet_id": "mv-1",
                "archetype": "multiple_variables",
                "rows": 3,
                "variables": ["Score", { "title": "Group", "role": "categorical" }],
                "auto_family": true
            }),
        )
        .unwrap();
        let dup = exec_cmd(&mut session, "sheet.duplicate", Caller::Ui, json!({ "sheet_id": "mv-1", "new_sheet_id": "mv-copy" })).unwrap();
        assert_eq!(dup.payload["sheet_id"], json!("mv-copy"));

        let no_cascade_err = exec_cmd(&mut session, "sheet.delete", Caller::Mcp, json!({ "sheet_id": "mv-1", "cascade": false })).unwrap_err();
        assert_eq!(no_cascade_err.code, ErrorCode::Conflict);

        let cloned =
            exec_cmd(&mut session, "sheet.clonePipeline", Caller::Ui, json!({ "sheet_id": "mv-1", "new_sheet_id": "mv-run2", "title": "Run 2" }))
                .unwrap();
        assert_eq!(cloned.payload["sheet_id"], json!("mv-run2"));
        assert_eq!(cloned.payload["graph_sheet_ids"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn create_data_accepts_replicate_and_mean_upper_lower_subcolumn_aliases() {
        let mut session = new_session("Subcolumn Aliases");
        exec_cmd(
            &mut session,
            "sheet.createData",
            Caller::Cli,
            json!({
                "sheet_id": "xy_rep",
                "kind": "xy",
                "rows": 4,
                "cols": 1,
                "replicates": 3,
                "subcolumn_mode": "replicate",
                "auto_graph": false
            }),
        )
        .unwrap();
        exec_cmd(
            &mut session,
            "sheet.createData",
            Caller::Cli,
            json!({
                "sheet_id": "xy_mul",
                "kind": "xy",
                "rows": 4,
                "cols": 1,
                "subcolumn_mode": "mean_upper_lower",
                "auto_graph": false
            }),
        )
        .unwrap();
        exec_cmd(
            &mut session,
            "sheet.createData",
            Caller::Cli,
            json!({
                "sheet_id": "grp_mul",
                "kind": "grouped",
                "rows": 2,
                "cols": 2,
                "subcolumn_mode": "meanupperlower",
                "auto_graph": false
            }),
        )
        .unwrap();

        match &session.document().data_sheet(&SheetId::new("xy_rep")).unwrap().archetype {
            TableArchetype::Xy(xy) => assert_eq!(xy.y_subcolumn_mode, SubcolumnMode::RawReplicates(3)),
            other => panic!("expected Xy table, got {other:?}"),
        }
        match &session.document().data_sheet(&SheetId::new("xy_mul")).unwrap().archetype {
            TableArchetype::Xy(xy) => assert_eq!(xy.y_subcolumn_mode, SubcolumnMode::UpperLowerLimits),
            other => panic!("expected Xy table, got {other:?}"),
        }
        match &session.document().data_sheet(&SheetId::new("grp_mul")).unwrap().archetype {
            TableArchetype::Grouped(grp) => assert_eq!(grp.subcolumn_mode, SubcolumnMode::UpperLowerLimits),
            other => panic!("expected Grouped table, got {other:?}"),
        }
    }

    #[test]
    fn extract_result_tab_and_analyzable_chaining_propagate_reactively() {
        let mut session = Session::from_document(ProjectDocument::new("Chained Analysis").unwrap());
        session
            .execute(
                "sheet.createData",
                json!({
                    "sheet_id": "xy-1",
                    "kind": "xy",
                    "cols": 1,
                    "rows": 6,
                    "x_title": "Dose",
                    "title": "Raw Curves"
                }),
            )
            .unwrap();
        session.execute("table.setXCells", json!({ "sheet_id": "xy-1", "values": [1.0, 2.0, 3.0, 4.0, 5.0, 6.0] })).unwrap();
        for (r, y) in [10.0, 22.0, 55.0, 88.0, 96.0, 99.0].iter().enumerate() {
            session.execute("table.setCell", json!({ "sheet_id": "xy-1", "row": r, "col": 0, "value": y })).unwrap();
        }

        // Direct chaining on an analyzable Transform ResultSheet (`analyzable_data`):
        session
            .execute(
                "transform.run",
                json!({
                    "sheet_id": "norm-1",
                    "source_sheet_id": "xy-1",
                    "kind": "normalize"
                }),
            )
            .unwrap();
        session
            .execute(
                "fit.run",
                json!({
                    "sheet_id": "norm-stats",
                    "source_sheet_id": "norm-1",
                    "kind": "linear_regression"
                }),
            )
            .unwrap();
        session
            .execute(
                "graph.create",
                json!({
                    "sheet_id": "g-norm",
                    "data_sheet_id": "norm-1",
                    "kind": "xy"
                }),
            )
            .unwrap();
        assert_eq!(session.document().result_sheet(&SheetId::new("norm-stats")).unwrap().status, ResultStatus::UpToDate);

        // Chaining via `sheet.extractResultTab` on a non-analyzable nonlinear fit residuals tab:
        session
            .execute(
                "fit.run",
                json!({
                    "sheet_id": "fit-1",
                    "source_sheet_id": "xy-1",
                    "kind": "nonlinear_regression",
                    "emit_residuals_tab": true
                }),
            )
            .unwrap();

        let extracted = session
            .execute(
                "sheet.extractResultTab",
                json!({
                    "result_sheet_id": "fit-1",
                    "tab_id": "nonlinear_residuals",
                    "sheet_id": "res-data",
                    "archetype": "column",
                    "auto_graph": true
                }),
            )
            .unwrap();
        assert_eq!(extracted.payload["sheet_id"], json!("res-data"));
        assert_eq!(extracted.payload["tab_id"], json!("nonlinear_residuals"));

        let initial_cells = match &session.document().data_sheet(&SheetId::new("res-data")).unwrap().archetype {
            TableArchetype::Column(col) => col.data_sets.iter().map(|ds| ds.cells.clone()).collect::<Vec<_>>(),
            other => panic!("expected Column table, got {other:?}"),
        };

        session
            .execute(
                "stats.run",
                json!({
                    "sheet_id": "res-desc",
                    "source_sheet_id": "res-data",
                    "kind": "descriptive_stats"
                }),
            )
            .unwrap();
        assert_eq!(session.document().result_sheet(&SheetId::new("res-desc")).unwrap().status, ResultStatus::UpToDate);

        let initial_desc_tabs = session.document().result_sheet(&SheetId::new("res-desc")).unwrap().tabs.clone();

        // Edit upstream input cell: reactive DAG recomputes `fit-1` -> refreshes `res-data` -> recomputes `res-desc`.
        let set_out = session.execute("table.setCell", json!({ "sheet_id": "xy-1", "row": 0, "col": 0, "value": 25.0 })).unwrap();
        assert!(set_out.payload["recalculated_sheets"].as_u64().unwrap() >= 3);

        let updated_cells = match &session.document().data_sheet(&SheetId::new("res-data")).unwrap().archetype {
            TableArchetype::Column(col) => col.data_sets.iter().map(|ds| ds.cells.clone()).collect::<Vec<_>>(),
            other => panic!("expected Column table, got {other:?}"),
        };
        assert_ne!(initial_cells, updated_cells, "upstream cell edit must refresh extracted ResultTab DataSheet");
        let updated_desc = session.document().result_sheet(&SheetId::new("res-desc")).unwrap();
        assert_eq!(updated_desc.status, ResultStatus::UpToDate);
        assert_ne!(initial_desc_tabs, updated_desc.tabs, "downstream analysis on extracted DataSheet must recompute");
    }

    #[test]
    fn sheet_rename_cascades_auto_titles_and_preserves_custom_titles() {
        let mut session = Session::new();
        session.execute("sheet.createData", json!({ "sheet_id": "d1", "title": "Assay A", "archetype": "column", "auto_graph": true })).unwrap();
        session.execute("table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 10.0 })).unwrap();
        session.execute("table.setCell", json!({ "sheet_id": "d1", "row": 1, "col": 0, "value": 12.0 })).unwrap();
        let auto_graph_id = session.document().graph_sheets[0].id.clone();
        assert_eq!(session.document().graph_sheet(&auto_graph_id).unwrap().title, "Assay A");

        // Second graph with a user-chosen custom title (including one that embeds `: <source>` suffix)
        // must NOT be overwritten on rename (`PR118-01`).
        session
            .execute("graph.create", json!({ "data_sheet_id": "d1", "sheet_id": "g-custom", "title": "Final figure: Assay A", "kind": "column" }))
            .unwrap();

        // Two analyses: one auto-titled embedding the source title, one user-renamed with `custom_title`.
        session.execute("stats.run", json!({ "sheet_id": "r-auto", "source_sheet_id": "d1", "kind": "descriptive_stats" })).unwrap();
        session
            .execute("stats.run", json!({ "sheet_id": "r-custom", "source_sheet_id": "d1", "kind": "descriptive_stats", "title": "My Custom Stats" }))
            .unwrap();
        // Give `r-auto` a source-embedding auto_title to verify cascading into ResultSheets + downstream GraphSheets.
        session.doc.result_sheet_mut(&SheetId::new("r-auto")).unwrap().analysis.auto_title = String::from("Descriptive statistics of Assay A");
        session.execute("graph.create", json!({ "data_sheet_id": "r-auto", "sheet_id": "g-from-res", "kind": "column" })).unwrap();
        assert_eq!(session.document().graph_sheet(&SheetId::new("g-from-res")).unwrap().title, "Descriptive statistics of Assay A");

        let out = session.execute("sheet.rename", json!({ "sheet_id": "d1", "title": "Dose Response" })).unwrap();
        let cascaded = out.payload["cascaded_sheet_ids"].as_array().unwrap();
        assert!(cascaded.iter().any(|v| v.as_str() == Some(auto_graph_id.as_str())));
        assert!(cascaded.iter().any(|v| v.as_str() == Some("r-auto")));
        assert!(cascaded.iter().any(|v| v.as_str() == Some("g-from-res")));

        assert_eq!(session.document().graph_sheet(&auto_graph_id).unwrap().title, "Dose Response");
        assert_eq!(session.document().graph_sheet(&auto_graph_id).unwrap().spec.title, "Dose Response");
        assert_eq!(session.document().graph_sheet(&SheetId::new("g-custom")).unwrap().title, "Final figure: Assay A");
        assert_eq!(session.document().graph_sheet(&SheetId::new("g-custom")).unwrap().spec.title, "Final figure: Assay A");
        assert_eq!(session.document().result_sheet(&SheetId::new("r-auto")).unwrap().title(), "Descriptive statistics of Dose Response");
        assert_eq!(session.document().result_sheet(&SheetId::new("r-custom")).unwrap().title(), "My Custom Stats");
        assert_eq!(session.document().graph_sheet(&SheetId::new("g-from-res")).unwrap().title, "Descriptive statistics of Dose Response");

        // Renaming a ResultSheet directly cascades to its auto-titled GraphSheet.
        session.execute("sheet.rename", json!({ "sheet_id": "r-auto", "title": "Summary Table" })).unwrap();
        assert_eq!(session.document().result_sheet(&SheetId::new("r-auto")).unwrap().title(), "Summary Table");
        assert_eq!(session.document().graph_sheet(&SheetId::new("g-from-res")).unwrap().title, "Summary Table");

        // Undo restores previous titles atomically.
        session.undo().unwrap();
        assert_eq!(session.document().graph_sheet(&SheetId::new("g-from-res")).unwrap().title, "Descriptive statistics of Dose Response");
        session.undo().unwrap();
        assert_eq!(session.document().data_sheet(&SheetId::new("d1")).unwrap().title, "Assay A");
        assert_eq!(session.document().graph_sheet(&auto_graph_id).unwrap().title, "Assay A");
        assert_eq!(session.document().result_sheet(&SheetId::new("r-auto")).unwrap().title(), "Descriptive statistics of Assay A");
    }
}
