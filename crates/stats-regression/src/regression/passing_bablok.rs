//! Passing–Bablok (1983) nonparametric method-comparison regression with symmetric
//! shifted-median slope, distribution-free confidence interval, and Kolmogorov–Smirnov
//! CUSUM linearity test.
//!
//! References:
//! - Passing, H., & Bablok, W. (1983). A new biometrical procedure for testing the equality of
//!   measurements from two different analytical methods. *Journal of Clinical Chemistry and
//!   Clinical Biochemistry*, 21(11), 709-720. `doi:10.1515/cclm.1983.21.11.709`.

use std::sync::atomic::{AtomicBool, Ordering};

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, ChecklistStatus, CurveSamplePoint, DataSheet, FittedCurveOverlay, ObservationAccounting,
    ObservationAccountingKind, PassingBablokSpec, ResultSheet, ResultTabKind, SubcolumnMode, TableArchetype, XColumnMode,
};
use curvebook_math::dist::norm_two_sided_isf;
use curvebook_math::sum::varies_only_by_rounding;
use curvebook_math::{ConfidenceLevel, SafeClamp};
use serde::{Deserialize, Serialize};

use super::design::cell_has_entry;
use curvebook_stats_core::common::{
    KvTabBuilder, TabBuilder, append_ignored_text_checklist_and_footnote, append_listwise_filtered_checklist_and_footnote, checklist_item,
    enforce_summary_mode_matrix, finite_ci_cell, init_result_sheet, is_ignored_non_numeric_cell, num_cell, push_scalar, sanitize_result_sheet_floats,
    text_cell, validate_finite_slice, validate_selected_data_sets, values_equal_within_rounding,
};
use curvebook_stats_core::error::{CancellableStatsError, StatsError};

/// Complete Passing–Bablok (1983) nonparametric method-comparison regression output.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PassingBablokResult {
    /// Number of finite paired `(x_i, y_i)` method-comparison measurements (`n >= 3`).
    pub n: usize,
    /// Count of valid pairwise slopes `S_{ij}` retained after excluding exact ties (`dx == dy == 0`) and `S_{ij} == -1`.
    pub valid_slopes: usize,
    /// Passing–Bablok (1983) rank-offset $K$ counting valid pairwise slopes strictly less than `-1` (ensuring symmetry in `x`/`y` inversion).
    pub k_offset: usize,
    /// Shifted median slope $\hat{b}$ across ordered pairwise slopes at rank index offset by `k_offset`.
    pub slope: f64,
    /// Two-sided Passing–Bablok normal-quantile rank confidence interval `(lower, upper)` for `slope` at configured `ConfidenceLevel`.
    pub slope_ci: (f64, f64),
    /// Median intercept $\hat{a} = \mathrm{median}_i(y_i - \hat{b} x_i)$.
    pub intercept: f64,
    /// Two-sided quantile confidence interval `median_i(y_i - slope_ci.1 x_i)..median_i(y_i - slope_ci.0 x_i)` for `intercept` (Passing & Bablok 1983).
    pub intercept_ci: (f64, f64),
    /// Raw maximum absolute cumulative sum `H = max_k |S_k|` across ordered residuals.
    pub cusum_h: f64,
    /// Standardized CUSUM statistic `H / sqrt(L + l)` (Passing & Bablok 1983, §3.3) distributed as Kolmogorov supremum.
    pub cusum_statistic: f64,
    /// Two-sided asymptotic Kolmogorov CUSUM linearity *p*-value.
    pub cusum_p_value: f64,
    /// True when `cusum_p_value >= confidence.alpha()` (no significant departure from linearity detected by CUSUM test at configured confidence level).
    pub linearity_passed: bool,
    /// True if asymptotic CI index offset `C_gamma` exceeded the bounds of ordered slopes and endpoints were clamped to extreme observed slopes.
    pub slope_ci_clamped: bool,
    /// Vertical Passing–Bablok regression residuals `y_i - (intercept + slope * x_i)` in input order.
    pub residuals: Vec<f64>,
}

/// Hard temporary-storage budget for Passing–Bablok pairwise slopes (32 MiB).
pub const PASSING_BABLOK_MAX_SLOPE_BYTES: usize = 32 * 1024 * 1024;
/// Maximum pairwise slopes permitted under [`PASSING_BABLOK_MAX_SLOPE_BYTES`].
pub const PASSING_BABLOK_MAX_PAIRS: usize = PASSING_BABLOK_MAX_SLOPE_BYTES / std::mem::size_of::<f64>();
/// Maximum observation count `n` whose `n * (n - 1) / 2` pairs fit within [`PASSING_BABLOK_MAX_PAIRS`] (`2_896`).
pub const PASSING_BABLOK_MAX_N: usize = 2_896;
/// Cooperative cancellation polling stride during quadratic pair generation.
pub const PASSING_BABLOK_CANCEL_CHECK_INTERVAL: usize = 4_096;

fn median_unsorted(vals: &mut [f64]) -> f64 {
    vals.sort_by(f64::total_cmp);
    let m = vals.len();
    if m % 2 == 1 { vals[m / 2] } else { 0.5 * (vals[m / 2 - 1] + vals[m / 2]) }
}

