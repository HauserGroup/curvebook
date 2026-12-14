use curvebook_doc::{
    DataSetColumn, DataSheet, MultipleVariablesTable, NestedTable, PartsOfWholeTable, SubcolumnMode, SurvivalTable, TableArchetype, XColumnMode,
    XyTable,
};

use crate::error::FormatError;

use super::{CsvOptions, CsvStreamWriter};

/// Export a [`DataSheet`] into RFC-4180 CSV/TSV text, preserving headers, titles, and `*` exclusions.
pub fn export_datasheet_to_csv(sheet: &DataSheet, opts: &CsvOptions) -> Result<String, FormatError> {
    export_datasheet_to_csv_with_neutralization(sheet, opts, true)
}

/// Export a [`DataSheet`] into RFC-4180 CSV/TSV text with configurable spreadsheet formula neutralization.
pub fn export_datasheet_to_csv_with_neutralization(sheet: &DataSheet, opts: &CsvOptions, neutralize_formulas: bool) -> Result<String, FormatError> {
    sheet.archetype.validate()?;
    let out = match &sheet.archetype {
        TableArchetype::Xy(t) => export_xy_csv(t, opts, neutralize_formulas),
        TableArchetype::Column(t) => export_dataset_table_csv(
            &DatasetCsvExportSpec {
                row_title_header: "Row Title",
                include_row_titles: t.row_titles_expanded || t.row_titles.iter().any(|s| !s.is_empty()),
                row_titles: &t.row_titles,
                data_sets: &t.data_sets,
                mode: t.subcolumn_mode,
                row_count: t.row_count(),
            },
            opts,
            neutralize_formulas,
        ),
        TableArchetype::Grouped(t) => export_dataset_table_csv(
            &DatasetCsvExportSpec {
                row_title_header: &t.row_factor_title,
                include_row_titles: t.row_titles.iter().any(|s| !s.is_empty()),
                row_titles: &t.row_titles,
                data_sets: &t.data_sets,
                mode: t.subcolumn_mode,
                row_count: t.row_count(),
            },
            opts,
            neutralize_formulas,
        ),
        TableArchetype::Contingency(t) => export_dataset_table_csv(
            &DatasetCsvExportSpec {
                row_title_header: &t.row_factor_title,
                include_row_titles: t.row_titles.iter().any(|s| !s.is_empty()),
                row_titles: &t.row_titles,
                data_sets: &t.data_sets,
                mode: SubcolumnMode::Single,
                row_count: t.row_count(),
            },
            opts,
            neutralize_formulas,
        ),
        TableArchetype::Survival(t) => export_survival_csv(t, opts, neutralize_formulas),
        TableArchetype::PartsOfWhole(t) => export_parts_of_whole_csv(t, opts, neutralize_formulas),
        TableArchetype::MultipleVariables(t) => export_multivar_csv(t, opts, neutralize_formulas),
        TableArchetype::Nested(t) => export_nested_csv(t, opts, neutralize_formulas),
    };
    Ok(out)
}

fn export_xy_csv(t: &XyTable, opts: &CsvOptions, neutralize_formulas: bool) -> String {
    let include_row_titles = t.row_titles_expanded || t.row_titles.iter().any(|s| !s.is_empty());
    let is_gen_seq = matches!(t.x_mode, XColumnMode::GeneratedSequence { .. });
    let x_cols = if is_gen_seq { 1 } else { t.x_mode.subcolumn_count() };
    let y_cols: usize = t.data_sets.iter().map(DataSetColumn::subcolumn_count).sum();
    let total_cols = usize::from(include_row_titles) + x_cols + y_cols;
    let row_count = t.row_count();
    let mut writer = CsvStreamWriter::with_estimated_cells(row_count, total_cols, opts, neutralize_formulas);

    writer.start_row();
    if include_row_titles {
        writer.write_header("Row Title");
    }
    if is_gen_seq {
        writer.write_header(&t.x_title);
    } else {
        let x_subs = t.x_mode.subcolumn_count();
        match t.x_mode {
            XColumnMode::Numbers { subcolumn_mode } if subcolumn_mode.is_pre_summarized() => {
                let sub_labels = subcolumn_mode.subcolumn_labels();
                for s in 0..x_subs {
                    let suffix = sub_labels.get(s).map(String::as_str).unwrap_or("X");
                    writer.write_header_with_suffix(&t.x_title, suffix);
                }
            }
            _ => {
                for s in 0..x_subs {
                    if s == 0 {
                        writer.write_header(&t.x_title);
                    } else {
                        let raw = format!("{}:{}", t.x_title, s + 1);
                        writer.write_header(&raw);
                    }
                }
            }
        }
    }
    write_dataset_headers(&mut writer, &t.data_sets, t.y_subcolumn_mode);

    for r in 0..row_count {
        writer.start_row();
        if include_row_titles {
            writer.write_label(t.row_titles.get(r).map(String::as_str).unwrap_or(""));
        }
        if is_gen_seq {
            let cell = t.materialized_x_cell_at(r);
            writer.write_cell(&cell);
        } else {
            let x_subs = t.x_mode.subcolumn_count();
            for s in 0..x_subs {
                if let Some(cell) = t.x_cells.get(r).and_then(|subs| subs.get(s)) {
                    writer.write_cell(cell);
                } else if let Some(v) = t.x_value_at(r) {
                    writer.write_number_cell(v, false);
                } else {
                    writer.write_empty_cell();
                }
            }
        }
        write_dataset_row(&mut writer, &t.data_sets, r);
    }
    writer.finish()
}

