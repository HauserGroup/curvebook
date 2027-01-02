//! Tidy RFC-4180 CSV and structured JSON exporters for [`ResultSheet`] outputs,
//! designed for downstream R, Python, Snakemake, and Nextflow analysis pipelines.

use std::borrow::Cow;

use curvebook_doc::{
    AnalysisSpec, ChecklistItem, CiBound, DataSheet, FittedCurveOverlay, ObservationAccounting, PairwiseComparisonRecord, ResultCell,
    ResultCellDetail, ResultProvenance, ResultScalarEntry, ResultSheet, ResultStatus, ResultTab, SheetId, SourceCellId,
};

use crate::archive::validate_data_sheet_floats;
use crate::csv::{CsvOptions, CsvStreamWriter, neutralize_csv_formula_cow, push_localized_finite_float};
use crate::error::FormatError;

/// Structured JSON representation of a [`ResultSheet`] for external pipeline consumption.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct ResultSheetExportJson<'a> {
    pub id: &'a SheetId,
    pub title: &'a str,
    pub status: &'a ResultStatus,
    pub provenance: &'a ResultProvenance,
    pub analysis: &'a AnalysisSpec,
    pub scalars: &'a [ResultScalarEntry],
    pub tabs: &'a [ResultTab],
    pub pairwise_comparisons: &'a [PairwiseComparisonRecord],
    pub fitted_curves: &'a [FittedCurveOverlay],
    pub eliminated_outliers: &'a [SourceCellId],
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    pub fit_precision_classes: &'a [curvebook_doc::DatasetFitPrecision],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub analyzable_data: Option<&'a DataSheet>,
    pub checklist: &'a [ChecklistItem],
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    pub cell_details: &'a [ResultCellDetail],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub observation_accounting: Option<&'a ObservationAccounting>,
}

/// Return a human-readable provenance or staleness warning when exporting an imported [`ResultSheet`],
/// or `None` for natively computed results.
#[must_use]
pub fn result_sheet_export_warning(sheet: &ResultSheet) -> Option<String> {
    match &sheet.provenance {
        ResultProvenance::Computed => None,
        ResultProvenance::Imported { source_format, original_kind_label, .. } => {
            let kind_suffix = if original_kind_label.trim().is_empty() { String::new() } else { format!(" ({original_kind_label})") };
            if matches!(sheet.status, ResultStatus::ImportedStale) {
                Some(format!(
                    "Result `{}` is a stale imported snapshot from `{source_format}`{kind_suffix}; upstream data changed after import and values were not computed by CurveBook.",
                    sheet.id
                ))
            } else {
                Some(format!("Result `{}` is an imported snapshot from `{source_format}`{kind_suffix} and was not computed by CurveBook.", sheet.id))
            }
        }
    }
}

/// Validate that `sheet` has not recorded [`ResultStatus::Failed`] before CSV export.
///
/// Failed analyses produce empty tabs and must not be silently written as header-only CSV files.
pub fn ensure_result_sheet_csv_exportable(sheet: &ResultSheet) -> Result<(), FormatError> {
    if let ResultStatus::Failed { code, message } = &sheet.status {
        return Err(FormatError::ExportRefused {
            reason: format!("cannot export failed result sheet `{}` ({}): {message}", sheet.id, code.as_str()),
        });
    }
    Ok(())
}

/// Export a single [`ResultTab`] as a wide RFC-4180 CSV/TSV table.
#[must_use]
pub fn export_result_tab_csv(tab: &ResultTab, opts: &CsvOptions) -> String {
    export_result_tab_csv_with_neutralization(tab, opts, true)
}

