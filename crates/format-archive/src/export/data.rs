//! Data-table archetype export, dataset JSON builders, and streaming `data.csv` writer
//! (`CB-517`, `CB-560`, `CB-588`).

use std::collections::BTreeMap;

use curvebook_doc::{
    Cell, CellValue, DataSetColumn, DataSheet, MultipleVariablesTable, SequenceProgression, SubcolumnMode, TableArchetype, TableFormatMetadata,
    VariableRole, XColumnMode, XyTable,
};
use serde_json::{Value, json};

use crate::schema::elapsed_unit_seconds_factor;
use curvebook_format_core::csv::{CsvOptions, CsvStreamWriter, format_cell_token};
use curvebook_format_core::error::{FormatError, ImportWarning, ImportWarningKind};

use super::format_meta::{
    ReplicateFormatAttrs, build_cell_alignments_json, build_merged_cell_attributes, build_replicate_json, resolve_x_format_attrs,
    resolve_y_format_attrs,
};
use super::richtext::encode_rich_text_value;
use super::xy_x::{
    ExportedXyXRow, XConversionLosses, compute_cv_sd, convert_xy_x_row, elapsed_milliseconds, format_elapsed_hms, x_is_date_text, xy_x_export_width,
};
pub(super) use super::xy_x::{normalize_datetime_unit, requires_numeric_elapsed_x};
use super::{ExportCtx, SCHEMA_DATA_SET};

#[derive(Debug, Clone, Copy)]
pub(super) enum ExportSubcolTransform {
    Direct,
    /// CurveBook `MeanLowHigh` `[Mean, -Err, +Err]` -> `.prism` `y_plus_minus` `[Y, +Err, -Err]`.
    SwapMeanLowHigh,
    /// CurveBook `MeanCvN` `[Mean, %CV, N]` -> `.prism` `y_sd_n` `[Mean, SD, N]`.
    ConvertCvPercentToSd,
    /// CurveBook `[Center, Lower, Upper]` -> `.prism` `y_high_low` `[Center, Upper - Center, Center - Lower]`.
    ConvertLimitsToOffsets,
}

pub(super) struct ExportedXMeta {
    pub(super) uid: String,
    pub(super) format: &'static str,
    pub(super) csv_width: usize,
}

pub(super) struct PreparedArchetype {
    pub(super) table_format: &'static str,
    pub(super) table_class: &'static str,
    pub(super) data_format: &'static str,
    pub(super) reps_count: Option<usize>,
    pub(super) x_meta: Option<ExportedXMeta>,
    pub(super) y_uids: Vec<String>,
    pub(super) y_total_csv_width: usize,
    pub(super) subcol_titles_uid: Option<String>,
    pub(super) y_transform: ExportSubcolTransform,
    pub(super) nested_units: usize,
}

fn resolve_export_data_format(
    mode: SubcolumnMode,
    sheet_id: &str,
    warnings: &mut Vec<ImportWarning>,
) -> (&'static str, Option<usize>, ExportSubcolTransform) {
    match mode {
        SubcolumnMode::Single => ("y_single", None, ExportSubcolTransform::Direct),
        SubcolumnMode::RawReplicates(n) => ("y_replicates", Some(n), ExportSubcolTransform::Direct),
        SubcolumnMode::MeanSdN => ("y_sd_n", None, ExportSubcolTransform::Direct),
        SubcolumnMode::MeanSemN => ("y_se_n", None, ExportSubcolTransform::Direct),
        SubcolumnMode::MeanCvN => {
            warnings.push(ImportWarning::new(
                ImportWarningKind::CoercedValue,
                sheet_id,
                format!("subcolumn mode MeanCvN on `{sheet_id}` converted to `y_sd_n` (SD = |Mean| * %CV / 100) for `.prism` export"),
            ));
            ("y_sd_n", None, ExportSubcolTransform::ConvertCvPercentToSd)
        }
        SubcolumnMode::MeanSd => ("y_sd", None, ExportSubcolTransform::Direct),
        SubcolumnMode::MeanSem => ("y_se", None, ExportSubcolTransform::Direct),
        SubcolumnMode::MeanLowHigh => ("y_plus_minus", None, ExportSubcolTransform::SwapMeanLowHigh),
        SubcolumnMode::UpperLowerLimits | SubcolumnMode::MedianIqr => {
            warnings.push(ImportWarning::new(
                ImportWarningKind::CoercedValue,
                sheet_id,
                format!("subcolumn mode {mode:?} on `{sheet_id}` converted to `y_high_low` offsets for `.prism` export"),
            ));
            ("y_high_low", None, ExportSubcolTransform::ConvertLimitsToOffsets)
        }
    }
}

