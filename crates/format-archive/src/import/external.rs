use std::collections::{BTreeMap, HashSet};

use serde_json::Value;

use curvebook_doc::{
    Cell, CellValue, ConstantValue, DataSheet, FloatingNote, MAX_DATA_SETS, MAX_FLOATING_NOTE_BODY_BYTES, MAX_FLOATING_NOTES_PER_SHEET, MAX_ROWS,
    MAX_SHEET_CELLS, MAX_SUBCOLUMNS, ProjectDocument, SequenceProgression, SheetId, SubcolumnMode, SurvivalTable, TableArchetype, TableKind,
    VariableRole, XColumnMode, default_column_label, truncate_utf8_to_bytes,
};

use super::format_meta::{build_external_format_metadata, estimate_csv_dataset_stride, has_redundant_leading_zero, parse_external_table_csv};
use crate::schema::{
    ArchiveIdIndex, ExternalDataSetJson, ExternalDataSheetJson, ExternalDocumentIndex, ExternalInfoSheetJson, ExternalSubColumnTitlesJson, IdLookup,
    parse_strict_iso8601_date, resolve_sheet_title,
};
use crate::schema_meta::{parse_floating_note_json, parse_sheet_cell_alignments};
use curvebook_format_core::archive::{BoundedJsonOutcome, parse_bounded_json_outcome};
use curvebook_format_core::csv::{CsvOptions, parse_cell_token};
use curvebook_format_core::error::{BoundedImportWarnings, FormatError, ImportWarning, ImportWarningKind};
use curvebook_format_core::import_common::{
    NormalizedDatasetColumn, NormalizedInfoSheetInput, NormalizedTableInput, build_info_sheet, build_table_archetype_from_normalized,
    link_info_to_data_sheet,
};
use curvebook_format_core::zip::ZipIndex;
use curvebook_format_pzfx::{allocate_valid_unique_sheet_id, clamp_title};

use super::MAX_PROJECT_CELLS;
use super::legacy::accumulate_project_cells;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum OffsetSubcolMapping {
    Direct,
    /// `.prism` `[col0 = Y, col1 = +Err, col2 = -Err]` -> CurveBook `[Mean, -Err, +Err]`.
    SwapHighLowOffsets,
    /// `.prism` `y_plus_minus`: per-dataset check — 3 replicates swap `[Y, +Err, -Err]`,
    /// otherwise 2 replicates duplicate `[Y, +-Err]`.
    PlusMinusPerDataset,
}

#[derive(Debug, Clone)]
pub(super) struct ResolvedFormatPlan {
    pub(super) kind: TableKind,
    pub(super) subcolumn_mode: SubcolumnMode,
    pub(super) csv_stride: usize,
    pub(super) offset_mapping: OffsetSubcolMapping,
}

fn resolve_data_sheet_path(id_index: &ArchiveIdIndex, sheet_uid: &str, warnings: &mut BoundedImportWarnings) -> Option<String> {
    match id_index.find_data_sheet_json(sheet_uid) {
        IdLookup::Found(p) => Some(p),
        IdLookup::Missing => {
            warnings.push_with(|| {
                ImportWarning::new(
                    ImportWarningKind::MissingMetadata,
                    sheet_uid,
                    format!("data sheet `{sheet_uid}` has no matching `sheet.json`; skipping table"),
                )
            });
            None
        }
        IdLookup::Ambiguous(candidates) => {
            warnings.push_with(|| {
                ImportWarning::new(
                    ImportWarningKind::MissingMetadata,
                    sheet_uid,
                    format!("ambiguous `sheet.json` paths for data sheet `{sheet_uid}` ({} candidates); skipping table", candidates.len()),
                )
            });
            None
        }
    }
}

fn resolve_table_csv_path(id_index: &ArchiveIdIndex, table_uid: &str, sheet_uid: &str, warnings: &mut BoundedImportWarnings) -> Option<String> {
    match id_index.find_table_csv(table_uid) {
        IdLookup::Found(p) => Some(p),
        IdLookup::Missing => {
            warnings.push_with(|| {
                ImportWarning::new(
                    ImportWarningKind::MissingMetadata,
                    table_uid,
                    format!("data table `{table_uid}` for sheet `{sheet_uid}` has no matching `data.csv`; skipping table"),
                )
            });
            None
        }
        IdLookup::Ambiguous(candidates) => {
            warnings.push_with(|| {
                ImportWarning::new(
                    ImportWarningKind::MissingMetadata,
                    table_uid,
                    format!("ambiguous `data.csv` paths for table `{table_uid}` ({} candidates); skipping table", candidates.len()),
                )
            });
            None
        }
    }
}

pub(super) struct ExternalImportCtx<'a, 'z> {
    pub(super) zip_index: &'a mut ZipIndex<'z>,
    pub(super) id_index: &'a ArchiveIdIndex,
    pub(super) doc_index: &'a ExternalDocumentIndex,
    pub(super) used_ids: &'a mut HashSet<String>,
    pub(super) used_cells: &'a mut usize,
    pub(super) remaining_attr_ranges: &'a mut usize,
    pub(super) warnings: &'a mut BoundedImportWarnings,
}

