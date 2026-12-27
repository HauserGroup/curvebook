//! XY X-column subcolumn conversion and elapsed-time formatting helpers for `.prism` export
//! (`CB-1761`, `CB-1762`).

use curvebook_doc::{Cell, CellValue, SubcolumnMode, XyTable};

use crate::schema::elapsed_unit_seconds_factor;

pub(super) enum ExportedXyXRow {
    Single(Cell),
    MeanSd(Cell, Cell),
}

pub(super) fn xy_x_export_width(mode: SubcolumnMode) -> (&'static str, usize) {
    match mode {
        SubcolumnMode::Single | SubcolumnMode::MeanSem | SubcolumnMode::MeanLowHigh | SubcolumnMode::UpperLowerLimits | SubcolumnMode::MedianIqr => {
            ("y_single", 1)
        }
        SubcolumnMode::RawReplicates(n) if n <= 1 => ("y_single", 1),
        SubcolumnMode::RawReplicates(_) | SubcolumnMode::MeanSd | SubcolumnMode::MeanSdN | SubcolumnMode::MeanSemN | SubcolumnMode::MeanCvN => {
            ("y_errorBar", 2)
        }
    }
}

pub(super) fn convert_xy_x_row(mode: SubcolumnMode, row: &[Cell]) -> ExportedXyXRow {
    let cell_at = |i: usize| row.get(i).cloned().unwrap_or_else(Cell::empty);
    match mode {
        SubcolumnMode::Single | SubcolumnMode::MeanSem | SubcolumnMode::MeanLowHigh | SubcolumnMode::UpperLowerLimits | SubcolumnMode::MedianIqr => {
            ExportedXyXRow::Single(cell_at(0))
        }
        SubcolumnMode::RawReplicates(n) if n <= 1 => ExportedXyXRow::Single(cell_at(0)),
        SubcolumnMode::MeanSd | SubcolumnMode::MeanSdN => ExportedXyXRow::MeanSd(cell_at(0), cell_at(1)),
        SubcolumnMode::RawReplicates(_) => {
            let active: Vec<f64> = row.iter().filter(|c| !c.excluded).filter_map(|c| c.value.finite_f64()).collect();
            let (vals, all_excl) = if !active.is_empty() {
                (active, false)
            } else {
                let excl: Vec<f64> = row.iter().filter(|c| c.excluded).filter_map(|c| c.value.finite_f64()).collect();
                (excl, true)
            };
            if vals.is_empty() {
                return ExportedXyXRow::MeanSd(cell_at(0), Cell::empty());
            }
            // Welford's one-pass mean and sample SD (Welford 1962; Knuth TAOCP Vol. 2).
            let mut mean = 0.0_f64;
            let mut m2 = 0.0_f64;
            for (idx, &x) in vals.iter().enumerate() {
                let k = (idx + 1) as f64;
                let delta = x - mean;
                mean += delta / k;
                let delta2 = x - mean;
                m2 += delta * delta2;
            }
            let mean_cell = if mean.is_finite() { Cell { value: CellValue::Number(mean), excluded: all_excl } } else { Cell::empty() };
            let sd_cell = if vals.len() >= 2 && mean.is_finite() {
                let sd = (m2 / ((vals.len() - 1) as f64)).max(0.0).sqrt();
                if sd.is_finite() { Cell { value: CellValue::Number(sd), excluded: all_excl } } else { Cell::empty() }
            } else {
                Cell::empty()
            };
            ExportedXyXRow::MeanSd(mean_cell, sd_cell)
        }
        SubcolumnMode::MeanSemN => {
            let mean_c = cell_at(0);
            let sd_c = match (row.get(1).and_then(|c| c.value.finite_f64()), row.get(2).and_then(|c| c.value.finite_f64())) {
                (Some(sem), Some(n)) if n > 0.0 => {
                    let sd = sem * n.sqrt();
                    let excl = row.get(1).is_some_and(|c| c.excluded) || row.get(2).is_some_and(|c| c.excluded);
                    if sd.is_finite() { Cell { value: CellValue::Number(sd), excluded: excl } } else { Cell::empty() }
                }
                _ => Cell::empty(),
            };
            ExportedXyXRow::MeanSd(mean_c, sd_c)
        }
        SubcolumnMode::MeanCvN => {
            let mean_c = cell_at(0);
            let sd_c = match (row.first().and_then(|c| c.value.finite_f64()), row.get(1).and_then(|c| c.value.finite_f64())) {
                (Some(m), Some(cv)) => {
                    let sd = compute_cv_sd(m, cv);
                    let excl = row.get(1).is_some_and(|c| c.excluded);
                    if sd.is_finite() { Cell { value: CellValue::Number(sd), excluded: excl } } else { Cell::empty() }
                }
                _ => Cell::empty(),
            };
            ExportedXyXRow::MeanSd(mean_c, sd_c)
        }
    }
}