pub(super) fn prepare_archetype_export(ctx: &mut ExportCtx<'_>, ds: &DataSheet) -> Result<PreparedArchetype, FormatError> {
    let csv_opts = CsvOptions { header_rows: 0, parse_asterisk_exclusions: false, ..CsvOptions::csv() };
    let sheet_id = ds.id.as_str();
    let fm = ds.format_metadata.as_ref();
    match &ds.archetype {
        TableArchetype::Xy(xy) => {
            let (data_format, reps_count, y_transform) = resolve_export_data_format(xy.y_subcolumn_mode, sheet_id, ctx.warnings);
            let x_meta = write_xy_x_dataset(ctx, xy, fm, sheet_id, &csv_opts)?;
            let (y_uids, y_total_csv_width) = write_dataset_columns_json(ctx, &xy.data_sets, data_format, y_transform, fm, &csv_opts, sheet_id)?;
            let subcol_titles_uid = write_subcol_titles_if_any(ctx, &xy.data_sets, y_transform)?;
            Ok(PreparedArchetype {
                table_format: "xy",
                table_class: "XYDataTable",
                data_format,
                reps_count,
                x_meta: Some(x_meta),
                y_uids,
                y_total_csv_width,
                subcol_titles_uid,
                y_transform,
                nested_units: 0,
            })
        }
        TableArchetype::Column(col) => {
            let (data_format, reps_count, y_transform) = resolve_export_data_format(col.subcolumn_mode, sheet_id, ctx.warnings);
            let (y_uids, y_total_csv_width) = write_dataset_columns_json(ctx, &col.data_sets, data_format, y_transform, fm, &csv_opts, sheet_id)?;
            let subcol_titles_uid = write_subcol_titles_if_any(ctx, &col.data_sets, y_transform)?;
            Ok(PreparedArchetype {
                table_format: "column",
                table_class: "DataTable",
                data_format,
                reps_count,
                x_meta: None,
                y_uids,
                y_total_csv_width,
                subcol_titles_uid,
                y_transform,
                nested_units: 0,
            })
        }
        TableArchetype::Grouped(grp) => {
            let (data_format, reps_count, y_transform) = resolve_export_data_format(grp.subcolumn_mode, sheet_id, ctx.warnings);
            let (y_uids, y_total_csv_width) = write_dataset_columns_json(ctx, &grp.data_sets, data_format, y_transform, fm, &csv_opts, sheet_id)?;
            let subcol_titles_uid = write_subcol_titles_if_any(ctx, &grp.data_sets, y_transform)?;
            Ok(PreparedArchetype {
                table_format: "grouped",
                table_class: "DataTable",
                data_format,
                reps_count,
                x_meta: None,
                y_uids,
                y_total_csv_width,
                subcol_titles_uid,
                y_transform,
                nested_units: 0,
            })
        }
        TableArchetype::Contingency(cont) => {
            let (y_uids, y_total_csv_width) =
                write_dataset_columns_json(ctx, &cont.data_sets, "y_single", ExportSubcolTransform::Direct, fm, &csv_opts, sheet_id)?;
            Ok(PreparedArchetype {
                table_format: "contingency",
                table_class: "DataTable",
                data_format: "y_single",
                reps_count: None,
                x_meta: None,
                y_uids,
                y_total_csv_width,
                subcol_titles_uid: None,
                y_transform: ExportSubcolTransform::Direct,
                nested_units: 0,
            })
        }
        TableArchetype::Survival(surv) => {
            let x_uid = ctx.alloc.next_uid();
            let x_fen = ctx.alloc.next_fen_id();
            let x_excl = collect_excluded_rows(surv.times.iter());
            let x_decimals = infer_decimals_from_cells(surv.times.iter(), &csv_opts);
            let x_attrs = resolve_x_format_attrs(fm, 0, surv.times.len());
            let x_json = json!({
                "@class": "DataSet",
                "$id": SCHEMA_DATA_SET,
                "uid": x_uid,
                "fenID": x_fen,
                "format": "y_single",
                "attributes": ["DS_ATTR_X"],
                "title": encode_rich_text_value(&surv.time_title),
                "replicates": [build_replicate_json("real", x_decimals, surv.times.len(), &x_excl, &x_attrs)]
            });
            ctx.writer.add_file(&format!("data/sets/{x_uid}.json"), serde_json::to_vec_pretty(&x_json)?)?;
            let x_meta = ExportedXMeta { uid: x_uid, format: "y_single", csv_width: 1 };
            let (y_uids, y_total_csv_width) =
                write_dataset_columns_json(ctx, &surv.cohorts, "y_single", ExportSubcolTransform::Direct, fm, &csv_opts, sheet_id)?;
            Ok(PreparedArchetype {
                table_format: "survival",
                table_class: "XYDataTable",
                data_format: "y_single",
                reps_count: None,
                x_meta: Some(x_meta),
                y_uids,
                y_total_csv_width,
                subcol_titles_uid: None,
                y_transform: ExportSubcolTransform::Direct,
                nested_units: 0,
            })
        }
        TableArchetype::PartsOfWhole(pow) => {
            let (y_uids, y_total_csv_width) =
                write_dataset_columns_json(ctx, &pow.data_sets, "y_single", ExportSubcolTransform::Direct, fm, &csv_opts, sheet_id)?;
            Ok(PreparedArchetype {
                table_format: "parts_of_whole",
                table_class: "DataTable",
                data_format: "y_single",
                reps_count: None,
                x_meta: None,
                y_uids,
                y_total_csv_width,
                subcol_titles_uid: None,
                y_transform: ExportSubcolTransform::Direct,
                nested_units: 0,
            })
        }
        TableArchetype::MultipleVariables(mv) => {
            let (y_uids, y_total_csv_width) = write_multivariable_columns_json(ctx, mv, fm, &csv_opts)?;
            Ok(PreparedArchetype {
                table_format: "multivariable",
                table_class: "DataTable",
                data_format: "y_single",
                reps_count: None,
                x_meta: None,
                y_uids,
                y_total_csv_width,
                subcol_titles_uid: None,
                y_transform: ExportSubcolTransform::Direct,
                nested_units: 0,
            })
        }
        TableArchetype::Nested(nested) => {
            let units = nested.groups.iter().map(curvebook_doc::NestedGroupColumn::biological_unit_count).max().unwrap_or(1).max(1);
            let mut y_uids = Vec::with_capacity(nested.groups.len());
            let mut st_entries = Vec::new();
            for (g_idx, grp) in nested.groups.iter().enumerate() {
                let uid = ctx.alloc.next_uid();
                let fen = ctx.alloc.next_fen_id();
                let mut reps_json = Vec::with_capacity(units);
                for s in 0..units {
                    let excl: Vec<usize> =
                        grp.cells.iter().enumerate().filter_map(|(r, row)| row.get(s).is_some_and(|c| c.excluded).then_some(r)).collect();
                    let dec = infer_decimals_from_cells(grp.cells.iter().filter_map(|row| row.get(s)), &csv_opts);
                    let attrs = resolve_y_format_attrs(fm, g_idx, s, grp.cells.len());
                    reps_json.push(build_replicate_json("real", dec, grp.cells.len(), &excl, &attrs));
                }
                let ds_json = json!({
                    "@class": "DataSet",
                    "$id": SCHEMA_DATA_SET,
                    "uid": uid,
                    "fenID": fen,
                    "format": "y_replicates",
                    "attributes": ["DS_ATTR_Y"],
                    "title": encode_rich_text_value(&grp.title),
                    "replicates": reps_json
                });
                ctx.writer.add_file(&format!("data/sets/{uid}.json"), serde_json::to_vec_pretty(&ds_json)?)?;
                y_uids.push(uid);

                let rep_titles: Vec<Value> = grp
                    .subcolumn_titles
                    .iter()
                    .take(units)
                    .enumerate()
                    .map(|(s, name)| json!({ "replicate": s, "name": encode_rich_text_value(name) }))
                    .collect();
                st_entries.push(json!({ "column": g_idx, "replicates": rep_titles }));
            }
            let subcol_titles_uid = write_subcol_titles_json(ctx, units, st_entries)?;
            let y_total_csv_width = nested.groups.len().saturating_mul(units);
            Ok(PreparedArchetype {
                table_format: "nested",
                table_class: "DataTable",
                data_format: "y_replicates",
                reps_count: Some(units),
                x_meta: None,
                y_uids,
                y_total_csv_width,
                subcol_titles_uid,
                y_transform: ExportSubcolTransform::Direct,
                nested_units: units,
            })
        }
    }
}