fn kolmogorov_cusum_p(lambda: f64) -> f64 {
    if !lambda.is_finite() || lambda <= 0.0 {
        return 1.0;
    }
    if lambda > 8.0 {
        return 0.0;
    }
    let l2 = lambda * lambda;
    let mut sum = 0.0_f64;
    for k in 1..=200 {
        let kf = k as f64;
        let term = (-2.0 * kf * kf * l2).exp();
        if k % 2 == 1 {
            sum += term;
        } else {
            sum -= term;
        }
        if term <= 1e-16 * sum.abs().max(1e-300) {
            break;
        }
    }
    (2.0 * sum).clamp_or_lo(0.0, 1.0)
}

fn passing_bablok_cusum(x: &[f64], y: &[f64], slope: f64, intercept: f64, residuals: &[f64]) -> (f64, f64, f64) {
    let scale_y = y.iter().map(|v| v.abs()).fold(0.0_f64, f64::max);
    let scale_x = x.iter().map(|v| v.abs()).fold(0.0_f64, f64::max);
    let tol = 1e-12 * scale_y.max((slope * scale_x).abs());

    let pos_count = residuals.iter().filter(|&&r| r > tol).count();
    let neg_count = residuals.iter().filter(|&&r| r < -tol).count();
    if pos_count == 0 || neg_count == 0 {
        return (0.0, 0.0, 1.0);
    }

    let pos_score = ((neg_count as f64) / (pos_count as f64)).sqrt();
    let neg_score = -((pos_count as f64) / (neg_count as f64)).sqrt();
    let denom = 1.0_f64.hypot(slope);

    let mut proj_scores: Vec<(f64, f64)> = Vec::with_capacity(x.len());
    let mut d_max_abs = 0.0_f64;
    for i in 0..x.len() {
        let d_i = (x[i] / denom) + (slope / denom) * (y[i] - intercept);
        d_max_abs = d_max_abs.max(d_i.abs());
        let score = if residuals[i] > tol {
            pos_score
        } else if residuals[i] < -tol {
            neg_score
        } else {
            0.0
        };
        proj_scores.push((d_i, score));
    }
    proj_scores.sort_by(|a, b| a.0.total_cmp(&b.0));

    let d_tol = 1e-12 * d_max_abs;
    let mut cum = 0.0_f64;
    let mut h_raw = 0.0_f64;
    let mut idx = 0_usize;
    while idx < proj_scores.len() {
        let d0 = proj_scores[idx].0;
        let mut grp = proj_scores[idx].1;
        idx += 1;
        while idx < proj_scores.len() && (proj_scores[idx].0 - d0).abs() <= d_tol {
            grp += proj_scores[idx].1;
            idx += 1;
        }
        cum += grp;
        h_raw = h_raw.max(cum.abs());
    }

    // Passing & Bablok (1983, J. Clin. Chem. Clin. Biochem. 21:709-720, §3.3):
    // H_std = H / sqrt(L + l), where L = pos_count and l = neg_count.
    let h_std = h_raw / ((pos_count + neg_count) as f64).sqrt();
    let p_val = kolmogorov_cusum_p(h_std);
    (h_raw, h_std, p_val)
}

/// Passing–Bablok (1983) nonparametric method-comparison regression (`Y = a + b X`) with
/// exact `K`-offset slope estimator, rank-based slope/intercept confidence intervals, and
/// Kolmogorov-type CUSUM linearity test.
pub fn passing_bablok_regression(x: &[f64], y: &[f64], conf: ConfidenceLevel) -> Result<PassingBablokResult, StatsError> {
    match passing_bablok_regression_cancellable(x, y, conf, None) {
        Ok(res) => Ok(res),
        Err(CancellableStatsError::Stats(err)) => Err(err),
        Err(CancellableStatsError::Cancelled) => Err(StatsError::NotConverged { algorithm: "passing_bablok_cancelled" }),
    }
}