pub(super) fn import_external_data_sheet(
    ctx: &mut ExternalImportCtx<'_, '_>,
    sheet_uid: &str,
    idx: usize,
) -> Result<Option<(DataSheet, Vec<String>)>, FormatError> {
    let zip_index = &mut *ctx.zip_index;
    let id_index = ctx.id_index;
    let doc_index = ctx.doc_index;
    let used_ids = &mut *ctx.used_ids;
    let used_cells = &mut *ctx.used_cells;
    let remaining_attr_ranges = &mut *ctx.remaining_attr_ranges;
    let warnings = &mut *ctx.warnings;
    let Some(sheet_path) = resolve_data_sheet_path(id_index, sheet_uid, warnings) else {
        return Ok(None);
    };

    let Some(sheet_bytes) = zip_index.read_entry(&sheet_path)? else {
        return Ok(None);
    };
    let sheet_val = match parse_bounded_json_outcome(&sheet_bytes) {
        BoundedJsonOutcome::Value(v) => v,
        BoundedJsonOutcome::BudgetExceeded(err) => return Err(err),
        BoundedJsonOutcome::SyntaxOrType(err) => {
            warnings.push_with(|| {
                ImportWarning::new(
                    ImportWarningKind::MissingMetadata,
                    sheet_path,
                    format!("could not parse data `sheet.json` for `{sheet_uid}`: {err}"),
                )
            });
            return Ok(None);
        }
    };
    let Some(sheet_meta) = ExternalDataSheetJson::from_json(&sheet_val) else {
        return Ok(None);
    };
    if sheet_meta.is_analysis_view() {
        return Ok(None);
    }

    let Some(table_uid) = sheet_meta.table.uid.as_deref().filter(|s| !s.trim().is_empty()) else {
        warnings.push_with(|| {
            ImportWarning::new(
                ImportWarningKind::MissingMetadata,
                sheet_uid,
                format!("data sheet `{sheet_uid}` is missing `table.uid`; skipping table"),
            )
        });
        return Ok(None);
    };

    if sheet_meta.table.data_sets.len() > MAX_DATA_SETS {
        let over_cap = sheet_meta.table.data_sets.len() > crate::import::MAX_ARCHIVE_ZIP_ENTRIES;
        let all_unique = !over_cap && {
            let mut seen = HashSet::with_capacity(sheet_meta.table.data_sets.len());
            sheet_meta.table.data_sets.iter().all(|uid| seen.insert(uid.as_str()))
        };
        let has_excess_zip_entry = all_unique
            && sheet_meta.table.data_sets.iter().skip(MAX_DATA_SETS).any(|uid| !matches!(id_index.find_dataset_json(uid), IdLookup::Missing));
        if over_cap || !has_excess_zip_entry {
            return Err(FormatError::Doc(curvebook_doc::DocError::TooManyDataSets { count: sheet_meta.table.data_sets.len(), max: MAX_DATA_SETS }));
        }
    }

    let Some(csv_path) = resolve_table_csv_path(id_index, table_uid, sheet_uid, warnings) else {
        return Ok(None);
    };

    let Some(csv_bytes) = zip_index.read_entry(&csv_path)? else {
        return Ok(None);
    };
    let csv_text = std::str::from_utf8(&csv_bytes)
        .map_err(|err| FormatError::InvalidZip { reason: format!("table CSV `{csv_path}` is not valid UTF-8: {err}") })?;
    let csv_opts = CsvOptions { header_rows: 0, has_row_titles: false, parse_asterisk_exclusions: false, ..CsvOptions::csv() };
    let records = parse_external_table_csv(csv_text, &csv_opts)?;

    // Resolve row titles, X dataset, Y datasets, and optional subcolumn titles by whole-stem ID.
    let row_titles_set = match sheet_meta.table.row_titles_data_set.as_deref() {
        Some(uid) => match load_required_dataset(zip_index, id_index, uid, sheet_uid, remaining_attr_ranges, warnings)? {
            Some(ds) => Some(ds),
            None => return Ok(None),
        },
        None => None,
    };
    let x_set = match sheet_meta.table.x_data_set.as_deref() {
        Some(uid) => match load_required_dataset(zip_index, id_index, uid, sheet_uid, remaining_attr_ranges, warnings)? {
            Some(ds) => Some(ds),
            None => return Ok(None),
        },
        None => None,
    };
    let (x_csv_cols, x_mode) = warnings.with_scratch(|buf| resolve_x_layout(&sheet_meta, x_set.as_ref(), sheet_uid, buf));
    let mut effective_data_sets = sheet_meta.table.data_sets.clone();
    if effective_data_sets.len() > MAX_DATA_SETS && effective_data_sets.len() <= crate::import::MAX_ARCHIVE_ZIP_ENTRIES {
        let rt_cols = usize::from(sheet_meta.table.row_titles_data_set.is_some());
        let max_csv_width = records.iter().map(Vec::len).max().unwrap_or(0);
        let stride = estimate_csv_dataset_stride(&sheet_meta);
        let populated_y = max_csv_width.saturating_sub(rt_cols + x_csv_cols).div_ceil(stride).max(1);
        if populated_y <= MAX_DATA_SETS && populated_y < effective_data_sets.len() {
            let trimmed = effective_data_sets.len() - populated_y;
            effective_data_sets.truncate(populated_y);
            warnings.push_with(|| {
                ImportWarning::new(
                    ImportWarningKind::TruncatedMetadata,
                    sheet_uid,
                    format!("trimmed {trimmed} trailing blank padding column(s) on `{sheet_uid}` beyond the {MAX_DATA_SETS}-column limit"),
                )
            });
        }
    }
    if effective_data_sets.len() > MAX_DATA_SETS {
        return Err(FormatError::Doc(curvebook_doc::DocError::TooManyDataSets { count: effective_data_sets.len(), max: MAX_DATA_SETS }));
    }
    let mut y_sets = Vec::with_capacity(effective_data_sets.len());
    for ds_uid in &effective_data_sets {
        match load_required_dataset(zip_index, id_index, ds_uid, sheet_uid, remaining_attr_ranges, warnings)? {
            Some(ds) => y_sets.push(ds),
            None => return Ok(None),
        }
    }
    let subcol_titles = match sheet_meta.table.subcolumn_titles_data_set.as_deref() {
        Some(uid) => load_optional_subcol_titles(zip_index, id_index, uid, sheet_uid, warnings)?,
        None => None,
    };

    let Some(plan) = warnings.with_scratch(|buf| resolve_external_table_plan(&sheet_meta, &y_sets, sheet_uid, buf)) else {
        return Ok(None);
    };

    let row_count = records.len().max(1);
    if row_count > MAX_ROWS {
        return Err(FormatError::Doc(curvebook_doc::DocError::TooManyRows { count: row_count, max: MAX_ROWS }));
    }
    let ds_count = y_sets.len().max(1);
    if ds_count > MAX_DATA_SETS {
        return Err(FormatError::Doc(curvebook_doc::DocError::TooManyDataSets { count: ds_count, max: MAX_DATA_SETS }));
    }
    let y_subs = plan.subcolumn_mode.subcolumn_count();
    if y_subs > MAX_SUBCOLUMNS {
        return Err(FormatError::Doc(curvebook_doc::DocError::TooManySubcolumns { count: y_subs, max: MAX_SUBCOLUMNS }));
    }

    let projected_cells = estimate_external_sheet_cells(plan.kind, row_count, x_mode.subcolumn_count(), ds_count, y_subs).ok_or_else(|| {
        FormatError::InvalidPipeline { reason: format!("sheet `{sheet_uid}` cell allocation overflows project budget cap ({MAX_PROJECT_CELLS})") }
    })?;
    if projected_cells > MAX_SHEET_CELLS {
        return Err(FormatError::Doc(curvebook_doc::DocError::TooManyCells { count: projected_cells, max: MAX_SHEET_CELLS }));
    }
    let remaining_budget = MAX_PROJECT_CELLS.saturating_sub(*used_cells);
    if projected_cells > remaining_budget {
        return Err(FormatError::InvalidPipeline {
            reason: format!(
                "sheet `{sheet_uid}` cell allocation ({projected_cells}) exceeds remaining project import budget ({remaining_budget}, cap {MAX_PROJECT_CELLS})"
            ),
        });
    }

    let attr = doc_index.sheet_attrs.get(sheet_uid);
    let raw_title = resolve_sheet_title(attr.and_then(|a| a.title.as_deref()), sheet_meta.title.as_deref(), sheet_meta.title_plain.as_deref())
        .unwrap_or_else(|| format!("Table {}", idx + 1));
    let sid = warnings.with_scratch(|buf| allocate_valid_unique_sheet_id(Some(sheet_uid), "data", idx + 1, used_ids, buf));
    let title = warnings.with_scratch(|buf| clamp_title(&raw_title, sid.as_str(), buf));

    let sheet_alignments = parse_sheet_cell_alignments(&sheet_val, remaining_attr_ranges, true)?;
    let build_input = ExternalBuildInput {
        sheet_meta: &sheet_meta,
        plan: &plan,
        records: &records,
        csv_opts: &csv_opts,
        x_csv_cols,
        x_mode,
        row_titles_set: row_titles_set.as_ref(),
        x_set: x_set.as_ref(),
        y_sets: &y_sets,
        subcol_titles: subcol_titles.as_ref(),
        sheet_uid,
    };
    let archetype = warnings.with_scratch(|buf| build_external_archetype(&build_input, buf))?;
    let format_metadata = warnings.with_scratch(|buf| build_external_format_metadata(&build_input, &sheet_alignments, row_count, ds_count, buf));

    let mut ds = DataSheet::new(sid, title, archetype)?;
    ds.frozen = attr.is_some_and(|a| a.is_frozen);
    ds.color_tag = attr.and_then(|a| a.highlight_color).or(sheet_meta.highlight_color);
    ds.format_metadata = format_metadata;
    let note_refs: &[Value] = sheet_val.get("floatingNotes").and_then(Value::as_array).map_or(&[], Vec::as_slice);
    ds.floating_notes = import_data_floating_notes(zip_index, id_index, &sheet_path, note_refs, warnings)?;

    *used_cells = accumulate_project_cells(*used_cells, &ds)?;
    Ok(Some((ds, effective_data_sets)))
}

