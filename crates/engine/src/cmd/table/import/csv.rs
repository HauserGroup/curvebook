//! `table.importCsv` command handler and existing-sheet CSV import pipeline.

use std::collections::{BTreeMap, HashSet};

use curvebook_doc::{
    CellCoord, ColumnDesignHint, ColumnTable, ContingencyTable, DataSheet, DocError, GroupedTable, ImportFilterSpec, ImportLinkSpec,
    ImportPlacementSpec, LinkSource, MAX_SHEETS_PER_PROJECT, MultipleVariablesTable, NestedTable, PlacementMode, ProjectDocument, SheetCellRange,
    SheetId, SubcolumnMode, TableArchetype, TableKind, VariableRole, VariableSource, validate_project_cells, validate_title,
};
use curvebook_format::{
    CsvFilteredImportSpec, CsvOptions, MAX_CSV_FILE_BYTES, XTimeUnit, collect_xy_temporal_x_warnings, convert_xy_time_x_cells,
    import_csv_sheets_with_filter_and_roles,
};
use curvebook_transform::{ImportPipelineOptions, ImportSourcePayload, apply_import_link_pipeline};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{CommandOutcome, EngineError, ErrorCode, ExternalPathPolicy, dag};

use super::super::convert::{
    PreselectedCells, SourceRemapMeta, remap_dependents_after_replace_import, remap_dependents_on_append_columns,
    validate_outbound_links_before_replace_import,
};
use super::super::{
    ImportFilterSchema, PlacementFields, ensure_insert_rows_does_not_split_linked_regions, ensure_mv_edit_preserves_calculated,
    ensure_range_outside_linked_regions, parse_import_filter_val, parse_table_kind, remap_after_insert_rows, resolve_decimal_char, resolve_delimiter,
    validate_outbound_live_links_on_insert_rows, validate_project_cell_budget, validate_project_cell_budget_after_change,
};
use crate::cmd::Ctx;
use crate::cmd::helpers::{
    bad_input, ensure_sheet_not_frozen, locate_target_and_info_indices, next_unique_sheet_id, parse_sheet_id, parse_subcolumn_mode,
    parse_variable_role, prune_shortened_series_overrides, require_data_sheet, snapshot_active_series_lengths, sync_info_linked_data_sheets,
};
use crate::cmd::project::{collect_all_sheet_ids, next_collision_free_sheet_id, recalculate_dirty_with_links_and_warnings};

use super::interchange::format_import_warning_text;
use super::{OwnedSourcePayload, apply_pipeline_with_split_info, check_inline_payload_len};

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct ImportCsvParams {
    /// Optional target sheet ID (auto-generated if omitted).
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet_id: Option<String>,
    /// Inline CSV/TSV content.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub csv: Option<String>,
    /// Filesystem path to CSV/TSV file.
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Column delimiter (`auto`, `,`, `\\t`/`tab`, `;`, or single character).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delimiter: Option<String>,
    /// Decimal separator (`.`, `,`, `dot`, `comma`, `period`, or `auto`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decimal_separator: Option<String>,
    /// Optional one-off thousands grouping separator (`auto`, `none`, `,`/`comma`, `.`/`period`, or ` `/`space`); must differ from `decimal_separator`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thousands_separator: Option<String>,
    /// Infer European decimal separator when ambiguous.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normalize_decimal: Option<bool>,
    /// Treat first row as column headers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub has_header: Option<bool>,
    /// Number of header rows to combine into column titles (default 1 when `has_header` is true).
    #[schemars(range(min = 0, max = 16))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub header_rows: Option<usize>,
    /// Treat first column as row titles.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub has_row_titles: Option<bool>,
    /// Replicate count per group (default 1).
    #[schemars(range(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replicates: Option<usize>,
    /// Subcolumn mode name or object.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subcolumn_mode: Option<Value>,
    /// Replace existing target sheet instead of placing into region.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replace: Option<bool>,
    /// Title for imported sheet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Target archetype (XY, Column, Grouped, Contingency, Survival, PartsOfWhole, MultipleVariables, Nested).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archetype: Option<String>,
    /// Optional import filter specification.
    #[schemars(with = "Option<ImportFilterSchema>")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter: Option<Value>,
    /// When importing from `path` into an existing sheet, keep a live file link.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<bool>,
    /// Split data rows into one sheet per distinct trimmed value in this zero-based column (new non-linked imports only; mutually exclusive with `filter.row_match`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub split_by_column: Option<usize>,
    /// Save skipped leading preamble `Key: Value` rows and plain-text notes into one shared linked InfoSheet (default false).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extract_preamble_info: Option<bool>,
    /// Upsert basename-only `Source File` / `Source Location` constants on a paired InfoSheet (defaults to true for live links, false for one-shot imports).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record_source_constants: Option<bool>,
    /// Convert elapsed time text X values (`h:mm:ss` / `m:ss`) to numeric elapsed values for XY tables (`seconds`, `minutes`, `hours`).
    #[schemars(schema_with = "convert_x_time_unit_schema")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub convert_x_time_unit: Option<String>,
    /// Optional per-column variable role overrides (`continuous`, `categorical`, or `label`) keyed by zero-based column index (`"0"`, `"1"`, ...) for `MultipleVariables` imports.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub column_roles: Option<BTreeMap<String, String>>,
    #[serde(flatten)]
    pub placement: PlacementFields,
}

fn parse_import_column_roles(
    raw: Option<&BTreeMap<String, String>>,
    effective_kind: Option<TableKind>,
    has_link: bool,
    targets_existing_without_replace: bool,
) -> Result<Option<BTreeMap<usize, VariableRole>>, EngineError> {
    let Some(map) = raw else {
        return Ok(None);
    };
    if map.is_empty() {
        return Ok(None);
    }
    if effective_kind != Some(TableKind::MultipleVariables) {
        return Err(bad_input("`column_roles` is only supported when importing as a `multiple_variables` table")
            .with_details(json!({ "pointer": "/column_roles" })));
    }
    if targets_existing_without_replace {
        return Err(bad_input("`column_roles` requires `replace: true` when importing into an existing sheet")
            .with_details(json!({ "pointer": "/column_roles" })));
    }
    if has_link {
        return Err(bad_input("`column_roles` cannot be combined with `link: true` yet; import without linking to lock variable roles")
            .with_details(json!({ "pointer": "/column_roles" })));
    }
    let mut parsed = BTreeMap::new();
    for (k, v) in map {
        let idx = k.trim().parse::<usize>().map_err(|_| {
            bad_input(format!("invalid `column_roles` column index `{k}`; expected a non-negative integer"))
                .with_details(json!({ "pointer": format!("/column_roles/{k}") }))
        })?;
        if parsed.contains_key(&idx) {
            return Err(bad_input(format!("duplicate `column_roles` entry for column index {idx} (key `{k}`)"))
                .with_details(json!({ "pointer": format!("/column_roles/{k}") })));
        }
        let role = parse_variable_role(v).map_err(|e| e.with_details(json!({ "pointer": format!("/column_roles/{k}") })))?;
        if role == VariableRole::Calculated {
            return Err(bad_input("`column_roles` supports `continuous`, `categorical`, or `label` (not `calculated`)")
                .with_details(json!({ "pointer": format!("/column_roles/{k}") })));
        }
        parsed.insert(idx, role);
    }
    Ok(Some(parsed))
}

