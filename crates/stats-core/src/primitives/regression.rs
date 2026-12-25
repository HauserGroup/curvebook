//! Pure collinearity (VIF) and profile-likelihood confidence bound primitives shared across
//! regression and survival engines.
//!
//! # References
//!
//! - Fox, J., & Monette, G. (1992). Generalized collinearity diagnostics. *Journal of the
//!   American Statistical Association*, 87(417), 178–183. `doi:10.2307/2290467`.
//! - Kutner, M. H., Nachtsheim, C. J., Neter, J., & Li, W. (2005). *Applied Linear Statistical
//!   Models* (5th ed.). McGraw-Hill/Irwin.
//! - Venzon, D. J., & Moolgavkar, S. H. (1988). A method for computing profile-likelihood-based
//!   confidence intervals. *Journal of the Royal Statistical Society, Series C (Applied
//!   Statistics)*, 37(1), 87–94. `doi:10.2307/2347496`.

use crate::error::StatsError;
use curvebook_math::SafeClamp;
use curvebook_math::linalg::{DenseMatrix, solve_linear_least_squares, svd};
use curvebook_math::roots::{RootOptions, brent_root};
use curvebook_math::sum::SummaryMoments;

/// Compute Variance Inflation Factors $\text{VIF}_j = 1 / (1 - R_j^2)$ for each column of design
/// matrix `x`, optionally using observation weights `weights` and skipping `aliased` columns
/// (Fox & Monette 1992; Kutner et al. 2005).
#[must_use]
pub fn compute_vifs(x: &DenseMatrix, weights: Option<&[f64]>, has_intercept: bool, aliased: &[bool]) -> Vec<Option<f64>> {
    let n = x.nrows();
    let p = x.ncols();
    let mut vifs = vec![None; p];
    let start = usize::from(has_intercept);
    let active_preds = (start..p).filter(|&c| !aliased.get(c).copied().unwrap_or(false)).count();
    if active_preds <= 1 {
        return vifs;
    }
    let weighted = match weights {
        Some(w) => {
            if w.len() != n || !w.iter().all(|&wi| wi.is_finite() && wi >= 0.0) {
                return vifs;
            }
            let w_sum: f64 = w.iter().sum();
            if !w_sum.is_finite() || w_sum <= 0.0 {
                return vifs;
            }
            let sw: Vec<f64> = w.iter().map(|&wi| wi.sqrt()).collect();
            Some((w, sw, w_sum))
        }
        None => None,
    };
    for (j, slot) in vifs.iter_mut().enumerate().skip(start) {
        if aliased.get(j).copied().unwrap_or(false) {
            continue;
        }
        let retained_cols: Vec<usize> = (0..p).filter(|&c| c != j && !aliased.get(c).copied().unwrap_or(false)).collect();
        if retained_cols.len() <= start {
            continue;
        }
        let extra_intercept = usize::from(!has_intercept);
        let xm_ncols = retained_cols.len() + extra_intercept;
        let mut target = Vec::with_capacity(n);
        let mut pred_cols = Vec::with_capacity(n * xm_ncols);
        let css = if let Some((w, ref sw, w_sum)) = weighted {
            let mean_j = w.iter().enumerate().map(|(r, &wr)| wr * x.get(r, j).unwrap_or(0.0)).sum::<f64>() / w_sum;
            let mut css_w = 0.0_f64;
            for r in 0..n {
                let xrj = x.get(r, j).unwrap_or(0.0);
                css_w += w[r] * (xrj - mean_j).powi(2);
                target.push(sw[r] * xrj);
                if !has_intercept {
                    pred_cols.push(sw[r]);
                }
                for &c in &retained_cols {
                    pred_cols.push(sw[r] * x.get(r, c).unwrap_or(0.0));
                }
            }
            css_w
        } else {
            for r in 0..n {
                target.push(x.get(r, j).unwrap_or(0.0));
                if !has_intercept {
                    pred_cols.push(1.0);
                }
                for &c in &retained_cols {
                    pred_cols.push(x.get(r, c).unwrap_or(0.0));
                }
            }
            let Ok(tm) = SummaryMoments::from_slice(&target) else { continue };
            tm.css
        };
        if css <= 0.0 {
            continue;
        }
        let Ok(xm) = DenseMatrix::from_row_major(n, xm_ncols, pred_cols) else { continue };
        if let Ok((sol, _)) = solve_linear_least_squares(&xm, &target) {
            let r2 = (1.0 - sol.rss / css).clamp_or_lo(0.0, 0.999_999_999);
            *slot = Some(1.0 / (1.0 - r2));
        }
    }
    vifs
}

