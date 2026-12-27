//! Preflight audit helpers for deterministic data-only `.pzfx` export.

use std::collections::HashMap;

use curvebook_doc::{
    Cell, CellValue, ColumnDesignHint, ConstantValue, DataSetColumn, DataSheet, InfoSheet, LevelOrderKind, ProjectDocument, ReplicateStacking,
    SheetId, TableArchetype, TableFormatMetadata, VariableRole, VariableSource, XColumnMode, XyTable,
};
use curvebook_format_core::{MAX_XML_OPAQUE_DOM_BYTES, export_preflight as preflight_core};

use crate::export::{PzfxExportPreflight, is_unexcluded_empty_cell, plan_per_table_embedded_infos, table_element_dimensions, trimmed_cell_slice_len};
use crate::import::has_redundant_leading_zero;
use crate::richtext::{color_to_pzfx_highlighted, has_pzfx_unsupported_inline_markup, parse_strict_iso8601_date, pzfx_exported_importer_text_view};

const PZFX_PREFLIGHT_MESSAGES: preflight_core::ExportPreflightMessages = preflight_core::ExportPreflightMessages {
    analyses_detail: "`.pzfx` stores data tables and info sheets only",
    graphs_detail: "`.pzfx` export is data-only",
    layouts_detail: "`.pzfx` export is data-only",
    unrepresentable_detail: "have no exact `.pzfx` equivalent and were materialized or omitted",
};

/// Approximate parsed size of one exported cell, for the reopen-budget warning.
const ESTIMATED_DOM_BYTES_PER_CELL: usize = 224;

/// Pure preflight audit computing every item dropped or flattened when exporting `doc` to `.pzfx`.
///
/// Shared verbatim by GUI confirmation modals and [`crate::export::export_pzfx_bytes`] so preview
/// counts and sheet names never diverge from the final [`crate::export::PzfxExportReport`].
#[must_use]
pub fn preflight_pzfx_export(doc: &ProjectDocument) -> PzfxExportPreflight {
    let mut formula_count = 0_usize;
    let mut formula_items = Vec::new();
    let mut unrep_items = Vec::new();

    let (embedded_by_table, _) = plan_per_table_embedded_infos(doc);
    let primary_info_id = doc.info_sheets.first().map(|s| &s.id);
    let mut total_populated_cells = 0_usize;
    for ds in &doc.data_sheets {
        total_populated_cells = total_populated_cells.saturating_add(count_exported_populated_cells(&ds.archetype));
        collect_data_sheet_preflight_notes(ds, doc, primary_info_id, &embedded_by_table, &mut formula_count, &mut formula_items, &mut unrep_items);
    }
    if total_populated_cells.saturating_mul(ESTIMATED_DOM_BYTES_PER_CELL) > MAX_XML_OPAQUE_DOM_BYTES {
        unrep_items.push(format!(
            "Project has {total_populated_cells} exported data cells, which may exceed CurveBook's {} MiB `.pzfx` XML DOM import budget on reopen",
            MAX_XML_OPAQUE_DOM_BYTES / (1024 * 1024)
        ));
    }
    for info in &doc.info_sheets {
        collect_info_sheet_preflight_notes(info, &mut unrep_items);
    }

    preflight_core::build_data_only_export_preflight(doc, &PZFX_PREFLIGHT_MESSAGES, formula_count, formula_items, unrep_items)
}

fn collect_data_sheet_preflight_notes(
    ds: &DataSheet,
    doc: &ProjectDocument,
    primary_info_id: Option<&SheetId>,
    embedded_by_table: &HashMap<SheetId, SheetId>,
    formula_count: &mut usize,
    formula_items: &mut Vec<String>,
    unrep_items: &mut Vec<String>,
) {
    collect_sheet_metadata_preflight_notes(ds, doc, primary_info_id, embedded_by_table, unrep_items);
    collect_archetype_preflight_notes(&ds.title, &ds.archetype, ds.format_metadata.as_ref(), formula_count, formula_items, unrep_items);
}

