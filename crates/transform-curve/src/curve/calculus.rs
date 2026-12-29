//! Numerical differentiation, cumulative trapezoidal integration, and sheet-level curve calculus.
//!
//! References:
//! - Yeh, K. C., & Kwan, K. C. (1978). A comparison of numerical integrating algorithms by
//!   trapezoidal, Lagrange, and spline approximation. *Journal of Pharmacokinetics and
//!   Biopharmaceutics*, 6(1), 79-98. `doi:10.1007/bf01066064`.
//! - Savitzky, A., & Golay, M. J. E. (1964). Smoothing and differentiation of data by simplified
//!   least squares procedures. *Analytical Chemistry*, 36(8), 1627-1639. `doi:10.1021/ac60214a047`.

use std::sync::atomic::AtomicBool;

use curvebook_doc::error::MAX_SHEET_ID_BYTES;
use curvebook_doc::{
    AnalysisSpec, Cell, ChecklistItem, ChecklistStatus, CurveCalculusOp, CurveCalculusSpec, DataSheet, MAX_TITLE_BYTES, ResultCell,
    ResultScalarEntry, ResultSheet, ResultStatus, ResultTab, ResultTabKind, SubcolumnMode, TableArchetype, XColumnMode, XyTable,
};
use curvebook_math::{normalize_zero, sum};

use super::auc::{auc_num_cell, collapse_tied_auc_points, format_compact_f64};
use super::smooth::{SmoothMethod, smooth_xy_cancellable};
use super::{compute_xy_observation_accounting, prepare_sorted_points};
use curvebook_transform_core::TransformError;
use curvebook_transform_core::check_cancelled;
use curvebook_transform_core::{TransformContext, bounded_suffixed_str};

/// Numerical differentiation order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum DerivativeOrder {
    /// First derivative `dY / dX` via non-uniform three-point Lagrange finite differences (`Y / X` units).
    First,
    /// Second derivative `d^2Y / dX^2` (`Y / X^2` units).
    Second,
}

/// Compute numerical first (`dy/dx`) or second (`d2y/dx2`) derivative of an `(x, y)` curve.
///
/// Uses exact shifted-step 3-point Newton/Lagrange quadratic divided differences on both uniform
/// and non-uniform grids, eliminating coordinate-offset cancellation and `h^2` underflow/overflow.
pub fn differentiate_xy(points: &[(f64, f64)], order: DerivativeOrder) -> Result<Vec<(f64, f64)>, TransformError> {
    let pts = prepare_sorted_points(&points.iter().map(|&(x, y)| (x, y, None)).collect::<Vec<_>>())?;
    let n = pts.len();
    let min_pts = match order {
        DerivativeOrder::First => 2,
        DerivativeOrder::Second => 3,
    };
    if n < min_pts {
        let label = match order {
            DerivativeOrder::First => "first derivative",
            DerivativeOrder::Second => "second derivative",
        };
        return Err(TransformError::InvalidInput { message: format!("{label} requires at least {min_pts} points") });
    }
    if let &[p0, p1] = pts.as_slice() {
        let dx = p1.x - p0.x;
        if dx == 0.0 {
            return Err(TransformError::InvalidInput { message: String::from("duplicate x coordinates in differentiation") });
        }
        let slope = (p1.y - p0.y) / dx;
        if !slope.is_finite() {
            return Err(TransformError::InvalidInput { message: String::from("derivative overflowed to non-finite value") });
        }
        return Ok(vec![(p0.x, slope), (p1.x, slope)]);
    }

    let mut out = Vec::with_capacity(n);
    for (i, pt_i) in pts.iter().enumerate() {
        let (i0, i1, i2) = if i == 0 {
            (0, 1, 2)
        } else if i + 1 == n {
            (n - 3, n - 2, n - 1)
        } else {
            (i - 1, i, i + 1)
        };
        let (Some(&p0), Some(&p1), Some(&p2)) = (pts.get(i0), pts.get(i1), pts.get(i2)) else {
            return Err(TransformError::InvalidInput { message: String::from("differentiation requires at least 3 points") });
        };
        let (x0, y0) = (p0.x, p0.y);
        let (x1, y1) = (p1.x, p1.y);
        let (x2, y2) = (p2.x, p2.y);
        let h1 = x1 - x0;
        let h2 = x2 - x1;
        if h1 <= 0.0 || h2 <= 0.0 {
            return Err(TransformError::InvalidInput { message: String::from("duplicate x coordinates in differentiation") });
        }
        let s1 = (y1 - y0) / h1;
        let s2 = (y2 - y1) / h2;
        let h_max = h1.max(h2);
        let u1 = h1 / h_max;
        let u2 = h2 / h_max;
        let u_sum = u1 + u2;
        let r1 = u1 / u_sum;
        let r2 = u2 / u_sum;
        let val = match order {
            DerivativeOrder::First => {
                if i == 0 {
                    s1 - r1 * (s2 - s1)
                } else if i + 1 == n {
                    s2 + r2 * (s2 - s1)
                } else {
                    r2 * s1 + r1 * s2
                }
            }
            DerivativeOrder::Second => {
                let h_sum = h1 + h2;
                if h_sum.is_finite() { 2.0 * ((s2 - s1) / h_sum) } else { (s2 - s1) / (0.5 * h1 + 0.5 * h2) }
            }
        };
        if !val.is_finite() {
            return Err(TransformError::InvalidInput { message: String::from("derivative overflowed to non-finite value") });
        }
        out.push((pt_i.x, val));
    }
    Ok(out)
}

