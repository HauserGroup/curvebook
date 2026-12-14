//! `.prism` archive data-layer CSV/JSON fidelity verification.

use std::collections::BTreeMap;

use serde_json::Value;

use super::diagnostics::{ArchiveDiagnosticsContext, ArchiveSourceMaps, run_archive_analysis_diagnostics};
use crate::observe::{ObservedArchiveCache, file_name_ci};
use crate::report::EnginePipelineSummary;
use crate::{bump_count, bump_key};

struct LoadedArchiveTableData {
    sheet_meta: curvebook_format::prism::schema::ExternalDataSheetJson,
    x_set: Option<curvebook_format::prism::schema::ExternalDataSetJson>,
    y_sets: Vec<curvebook_format::prism::schema::ExternalDataSetJson>,
    csv_text: String,
}

enum LoadedArchiveTable {
    Ready(Box<LoadedArchiveTableData>),
    Ignored,
    SkippedWithWarning,
}

fn read_cached_or_zip_json<'a>(
    zip_index: &mut curvebook_format::zip::ZipIndex<'_>,
    observed_cache: Option<&'a ObservedArchiveCache>,
    path: &str,
) -> Option<std::borrow::Cow<'a, Value>> {
    if let Some(val) = observed_cache.and_then(|c| c.json_entries.get(path)) {
        return Some(std::borrow::Cow::Borrowed(val));
    }
    let bytes = zip_index.read_entry(path).ok()??;
    serde_json::from_slice::<Value>(&bytes).ok().map(std::borrow::Cow::Owned)
}

fn load_archive_table_for_check(
    zip_index: &mut curvebook_format::zip::ZipIndex<'_>,
    id_index: &curvebook_format::prism::schema::ArchiveIdIndex,
    observed_cache: Option<&ObservedArchiveCache>,
    sheet_uid: &str,
) -> LoadedArchiveTable {
    use curvebook_format::prism::import::is_supported_external_table_plan;
    use curvebook_format::prism::schema::{ExternalDataSetJson, ExternalDataSheetJson, IdLookup};

    let IdLookup::Found(sheet_path) = id_index.find_data_sheet_json(sheet_uid) else {
        return LoadedArchiveTable::SkippedWithWarning;
    };
    let Some(sheet_val) = read_cached_or_zip_json(zip_index, observed_cache, &sheet_path) else {
        return LoadedArchiveTable::SkippedWithWarning;
    };
    let Some(sheet_meta) = ExternalDataSheetJson::from_json(&sheet_val) else {
        return LoadedArchiveTable::Ignored;
    };
    if sheet_meta.is_analysis_view() {
        return LoadedArchiveTable::Ignored;
    }
    let Some(table_uid) = sheet_meta.table.uid.as_deref().filter(|s| !s.trim().is_empty()) else {
        return LoadedArchiveTable::SkippedWithWarning;
    };
    let IdLookup::Found(csv_path) = id_index.find_table_csv(table_uid) else {
        return LoadedArchiveTable::SkippedWithWarning;
    };
    let Some(x_set) = load_opt_dataset_for_check(zip_index, id_index, observed_cache, sheet_meta.table.x_data_set.as_deref()) else {
        return LoadedArchiveTable::SkippedWithWarning;
    };
    if sheet_meta.table.row_titles_data_set.is_some()
        && load_opt_dataset_for_check(zip_index, id_index, observed_cache, sheet_meta.table.row_titles_data_set.as_deref()).is_none()
    {
        return LoadedArchiveTable::SkippedWithWarning;
    }
    let mut y_sets: Vec<ExternalDataSetJson> = Vec::with_capacity(sheet_meta.table.data_sets.len());
    for ds_uid in &sheet_meta.table.data_sets {
        let Some(Some(ds)) = load_opt_dataset_for_check(zip_index, id_index, observed_cache, Some(ds_uid.as_str())) else {
            return LoadedArchiveTable::SkippedWithWarning;
        };
        y_sets.push(ds);
    }
    if !is_supported_external_table_plan(&sheet_meta, &y_sets) {
        return LoadedArchiveTable::SkippedWithWarning;
    }
    let csv_text = if let Some(cached) = observed_cache.and_then(|c| c.csv_entries.get(&csv_path)) {
        cached.clone()
    } else {
        let Ok(Some(csv_bytes)) = zip_index.read_entry(&csv_path) else {
            return LoadedArchiveTable::SkippedWithWarning;
        };
        let Ok(text) = String::from_utf8(csv_bytes) else {
            return LoadedArchiveTable::SkippedWithWarning;
        };
        text
    };
    LoadedArchiveTable::Ready(Box::new(LoadedArchiveTableData { sheet_meta, x_set, y_sets, csv_text }))
}