/// Cooperatively cancellable Passing–Bablok (1983) nonparametric method-comparison regression
/// (`Y = a + b X`), polling `cancelled` every [`PASSING_BABLOK_CANCEL_CHECK_INTERVAL`] pairs,
/// before sorting pairwise slopes, and before the CUSUM linearity test.
pub fn passing_bablok_regression_cancellable(
    x: &[f64],
    y: &[f64],
    conf: ConfidenceLevel,
    cancelled: Option<&AtomicBool>,
) -> Result<PassingBablokResult, CancellableStatsError> {
    let is_cancelled = || cancelled.is_some_and(|flag| flag.load(Ordering::Relaxed));
    if is_cancelled() {
        return Err(CancellableStatsError::Cancelled);
    }
    if x.len() != y.len() {
        return Err(StatsError::DimensionMismatch { expected: x.len(), actual: y.len() }.into());
    }
    validate_finite_slice(x)?;
    validate_finite_slice(y)?;
    let n = x.len();
    if n < 3 {
        return Err(StatsError::InsufficientSampleSize { context: "Passing-Bablok regression", required: 3, actual: n }.into());
    }
    // Passing & Bablok (1983) is symmetric in X and Y; constant (or 1-ULP-constant) values on
    // either method make the method-comparison slope and rank CIs degenerate.
    if varies_only_by_rounding(x) {
        return Err(StatsError::ZeroVariance { context: "Passing-Bablok X values" }.into());
    }
    if varies_only_by_rounding(y) {
        return Err(StatsError::ZeroVariance { context: "Passing-Bablok Y values" }.into());
    }
    let max_pairs = n.saturating_mul(n.saturating_sub(1)) / 2;
    if max_pairs > PASSING_BABLOK_MAX_PAIRS {
        return Err(StatsError::InvalidParameter { name: "passing_bablok_max_n", value: n as f64 }.into());
    }

    // Passing & Bablok (1983, J. Clin. Chem. Clin. Biochem. 21:709-720, eq. 2):
    // Identical pairs (dx == 0 && dy == 0) and exact -1 slopes are omitted, whereas vertical
    // pairs (dx == 0 && dy != 0) carry canonical undirected slope +inf (angle +pi/2, order-invariant,
    // not counted in K as < -1).
    let mut slopes = Vec::with_capacity(max_pairs);
    let mut pairs_checked = 0_usize;
    for i in 0..n {
        let Some(&xi) = x.get(i) else {
            break;
        };
        let Some(&yi) = y.get(i) else {
            break;
        };
        for j in (i + 1)..n {
            if pairs_checked.is_multiple_of(PASSING_BABLOK_CANCEL_CHECK_INTERVAL) && is_cancelled() {
                return Err(CancellableStatsError::Cancelled);
            }
            pairs_checked += 1;
            let Some(&xj) = x.get(j) else {
                break;
            };
            let Some(&yj) = y.get(j) else {
                break;
            };
            let raw_dx = xj - xi;
            let raw_dy = yj - yi;
            let (dx, dy) = if raw_dx.is_finite() && raw_dy.is_finite() { (raw_dx, raw_dy) } else { (0.5 * xj - 0.5 * xi, 0.5 * yj - 0.5 * yi) };
            if dx == 0.0 {
                if dy == 0.0 {
                    continue;
                }
                slopes.push(f64::INFINITY);
                continue;
            }
            let s = dy / dx;
            if !s.is_finite() || (s + 1.0).abs() <= 1e-12 {
                continue;
            }
            slopes.push(s);
        }
    }
    if slopes.is_empty() {
        return Err(StatsError::ZeroVariance { context: "Passing-Bablok pairwise slopes" }.into());
    }
    if is_cancelled() {
        return Err(CancellableStatsError::Cancelled);
    }

    let k_offset = slopes.iter().filter(|&&s| s < -1.0).count();
    let n_slopes = slopes.len();
    let angular_idx = |idx: usize| (k_offset + idx) % n_slopes;

    // Select requested order statistics via `select_nth_unstable_by` on successively narrowed
    // sub-slices, polling cancellation between selections (avoids a full O(N log N) sort).
    let select_order_stats = |buf: &mut [f64], targets: &[usize]| -> Result<Vec<f64>, CancellableStatsError> {
        let mut order: Vec<(usize, usize)> = targets.iter().enumerate().map(|(pos, &idx)| (idx, pos)).collect();
        order.sort_unstable();
        let mut out = vec![0.0_f64; targets.len()];
        let mut lo = 0_usize;
        let mut prev_idx: Option<usize> = None;
        for (target, pos) in order {
            if prev_idx == Some(target) {
                let val = buf.get(target).copied().ok_or(StatsError::ZeroVariance { context: "Passing-Bablok pairwise slopes" })?;
                out[pos] = val;
                continue;
            }
            if is_cancelled() {
                return Err(CancellableStatsError::Cancelled);
            }
            let Some(sub) = buf.get_mut(lo..) else {
                return Err(StatsError::ZeroVariance { context: "Passing-Bablok pairwise slopes" }.into());
            };
            let rel = target.saturating_sub(lo);
            if rel >= sub.len() {
                return Err(StatsError::ZeroVariance { context: "Passing-Bablok pairwise slopes" }.into());
            }
            let (_, nth, _) = sub.select_nth_unstable_by(rel, f64::total_cmp);
            out[pos] = *nth;
            lo = target.saturating_add(1);
            prev_idx = Some(target);
        }
        Ok(out)
    };

    let slope = if n_slopes % 2 == 1 {
        let vals = select_order_stats(&mut slopes, &[angular_idx(n_slopes / 2)])?;
        vals[0]
    } else {
        let vals = select_order_stats(&mut slopes, &[angular_idx(n_slopes / 2 - 1), angular_idx(n_slopes / 2)])?;
        let (left, right) = (vals[0], vals[1]);
        if !left.is_finite() || !right.is_finite() {
            return Err(StatsError::ZeroVariance { context: "Passing-Bablok vertical median slope" }.into());
        }
        0.5 * (left + right)
    };
    if !slope.is_finite() {
        return Err(StatsError::ZeroVariance { context: "Passing-Bablok vertical median slope" }.into());
    }

    let z_crit = norm_two_sided_isf(conf.alpha())?;
    let nf = n as f64;
    let c_alpha = z_crit * (nf * (nf - 1.0) * (2.0 * nf + 5.0) / 18.0).sqrt();
    let m1_raw = (((n_slopes as f64) - c_alpha) / 2.0).round() as isize;
    let slope_ci_clamped = m1_raw < 1;
    let m1 = m1_raw.max(1).min(n_slopes as isize) as usize;
    let m2 = (n_slopes + 1 - m1).max(m1).min(n_slopes);
    let ci_vals = select_order_stats(&mut slopes, &[angular_idx(m1 - 1), angular_idx(m2 - 1)])?;
    let (raw_lo, raw_hi) = (ci_vals[0], ci_vals[1]);

    let mut tmp = Vec::with_capacity(n);
    for (&xi, &yi) in x.iter().zip(y.iter()) {
        tmp.push(yi - slope * xi);
    }
    let intercept = median_unsorted(&mut tmp);

    let b_lo = if raw_lo.is_finite() && raw_lo <= slope { raw_lo } else { f64::NEG_INFINITY };
    let b_hi = if raw_hi.is_finite() && raw_hi >= slope { raw_hi } else { f64::INFINITY };
    let exact_linear_slopes = b_lo.is_finite() && b_hi.is_finite() && (b_lo >= b_hi || values_equal_within_rounding(b_lo, b_hi));
    let slope_ci = if exact_linear_slopes { (f64::NAN, f64::NAN) } else { (b_lo, b_hi) };
    let intercept_for = |b: f64, buf: &mut Vec<f64>| -> f64 {
        buf.clear();
        for (&xi, &yi) in x.iter().zip(y.iter()) {
            buf.push(yi - b * xi);
        }
        median_unsorted(buf)
    };
    let all_x_nonneg = x.iter().all(|&xi| xi >= 0.0) && x.iter().any(|&xi| xi > 0.0);
    let all_x_nonpos = x.iter().all(|&xi| xi <= 0.0) && x.iter().any(|&xi| xi < 0.0);
    let intercept_ci = if exact_linear_slopes {
        (f64::NAN, f64::NAN)
    } else {
        let raw_int_ci = match (b_lo.is_finite(), b_hi.is_finite()) {
            (true, true) => {
                let a1 = intercept_for(b_hi, &mut tmp);
                let a2 = intercept_for(b_lo, &mut tmp);
                (a1.min(a2), a1.max(a2))
            }
            (true, false) => {
                let a_lo = intercept_for(b_lo, &mut tmp);
                if all_x_nonneg {
                    (f64::NEG_INFINITY, a_lo)
                } else if all_x_nonpos {
                    (a_lo, f64::INFINITY)
                } else {
                    (f64::NEG_INFINITY, f64::INFINITY)
                }
            }
            (false, true) => {
                let a_hi = intercept_for(b_hi, &mut tmp);
                if all_x_nonneg {
                    (a_hi, f64::INFINITY)
                } else if all_x_nonpos {
                    (f64::NEG_INFINITY, a_hi)
                } else {
                    (f64::NEG_INFINITY, f64::INFINITY)
                }
            }
            (false, false) => (f64::NEG_INFINITY, f64::INFINITY),
        };
        if raw_int_ci.0.is_finite()
            && raw_int_ci.1.is_finite()
            && (raw_int_ci.0 >= raw_int_ci.1 || values_equal_within_rounding(raw_int_ci.0, raw_int_ci.1))
        {
            (f64::NAN, f64::NAN)
        } else {
            raw_int_ci
        }
    };

    let residuals: Vec<f64> = x.iter().zip(y.iter()).map(|(&xi, &yi)| yi - (intercept + slope * xi)).collect();
    if is_cancelled() {
        return Err(CancellableStatsError::Cancelled);
    }
    let (cusum_h, cusum_statistic, cusum_p_value) = passing_bablok_cusum(x, y, slope, intercept, &residuals);
    let linearity_passed = cusum_p_value >= conf.alpha();

    Ok(PassingBablokResult {
        n,
        valid_slopes: n_slopes,
        k_offset,
        slope,
        slope_ci,
        intercept,
        intercept_ci,
        cusum_h,
        cusum_statistic,
        cusum_p_value,
        linearity_passed,
        slope_ci_clamped,
        residuals,
    })
}

