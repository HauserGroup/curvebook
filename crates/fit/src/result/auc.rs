//! Area-under-curve (trapezoidal data AUC and model-curve AUC) helpers and result tab.
//!
//! Reference: Press, W. H., Teukolsky, S. A., Vetterling, W. T. & Flannery, B. P. (2007).
//! *Numerical Recipes: The Art of Scientific Computing*, 3rd ed. Cambridge University Press.

use curvebook_doc::result_builder::{TabBuilder, num_cell, text_cell};
use curvebook_doc::{FittedCurveOverlay, ResultCell, ResultScalarEntry, ResultSheet, ResultTabKind};
use curvebook_math::SafeClamp;
use curvebook_math::sum::NeumaierSum;

use super::canonical_zero;
use crate::solver::NonlinearFitResult;
use curvebook_fit_models::library::ParametricModel;
use curvebook_fit_models::types::{DataPoint, DatasetSeries};

fn collapse_duplicate_x(sorted_pts: &[(f64, f64)], out: &mut Vec<(f64, f64)>) {
    out.clear();
    let mut iter = sorted_pts.iter().copied().peekable();
    while let Some((x, first_y)) = iter.next() {
        let mut sum_y = NeumaierSum::new();
        sum_y.add(first_y);
        let mut count = 1_usize;
        while let Some((_, y)) = iter.next_if(|&(px, _)| px == x) {
            sum_y.add(y);
            count += 1;
        }
        let mean_y = sum_y.total() / (count as f64);
        if mean_y.is_finite() {
            out.push((x, mean_y));
        }
    }
}

fn collect_sorted_mean_xy_into(points: &[DataPoint], scratch: &mut Vec<(f64, f64)>, collapsed_out: &mut Vec<(f64, f64)>) {
    scratch.clear();
    collapsed_out.clear();
    if points.iter().any(|pt| pt.x.len() != 1) {
        return;
    }
    for pt in points {
        if let Some(&x) = pt.x.first()
            && x.is_finite()
            && pt.y.is_finite()
        {
            scratch.push((canonical_zero(x), pt.y));
        }
    }
    if scratch.len() < 2 {
        return;
    }
    scratch.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
    collapse_duplicate_x(scratch, collapsed_out);
}

/// Composite trapezoidal rule on (possibly unequally spaced) sorted points, with linear
/// interpolation at the interval ends (Press et al. 2007, Sec. 4.1). Exact for piecewise-linear
/// data; no error estimate is attempted for curved data.
fn trapezoidal_auc_over_interval(sorted_unique_pts: &[(f64, f64)], x_min: f64, x_max: f64) -> Option<f64> {
    if !x_min.is_finite() || !x_max.is_finite() || x_max < x_min || sorted_unique_pts.is_empty() {
        return None;
    }
    if x_max == x_min {
        return Some(0.0);
    }
    if sorted_unique_pts.len() < 2 {
        return None;
    }
    let mut sum = NeumaierSum::new();
    for w in sorted_unique_pts.windows(2) {
        let &[(x0, y0), (x1, y1)] = w else {
            continue;
        };
        if x1 <= x0 || x1 <= x_min || x0 >= x_max {
            continue;
        }
        let a = x0.max(x_min);
        let b = x1.min(x_max);
        if b <= a {
            continue;
        }
        let span = x1 - x0;
        let ya = if a == x0 { y0 } else { y0 + (y1 - y0) * ((a - x0) / span) };
        let yb = if b == x1 { y1 } else { y0 + (y1 - y0) * ((b - x0) / span) };
        let area = 0.5 * (ya + yb) * (b - a);
        if !area.is_finite() {
            return None;
        }
        sum.add(area);
    }
    let total = sum.total();
    total.is_finite().then_some(total)
}

fn overlay_covers_interval(sorted_pts: &[(f64, f64)], x_min: f64, x_max: f64) -> bool {
    if !x_min.is_finite() || !x_max.is_finite() || x_max < x_min {
        return false;
    }
    let (Some(first), Some(last)) = (sorted_pts.first(), sorted_pts.last()) else {
        return false;
    };
    let scale = (x_max - x_min).abs().max(x_min.abs()).max(x_max.abs());
    let tol = 1e-12 * scale;
    first.0 <= x_min + tol && last.0 >= x_max - tol
}