pub(super) fn verify_archive_data_layer_and_analyses(
    bytes: &[u8],
    observed_cache: Option<&ObservedArchiveCache>,
    record_id: &str,
    report: &curvebook_format::ImportReport,
    pipeline: &mut EnginePipelineSummary,
) {
    use curvebook_format::prism::import::external_archive_zip_limits;
    use curvebook_format::prism::schema::{ArchiveIdIndex, ExternalDocumentIndex, is_external_indexed_document};
    use curvebook_format::zip::{ZipIndex, ZipReadOptions};

    let Ok(mut zip_index) = ZipIndex::from_bytes_with_options(bytes, external_archive_zip_limits(), ZipReadOptions::external_interop()) else {
        return;
    };
    let doc_val: std::borrow::Cow<'_, Value> = if let Some(cached_doc) = observed_cache.and_then(|c| c.document_json.as_ref()) {
        std::borrow::Cow::Borrowed(cached_doc)
    } else {
        let doc_path = zip_index
            .entry_names()
            .find(|p| p.eq_ignore_ascii_case("document.json"))
            .or_else(|| zip_index.entry_names().find(|p| !p.starts_with("__MACOSX/") && file_name_ci(p, "document.json")))
            .map(str::to_owned);
        let Some(doc_path) = doc_path else {
            return;
        };
        let Ok(Some(raw_doc)) = zip_index.read_entry(&doc_path) else {
            return;
        };
        let clean_doc = raw_doc.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&raw_doc);
        let Ok(val) = serde_json::from_slice::<Value>(clean_doc) else {
            return;
        };
        std::borrow::Cow::Owned(val)
    };
    if !is_external_indexed_document(&doc_val) {
        return;
    }

    let id_index = ArchiveIdIndex::from_zip_index(&zip_index);
    let doc_index = ExternalDocumentIndex::from_json(&doc_val);

    pipeline.archive_fidelity_files_checked += 1;
    let mut file_diffs = 0usize;
    let mut imported_ds_idx = 0usize;
    let mut data_uid_to_sheet_id: BTreeMap<String, curvebook_doc::SheetId> = BTreeMap::new();
    let mut data_set_positions = curvebook_format::ExternalDataSetPositions::new();

    for sheet_uid in &doc_index.data_sheet_ids {
        let LoadedArchiveTableData { sheet_meta, x_set, y_sets, csv_text } =
            match load_archive_table_for_check(&mut zip_index, &id_index, observed_cache, sheet_uid) {
                LoadedArchiveTable::Ready(data) => *data,
                LoadedArchiveTable::Ignored => continue,
                LoadedArchiveTable::SkippedWithWarning => {
                    pipeline.archive_fidelity_tables_skipped_with_warning += 1;
                    continue;
                }
            };

        let Some(imported_ds) = report.document.data_sheets.get(imported_ds_idx) else {
            file_diffs += 1;
            bump_key(&mut pipeline.archive_fidelity_diff_classes, "missing_imported_data_sheet");
            break;
        };
        imported_ds_idx += 1;
        data_uid_to_sheet_id.insert(sheet_uid.clone(), imported_ds.id.clone());
        for (pos, ds_uid) in sheet_meta.table.data_sets.iter().enumerate() {
            data_set_positions.insert(ds_uid.clone(), (sheet_uid.clone(), pos));
        }

        let (cells_checked, table_diffs) = compare_external_csv_against_datasheet(
            &sheet_meta,
            x_set.as_ref(),
            &y_sets,
            &csv_text,
            imported_ds,
            &mut pipeline.archive_fidelity_diff_classes,
        );
        pipeline.archive_fidelity_tables_checked += 1;
        pipeline.archive_fidelity_cells_checked = pipeline.archive_fidelity_cells_checked.saturating_add(cells_checked);
        file_diffs = file_diffs.saturating_add(table_diffs);
    }

    if imported_ds_idx != report.document.data_sheets.len() {
        file_diffs += 1;
        bump_key(&mut pipeline.archive_fidelity_diff_classes, "extra_imported_data_sheet");
    }

    if file_diffs > 0 {
        pipeline.archive_fidelity_diff_files += 1;
        pipeline.archive_fidelity_diffs_total = pipeline.archive_fidelity_diffs_total.saturating_add(file_diffs);
    }

    // Step 7: `.prism` cached-result diagnostic comparison per `analysisClass`.
    let source_maps = ArchiveSourceMaps { data_uid_to_sheet_id: &data_uid_to_sheet_id, data_set_positions: &data_set_positions };
    let diag_ctx = ArchiveDiagnosticsContext {
        id_index: &id_index,
        observed_cache,
        doc_index: &doc_index,
        source_maps: &source_maps,
        imported_doc: &report.document,
        record_id,
    };
    run_archive_analysis_diagnostics(&mut zip_index, &diag_ctx, pipeline);
}