/// Export a single [`ResultTab`] as a wide RFC-4180 CSV/TSV table with configurable formula neutralization.
#[must_use]
pub fn export_result_tab_csv_with_neutralization(tab: &ResultTab, opts: &CsvOptions, neutralize_formulas: bool) -> String {
    let include_row_labels = !tab.row_labels.is_empty();
    let col_count = usize::from(include_row_labels).saturating_add(tab.column_headers.len());
    let mut writer = CsvStreamWriter::with_estimated_cells(tab.rows.len(), col_count, opts, neutralize_formulas);

    if opts.include_column_titles {
        writer.start_row();
        if include_row_labels {
            writer.write_field("Row", false);
        }
        for header in &tab.column_headers {
            writer.write_neutralized_field(header);
        }
    }

    for (r_idx, row) in tab.rows.iter().enumerate() {
        writer.start_row();
        if include_row_labels {
            let label = tab.row_labels.get(r_idx).map(String::as_str).unwrap_or("");
            writer.write_neutralized_field(label);
        }
        for cell in row {
            write_result_cell_display(&mut writer, cell);
        }
    }

    writer.finish()
}

/// Export a single [`ResultTab`] belonging to `sheet` as CSV/TSV, refusing failed result sheets.
pub fn try_export_result_tab_csv(sheet: &ResultSheet, tab: &ResultTab, opts: &CsvOptions) -> Result<String, FormatError> {
    try_export_result_tab_csv_with_warnings(sheet, tab, opts).map(|(csv, _)| csv)
}

/// Export a single [`ResultTab`] belonging to `sheet` as CSV/TSV, refusing failed result sheets
/// and surfacing any imported-result provenance or staleness warning.
pub fn try_export_result_tab_csv_with_warnings(
    sheet: &ResultSheet,
    tab: &ResultTab,
    opts: &CsvOptions,
) -> Result<(String, Vec<String>), FormatError> {
    try_export_result_tab_csv_with_warnings_and_neutralization(sheet, tab, opts, true)
}

/// Export a single [`ResultTab`] belonging to `sheet` as CSV/TSV with configurable formula neutralization,
/// refusing failed result sheets and surfacing any imported-result provenance or staleness warning.
pub fn try_export_result_tab_csv_with_warnings_and_neutralization(
    sheet: &ResultSheet,
    tab: &ResultTab,
    opts: &CsvOptions,
    neutralize_formulas: bool,
) -> Result<(String, Vec<String>), FormatError> {
    ensure_result_sheet_csv_exportable(sheet)?;
    let warnings = result_sheet_export_warning(sheet).into_iter().collect();
    Ok((export_result_tab_csv_with_neutralization(tab, opts, neutralize_formulas), warnings))
}

/// Export all tabs, hooked scalars, pairwise comparisons, fitted curve coordinates, and
/// assumption checklist items from a [`ResultSheet`] into a unified tidy RFC-4180 CSV dataframe.
#[must_use]
pub fn export_result_sheet_tidy_csv(sheet: &ResultSheet, opts: &CsvOptions) -> String {
    export_result_sheet_tidy_csv_with_neutralization(sheet, opts, true)
}

/// Export a [`ResultSheet`] into a unified tidy RFC-4180 CSV dataframe without spreadsheet formula-guard
/// apostrophes, intended for R/Python/analysis ingestion rather than spreadsheet opening.
#[must_use]
pub fn export_result_sheet_tidy_csv_for_analysis(sheet: &ResultSheet, opts: &CsvOptions) -> String {
    export_result_sheet_tidy_csv_with_neutralization(sheet, opts, false)
}