/// Stream headerless `data.csv` directly row-by-row into [`CsvStreamWriter`] without building
/// per-column or full-table `Vec<Vec<String>>` matrices (`CB-560`).
pub(super) fn stream_data_sheet_csv(
    ds: &DataSheet,
    row_titles: &[String],
    emit_rt_col: bool,
    prepared: &PreparedArchetype,
    row_count: usize,
) -> (String, usize) {
    let ncols = usize::from(emit_rt_col) + prepared.x_meta.as_ref().map_or(0, |x| x.csv_width) + prepared.y_total_csv_width;
    let csv_opts = CsvOptions { header_rows: 0, parse_asterisk_exclusions: false, ..CsvOptions::csv() };
    let mut csv = CsvStreamWriter::with_estimated_cells(row_count, ncols, &csv_opts, false);

    for r in 0..row_count {
        csv.start_row();
        if emit_rt_col {
            csv.write_field(row_titles.get(r).map_or("", String::as_str), false);
        }
        match &ds.archetype {
            TableArchetype::Xy(xy) => {
                write_xy_x_csv_row(&mut csv, xy, ds.format_metadata.as_ref(), r, &csv_opts);
                write_dataset_cols_csv_row(&mut csv, &xy.data_sets, r, prepared.y_transform, &csv_opts);
            }
            TableArchetype::Column(t) => write_dataset_cols_csv_row(&mut csv, &t.data_sets, r, prepared.y_transform, &csv_opts),
            TableArchetype::Grouped(t) => write_dataset_cols_csv_row(&mut csv, &t.data_sets, r, prepared.y_transform, &csv_opts),
            TableArchetype::Contingency(t) => write_dataset_cols_csv_row(&mut csv, &t.data_sets, r, ExportSubcolTransform::Direct, &csv_opts),
            TableArchetype::Survival(t) => {
                write_cell_opt(&mut csv, t.times.get(r), &csv_opts);
                write_dataset_cols_csv_row(&mut csv, &t.cohorts, r, ExportSubcolTransform::Direct, &csv_opts);
            }
            TableArchetype::PartsOfWhole(t) => write_dataset_cols_csv_row(&mut csv, &t.data_sets, r, ExportSubcolTransform::Direct, &csv_opts),
            TableArchetype::MultipleVariables(mv) => {
                for var in &mv.variables {
                    write_cell_opt(&mut csv, var.cells.get(r), &csv_opts);
                }
            }
            TableArchetype::Nested(nested) => {
                for grp in &nested.groups {
                    let row = grp.cells.get(r);
                    for s in 0..prepared.nested_units {
                        write_cell_opt(&mut csv, row.and_then(|cells| cells.get(s)), &csv_opts);
                    }
                }
            }
        }
    }

    (csv.finish(), ncols)
}

fn write_cell_opt(csv: &mut CsvStreamWriter<'_>, cell: Option<&Cell>, csv_opts: &CsvOptions) {
    match cell {
        None => csv.write_field("", false),
        Some(c) => match &c.value {
            CellValue::Empty => csv.write_field("", false),
            CellValue::Text(s) => csv.write_field(s, false),
            CellValue::Number(_) => {
                let tok = format_cell_token(c, csv_opts);
                csv.write_field(&tok, false);
            }
        },
    }
}

/// Unit written for a date column whose label is not a time unit; the format needs one.
const DEFAULT_DATETIME_UNIT: &str = "Hours";
const DEFAULT_SECONDS_PER_UNIT: f64 = 3_600.0;

pub(super) fn xy_exports_as_date_se(xy: &XyTable, format_metadata: Option<&TableFormatMetadata>) -> bool {
    if !matches!(xy.x_mode, XColumnMode::DateOrElapsedTime { .. }) {
        return false;
    }
    let Some(fm) = format_metadata else {
        return false;
    };
    if fm.x_error_cells.iter().any(|c| !c.is_empty() || c.excluded) {
        return true;
    }
    has_calendar_x_labels(fm) && xy.x_cells.iter().filter_map(|r| r.first()).any(|c| matches!(c.value, CellValue::Text(_)))
}

fn has_calendar_x_labels(fm: &TableFormatMetadata) -> bool {
    fm.x_time_display.as_ref().is_some_and(|td| td.is_calendar_date() && td.formatted_labels.iter().any(|s| !s.is_empty()))
}

/// Whether `.prism` export leaves out imported calendar labels. X cells are authoritative because the
/// labels do not follow cell edits, so a table with numeric X writes its elapsed values instead.
pub(super) fn omits_calendar_x_labels(xy: &XyTable, fm: &TableFormatMetadata) -> bool {
    let labels = fm.x_time_display.as_ref().map_or(&[][..], |td| td.formatted_labels.as_slice());
    matches!(xy.x_mode, XColumnMode::DateOrElapsedTime { .. })
        && has_calendar_x_labels(fm)
        && labels
            .iter()
            .zip(xy.x_cells.iter())
            .any(|(label, row)| !label.is_empty() && !row.first().is_some_and(|c| matches!(c.value, CellValue::Text(_))))
}

fn write_elapsed_or_text_cell(csv: &mut CsvStreamWriter<'_>, cell: Option<&Cell>, milliseconds_per_unit: f64, csv_opts: &CsvOptions) {
    match cell {
        None => csv.write_field("", false),
        Some(c) => {
            if let Some(hms) =
                c.value.finite_f64().and_then(|v| elapsed_milliseconds(v, milliseconds_per_unit).map(|ms| format_elapsed_hms(ms, v < 0.0)))
            {
                csv.write_field(&hms, false);
            } else {
                write_cell_opt(csv, Some(c), csv_opts);
            }
        }
    }
}

fn write_xy_x_csv_row(csv: &mut CsvStreamWriter<'_>, xy: &XyTable, format_metadata: Option<&TableFormatMetadata>, r: usize, csv_opts: &CsvOptions) {
    match &xy.x_mode {
        XColumnMode::GeneratedSequence { progression: SequenceProgression::Arithmetic, .. } => {
            // Series X occupies 0 columns in `data.csv`.
        }
        XColumnMode::GeneratedSequence { progression: SequenceProgression::Geometric, .. } => {
            let cell = xy.materialized_x_cell_at(r);
            write_cell_opt(csv, Some(&cell), csv_opts);
        }
        XColumnMode::DateOrElapsedTime { unit_label } if xy_exports_as_date_se(xy, format_metadata) => {
            let milliseconds_per_unit = elapsed_unit_seconds_factor(unit_label).unwrap_or(DEFAULT_SECONDS_PER_UNIT) * 1_000.0;
            write_elapsed_or_text_cell(csv, xy.x_cells.get(r).and_then(|row| row.first()), milliseconds_per_unit, csv_opts);
            let second = format_metadata.and_then(|fm| fm.x_error_cells.get(r));
            write_elapsed_or_text_cell(csv, second, milliseconds_per_unit, csv_opts);
        }
        XColumnMode::DateOrElapsedTime { unit_label } if !requires_numeric_elapsed_x(xy, unit_label) => {
            let milliseconds_per_unit = elapsed_unit_seconds_factor(unit_label).unwrap_or(DEFAULT_SECONDS_PER_UNIT) * 1_000.0;
            write_elapsed_or_text_cell(csv, xy.x_cells.get(r).and_then(|row| row.first()), milliseconds_per_unit, csv_opts);
        }
        XColumnMode::DateOrElapsedTime { .. } => {
            write_cell_opt(csv, xy.x_cells.get(r).and_then(|cells| cells.first()), csv_opts);
        }
        XColumnMode::Numbers { subcolumn_mode } => {
            let row = xy.x_cells.get(r).map(Vec::as_slice).unwrap_or(&[]);
            match convert_xy_x_row(*subcolumn_mode, row) {
                ExportedXyXRow::Single(c) => write_cell_opt(csv, Some(&c), csv_opts),
                ExportedXyXRow::MeanSd(c0, c1) => {
                    write_cell_opt(csv, Some(&c0), csv_opts);
                    write_cell_opt(csv, Some(&c1), csv_opts);
                }
            }
        }
    }
}