/// Compute the cumulative trapezoidal integral curve relative to `baseline`, starting at `(x_0, 0.0)`.
pub fn integrate_xy(points: &[(f64, f64)], baseline: f64) -> Result<Vec<(f64, f64)>, TransformError> {
    if !baseline.is_finite() {
        return Err(TransformError::InvalidSpec { message: String::from("integration baseline must be finite") });
    }
    if points.is_empty() {
        return Ok(Vec::new());
    }
    let sorted = prepare_sorted_points(&points.iter().map(|&(x, y)| (x, y, None)).collect::<Vec<_>>())?;
    let pts = collapse_tied_auc_points(&sorted)?;
    let Some(first_pt) = pts.first() else {
        return Ok(Vec::new());
    };
    let mut out = Vec::with_capacity(pts.len());
    let mut acc = sum::NeumaierSum::new();
    out.push((first_pt.x, 0.0));
    for pair in pts.windows(2) {
        let &[p0, p1] = pair else { continue };
        let dx = p1.x - p0.x;
        let y0 = p0.y - baseline;
        let y1 = p1.y - baseline;
        let avg_y = 0.5 * y0 + 0.5 * y1;
        let seg = dx * avg_y;
        if !dx.is_finite() || !avg_y.is_finite() || !seg.is_finite() {
            return Err(TransformError::InvalidInput { message: String::from("cumulative integral overflowed to non-finite value") });
        }
        acc.add(seg);
        let total = acc.total();
        if !total.is_finite() {
            return Err(TransformError::InvalidInput { message: String::from("cumulative integral overflowed to non-finite value") });
        }
        out.push((p1.x, total));
    }
    Ok(out)
}

/// Execute a first-class [`CurveCalculusSpec`] analysis against an `XY` [`DataSheet`] and return a
/// populated [`ResultSheet`] with summary diagnostics, transformed coordinates, hookable scalars,
/// and `analyzable_data`.
pub fn execute_curve_calculus(
    source: &DataSheet,
    analysis: &AnalysisSpec,
    spec: &CurveCalculusSpec,
    ctx: &TransformContext<'_>,
) -> Result<ResultSheet, TransformError> {
    execute_curve_calculus_cancellable(source, analysis, spec, ctx, None)
}