fn convert_x_time_unit_schema(_gen: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "anyOf": [
            { "type": "string", "enum": ["seconds", "minutes", "hours"] },
            { "type": "null" }
        ]
    })
}

fn parse_x_time_unit(raw: &str) -> Result<XTimeUnit, EngineError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "seconds" | "second" | "sec" | "s" => Ok(XTimeUnit::Seconds),
        "minutes" | "minute" | "min" | "m" => Ok(XTimeUnit::Minutes),
        "hours" | "hour" | "hrs" | "hr" | "h" => Ok(XTimeUnit::Hours),
        other => Err(bad_input(format!("unsupported `convert_x_time_unit` `{other}`; expected \"seconds\", \"minutes\", or \"hours\""))
            .with_details(json!({ "pointer": "/convert_x_time_unit" }))),
    }
}

fn is_xy_temporal_x_warning(warning: &curvebook_format::ImportWarning) -> bool {
    warning.kind == curvebook_format::ImportWarningKind::CoercedValue
        && warning.message.starts_with("X column `")
        && (warning.message.contains("elapsed-time text cell(s)") || warning.message.contains("date text cell(s)"))
}

fn apply_xy_temporal_x_handling(ds: &mut DataSheet, convert_unit: Option<XTimeUnit>, warnings: &mut Vec<String>) -> Result<(), EngineError> {
    if ds.kind() != TableKind::Xy {
        if convert_unit.is_some() {
            return Err(bad_input("`convert_x_time_unit` is only supported when importing into an XY table")
                .with_details(json!({ "pointer": "/convert_x_time_unit" })));
        }
        return Ok(());
    }
    if let Some(unit) = convert_unit {
        convert_xy_time_x_cells(ds, unit)?;
    }
    warnings.extend(collect_xy_temporal_x_warnings(ds).iter().map(format_import_warning_text));
    Ok(())
}

pub(super) fn build_csv_options_with_filter(delimiter: char, decimal_separator: char, filter: &ImportFilterSpec) -> CsvOptions {
    let mut opts = build_csv_options(delimiter, decimal_separator);
    if !filter.missing_sentinels.is_empty() {
        opts.missing_sentinels = filter.missing_sentinels.clone();
    }
    opts.excluded_sentinels = filter.excluded_sentinels.clone();
    opts
}

pub(super) fn build_csv_options(delimiter: char, decimal_separator: char) -> CsvOptions {
    let mut opts = match (delimiter, decimal_separator) {
        ('\t', _) => CsvOptions::tsv(),
        (';', ',') => CsvOptions::european_csv(),
        _ => CsvOptions::csv(),
    };
    opts.delimiter = delimiter;
    opts.decimal_separator = decimal_separator;
    opts
}

fn empty_archetype_for_linked_replace(kind: TableKind, subcolumn_mode: SubcolumnMode) -> Result<TableArchetype, EngineError> {
    match kind {
        TableKind::Column => {
            let design_hint = if matches!(subcolumn_mode, SubcolumnMode::Single) {
                ColumnDesignHint::UnpairedReplicates
            } else {
                ColumnDesignHint::PrecomputedError
            };
            let design_hint =
                if matches!(subcolumn_mode, SubcolumnMode::RawReplicates(_)) { ColumnDesignHint::UnpairedReplicates } else { design_hint };
            Ok(TableArchetype::Column(ColumnTable::new_with_subcolumns(design_hint, subcolumn_mode, 0, 0)?))
        }
        TableKind::Grouped => Ok(TableArchetype::Grouped(GroupedTable::new(subcolumn_mode, 0, 0)?)),
        TableKind::Contingency => Ok(TableArchetype::Contingency(ContingencyTable::new(0, 0)?)),
        TableKind::MultipleVariables => Ok(TableArchetype::MultipleVariables(MultipleVariablesTable::new(0, 0)?)),
        TableKind::Nested => {
            let units = match subcolumn_mode {
                SubcolumnMode::RawReplicates(n) => n,
                _ => 1,
            };
            Ok(TableArchetype::Nested(NestedTable::new(1, units, 0)?))
        }
        TableKind::Xy | TableKind::Survival | TableKind::PartsOfWhole => Err(bad_input(format!(
            "`replace: true` with `link: true` is not supported for `{}` tables because live links populate data columns without separate X/time/label columns; omit `replace: true` or target a `Column`, `Grouped`, `Contingency`, `MultipleVariables`, or `Nested` table",
            kind.label()
        ))),
    }
}

fn shift_row_window_past_headers(filter: &mut ImportFilterSpec, skip_rows: usize) {
    if skip_rows == 0 {
        return;
    }
    filter.row_window = Some(match filter.row_window {
        Some((r0, r1)) => (r0.saturating_add(skip_rows), r1.saturating_add(skip_rows)),
        None => (skip_rows, usize::MAX),
    });
}

fn format_dropped_header_rows_warning(
    source_id: &str,
    start_row: usize,
    dropped_rows: usize,
    total_header_rows: usize,
    kept_bottom_header: bool,
) -> String {
    let first_1 = start_row.saturating_add(1);
    let last_1 = start_row.saturating_add(dropped_rows);
    let range_label = if dropped_rows == 1 { format!("row {first_1}") } else { format!("rows {first_1}..={last_1}") };
    let message = if kept_bottom_header {
        let kept_1 = start_row.saturating_add(total_header_rows);
        format!(
            "Existing-sheet/live-link CSV import supports a single header row; skipped {dropped_rows} of {total_header_rows} header row(s) ({range_label}) and kept row {kept_1} as column titles."
        )
    } else {
        format!(
            "Existing-sheet/live-link CSV import cannot combine {total_header_rows} header row(s) with transpose/unstack; skipped {dropped_rows} header row(s) ({range_label})."
        )
    };
    format_import_warning_text(&curvebook_format::ImportWarning::new(curvebook_format::ImportWarningKind::IgnoredSection, source_id, message))
}

fn configure_header_placement_for_pipeline(
    source_id: &str,
    base_filter: &ImportFilterSpec,
    header_rows: usize,
    explicit_propagate: Option<bool>,
    placement: &mut ImportPlacementSpec,
) -> (ImportFilterSpec, Option<String>) {
    let mut effective_filter = base_filter.clone();
    if header_rows == 0 {
        return (effective_filter, None);
    }
    let start_row = base_filter.row_window.map_or(0, |(r0, _)| r0);
    let can_promote = !placement.transpose && effective_filter.unstack_group_column.is_none() && explicit_propagate != Some(false);
    let warning = if can_promote {
        placement.propagate_title_header = true;
        let dropped = header_rows.saturating_sub(1);
        shift_row_window_past_headers(&mut effective_filter, dropped);
        (dropped > 0).then(|| format_dropped_header_rows_warning(source_id, start_row, dropped, header_rows, true))
    } else {
        shift_row_window_past_headers(&mut effective_filter, header_rows);
        (explicit_propagate != Some(false) && header_rows >= 2)
            .then(|| format_dropped_header_rows_warning(source_id, start_row, header_rows, header_rows, false))
    };
    (effective_filter, warning)
}