fn collect_sheet_metadata_preflight_notes(
    ds: &DataSheet,
    doc: &ProjectDocument,
    primary_info_id: Option<&SheetId>,
    embedded_by_table: &HashMap<SheetId, SheetId>,
    unrep_items: &mut Vec<String>,
) {
    let label = &ds.title;
    if let Some(info_id) = &ds.info_sheet_id
        && doc.info_sheet(info_id).is_some()
        && primary_info_id != Some(info_id)
        && embedded_by_table.get(&ds.id) != Some(info_id)
    {
        unrep_items.push(format!("{label}: link to non-primary info sheet `{info_id}`"));
    }
    if ds.frozen {
        unrep_items.push(format!("{label}: sheet freeze state"));
    }
    if !ds.exclusion_notes.is_empty() {
        unrep_items.push(format!("{label}: {} exclusion audit note(s)", ds.exclusion_notes.len()));
    }
    if !ds.plate_well_origins.is_empty() {
        unrep_items.push(format!("{label}: {} microplate well origin(s)", ds.plate_well_origins.len()));
    }
    if let Some(TableFormatMetadata {
        x_error_cells,
        x_scientific,
        scientific_columns,
        scientific_ranges,
        section_title_ranges,
        cell_alignments,
        subcolumn_title_type,
        x_zero_date,
        pairwise_comparisons_data_uid,
        x_time_display,
    }) = &ds.format_metadata
    {
        // `<XAdvancedColumn>` of date tables carries the end dates, labels and zero date.
        let is_date_x = matches!(&ds.archetype, TableArchetype::Xy(xy) if matches!(xy.x_mode, XColumnMode::DateOrElapsedTime { .. }));
        let writes_advanced_x =
            is_date_x && (x_time_display.as_ref().is_some_and(|td| !td.is_empty()) || x_error_cells.iter().any(|c| !c.is_empty()));
        if !is_date_x && !x_error_cells.is_empty() {
            unrep_items.push(format!("{label}: imported X error values"));
        }
        if *x_scientific || !scientific_columns.is_empty() || !scientific_ranges.is_empty() {
            unrep_items.push(format!("{label}: scientific-notation formatting flags"));
        }
        if !section_title_ranges.is_empty() {
            unrep_items.push(format!("{label}: section-title cell formatting ranges"));
        }
        if !cell_alignments.is_empty() {
            unrep_items.push(format!("{label}: per-cell horizontal alignment metadata"));
        }
        if subcolumn_title_type.is_some() {
            unrep_items.push(format!("{label}: subcolumn title scheme metadata"));
        }
        if x_zero_date.is_some() && !writes_advanced_x {
            unrep_items.push(format!("{label}: X elapsed-time reference zero date"));
        }
        if pairwise_comparisons_data_uid.is_some() {
            unrep_items.push(format!("{label}: pairwise-comparison data link metadata"));
        }
        if x_time_display.is_some() && !writes_advanced_x {
            unrep_items.push(format!("{label}: X time-display formatting metadata"));
        }
    }
    if sheet_has_unsupported_inline_markup(ds) {
        unrep_items.push(format!("{label}: unsupported inline text formatting (such as underline or colour) stripped to plain text"));
    }
    if ds.origin.is_some() {
        unrep_items.push(format!("{label}: navigator origin badge metadata"));
    }
    if ds.floating_notes.iter().any(|n| n.minimized) {
        unrep_items.push(format!("{label}: minimized floating-note state"));
    }
    if let Some(tag) = ds.color_tag {
        let (_, _, tag_name) = table_element_dimensions(&ds.archetype);
        if tag_name == "Table1024" {
            unrep_items.push(format!("{label}: colour tag on Table1024"));
        } else if !color_to_pzfx_highlighted(tag).1 {
            unrep_items.push(format!("{label}: colour tag mapped to nearest 1..7 highlight index"));
        }
    }
}

/// Count numeric X values in a calendar-date column that have no date label, usually because the
/// value was edited after import.
fn undated_x_row_count(xy: &XyTable, format_metadata: Option<&TableFormatMetadata>) -> usize {
    let Some(td) = format_metadata.and_then(|fm| fm.x_time_display.as_ref()).filter(|td| td.is_calendar_date()) else {
        return 0;
    };
    if !matches!(xy.x_mode, XColumnMode::DateOrElapsedTime { .. }) {
        return 0;
    }
    let numeric = |row: &Vec<Cell>| row.first().is_some_and(|c| matches!(c.value, CellValue::Number(_)));
    xy.x_cells.iter().enumerate().filter(|(r, row)| numeric(row) && td.formatted_labels.get(*r).is_none_or(String::is_empty)).count()
}