/// Execute a first-class [`CurveCalculusSpec`] analysis against an `XY` [`DataSheet`] with
/// cooperative cancellation via `cancelled`.
pub fn execute_curve_calculus_cancellable(
    source: &DataSheet,
    analysis: &AnalysisSpec,
    spec: &CurveCalculusSpec,
    ctx: &TransformContext<'_>,
    cancelled: Option<&AtomicBool>,
) -> Result<ResultSheet, TransformError> {
    check_cancelled(cancelled)?;
    let TableArchetype::Xy(xy) = &source.archetype else {
        return Err(TransformError::IncompatibleTable { operation: "Curve Calculus", kind: source.kind() });
    };
    let chosen_slice = if !ctx.selected_data_sets.is_empty() { &ctx.selected_data_sets } else { &analysis.selected_data_sets };
    let active_cols = curvebook_transform_core::resolve_selected_columns(xy.data_sets.len(), chosen_slice, &[])?;
    if active_cols.is_empty() {
        return Err(TransformError::InvalidInput { message: String::from("XY table has no datasets for Curve Calculus") });
    }

    let op = match spec.operation {
        CurveCalculusOp::FirstDerivative => CurveSheetOp::Differentiate(DerivativeOrder::First),
        CurveCalculusOp::SecondDerivative => CurveSheetOp::Differentiate(DerivativeOrder::Second),
        CurveCalculusOp::CumulativeIntegral { baseline } => CurveSheetOp::Integrate { baseline },
        CurveCalculusOp::SmoothSavitzkyGolay { window, order } => CurveSheetOp::Smooth(SmoothMethod::SavitzkyGolayGeneral { window, order }),
        CurveCalculusOp::SmoothMovingAverage { window } => CurveSheetOp::Smooth(SmoothMethod::MovingAverage { window }),
        CurveCalculusOp::SmoothLowess { span, robustness_iters } => CurveSheetOp::Smooth(SmoothMethod::Lowess { span, robustness_iters }),
    };

    let data_id = ctx.output_id.clone().unwrap_or_else(|| bounded_suffixed_str(analysis.id.as_str(), "-curve", MAX_SHEET_ID_BYTES));
    let data_title =
        ctx.output_title.clone().unwrap_or_else(|| bounded_suffixed_str(analysis.effective_title(), " (Curve Calculus)", MAX_TITLE_BYTES));
    let (derived_sheet, series_curves, skipped_series) = apply_curve_calculus_selected(xy, &active_cols, op, &data_id, &data_title, cancelled)?;

    let op_label = curve_calculus_op_label(spec.operation);
    let summary_tab = build_curve_calculus_summary_tab(xy, &active_cols, &series_curves, &skipped_series, &op_label);
    let values_tab = build_curve_calculus_values_tab(&derived_sheet, &op_label);

    let mut sheet = ResultSheet::new(analysis.clone())?;
    sheet.status = ResultStatus::UpToDate;
    sheet.tabs.push(summary_tab);
    sheet.tabs.push(values_tab);
    for (ds_idx, title, reason) in &skipped_series {
        sheet.checklist.push(ChecklistItem {
            assumption: format!("Curve calculus series availability ({title})"),
            status: ChecklistStatus::Warn,
            diagnostic_metric: Some(format!("Series #{}: Unavailable", ds_idx + 1)),
            explanation: format!("Series `{title}` was skipped and left empty: {reason}."),
            remediation: None,
        });
    }
    for (&ds_idx, curve) in active_cols.iter().zip(series_curves.iter()) {
        #[allow(clippy::cast_precision_loss)]
        sheet.scalars.push(ResultScalarEntry {
            key: String::from("PointCount"),
            data_set_index: Some(ds_idx),
            value: curve.len() as f64,
            units: None,
        });
        if let Some(min_y) = curve.iter().map(|&(_, _, y)| y).reduce(f64::min)
            && min_y.is_finite()
        {
            sheet.scalars.push(ResultScalarEntry { key: String::from("MinY"), data_set_index: Some(ds_idx), value: min_y, units: None });
        }
        if let Some(max_y) = curve.iter().map(|&(_, _, y)| y).reduce(f64::max)
            && max_y.is_finite()
        {
            sheet.scalars.push(ResultScalarEntry { key: String::from("MaxY"), data_set_index: Some(ds_idx), value: max_y, units: None });
        }
        if let Some(&(_, _, end_y)) = curve.last()
            && end_y.is_finite()
        {
            sheet.scalars.push(ResultScalarEntry { key: String::from("EndY"), data_set_index: Some(ds_idx), value: end_y, units: None });
        }
    }
    sheet.observation_accounting = Some(compute_xy_observation_accounting(xy, &active_cols, None, None, None, false));
    sheet.analyzable_data = Some(derived_sheet);
    Ok(sheet)
}