fn write_dataset_cols_csv_row(
    csv: &mut CsvStreamWriter<'_>,
    columns: &[DataSetColumn],
    r: usize,
    transform: ExportSubcolTransform,
    csv_opts: &CsvOptions,
) {
    for col in columns {
        let subs = col.subcolumn_count().max(1);
        let row = col.cells.get(r).map(Vec::as_slice).unwrap_or(&[]);
        match transform {
            ExportSubcolTransform::Direct => {
                for s in 0..subs {
                    write_cell_opt(csv, row.get(s), csv_opts);
                }
            }
            ExportSubcolTransform::SwapMeanLowHigh => {
                write_cell_opt(csv, row.first(), csv_opts);
                write_cell_opt(csv, row.get(2), csv_opts);
                write_cell_opt(csv, row.get(1), csv_opts);
            }
            ExportSubcolTransform::ConvertCvPercentToSd => {
                write_cell_opt(csv, row.first(), csv_opts);
                match (row.first().and_then(|c| c.value.finite_f64()), row.get(1).and_then(|c| c.value.finite_f64())) {
                    (Some(m), Some(cv)) => {
                        let sd = compute_cv_sd(m, cv);
                        if sd.is_finite() {
                            csv.write_float_opt_field(Some(sd));
                        } else {
                            csv.write_field("", false);
                        }
                    }
                    // A %CV without a mean must not pass for an SD; text says what it is.
                    (None, Some(_)) => csv.write_field("", false),
                    (_, None) => write_cell_opt(csv, row.get(1), csv_opts),
                }
                write_cell_opt(csv, row.get(2), csv_opts);
            }
            ExportSubcolTransform::ConvertLimitsToOffsets => {
                let center = row.first().and_then(|c| c.value.finite_f64());
                let lower = row.get(1).and_then(|c| c.value.finite_f64());
                let upper = row.get(2).and_then(|c| c.value.finite_f64());
                write_cell_opt(csv, row.first(), csv_opts);
                let plus = center.zip(upper).map(|(m, u)| (u - m).max(0.0)).filter(|v| v.is_finite());
                let minus = center.zip(lower).map(|(m, l)| (m - l).max(0.0)).filter(|v| v.is_finite());
                csv.write_float_opt_field(plus);
                csv.write_float_opt_field(minus);
            }
        }
    }
}

fn write_multivariable_columns_json(
    ctx: &mut ExportCtx<'_>,
    mv: &MultipleVariablesTable,
    format_metadata: Option<&TableFormatMetadata>,
    csv_opts: &CsvOptions,
) -> Result<(Vec<String>, usize), FormatError> {
    let mut y_uids = Vec::with_capacity(mv.variables.len());
    for (col_idx, var) in mv.variables.iter().enumerate() {
        let uid = ctx.alloc.next_uid();
        let fen = ctx.alloc.next_fen_id();
        let has_text = var.cells.iter().any(|c| matches!(c.value, CellValue::Text(_)));
        let current_type = match var.role {
            VariableRole::Label => "label",
            VariableRole::Categorical => "categorical",
            VariableRole::Continuous | VariableRole::Calculated => {
                if has_text {
                    "categorical"
                } else {
                    "continuous"
                }
            }
        };
        let dec = if current_type == "continuous" {
            resolve_explicit_or_inferred_decimals(var.display_decimals, || infer_decimals_from_cells(var.cells.iter(), csv_opts))
        } else {
            None
        };
        let attrs = resolve_y_format_attrs(format_metadata, col_idx, 0, var.cells.len());
        let rep = build_variable_replicate_json(&var.cells, dec, &attrs);

        let mut ds_map = serde_json::Map::new();
        ds_map.insert(String::from("@class"), Value::String(String::from("VariableDataSet")));
        ds_map.insert(String::from("$id"), Value::String(String::from(SCHEMA_DATA_SET)));
        ds_map.insert(String::from("uid"), Value::String(uid.clone()));
        ds_map.insert(String::from("fenID"), json!(fen));
        ds_map.insert(String::from("format"), Value::String(String::from("y_single")));
        ds_map.insert(String::from("flags"), json!([]));
        ds_map.insert(String::from("attributes"), json!(["DS_ATTR_Y"]));
        ds_map.insert(String::from("title"), encode_rich_text_value(&var.title));
        ds_map.insert(String::from("replicates"), Value::Array(vec![rep]));
        ds_map.insert(String::from("currentType"), Value::String(current_type.to_owned()));
        ds_map.insert(String::from("isManual"), Value::Bool(true));

        let texts_count = var.cells.iter().filter(|c| matches!(c.value, CellValue::Text(_))).count();
        let ints_count = var.cells.iter().filter(|c| c.value.finite_f64().is_some_and(|v| v.fract() == 0.0)).count();
        if texts_count > 0 {
            ds_map.insert(String::from("textsCount"), json!(texts_count));
        }
        if ints_count > 0 {
            ds_map.insert(String::from("integersCount"), json!(ints_count));
        }
        if current_type == "categorical" {
            let categories = build_variable_categories(&var.cells, csv_opts);
            if !categories.is_empty() {
                ds_map.insert(String::from("categories"), Value::Array(categories));
            }
        }

        ctx.writer.add_file(&format!("data/sets/{uid}.json"), serde_json::to_vec_pretty(&Value::Object(ds_map))?)?;
        y_uids.push(uid);
    }
    let width = y_uids.len();
    Ok((y_uids, width))
}

fn build_variable_replicate_json(cells: &[Cell], decimals: Option<u8>, attrs: &ReplicateFormatAttrs) -> Value {
    let mut map = serde_json::Map::new();
    map.insert(String::from("@class"), Value::String(String::from("DriverReplicate")));
    map.insert(String::from("valueType"), Value::String(String::from("real")));
    let mut common_attrs = vec!["NUMERIC"];
    if attrs.common_sci_notation {
        common_attrs.push("SCI_NOTATION");
    }
    map.insert(String::from("commonAttributes"), json!(common_attrs));
    map.insert(String::from("significantDigitsCount"), json!(7));
    if let Some(d) = decimals {
        map.insert(String::from("decimalsLength"), json!(d));
    }
    if !cells.is_empty() {
        map.insert(String::from("firstRow"), json!(0));
        map.insert(String::from("lastRow"), json!(cells.len() - 1));
    }

    let mut excluded_rows = Vec::new();
    let mut text_rows = Vec::new();
    for (r, cell) in cells.iter().enumerate() {
        if cell.excluded {
            excluded_rows.push(r);
        }
        if matches!(cell.value, CellValue::Text(_)) {
            text_rows.push(r);
        }
    }
    let cell_attrs = build_merged_cell_attributes(&excluded_rows, &text_rows, attrs, true);
    if !cell_attrs.is_empty() {
        map.insert(String::from("cellAttributes"), Value::Array(cell_attrs));
    }
    if !attrs.cell_alignments.is_empty() {
        map.insert(String::from("cellAlignments"), Value::Array(build_cell_alignments_json(&attrs.cell_alignments)));
    }
    Value::Object(map)
}