fn mint_csv_link_id(existing: Option<&DataSheet>, sheet_id: &SheetId) -> String {
    let existing_link_ids: HashSet<String> = existing.map(|d| d.linked_regions.iter().map(|r| r.id.clone()).collect()).unwrap_or_default();
    let base = format!("csv-link-{}", sheet_id.as_str());
    if !existing_link_ids.contains(&base) {
        return base;
    }
    let mut seq = 2usize;
    loop {
        let candidate = format!("csv-link-{}-{seq}", sheet_id.as_str());
        if !existing_link_ids.contains(&candidate) {
            return candidate;
        }
        seq = seq.saturating_add(1);
    }
}

pub(super) struct ExistingSheetCsvImport<'a> {
    pub(super) p: &'a ImportCsvParams,
    pub(super) filter: &'a ImportFilterSpec,
    pub(super) text: String,
    pub(super) source_digest: String,
    pub(super) csv_opts: &'a CsvOptions,
    pub(super) thousands_override: Option<Option<char>>,
    pub(super) subcolumn_mode: SubcolumnMode,
    pub(super) convert_unit: Option<XTimeUnit>,
    pub(super) column_roles: Option<&'a BTreeMap<usize, VariableRole>>,
    pub(super) policy: &'a ExternalPathPolicy,
}

fn import_replace_linked_csv(
    doc: &mut ProjectDocument,
    id: &SheetId,
    info_id: Option<&SheetId>,
    title: String,
    kind: TableKind,
    req: &ExistingSheetCsvImport<'_>,
) -> Result<(Option<SheetId>, Vec<String>), EngineError> {
    let ExistingSheetCsvImport { p, filter, text, csv_opts, subcolumn_mode, policy, .. } = req;
    let Some(path) = p.path.as_deref() else {
        return Err(bad_input("`link: true` with `replace: true` requires a file `path` (cannot link inline `csv`)"));
    };
    if p.extract_preamble_info.unwrap_or(false) || csv_opts.has_row_titles {
        return Err(bad_input("`link: true` with `replace: true` cannot be combined with `extract_preamble_info` or `has_row_titles`"));
    }
    let archetype = empty_archetype_for_linked_replace(kind, *subcolumn_mode)?;
    let mut imported = DataSheet::new(id.clone(), title, archetype)?;
    imported.info_sheet_id = info_id.cloned();
    if let Some(mut sd) = doc.data_sheet(id).and_then(|ds| ds.study_design.clone()) {
        let new_cols = imported.archetype.column_count();
        sd.map_columns(|c| (c < new_cols).then_some(c));
        imported.study_design = Some(sd);
    }

    let mut source = LinkSource::ExternalDelimitedFile {
        path: path.to_owned(),
        relative_path: None,
        delimiter: csv_opts.delimiter,
        decimal_separator: csv_opts.decimal_separator,
    };
    policy.normalize_stored_link_source(&mut source)?;
    let record_constants = p.record_source_constants.unwrap_or(true);
    let mut placement = ImportPlacementSpec {
        mode: PlacementMode::Overwrite,
        anchor: CellCoord::default(),
        propagate_title_header: p.placement.propagate_title_header.unwrap_or(csv_opts.header_rows >= 1),
        skip_contiguous_blanks: p.placement.skip_contiguous_blanks.unwrap_or(false),
        transpose: p.placement.transpose.unwrap_or(false),
        ..ImportPlacementSpec::default()
    };
    let (effective_filter, header_warning) =
        configure_header_placement_for_pipeline(id.as_str(), filter, csv_opts.header_rows, p.placement.propagate_title_header, &mut placement);
    let link_spec = ImportLinkSpec { source, filter: effective_filter, placement };
    let opts = ImportPipelineOptions {
        link_id: Some(mint_csv_link_id(None, id)),
        provenance_summary: Some(String::from("Imported CSV link")),
        ..ImportPipelineOptions::default()
    };
    let mut info_copy = info_id.and_then(|iid| doc.info_sheet(iid)).cloned();
    let report = apply_import_link_pipeline(
        &mut imported,
        &link_spec,
        ImportSourcePayload::DelimitedText { text, delimiter: csv_opts.delimiter, decimal_separator: csv_opts.decimal_separator },
        &opts,
        info_copy.as_mut(),
    )?;
    if let Some(reg) = imported.linked_regions.last_mut() {
        reg.source_digest = Some(req.source_digest.clone());
        reg.record_source_constants = record_constants;
    }
    if record_constants && let Some(ref mut info) = info_copy {
        super::provenance::upsert_external_source_info_constants(info, &link_spec.source, None, None);
    }
    imported.prune_stale_exclusion_notes();
    imported.prune_stale_cell_metadata();
    validate_project_cell_budget_after_change(doc, Some(id), imported.archetype.allocated_cell_slots())?;
    let previous_ds = doc.data_sheet(id).cloned();
    if let Some(before) = previous_ds.as_ref() {
        validate_outbound_links_before_replace_import(doc, id, before, &imported)?;
    }
    if let (Some(iid), Some(updated_info)) = (info_id, info_copy)
        && let Some(slot) = doc.info_sheet_mut(iid)
    {
        *slot = updated_info;
    }
    let after_for_remap = previous_ds.is_some().then(|| imported.clone());
    if let Some(slot) = doc.data_sheet_mut(id) {
        *slot = imported;
    }
    let mut warnings = Vec::with_capacity(report.warnings.len() + usize::from(header_warning.is_some()));
    if let Some(w) = header_warning {
        warnings.push(w);
    }
    warnings.extend(report.warnings);
    if let (Some(before), Some(after)) = (previous_ds.as_ref(), after_for_remap.as_ref()) {
        warnings.extend(remap_dependents_after_replace_import(doc, id, before, after));
    }
    Ok((None, warnings))
}