fn curve_calculus_op_label(op: CurveCalculusOp) -> String {
    match op {
        CurveCalculusOp::FirstDerivative => String::from("First derivative (dY/dX)"),
        CurveCalculusOp::SecondDerivative => String::from("Second derivative (d2Y/dX2)"),
        CurveCalculusOp::CumulativeIntegral { baseline } => format!("Cumulative integral (baseline = {})", format_compact_f64(baseline)),
        CurveCalculusOp::SmoothSavitzkyGolay { window, order } => format!("Savitzky-Golay smooth (window = {window}, order = {order})"),
        CurveCalculusOp::SmoothMovingAverage { window } => format!("Moving average smooth (window = {window})"),
        CurveCalculusOp::SmoothLowess { span, robustness_iters } => {
            format!("LOWESS smooth (span = {}, iters = {robustness_iters})", format_compact_f64(span))
        }
    }
}

fn build_curve_calculus_summary_tab(
    xy: &XyTable,
    active_cols: &[usize],
    series_curves: &[Vec<(usize, f64, f64)>],
    skipped_series: &[(usize, String, String)],
    op_label: &str,
) -> ResultTab {
    let mut row_labels = Vec::with_capacity(active_cols.len());
    let mut rows = Vec::with_capacity(active_cols.len());
    for (&ds_idx, curve) in active_cols.iter().zip(series_curves.iter()) {
        let title = xy.data_sets.get(ds_idx).map_or_else(String::new, |ds| ds.title.clone());
        row_labels.push(title);
        if let Some((_, _, reason)) = skipped_series.iter().find(|(idx, _, _)| *idx == ds_idx) {
            rows.push(vec![
                ResultCell::Text(format!("Unavailable ({reason})")),
                auc_num_cell(0.0),
                ResultCell::Empty,
                ResultCell::Empty,
                ResultCell::Empty,
                ResultCell::Empty,
                ResultCell::Empty,
            ]);
            continue;
        }
        #[allow(clippy::cast_precision_loss)]
        let n_pts = curve.len() as f64;
        let start_x = curve.first().map(|&(_, x, _)| x);
        let end_x = curve.last().map(|&(_, x, _)| x);
        let min_y = curve.iter().map(|&(_, _, y)| y).reduce(f64::min);
        let max_y = curve.iter().map(|&(_, _, y)| y).reduce(f64::max);
        let end_y = curve.last().map(|&(_, _, y)| y);
        rows.push(vec![
            ResultCell::Text(op_label.to_owned()),
            auc_num_cell(n_pts),
            start_x.map_or(ResultCell::Empty, auc_num_cell),
            end_x.map_or(ResultCell::Empty, auc_num_cell),
            min_y.map_or(ResultCell::Empty, auc_num_cell),
            max_y.map_or(ResultCell::Empty, auc_num_cell),
            end_y.map_or(ResultCell::Empty, auc_num_cell),
        ]);
    }
    let mut footnotes = vec![format!("Applied {op_label} independently to {} selected XY series.", active_cols.len())];
    if !skipped_series.is_empty() {
        let desc: Vec<String> = skipped_series.iter().map(|(_, t, r)| format!("`{t}` ({r})")).collect();
        footnotes.push(format!("Skipped unusable series: {}.", desc.join("; ")));
    }
    ResultTab {
        id: String::from("curve-calculus-summary"),
        title: String::from("Curve calculus summary"),
        kind: ResultTabKind::MainSummary,
        column_headers: vec![
            String::from("Operation"),
            String::from("N Points"),
            String::from("Start X"),
            String::from("End X"),
            String::from("Min Y"),
            String::from("Max Y"),
            String::from("End Y"),
        ],
        row_labels,
        rows,
        footnotes,
    }
}