struct PassingBablokInput {
    xs: Vec<f64>,
    ys: Vec<f64>,
    row_labels: Vec<String>,
    x_label: String,
    y_label: String,
    skipped_rows: usize,
    ignored_non_numeric: Vec<(String, usize)>,
    accounting: ObservationAccounting,
}

#[derive(Default)]
struct PbRawAccumulator {
    xs: Vec<f64>,
    ys: Vec<f64>,
    row_labels: Vec<String>,
    skipped_rows: usize,
    omitted_excluded: usize,
    omitted_non_numeric: usize,
    omitted_missing: usize,
    excluded_cells: usize,
    x_non_num: usize,
    y_non_num: usize,
}

impl PbRawAccumulator {
    fn record_omitted(&mut self, has_excluded: bool, has_non_numeric: bool) {
        self.skipped_rows += 1;
        if has_excluded {
            self.omitted_excluded += 1;
        } else if has_non_numeric {
            self.omitted_non_numeric += 1;
        } else {
            self.omitted_missing += 1;
        }
    }

    fn into_input(self, x_label: String, y_label: String, same_column: bool) -> Result<PassingBablokInput, StatsError> {
        if self.xs.is_empty() {
            return Err(StatsError::EmptyInput);
        }
        let mut ignored_non_numeric = Vec::new();
        let mut ignored_total = 0_usize;
        if self.x_non_num > 0 {
            ignored_non_numeric.push((x_label.clone(), self.x_non_num));
            ignored_total += self.x_non_num;
        }
        if self.y_non_num > 0 && !same_column {
            ignored_non_numeric.push((y_label.clone(), self.y_non_num));
            ignored_total += self.y_non_num;
        }
        let accounting = ObservationAccounting {
            omitted_excluded: self.omitted_excluded,
            omitted_non_numeric: self.omitted_non_numeric,
            omitted_missing: self.omitted_missing,
            ignored_non_numeric_cells: ignored_total,
            excluded_cells: self.excluded_cells,
            ..ObservationAccounting::new(ObservationAccountingKind::Regression, self.xs.len())
        };
        Ok(PassingBablokInput {
            xs: self.xs,
            ys: self.ys,
            row_labels: self.row_labels,
            x_label,
            y_label,
            skipped_rows: self.skipped_rows,
            ignored_non_numeric,
            accounting,
        })
    }
}