pub(super) fn import_into_existing_sheet(
    doc: &mut ProjectDocument,
    id: &SheetId,
    req: ExistingSheetCsvImport<'_>,
) -> Result<(Option<SheetId>, Vec<String>), EngineError> {
    let (info_id, cur_title, cur_kind, existing_rows_before) = {
        let ds = require_data_sheet(doc, id)?;
        ensure_sheet_not_frozen(ds)?;
        (ds.info_sheet_id.clone(), ds.title.clone(), ds.archetype.kind(), ds.archetype.row_count())
    };
    if req.p.replace.unwrap_or(false) && req.p.link.unwrap_or(false) {
        let title = req.p.title.as_deref().unwrap_or(&cur_title).to_owned();
        let kind = match req.p.archetype.as_deref() {
            Some(k) => parse_table_kind(k)?,
            None => cur_kind,
        };
        return import_replace_linked_csv(doc, id, info_id.as_ref(), title, kind, &req);
    }
    let ExistingSheetCsvImport { p, filter, text, source_digest, csv_opts, thousands_override, subcolumn_mode, convert_unit, column_roles, policy } =
        req;
    let delimiter = csv_opts.delimiter;
    let decimal_separator = csv_opts.decimal_separator;
    let keep_link = p.link.unwrap_or(false);
    if p.replace.unwrap_or(false) {
        let title = p.title.as_deref().unwrap_or(&cur_title).to_owned();
        let kind = match p.archetype.as_deref() {
            Some(k) => parse_table_kind(k)?,
            None => cur_kind,
        };
        let extract_preamble = p.extract_preamble_info.unwrap_or(false);
        let mut multi = import_csv_sheets_with_filter_and_roles(
            id.clone(),
            title,
            &text,
            &CsvFilteredImportSpec {
                target_kind: kind,
                subcolumn_mode,
                opts: csv_opts,
                filter,
                split_by_column: None,
                extract_preamble_info: extract_preamble,
            },
            column_roles,
        )?;
        let mut imported = multi.sheets.pop().ok_or_else(|| EngineError::with_code(ErrorCode::InternalError, "CSV import returned no sheets"))?;
        let created_info = multi.info_sheet;
        let mut warnings: Vec<String> =
            multi.warnings.iter().filter(|w| convert_unit.is_none() || !is_xy_temporal_x_warning(w)).map(format_import_warning_text).collect();
        if convert_unit.is_some() {
            apply_xy_temporal_x_handling(&mut imported, convert_unit, &mut warnings)?;
        }
        validate_project_cell_budget_after_change(doc, Some(id), imported.archetype.allocated_cell_slots())?;
        let previous_ds = doc.data_sheet(id).cloned();
        if let Some(before) = previous_ds.as_ref() {
            validate_outbound_links_before_replace_import(doc, id, before, &imported)?;
        }
        let new_info_id = if let Some(mut info) = created_info {
            let next_count = doc.total_sheet_count().saturating_add(1);
            if next_count > MAX_SHEETS_PER_PROJECT {
                return Err(EngineError::from(DocError::TooManySheets { count: next_count, max: MAX_SHEETS_PER_PROJECT }));
            }
            let mut reserved = collect_all_sheet_ids(doc);
            if reserved.contains(info.id.as_str()) {
                info.id = next_collision_free_sheet_id(&info.id, &mut reserved)?;
            }
            let added_info_id = info.id.clone();
            info.linked_data_sheets = vec![id.clone()];
            imported.info_sheet_id = Some(added_info_id.clone());
            doc.add_info_sheet(info)?;
            Some(added_info_id)
        } else {
            imported.info_sheet_id = info_id;
            None
        };
        if let Some(mut sd) = previous_ds.as_ref().and_then(|ds| ds.study_design.clone()) {
            let new_cols = imported.archetype.column_count();
            sd.map_columns(|c| (c < new_cols).then_some(c));
            imported.study_design = Some(sd);
        }
        let after_for_remap = previous_ds.is_some().then(|| imported.clone());
        if let Some(slot) = doc.data_sheet_mut(id) {
            *slot = imported;
        }
        if new_info_id.is_some() {
            sync_info_linked_data_sheets(doc, &HashSet::new());
        }
        if let (Some(before), Some(after)) = (previous_ds.as_ref(), after_for_remap.as_ref()) {
            warnings.extend(remap_dependents_after_replace_import(doc, id, before, after));
        }
        return Ok((new_info_id, warnings));
    }
    let mut placement = p.placement.to_placement_spec(false)?;
    // Preserve headerless default for existing-sheet placement when neither `has_header` nor `header_rows` is given.
    let explicit_header_rows = match (p.header_rows, p.has_header) {
        (Some(n), _) => n,
        (None, Some(b)) => usize::from(b),
        (None, None) => 0,
    };
    let (effective_filter, header_warning) =
        configure_header_placement_for_pipeline(id.as_str(), filter, explicit_header_rows, p.placement.propagate_title_header, &mut placement);
    let mut source = match p.path.as_deref() {
        Some(path) if keep_link => LinkSource::ExternalDelimitedFile { path: path.to_owned(), relative_path: None, delimiter, decimal_separator },
        _ => LinkSource::Clipboard,
    };
    policy.normalize_stored_link_source(&mut source)?;
    let link_spec = ImportLinkSpec { source, filter: effective_filter, placement };
    let (target_idx, info_idx) = locate_target_and_info_indices(doc, id, info_id.as_ref())?;
    let csv_link_id = keep_link.then(|| mint_csv_link_id(doc.data_sheets.get(target_idx), id));
    let opts = ImportPipelineOptions {
        link_id: csv_link_id,
        provenance_summary: if keep_link { Some(String::from("Imported CSV link")) } else { None },
        thousands_separator_override: thousands_override,
        ..ImportPipelineOptions::default()
    };
    let link_before = doc.data_sheets.get(target_idx).map_or(0, |d| d.linked_regions.len());
    let has_calc_mv = doc.data_sheets.get(target_idx).is_some_and(|d| {
        matches!(
            &d.archetype,
            TableArchetype::MultipleVariables(mv) if mv.variables.iter().any(|v| matches!(v.source, VariableSource::Calculated { .. }))
        )
    });
    let pre_import_snapshot = doc.data_sheets.get(target_idx).cloned();
    let pre_insert_entry_orders = (link_spec.placement.mode == PlacementMode::InsertRows && link_spec.placement.anchor.row < existing_rows_before)
        .then(|| super::super::sort_rows::capture_mv_entry_order_snapshot(doc, id, 1));
    let payload = OwnedSourcePayload::Delimited { text, delimiter, decimal_separator, source_digest: source_digest.clone() };
    let report = apply_pipeline_with_split_info(doc, target_idx, info_idx, &link_spec, &payload, &opts)?;
    let record_constants = p.record_source_constants.unwrap_or(keep_link);
    if keep_link
        && let Some(ds) = doc.data_sheets.get_mut(target_idx)
        && let Some(reg) = ds.linked_regions.last_mut()
    {
        reg.source_digest = Some(source_digest);
        reg.record_source_constants = record_constants;
    }
    if record_constants
        && link_spec.source.is_external()
        && let Some(idx) = info_idx
        && let Some(info) = doc.info_sheets.get_mut(idx)
    {
        super::provenance::upsert_external_source_info_constants(info, &link_spec.source, None, None);
    }
    // `Session::execute` rolls back the full document on any error (`CB-1648`).
    validate_project_cell_budget(doc)?;
    if let (Some(prev_ds), Some(new_ds)) = (pre_import_snapshot.as_ref(), doc.data_sheets.get(target_idx)) {
        if has_calc_mv {
            ensure_mv_edit_preserves_calculated(prev_ds, new_ds, report.cols_placed, report.target_range)?;
        }
        if let Some(conflict_detail) = dag::find_linked_mv_header_conflict(doc, prev_ds, new_ds) {
            return Err(EngineError::with_code(ErrorCode::Conflict, conflict_detail)
                .with_remediation("Disable `propagate_title_header` or adjust calculated variable formulas before importing headers."));
        }
        if link_before > 0 && report.rows_placed > 0 && report.cols_placed > 0 {
            ensure_range_outside_linked_regions(prev_ds, report.target_range, "import into")?;
            if matches!(link_spec.placement.mode, PlacementMode::InsertRows) {
                let shift_span = SheetCellRange::new(
                    CellCoord::new(link_spec.placement.anchor.row, report.target_range.start.col, report.target_range.start.subcol),
                    CellCoord::new(usize::MAX, report.target_range.end.col, report.target_range.end.subcol),
                );
                ensure_range_outside_linked_regions(prev_ds, shift_span, "insert rows into")?;
                ensure_insert_rows_does_not_split_linked_regions(prev_ds, link_spec.placement.anchor.row)?;
            }
        }
        if matches!(link_spec.placement.mode, PlacementMode::InsertRows)
            && link_spec.placement.anchor.row < existing_rows_before
            && report.rows_placed > 0
        {
            validate_outbound_live_links_on_insert_rows(doc, id, link_spec.placement.anchor.row)?;
        }
    }
    let mut placement_warnings = Vec::with_capacity(report.warnings.len() + usize::from(header_warning.is_some()));
    if let Some(w) = header_warning {
        placement_warnings.push(w);
    }
    placement_warnings.extend(report.warnings);
    if let Some(target_ds) = doc.data_sheets.get_mut(target_idx) {
        if !keep_link {
            target_ds.linked_regions.truncate(link_before);
        }
        apply_xy_temporal_x_handling(target_ds, convert_unit, &mut placement_warnings)?;
    }
    remap_after_csv_placement(
        doc,
        id,
        pre_import_snapshot.as_ref(),
        &link_spec.placement,
        report.rows_placed,
        pre_insert_entry_orders,
        &mut placement_warnings,
    )?;
    Ok((info_idx.and(info_id), placement_warnings))
}