/// Export a [`ResultSheet`] into a unified tidy RFC-4180 CSV dataframe with configurable formula neutralization.
#[must_use]
pub fn export_result_sheet_tidy_csv_with_neutralization(sheet: &ResultSheet, opts: &CsvOptions, neutralize_formulas: bool) -> String {
    let tab_rows: usize = sheet.tabs.iter().map(|t| t.rows.iter().map(Vec::len).sum::<usize>().saturating_add(t.footnotes.len())).sum();
    let curve_rows: usize = sheet.fitted_curves.iter().map(|c| c.points.len()).sum();
    let est_rows = tab_rows
        .saturating_add(sheet.scalars.len())
        .saturating_add(sheet.pairwise_comparisons.len())
        .saturating_add(curve_rows)
        .saturating_add(sheet.eliminated_outliers.len())
        .saturating_add(sheet.checklist.len());

    let mut writer = CsvStreamWriter::with_estimated_cells(est_rows, TIDY_HEADERS.len(), opts, neutralize_formulas);
    if opts.include_column_titles {
        writer.start_row();
        for header in TIDY_HEADERS {
            writer.write_field(header, false);
        }
    }

    let res_id = neutralize_csv_formula_cow(sheet.id.as_str(), neutralize_formulas);
    let title = neutralize_csv_formula_cow(sheet.title(), neutralize_formulas);
    let provenance = tidy_provenance_value(sheet, neutralize_formulas);
    let ctx = TidyContext { res_id: &res_id, title: &title, provenance: &provenance, neutralize_formulas };

    write_tab_tidy_rows(&mut writer, &ctx, &sheet.tabs);
    write_scalar_tidy_rows(&mut writer, &ctx, &sheet.scalars);
    write_comparison_tidy_rows(&mut writer, &ctx, &sheet.pairwise_comparisons);
    write_curve_tidy_rows(&mut writer, &ctx, &sheet.fitted_curves);
    write_eliminated_outlier_tidy_rows(&mut writer, &ctx, &sheet.eliminated_outliers);
    write_checklist_tidy_rows(&mut writer, &ctx, &sheet.checklist);

    writer.finish()
}

/// Export a [`ResultSheet`] as a tidy RFC-4180 CSV dataframe, refusing failed result sheets.
pub fn try_export_result_sheet_tidy_csv(sheet: &ResultSheet, opts: &CsvOptions) -> Result<String, FormatError> {
    try_export_result_sheet_tidy_csv_with_warnings(sheet, opts).map(|(csv, _)| csv)
}

/// Export a [`ResultSheet`] as a tidy RFC-4180 CSV dataframe, refusing failed result sheets
/// and surfacing any imported-result provenance or staleness warning.
pub fn try_export_result_sheet_tidy_csv_with_warnings(sheet: &ResultSheet, opts: &CsvOptions) -> Result<(String, Vec<String>), FormatError> {
    try_export_result_sheet_tidy_csv_with_warnings_and_neutralization(sheet, opts, true)
}

/// Export a [`ResultSheet`] as a tidy RFC-4180 CSV dataframe with configurable formula neutralization,
/// refusing failed result sheets and surfacing any imported-result provenance or staleness warning.
pub fn try_export_result_sheet_tidy_csv_with_warnings_and_neutralization(
    sheet: &ResultSheet,
    opts: &CsvOptions,
    neutralize_formulas: bool,
) -> Result<(String, Vec<String>), FormatError> {
    ensure_result_sheet_csv_exportable(sheet)?;
    let warnings = result_sheet_export_warning(sheet).into_iter().collect();
    Ok((export_result_sheet_tidy_csv_with_neutralization(sheet, opts, neutralize_formulas), warnings))
}

/// Export a [`ResultSheet`] to structured JSON (`serde_json`), validating that no non-finite
/// floats are silently lost.
pub fn export_result_sheet_json(sheet: &ResultSheet, pretty: bool) -> Result<String, FormatError> {
    validate_result_floats(sheet)?;
    let payload = ResultSheetExportJson {
        id: &sheet.id,
        title: sheet.title(),
        status: &sheet.status,
        provenance: &sheet.provenance,
        analysis: &sheet.analysis,
        scalars: &sheet.scalars,
        tabs: &sheet.tabs,
        pairwise_comparisons: &sheet.pairwise_comparisons,
        fitted_curves: &sheet.fitted_curves,
        eliminated_outliers: &sheet.eliminated_outliers,
        fit_precision_classes: &sheet.fit_precision_classes,
        analyzable_data: sheet.analyzable_data.as_ref(),
        checklist: &sheet.checklist,
        cell_details: &sheet.cell_details,
        observation_accounting: sheet.observation_accounting(),
    };
    let json = if pretty { serde_json::to_string_pretty(&payload)? } else { serde_json::to_string(&payload)? };
    Ok(json)
}

const TIDY_HEADERS: [&str; 22] = [
    "result_id",
    "analysis_title",
    "record_type",
    "tab_id",
    "tab_title",
    "tab_kind",
    "row_label",
    "col_header",
    "value_text",
    "numeric_value",
    "prefix",
    "units",
    "raw_p_or_q",
    "stars",
    "ci_lower",
    "ci_upper",
    "significant",
    "status",
    "diagnostic_metric",
    "pred_lower",
    "pred_upper",
    "provenance",
];