fn import_data_floating_notes(
    zip_index: &mut ZipIndex<'_>,
    id_index: &ArchiveIdIndex,
    sheet_path: &str,
    note_refs: &[Value],
    warnings: &mut BoundedImportWarnings,
) -> Result<Vec<FloatingNote>, FormatError> {
    if note_refs.len() > MAX_FLOATING_NOTES_PER_SHEET {
        warnings.push_with(|| {
            ImportWarning::new(
                ImportWarningKind::IgnoredSection,
                sheet_path,
                format!("reading the first {MAX_FLOATING_NOTES_PER_SHEET} of {} floating note references", note_refs.len()),
            )
        });
    }

    let mut notes = Vec::new();
    let mut seen = HashSet::new();
    for uid in note_refs.iter().take(MAX_FLOATING_NOTES_PER_SHEET).filter_map(Value::as_str) {
        if !seen.insert(uid) {
            continue;
        }
        let path = match id_index.find_data_floating_note_json(sheet_path, uid) {
            IdLookup::Found(path) => path,
            IdLookup::Missing | IdLookup::Ambiguous(_) => {
                warnings.push_with(|| {
                    ImportWarning::new(
                        ImportWarningKind::MissingMetadata,
                        sheet_path,
                        format!("could not resolve a unique data-sheet floating note for `{uid}`"),
                    )
                });
                continue;
            }
        };
        let Some(payload) = zip_index.read_entry(&path)? else {
            continue;
        };
        if let Some(note) = parse_floating_note_json(uid, &path, &payload, warnings)? {
            notes.push(note);
        }
    }
    Ok(notes)
}

fn load_required_dataset(
    zip_index: &mut ZipIndex<'_>,
    id_index: &ArchiveIdIndex,
    set_uid: &str,
    sheet_uid: &str,
    remaining_attr_ranges: &mut usize,
    warnings: &mut BoundedImportWarnings,
) -> Result<Option<ExternalDataSetJson>, FormatError> {
    let path = match id_index.find_dataset_json(set_uid) {
        IdLookup::Found(p) => p,
        IdLookup::Missing => {
            warnings.push_with(|| {
                ImportWarning::new(
                    ImportWarningKind::MissingMetadata,
                    set_uid,
                    format!("dataset `{set_uid}` referenced by sheet `{sheet_uid}` was not found; importing with default metadata"),
                )
            });
            return Ok(Some(ExternalDataSetJson::default()));
        }
        IdLookup::Ambiguous(candidates) => {
            warnings.push_with(|| {
                ImportWarning::new(
                    ImportWarningKind::MissingMetadata,
                    set_uid,
                    format!(
                        "ambiguous dataset paths for `{set_uid}` referenced by sheet `{sheet_uid}` ({} candidates); skipping table",
                        candidates.len()
                    ),
                )
            });
            return Ok(None);
        }
    };
    let Some(bytes) = zip_index.read_entry(&path)? else {
        return Ok(None);
    };
    match parse_bounded_json_outcome(&bytes) {
        BoundedJsonOutcome::Value(val) => ExternalDataSetJson::from_json_bounded(&val, remaining_attr_ranges),
        BoundedJsonOutcome::BudgetExceeded(err) => Err(err),
        BoundedJsonOutcome::SyntaxOrType(err) => {
            warnings.push_with(|| {
                ImportWarning::new(
                    ImportWarningKind::MissingMetadata,
                    path,
                    format!("could not parse dataset `{set_uid}` for sheet `{sheet_uid}`: {err}"),
                )
            });
            Ok(None)
        }
    }
}

fn load_optional_subcol_titles(
    zip_index: &mut ZipIndex<'_>,
    id_index: &ArchiveIdIndex,
    set_uid: &str,
    sheet_uid: &str,
    warnings: &mut BoundedImportWarnings,
) -> Result<Option<ExternalSubColumnTitlesJson>, FormatError> {
    let path = match id_index.find_dataset_json(set_uid) {
        IdLookup::Found(p) => p,
        IdLookup::Missing => {
            warnings.push_with(|| {
                ImportWarning::new(
                    ImportWarningKind::MissingMetadata,
                    set_uid,
                    format!("subcolumn titles dataset `{set_uid}` referenced by sheet `{sheet_uid}` was not found"),
                )
            });
            return Ok(None);
        }
        IdLookup::Ambiguous(candidates) => {
            warnings.push_with(|| {
                ImportWarning::new(
                    ImportWarningKind::MissingMetadata,
                    set_uid,
                    format!("ambiguous subcolumn titles dataset `{set_uid}` ({} candidates); ignoring", candidates.len()),
                )
            });
            return Ok(None);
        }
    };
    let Some(bytes) = zip_index.read_entry(&path)? else {
        return Ok(None);
    };
    match parse_bounded_json_outcome(&bytes) {
        BoundedJsonOutcome::Value(val) => Ok(ExternalSubColumnTitlesJson::from_json(&val)),
        BoundedJsonOutcome::BudgetExceeded(err) => Err(err),
        BoundedJsonOutcome::SyntaxOrType(err) => {
            warnings.push_with(|| {
                ImportWarning::new(ImportWarningKind::MissingMetadata, path, format!("could not parse subcolumn titles `{set_uid}`: {err}"))
            });
            Ok(None)
        }
    }
}