fn remap_after_csv_placement(
    doc: &mut ProjectDocument,
    id: &SheetId,
    pre_import_snapshot: Option<&DataSheet>,
    placement: &ImportPlacementSpec,
    rows_placed: usize,
    pre_insert_entry_orders: Option<super::super::sort_rows::MvEntryOrderSnapshot>,
    placement_warnings: &mut Vec<String>,
) -> Result<(), EngineError> {
    // Lock unselected `MultipleRowTTests` and remap Grouped flat cell indices whenever non-replace
    // CSV placement grows the table's column count under any `PlacementMode` (`F14`, `F41`).
    if let Some(prev_ds) = pre_import_snapshot {
        let old_cols = prev_ds.archetype.column_count();
        let new_cols = doc.data_sheet(id).map_or(old_cols, |d| d.archetype.column_count());
        if new_cols > old_cols {
            let source_meta = SourceRemapMeta::from_data_sheet(prev_ds);
            placement_warnings.extend(remap_dependents_on_append_columns(doc, id, prev_ds.kind(), old_cols, new_cols, &source_meta));
        }
    }
    let existing_rows_before = pre_import_snapshot.map_or(0, |d| d.archetype.row_count());
    let appended_rows = doc.data_sheet(id).map_or(0, |d| d.archetype.row_count()).saturating_sub(existing_rows_before);
    if placement.mode == PlacementMode::InsertRows && placement.anchor.row < existing_rows_before && rows_placed > 0 {
        if let Some(snap) = pre_insert_entry_orders {
            let _ = super::super::sort_rows::apply_mv_entry_order_snapshot(doc, id, snap);
        }
        placement_warnings.extend(remap_after_insert_rows(doc, id, placement.anchor.row, rows_placed, existing_rows_before)?);
    } else if placement.mode == PlacementMode::AppendRows && appended_rows > 0 {
        placement_warnings.extend(remap_after_insert_rows(doc, id, existing_rows_before, appended_rows, existing_rows_before)?);
    }
    Ok(())
}

fn validate_csv_mode_applicability(p: &ImportCsvParams, filter: &ImportFilterSpec, targets_existing: bool) -> Result<(), EngineError> {
    if p.csv.is_some() && p.path.is_some() {
        return Err(crate::cmd::helpers::bad_input_ptr("/path", "table.importCsv accepts either `csv` or `path`, not both"));
    }
    if matches!((p.has_header, p.header_rows), (Some(false), Some(n)) if n > 0) {
        return Err(crate::cmd::helpers::bad_input_ptr("/header_rows", "contradictory `has_header: false` and `header_rows > 0`"));
    }
    if matches!((p.has_header, p.header_rows), (Some(true), Some(0))) {
        return Err(crate::cmd::helpers::bad_input_ptr("/header_rows", "contradictory `has_header: true` and `header_rows: 0`"));
    }
    let replace = p.replace.unwrap_or(false);
    let link = p.link.unwrap_or(false);
    let reject_pipeline_only_filter = |reason: &str| -> Result<(), EngineError> {
        if filter.unstack_group_column.is_some() {
            return Err(crate::cmd::helpers::bad_input_ptr("/filter/unstack_group_column", format!("`filter.unstack_group_column` {reason}")));
        }
        if filter.baseline.is_some() {
            return Err(crate::cmd::helpers::bad_input_ptr("/filter/baseline", format!("`filter.baseline` {reason}")));
        }
        if filter.exclude_row_predicate.is_some() {
            return Err(crate::cmd::helpers::bad_input_ptr("/filter/exclude_row_predicate", format!("`filter.exclude_row_predicate` {reason}")));
        }
        Ok(())
    };
    if !targets_existing {
        if link {
            return Err(crate::cmd::helpers::bad_input_ptr("/link", "`link: true` applies only when importing into an existing `sheet_id`"));
        }
        if replace {
            return Err(crate::cmd::helpers::bad_input_ptr("/replace", "`replace: true` applies only when importing into an existing `sheet_id`"));
        }
        if p.placement.has_any() {
            return Err(bad_input(
                "placement options (`anchor`, `start_*`, `mode`, `transpose`, etc.) apply only when importing into an existing sheet",
            ));
        }
        if p.record_source_constants == Some(true) {
            return Err(crate::cmd::helpers::bad_input_ptr(
                "/record_source_constants",
                "`record_source_constants: true` applies only when creating an external live link on an existing sheet",
            ));
        }
        reject_pipeline_only_filter("applies only when importing into an existing sheet with `replace: false` or `link: true`")?;
    } else if !replace {
        if link && p.path.is_none() {
            return Err(crate::cmd::helpers::bad_input_ptr("/link", "`link: true` requires a file `path` (cannot link inline `csv`)"));
        }
        if !link && p.record_source_constants == Some(true) {
            return Err(crate::cmd::helpers::bad_input_ptr("/record_source_constants", "`record_source_constants: true` requires `link: true`"));
        }
        for (present, ptr, name) in [
            (p.archetype.is_some(), "/archetype", "archetype"),
            (p.title.is_some(), "/title", "title"),
            (p.replicates.is_some(), "/replicates", "replicates"),
            (p.subcolumn_mode.is_some(), "/subcolumn_mode", "subcolumn_mode"),
            (p.has_row_titles.is_some(), "/has_row_titles", "has_row_titles"),
            (p.extract_preamble_info == Some(true), "/extract_preamble_info", "extract_preamble_info"),
        ] {
            if present {
                return Err(crate::cmd::helpers::bad_input_ptr(
                    ptr,
                    format!("`{name}` applies only when creating a new sheet or with `replace: true`"),
                ));
            }
        }
    } else if !link {
        if p.placement.has_any() {
            return Err(bad_input("placement options cannot be combined with `replace: true` without `link: true`"));
        }
        if p.record_source_constants == Some(true) {
            return Err(crate::cmd::helpers::bad_input_ptr("/record_source_constants", "`record_source_constants: true` requires `link: true`"));
        }
        reject_pipeline_only_filter("cannot be combined with `replace: true` without `link: true`")?;
    } else {
        if p.placement.anchor.is_some()
            || p.placement.start_row.is_some()
            || p.placement.start_col.is_some()
            || p.placement.start_subcol.is_some()
            || p.placement.mode.is_some()
        {
            return Err(bad_input("`anchor`, `start_*`, and `mode` cannot be combined with `replace: true` and `link: true`"));
        }
    }
    Ok(())
}