fn load_opt_dataset_for_check(
    zip_index: &mut curvebook_format::zip::ZipIndex<'_>,
    id_index: &curvebook_format::prism::schema::ArchiveIdIndex,
    observed_cache: Option<&ObservedArchiveCache>,
    uid_opt: Option<&str>,
) -> Option<Option<curvebook_format::prism::schema::ExternalDataSetJson>> {
    use curvebook_format::prism::schema::{ExternalDataSetJson, IdLookup};
    let Some(uid) = uid_opt else {
        return Some(None);
    };
    let IdLookup::Found(path) = id_index.find_dataset_json(uid) else {
        return None;
    };
    let val = read_cached_or_zip_json(zip_index, observed_cache, &path)?;
    ExternalDataSetJson::from_json(&val).map(Some)
}

struct CsvLayoutSpec<'a> {
    has_rt: bool,
    rt_cols: usize,
    x_fmt: &'a str,
    x_csv_cols: usize,
}

struct CellCheckCounters<'a> {
    cells_checked: usize,
    diffs: usize,
    diff_classes: &'a mut BTreeMap<String, usize>,
}

impl CellCheckCounters<'_> {
    fn record_diff(&mut self, cls: &str) {
        self.diffs += 1;
        bump_key(self.diff_classes, cls);
    }

    fn check_cell(&mut self, exp: &curvebook_doc::Cell, act: &curvebook_doc::Cell, prefix: &str) {
        use curvebook_doc::CellValue;

        self.cells_checked += 1;
        if exp.excluded != act.excluded {
            self.diffs += 1;
            bump_count(self.diff_classes, format!("{prefix}_excluded_mismatch"));
        }
        let vals_eq = match (&exp.value, &act.value) {
            (CellValue::Empty, CellValue::Empty) => true,
            (CellValue::Number(a), CellValue::Number(b)) => floats_close_1e12(*a, *b),
            (CellValue::Text(a), CellValue::Text(b)) => a == b,
            _ => false,
        };
        if !vals_eq {
            self.diffs += 1;
            bump_count(self.diff_classes, format!("{prefix}_value_mismatch"));
        }
    }
}