struct TidyContext<'a> {
    res_id: &'a str,
    title: &'a str,
    provenance: &'a str,
    neutralize_formulas: bool,
}

fn tidy_provenance_value(sheet: &ResultSheet, neutralize_formulas: bool) -> Cow<'static, str> {
    match (&sheet.provenance, &sheet.status) {
        (ResultProvenance::Computed, _) => Cow::Borrowed("computed"),
        (ResultProvenance::Imported { source_format, .. }, ResultStatus::ImportedStale) => {
            let raw = format!("imported_stale:{source_format}");
            Cow::Owned(neutralize_csv_formula_cow(&raw, neutralize_formulas).into_owned())
        }
        (ResultProvenance::Imported { source_format, .. }, _) => {
            let raw = format!("imported:{source_format}");
            Cow::Owned(neutralize_csv_formula_cow(&raw, neutralize_formulas).into_owned())
        }
    }
}

fn write_tab_tidy_rows(writer: &mut CsvStreamWriter<'_>, ctx: &TidyContext<'_>, tabs: &[ResultTab]) {
    for tab in tabs {
        let kind_str = format!("{:?}", tab.kind);
        let safe_tab_id = neutralize_csv_formula_cow(&tab.id, ctx.neutralize_formulas);
        let safe_tab_title = neutralize_csv_formula_cow(&tab.title, ctx.neutralize_formulas);
        for (r_idx, row) in tab.rows.iter().enumerate() {
            for (c_idx, cell) in row.iter().enumerate() {
                writer.start_row();
                writer.write_field(ctx.res_id, false);
                writer.write_field(ctx.title, false);
                writer.write_field("tab_cell", false);
                writer.write_field(&safe_tab_id, false);
                writer.write_field(&safe_tab_title, false);
                writer.write_field(&kind_str, false);
                match tab.row_labels.get(r_idx) {
                    Some(label) => writer.write_neutralized_field(label),
                    None => writer.write_fmt_field(format_args!("row_{r_idx}"), false),
                }
                match tab.column_headers.get(c_idx) {
                    Some(header) => writer.write_neutralized_field(header),
                    None => writer.write_fmt_field(format_args!("col_{c_idx}"), false),
                }
                write_cell_columns(writer, cell);
                writer.write_empty_cells(5);
                writer.write_field(ctx.provenance, false);
            }
        }
        for (f_idx, footnote) in tab.footnotes.iter().enumerate() {
            writer.start_row();
            writer.write_field(ctx.res_id, false);
            writer.write_field(ctx.title, false);
            writer.write_field("tab_footnote", false);
            writer.write_field(&safe_tab_id, false);
            writer.write_field(&safe_tab_title, false);
            writer.write_field(&kind_str, false);
            writer.write_fmt_field(format_args!("footnote_{f_idx}"), false);
            writer.write_field("footnote", false);
            writer.write_neutralized_field(footnote);
            writer.write_empty_cells(12);
            writer.write_field(ctx.provenance, false);
        }
    }
}

fn write_cell_columns(writer: &mut CsvStreamWriter<'_>, cell: &ResultCell) {
    match cell {
        ResultCell::Empty => writer.write_empty_cells(8),
        ResultCell::Number { value, prefix, units } => {
            write_result_cell_display(writer, cell);
            writer.write_float_opt_field(Some(*value));
            match prefix.as_deref() {
                Some(p) => writer.write_neutralized_field(p),
                None => writer.write_empty_cell(),
            }
            match units.as_deref() {
                Some(u) => writer.write_neutralized_field(u),
                None => writer.write_empty_cell(),
            }
            writer.write_empty_cells(4);
        }
        ResultCell::Integer(n) => {
            writer.write_fmt_field(format_args!("{n}"), false);
            writer.write_fmt_field(format_args!("{n}"), false);
            writer.write_empty_cells(6);
        }
        ResultCell::ConfidenceInterval { lower, upper } => {
            write_result_cell_display(writer, cell);
            writer.write_empty_cells(5);
            write_ci_bound_field(writer, *lower);
            write_ci_bound_field(writer, *upper);
        }
        ResultCell::PValue { raw, stars, .. } => {
            write_result_cell_display(writer, cell);
            writer.write_float_opt_field(Some(*raw));
            writer.write_empty_cells(2);
            writer.write_float_opt_field(Some(*raw));
            writer.write_neutralized_field(stars);
            writer.write_empty_cells(2);
        }
        ResultCell::Text(s) => {
            writer.write_neutralized_field(s);
            writer.write_empty_cells(7);
        }
        ResultCell::Boolean(b) => {
            writer.write_field(if *b { "true" } else { "false" }, false);
            writer.write_empty_cells(7);
        }
    }
}