/// Return `true` when an external `.prism` data sheet table uses a supported table archetype and
/// subcolumn/dataFormat combination accepted by the `.prism` importer.
#[must_use]
pub fn is_supported_external_table_plan(sheet_meta: &ExternalDataSheetJson, y_sets: &[ExternalDataSetJson]) -> bool {
    resolve_external_table_plan(sheet_meta, y_sets, "", &mut Vec::new()).is_some()
}

fn resolve_external_table_plan(
    sheet_meta: &ExternalDataSheetJson,
    y_sets: &[ExternalDataSetJson],
    sheet_uid: &str,
    warnings: &mut Vec<ImportWarning>,
) -> Option<ResolvedFormatPlan> {
    let mut kind = match sheet_meta.table.format.as_deref().map(str::trim) {
        Some(f) if f.eq_ignore_ascii_case("xy") => TableKind::Xy,
        Some(f) if f.eq_ignore_ascii_case("column") => TableKind::Column,
        Some(f) if f.eq_ignore_ascii_case("grouped") => TableKind::Grouped,
        Some(f) if f.eq_ignore_ascii_case("survival") => TableKind::Survival,
        Some(f) if f.eq_ignore_ascii_case("contingency") => TableKind::Contingency,
        Some(f) if f.eq_ignore_ascii_case("multivariable") => TableKind::MultipleVariables,
        Some(f) if f.eq_ignore_ascii_case("nested") => TableKind::Nested,
        Some(f) if f.eq_ignore_ascii_case("parts_of_whole") => TableKind::PartsOfWhole,
        None | Some("") => {
            if sheet_meta.table.x_data_set.is_some() {
                TableKind::Xy
            } else {
                warnings.push(ImportWarning::new(
                    ImportWarningKind::MissingMetadata,
                    sheet_uid,
                    format!("table `{sheet_uid}` omitted `table.format`; assuming Column table"),
                ));
                TableKind::Column
            }
        }
        Some(other) => {
            warnings.push(ImportWarning::new(
                ImportWarningKind::UnsupportedTableType,
                sheet_uid,
                format!("unrecognized `.prism` table.format `{other}` on `{sheet_uid}`; skipping table"),
            ));
            return None;
        }
    };

    let raw_fmt = sheet_meta.table.data_format.as_deref().map(str::trim).unwrap_or("y_single");
    let max_ds_reps = y_sets.iter().map(|ds| ds.replicates.len()).max().unwrap_or(0);

    let (mut mode, csv_stride, offset_mapping) = match raw_fmt.to_ascii_lowercase().as_str() {
        "y_single" | "text" => {
            let m = if matches!(kind, TableKind::Grouped | TableKind::Nested) { SubcolumnMode::RawReplicates(1) } else { SubcolumnMode::Single };
            (m, 1, OffsetSubcolMapping::Direct)
        }
        "y_replicates" | "text_replicates" => {
            let reps = match sheet_meta.table.replicates_count {
                Some(0) => 0,
                Some(n) => n.max(max_ds_reps),
                None => max_ds_reps,
            };
            if reps == 0 {
                warnings.push(ImportWarning::new(
                    ImportWarningKind::MissingMetadata,
                    sheet_uid,
                    format!("table `{sheet_uid}` specifies `{raw_fmt}` with missing or zero replicatesCount; skipping table"),
                ));
                return None;
            }
            let m = if reps == 1
                && !matches!(kind, TableKind::Grouped | TableKind::Nested)
                && !kind.allows_subcolumn_mode(SubcolumnMode::RawReplicates(1))
            {
                SubcolumnMode::Single
            } else {
                SubcolumnMode::RawReplicates(reps)
            };
            (m, reps, OffsetSubcolMapping::Direct)
        }
        "y_sd_n" => (SubcolumnMode::MeanSdN, 3, OffsetSubcolMapping::Direct),
        "y_se_n" => (SubcolumnMode::MeanSemN, 3, OffsetSubcolMapping::Direct),
        // `.prism` CV stores SD directly (§5.1): map losslessly to MeanSdN / MeanSd.
        "y_cv_n" => (SubcolumnMode::MeanSdN, 3, OffsetSubcolMapping::Direct),
        "y_sd" | "y_cv" => (SubcolumnMode::MeanSd, 2, OffsetSubcolMapping::Direct),
        "y_se" => (SubcolumnMode::MeanSem, 2, OffsetSubcolMapping::Direct),
        "y_high_low" => (SubcolumnMode::MeanLowHigh, 3, OffsetSubcolMapping::SwapHighLowOffsets),
        "y_plus_minus" => (SubcolumnMode::MeanLowHigh, 2, OffsetSubcolMapping::PlusMinusPerDataset),
        other => {
            warnings.push(ImportWarning::new(
                ImportWarningKind::UnsupportedTableType,
                sheet_uid,
                format!("unsupported `.prism` dataFormat `{other}` on `{sheet_uid}`; skipping table"),
            ));
            return None;
        }
    };

    if !kind.allows_subcolumn_mode(mode) {
        if kind == TableKind::Column && TableKind::Grouped.allows_subcolumn_mode(mode) {
            warnings.push(ImportWarning::new(
                ImportWarningKind::CoercedValue,
                sheet_uid,
                format!("Column table `{sheet_uid}` uses subcolumn mode {mode:?}; promoted to Grouped to preserve all subcolumns"),
            ));
            kind = TableKind::Grouped;
        } else if matches!(kind, TableKind::Grouped | TableKind::Nested) && mode == SubcolumnMode::Single {
            mode = SubcolumnMode::RawReplicates(1);
        } else {
            warnings.push(ImportWarning::new(
                ImportWarningKind::UnsupportedTableType,
                sheet_uid,
                format!("table `{sheet_uid}` archetype {kind:?} does not support subcolumn mode {mode:?}; skipping table"),
            ));
            return None;
        }
    }

    Some(ResolvedFormatPlan { kind, subcolumn_mode: mode, csv_stride, offset_mapping })
}

pub(super) struct ExternalBuildInput<'a> {
    pub(super) sheet_meta: &'a ExternalDataSheetJson,
    pub(super) plan: &'a ResolvedFormatPlan,
    pub(super) records: &'a [Vec<String>],
    pub(super) csv_opts: &'a CsvOptions,
    pub(super) x_csv_cols: usize,
    pub(super) x_mode: XColumnMode,
    pub(super) row_titles_set: Option<&'a ExternalDataSetJson>,
    pub(super) x_set: Option<&'a ExternalDataSetJson>,
    pub(super) y_sets: &'a [ExternalDataSetJson],
    pub(super) subcol_titles: Option<&'a ExternalSubColumnTitlesJson>,
    pub(super) sheet_uid: &'a str,
}