struct DatasetCsvExportSpec<'a> {
    row_title_header: &'a str,
    include_row_titles: bool,
    row_titles: &'a [String],
    data_sets: &'a [DataSetColumn],
    mode: SubcolumnMode,
    row_count: usize,
}

fn export_dataset_table_csv(spec: &DatasetCsvExportSpec<'_>, opts: &CsvOptions, neutralize_formulas: bool) -> String {
    let DatasetCsvExportSpec { row_title_header, include_row_titles, row_titles, data_sets, mode, row_count } = *spec;
    let data_cols: usize = data_sets.iter().map(DataSetColumn::subcolumn_count).sum();
    let total_cols = usize::from(include_row_titles) + data_cols;
    let mut writer = CsvStreamWriter::with_estimated_cells(row_count, total_cols, opts, neutralize_formulas);

    writer.start_row();
    if include_row_titles {
        writer.write_header(row_title_header);
    }
    write_dataset_headers(&mut writer, data_sets, mode);

    for r in 0..row_count {
        writer.start_row();
        if include_row_titles {
            writer.write_label(row_titles.get(r).map(String::as_str).unwrap_or(""));
        }
        write_dataset_row(&mut writer, data_sets, r);
    }
    writer.finish()
}

fn export_survival_csv(t: &SurvivalTable, opts: &CsvOptions, neutralize_formulas: bool) -> String {
    let include_row_titles = t.row_titles_expanded || t.row_titles.iter().any(|s| !s.is_empty());
    let cohort_cols: usize = t.cohorts.iter().map(DataSetColumn::subcolumn_count).sum();
    let total_cols = usize::from(include_row_titles) + 1 + cohort_cols;
    let row_count = t.row_count();
    let mut writer = CsvStreamWriter::with_estimated_cells(row_count, total_cols, opts, neutralize_formulas);

    writer.start_row();
    if include_row_titles {
        writer.write_header("Row Title");
    }
    writer.write_header(&t.time_title);
    write_dataset_headers(&mut writer, &t.cohorts, SubcolumnMode::Single);

    for r in 0..row_count {
        writer.start_row();
        if include_row_titles {
            writer.write_label(t.row_titles.get(r).map(String::as_str).unwrap_or(""));
        }
        match t.times.get(r) {
            Some(cell) => writer.write_cell(cell),
            None => writer.write_empty_cell(),
        }
        write_dataset_row(&mut writer, &t.cohorts, r);
    }
    writer.finish()
}

fn export_parts_of_whole_csv(t: &PartsOfWholeTable, opts: &CsvOptions, neutralize_formulas: bool) -> String {
    let data_cols: usize = t.data_sets.iter().map(DataSetColumn::subcolumn_count).sum();
    let total_cols = 1 + data_cols;
    let row_count = t.row_count();
    let mut writer = CsvStreamWriter::with_estimated_cells(row_count, total_cols, opts, neutralize_formulas);

    writer.start_row();
    writer.write_header("Slice");
    write_dataset_headers(&mut writer, &t.data_sets, SubcolumnMode::Single);

    for r in 0..row_count {
        writer.start_row();
        writer.write_label(t.slice_labels.get(r).map(String::as_str).unwrap_or(""));
        write_dataset_row(&mut writer, &t.data_sets, r);
    }
    writer.finish()
}