fn compare_external_csv_x_and_titles(
    sheet_meta: &curvebook_format::prism::schema::ExternalDataSheetJson,
    x_set: Option<&curvebook_format::prism::schema::ExternalDataSetJson>,
    records: &[Vec<String>],
    imported_ds: &curvebook_doc::DataSheet,
    csv_opts: &curvebook_format::csv::CsvOptions,
    layout: &CsvLayoutSpec<'_>,
    counters: &mut CellCheckCounters<'_>,
) {
    use curvebook_doc::{Cell, CellValue, MAX_TITLE_BYTES, TableArchetype, XColumnMode, truncate_utf8_to_bytes};
    use curvebook_format::csv::parse_cell_token;

    let empty_cell = Cell::empty();

    if layout.has_rt {
        let imported_rt: &[String] = match &imported_ds.archetype {
            TableArchetype::Xy(t) => &t.row_titles,
            TableArchetype::Column(t) => &t.row_titles,
            TableArchetype::Grouped(t) => &t.row_titles,
            TableArchetype::Contingency(t) => &t.row_titles,
            TableArchetype::Survival(t) => &t.row_titles,
            TableArchetype::PartsOfWhole(t) => &t.slice_labels,
            TableArchetype::MultipleVariables(t) => &t.row_titles,
            TableArchetype::Nested(t) => &t.row_titles,
        };
        for (r, rec) in records.iter().enumerate() {
            let expected = truncate_utf8_to_bytes(rec.first().map(String::as_str).unwrap_or("").trim(), MAX_TITLE_BYTES);
            let actual = imported_rt.get(r).map(String::as_str).unwrap_or("");
            if expected != actual {
                counters.record_diff("row_title_mismatch");
            }
        }
    }

    match &imported_ds.archetype {
        TableArchetype::Xy(xy) if layout.x_csv_cols > 0 => {
            let x_subs = xy.x_mode.subcolumn_count();
            let expected_x_subs = if layout.x_fmt == "date_se" { 1 } else { layout.x_csv_cols };
            if x_subs != expected_x_subs {
                counters.record_diff("x_subcolumn_count_mismatch");
            }
            let elapsed_unit = match &xy.x_mode {
                XColumnMode::DateOrElapsedTime { unit_label } => Some(unit_label.as_str()),
                _ => None,
            };
            for (r, rec) in records.iter().enumerate() {
                for s in 0..x_subs.min(expected_x_subs) {
                    let raw = rec.get(layout.rt_cols + s).map(String::as_str).unwrap_or("");
                    let mut exp = parse_cell_token(raw, csv_opts);
                    if let Some(unit_label) = elapsed_unit
                        && let CellValue::Text(ref text) = exp.value
                        && let Some(parsed) = parse_elapsed_hms_to_unit(text, unit_label)
                    {
                        exp.value = CellValue::Number(parsed);
                    }
                    if x_set.and_then(|xs| xs.replicates.get(s)).is_some_and(|rep| rep.excluded_rows.contains(&r)) {
                        exp.excluded = true;
                    }
                    let act = xy.x_cells.get(r).and_then(|row| row.get(s)).unwrap_or(&empty_cell);
                    counters.check_cell(&exp, act, "x_cell");
                }
            }
        }
        TableArchetype::Xy(xy) if sheet_meta.table.x_data_set.is_some() && layout.x_fmt == "series" => {
            let rep = x_set.and_then(|s| s.replicates.first());
            let exp_start = rep.and_then(|r| r.start_value).unwrap_or(0.0);
            let exp_step = rep.and_then(|r| r.interval).unwrap_or(1.0);
            match xy.x_mode {
                XColumnMode::GeneratedSequence { start, step, .. } => {
                    if !floats_close_1e12(start, exp_start) || !floats_close_1e12(step, exp_step) {
                        counters.record_diff("x_series_params_mismatch");
                    }
                }
                _ => counters.record_diff("x_series_mode_mismatch"),
            }
        }
        TableArchetype::Survival(surv) if sheet_meta.table.x_data_set.is_some() => {
            if layout.x_fmt == "series" {
                let rep = x_set.and_then(|s| s.replicates.first());
                let exp_start = rep.and_then(|r| r.start_value).unwrap_or(0.0);
                let exp_step = rep.and_then(|r| r.interval).unwrap_or(1.0);
                for r in 0..records.len().max(1) {
                    let val = exp_start + (r as f64) * exp_step;
                    let exp = if val.is_finite() { Cell::number(val) } else { Cell::empty() };
                    let act = surv.times.get(r).unwrap_or(&empty_cell);
                    counters.check_cell(&exp, act, "survival_time");
                }
            } else {
                for (r, rec) in records.iter().enumerate() {
                    let raw = rec.get(layout.rt_cols).map(String::as_str).unwrap_or("");
                    let mut exp = parse_cell_token(raw, csv_opts);
                    if x_set.and_then(|xs| xs.replicates.first()).is_some_and(|rep| rep.excluded_rows.contains(&r)) {
                        exp.excluded = true;
                    }
                    let act = surv.times.get(r).unwrap_or(&empty_cell);
                    counters.check_cell(&exp, act, "survival_time");
                }
            }
        }
        _ => {}
    }
}