fn estimate_external_sheet_cells(kind: TableKind, row_count: usize, x_subs: usize, ds_count: usize, y_subs: usize) -> Option<usize> {
    match kind {
        TableKind::Xy => {
            let x_cells = row_count.checked_mul(x_subs)?;
            let y_cells = row_count.checked_mul(ds_count)?.checked_mul(y_subs)?;
            x_cells.checked_add(y_cells)
        }
        TableKind::Survival => row_count.checked_add(row_count.checked_mul(ds_count)?),
        TableKind::Column | TableKind::Grouped | TableKind::Contingency | TableKind::PartsOfWhole => {
            row_count.checked_mul(ds_count)?.checked_mul(y_subs)
        }
        TableKind::MultipleVariables => row_count.checked_mul(ds_count),
        TableKind::Nested => row_count.checked_mul(ds_count)?.checked_mul(y_subs.max(1)),
    }
}

fn resolve_x_layout(
    sheet_meta: &ExternalDataSheetJson,
    x_set: Option<&ExternalDataSetJson>,
    sheet_uid: &str,
    warnings: &mut Vec<ImportWarning>,
) -> (usize, XColumnMode) {
    if sheet_meta.table.x_data_set.is_none() {
        return (0, XColumnMode::default());
    }
    let fmt = sheet_meta.table.x_data_set_format.as_deref().or_else(|| x_set.and_then(|s| s.format.as_deref())).unwrap_or("y_single").trim();
    match fmt.to_ascii_lowercase().as_str() {
        "series" => {
            let rep = x_set.and_then(|s| s.replicates.first());
            let start = rep.and_then(|r| r.start_value).unwrap_or_else(|| {
                warnings.push(ImportWarning::new(
                    ImportWarningKind::MissingMetadata,
                    sheet_uid,
                    format!("series X on `{sheet_uid}` missing startValue; defaulted to 0.0"),
                ));
                0.0
            });
            let step = rep.and_then(|r| r.interval).unwrap_or_else(|| {
                warnings.push(ImportWarning::new(
                    ImportWarningKind::MissingMetadata,
                    sheet_uid,
                    format!("series X on `{sheet_uid}` missing interval; defaulted to 1.0"),
                ));
                1.0
            });
            (0, XColumnMode::GeneratedSequence { start, step, progression: SequenceProgression::Arithmetic })
        }
        "timespan" => {
            let unit_label =
                x_set.and_then(|s| s.date_time_units.clone()).or_else(|| sheet_meta.date_time_units.clone()).unwrap_or_else(|| String::from("Time"));
            (1, XColumnMode::DateOrElapsedTime { unit_label })
        }
        "y_errorbar" => (2, XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::MeanSd }),
        "date" => {
            let unit_label =
                x_set.and_then(|s| s.date_time_units.clone()).or_else(|| sheet_meta.date_time_units.clone()).unwrap_or_else(|| String::from("Date"));
            (1, XColumnMode::DateOrElapsedTime { unit_label })
        }
        "date_se" => {
            let unit_label =
                x_set.and_then(|s| s.date_time_units.clone()).or_else(|| sheet_meta.date_time_units.clone()).unwrap_or_else(|| String::from("Date"));
            (2, XColumnMode::DateOrElapsedTime { unit_label })
        }
        _ => (1, XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }),
    }
}

fn build_external_archetype(inp: &ExternalBuildInput<'_>, warnings: &mut Vec<ImportWarning>) -> Result<TableArchetype, FormatError> {
    let row_count = inp.records.len().max(1);
    let has_rt = inp.sheet_meta.table.row_titles_data_set.is_some();
    let rt_cols = usize::from(has_rt);
    let x_csv_cols = inp.x_csv_cols;
    let x_mode = &inp.x_mode;
    let y_start = rt_cols + x_csv_cols;

    let mut row_titles = vec![String::new(); row_count];
    let mut any_row_title = false;
    if has_rt {
        for (r, rec) in inp.records.iter().enumerate() {
            if let Some(tok) = rec.first() {
                let clamped = clamp_title(tok.trim(), inp.sheet_uid, warnings);
                if !clamped.is_empty() {
                    any_row_title = true;
                }
                if let Some(slot) = row_titles.get_mut(r) {
                    *slot = clamped;
                }
            }
        }
    }
    let hide_rt = inp.sheet_meta.flags.iter().any(|f| f.eq_ignore_ascii_case("HIDE_ROW_TITLES"));
    let row_titles_expanded = any_row_title && !hide_rt;
    let ds_count = inp.y_sets.len().max(1);

    let x_title = match inp.plan.kind {
        TableKind::Xy | TableKind::Survival => inp.x_set.and_then(|s| s.title_markup.as_deref()).map(|t| clamp_title(t, inp.sheet_uid, warnings)),
        _ => None,
    };
    let x_display_decimals =
        if inp.plan.kind == TableKind::Xy { inp.x_set.and_then(|s| s.replicates.first()).and_then(|r| r.decimals_length) } else { None };
    let row_factor_title = match inp.plan.kind {
        TableKind::Grouped | TableKind::Contingency => {
            inp.row_titles_set.and_then(|s| s.title_markup.as_deref()).map(|t| clamp_title(t, inp.sheet_uid, warnings))
        }
        _ => None,
    };
    let x_subcolumns = match inp.plan.kind {
        TableKind::Xy => extract_xy_x_subcolumns(inp, rt_cols, x_csv_cols),
        TableKind::Survival => extract_survival_time_subcolumns(inp, row_count, rt_cols, x_csv_cols, x_mode),
        _ => Vec::new(),
    };
    let datasets = match inp.plan.kind {
        TableKind::MultipleVariables => extract_mv_normalized_datasets(ds_count, inp, y_start, warnings),
        TableKind::Nested => extract_nested_normalized_datasets(ds_count, inp, y_start, warnings),
        _ => extract_standard_normalized_datasets(ds_count, inp, y_start, warnings),
    };

    let mut arch = build_table_archetype_from_normalized(NormalizedTableInput {
        kind: inp.plan.kind,
        subcolumn_mode: inp.plan.subcolumn_mode,
        row_count,
        x_mode: x_mode.clone(),
        x_title,
        x_display_decimals,
        x_subcolumn_titles: Vec::new(),
        x_subcolumns,
        row_titles,
        row_titles_expanded,
        row_factor_title,
        datasets,
    })?;
    match arch {
        TableArchetype::Survival(ref mut surv) => apply_survival_censored_flags(surv, inp.y_sets),
        TableArchetype::Xy(ref mut xy) if x_csv_cols == 0 => apply_generated_x_excluded_flags(xy, inp.x_set),
        _ => {}
    }
    Ok(arch)
}