fn collect_archetype_preflight_notes(
    label: &str,
    arch: &TableArchetype,
    format_metadata: Option<&TableFormatMetadata>,
    formula_count: &mut usize,
    formula_items: &mut Vec<String>,
    unrep_items: &mut Vec<String>,
) {
    match arch {
        TableArchetype::Xy(xy) => {
            if matches!(xy.x_mode, XColumnMode::GeneratedSequence { .. }) {
                unrep_items.push(format!("{label}: generated X sequence materialized as explicit numeric X values"));
            }
            if let XColumnMode::DateOrElapsedTime { unit_label } = &xy.x_mode
                && unit_label != &xy.x_title
            {
                unrep_items.push(format!("{label}: distinct X unit label `{unit_label}` folded into X column title"));
            }
            if !xy.x_subcolumn_titles.is_empty() {
                unrep_items.push(format!("{label}: X-column subcolumn titles"));
            }
            let undated = undated_x_row_count(xy, format_metadata);
            if undated > 0 {
                unrep_items.push(format!("{label}: no calendar date label for {undated} X value(s); the elapsed X values are written"));
            }
        }
        TableArchetype::Column(col) => {
            if matches!(col.design_hint, ColumnDesignHint::PairedRepeatedMeasures) {
                unrep_items.push(format!("{label}: paired/repeated-measures column design hint"));
            }
        }
        TableArchetype::Grouped(grp) => {
            if matches!(grp.replicate_stacking, ReplicateStacking::Stacked) {
                unrep_items.push(format!("{label}: stacked replicate layout"));
            }
            if grp.row_numeric_spacing.is_some() {
                unrep_items.push(format!("{label}: numeric row spacing"));
            }
            if grp.three_way_grouping.is_some() {
                unrep_items.push(format!("{label}: three-way column grouping metadata"));
            }
            if !grp.row_factor_title.is_empty() && grp.row_factor_title != "Row Factor" {
                unrep_items.push(format!("{label}: row factor title `{}`", grp.row_factor_title));
            }
            if !grp.column_factor_title.is_empty() && grp.column_factor_title != "Column Factor" {
                unrep_items.push(format!("{label}: column factor title `{}`", grp.column_factor_title));
            }
        }
        TableArchetype::Contingency(cont) => {
            if !cont.row_factor_title.is_empty() && cont.row_factor_title != "Outcome / Exposure" {
                unrep_items.push(format!("{label}: row factor title `{}`", cont.row_factor_title));
            }
            if !cont.column_factor_title.is_empty() && cont.column_factor_title != "Group" {
                unrep_items.push(format!("{label}: column factor title `{}`", cont.column_factor_title));
            }
        }
        TableArchetype::Survival(surv) => {
            if surv.event_code != 1 || surv.censored_code != 0 {
                unrep_items.push(format!("{label}: custom survival codes (event={}, censored={})", surv.event_code, surv.censored_code));
            }
        }
        TableArchetype::PartsOfWhole(_) | TableArchetype::Nested(_) => {}
        TableArchetype::MultipleVariables(mv) => {
            for var in &mv.variables {
                if matches!(var.source, VariableSource::Calculated { .. }) {
                    *formula_count = formula_count.saturating_add(1);
                    formula_items.push(format!("{label}: {}", var.title));
                }
                if matches!(var.role, VariableRole::Label) {
                    unrep_items.push(format!("{label}: `{}` Label variable role", var.title));
                }
                if var.level_order.order != LevelOrderKind::EntryOrder || var.level_order.reversed {
                    unrep_items.push(format!("{label}: `{}` custom categorical level order", var.title));
                }
            }
        }
    }
    let (numeric_text_count, samples) = collect_numeric_looking_text_cells(arch);
    if numeric_text_count > 0 {
        let sample_list = samples.into_iter().map(|s| format!("`{s}`")).collect::<Vec<_>>().join(", ");
        unrep_items.push(format!(
            "{label}: {numeric_text_count} numeric-looking text cell(s) (e.g. {sample_list}) have no string-type marker in `.pzfx` and will re-import as numbers"
        ));
    }
}