fn write_scalar_tidy_rows(writer: &mut CsvStreamWriter<'_>, ctx: &TidyContext<'_>, scalars: &[ResultScalarEntry]) {
    for entry in scalars {
        writer.start_row();
        writer.write_field(ctx.res_id, false);
        writer.write_field(ctx.title, false);
        writer.write_field("scalar", false);
        writer.write_empty_cells(3);
        writer.write_neutralized_field(&entry.key);
        match entry.data_set_index {
            Some(i) => writer.write_fmt_field(format_args!("data_set_{i}"), false),
            None => writer.write_field("global", false),
        }
        writer.write_float_opt_field(Some(entry.value));
        writer.write_float_opt_field(Some(entry.value));
        writer.write_empty_cell();
        match entry.units.as_deref() {
            Some(u) => writer.write_neutralized_field(u),
            None => writer.write_empty_cell(),
        }
        writer.write_empty_cells(9);
        writer.write_field(ctx.provenance, false);
    }
}

fn write_comparison_tidy_rows(writer: &mut CsvStreamWriter<'_>, ctx: &TidyContext<'_>, comparisons: &[PairwiseComparisonRecord]) {
    for cmp in comparisons {
        let metric_kind = if cmp.is_fdr_q { "FDR q" } else { "FWER p" };
        writer.start_row();
        writer.write_field(ctx.res_id, false);
        writer.write_field(ctx.title, false);
        writer.write_field("pairwise_comparison", false);
        writer.write_empty_cells(2);
        writer.write_field("MultipleComparisons", false);
        writer.write_fmt_field(format_args!("{} vs {}", cmp.label_a, cmp.label_b), true);
        writer.write_field(metric_kind, false);
        writer.write_float_opt_field(cmp.estimate_diff);
        writer.write_float_opt_field(cmp.estimate_diff);
        writer.write_empty_cells(2);
        writer.write_float_opt_field(Some(cmp.raw_p_or_q));
        writer.write_empty_cells(3);
        writer.write_field(if cmp.significant { "true" } else { "false" }, false);
        writer.write_empty_cells(4);
        writer.write_field(ctx.provenance, false);
    }
}

fn write_curve_tidy_rows(writer: &mut CsvStreamWriter<'_>, ctx: &TidyContext<'_>, curves: &[FittedCurveOverlay]) {
    for curve in curves {
        let diag = match (curve.converged, curve.ambiguous) {
            (true, true) => "converged=true,ambiguous=true",
            (true, false) => "converged=true,ambiguous=false",
            (false, true) => "converged=false,ambiguous=true",
            (false, false) => "converged=false,ambiguous=false",
        };
        let safe_eq_id = neutralize_csv_formula_cow(&curve.equation_id, ctx.neutralize_formulas);
        let ds_label = format!("data_set_{}", curve.data_set_index);
        for pt in &curve.points {
            writer.start_row();
            writer.write_field(ctx.res_id, false);
            writer.write_field(ctx.title, false);
            writer.write_field("curve_point", false);
            writer.write_field(&safe_eq_id, false);
            writer.write_field(&ds_label, false);
            writer.write_field("CurveCoordinates", false);
            writer.write_float_opt_field(Some(pt.x));
            writer.write_field("y", false);
            writer.write_float_opt_field(Some(pt.y));
            writer.write_float_opt_field(Some(pt.y));
            writer.write_empty_cells(4);
            writer.write_float_opt_field(pt.ci_lower);
            writer.write_float_opt_field(pt.ci_upper);
            writer.write_empty_cells(2);
            writer.write_field(diag, false);
            writer.write_float_opt_field(pt.pred_lower);
            writer.write_float_opt_field(pt.pred_upper);
            writer.write_field(ctx.provenance, false);
        }
    }
}