/// Keep X-row exclusions when the X column has no CSV tokens (generated sequences): the
/// exclusion lives on an empty placeholder X cell so it survives the round trip.
fn apply_generated_x_excluded_flags(xy: &mut curvebook_doc::XyTable, x_set: Option<&ExternalDataSetJson>) {
    let Some(rep) = x_set.and_then(|xs| xs.replicates.first()) else { return };
    if rep.excluded_rows.is_empty() {
        return;
    }
    let rows = xy.row_count();
    if xy.x_cells.len() != rows {
        xy.x_cells.resize_with(rows, Vec::new);
    }
    for (r, row) in xy.x_cells.iter_mut().enumerate() {
        if row.is_empty() {
            row.push(Cell::empty());
        }
        if rep.excluded_rows.contains(&r)
            && let Some(slot) = row.first_mut()
        {
            slot.excluded = true;
        }
    }
}

pub(super) fn parse_x_cell(raw: &str, r: usize, s: usize, elapsed_unit: Option<&str>, inp: &ExternalBuildInput<'_>) -> Cell {
    let mut cell = parse_cell_token(raw, inp.csv_opts);
    if let Some(unit_label) = elapsed_unit
        && let CellValue::Text(ref text) = cell.value
        && let Some(parsed) = crate::schema::parse_elapsed_hms_to_unit(text, unit_label)
    {
        cell.value = CellValue::Number(parsed);
    }
    if inp.x_set.and_then(|xs| xs.replicates.get(s)).is_some_and(|rep| rep.excluded_rows.contains(&r)) {
        cell.excluded = true;
    }
    cell
}

fn extract_xy_x_subcolumns(inp: &ExternalBuildInput<'_>, rt_cols: usize, x_csv_cols: usize) -> Vec<Vec<Cell>> {
    if x_csv_cols == 0 {
        return Vec::new();
    }
    let expected_x_subs = inp.x_mode.subcolumn_count();
    let elapsed_unit = match &inp.x_mode {
        XColumnMode::DateOrElapsedTime { unit_label } => Some(unit_label.as_str()),
        _ => None,
    };
    let mut subcolumns = vec![Vec::with_capacity(inp.records.len()); expected_x_subs];
    for (r, rec) in inp.records.iter().enumerate() {
        for (s, subcol) in subcolumns.iter_mut().enumerate() {
            let raw = rec.get(rt_cols + s).map(String::as_str).unwrap_or("");
            subcol.push(parse_x_cell(raw, r, s, elapsed_unit, inp));
        }
    }
    subcolumns
}

#[allow(clippy::cast_precision_loss)]
fn extract_survival_time_subcolumns(
    inp: &ExternalBuildInput<'_>,
    row_count: usize,
    rt_cols: usize,
    x_csv_cols: usize,
    x_mode: &XColumnMode,
) -> Vec<Vec<Cell>> {
    if let XColumnMode::GeneratedSequence { start, step, .. } = x_mode {
        let x_rep = inp.x_set.and_then(|xs| xs.replicates.first());
        let times = (0..row_count)
            .map(|r| {
                let val = start + (r as f64) * step;
                let mut cell = if val.is_finite() { Cell::number(val) } else { Cell::empty() };
                cell.excluded = x_rep.is_some_and(|rep| rep.excluded_rows.contains(&r));
                cell
            })
            .collect();
        return vec![times];
    }
    if x_csv_cols == 0 {
        return Vec::new();
    }
    let elapsed_unit = match x_mode {
        XColumnMode::DateOrElapsedTime { unit_label } => Some(unit_label.as_str()),
        _ => None,
    };
    let times = inp
        .records
        .iter()
        .enumerate()
        .map(|(r, rec)| parse_x_cell(rec.get(rt_cols).map(String::as_str).unwrap_or(""), r, 0, elapsed_unit, inp))
        .collect();
    vec![times]
}

fn apply_survival_censored_flags(surv: &mut SurvivalTable, y_sets: &[ExternalDataSetJson]) {
    for (col_idx, ds_meta) in y_sets.iter().enumerate() {
        let Some(rep) = ds_meta.replicates.first() else {
            continue;
        };
        if rep.censored_rows.is_empty() {
            continue;
        }
        let Some(cohort) = surv.cohorts.get_mut(col_idx) else {
            continue;
        };
        let row_count = cohort.cells.len();
        for row in rep.censored_rows.iter_up_to(row_count) {
            if let Some(cell) = cohort.cell_mut(row, 0)
                && cell.is_empty()
            {
                cell.value = CellValue::Number(surv.censored_code as f64);
            }
        }
    }
}

fn extract_standard_normalized_datasets(
    ds_count: usize,
    inp: &ExternalBuildInput<'_>,
    y_start: usize,
    warnings: &mut Vec<ImportWarning>,
) -> Vec<NormalizedDatasetColumn> {
    let target_subs = inp.plan.subcolumn_mode.subcolumn_count();
    let stride = inp.plan.csv_stride;
    let is_text_mode =
        inp.sheet_meta.table.data_format.as_deref().is_some_and(|f| f.eq_ignore_ascii_case("text") || f.eq_ignore_ascii_case("text_replicates"));

    let uses_own_titles = inp.sheet_meta.uses_own_subcolumn_titles();
    let mut out = Vec::with_capacity(ds_count);
    let mut csv_col_base = y_start;
    let any_plus_minus_three =
        matches!(inp.plan.offset_mapping, OffsetSubcolMapping::PlusMinusPerDataset) && inp.y_sets.iter().any(|ds| ds.replicates.len() >= 3);
    for col_idx in 0..ds_count {
        let ds_meta = inp.y_sets.get(col_idx);
        let title = ds_meta.and_then(|m| m.title_markup.as_deref()).map(|t| clamp_title(t, inp.sheet_uid, warnings));
        let display_decimals = ds_meta.and_then(|m| m.replicates.first()).and_then(|r| r.decimals_length);
        let ds_reps = ds_meta.map_or(0, |m| m.replicates.len());
        let use_swap_3 = match inp.plan.offset_mapping {
            OffsetSubcolMapping::SwapHighLowOffsets => true,
            OffsetSubcolMapping::PlusMinusPerDataset => ds_reps >= 3 || (ds_reps == 0 && any_plus_minus_three),
            OffsetSubcolMapping::Direct => false,
        };
        let ds_width = if ds_reps > 0 {
            ds_reps
        } else if use_swap_3 {
            3
        } else {
            stride
        };
        let mut subcolumn_titles = inp
            .subcol_titles
            .and_then(|st| st.titles_for_column(col_idx, target_subs, uses_own_titles))
            .map(|raw| raw.into_iter().map(|t| clamp_title(&t, inp.sheet_uid, warnings)).collect::<Vec<String>>());
        if use_swap_3
            && let Some(titles) = subcolumn_titles.as_mut()
            && titles.len() >= 3
        {
            titles.swap(1, 2);
        }
        let use_dup_2 = matches!(inp.plan.offset_mapping, OffsetSubcolMapping::PlusMinusPerDataset) && !use_swap_3;

        let subcol_count = if use_swap_3 || use_dup_2 { 3 } else { ds_width.min(target_subs) };
        let mut subcolumns = vec![Vec::with_capacity(inp.records.len()); subcol_count];

        for (r, rec) in inp.records.iter().enumerate() {
            if use_swap_3 {
                // `.prism` `[0: Y, 1: +Err, 2: -Err]` -> CurveBook `[0: Mean, 1: -Err, 2: +Err]`
                let c_mean = parse_dataset_cell(rec, csv_col_base, r, 0, ds_meta, false, inp.csv_opts);
                let c_plus = parse_dataset_cell(rec, csv_col_base + 1, r, 1, ds_meta, false, inp.csv_opts);
                let c_minus = parse_dataset_cell(rec, csv_col_base + 2, r, 2, ds_meta, false, inp.csv_opts);
                if let Some(s0) = subcolumns.get_mut(0) {
                    s0.push(c_mean);
                }
                if let Some(s1) = subcolumns.get_mut(1) {
                    s1.push(c_minus);
                }
                if let Some(s2) = subcolumns.get_mut(2) {
                    s2.push(c_plus);
                }
            } else if use_dup_2 {
                let c_mean = parse_dataset_cell(rec, csv_col_base, r, 0, ds_meta, false, inp.csv_opts);
                let c_err = parse_dataset_cell(rec, csv_col_base + 1, r, 1, ds_meta, false, inp.csv_opts);
                if let Some(s0) = subcolumns.get_mut(0) {
                    s0.push(c_mean);
                }
                if let Some(s1) = subcolumns.get_mut(1) {
                    s1.push(c_err.clone());
                }
                if let Some(s2) = subcolumns.get_mut(2) {
                    s2.push(c_err);
                }
            } else {
                for (s, subcol) in subcolumns.iter_mut().enumerate() {
                    let cell = parse_dataset_cell(rec, csv_col_base + s, r, s, ds_meta, is_text_mode, inp.csv_opts);
                    subcol.push(cell);
                }
            }
        }
        csv_col_base = csv_col_base.saturating_add(ds_width);
        out.push(NormalizedDatasetColumn {
            title,
            display_decimals,
            subcolumn_titles,
            subcolumns,
            mv_role: None,
            mv_role_locked: false,
            nested_units: None,
        });
    }
    out
}