/// Bracket and refine one endpoint (`dir = -1.0` for lower, `dir = 1.0` for upper) of a
/// Venzon–Moolgavkar (1988) profile-likelihood confidence interval via geometric step expansion
/// and bounded Brent root-finding.
pub fn solve_profile_ci_bound<F: FnMut(f64) -> Option<f64>>(
    b0: f64,
    se: f64,
    step_mult: f64,
    ll_max: f64,
    thresh: f64,
    dir: f64,
    mut eval_diff: F,
) -> f64 {
    let mut prev_x = b0;
    let mut prev_f = ll_max - thresh;
    let base_step = (step_mult * se).max(1e-12 * (1.0 + b0.abs()));
    let mut cur_step = base_step;
    let max_dist = (50.0 * se).max(20.0 * base_step);
    let brent_tol = 1e-10 * (se + b0.abs()).max(1e-12);
    let mut any_eval_ok = false;
    let mut last_eval_failed = false;
    for _ in 0..32 {
        let cand = prev_x + dir * cur_step;
        if (cand - b0).abs() > max_dist {
            return if !any_eval_ok {
                f64::NAN
            } else if dir < 0.0 {
                f64::NEG_INFINITY
            } else {
                f64::INFINITY
            };
        }
        let Some(fc) = eval_diff(cand) else {
            last_eval_failed = true;
            cur_step *= 0.5;
            if cur_step < 1e-10 * base_step {
                return f64::NAN;
            }
            continue;
        };
        any_eval_ok = true;
        last_eval_failed = false;
        if fc <= 0.0 {
            let (a, fa, b, fb) = if dir < 0.0 { (cand, fc, prev_x, prev_f) } else { (prev_x, prev_f, cand, fc) };
            let opts = RootOptions { rel_tol: 4.0 * f64::EPSILON, abs_tol: brent_tol, max_iters: 128 };
            return brent_root(
                |x| {
                    if x == a {
                        fa
                    } else if x == b {
                        fb
                    } else {
                        eval_diff(x).unwrap_or(f64::NAN)
                    }
                },
                a,
                b,
                opts,
            )
            .unwrap_or(f64::NAN);
        }
        prev_x = cand;
        prev_f = fc;
        cur_step *= 1.6;
    }
    if !any_eval_ok || last_eval_failed {
        return f64::NAN;
    }
    if dir < 0.0 { f64::NEG_INFINITY } else { f64::INFINITY }
}

/// Copy of `x` with every nonzero column scaled to unit length, or `None` when an entry is not finite.
fn with_unit_length_columns(x: &DenseMatrix) -> Result<Option<DenseMatrix>, StatsError> {
    let (n, p) = (x.nrows(), x.ncols());
    let mut data = x.as_slice().to_vec();
    if data.iter().any(|v| !v.is_finite()) {
        return Ok(None);
    }
    for col in 0..p {
        // Dividing by the largest entry first keeps the squares away from overflow and underflow.
        let peak = data.iter().skip(col).step_by(p).fold(0.0_f64, |m, v| m.max(v.abs()));
        if peak == 0.0 {
            continue;
        }
        data.iter_mut().skip(col).step_by(p).for_each(|v| *v /= peak);
        let norm = data.iter().skip(col).step_by(p).map(|v| v * v).sum::<f64>().sqrt();
        data.iter_mut().skip(col).step_by(p).for_each(|v| *v /= norm);
    }
    Ok(Some(DenseMatrix::from_row_major(n, p, data)?))
}