fn write_eliminated_outlier_tidy_rows(writer: &mut CsvStreamWriter<'_>, ctx: &TidyContext<'_>, outliers: &[SourceCellId]) {
    for outlier in outliers {
        writer.start_row();
        writer.write_field(ctx.res_id, false);
        writer.write_field(ctx.title, false);
        writer.write_field("eliminated_outlier", false);
        writer.write_neutralized_field(outlier.sheet_id.as_str());
        writer.write_fmt_field(format_args!("data_set_{}", outlier.col), false);
        writer.write_field("EliminatedOutliers", false);
        writer.write_fmt_field(format_args!("row_{}", outlier.row), false);
        writer.write_fmt_field(format_args!("col_{}_sub_{}", outlier.col, outlier.subcol), false);
        writer.write_fmt_field(
            format_args!("sheet={},row={},col={},subcol={}", outlier.sheet_id.as_str(), outlier.row, outlier.col, outlier.subcol),
            true,
        );
        writer.write_empty_cells(12);
        writer.write_field(ctx.provenance, false);
    }
}

fn write_checklist_tidy_rows(writer: &mut CsvStreamWriter<'_>, ctx: &TidyContext<'_>, checklist: &[ChecklistItem]) {
    for item in checklist {
        writer.start_row();
        writer.write_field(ctx.res_id, false);
        writer.write_field(ctx.title, false);
        writer.write_field("checklist", false);
        writer.write_empty_cells(2);
        writer.write_field("Diagnostics", false);
        writer.write_neutralized_field(&item.assumption);
        writer.write_field("explanation", false);
        writer.write_neutralized_field(&item.explanation);
        writer.write_empty_cells(8);
        writer.write_fmt_field(format_args!("{:?}", item.status), false);
        match item.diagnostic_metric.as_deref() {
            Some(m) => writer.write_neutralized_field(m),
            None => writer.write_empty_cell(),
        }
        writer.write_empty_cells(2);
        writer.write_field(ctx.provenance, false);
    }
}

fn write_result_cell_display(writer: &mut CsvStreamWriter<'_>, cell: &ResultCell) {
    match cell {
        ResultCell::Empty => writer.write_empty_cell(),
        ResultCell::Number { value, prefix, units } => {
            let has_prefix = prefix.as_deref().is_some_and(|p| !p.is_empty());
            let has_units = units.as_deref().is_some_and(|u| !u.is_empty());
            if !has_prefix && !has_units {
                writer.write_float_opt_field(Some(*value));
                return;
            }
            writer.write_with_scratch(true, |buf, opts| {
                if let Some(p) = prefix {
                    buf.push_str(p);
                }
                push_localized_finite_float(buf, *value, opts.decimal_separator);
                if let Some(u) = units
                    && !u.is_empty()
                {
                    buf.push(' ');
                    buf.push_str(u);
                }
            });
        }
        ResultCell::Integer(n) => writer.write_fmt_field(format_args!("{n}"), false),
        ResultCell::ConfidenceInterval { lower, upper } => {
            writer.write_with_scratch(false, |buf, opts| {
                buf.push('[');
                push_ci_bound(buf, *lower, opts.decimal_separator);
                buf.push_str(", ");
                push_ci_bound(buf, *upper, opts.decimal_separator);
                buf.push(']');
            });
        }
        ResultCell::PValue { formatted, stars, .. } => {
            writer.write_with_scratch(true, |buf, opts| {
                if opts.decimal_separator == ',' {
                    for ch in formatted.chars() {
                        buf.push(if ch == '.' { ',' } else { ch });
                    }
                } else {
                    buf.push_str(formatted);
                }
                if !stars.is_empty() {
                    buf.push_str(" (");
                    buf.push_str(stars);
                    buf.push(')');
                }
            });
        }
        ResultCell::Text(s) => writer.write_neutralized_field(s),
        ResultCell::Boolean(b) => writer.write_field(if *b { "true" } else { "false" }, false),
    }
}