fn build_variable_categories(cells: &[Cell], csv_opts: &CsvOptions) -> Vec<Value> {
    let mut order: Vec<String> = Vec::new();
    let mut stats: BTreeMap<String, (usize, usize, usize)> = BTreeMap::new();
    let mut num_buf: String;
    for (r, cell) in cells.iter().enumerate() {
        let name: &str = match &cell.value {
            CellValue::Empty => continue,
            CellValue::Text(s) => s.trim(),
            CellValue::Number(_) => {
                num_buf = format_cell_token(cell, csv_opts);
                num_buf.trim()
            }
        };
        if name.is_empty() {
            continue;
        }
        // Look up `&str` before allocating an owned key (`CB-560`).
        if let Some(entry) = stats.get_mut(name) {
            entry.1 += 1;
            if cell.excluded {
                entry.2 += 1;
            }
        } else {
            let owned = name.to_owned();
            order.push(owned.clone());
            stats.insert(owned, (r, 1, usize::from(cell.excluded)));
        }
    }
    order
        .into_iter()
        .enumerate()
        .filter_map(|(id, name)| {
            let (first_row, usage, excl) = stats.get(&name).copied()?;
            Some(json!({
                "id": id,
                "firstRowIndex": first_row,
                "usageCount": usage,
                "excludesCount": excl,
                "name": name
            }))
        })
        .collect()
}

fn build_datetime_conversion_json(units: &str, zero_date: Option<&str>) -> Value {
    let mut map = serde_json::Map::new();
    map.insert(String::from("units"), Value::String(units.to_owned()));
    map.insert(String::from("flags"), json!(["ZERO_DATE", "AUTO_UNITS"]));
    if let Some(zd) = zero_date.map(str::trim).filter(|s| !s.is_empty()) {
        map.insert(String::from("zeroDate"), Value::String(zd.to_owned()));
    }
    Value::Object(map)
}