fn build_curve_calculus_values_tab(derived_sheet: &DataSheet, op_label: &str) -> ResultTab {
    const MAX_PREVIEW_ROWS: usize = 10_000;
    let TableArchetype::Xy(xy) = &derived_sheet.archetype else {
        return ResultTab {
            id: String::from("curve-calculus-values"),
            title: String::from("Transformed curve"),
            kind: ResultTabKind::DescriptiveSummary,
            column_headers: Vec::new(),
            row_labels: Vec::new(),
            rows: Vec::new(),
            footnotes: Vec::new(),
        };
    };
    let total_rows = xy.row_count();
    let shown_rows = total_rows.min(MAX_PREVIEW_ROWS);
    let mut column_headers = Vec::with_capacity(1 + xy.data_sets.len());
    column_headers.push(if xy.x_title.trim().is_empty() { String::from("X") } else { xy.x_title.clone() });
    for ds in &xy.data_sets {
        column_headers.push(ds.title.clone());
    }
    let mut row_labels = Vec::with_capacity(shown_rows);
    let mut rows = Vec::with_capacity(shown_rows);
    for r in 0..shown_rows {
        row_labels.push(format!("{}", r + 1));
        let mut row_cells = Vec::with_capacity(column_headers.len());
        let x_cell = xy.x_summary_at(r).ok().flatten().map_or(ResultCell::Empty, auc_num_cell);
        row_cells.push(x_cell);
        for ds in &xy.data_sets {
            let y_cell = ds.cells.get(r).and_then(|sub| sub.first()).and_then(Cell::active_number).map_or(ResultCell::Empty, auc_num_cell);
            row_cells.push(y_cell);
        }
        rows.push(row_cells);
    }
    let mut footnotes = vec![format!("Curve calculus output ({op_label}).")];
    if total_rows > MAX_PREVIEW_ROWS {
        footnotes.push(format!("Preview truncated to first {MAX_PREVIEW_ROWS} of {total_rows} rows; full curve is stored in analyzable_data."));
    }
    ResultTab {
        id: String::from("curve-calculus-values"),
        title: String::from("Transformed curve"),
        kind: ResultTabKind::DescriptiveSummary,
        column_headers,
        row_labels,
        rows,
        footnotes,
    }
}

/// Curve-calculus transform wrapper producing a derived `XyTable` [`DataSheet`].
pub fn apply_curve_calculus_to_sheet(sheet: &DataSheet, op: CurveSheetOp) -> Result<DataSheet, TransformError> {
    apply_curve_calculus_to_sheet_cancellable(sheet, op, None)
}

/// Curve-calculus transform wrapper producing a derived `XyTable` [`DataSheet`] with cooperative
/// cancellation via `cancelled`.
pub fn apply_curve_calculus_to_sheet_cancellable(
    sheet: &DataSheet,
    op: CurveSheetOp,
    cancelled: Option<&AtomicBool>,
) -> Result<DataSheet, TransformError> {
    check_cancelled(cancelled)?;
    let TableArchetype::Xy(xy) = &sheet.archetype else {
        return Err(TransformError::IncompatibleTable { operation: "curve calculus", kind: sheet.kind() });
    };
    if xy.data_sets.is_empty() {
        return Err(TransformError::InvalidInput { message: String::from("XY table has no datasets") });
    }
    let all_cols: Vec<usize> = (0..xy.data_sets.len()).collect();
    let data_id = bounded_suffixed_str(sheet.id.as_str(), "-curve", MAX_SHEET_ID_BYTES);
    let data_title = bounded_suffixed_str(&sheet.title, " (Curve)", MAX_TITLE_BYTES);
    let (out, _, _) = apply_curve_calculus_selected(xy, &all_cols, op, &data_id, &data_title, cancelled)?;
    Ok(out)
}