fn write_ci_bound_field(writer: &mut CsvStreamWriter<'_>, bound: CiBound) {
    match bound {
        CiBound::Finite(v) => writer.write_float_opt_field(Some(v)),
        CiBound::Open => writer.write_field("Open", false),
        CiBound::Unavailable => writer.write_field("Unavailable", false),
    }
}

fn push_ci_bound(buf: &mut String, bound: CiBound, decimal_separator: char) {
    match bound {
        CiBound::Finite(v) => push_localized_finite_float(buf, v, decimal_separator),
        CiBound::Open => buf.push_str("Open"),
        CiBound::Unavailable => buf.push_str("Unavailable"),
    }
}

fn validate_result_floats(sheet: &ResultSheet) -> Result<(), FormatError> {
    if let Some(field) = sheet.analysis.first_non_finite_float() {
        return Err(FormatError::NonFiniteFloat { location: format!("{}.{field}", sheet.id) });
    }
    for (idx, s) in sheet.scalars.iter().enumerate() {
        if !s.value.is_finite() {
            return Err(FormatError::NonFiniteFloat { location: format!("{}.scalars[{idx}]", sheet.id) });
        }
    }
    for tab in &sheet.tabs {
        for (r, row) in tab.rows.iter().enumerate() {
            for (c, cell) in row.iter().enumerate() {
                validate_result_cell_float(cell, &tab.id, r, c)?;
            }
        }
    }
    for (idx, cmp) in sheet.pairwise_comparisons.iter().enumerate() {
        if !cmp.raw_p_or_q.is_finite() || cmp.estimate_diff.is_some_and(|v| !v.is_finite()) {
            return Err(FormatError::NonFiniteFloat { location: format!("{}.pairwise_comparisons[{idx}]", sheet.id) });
        }
    }
    for (c_idx, curve) in sheet.fitted_curves.iter().enumerate() {
        for (p_idx, pt) in curve.points.iter().enumerate() {
            if !pt.x.is_finite()
                || !pt.y.is_finite()
                || pt.ci_lower.is_some_and(|v| !v.is_finite())
                || pt.ci_upper.is_some_and(|v| !v.is_finite())
                || pt.pred_lower.is_some_and(|v| !v.is_finite())
                || pt.pred_upper.is_some_and(|v| !v.is_finite())
            {
                return Err(FormatError::NonFiniteFloat { location: format!("{}.fitted_curves[{c_idx}].points[{p_idx}]", sheet.id) });
            }
        }
    }
    for (idx, detail) in sheet.cell_details.iter().enumerate() {
        if detail.raw_value.is_some_and(|v| !v.is_finite()) {
            return Err(FormatError::NonFiniteFloat { location: format!("{}.cell_details[{idx}].raw_value", sheet.id) });
        }
    }
    if let Some(ds) = sheet.analyzable_data.as_ref() {
        validate_data_sheet_floats(ds)?;
    }
    Ok(())
}

fn validate_result_cell_float(cell: &ResultCell, tab_id: &str, r: usize, c: usize) -> Result<(), FormatError> {
    match cell {
        ResultCell::Number { value, .. } if !value.is_finite() => Err(FormatError::NonFiniteFloat { location: format!("tab[{tab_id}][{r}][{c}]") }),
        ResultCell::ConfidenceInterval { lower: CiBound::Finite(v), .. } | ResultCell::ConfidenceInterval { upper: CiBound::Finite(v), .. }
            if !v.is_finite() =>
        {
            Err(FormatError::NonFiniteFloat { location: format!("tab[{tab_id}][{r}][{c}]") })
        }
        ResultCell::PValue { raw, .. } if !raw.is_finite() => Err(FormatError::NonFiniteFloat { location: format!("tab[{tab_id}][{r}][{c}]") }),
        _ => Ok(()),
    }
}