fn write_xy_x_dataset(
    ctx: &mut ExportCtx<'_>,
    xy: &XyTable,
    format_metadata: Option<&TableFormatMetadata>,
    sheet_id: &str,
    csv_opts: &CsvOptions,
) -> Result<ExportedXMeta, FormatError> {
    let uid = ctx.alloc.next_uid();
    let fen = ctx.alloc.next_fen_id();
    let row_count = xy.row_count();
    match &xy.x_mode {
        XColumnMode::GeneratedSequence { start, step, progression: SequenceProgression::Arithmetic } => {
            let x_attrs = resolve_x_format_attrs(format_metadata, 0, row_count);
            let mut rep = serde_json::Map::new();
            rep.insert(String::from("@class"), Value::String(String::from("SeriesReplicate")));
            rep.insert(String::from("valueType"), Value::String(String::from("real")));
            let mut common_attrs = vec!["NUMERIC", "NOEDIT", "NOTCONV"];
            if x_attrs.common_sci_notation {
                common_attrs.push("SCI_NOTATION");
            }
            rep.insert(String::from("commonAttributes"), json!(common_attrs));
            let start_s = format_cell_token(&Cell::number(*start), csv_opts);
            let step_s = format_cell_token(&Cell::number(*step), csv_opts);
            let series_dec = resolve_explicit_or_inferred_decimals(xy.x_display_decimals, || {
                infer_decimals_from_tokens([start_s.as_str(), step_s.as_str()].into_iter())
            });
            if let Some(d) = series_dec {
                rep.insert(String::from("decimalsLength"), json!(d));
            }
            rep.insert(String::from("significantDigitsCount"), json!(7));
            rep.insert(String::from("startValue"), json!(start));
            rep.insert(String::from("interval"), json!(step));
            let excl = collect_excluded_rows(xy.x_cells.iter().filter_map(|r| r.first()));
            let cell_attrs = build_merged_cell_attributes(&excl, &[], &x_attrs, false);
            if !cell_attrs.is_empty() {
                rep.insert(String::from("cellAttributes"), Value::Array(cell_attrs));
            }
            if !x_attrs.cell_alignments.is_empty() {
                rep.insert(String::from("cellAlignments"), Value::Array(build_cell_alignments_json(&x_attrs.cell_alignments)));
            }
            let x_json = json!({
                "@class": "DataSet",
                "$id": SCHEMA_DATA_SET,
                "uid": uid,
                "fenID": fen,
                "format": "series",
                "attributes": ["DS_ATTR_X"],
                "title": encode_rich_text_value(&xy.x_title),
                "replicates": [Value::Object(rep)]
            });
            ctx.writer.add_file(&format!("data/sets/{uid}.json"), serde_json::to_vec_pretty(&x_json)?)?;
            Ok(ExportedXMeta { uid, format: "series", csv_width: 0 })
        }
        XColumnMode::GeneratedSequence { progression: SequenceProgression::Geometric, .. } => {
            ctx.warnings.push(ImportWarning::new(
                ImportWarningKind::CoercedValue,
                sheet_id,
                format!("geometric X sequence on `{sheet_id}` materialized as explicit numeric X values in `.prism` export"),
            ));
            let dec = resolve_explicit_or_inferred_decimals(xy.x_display_decimals, || {
                let mut max_frac = 0_usize;
                for r in 0..row_count {
                    let tok = format_cell_token(&xy.materialized_x_cell_at(r), csv_opts);
                    max_frac = max_frac.max(token_frac_digits(&tok));
                }
                if max_frac == 0 { None } else { u8::try_from(max_frac.min(15)).ok() }
            });
            let excl = collect_excluded_rows(xy.x_cells.iter().filter_map(|r| r.first()));
            let x_attrs = resolve_x_format_attrs(format_metadata, 0, row_count);
            let x_json = json!({
                "@class": "DataSet",
                "$id": SCHEMA_DATA_SET,
                "uid": uid,
                "fenID": fen,
                "format": "y_single",
                "attributes": ["DS_ATTR_X"],
                "title": encode_rich_text_value(&xy.x_title),
                "replicates": [build_replicate_json("real", dec, row_count, &excl, &x_attrs)]
            });
            ctx.writer.add_file(&format!("data/sets/{uid}.json"), serde_json::to_vec_pretty(&x_json)?)?;
            Ok(ExportedXMeta { uid, format: "y_single", csv_width: 1 })
        }
        XColumnMode::DateOrElapsedTime { unit_label } if xy_exports_as_date_se(xy, format_metadata) => {
            let norm_units = normalize_datetime_unit(unit_label).unwrap_or(DEFAULT_DATETIME_UNIT);
            let zero_date = format_metadata.and_then(|fm| fm.x_zero_date.as_deref());
            let has_date_text0 = xy.x_cells.iter().filter_map(|r| r.first()).any(|c| matches!(c.value, CellValue::Text(_)));
            let has_date_text1 = format_metadata.is_some_and(|fm| fm.x_error_cells.iter().any(|c| matches!(c.value, CellValue::Text(_))));
            let vt0 = if has_date_text0 { "date" } else { "timespan" };
            let vt1 = if has_date_text1 || has_date_text0 { "date" } else { "timespan" };
            let excl0 = collect_excluded_rows(xy.x_cells.iter().filter_map(|r| r.first()));
            let excl1 = format_metadata.map_or_else(Vec::new, |fm| collect_excluded_rows(fm.x_error_cells.iter()));
            let dec = xy.x_display_decimals.map(|d| d.min(15));
            let x_attrs0 = resolve_x_format_attrs(format_metadata, 0, row_count);
            let x_attrs1 = resolve_x_format_attrs(format_metadata, 1, row_count);
            let x_json = json!({
                "@class": "DataSet",
                "$id": SCHEMA_DATA_SET,
                "uid": uid,
                "fenID": fen,
                "format": "date_se",
                "attributes": ["DS_ATTR_X"],
                "title": encode_rich_text_value(&xy.x_title),
                "dateTimeConversion": build_datetime_conversion_json(norm_units, zero_date),
                "replicates": [
                    build_replicate_json(vt0, dec, row_count, &excl0, &x_attrs0),
                    build_replicate_json(vt1, dec, row_count, &excl1, &x_attrs1)
                ]
            });
            ctx.writer.add_file(&format!("data/sets/{uid}.json"), serde_json::to_vec_pretty(&x_json)?)?;
            Ok(ExportedXMeta { uid, format: "date_se", csv_width: 2 })
        }
        XColumnMode::DateOrElapsedTime { unit_label } if !requires_numeric_elapsed_x(xy, unit_label) => {
            let norm_units = normalize_datetime_unit(unit_label).unwrap_or(DEFAULT_DATETIME_UNIT);
            let zero_date = format_metadata.and_then(|fm| fm.x_zero_date.as_deref());
            let excl = collect_excluded_rows(xy.x_cells.iter().filter_map(|r| r.first()));
            let x_attrs = resolve_x_format_attrs(format_metadata, 0, row_count);
            let (format, value_type) = if x_is_date_text(xy) { ("date", "date") } else { ("timeSpan", "timespan") };
            let x_json = json!({
                "@class": "DataSet",
                "$id": SCHEMA_DATA_SET,
                "uid": uid,
                "fenID": fen,
                "format": format,
                "attributes": ["DS_ATTR_X"],
                "title": encode_rich_text_value(&xy.x_title),
                "dateTimeConversion": build_datetime_conversion_json(norm_units, zero_date),
                "replicates": [build_replicate_json(value_type, xy.x_display_decimals.map(|d| d.min(15)), row_count, &excl, &x_attrs)]
            });
            ctx.writer.add_file(&format!("data/sets/{uid}.json"), serde_json::to_vec_pretty(&x_json)?)?;
            Ok(ExportedXMeta { uid, format, csv_width: 1 })
        }
        XColumnMode::DateOrElapsedTime { unit_label } => {
            let unit = unit_label.trim();
            let title = if unit.is_empty() || xy.x_title.trim().eq_ignore_ascii_case(unit) {
                encode_rich_text_value(&xy.x_title)
            } else {
                encode_rich_text_value(&format!("{} ({unit})", xy.x_title))
            };
            let shared_dec = resolve_explicit_or_inferred_decimals(xy.x_display_decimals, || {
                infer_decimals_from_cells(xy.x_cells.iter().filter_map(|row| row.first()), csv_opts)
            });
            let excl: Vec<usize> =
                xy.x_cells.iter().enumerate().filter_map(|(r, row)| row.first().is_some_and(|c| c.excluded).then_some(r)).collect();
            let x_attrs = resolve_x_format_attrs(format_metadata, 0, row_count);
            let x_json = json!({
                "@class": "DataSet",
                "$id": SCHEMA_DATA_SET,
                "uid": uid,
                "fenID": fen,
                "format": "y_single",
                "attributes": ["DS_ATTR_X"],
                "title": title,
                "replicates": [build_replicate_json("real", shared_dec, row_count, &excl, &x_attrs)]
            });
            ctx.writer.add_file(&format!("data/sets/{uid}.json"), serde_json::to_vec_pretty(&x_json)?)?;
            Ok(ExportedXMeta { uid, format: "y_single", csv_width: 1 })
        }
        XColumnMode::Numbers { subcolumn_mode } => {
            let (fmt, emit_subs) = xy_x_export_width(*subcolumn_mode);
            let mut losses = XConversionLosses::default();
            let mut exported_cols: Vec<Vec<Cell>> = vec![Vec::with_capacity(row_count); emit_subs];
            for r in 0..row_count {
                let row = xy.x_cells.get(r).map(Vec::as_slice).unwrap_or(&[]);
                let exported_row = convert_xy_x_row(*subcolumn_mode, row);
                losses.record(*subcolumn_mode, row, &exported_row);
                match exported_row {
                    ExportedXyXRow::Single(c0) => {
                        if let Some(col0) = exported_cols.first_mut() {
                            col0.push(c0);
                        }
                    }
                    ExportedXyXRow::MeanSd(c0, c1) => {
                        if let Some(col0) = exported_cols.first_mut() {
                            col0.push(c0);
                        }
                        if let Some(col1) = exported_cols.get_mut(1) {
                            col1.push(c1);
                        }
                    }
                }
            }
            ctx.warnings.extend(losses.messages(sheet_id).map(|msg| ImportWarning::new(ImportWarningKind::CoercedValue, sheet_id, msg)));
            let shared_dec = exported_cols
                .iter()
                .filter_map(|col| resolve_explicit_or_inferred_decimals(xy.x_display_decimals, || infer_decimals_from_cells(col.iter(), csv_opts)))
                .max();
            let reps: Vec<Value> = exported_cols
                .iter()
                .enumerate()
                .map(|(sub_idx, col)| {
                    let excl = collect_excluded_rows(col.iter());
                    let x_attrs = resolve_x_format_attrs(format_metadata, sub_idx, row_count);
                    build_replicate_json("real", shared_dec, row_count, &excl, &x_attrs)
                })
                .collect();
            let x_json = json!({
                "@class": "DataSet",
                "$id": SCHEMA_DATA_SET,
                "uid": uid,
                "fenID": fen,
                "format": fmt,
                "attributes": ["DS_ATTR_X"],
                "title": encode_rich_text_value(&xy.x_title),
                "replicates": reps
            });
            ctx.writer.add_file(&format!("data/sets/{uid}.json"), serde_json::to_vec_pretty(&x_json)?)?;
            Ok(ExportedXMeta { uid, format: fmt, csv_width: emit_subs })
        }
    }
}