fn extract_pb_single_col_pairs<'a>(
    n_rows: usize,
    x_at: impl Fn(usize) -> Option<&'a Cell>,
    y_at: impl Fn(usize) -> Option<&'a Cell>,
    x_label: String,
    y_label: String,
    same_column: bool,
) -> Result<PassingBablokInput, StatsError> {
    let mut acc = PbRawAccumulator::default();
    if let Some(end_row) = (0..n_rows).rfind(|&r| cell_has_entry(x_at(r)) || cell_has_entry(y_at(r))) {
        for r in 0..=end_row {
            let ca = x_at(r);
            let cb = y_at(r);
            if !cell_has_entry(ca) && !cell_has_entry(cb) {
                continue;
            }
            let a_excl = ca.is_some_and(|c| c.excluded);
            let b_excl = cb.is_some_and(|c| c.excluded);
            acc.excluded_cells += usize::from(a_excl) + usize::from(b_excl && !same_column);
            let a_non = ca.is_some_and(is_ignored_non_numeric_cell);
            let b_non = cb.is_some_and(is_ignored_non_numeric_cell);
            if a_non {
                acc.x_non_num += 1;
            }
            if b_non {
                acc.y_non_num += 1;
            }
            if let (Some(xv), Some(yv)) = (ca.and_then(Cell::active_number), cb.and_then(Cell::active_number)) {
                acc.xs.push(xv);
                acc.ys.push(yv);
                acc.row_labels.push(format!("Row {}", r + 1));
            } else {
                acc.record_omitted(a_excl || b_excl, a_non || b_non);
            }
        }
    }
    acc.into_input(x_label, y_label, same_column)
}