pub(crate) fn compute_curve_overlay_auc(
    overlay: &FittedCurveOverlay,
    x_min: f64,
    x_max: f64,
    scratch: &mut Vec<(f64, f64)>,
    collapsed: &mut Vec<(f64, f64)>,
) -> Option<f64> {
    scratch.clear();
    collapsed.clear();
    for pt in &overlay.points {
        if pt.x.is_finite() && pt.y.is_finite() {
            scratch.push((canonical_zero(pt.x), pt.y));
        }
    }
    if scratch.len() < 2 {
        return None;
    }
    if scratch.windows(2).all(|w| matches!(w, [a, b] if a.0 < b.0)) {
        if !overlay_covers_interval(scratch, x_min, x_max) {
            return None;
        }
        return trapezoidal_auc_over_interval(scratch, x_min, x_max);
    }
    scratch.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
    collapse_duplicate_x(scratch, collapsed);
    if !overlay_covers_interval(collapsed, x_min, x_max) {
        return None;
    }
    trapezoidal_auc_over_interval(collapsed, x_min, x_max)
}

fn compute_centered_poly_auc(mu_x: f64, s_x: f64, c_theta: &[f64], x_min: f64, x_max: f64) -> Option<f64> {
    if !mu_x.is_finite() || !s_x.is_finite() || s_x <= 0.0 || !x_min.is_finite() || !x_max.is_finite() || x_max < x_min || c_theta.is_empty() {
        return None;
    }
    if x_max == x_min {
        return Some(0.0);
    }
    let u_min = (x_min - mu_x) / s_x;
    let u_max = (x_max - mu_x) / s_x;
    if !u_min.is_finite() || !u_max.is_finite() {
        return None;
    }
    let mut sum = curvebook_math::sum::NeumaierSum::new();
    let mut p_min = u_min;
    let mut p_max = u_max;
    for (k, &c) in c_theta.iter().enumerate() {
        if !c.is_finite() {
            return None;
        }
        sum.add(c * (p_max - p_min) / ((k + 1) as f64));
        p_min *= u_min;
        p_max *= u_max;
    }
    let auc = s_x * sum.total();
    auc.is_finite().then_some(auc)
}

fn compute_model_grid_auc(
    model: &dyn ParametricModel,
    params: &[f64],
    data_set_index: usize,
    x_min: f64,
    x_max: f64,
    scratch: &mut Vec<(f64, f64)>,
) -> Option<f64> {
    if !x_min.is_finite() || !x_max.is_finite() || x_max < x_min {
        return None;
    }
    if x_max == x_min {
        let y = model.eval(&[x_min], params, data_set_index)?;
        return y.is_finite().then_some(0.0);
    }
    scratch.clear();
    let use_log = x_min > 0.0 && (x_max / x_min) >= 100.0;
    let log_min = if use_log { x_min.ln() } else { 0.0 };
    let log_span = if use_log { x_max.ln() - log_min } else { 0.0 };
    let n_grid = 256_usize;
    for i in 0..n_grid {
        let frac = (i as f64) / ((n_grid - 1) as f64);
        let x = if use_log {
            (log_min + frac * log_span).exp().clamp_or_lo(x_min, x_max)
        } else if i + 1 == n_grid {
            x_max
        } else {
            x_min + frac * (x_max - x_min)
        };
        if let Some(y) = model.eval(&[x], params, data_set_index)
            && y.is_finite()
        {
            scratch.push((canonical_zero(x), y));
        }
    }
    if scratch.len() < 2 || !overlay_covers_interval(scratch, x_min, x_max) {
        return None;
    }
    trapezoidal_auc_over_interval(scratch, x_min, x_max)
}