fn extract_mv_normalized_datasets(
    ds_count: usize,
    inp: &ExternalBuildInput<'_>,
    y_start: usize,
    warnings: &mut Vec<ImportWarning>,
) -> Vec<NormalizedDatasetColumn> {
    let mut out = Vec::with_capacity(ds_count);
    let mut csv_col_base = y_start;
    for col_idx in 0..ds_count {
        let ds_meta = inp.y_sets.get(col_idx);
        let title = ds_meta.and_then(|m| m.title_markup.as_deref()).map(|t| clamp_title(t, inp.sheet_uid, warnings));
        let display_decimals = ds_meta.and_then(|m| m.replicates.first()).and_then(|r| r.decimals_length);
        let current_type = ds_meta.and_then(|m| m.current_type.as_deref()).map(str::trim);
        let is_string_col = current_type.is_some_and(|ct| ct.eq_ignore_ascii_case("label"))
            || ds_meta.and_then(|m| m.replicates.first()).and_then(|r| r.value_type.as_deref()).is_some_and(|vt| vt.eq_ignore_ascii_case("string"));
        let mut cells = Vec::with_capacity(inp.records.len());
        for (r, rec) in inp.records.iter().enumerate() {
            cells.push(parse_dataset_cell(rec, csv_col_base, r, 0, ds_meta, is_string_col, inp.csv_opts));
        }
        let mv_role = current_type.and_then(|ct| {
            if ct.eq_ignore_ascii_case("categorical") {
                Some(VariableRole::Categorical)
            } else if ct.eq_ignore_ascii_case("label") {
                Some(VariableRole::Label)
            } else if ct.eq_ignore_ascii_case("continuous") || ct.eq_ignore_ascii_case("continues") {
                Some(VariableRole::Continuous)
            } else {
                None
            }
        });
        let ds_width = ds_meta.map_or(1, |m| m.replicates.len().max(1));
        csv_col_base = csv_col_base.saturating_add(ds_width);
        out.push(NormalizedDatasetColumn {
            title,
            display_decimals,
            subcolumn_titles: None,
            subcolumns: vec![cells],
            mv_role,
            mv_role_locked: ds_meta.is_some_and(|m| m.is_manual),
            nested_units: None,
        });
    }
    out
}

fn extract_nested_normalized_datasets(
    ds_count: usize,
    inp: &ExternalBuildInput<'_>,
    y_start: usize,
    warnings: &mut Vec<ImportWarning>,
) -> Vec<NormalizedDatasetColumn> {
    let units = inp.plan.subcolumn_mode.subcolumn_count().max(1);
    let uses_own_titles = inp.sheet_meta.uses_own_subcolumn_titles();
    let mut out = Vec::with_capacity(ds_count);
    let mut csv_col_base = y_start;
    for col_idx in 0..ds_count {
        let ds_meta = inp.y_sets.get(col_idx);
        let title = ds_meta.and_then(|m| m.title_markup.as_deref()).map(|t| clamp_title(t, inp.sheet_uid, warnings));
        let effective_title = title.clone().unwrap_or_else(|| default_column_label(col_idx));
        let subcolumn_titles = inp.subcol_titles.and_then(|st| st.titles_for_column(col_idx, units, uses_own_titles)).map(|raw| {
            raw.into_iter()
                .enumerate()
                .map(|(u, t)| if t.trim().is_empty() { format!("{effective_title}:{}", u + 1) } else { clamp_title(&t, inp.sheet_uid, warnings) })
                .collect()
        });
        let ds_width = ds_meta.map_or(units, |m| if m.replicates.is_empty() { units } else { m.replicates.len() });
        let subcol_count = ds_width.min(units);
        let mut subcolumns = vec![Vec::with_capacity(inp.records.len()); subcol_count];
        for (r, rec) in inp.records.iter().enumerate() {
            for (s, subcol) in subcolumns.iter_mut().enumerate() {
                subcol.push(parse_dataset_cell(rec, csv_col_base + s, r, s, ds_meta, false, inp.csv_opts));
            }
        }
        csv_col_base = csv_col_base.saturating_add(ds_width);
        out.push(NormalizedDatasetColumn {
            title,
            display_decimals: None,
            subcolumn_titles,
            subcolumns,
            mv_role: None,
            mv_role_locked: false,
            nested_units: Some(units),
        });
    }
    out
}