fn extract_pb_xy_pairs(t: &curvebook_doc::XyTable, selected: &[usize], x_col: usize, y_col: usize) -> Result<PassingBablokInput, StatsError> {
    if t.y_subcolumn_mode.is_pre_summarized() {
        return Err(StatsError::RequiresRawReplicates);
    }
    validate_selected_data_sets(selected, t.data_sets.len())?;
    let total_cols = 1 + t.data_sets.len();
    if x_col >= total_cols {
        return Err(StatsError::MissingColumn { index: x_col });
    }
    if y_col >= total_cols {
        return Err(StatsError::MissingColumn { index: y_col });
    }
    let x_is_presum = matches!(&t.x_mode, XColumnMode::Numbers { subcolumn_mode } if subcolumn_mode.is_pre_summarized());
    if (x_col == 0 || y_col == 0) && x_is_presum {
        return Err(StatsError::RequiresRawReplicates);
    }
    let x_raw_subs = match &t.x_mode {
        XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::RawReplicates(k) } if *k > 1 => *k,
        _ => 1,
    };
    let y_subs = t.y_subcolumn_mode.subcolumn_count().max(1);
    let n_subs = if x_col > 0 && y_col > 0 { y_subs } else { y_subs.max(x_raw_subs) };
    let is_gen_seq = matches!(t.x_mode, XColumnMode::GeneratedSequence { .. });

    let cell_for = |row: usize, sub: usize, col: usize| -> Option<&Cell> {
        if col == 0 { if x_raw_subs > 1 { t.x_cells.get(row).and_then(|s| s.get(sub)) } else { None } } else { t.data_sets[col - 1].cell(row, sub) }
    };
    let col_has_entry_row = |row: usize, col: usize| -> bool {
        if col == 0 {
            if is_gen_seq {
                t.x_cell_audit_at(row).0
            } else {
                t.x_cells.get(row).is_some_and(|subs| subs.iter().any(|c| !c.is_empty() || c.excluded))
            }
        } else {
            t.data_sets[col - 1].cells.get(row).is_some_and(|subs| subs.iter().any(|c| !c.is_empty() || c.excluded))
        }
    };

    let mut acc = PbRawAccumulator::default();
    if let Some(end_row) = (0..t.row_count()).rfind(|&r| col_has_entry_row(r, x_col) || col_has_entry_row(r, y_col)) {
        for r in 0..=end_row {
            let (shared_x_excl, shared_x_non_num, _) = if x_raw_subs == 1 { t.x_cell_audit_at(r) } else { (false, false, false) };
            if (x_col == 0 || y_col == 0) && shared_x_excl {
                acc.excluded_cells += 1;
            }
            acc.x_non_num += usize::from(x_col == 0 && shared_x_non_num);
            acc.y_non_num += usize::from(y_col == 0 && x_col != 0 && shared_x_non_num);
            for sub in 0..n_subs {
                let cx = cell_for(r, sub, x_col);
                let cy = cell_for(r, sub, y_col);
                let x_excl = if x_col == 0 && x_raw_subs == 1 { shared_x_excl } else { cx.is_some_and(|c| c.excluded) };
                let y_excl = if y_col == 0 && x_raw_subs == 1 { shared_x_excl } else { cy.is_some_and(|c| c.excluded) };
                acc.excluded_cells +=
                    usize::from(cx.is_some_and(|c| c.excluded)) + usize::from(cy.is_some_and(|c| c.excluded) && !(x_col == y_col && x_col > 0));
                let x_non = if x_col == 0 && x_raw_subs == 1 { shared_x_non_num } else { cx.is_some_and(is_ignored_non_numeric_cell) };
                let y_non = if y_col == 0 && x_raw_subs == 1 { shared_x_non_num } else { cy.is_some_and(is_ignored_non_numeric_cell) };
                acc.x_non_num += usize::from(cx.is_some_and(is_ignored_non_numeric_cell));
                acc.y_non_num += usize::from(cy.is_some_and(is_ignored_non_numeric_cell) && !(x_col == y_col && x_col > 0));
                let xv = if x_col == 0 && x_raw_subs == 1 { t.x_summary_at(r)? } else { cx.and_then(Cell::active_number) };
                let yv = if y_col == 0 && x_raw_subs == 1 { t.x_summary_at(r)? } else { cy.and_then(Cell::active_number) };
                if let (Some(x_val), Some(y_val)) = (xv, yv) {
                    acc.xs.push(x_val);
                    acc.ys.push(y_val);
                    acc.row_labels.push(if n_subs > 1 { format!("Row {} (rep {})", r + 1, sub + 1) } else { format!("Row {}", r + 1) });
                } else {
                    let shared_x_entry =
                        sub == 0 && if is_gen_seq { shared_x_excl } else { cell_has_entry(t.x_cells.get(r).and_then(|s| s.first())) };
                    let x_entry = if x_col == 0 && x_raw_subs == 1 { shared_x_entry } else { cell_has_entry(cx) };
                    let y_entry = if y_col == 0 && x_raw_subs == 1 { shared_x_entry } else { cell_has_entry(cy) };
                    if x_entry || y_entry {
                        acc.record_omitted(x_excl || y_excl, x_non || y_non);
                    }
                }
            }
        }
    }
    let label_for = |col: usize| -> String { if col == 0 { t.x_title.clone() } else { t.data_sets[col - 1].title.clone() } };
    acc.into_input(label_for(x_col), label_for(y_col), x_col == y_col)
}

fn extract_passing_bablok_pairs(sheet: &DataSheet, selected: &[usize], x_col: usize, y_col: usize) -> Result<PassingBablokInput, StatsError> {
    match &sheet.archetype {
        TableArchetype::Column(t) => {
            if t.subcolumn_mode.is_pre_summarized() {
                return Err(StatsError::RequiresRawReplicates);
            }
            validate_selected_data_sets(selected, t.data_sets.len())?;
            let cx = t.data_sets.get(x_col).ok_or(StatsError::MissingColumn { index: x_col })?;
            let cy = t.data_sets.get(y_col).ok_or(StatsError::MissingColumn { index: y_col })?;
            extract_pb_single_col_pairs(t.row_count(), |r| cx.cell(r, 0), |r| cy.cell(r, 0), cx.title.clone(), cy.title.clone(), x_col == y_col)
        }
        TableArchetype::MultipleVariables(t) => {
            validate_selected_data_sets(selected, t.variables.len())?;
            let vx = t.variables.get(x_col).ok_or(StatsError::MissingColumn { index: x_col })?;
            let vy = t.variables.get(y_col).ok_or(StatsError::MissingColumn { index: y_col })?;
            extract_pb_single_col_pairs(t.row_count(), |r| vx.cells.get(r), |r| vy.cells.get(r), vx.title.clone(), vy.title.clone(), x_col == y_col)
        }
        TableArchetype::Xy(t) => extract_pb_xy_pairs(t, selected, x_col, y_col),
        other => Err(StatsError::IncompatibleTable { analysis: "Passing-Bablok regression", actual: other.kind() }),
    }
}

/// Execute a [`PassingBablokSpec`] against a `Column`, `Xy`, or `MultipleVariables` [`DataSheet`]
/// using the caller's [`AnalysisSpec`] metadata.
pub fn run_passing_bablok_analysis(sheet: &DataSheet, spec: &AnalysisSpec, pb_spec: &PassingBablokSpec) -> Result<ResultSheet, StatsError> {
    match run_passing_bablok_analysis_cancellable(sheet, spec, pb_spec, None) {
        Ok(res) => Ok(res),
        Err(CancellableStatsError::Stats(err)) => Err(err),
        Err(CancellableStatsError::Cancelled) => Err(StatsError::NotConverged { algorithm: "passing_bablok_cancelled" }),
    }
}