pub(crate) fn is_pzfx_numeric_looking_text(s: &str) -> bool {
    let (plain, has_script) = pzfx_exported_importer_text_view(s);
    if has_script {
        return false;
    }
    matches!(
        crate::import::classify_pzfx_numeric_token(plain.as_ref()),
        crate::import::PzfxTokenClass::NeutralNumber(_)
            | crate::import::PzfxTokenClass::DotNumber(_)
            | crate::import::PzfxTokenClass::CommaNumber(_)
            | crate::import::PzfxTokenClass::AmbiguousThreeDigitComma { .. }
            | crate::import::PzfxTokenClass::AmbiguousThreeDigitDot { .. }
    )
}

fn collect_numeric_looking_text_cells(arch: &TableArchetype) -> (usize, Vec<String>) {
    preflight_core::collect_numeric_looking_text_cells(arch, true, is_pzfx_numeric_looking_text)
}

fn collect_info_sheet_preflight_notes(info: &InfoSheet, unrep_items: &mut Vec<String>) {
    let label = &info.title;
    let units_count = info.constants.iter().filter(|c| c.units.is_some()).count();
    if units_count > 0 {
        unrep_items.push(format!("{label}: {units_count} info constant unit label(s)"));
    }
    if info.alert_text.as_deref().is_some_and(|s| !s.trim().is_empty()) {
        unrep_items.push(format!("{label}: info sheet alert text"));
    }
    let mut num_const_samples: Vec<String> = Vec::new();
    let mut num_const_count = 0_usize;
    let mut date_const_samples: Vec<String> = Vec::new();
    let mut date_const_count = 0_usize;
    let mut has_unsupported_markup = has_pzfx_unsupported_inline_markup(&info.title) || has_pzfx_unsupported_inline_markup(&info.notes_markdown);
    for c in &info.constants {
        if let ConstantValue::Text(s) = &c.value {
            if has_pzfx_unsupported_inline_markup(s) {
                has_unsupported_markup = true;
            }
            let (plain, has_script) = pzfx_exported_importer_text_view(s);
            if !has_script && parse_strict_iso8601_date(plain.as_ref()).is_some() {
                date_const_count = date_const_count.saturating_add(1);
                if date_const_samples.len() < 3 {
                    date_const_samples.push(format!("`{s}`"));
                }
            } else if is_pzfx_numeric_looking_text(s) && !has_redundant_leading_zero(plain.trim()) {
                num_const_count = num_const_count.saturating_add(1);
                if num_const_samples.len() < 3 {
                    num_const_samples.push(format!("`{s}`"));
                }
            }
        }
    }
    if num_const_count > 0 {
        unrep_items.push(format!(
            "{label}: {num_const_count} numeric-looking text constant(s) (e.g. {}) have no string-type marker in `.pzfx` and will re-import as numbers",
            num_const_samples.join(", ")
        ));
    }
    if date_const_count > 0 {
        unrep_items.push(format!(
            "{label}: {date_const_count} date-looking text constant(s) (e.g. {}) have no string-type marker in `.pzfx` and will re-import as dates",
            date_const_samples.join(", ")
        ));
    }
    if has_unsupported_markup {
        unrep_items.push(format!("{label}: unsupported inline text formatting (such as underline or colour) stripped to plain text"));
    }
    if !info.floating_notes.is_empty() {
        unrep_items.push(format!("{label}: {} floating note(s) on info sheet", info.floating_notes.len()));
    }
    if info.color_tag.is_some() {
        unrep_items.push(format!("{label}: info sheet colour tag"));
    }
    if info.origin.is_some() {
        unrep_items.push(format!("{label}: navigator origin badge metadata"));
    }
}