fn parse_dataset_cell(
    rec: &[String],
    csv_col: usize,
    row_idx: usize,
    rep_idx: usize,
    ds_meta: Option<&ExternalDataSetJson>,
    force_text: bool,
    csv_opts: &CsvOptions,
) -> Cell {
    let raw = rec.get(csv_col).map(String::as_str);
    let rep = ds_meta.and_then(|m| m.replicates.get(rep_idx));
    let mut cell = if rep.is_some_and(|rep| rep.text_rows.contains(&row_idx)) {
        raw.map_or_else(Cell::empty, Cell::text)
    } else if force_text {
        let trimmed = raw.unwrap_or_default().trim();
        if trimmed.is_empty() { Cell::empty() } else { Cell::text(trimmed) }
    } else {
        parse_cell_token(raw.unwrap_or_default(), csv_opts)
    };
    if rep.is_some_and(|rep| rep.excluded_rows.contains(&row_idx)) {
        cell.excluded = true;
    }
    cell
}

pub(super) fn import_external_info_sheets(
    ctx: &mut ExternalImportCtx<'_, '_>,
    data_uid_to_sheet_id: &BTreeMap<String, SheetId>,
    uid_to_sheet_id: &mut BTreeMap<String, SheetId>,
    doc: &mut ProjectDocument,
) -> Result<(), FormatError> {
    let zip_index = &mut *ctx.zip_index;
    let id_index = ctx.id_index;
    let doc_index = ctx.doc_index;
    let used_ids = &mut *ctx.used_ids;
    let warnings = &mut *ctx.warnings;
    for (idx, info_uid) in doc_index.info_sheet_ids.iter().enumerate() {
        let path = match id_index.find_info_sheet_json(info_uid) {
            IdLookup::Found(p) => p,
            IdLookup::Missing => {
                warnings.push_with(|| {
                    ImportWarning::new(
                        ImportWarningKind::MissingMetadata,
                        info_uid,
                        format!("info sheet `{info_uid}` has no matching `sheet.json`; skipping"),
                    )
                });
                continue;
            }
            IdLookup::Ambiguous(candidates) => {
                warnings.push_with(|| {
                    ImportWarning::new(
                        ImportWarningKind::MissingMetadata,
                        info_uid,
                        format!("ambiguous info `sheet.json` for `{info_uid}` ({} candidates); skipping", candidates.len()),
                    )
                });
                continue;
            }
        };
        let Some(bytes) = zip_index.read_entry(&path)? else {
            continue;
        };
        let val = match parse_bounded_json_outcome(&bytes) {
            BoundedJsonOutcome::Value(v) => v,
            BoundedJsonOutcome::BudgetExceeded(err) => return Err(err),
            BoundedJsonOutcome::SyntaxOrType(err) => {
                warnings.push_with(|| {
                    ImportWarning::new(ImportWarningKind::MissingMetadata, path, format!("could not parse info sheet `{info_uid}`: {err}"))
                });
                continue;
            }
        };
        let Some(info_meta) = ExternalInfoSheetJson::from_json(&val) else {
            continue;
        };

        let attr = doc_index.sheet_attrs.get(info_uid);
        let raw_title = resolve_sheet_title(attr.and_then(|a| a.title.as_deref()), info_meta.title.as_deref(), info_meta.title_plain.as_deref())
            .unwrap_or_else(|| format!("Info {}", idx + 1));
        let sid = warnings.with_scratch(|buf| allocate_valid_unique_sheet_id(Some(info_uid), "info", idx + 1, used_ids, buf));
        let title = warnings.with_scratch(|buf| clamp_title(&raw_title, sid.as_str(), buf));

        let color_tag = attr.and_then(|a| a.highlight_color).or(info_meta.highlight_color);
        let mut constants = Vec::with_capacity(info_meta.constants.len() + 1);

        let has_exp_date_const = info_meta.constants.iter().any(|(k, _)| k.eq_ignore_ascii_case("Experiment Date"));
        if !has_exp_date_const && let Some(raw_date) = info_meta.experiment_date {
            let cval = match parse_strict_iso8601_date(&raw_date) {
                Some(iso) => ConstantValue::Date(iso),
                None => ConstantValue::Text(raw_date),
            };
            constants.push((String::from("Experiment Date"), cval, None));
        }

        let mut unnamed_idx = 0_usize;
        for (raw_name, raw_val) in info_meta.constants {
            let cname = if raw_name.trim().is_empty() {
                let fallback = loop {
                    unnamed_idx = unnamed_idx.saturating_add(1);
                    let cand = format!("Constant {unnamed_idx}");
                    if !constants.iter().any(|(n, _, _): &(String, ConstantValue, Option<String>)| n.eq_ignore_ascii_case(&cand)) {
                        break cand;
                    }
                };
                warnings.push_with(|| {
                    ImportWarning::new(
                        ImportWarningKind::MissingMetadata,
                        info_uid,
                        format!("info sheet `{info_uid}` contained an unnamed constant; assigned fallback name `{fallback}`"),
                    )
                });
                fallback
            } else {
                warnings.with_scratch(|buf| clamp_title(&raw_name, sid.as_str(), buf))
            };
            let cval = parse_info_string_value(&raw_val);
            constants.push((cname, cval, None));
        }

        let mut sheet = build_info_sheet(NormalizedInfoSheetInput {
            id: sid,
            title,
            color_tag,
            constants,
            notes_markdown: info_meta.notes_text,
            floating_notes: Vec::new(),
        })?;
        if let Some(raw_alert) = info_meta.alert_text {
            let alert = if raw_alert.len() > MAX_FLOATING_NOTE_BODY_BYTES {
                let orig_len = raw_alert.len();
                warnings.push_with(|| {
                    ImportWarning::new(
                        ImportWarningKind::CoercedValue,
                        &path,
                        format!(
                            "info sheet `{info_uid}` alertText ({orig_len} bytes) exceeded {MAX_FLOATING_NOTE_BODY_BYTES} bytes and was truncated"
                        ),
                    )
                });
                truncate_utf8_to_bytes(&raw_alert, MAX_FLOATING_NOTE_BODY_BYTES).to_owned()
            } else {
                raw_alert
            };
            sheet.alert_text = Some(alert);
        }

        if let Some(ref linked_uid) = info_meta.linked_data_sheet_id
            && let Some(mapped_ds_id) = data_uid_to_sheet_id.get(linked_uid)
        {
            if let Some(ds) = doc.data_sheets.iter_mut().find(|d| d.id == *mapped_ds_id) {
                link_info_to_data_sheet(&mut sheet, ds, false);
            } else {
                sheet.linked_data_sheets.push(mapped_ds_id.clone());
            }
        }

        uid_to_sheet_id.insert(info_uid.clone(), sheet.id.clone());
        doc.add_info_sheet(sheet)?;
    }
    Ok(())
}

fn parse_info_string_value(raw: &str) -> ConstantValue {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return ConstantValue::Empty;
    }
    if let Some(iso) = parse_strict_iso8601_date(trimmed) {
        return ConstantValue::Date(iso);
    }
    if !has_redundant_leading_zero(trimmed)
        && let Ok(num) = trimmed.parse::<f64>()
        && num.is_finite()
    {
        return ConstantValue::Number(num);
    }
    ConstantValue::Text(raw.to_owned())
}