pub(super) fn append_auc_scalars_and_tab(
    result: &mut ResultSheet,
    datasets: &[DatasetSeries],
    nl_auc: Option<(&dyn ParametricModel, &NonlinearFitResult, bool)>,
) {
    let mut col_headers = Vec::new();
    let mut row_emp = Vec::new();
    let mut row_fit = Vec::new();
    let mut row_xmin = Vec::new();
    let mut row_xmax = Vec::new();

    let mut raw_scratch = Vec::new();
    let mut collapsed_scratch = Vec::new();
    let mut curve_raw_scratch = Vec::new();
    let mut curve_collapsed_scratch = Vec::new();

    for (ds_pos, ds) in datasets.iter().enumerate() {
        if ds.points.iter().any(|pt| pt.x.len() != 1) {
            continue;
        }
        collect_sorted_mean_xy_into(&ds.points, &mut raw_scratch, &mut collapsed_scratch);
        if raw_scratch.len() < 2 || collapsed_scratch.is_empty() {
            continue;
        }
        let (Some(&(x_min, _)), Some(&(x_max, _))) = (collapsed_scratch.first(), collapsed_scratch.last()) else {
            continue;
        };
        let Some(emp_auc) = trapezoidal_auc_over_interval(&collapsed_scratch, x_min, x_max) else {
            continue;
        };

        result.scalars.push(ResultScalarEntry {
            key: "AUC (trapezoidal)".to_owned(),
            data_set_index: Some(ds.data_set_index),
            value: emp_auc,
            units: None,
        });

        let overlay = result
            .fitted_curves
            .get(ds_pos)
            .filter(|fc| fc.data_set_index == ds.data_set_index)
            .or_else(|| result.fitted_curves.iter().find(|fc| fc.data_set_index == ds.data_set_index));

        let overlay_unconverged = overlay.is_some_and(|ov| !ov.converged);
        let fitted_auc = overlay.filter(|ov| ov.converged).and_then(|ov| {
            if let Some((model, fit, custom_bounds)) = nl_auc
                && let Some((ds_local_idx, ds_res)) =
                    fit.datasets.iter().enumerate().find(|(_, fd)| fd.data_set_index == ds.data_set_index && fd.is_converged_or_ambiguous())
            {
                if let Some((mu_x, s_x, ref c_theta)) = ds_res.centered_poly_eval {
                    return compute_centered_poly_auc(mu_x, s_x, c_theta, x_min, x_max);
                }
                if custom_bounds {
                    let model_ds_idx = if model.uses_sheet_dataset_index() { ds.data_set_index } else { ds_local_idx };
                    return compute_model_grid_auc(model, &ds_res.params, model_ds_idx, x_min, x_max, &mut curve_raw_scratch);
                }
            }
            compute_curve_overlay_auc(ov, x_min, x_max, &mut curve_raw_scratch, &mut curve_collapsed_scratch)
        });
        if let Some(fit_auc) = fitted_auc {
            result.scalars.push(ResultScalarEntry {
                key: "AUC (fitted curve)".to_owned(),
                data_set_index: Some(ds.data_set_index),
                value: fit_auc,
                units: None,
            });
        }

        col_headers.push(ds.label.clone());
        row_emp.push(num_cell(emp_auc));
        row_fit.push(if overlay_unconverged { text_cell("Not converged") } else { fitted_auc.map_or(ResultCell::Empty, num_cell) });
        row_xmin.push(num_cell(x_min));
        row_xmax.push(num_cell(x_max));
    }

    if col_headers.is_empty() {
        return;
    }

    result.tabs.push(
        TabBuilder::new("fit_auc", "Area Under the Curve (AUC)", ResultTabKind::Diagnostics)
            .headers(col_headers)
            .row("Trapezoidal AUC", row_emp)
            .row("Fitted curve AUC", row_fit)
            .row("X min", row_xmin)
            .row("X max", row_xmax)
            .footnote(
                "Trapezoidal AUC integrates replicate-averaged (X, Mean Y) across [X min, X max]; fitted curve AUC integrates the fitted curve across [X min, X max].",
            )
            .build(),
    );
}

#[cfg(test)]
mod tests {
    use super::overlay_covers_interval;

    #[test]
    fn overlay_covers_interval_rejects_partial_femtomolar_overlay() {
        // picomolar/femtomolar X domain [0, 1e-13] must reject partial overlay [0, 5e-14].
        assert!(!overlay_covers_interval(&[(0.0, 1.0), (5e-14, 1.0)], 0.0, 1e-13));
        assert!(!overlay_covers_interval(&[(5e-14, 1.0), (1e-13, 1.0)], 0.0, 1e-13));
        assert!(overlay_covers_interval(&[(0.0, 1.0), (1e-13, 1.0)], 0.0, 1e-13));
    }
}