pub(crate) fn compare_external_csv_against_datasheet(
    sheet_meta: &curvebook_format::prism::schema::ExternalDataSheetJson,
    x_set: Option<&curvebook_format::prism::schema::ExternalDataSetJson>,
    y_sets: &[curvebook_format::prism::schema::ExternalDataSetJson],
    csv_text: &str,
    imported_ds: &curvebook_doc::DataSheet,
    diff_classes: &mut BTreeMap<String, usize>,
) -> (usize, usize) {
    use curvebook_doc::{Cell, CellValue, DataSetColumn, TableArchetype};
    use curvebook_format::csv::{CsvOptions, parse_delimited_records};

    let empty_cell = Cell::empty();
    let csv_opts = CsvOptions { header_rows: 0, has_row_titles: false, parse_asterisk_exclusions: false, ..CsvOptions::csv() };
    let Ok(records) = parse_delimited_records(csv_text, &csv_opts) else {
        bump_key(diff_classes, "csv_parse_error");
        return (0, 1);
    };

    let mut counters = CellCheckCounters { cells_checked: 0, diffs: 0, diff_classes };
    let expected_rows = records.len().max(1);
    if imported_ds.archetype.row_count() != expected_rows {
        counters.record_diff("row_count_mismatch");
    }
    let has_rt = sheet_meta.table.row_titles_data_set.is_some();
    let rt_cols = usize::from(has_rt);

    let x_fmt = sheet_meta
        .table
        .x_data_set_format
        .as_deref()
        .or_else(|| x_set.and_then(|s| s.format.as_deref()))
        .unwrap_or("y_single")
        .trim()
        .to_ascii_lowercase();
    let x_csv_cols = if sheet_meta.table.x_data_set.is_none() {
        0
    } else {
        match x_fmt.as_str() {
            "series" => 0,
            "y_errorbar" | "date_se" => 2,
            _ => 1,
        }
    };
    let y_start = rt_cols + x_csv_cols;
    let layout = CsvLayoutSpec { has_rt, rt_cols, x_fmt: &x_fmt, x_csv_cols };

    compare_external_csv_x_and_titles(sheet_meta, x_set, &records, imported_ds, &csv_opts, &layout, &mut counters);

    // 3. Verify Y datasets.
    let raw_fmt = sheet_meta.table.data_format.as_deref().map(str::trim).unwrap_or("y_single").to_ascii_lowercase();
    let is_text_mode = matches!(raw_fmt.as_str(), "text" | "text_replicates");
    let default_stride = match raw_fmt.as_str() {
        "y_sd_n" | "y_se_n" | "y_cv_n" | "y_high_low" => 3,
        "y_sd" | "y_se" | "y_cv" | "y_plus_minus" => 2,
        "y_replicates" | "text_replicates" => {
            let max_ds = y_sets.iter().map(|ds| ds.replicates.len()).max().unwrap_or(1);
            sheet_meta.table.replicates_count.unwrap_or(max_ds).max(max_ds).max(1)
        }
        _ => 1,
    };

    let expected_y_cols = y_sets.len().max(1);
    let mut verify_ds_columns = |cols: &[DataSetColumn], target_subs: usize, censored_code: Option<i64>| {
        if cols.len() != expected_y_cols {
            counters.record_diff("y_column_count_mismatch");
        }
        let mut csv_col_base = y_start;
        for (col_idx, ds_meta) in y_sets.iter().enumerate() {
            let Some(act_col) = cols.get(col_idx) else {
                counters.record_diff("missing_y_column");
                break;
            };
            let ds_reps = ds_meta.replicates.len();
            let ds_width = if ds_reps > 0 { ds_reps } else { default_stride };
            let use_swap_3 = raw_fmt == "y_high_low" || (raw_fmt == "y_plus_minus" && ds_reps >= 3);
            let use_dup_2 = raw_fmt == "y_plus_minus" && !use_swap_3;
            if ((use_swap_3 || use_dup_2) && target_subs != 3) || (!use_swap_3 && !use_dup_2 && ds_width > target_subs) {
                counters.record_diff("y_subcolumn_width_mismatch");
            }

            for (r, rec) in records.iter().enumerate() {
                if use_swap_3 {
                    let c0 = parse_ext_cell_for_check(rec, csv_col_base, r, 0, ds_meta, false, &csv_opts);
                    let c_plus = parse_ext_cell_for_check(rec, csv_col_base + 1, r, 1, ds_meta, false, &csv_opts);
                    let c_minus = parse_ext_cell_for_check(rec, csv_col_base + 2, r, 2, ds_meta, false, &csv_opts);
                    for (s, exp) in [(0, &c0), (1, &c_minus), (2, &c_plus)] {
                        let act = act_col.cell(r, s).unwrap_or(&empty_cell);
                        counters.check_cell(exp, act, "y_cell");
                    }
                } else if use_dup_2 {
                    let c0 = parse_ext_cell_for_check(rec, csv_col_base, r, 0, ds_meta, false, &csv_opts);
                    let c_err = parse_ext_cell_for_check(rec, csv_col_base + 1, r, 1, ds_meta, false, &csv_opts);
                    for (s, exp) in [(0, &c0), (1, &c_err), (2, &c_err)] {
                        let act = act_col.cell(r, s).unwrap_or(&empty_cell);
                        counters.check_cell(exp, act, "y_cell");
                    }
                } else {
                    for s in 0..ds_width.min(target_subs) {
                        let mut exp = parse_ext_cell_for_check(rec, csv_col_base + s, r, s, ds_meta, is_text_mode, &csv_opts);
                        if s == 0
                            && exp.is_empty()
                            && let Some(cc) = censored_code
                            && ds_meta.replicates.first().is_some_and(|rep| rep.censored_rows.contains(&r))
                        {
                            exp.value = CellValue::Number(cc as f64);
                        }
                        let act = act_col.cell(r, s).unwrap_or(&empty_cell);
                        counters.check_cell(&exp, act, "y_cell");
                    }
                }
            }
            csv_col_base = csv_col_base.saturating_add(ds_width);
        }
    };

    match &imported_ds.archetype {
        TableArchetype::Xy(t) => verify_ds_columns(&t.data_sets, t.y_subcolumn_mode.subcolumn_count(), None),
        TableArchetype::Column(t) => verify_ds_columns(&t.data_sets, t.subcolumn_mode.subcolumn_count(), None),
        TableArchetype::Grouped(t) => verify_ds_columns(&t.data_sets, t.subcolumn_mode.subcolumn_count(), None),
        TableArchetype::Contingency(t) => verify_ds_columns(&t.data_sets, 1, None),
        TableArchetype::PartsOfWhole(t) => verify_ds_columns(&t.data_sets, 1, None),
        TableArchetype::Survival(t) => verify_ds_columns(&t.cohorts, 1, Some(t.censored_code)),
        TableArchetype::MultipleVariables(mv) => {
            if mv.variables.len() != expected_y_cols {
                counters.record_diff("mv_variable_count_mismatch");
            }
            let mut csv_col_base = y_start;
            for (col_idx, ds_meta) in y_sets.iter().enumerate() {
                let Some(act_var) = mv.variables.get(col_idx) else {
                    counters.record_diff("missing_mv_variable");
                    break;
                };
                let is_str = ds_meta.current_type.as_deref().map(str::trim).is_some_and(|ct| ct.eq_ignore_ascii_case("label"))
                    || ds_meta.replicates.first().and_then(|r| r.value_type.as_deref()).is_some_and(|vt| vt.eq_ignore_ascii_case("string"));
                for (r, rec) in records.iter().enumerate() {
                    let exp = parse_ext_cell_for_check(rec, csv_col_base, r, 0, ds_meta, is_str, &csv_opts);
                    let act = act_var.cells.get(r).unwrap_or(&empty_cell);
                    counters.check_cell(&exp, act, "mv_cell");
                }
                csv_col_base = csv_col_base.saturating_add(ds_meta.replicates.len().max(1));
            }
        }
        TableArchetype::Nested(nested) => {
            if nested.groups.len() != expected_y_cols {
                counters.record_diff("nested_group_count_mismatch");
            }
            let units = nested.groups.first().map_or(1, curvebook_doc::NestedGroupColumn::biological_unit_count).max(1);
            let mut csv_col_base = y_start;
            for (col_idx, ds_meta) in y_sets.iter().enumerate() {
                let Some(act_grp) = nested.groups.get(col_idx) else {
                    counters.record_diff("missing_nested_group");
                    break;
                };
                let ds_width = if ds_meta.replicates.is_empty() { units } else { ds_meta.replicates.len() };
                if ds_width > units {
                    counters.record_diff("nested_subcolumn_width_mismatch");
                }
                for (r, rec) in records.iter().enumerate() {
                    for s in 0..ds_width.min(units) {
                        let exp = parse_ext_cell_for_check(rec, csv_col_base + s, r, s, ds_meta, false, &csv_opts);
                        let act = act_grp.cells.get(r).and_then(|row| row.get(s)).unwrap_or(&empty_cell);
                        counters.check_cell(&exp, act, "nested_cell");
                    }
                }
                csv_col_base = csv_col_base.saturating_add(ds_width);
            }
        }
    }

    (counters.cells_checked, counters.diffs)
}