fn export_multivar_csv(t: &MultipleVariablesTable, opts: &CsvOptions, neutralize_formulas: bool) -> String {
    let include_row_titles = t.row_titles_expanded || t.row_titles.iter().any(|s| !s.is_empty());
    let total_cols = usize::from(include_row_titles) + t.variables.len();
    let row_count = t.row_count();
    let mut writer = CsvStreamWriter::with_estimated_cells(row_count, total_cols, opts, neutralize_formulas);

    writer.start_row();
    if include_row_titles {
        writer.write_header("Row Title");
    }
    for var in &t.variables {
        writer.write_header(&var.title);
    }

    for r in 0..row_count {
        writer.start_row();
        if include_row_titles {
            writer.write_label(t.row_titles.get(r).map(String::as_str).unwrap_or(""));
        }
        for var in &t.variables {
            match var.cells.get(r) {
                Some(cell) => writer.write_cell(cell),
                None => writer.write_empty_cell(),
            }
        }
    }
    writer.finish()
}

fn write_nested_subcolumn_header(writer: &mut CsvStreamWriter<'_>, group_title: &str, sub_title: &str, s_idx: usize) {
    let raw_prefix = format!("{group_title}:");
    if let Some(rest) = sub_title.strip_prefix(&raw_prefix)
        && !rest.trim().is_empty()
    {
        writer.write_header(sub_title);
        return;
    }
    let trimmed_group = group_title.trim();
    if trimmed_group.is_empty() {
        writer.write_header(sub_title);
        return;
    }
    let trimmed_prefix = format!("{trimmed_group}:");
    let trimmed_sub = sub_title.trim();
    if let Some(rest) = trimmed_sub.strip_prefix(&trimmed_prefix) {
        if rest.trim().is_empty() {
            writer.write_header(&format!("{trimmed_prefix}{}", s_idx + 1));
        } else {
            writer.write_header(trimmed_sub);
        }
        return;
    }
    let effective_sub = if trimmed_sub.is_empty() { format!("{}", s_idx + 1) } else { trimmed_sub.to_owned() };
    writer.write_header(&format!("{trimmed_prefix}{effective_sub}"));
}

fn export_nested_csv(t: &NestedTable, opts: &CsvOptions, neutralize_formulas: bool) -> String {
    let include_row_titles = t.row_titles_expanded || t.row_titles.iter().any(|s| !s.is_empty());
    let group_cols: usize = t.groups.iter().map(|g| g.biological_unit_count().max(g.subcolumn_titles.len())).sum();
    let total_cols = usize::from(include_row_titles) + group_cols;
    let row_count = t.row_count();
    let mut writer = CsvStreamWriter::with_estimated_cells(row_count, total_cols, opts, neutralize_formulas);

    writer.start_row();
    if include_row_titles {
        writer.write_header("Row Title");
    }
    for g in &t.groups {
        for (s_idx, sub_title) in g.subcolumn_titles.iter().enumerate() {
            write_nested_subcolumn_header(&mut writer, &g.title, sub_title, s_idx);
        }
    }

    for r in 0..row_count {
        writer.start_row();
        if include_row_titles {
            writer.write_label(t.row_titles.get(r).map(String::as_str).unwrap_or(""));
        }
        for g in &t.groups {
            for s in 0..g.biological_unit_count() {
                match g.cells.get(r).and_then(|subs| subs.get(s)) {
                    Some(cell) => writer.write_cell(cell),
                    None => writer.write_empty_cell(),
                }
            }
        }
    }
    writer.finish()
}

fn write_dataset_headers(writer: &mut CsvStreamWriter<'_>, data_sets: &[DataSetColumn], mode: SubcolumnMode) {
    let sub_labels = mode.subcolumn_labels();
    let subs = mode.subcolumn_count();
    for ds in data_sets {
        if subs <= 1 {
            writer.write_header(&ds.title);
        } else {
            for idx in 0..subs {
                let suffix = sub_labels.get(idx).map(String::as_str).unwrap_or("Y");
                writer.write_header_with_suffix(&ds.title, suffix);
            }
        }
    }
}

fn write_dataset_row(writer: &mut CsvStreamWriter<'_>, data_sets: &[DataSetColumn], r: usize) {
    for ds in data_sets {
        let subs = ds.subcolumn_count();
        for s in 0..subs {
            match ds.cell(r, s) {
                Some(cell) => writer.write_cell(cell),
                None => writer.write_empty_cell(),
            }
        }
    }
}