type IndexedCurveSeries = Vec<(usize, f64, f64)>;
type SkippedSeriesRecord = (usize, String, String);

fn apply_curve_calculus_selected(
    xy: &XyTable,
    active_cols: &[usize],
    op: CurveSheetOp,
    data_id: &str,
    data_title: &str,
    cancelled: Option<&AtomicBool>,
) -> Result<(DataSheet, Vec<IndexedCurveSeries>, Vec<SkippedSeriesRecord>), TransformError> {
    let mut series_curves = Vec::with_capacity(active_cols.len());
    let mut skipped: Vec<SkippedSeriesRecord> = Vec::new();
    let mut first_err: Option<TransformError> = None;
    let mut usable_count = 0_usize;
    for &ds_idx in active_cols {
        check_cancelled(cancelled)?;
        let title = xy.data_sets.get(ds_idx).map_or_else(|| format!("Series {}", ds_idx + 1), |ds| ds.title.clone());
        match transform_dataset_curve(xy, ds_idx, op, cancelled) {
            Ok(curve) => {
                usable_count += 1;
                series_curves.push(curve);
            }
            Err(err @ (TransformError::Cancelled | TransformError::InvalidSpec { .. })) => return Err(err),
            Err(TransformError::InvalidInput { message }) => {
                let named_msg = format!("series `{title}`: {message}");
                if first_err.is_none() {
                    first_err = Some(TransformError::InvalidInput { message: named_msg });
                }
                skipped.push((ds_idx, title, message));
                series_curves.push(Vec::new());
            }
            Err(err) => return Err(err),
        }
    }
    if usable_count == 0 {
        return Err(first_err.unwrap_or_else(|| TransformError::InvalidInput { message: String::from("no usable series for curve calculus") }));
    }

    let (x_grid, row_map) = build_aligned_x_grid(&series_curves);
    let mut out_xy = XyTable::new_with_x_mode(
        XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single },
        SubcolumnMode::Single,
        active_cols.len(),
        x_grid.len(),
    )?;
    out_xy.x_title = xy.x_title.clone();
    for (out_row, &(_, x)) in x_grid.iter().enumerate() {
        out_xy.set_x_cell(out_row, Cell::number(x))?;
    }
    for (dst_idx, (&src_ds_idx, curve)) in active_cols.iter().zip(series_curves.iter()).enumerate() {
        if let (Some(src_ds), Some(dst_ds)) = (xy.data_sets.get(src_ds_idx), out_xy.data_sets.get_mut(dst_idx)) {
            dst_ds.title = src_ds.title.clone();
            for &(src_row, _, y) in curve {
                if let Some(&out_row) = row_map.get(&src_row)
                    && let Some(cell) = dst_ds.cells.get_mut(out_row).and_then(|sub| sub.first_mut())
                {
                    *cell = Cell::number(y);
                }
            }
        }
    }

    let out_sheet = DataSheet::new(data_id, data_title, TableArchetype::Xy(out_xy))?;
    out_sheet.validate()?;
    Ok((out_sheet, series_curves, skipped))
}

/// Curve-calculus operation applicable to an entire `XyTable`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CurveSheetOp {
    /// Smooth each series using [`SmoothMethod`].
    Smooth(SmoothMethod),
    /// Compute numerical [`DerivativeOrder::First`] (`dY/dX`) or [`DerivativeOrder::Second`] (`d^2Y/dX^2`).
    Differentiate(DerivativeOrder),
    /// Compute running cumulative trapezoidal integral `integral_{x_0}^x (Y(u) - baseline) du`.
    Integrate {
        /// Horizontal baseline subtracted from *Y* prior to cumulative integration.
        baseline: f64,
    },
}