fn parse_ext_cell_for_check(
    rec: &[String],
    csv_col: usize,
    row_idx: usize,
    rep_idx: usize,
    ds_meta: &curvebook_format::prism::schema::ExternalDataSetJson,
    force_text: bool,
    csv_opts: &curvebook_format::csv::CsvOptions,
) -> curvebook_doc::Cell {
    use curvebook_doc::Cell;
    use curvebook_format::csv::parse_cell_token;

    let raw = rec.get(csv_col).map(String::as_str);
    let rep = ds_meta.replicates.get(rep_idx);
    let mut cell = if rep.is_some_and(|r| r.text_rows.contains(&row_idx)) {
        raw.map_or_else(Cell::empty, Cell::text)
    } else if force_text {
        let trimmed = raw.unwrap_or_default().trim();
        if trimmed.is_empty() { Cell::empty() } else { Cell::text(trimmed) }
    } else {
        parse_cell_token(raw.unwrap_or_default(), csv_opts)
    };
    if rep.is_some_and(|r| r.excluded_rows.contains(&row_idx)) {
        cell.excluded = true;
    }
    cell
}

fn elapsed_unit_seconds_factor(unit_label: &str) -> f64 {
    match unit_label.trim().to_ascii_lowercase().as_str() {
        "ms" | "msec" | "millisecond" | "milliseconds" => 0.001,
        "s" | "sec" | "secs" | "second" | "seconds" => 1.0,
        "m" | "min" | "mins" | "minute" | "minutes" => 60.0,
        "h" | "hr" | "hrs" | "hour" | "hours" => 3_600.0,
        "d" | "day" | "days" => 86_400.0,
        "wk" | "wks" | "week" | "weeks" => 604_800.0,
        _ => 3_600.0,
    }
}

fn parse_elapsed_hms_to_unit(raw: &str, unit_label: &str) -> Option<f64> {
    let trimmed = raw.trim();
    let (neg, body) = match trimmed.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, trimmed.strip_prefix('+').unwrap_or(trimmed)),
    };
    let mut parts = body.split(':');
    let (h_str, m_str, s_str) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let hours: u64 = h_str.parse().ok()?;
    let mins: u64 = m_str.parse().ok()?;
    let secs: f64 = s_str.parse().ok()?;
    if mins >= 60 || !secs.is_finite() || !(0.0..60.0).contains(&secs) {
        return None;
    }
    let total_secs = (hours as f64) * 3_600.0 + (mins as f64) * 60.0 + secs;
    let signed = if neg { -total_secs } else { total_secs };
    let val = signed / elapsed_unit_seconds_factor(unit_label);
    val.is_finite().then_some(val)
}

fn floats_close_1e12(a: f64, b: f64) -> bool {
    let a = if a == 0.0 { 0.0 } else { a };
    let b = if b == 0.0 { 0.0 } else { b };
    let tol = 1e-12 * a.abs().max(b.abs()).max(1.0);
    (a - b).abs() <= tol
}