fn write_dataset_columns_json(
    ctx: &mut ExportCtx<'_>,
    columns: &[DataSetColumn],
    data_format: &str,
    transform: ExportSubcolTransform,
    format_metadata: Option<&TableFormatMetadata>,
    csv_opts: &CsvOptions,
    sheet_id: &str,
) -> Result<(Vec<String>, usize), FormatError> {
    let mut y_uids = Vec::with_capacity(columns.len());
    let mut total_width = 0_usize;
    let has_integer_n_subcol = matches!(data_format, "y_sd_n" | "y_se_n" | "y_cv_n");

    for (col_idx, col) in columns.iter().enumerate() {
        let uid = ctx.alloc.next_uid();
        let fen = ctx.alloc.next_fen_id();
        let subs = col.subcolumn_count().max(1);
        total_width = total_width.saturating_add(subs);

        let mut acc = YMetaAccumulator {
            max_frac: vec![0_usize; subs],
            warned_zero_cv: false,
            warned_overflow: false,
            missing_center_limit_rows: 0,
            text_limit_cells: 0,
            missing_mean_cv_rows: 0,
            clamped_limit_rows: 0,
            need_infer: col.display_decimals.is_none(),
        };

        for row in &col.cells {
            inspect_y_row_for_meta(row, subs, transform, csv_opts, &mut acc);
        }
        let max_frac = acc.max_frac;
        if acc.warned_zero_cv {
            ctx.warnings.push(ImportWarning::new(
                ImportWarningKind::CoercedValue,
                sheet_id,
                format!("MeanCvN row with Mean = 0 on `{sheet_id}` converted to SD = 0 in `.prism` `y_sd_n` export"),
            ));
        }
        if acc.warned_overflow {
            ctx.warnings.push(ImportWarning::new(
                ImportWarningKind::CoercedValue,
                sheet_id,
                format!("overflowing derived error value on `{sheet_id}` omitted in `.prism` export"),
            ));
        }
        if acc.missing_center_limit_rows > 0 {
            ctx.warnings.push(ImportWarning::new(
                ImportWarningKind::CoercedValue,
                sheet_id,
                format!(
                    "column `{}` on `{sheet_id}` had {} row(s) with limit values but no central value that is a number; limits could not be converted to offsets and were left empty",
                    col.title, acc.missing_center_limit_rows
                ),
            ));
        }
        if acc.text_limit_cells > 0 {
            ctx.warnings.push(ImportWarning::new(
                ImportWarningKind::CoercedValue,
                sheet_id,
                format!(
                    "column `{}` on `{sheet_id}` had {} limit cell(s) with text, which has no offset from the central value; they were left empty",
                    col.title, acc.text_limit_cells
                ),
            ));
        }
        if acc.missing_mean_cv_rows > 0 {
            ctx.warnings.push(ImportWarning::new(
                ImportWarningKind::CoercedValue,
                sheet_id,
                format!(
                    "column `{}` on `{sheet_id}` had {} row(s) with a %CV but no mean that is a number; the SD could not be calculated and was left empty",
                    col.title, acc.missing_mean_cv_rows
                ),
            ));
        }
        if acc.clamped_limit_rows > 0 {
            ctx.warnings.push(ImportWarning::new(
                ImportWarningKind::CoercedValue,
                sheet_id,
                format!(
                    "column `{}` on `{sheet_id}` had {} row(s) with a limit on the wrong side of the central value; negative offset(s) were clamped to 0",
                    col.title, acc.clamped_limit_rows
                ),
            ));
        }

        let mut reps_json = Vec::with_capacity(subs);
        for s in 0..subs {
            let source_sub = match transform {
                ExportSubcolTransform::SwapMeanLowHigh | ExportSubcolTransform::ConvertLimitsToOffsets if s == 1 => 2,
                ExportSubcolTransform::SwapMeanLowHigh | ExportSubcolTransform::ConvertLimitsToOffsets if s == 2 => 1,
                _ => s,
            };
            let excl: Vec<usize> =
                col.cells.iter().enumerate().filter_map(|(r, row)| row.get(source_sub).is_some_and(|c| c.excluded).then_some(r)).collect();
            let is_int_n = has_integer_n_subcol && s == 2;
            let value_type = if is_int_n { "int" } else { "real" };
            let dec = if is_int_n {
                None
            } else {
                resolve_explicit_or_inferred_decimals(col.display_decimals, || {
                    let f = max_frac.get(s).copied().unwrap_or(0);
                    if f == 0 { None } else { u8::try_from(f.min(15)).ok() }
                })
            };
            let attrs = resolve_y_format_attrs(format_metadata, col_idx, source_sub, col.cells.len());
            reps_json.push(build_replicate_json(value_type, dec, col.cells.len(), &excl, &attrs));
        }
        let ds_json = json!({
            "@class": "DataSet",
            "$id": SCHEMA_DATA_SET,
            "uid": uid,
            "fenID": fen,
            "format": data_format,
            "attributes": ["DS_ATTR_Y"],
            "title": encode_rich_text_value(&col.title),
            "replicates": reps_json
        });
        ctx.writer.add_file(&format!("data/sets/{uid}.json"), serde_json::to_vec_pretty(&ds_json)?)?;
        y_uids.push(uid);
    }
    Ok((y_uids, total_width))
}

fn record_float_frac(max_frac: &mut [usize], slot: usize, val: f64, csv_opts: &CsvOptions, need_infer: bool) {
    if need_infer && val.is_finite() {
        let tok = format_cell_token(&Cell::number(val), csv_opts);
        if let Some(m) = max_frac.get_mut(slot) {
            *m = (*m).max(token_frac_digits(&tok));
        }
    }
}

fn record_cell_frac(max_frac: &mut [usize], slot: usize, cell: Option<&Cell>, csv_opts: &CsvOptions, need_infer: bool) {
    if need_infer && let Some(c) = cell {
        if let Some(v) = c.value.finite_f64() {
            record_float_frac(max_frac, slot, v, csv_opts, true);
        } else if let CellValue::Text(s) = &c.value
            && let Some(m) = max_frac.get_mut(slot)
        {
            *m = (*m).max(token_frac_digits(s));
        }
    }
}

struct YMetaAccumulator {
    max_frac: Vec<usize>,
    warned_zero_cv: bool,
    warned_overflow: bool,
    missing_center_limit_rows: usize,
    text_limit_cells: usize,
    missing_mean_cv_rows: usize,
    clamped_limit_rows: usize,
    need_infer: bool,
}