fn transform_dataset_curve(
    xy: &XyTable,
    ds_idx: usize,
    op: CurveSheetOp,
    cancelled: Option<&AtomicBool>,
) -> Result<Vec<(usize, f64, f64)>, TransformError> {
    check_cancelled(cancelled)?;
    let entries = extract_xy_mean_entries(xy, ds_idx)?;
    let pairs: Vec<(f64, f64)> = entries.iter().map(|&(_, x, y)| (x, y)).collect();
    let transformed = match op {
        CurveSheetOp::Smooth(m) => smooth_xy_cancellable(&pairs, m, cancelled)?,
        CurveSheetOp::Differentiate(order) => differentiate_xy(&pairs, order)?,
        CurveSheetOp::Integrate { baseline } => {
            let collapsed = integrate_xy(&pairs, baseline)?;
            let mut out = Vec::with_capacity(entries.len());
            let mut k = 0_usize;
            for (row, x, _) in entries {
                let x_norm = normalize_zero(x);
                while k + 1 < collapsed.len() && collapsed.get(k).is_some_and(|&(cx, _)| cx < x_norm) {
                    k += 1;
                }
                let Some(&(tx, ty)) = collapsed.get(k) else {
                    return Err(TransformError::InvalidInput { message: String::from("curve calculus integral produced empty output") });
                };
                if tx != x_norm {
                    return Err(TransformError::InvalidInput { message: format!("curve calculus integral x mismatch: expected {x_norm}, got {tx}") });
                }
                out.push((row, tx, ty));
            }
            return Ok(out);
        }
    };
    if transformed.len() != entries.len() {
        return Err(TransformError::InvalidInput {
            message: format!("curve calculus point count mismatch: expected {}, got {}", entries.len(), transformed.len()),
        });
    }
    Ok(entries.into_iter().zip(transformed).map(|((row, _, _), (tx, ty))| (row, tx, ty)).collect())
}

fn build_aligned_x_grid(curves: &[Vec<(usize, f64, f64)>]) -> (Vec<(usize, f64)>, std::collections::HashMap<usize, usize>) {
    let mut all_rows: Vec<(usize, f64)> = curves.iter().flat_map(|c| c.iter().map(|&(row, x, _)| (row, x))).collect();
    all_rows.sort_by_key(|&(row, _)| row);
    all_rows.dedup_by_key(|&mut (row, _)| row);
    all_rows.sort_by(|&(r_a, x_a), &(r_b, x_b)| x_a.total_cmp(&x_b).then_with(|| r_a.cmp(&r_b)));
    let mut row_map = std::collections::HashMap::with_capacity(all_rows.len());
    for (out_row, &(src_row, _)) in all_rows.iter().enumerate() {
        row_map.insert(src_row, out_row);
    }
    (all_rows, row_map)
}

fn extract_xy_mean_entries(xy: &XyTable, ds_idx: usize) -> Result<Vec<(usize, f64, f64)>, TransformError> {
    let Some(ds) = xy.data_sets.get(ds_idx) else {
        return Ok(Vec::new());
    };
    let mut entries = Vec::new();
    for (row, subcells) in ds.cells.iter().enumerate() {
        let Some(x) = xy.x_summary_at(row)?.filter(|v| v.is_finite()) else {
            continue;
        };
        if xy.y_subcolumn_mode.supports_parametric_moments() {
            if let Some(pt) = xy.summarized_y_point(row, ds_idx)?
                && pt.mean.is_finite()
            {
                entries.push((row, x, pt.mean));
            }
        } else if xy.y_subcolumn_mode.is_pre_summarized() {
            if let Some(m) = subcells.first().and_then(Cell::active_number) {
                entries.push((row, x, m));
            }
        } else {
            let active: Vec<f64> = subcells.iter().filter_map(Cell::active_number).collect();
            if !active.is_empty()
                && let Ok(m) = sum::mean(&active)
            {
                entries.push((row, x, m));
            }
        }
    }
    // Match `prepare_sorted_points` ordering so `transformed` aligns 1:1 with `entries`.
    entries.sort_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
    Ok(entries)
}