/// X values that [`convert_xy_x_row`] could not carry into the exported mean and SD.
#[derive(Debug, Default)]
pub(super) struct XConversionLosses {
    unconverted_errors: usize,
    text_replicates: usize,
}

impl XConversionLosses {
    pub(super) fn record(&mut self, mode: SubcolumnMode, row: &[Cell], exported: &ExportedXyXRow) {
        let ExportedXyXRow::MeanSd(mean, sd) = exported else { return };
        if matches!(mode, SubcolumnMode::RawReplicates(_)) {
            let texts = row.iter().filter(|c| matches!(c.value, CellValue::Text(_))).count();
            let kept = usize::from(matches!(mean.value, CellValue::Text(_)));
            self.text_replicates = self.text_replicates.saturating_add(texts.saturating_sub(kept));
        } else if sd.is_empty() && row.get(1).is_some_and(|c| !c.is_empty()) {
            self.unconverted_errors = self.unconverted_errors.saturating_add(1);
        }
    }

    pub(super) fn messages(&self, sheet_id: &str) -> impl Iterator<Item = String> {
        let errors = (self.unconverted_errors > 0).then(|| {
            format!(
                "{} X error value(s) on `{sheet_id}` could not be converted to an SD because the mean, error or N is missing or not a number; they were left empty",
                self.unconverted_errors
            )
        });
        let replicates = (self.text_replicates > 0)
            .then(|| format!("{} X replicate(s) with text on `{sheet_id}` were left out of the exported mean and SD", self.text_replicates));
        errors.into_iter().chain(replicates)
    }
}

/// Compute `SD = (|Mean| / 100) * CV` so `Mean = 1e308, CV = 100` does not overflow (`CB-517`).
pub(super) fn compute_cv_sd(mean: f64, cv: f64) -> f64 {
    (mean.abs() / 100.0) * cv
}

pub(super) fn normalize_datetime_unit(unit_label: &str) -> Option<&'static str> {
    match unit_label.trim().to_ascii_lowercase().as_str() {
        "ms" | "msec" | "millisecond" | "milliseconds" => Some("Milliseconds"),
        "s" | "sec" | "secs" | "second" | "seconds" => Some("Seconds"),
        "m" | "min" | "mins" | "minute" | "minutes" => Some("Minutes"),
        "h" | "hr" | "hrs" | "hour" | "hours" => Some("Hours"),
        "d" | "day" | "days" => Some("Days"),
        "wk" | "wks" | "week" | "weeks" => Some("Weeks"),
        _ => None,
    }
}

/// Whether *X* holds only text, as calendar dates do; elapsed times are numbers.
pub(super) fn x_is_date_text(xy: &XyTable) -> bool {
    let mut filled = xy.x_cells.iter().filter_map(|r| r.first()).filter(|c| !c.is_empty()).peekable();
    filled.peek().is_some() && filled.all(|c| matches!(c.value, CellValue::Text(_)))
}

pub(super) fn requires_numeric_elapsed_x(xy: &XyTable, unit_label: &str) -> bool {
    // Dates do not depend on the unit label, so an unknown one must not turn them into plain numbers.
    if x_is_date_text(xy) {
        return false;
    }
    let Some(secs_per_unit) = elapsed_unit_seconds_factor(unit_label) else {
        return true;
    };
    if normalize_datetime_unit(unit_label).is_none() {
        return true;
    }
    let milliseconds_per_unit = secs_per_unit * 1_000.0;
    xy.x_cells
        .iter()
        .filter_map(|row| row.first().and_then(|cell| cell.value.finite_f64()))
        .any(|v| elapsed_milliseconds(v, milliseconds_per_unit).is_none())
}

pub(super) fn elapsed_milliseconds(value: f64, milliseconds_per_unit: f64) -> Option<u64> {
    let abs_ms = value.abs() * milliseconds_per_unit;
    let rounded = abs_ms.round();
    if !abs_ms.is_finite() || rounded >= u64::MAX as f64 || (abs_ms - rounded).abs() > abs_ms * (2.0 * f64::EPSILON) {
        return None;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Some(rounded as u64)
}

pub(super) fn format_elapsed_hms(total_ms: u64, negative: bool) -> String {
    let sign = if negative && total_ms != 0 { "-" } else { "" };
    let total_whole_secs = total_ms / 1_000;
    let ms = total_ms % 1_000;
    let hours = total_whole_secs / 3_600;
    let mins = (total_whole_secs % 3_600) / 60;
    let secs = total_whole_secs % 60;
    if ms == 0 {
        format!("{sign}{hours}:{mins:02}:{secs:02}")
    } else {
        let frac_buf = format!("{ms:03}");
        let frac = frac_buf.trim_end_matches('0');
        format!("{sign}{hours}:{mins:02}:{secs:02}.{frac}")
    }
}