fn inspect_y_row_for_meta(row: &[Cell], subs: usize, transform: ExportSubcolTransform, csv_opts: &CsvOptions, acc: &mut YMetaAccumulator) {
    let need_infer = acc.need_infer;
    let max_frac = &mut acc.max_frac;
    let warned_zero_cv = &mut acc.warned_zero_cv;
    let warned_overflow = &mut acc.warned_overflow;
    match transform {
        ExportSubcolTransform::Direct => {
            for s in 0..subs {
                record_cell_frac(max_frac, s, row.get(s), csv_opts, need_infer);
            }
        }
        ExportSubcolTransform::SwapMeanLowHigh => {
            record_cell_frac(max_frac, 0, row.first(), csv_opts, need_infer);
            record_cell_frac(max_frac, 1, row.get(2), csv_opts, need_infer);
            record_cell_frac(max_frac, 2, row.get(1), csv_opts, need_infer);
        }
        ExportSubcolTransform::ConvertCvPercentToSd => {
            record_cell_frac(max_frac, 0, row.first(), csv_opts, need_infer);
            match (row.first().and_then(|c| c.value.finite_f64()), row.get(1).and_then(|c| c.value.finite_f64())) {
                (Some(m), Some(cv)) => {
                    if m == 0.0 && cv > 0.0 {
                        *warned_zero_cv = true;
                    }
                    let sd = compute_cv_sd(m, cv);
                    if !sd.is_finite() {
                        *warned_overflow = true;
                    } else {
                        record_float_frac(max_frac, 1, sd, csv_opts, need_infer);
                    }
                }
                (None, Some(_)) => acc.missing_mean_cv_rows = acc.missing_mean_cv_rows.saturating_add(1),
                (_, None) => record_cell_frac(max_frac, 1, row.get(1), csv_opts, need_infer),
            }
            record_cell_frac(max_frac, 2, row.get(2), csv_opts, need_infer);
        }
        ExportSubcolTransform::ConvertLimitsToOffsets => {
            record_cell_frac(max_frac, 0, row.first(), csv_opts, need_infer);
            let center = row.first().and_then(|c| c.value.finite_f64());
            let lower = row.get(1).and_then(|c| c.value.finite_f64());
            let upper = row.get(2).and_then(|c| c.value.finite_f64());
            if center.is_none() && (lower.is_some() || upper.is_some()) {
                acc.missing_center_limit_rows = acc.missing_center_limit_rows.saturating_add(1);
            }
            let text_limits = row.iter().skip(1).take(2).filter(|c| matches!(c.value, CellValue::Text(_))).count();
            acc.text_limit_cells = acc.text_limit_cells.saturating_add(text_limits);
            let mut clamped = false;
            if let (Some(m), Some(u)) = (center, upper) {
                if u < m {
                    clamped = true;
                }
                let plus = (u - m).max(0.0);
                if !plus.is_finite() {
                    *warned_overflow = true;
                } else {
                    record_float_frac(max_frac, 1, plus, csv_opts, need_infer);
                }
            }
            if let (Some(m), Some(l)) = (center, lower) {
                if l > m {
                    clamped = true;
                }
                let minus = (m - l).max(0.0);
                if !minus.is_finite() {
                    *warned_overflow = true;
                } else {
                    record_float_frac(max_frac, 2, minus, csv_opts, need_infer);
                }
            }
            if clamped {
                acc.clamped_limit_rows = acc.clamped_limit_rows.saturating_add(1);
            }
        }
    }
}

/// Shared `SubColumnTitlesDataSet` JSON writer used by both `Nested` and `DataSetColumn` tables
/// (`CB-588`).
fn write_subcol_titles_json(ctx: &mut ExportCtx<'_>, replicate_count: usize, entries: Vec<Value>) -> Result<Option<String>, FormatError> {
    if entries.is_empty() {
        return Ok(None);
    }
    let uid = ctx.alloc.next_uid();
    let fen = ctx.alloc.next_fen_id();
    let st_json = json!({
        "@class": "SubColumnTitlesDataSet",
        "$id": SCHEMA_DATA_SET,
        "uid": uid,
        "fenID": fen,
        "format": "text_replicates",
        "replicate count": replicate_count,
        "titles": entries
    });
    ctx.writer.add_file(&format!("data/sets/{uid}.json"), serde_json::to_vec_pretty(&st_json)?)?;
    Ok(Some(uid))
}

fn write_subcol_titles_if_any(
    ctx: &mut ExportCtx<'_>,
    columns: &[DataSetColumn],
    transform: ExportSubcolTransform,
) -> Result<Option<String>, FormatError> {
    let swap_1_2 = matches!(transform, ExportSubcolTransform::SwapMeanLowHigh | ExportSubcolTransform::ConvertLimitsToOffsets);
    let mut entries = Vec::new();
    let mut max_subs = 0_usize;
    for (c_idx, col) in columns.iter().enumerate() {
        if col.subcolumn_titles.iter().any(|t| !t.trim().is_empty()) {
            let mut reps = Vec::with_capacity(col.subcolumn_titles.len());
            for (s, name) in col.subcolumn_titles.iter().enumerate() {
                let target_rep = if swap_1_2 {
                    match s {
                        1 => 2,
                        2 => 1,
                        other => other,
                    }
                } else {
                    s
                };
                max_subs = max_subs.max(target_rep + 1);
                reps.push(json!({ "replicate": target_rep, "name": encode_rich_text_value(name) }));
            }
            entries.push(json!({ "column": c_idx, "replicates": reps }));
        }
    }
    write_subcol_titles_json(ctx, max_subs, entries)
}

fn collect_excluded_rows<'a>(cells: impl Iterator<Item = &'a Cell>) -> Vec<usize> {
    cells.enumerate().filter_map(|(r, c)| c.excluded.then_some(r)).collect()
}

pub(super) fn extract_row_titles(archetype: &TableArchetype) -> &[String] {
    match archetype {
        TableArchetype::Xy(t) => &t.row_titles,
        TableArchetype::Column(t) => &t.row_titles,
        TableArchetype::Grouped(t) => &t.row_titles,
        TableArchetype::Contingency(t) => &t.row_titles,
        TableArchetype::Survival(t) => &t.row_titles,
        TableArchetype::PartsOfWhole(t) => &t.slice_labels,
        TableArchetype::MultipleVariables(t) => &t.row_titles,
        TableArchetype::Nested(t) => &t.row_titles,
    }
}

fn resolve_explicit_or_inferred_decimals(explicit: Option<u8>, infer: impl FnOnce() -> Option<u8>) -> Option<u8> {
    match explicit {
        Some(d) => Some(d.min(15)),
        None => infer(),
    }
}

fn token_frac_digits(raw: &str) -> usize {
    let s = raw.trim();
    if s.is_empty() || s.parse::<f64>().is_err() {
        return 0;
    }
    let Some((_, frac)) = s.split_once('.') else {
        return 0;
    };
    if let Some((mantissa_frac, _)) = frac.split_once(['e', 'E']) { mantissa_frac.len().max(6) } else { frac.trim_end_matches('0').len() }
}

fn infer_decimals_from_tokens<'a>(tokens: impl Iterator<Item = &'a str>) -> Option<u8> {
    let max_frac = tokens.map(token_frac_digits).max().unwrap_or(0);
    if max_frac == 0 { None } else { u8::try_from(max_frac.min(15)).ok() }
}

fn infer_decimals_from_cells<'a>(cells: impl Iterator<Item = &'a Cell>, csv_opts: &CsvOptions) -> Option<u8> {
    let mut max_frac = 0_usize;
    for cell in cells {
        match &cell.value {
            CellValue::Empty => {}
            CellValue::Text(s) => max_frac = max_frac.max(token_frac_digits(s)),
            CellValue::Number(_) => {
                let tok = format_cell_token(cell, csv_opts);
                max_frac = max_frac.max(token_frac_digits(&tok));
            }
        }
    }
    if max_frac == 0 { None } else { u8::try_from(max_frac.min(15)).ok() }
}
