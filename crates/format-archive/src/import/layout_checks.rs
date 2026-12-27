//! Warnings for external `.prism` tables whose columns do not fit their declared format, and for
//! X values that the imported table cannot hold.

use curvebook_doc::{Cell, CellValue, SurvivalTable, TableArchetype, TableKind, XColumnMode};
use curvebook_format_core::error::{ImportWarning, ImportWarningKind};

use super::external::{ExternalBuildInput, OffsetSubcolMapping};
use crate::schema::{ExternalDataSetJson, ExternalDataSheetJson, resolve_sheet_title};

/// The table's title and ID, as warnings name it.
pub(super) fn table_label(sheet_meta: &ExternalDataSheetJson, sheet_uid: &str) -> String {
    match resolve_sheet_title(None, sheet_meta.title.as_deref(), sheet_meta.title_plain.as_deref()) {
        Some(title) => format!("`{}` (`{sheet_uid}`)", title.trim()),
        None => format!("`{sheet_uid}`"),
    }
}

/// Name up to five data sets by title, or by position when they have none.
fn list_data_sets(sets: &[(usize, &ExternalDataSetJson)]) -> String {
    const MAX_NAMED: usize = 5;
    let named: Vec<String> = sets
        .iter()
        .take(MAX_NAMED)
        .map(|(idx, ds)| match ds.title_markup.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
            Some(title) => format!("`{title}`"),
            None => format!("number {}", idx + 1),
        })
        .collect();
    let more = sets.len().saturating_sub(MAX_NAMED);
    let rest = if more > 0 { format!(" and {more} more") } else { String::new() };
    format!("{}{rest}", named.join(", "))
}

/// Report data sets that declare another number of CSV columns than the table's data format uses.
///
/// Each data set is read only from its own columns, so missing ones stay blank and extra ones are left out.
pub(super) fn warn_replicate_count_mismatch(inp: &ExternalBuildInput<'_>, warnings: &mut Vec<ImportWarning>) {
    let data_format = inp.sheet_meta.table.data_format.as_deref().map_or("y_single", str::trim);
    let expected = if inp.plan.kind == TableKind::MultipleVariables { 1 } else { inp.plan.csv_stride };
    // Plus/minus data sets hold one shared error or separate plus and minus errors.
    let most = if matches!(inp.plan.offset_mapping, OffsetSubcolMapping::PlusMinusPerDataset) { 3 } else { expected };
    // Replicate tables pad data sets that hold fewer replicates.
    let pads_replicates = data_format.to_ascii_lowercase().ends_with("replicates");
    let table = table_label(inp.sheet_meta, inp.sheet_uid);
    let matching = |wrong: &dyn Fn(usize) -> bool| -> Vec<(usize, &ExternalDataSetJson)> {
        inp.y_sets.iter().enumerate().filter(|(_, ds)| !ds.replicates.is_empty() && wrong(ds.replicates.len())).collect()
    };
    let fewer = matching(&|n| !pads_replicates && n < expected);
    let more = matching(&|n| n > most);
    for (sets, comparison, outcome) in [(fewer, "fewer", "the missing values are blank"), (more, "more", "the extra columns were left out")] {
        if !sets.is_empty() {
            warnings.push(ImportWarning::new(
                ImportWarningKind::CoercedValue,
                inp.sheet_uid,
                format!(
                    "{} data set(s) on {table} declare {comparison} columns than `{data_format}` uses; {outcome}: {}",
                    sets.len(),
                    list_data_sets(&sets)
                ),
            ));
        }
    }
}

/// Report X values that were left out, kept as text, or may be dates read as numbers.
pub(super) fn warn_x_values(inp: &ExternalBuildInput<'_>, archetype: &TableArchetype, warnings: &mut Vec<ImportWarning>) {
    let table = table_label(inp.sheet_meta, inp.sheet_uid);
    let mut warn = |message: String| warnings.push(ImportWarning::new(ImportWarningKind::CoercedValue, inp.sheet_uid, message));
    match archetype {
        TableArchetype::Xy(xy) => {
            if let Some((count, example)) = dotted_date_numbers(inp, xy.x_cells.iter().map(|row| row.first())) {
                warn(dotted_date_message(&table, count, example));
            }
        }
        TableArchetype::Survival(surv) => {
            warn_survival_times(inp, surv, &table, &mut warn);
        }
        _ => {
            let filled = count_filled(inp, 0..inp.x_csv_cols);
            if filled > 0 {
                warn(format!("left out {filled} X value(s) on {table}: {:?} tables have no X column", inp.plan.kind));
            } else if matches!(inp.x_mode, XColumnMode::GeneratedSequence { .. }) {
                warn(format!("left out the generated X series on {table}: {:?} tables have no X column", inp.plan.kind));
            }
        }
    }
}

fn warn_survival_times(inp: &ExternalBuildInput<'_>, surv: &SurvivalTable, table: &str, warn: &mut impl FnMut(String)) {
    let text_times = surv.times.iter().filter(|c| matches!(c.value, CellValue::Text(_))).count();
    if text_times > 0 {
        warn(format!("kept {text_times} time value(s) on survival table {table} as text; survival analysis needs elapsed times as numbers"));
    }
    let second = count_filled(inp, 1..inp.x_csv_cols);
    if second > 0 {
        warn(if matches!(inp.x_mode, XColumnMode::DateOrElapsedTime { .. }) {
            format!(
                "left out {second} end date(s) on survival table {table}; the time column holds the start dates, so enter the elapsed time from start to end instead"
            )
        } else {
            format!("left out {second} X error value(s) on survival table {table}")
        });
    }
    if let Some((count, example)) = dotted_date_numbers(inp, surv.times.iter().map(Some)) {
        warn(dotted_date_message(table, count, example));
    }
}

fn dotted_date_message(table: &str, count: usize, example: &str) -> String {
    format!(
        "read {count} date value(s) such as `{example}` in the X column on {table} as numbers; if they are day.month dates, enter them again as text"
    )
}

/// Count entries such as `9.10` in a date column that became numbers, with the first one as an example.
fn dotted_date_numbers<'a, 'c>(inp: &ExternalBuildInput<'a>, cells: impl Iterator<Item = Option<&'c Cell>>) -> Option<(usize, &'a str)> {
    let format = inp.sheet_meta.table.x_data_set_format.as_deref().or_else(|| inp.x_set.and_then(|s| s.format.as_deref()))?.trim();
    if !format.eq_ignore_ascii_case("date") && !format.eq_ignore_ascii_case("date_se") {
        return None;
    }
    let col = x_start(inp);
    let mut dotted = inp.records.iter().zip(cells).filter_map(|(rec, cell)| {
        let raw = rec.get(col)?.trim();
        (raw.contains('.') && matches!(cell?.value, CellValue::Number(_))).then_some(raw)
    });
    let example = dotted.next()?;
    Some((1 + dotted.count(), example))
}

fn x_start(inp: &ExternalBuildInput<'_>) -> usize {
    usize::from(inp.sheet_meta.table.row_titles_data_set.is_some())
}

/// Count filled CSV fields in the given X columns, counted from the first X column.
fn count_filled(inp: &ExternalBuildInput<'_>, x_cols: std::ops::Range<usize>) -> usize {
    let start = x_start(inp);
    x_cols.map(|c| inp.records.iter().filter(|rec| rec.get(start + c).is_some_and(|raw| !raw.trim().is_empty())).count()).sum()
}