pub(crate) fn exec_import_csv(ctx: &mut Ctx<'_>, p: ImportCsvParams) -> Result<CommandOutcome, EngineError> {
    if let Some(ref title) = p.title {
        validate_title(title)?;
    }
    let filter = parse_import_filter_val(p.filter.as_ref())?;
    let convert_unit = p.convert_x_time_unit.as_deref().map(parse_x_time_unit).transpose()?;
    let policy = ctx.session.path_policy.clone();
    let session = &mut *ctx.session;
    let doc = &mut session.doc;
    let id = match p.sheet_id.as_deref() {
        Some(raw_id) => parse_sheet_id(raw_id)?,
        None => next_unique_sheet_id(doc, "data")?,
    };
    let targets_existing = doc.data_sheet(&id).is_some();
    validate_csv_mode_applicability(&p, &filter, targets_existing)?;
    if p.split_by_column.is_some() {
        if targets_existing || p.link == Some(true) {
            return Err(EngineError::with_code(
                ErrorCode::BadInput,
                "`split_by_column` cannot be used when targeting an existing sheet or with `link: true`",
            )
            .with_remediation("Use `filter.row_match` to import one matching block into an existing or linked sheet, or target a new unlinked sheet to split all blocks."));
        }
        if filter.row_match.is_some() {
            return Err(EngineError::with_code(
                ErrorCode::BadInput,
                "cannot combine `split_by_column` and `filter.row_match` in the same `table.importCsv` call",
            )
            .with_remediation("Use `split_by_column` to split into one sheet per block, or `filter.row_match` to keep a single block."));
        }
    }

    let (text, source_digest) = if let Some(inline) = &p.csv {
        check_inline_payload_len(inline.len(), MAX_CSV_FILE_BYTES, "CSV")?;
        (inline.clone(), super::provenance::short_sha256_hex(inline.as_bytes()))
    } else if let Some(path) = &p.path {
        let raw_bytes = policy.read_binary_file(path, "CSV", MAX_CSV_FILE_BYTES)?;
        let digest = super::provenance::short_sha256_hex(&raw_bytes);
        let decoded = curvebook_format::decode_delimited_text_bytes(&raw_bytes, "CSV")?;
        (decoded, digest)
    } else {
        return Err(EngineError::with_code(ErrorCode::BadInput, "table.importCsv requires `path` or `csv`")
            .with_remediation("Provide a CSV/TSV file `path` or inline `csv` text."));
    };

    let delimiter = resolve_delimiter(p.delimiter.as_deref(), p.decimal_separator.as_deref(), &text)?;
    let decimal_separator = resolve_decimal_char(p.decimal_separator.as_deref(), p.normalize_decimal.unwrap_or(false), &text, delimiter)?;
    let explicit_thousands = super::super::schema::parse_thousands_separator_opt(p.thousands_separator.as_deref(), decimal_separator)?;
    if targets_existing && p.link == Some(true) && explicit_thousands.is_some() {
        return Err(bad_input(
            "`thousands_separator` cannot be combined with `link: true` because live links reload using automatic separator detection",
        )
        .with_details(json!({ "pointer": "/thousands_separator" })));
    }
    let mut csv_opts = build_csv_options_with_filter(delimiter, decimal_separator, &filter);
    match explicit_thousands {
        Some(explicit) => csv_opts.thousands_separator = explicit,
        None => {
            let (inferred_dec, inferred_thousands) = crate::cmd::table::schema::infer_number_separators_for_delimiter(&text, delimiter);
            if inferred_dec == decimal_separator {
                csv_opts.thousands_separator = inferred_thousands;
            }
        }
    }
    if let Some(header_rows) = p.header_rows {
        csv_opts.header_rows = header_rows;
    } else if let Some(first_row_titles) = p.has_header {
        csv_opts.header_rows = usize::from(first_row_titles);
    }
    if let Some(has_row_titles) = p.has_row_titles {
        csv_opts.has_row_titles = has_row_titles;
    }
    let target_kind =
        if targets_existing { doc.data_sheet(&id).map(DataSheet::kind) } else { Some(parse_table_kind(p.archetype.as_deref().unwrap_or("xy"))?) };
    let effective_kind = if targets_existing && p.replace.unwrap_or(false) {
        match p.archetype.as_deref() {
            Some(raw) => Some(parse_table_kind(raw)?),
            None => target_kind,
        }
    } else {
        target_kind
    };
    if convert_unit.is_some() {
        if effective_kind != Some(TableKind::Xy) {
            return Err(bad_input("`convert_x_time_unit` is only supported when importing into an XY table")
                .with_details(json!({ "pointer": "/convert_x_time_unit" })));
        }
        if targets_existing && p.link == Some(true) {
            return Err(bad_input("`convert_x_time_unit` cannot be combined with `link: true` because live links reload directly from the file")
                .with_details(json!({ "pointer": "/convert_x_time_unit" })));
        }
    }
    let subcolumn_mode = parse_subcolumn_mode(p.subcolumn_mode.as_ref(), p.replicates, effective_kind)?;
    let column_roles = parse_import_column_roles(
        p.column_roles.as_ref(),
        effective_kind,
        targets_existing && p.link == Some(true),
        targets_existing && p.replace != Some(true),
    )?;

    let mut dirty_seeds: Vec<SheetId> = Vec::new();
    let mut imported_sheet_ids: Vec<String> = Vec::new();
    let mut created_info_sheet_id: Option<SheetId> = None;
    let mut import_warnings: Vec<String> = Vec::new();
    let (primary_id, primary_title, before_active) = if targets_existing {
        let before = snapshot_active_series_lengths(doc, &id);
        dirty_seeds.push(id.clone());
        let preselected = PreselectedCells::capture(doc, &id);
        let (updated_info, warns) = import_into_existing_sheet(
            doc,
            &id,
            ExistingSheetCsvImport {
                p: &p,
                filter: &filter,
                text,
                source_digest,
                csv_opts: &csv_opts,
                thousands_override: explicit_thousands,
                subcolumn_mode,
                convert_unit,
                column_roles: column_roles.as_ref(),
                policy: &policy,
            },
        )?;
        PreselectedCells::follow_size_change_after_import(preselected, doc, &id, p.replace.unwrap_or(false));
        import_warnings.extend(warns);
        if let Some(info_id) = updated_info {
            dirty_seeds.push(info_id.clone());
            if p.replace.unwrap_or(false) {
                created_info_sheet_id = Some(info_id);
            }
        }
        let title = doc.data_sheet(&id).map(|d| d.title.clone()).unwrap_or_default();
        imported_sheet_ids.push(id.as_str().to_owned());
        (id.clone(), title, Some(before))
    } else {
        let title = p.title.as_deref().unwrap_or("Imported CSV");
        let kind = parse_table_kind(p.archetype.as_deref().unwrap_or("xy"))?;
        let mut multi = import_csv_sheets_with_filter_and_roles(
            id.clone(),
            title,
            &text,
            &CsvFilteredImportSpec {
                target_kind: kind,
                subcolumn_mode,
                opts: &csv_opts,
                filter: &filter,
                split_by_column: p.split_by_column,
                extract_preamble_info: p.extract_preamble_info.unwrap_or(false),
            },
            column_roles.as_ref(),
        )?;
        let added_sheet_count = multi.sheets.len().saturating_add(usize::from(multi.info_sheet.is_some()));
        let total_sheets = doc.total_sheet_count().saturating_add(added_sheet_count);
        if total_sheets > MAX_SHEETS_PER_PROJECT {
            return Err(EngineError::from(DocError::TooManySheets { count: total_sheets, max: MAX_SHEETS_PER_PROJECT }));
        }
        let existing_cells = doc.total_allocated_cells()?;
        let added_cells = multi.sheets.iter().try_fold(0_usize, |acc, ds| {
            let slots = ds.archetype.allocated_cell_slots();
            validate_project_cells(acc, slots)?;
            Ok::<usize, EngineError>(acc.saturating_add(slots))
        })?;
        validate_project_cells(existing_cells, added_cells)?;

        let mut reserved = collect_all_sheet_ids(doc);
        let preserve_explicit_single_id = p.split_by_column.is_none() && p.sheet_id.is_some();
        for ds in &mut multi.sheets {
            if !preserve_explicit_single_id {
                if reserved.contains(ds.id.as_str()) {
                    ds.id = next_collision_free_sheet_id(&ds.id, &mut reserved)?;
                } else {
                    reserved.insert(ds.id.as_str().to_owned());
                }
            } else {
                reserved.insert(ds.id.as_str().to_owned());
            }
        }
        let final_sheet_ids: Vec<SheetId> = multi.sheets.iter().map(|s| s.id.clone()).collect();
        if let Some(ref mut info) = multi.info_sheet {
            if reserved.contains(info.id.as_str()) {
                info.id = next_collision_free_sheet_id(&info.id, &mut reserved)?;
            } else {
                reserved.insert(info.id.as_str().to_owned());
            }
            info.linked_data_sheets = final_sheet_ids.clone();
            for ds in &mut multi.sheets {
                ds.info_sheet_id = Some(info.id.clone());
            }
            created_info_sheet_id = Some(info.id.clone());
        }
        let primary = multi
            .sheets
            .first()
            .map(|s| (s.id.clone(), s.title.clone()))
            .ok_or_else(|| EngineError::with_code(ErrorCode::InternalError, "CSV import produced no data sheets"))?;
        for mut ds in multi.sheets {
            if convert_unit.is_some() {
                apply_xy_temporal_x_handling(&mut ds, convert_unit, &mut import_warnings)?;
            }
            dirty_seeds.push(ds.id.clone());
            imported_sheet_ids.push(ds.id.as_str().to_owned());
            doc.add_data_sheet(ds)?;
        }
        if let Some(info) = multi.info_sheet {
            dirty_seeds.push(info.id.clone());
            doc.add_info_sheet(info)?;
            sync_info_linked_data_sheets(doc, &HashSet::new());
        }
        import_warnings
            .extend(multi.warnings.iter().filter(|w| convert_unit.is_none() || !is_xy_temporal_x_warning(w)).map(format_import_warning_text));
        (primary.0, primary.1, None)
    };

    let (recalc, link_warnings) =
        recalculate_dirty_with_links_and_warnings(doc, &dirty_seeds, None, Some(ctx.cancelled), &mut session.recalc_fingerprints)?;
    import_warnings.extend(link_warnings);
    if let Some(before) = before_active.as_deref() {
        prune_shortened_series_overrides(doc, &primary_id, before);
    }
    let message = match recalc.failure_note() {
        Some(note) => format!("imported CSV into data sheet{note}"),
        None => String::from("imported CSV into data sheet"),
    };
    let mut payload = json!({
        "sheet_id": primary_id.as_str(),
        "title": primary_title,
        "imported_sheet_ids": imported_sheet_ids,
        "recalculated_sheets": recalc.recalculated_sheets,
        "refreshed_links": recalc.refreshed_links,
        "failed_count": recalc.failed_result_sheets.len(),
        "failed_result_sheets": recalc.failed_json(),
    });
    if let Some(ref info_id) = created_info_sheet_id
        && let Some(obj) = payload.as_object_mut()
    {
        obj.insert(String::from("info_sheet_id"), json!(info_id.as_str()));
    }
    let mut outcome = CommandOutcome::mutated("table.importCsv", message, payload);
    if targets_existing
        && p.link.unwrap_or(false)
        && let Some(ref path) = p.path
    {
        let _ = ctx.session.authorize_external_link_path(std::path::Path::new(path))?;
    }
    outcome.warnings = import_warnings;
    Ok(outcome)
}