fn sheet_has_unsupported_inline_markup(ds: &DataSheet) -> bool {
    if has_pzfx_unsupported_inline_markup(&ds.title) || ds.floating_notes.iter().any(|n| has_pzfx_unsupported_inline_markup(&n.body_markdown)) {
        return true;
    }
    let slice_has = |cells: &[Cell]| cells.iter().any(|c| matches!(&c.value, CellValue::Text(s) if has_pzfx_unsupported_inline_markup(s)));
    let ds_has = |cols: &[DataSetColumn]| {
        cols.iter().any(|c| {
            has_pzfx_unsupported_inline_markup(&c.title)
                || c.subcolumn_titles.iter().any(|t| has_pzfx_unsupported_inline_markup(t))
                || c.cells.iter().any(|r| slice_has(r))
        })
    };
    let titles_has = |titles: &[String]| titles.iter().any(|t| has_pzfx_unsupported_inline_markup(t));
    match &ds.archetype {
        TableArchetype::Xy(t) => {
            has_pzfx_unsupported_inline_markup(&t.x_title)
                || titles_has(&t.row_titles)
                || t.x_cells.iter().any(|r| slice_has(r))
                || ds_has(&t.data_sets)
        }
        TableArchetype::Column(t) => titles_has(&t.row_titles) || ds_has(&t.data_sets),
        TableArchetype::Grouped(t) => titles_has(&t.row_titles) || ds_has(&t.data_sets),
        TableArchetype::Contingency(t) => titles_has(&t.row_titles) || ds_has(&t.data_sets),
        TableArchetype::Survival(t) => {
            has_pzfx_unsupported_inline_markup(&t.time_title) || titles_has(&t.row_titles) || slice_has(&t.times) || ds_has(&t.cohorts)
        }
        TableArchetype::PartsOfWhole(t) => titles_has(&t.slice_labels) || ds_has(&t.data_sets),
        TableArchetype::MultipleVariables(t) => {
            titles_has(&t.row_titles) || t.variables.iter().any(|v| has_pzfx_unsupported_inline_markup(&v.title) || slice_has(&v.cells))
        }
        TableArchetype::Nested(t) => {
            titles_has(&t.row_titles)
                || t.groups
                    .iter()
                    .any(|g| has_pzfx_unsupported_inline_markup(&g.title) || titles_has(&g.subcolumn_titles) || g.cells.iter().any(|r| slice_has(r)))
        }
    }
}

fn count_exported_populated_cells(arch: &TableArchetype) -> usize {
    let ds_count = |cols: &[DataSetColumn], subs: usize| -> usize {
        cols.iter()
            .map(|c| {
                (0..subs)
                    .map(|s| (0..c.row_count()).rev().find(|&r| c.cell(r, s).is_some_and(|x| !is_unexcluded_empty_cell(x))).map_or(0, |r| r + 1))
                    .sum::<usize>()
            })
            .sum()
    };
    match arch {
        TableArchetype::Xy(t) => t.row_count().saturating_add(ds_count(&t.data_sets, t.y_subcolumn_mode.subcolumn_count())),
        TableArchetype::Column(t) => ds_count(&t.data_sets, t.subcolumn_mode.subcolumn_count()),
        TableArchetype::Grouped(t) => ds_count(&t.data_sets, t.subcolumn_mode.subcolumn_count()),
        TableArchetype::Contingency(t) => ds_count(&t.data_sets, 1),
        TableArchetype::Survival(t) => trimmed_cell_slice_len(&t.times).saturating_add(ds_count(&t.cohorts, 1)),
        TableArchetype::PartsOfWhole(t) => ds_count(&t.data_sets, 1),
        TableArchetype::MultipleVariables(t) => t.variables.iter().map(|v| trimmed_cell_slice_len(&v.cells)).sum(),
        TableArchetype::Nested(t) => t
            .groups
            .iter()
            .map(|g| {
                (0..g.biological_unit_count())
                    .map(|s| {
                        (0..g.cells.len())
                            .rev()
                            .find(|&r| g.cells.get(r).and_then(|row| row.get(s)).is_some_and(|x| !is_unexcluded_empty_cell(x)))
                            .map_or(0, |r| r + 1)
                    })
                    .sum::<usize>()
            })
            .sum(),
    }
}