/// Cooperatively cancellable execution of a [`PassingBablokSpec`] against a `Column`, `Xy`, or
/// `MultipleVariables` [`DataSheet`] using the caller's [`AnalysisSpec`] metadata.
pub fn run_passing_bablok_analysis_cancellable(
    sheet: &DataSheet,
    spec: &AnalysisSpec,
    pb_spec: &PassingBablokSpec,
    cancelled: Option<&AtomicBool>,
) -> Result<ResultSheet, CancellableStatsError> {
    if cancelled.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
        return Err(CancellableStatsError::Cancelled);
    }
    enforce_summary_mode_matrix(sheet, &AnalysisKind::PassingBablok(*pb_spec))?;
    let mut out = init_result_sheet(spec)?;
    let conf = spec.confidence_level;
    let p_fmt = spec.p_value_format;
    let PassingBablokInput { xs, ys, row_labels: resid_labels, x_label, y_label, skipped_rows, ignored_non_numeric, accounting } =
        extract_passing_bablok_pairs(sheet, &spec.selected_data_sets, pb_spec.x_column, pb_spec.y_column)?;
    let res = passing_bablok_regression_cancellable(&xs, &ys, conf, cancelled)?;

    push_scalar(&mut out, "Slope", None, res.slope);
    push_scalar(&mut out, "Slope CI lower", None, res.slope_ci.0);
    push_scalar(&mut out, "Slope CI upper", None, res.slope_ci.1);
    push_scalar(&mut out, "Intercept", None, res.intercept);
    push_scalar(&mut out, "Intercept CI lower", None, res.intercept_ci.0);
    push_scalar(&mut out, "Intercept CI upper", None, res.intercept_ci.1);
    push_scalar(&mut out, "CUSUM H", None, res.cusum_h);
    push_scalar(&mut out, "CUSUM statistic", None, res.cusum_statistic);
    push_scalar(&mut out, "CUSUM P value", None, res.cusum_p_value);
    push_scalar(&mut out, "N", None, res.n as f64);
    push_scalar(&mut out, "Valid slopes", None, res.valid_slopes as f64);
    push_scalar(&mut out, "K offset", None, res.k_offset as f64);

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum IdentityCheck {
        Includes,
        Excludes,
        Unbounded,
        Unavailable,
    }
    let check_identity = |(lo, hi): (f64, f64), target: f64| -> IdentityCheck {
        if lo.is_nan() || hi.is_nan() {
            IdentityCheck::Unavailable
        } else if !lo.is_finite() && !hi.is_finite() {
            IdentityCheck::Unbounded
        } else if lo <= target && target <= hi {
            IdentityCheck::Includes
        } else {
            IdentityCheck::Excludes
        }
    };
    let prop_check = check_identity(res.slope_ci, 1.0);
    let sys_check = check_identity(res.intercept_ci, 0.0);

    let mut params_tab = TabBuilder::new(
        "pb-parameters",
        format!("Passing-Bablok regression ({y_label} vs {x_label})"),
        ResultTabKind::ParametersAndConfidenceIntervals,
    )
    .headers([String::from("Estimate"), format!("{}% CI", conf.percent()), String::from("Identity check")])
    .row(
        "Slope (b)",
        [
            num_cell(res.slope),
            finite_ci_cell(res.slope_ci.0, res.slope_ci.1),
            text_cell(match prop_check {
                IdentityCheck::Includes => "CI includes 1 (no proportional bias)",
                IdentityCheck::Excludes => "CI excludes 1 (proportional bias)",
                IdentityCheck::Unbounded => "CI unbounded; no conclusion",
                IdentityCheck::Unavailable => "CI unavailable (exact linear fit)",
            }),
        ],
    )
    .row(
        "Intercept (a)",
        [
            num_cell(res.intercept),
            finite_ci_cell(res.intercept_ci.0, res.intercept_ci.1),
            text_cell(match sys_check {
                IdentityCheck::Includes => "CI includes 0 (no systematic bias)",
                IdentityCheck::Excludes => "CI excludes 0 (systematic bias)",
                IdentityCheck::Unbounded => "CI unbounded; no conclusion",
                IdentityCheck::Unavailable => "CI unavailable (exact linear fit)",
            }),
        ],
    );
    if [res.slope_ci.0, res.slope_ci.1, res.intercept_ci.0, res.intercept_ci.1].iter().all(|v| v.is_finite()) {
        params_tab.push_footnote(
            "The band around the fitted line spans every line whose slope and intercept both lie in their confidence intervals. It is conservative: wider than an exact band, most of all near the middle of the data.",
        );
    } else if prop_check == IdentityCheck::Unavailable || sys_check == IdentityCheck::Unavailable {
        params_tab.push_footnote(
            "Exact linear fit (zero pairwise slope dispersion): rank-based confidence intervals and confidence bands are unavailable.",
        );
    }
    out.tabs.push(params_tab.build());

    out.tabs.push(
        KvTabBuilder::new("pb-summary", "Passing-Bablok linearity & slope counts", ResultTabKind::MainSummary, "Value")
            .count("Paired observations (n)", res.n)
            .count("Valid pairwise slopes (N)", res.valid_slopes)
            .count("Negative-slope offset (K)", res.k_offset)
            .num("CUSUM linearity H", res.cusum_h)
            .num("CUSUM standardized H / sqrt(L + l)", res.cusum_statistic)
            .p("CUSUM linearity P value", res.cusum_p_value, p_fmt, conf.alpha())
            .build(),
    );

    let mut resid_tab = TabBuilder::new("pb-residuals", "Passing-Bablok residuals", ResultTabKind::Residuals).headers([
        x_label,
        y_label,
        String::from("Fitted Y"),
        String::from("Residual (Y - a - bX)"),
    ]);
    for (lbl, ((&xv, &yv), &rv)) in resid_labels.into_iter().zip(xs.iter().zip(ys.iter()).zip(res.residuals.iter())) {
        resid_tab.push_row(lbl, [num_cell(xv), num_cell(yv), num_cell(res.intercept + res.slope * xv), num_cell(rv)]);
    }
    out.tabs.push(resid_tab.build());

    let x_min = xs.iter().copied().fold(f64::INFINITY, f64::min);
    let x_max = xs.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    if x_min.is_finite() && x_max.is_finite() {
        let n_pts = 65_usize;
        let mut pts = Vec::with_capacity(n_pts);
        for i in 0..n_pts {
            let t = (i as f64) / ((n_pts - 1) as f64);
            let xv = (1.0 - t) * x_min + t * x_max;
            let yv = res.intercept + res.slope * xv;
            // Every line whose slope and intercept both lie in their intervals. Pairing each slope with
            // its own median intercept looks tighter, but those lines all pass near the centre of the
            // data, so that band ignores the uncertainty in level and misses the true line there.
            let limits = [res.slope_ci.0, res.slope_ci.1, res.intercept_ci.0, res.intercept_ci.1];
            let (ci_lo, ci_hi) = if limits.iter().all(|v| v.is_finite()) {
                let corners = [res.intercept_ci.0, res.intercept_ci.1].map(|a| [res.slope_ci.0, res.slope_ci.1].map(|b| a + b * xv));
                let lines = || corners.iter().flatten().copied().chain([yv]);
                (Some(lines().fold(f64::INFINITY, f64::min)), Some(lines().fold(f64::NEG_INFINITY, f64::max)))
            } else {
                (None, None)
            };
            pts.push(CurveSamplePoint { x: xv, y: yv, ci_lower: ci_lo, ci_upper: ci_hi, pred_lower: None, pred_upper: None });
        }
        out.fitted_curves.push(FittedCurveOverlay {
            data_set_index: 0,
            equation_id: String::from("passing_bablok"),
            converged: true,
            ambiguous: false,
            points: pts,
        });
    }

    out.checklist.push(checklist_item(
        "Linearity assumption (Passing-Bablok CUSUM)",
        if res.linearity_passed { ChecklistStatus::Info } else { ChecklistStatus::Warn },
        Some(format!(
            "H = {}, z_H = {}, {}",
            curvebook_math::format_adaptive_scalar(res.cusum_h, 4),
            curvebook_math::format_adaptive_scalar(res.cusum_statistic, 4),
            crate::format_checklist_p_clause("P", res.cusum_p_value)
        )),
        if res.linearity_passed {
            "No violation detected by the CUSUM linearity test. The scatter and residual plots show departures the test may miss."
        } else {
            "CUSUM test suggests a departure from linearity between the two methods; inspect the scatter and residual plots because Passing-Bablok linear parameters may misrepresent nonlinear bias."
        },
    ));
    out.checklist.push(checklist_item(
        "Method equivalence against Y = X",
        ChecklistStatus::Info,
        Some(format!(
            "slope = {}, intercept = {}",
            curvebook_math::format_adaptive_scalar(res.slope, 4),
            curvebook_math::format_adaptive_scalar(res.intercept, 4)
        )),
        if prop_check == IdentityCheck::Excludes || sys_check == IdentityCheck::Excludes {
            "At least one confidence interval excludes the identity line (slope != 1 or intercept != 0), indicating method bias."
        } else if prop_check == IdentityCheck::Unavailable || sys_check == IdentityCheck::Unavailable {
            "Exact linear fit (zero pairwise slope dispersion): rank-based confidence intervals are unavailable; no statistical conclusion on proportional or constant systematic bias."
        } else if prop_check == IdentityCheck::Unbounded || sys_check == IdentityCheck::Unbounded {
            "At least one confidence interval is unbounded; no conclusion on proportional or constant systematic bias."
        } else {
            "Slope CI includes 1 and intercept CI includes 0, indicating no evidence of proportional or constant systematic bias."
        },
    ));
    if res.slope_ci_clamped {
        out.checklist.push(checklist_item(
            "Sample size for rank confidence interval",
            ChecklistStatus::Warn,
            Some(format!("n = {}, N = {} valid slopes", res.n, res.valid_slopes)),
            "Sample size is too small for the requested exact rank-based confidence width; CI endpoints were clamped to observed extreme slopes.",
        ));
    }

    out.observation_accounting = Some(accounting);
    append_listwise_filtered_checklist_and_footnote(&mut out, "Passing-Bablok regression", skipped_rows, xs.len());
    append_ignored_text_checklist_and_footnote(&mut out, "Passing-Bablok regression", &ignored_non_numeric);
    sanitize_result_sheet_floats(&mut out)?;
    Ok(out)
}