// ---------------------------------------------------------------------------
// 15. table.exportCsv
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Session;

    #[test]
    fn f30_existing_sheet_multi_row_header_warns_about_dropped_rows() {
        let dir = curvebook_testkit::harness::TempDirGuard::new("f30_multi_row_hdr").unwrap();
        let csv_path = dir.path().join("multi_hdr.csv");
        std::fs::write(&csv_path, "GroupA,GroupA,GroupB,GroupB\nRep1,Rep2,Rep1,Rep2\n1,2,3,4\n").unwrap();

        for (label, replace, link, path_opt, csv_opt) in [
            ("replace_link", true, true, Some(csv_path.display().to_string()), None),
            ("no_replace_link", false, true, Some(csv_path.display().to_string()), None),
            ("no_replace_inline", false, false, None, Some("GroupA,GroupA,GroupB,GroupB\nRep1,Rep2,Rep1,Rep2\n1,2,3,4\n".to_owned())),
        ] {
            let mut session = Session::new();
            session.execute("sheet.createData", json!({ "sheet_id": "t1", "title": "Target", "kind": "column", "cols": 4, "rows": 2 })).unwrap();
            let mut params = json!({
                "sheet_id": "t1",
                "header_rows": 2,
                "replace": replace,
                "link": link,
            });
            if let Some(p) = path_opt {
                params["path"] = json!(p);
            }
            if let Some(c) = csv_opt {
                params["csv"] = json!(c);
            }
            let out = session.execute("table.importCsv", params).unwrap();
            assert!(
                out.warnings.iter().any(|w| w.contains("1 of 2 header row(s)") && w.contains("row 1") && w.contains("row 2")),
                "{label}: expected warning naming dropped header row 1 of 2, got warnings={:?}",
                out.warnings
            );
            let ds = session.document().data_sheet(&SheetId::new("t1")).unwrap();
            assert_eq!(ds.cell(CellCoord::new(0, 0, 0)).and_then(|c| c.active_number()), Some(1.0), "{label}: first data cell");
            assert_eq!(ds.cell(CellCoord::new(0, 3, 0)).and_then(|c| c.active_number()), Some(4.0), "{label}: fourth data cell");
        }

        // Single header row and explicit propagate_title_header=false must not emit dropped-header warning.
        let mut session = Session::new();
        session.execute("sheet.createData", json!({ "sheet_id": "s1", "title": "Single", "kind": "column", "cols": 2, "rows": 1 })).unwrap();
        let out_single =
            session.execute("table.importCsv", json!({ "sheet_id": "s1", "csv": "A,B\n1,2\n", "has_header": true, "replace": false })).unwrap();
        assert!(!out_single.warnings.iter().any(|w| w.contains("header row")), "single header should not warn: {:?}", out_single.warnings);

        let out_skip = session
            .execute(
                "table.importCsv",
                json!({ "sheet_id": "s1", "csv": "A,B\n3,4\n", "has_header": true, "propagate_title_header": false, "replace": false }),
            )
            .unwrap();
        assert!(
            !out_skip.warnings.iter().any(|w| w.contains("header row")),
            "explicit propagate_title_header=false should not warn: {:?}",
            out_skip.warnings
        );

        // `header_rows: 3` with `row_window: [1, 10]` shifts 1-based row numbers accordingly.
        let mut s_win = Session::new();
        s_win.execute("sheet.createData", json!({ "sheet_id": "w1", "title": "Win", "kind": "column", "cols": 2, "rows": 2 })).unwrap();
        let out_win = s_win
            .execute(
                "table.importCsv",
                json!({
                    "sheet_id": "w1",
                    "csv": "PreambleA,PreambleB\nTier1A,Tier1B\nTier2A,Tier2B\nColA,ColB\n10,20\n",
                    "header_rows": 3,
                    "filter": { "row_window": [1, 10] },
                    "replace": false,
                }),
            )
            .unwrap();
        assert!(
            out_win.warnings.iter().any(|w| w.contains("2 of 3 header row(s)") && w.contains("rows 2..=3") && w.contains("row 4")),
            "unexpected row_window warning: {:?}",
            out_win.warnings
        );
        let ds_win = s_win.document().data_sheet(&SheetId::new("w1")).unwrap();
        assert_eq!(ds_win.cell(CellCoord::new(0, 0, 0)).and_then(|c| c.active_number()), Some(10.0));

        // `header_rows: 2` with transpose cannot combine headers and must warn that all 2 rows were skipped.
        let mut s_tr = Session::new();
        s_tr.execute("sheet.createData", json!({ "sheet_id": "tr1", "title": "Tr", "kind": "column", "cols": 2, "rows": 2 })).unwrap();
        let out_tr = s_tr
            .execute(
                "table.importCsv",
                json!({
                    "sheet_id": "tr1",
                    "csv": "Tier1A,Tier1B\nTier2A,Tier2B\n1,2\n3,4\n",
                    "header_rows": 2,
                    "transpose": true,
                    "replace": false,
                }),
            )
            .unwrap();
        assert!(
            out_tr.warnings.iter().any(|w| w.contains("2 header row(s)") && w.contains("rows 1..=2")),
            "unexpected transpose warning: {:?}",
            out_tr.warnings
        );
    }

    #[test]
    fn missing_excluded_sentinels_and_detection_limits_share_one_mapping_across_csv_and_link() {
        let mut s = Session::new();
        let csv_payload = "A,B,C,D,E,F\n0,,ND,QC_FAIL,\"ND\",<LOQ\n";
        let filter = json!({ "missing_sentinels": ["ND"], "excluded_sentinels": ["QC_FAIL"] });

        // 1. Non-linked CSV import honors missing_sentinels, excluded_sentinels, literal 0, blank, quoted token, and flags <LOQ.
        let out_csv = s
            .execute(
                "table.importCsv",
                json!({
                    "sheet_id": "csv_sent",
                    "title": "CSV Sentinels",
                    "archetype": "column",
                    "csv": csv_payload,
                    "header_rows": 1,
                    "filter": filter,
                }),
            )
            .expect("importCsv with distinct sentinels");
        assert!(out_csv.warnings.iter().any(|w| w.contains("detection-limit") && w.contains("<LOQ")), "warnings: {:?}", out_csv.warnings);
        let ds_csv = s.document().data_sheet(&SheetId::new("csv_sent")).unwrap().clone();
        assert_eq!(ds_csv.cell(CellCoord::new(0, 0, 0)), Some(&curvebook_doc::Cell::number(0.0)));
        assert_eq!(ds_csv.cell(CellCoord::new(0, 1, 0)), Some(&curvebook_doc::Cell::empty()));
        assert_eq!(ds_csv.cell(CellCoord::new(0, 2, 0)), Some(&curvebook_doc::Cell::empty()));
        assert_eq!(ds_csv.cell(CellCoord::new(0, 3, 0)), Some(&curvebook_doc::Cell::excluded_text(String::from("QC_FAIL"))));
        assert_eq!(ds_csv.cell(CellCoord::new(0, 4, 0)), Some(&curvebook_doc::Cell::text(String::from("ND"))));
        assert_eq!(ds_csv.cell(CellCoord::new(0, 5, 0)), Some(&curvebook_doc::Cell::text(String::from("<LOQ"))));

        // 2. Conflicting missing/excluded tokens are refused cleanly with typed BadInput pointing at /filter/excluded_sentinels.
        let err = s
            .execute(
                "table.importCsv",
                json!({
                    "sheet_id": "csv_bad",
                    "archetype": "column",
                    "csv": "A\n1\n",
                    "filter": { "missing_sentinels": ["NA"], "excluded_sentinels": ["na"] },
                }),
            )
            .expect_err("conflicting sentinels must fail");
        assert_eq!(err.code, ErrorCode::BadInput);
        assert!(err.message.contains("conflicting"), "err={}", err.message);

        // 3. Linked refresh via table.pasteLink produces identical cell states and detection-limit warning.
        s.execute("sheet.createData", json!({ "sheet_id": "lnk_sent", "title": "Linked Sentinels", "kind": "column", "cols": 6, "rows": 2 }))
            .unwrap();
        let dir = std::env::temp_dir().join(format!("cb_r39_2_link_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("sentinels.csv");
        std::fs::write(&path, csv_payload).unwrap();
        let out_lnk = s
            .execute(
                "table.pasteLink",
                json!({
                    "target_sheet_id": "lnk_sent",
                    "source_path": path.to_string_lossy(),
                    "delimiter": ",",
                    "decimal_separator": ".",
                    "filter": { "row_window": [1, 1], "missing_sentinels": ["ND"], "excluded_sentinels": ["QC_FAIL"] },
                }),
            )
            .expect("pasteLink with distinct sentinels");
        let _ = std::fs::remove_dir_all(&dir);
        assert!(out_lnk.warnings.iter().any(|w| w.contains("detection-limit") && w.contains("<LOQ")), "warnings: {:?}", out_lnk.warnings);
        let ds_lnk = s.document().data_sheet(&SheetId::new("lnk_sent")).unwrap();
        for c in 0..6 {
            assert_eq!(
                ds_lnk.cell(CellCoord::new(0, c, 0)),
                ds_csv.cell(CellCoord::new(0, c, 0)),
                "col {c} mismatch between importCsv and pasteLink"
            );
        }
    }
}