/// Verify that every column of `reduced_x` lies in the column space of `full_x` (CB-1624).
///
/// Uses an orthonormal basis for `col(full_x)` from its thin SVD, after scaling each column to unit
/// length so that predictor units cannot push a column below the rank tolerance (van der Sluis 1969,
/// *Numer. Math.*, 14, 14–23), and checks that the relative
/// orthogonal projection residual `||v - U_r U_r^T v||_2 / ||v||_2` does not exceed `1e-7`.
/// Returns `Ok(false)` when row counts differ or any reduced column has a non-trivial component
/// outside `col(full_x)`.
pub fn is_column_space_nested(full_x: &DenseMatrix, reduced_x: &DenseMatrix) -> Result<bool, StatsError> {
    let n = full_x.nrows();
    if n == 0 || reduced_x.nrows() != n {
        return Ok(false);
    }
    let p_red = reduced_x.ncols();
    if p_red == 0 {
        return Ok(true);
    }
    if full_x.ncols() == 0 {
        return Ok(reduced_x.as_slice().iter().all(|&v| v == 0.0));
    }
    let Some(full_unit) = with_unit_length_columns(full_x)? else { return Ok(false) };
    let Some(reduced_x) = with_unit_length_columns(reduced_x)? else { return Ok(false) };
    let svd_full = svd(&full_unit)?;
    let rank = svd_full.rank();
    let u = &svd_full.u;
    for col in 0..p_red {
        let mut proj = vec![0.0_f64; n];
        for k in 0..rank {
            let mut dot = 0.0_f64;
            for row in 0..n {
                dot += u.get(row, k).unwrap_or(0.0) * reduced_x.get(row, col).unwrap_or(0.0);
            }
            for (row, dst) in proj.iter_mut().enumerate() {
                *dst += dot * u.get(row, k).unwrap_or(0.0);
            }
        }
        let mut resid_sq = 0.0_f64;
        for (row, &pj) in proj.iter().enumerate() {
            let diff = reduced_x.get(row, col).unwrap_or(0.0) - pj;
            resid_sq += diff * diff;
        }
        // Columns have unit length, or are zero and leave no residual.
        if resid_sq.sqrt() > 1e-7 {
            return Ok(false);
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use curvebook_math::linalg::DenseMatrix;

    use super::{compute_vifs, is_column_space_nested, solve_profile_ci_bound};

    #[test]
    fn column_space_nesting_does_not_depend_on_predictor_units() {
        for unit in [1e-8, 1.0, 1e8] {
            let powers = |p: usize| DenseMatrix::from_fn(12, p, |r, c| ((r + 1) as f64 * unit).powi(c as i32)).expect("design");
            assert!(is_column_space_nested(&powers(3), &powers(2)).expect("svd"), "1 + x is nested in 1 + x + x^2 at unit {unit}");
            assert!(!is_column_space_nested(&powers(2), &powers(3)).expect("svd"), "1 + x + x^2 is not nested in 1 + x at unit {unit}");
        }
    }

    #[test]
    fn solve_profile_ci_bound_returns_nan_when_evaluations_fail() {
        // CB-1607: When every profile refit fails, the endpoint is not computable (NaN), not unbounded (+/-Inf).
        let lo = solve_profile_ci_bound(1.0, 0.5, 1.96, -10.0, -11.92, -1.0, |_| None);
        let hi = solve_profile_ci_bound(1.0, 0.5, 1.96, -10.0, -11.92, 1.0, |_| None);
        assert!(lo.is_nan(), "expected NaN lower bound when all profile evals fail, got {lo}");
        assert!(hi.is_nan(), "expected NaN upper bound when all profile evals fail, got {hi}");

        // Also NaN if the first evaluation succeeds and all subsequent halvings fail without crossing or reaching max_dist.
        let mut calls = 0_usize;
        let partial_hi = solve_profile_ci_bound(1.0, 0.5, 1.96, -10.0, -11.92, 1.0, |_| {
            calls += 1;
            if calls == 1 { Some(0.5) } else { None }
        });
        assert!(partial_hi.is_nan(), "expected NaN when search terminates on repeated eval failures, got {partial_hi}");

        // Genuinely flat likelihood above threshold all the way to max_dist still returns +/-Inf.
        let flat_lo = solve_profile_ci_bound(1.0, 0.5, 1.96, -10.0, -11.92, -1.0, |_| Some(1.0));
        let flat_hi = solve_profile_ci_bound(1.0, 0.5, 1.96, -10.0, -11.92, 1.0, |_| Some(1.0));
        assert_eq!(flat_lo, f64::NEG_INFINITY);
        assert_eq!(flat_hi, f64::INFINITY);
    }

    #[test]
    fn compute_vifs_and_solve_profile_ci_bound_match_analytical_identities() {
        // oracle: analytical orthogonal design matrix gives R_j^2 = 0 -> VIF = 1.0
        let x_orth = DenseMatrix::from_row_major(4, 3, vec![1.0, -1.0, -1.0, 1.0, -1.0, 1.0, 1.0, 1.0, -1.0, 1.0, 1.0, 1.0]).unwrap();
        let vifs = compute_vifs(&x_orth, None, true, &[false; 3]);
        assert_eq!(vifs[0], None);
        assert!((vifs[1].expect("vif1") - 1.0).abs() < 1e-12);
        assert!((vifs[2].expect("vif2") - 1.0).abs() < 1e-12);

        // oracle: analytical quadratic log-likelihood ll(x) = -0.5 * ((x - b0) / se)^2
        // crosses ll_max - 0.5 * z^2 at b0 +/- z * se.
        let (b0, se, z, ll_max) = (2.5, 0.4, 1.959_963_984_540_054, 0.0);
        let thresh = ll_max - 0.5 * z * z;
        let eval_diff = |x: f64| Some(-0.5 * ((x - b0) / se).powi(2) - thresh);
        let lo = solve_profile_ci_bound(b0, se, z, ll_max, thresh, -1.0, eval_diff);
        let hi = solve_profile_ci_bound(b0, se, z, ll_max, thresh, 1.0, eval_diff);
        assert!((lo - (b0 - z * se)).abs() < 1e-9);
        assert!((hi - (b0 + z * se)).abs() < 1e-9);
    }

    #[test]
    fn compute_vifs_rejects_short_oversized_negative_and_nonfinite_weights_without_panicking() {
        let x_orth = DenseMatrix::from_row_major(4, 3, vec![1.0, -1.0, -1.0, 1.0, -1.0, 1.0, 1.0, 1.0, -1.0, 1.0, 1.0, 1.0]).unwrap();
        // Short weights (previously panicked out-of-bounds).
        assert_eq!(compute_vifs(&x_orth, Some(&[1.0, 1.0]), true, &[false; 3]), vec![None; 3]);
        // Oversized weights.
        assert_eq!(compute_vifs(&x_orth, Some(&[1.0; 5]), true, &[false; 3]), vec![None; 3]);
        // Negative weight with positive sum (previously propagated NaN via sqrt).
        assert_eq!(compute_vifs(&x_orth, Some(&[-1.0, 2.0, 2.0, 2.0]), true, &[false; 3]), vec![None; 3]);
        // Non-finite weight.
        assert_eq!(compute_vifs(&x_orth, Some(&[1.0, f64::NAN, 1.0, 1.0]), true, &[false; 3]), vec![None; 3]);
        assert_eq!(compute_vifs(&x_orth, Some(&[1.0, f64::INFINITY, 1.0, 1.0]), true, &[false; 3]), vec![None; 3]);
        // Valid equal positive weights preserve orthogonal VIF = 1.0.
        let weighted = compute_vifs(&x_orth, Some(&[2.0, 2.0, 2.0, 2.0]), true, &[false; 3]);
        assert_eq!(weighted[0], None);
        assert!((weighted[1].expect("vif1") - 1.0).abs() < 1e-12);
        assert!((weighted[2].expect("vif2") - 1.0).abs() < 1e-12);
    }

    #[test]
    fn is_column_space_nested_distinguishes_nested_and_non_nested_designs() {
        let full = DenseMatrix::from_row_major(4, 2, vec![1.0, 0.0, 0.0, 1.0, 1.0, 1.0, 2.0, 1.0]).unwrap();
        let nested_sub = DenseMatrix::from_row_major(4, 1, vec![1.0, 2.0, 3.0, 4.0]).unwrap(); // col0 + 2*col1
        let non_nested = DenseMatrix::from_row_major(4, 1, vec![0.0, 0.0, 0.0, 1.0]).unwrap();
        assert!(super::is_column_space_nested(&full, &nested_sub).unwrap());
        assert!(!super::is_column_space_nested(&full, &non_nested).unwrap());
    }
}
