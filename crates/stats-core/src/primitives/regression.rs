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
use curvebook_math::sum::{NeumaierSum, SummaryMoments};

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

/// True when the constant vector `1` lies in `col(x)`—either explicitly as a constant column
/// or implicitly as an exact combination of columns (such as full-indicator factor encodings).
fn matrix_contains_constant(x: &DenseMatrix, x_unit: &DenseMatrix) -> Result<bool, StatsError> {
    let (n, p) = (x.nrows(), x.ncols());
    let data = x.as_slice();
    for col in 0..p {
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        let mut peak = 0.0_f64;
        for &v in data.iter().skip(col).step_by(p) {
            lo = lo.min(v);
            hi = hi.max(v);
            peak = peak.max(v.abs());
        }
        if peak > 0.0 && (hi - lo) <= 1.0e-14 * peak {
            return Ok(true);
        }
    }
    let svd_u = svd(x_unit)?;
    let rank = svd_u.rank();
    let c_val = 1.0 / (n as f64).sqrt();
    let mut proj = vec![0.0_f64; n];
    for k in 0..rank {
        let mut dot = NeumaierSum::new();
        for row in 0..n {
            dot.add(svd_u.u.get(row, k).unwrap_or(0.0) * c_val);
        }
        let d = dot.total();
        for (row, dst) in proj.iter_mut().enumerate() {
            *dst += d * svd_u.u.get(row, k).unwrap_or(0.0);
        }
    }
    let mut resid_sq = NeumaierSum::new();
    for &pj in &proj {
        let diff = c_val - pj;
        resid_sq.add(diff * diff);
    }
    // Tight `1e-12` tolerance detects exact implicit constants (e.g. `0 + g` factor indicators)
    // without mistaking a single uncentered `1e9`-offset predictor (residual ~1e-9) for an intercept.
    Ok(resid_sq.total().sqrt() <= 1.0e-12)
}

/// Build an orthonormal basis `(U, rank, kappa, has_const)` for `col(x)`.
///
/// When `1 in col(x)` (or `force_center` is set because `1 in col(full_x)`, using the exact
/// identity `1 in col(F) => (col(R) <= col(F) <=> col([1, R]) <= col(F))`), replaces `x` with
/// `[1, x_1 - mean(x_1), ..., x_p - mean(x_p)]` before column unit scaling so large predictor
/// offsets (such as timestamps around `1e9`) do not inflate the basis condition number or collapse
/// non-nested variation below the projection tolerance.
fn orthonormal_column_basis(x: &DenseMatrix, force_center: bool) -> Result<Option<(DenseMatrix, usize, f64, bool)>, StatsError> {
    let Some(x_unit) = with_unit_length_columns(x)? else { return Ok(None) };
    let has_const = force_center || matrix_contains_constant(x, &x_unit)?;
    let svd_res = if has_const {
        let (n, p) = (x.nrows(), x.ncols());
        let data = x.as_slice();
        let mut cols: Vec<Vec<f64>> = Vec::with_capacity(p + 1);
        cols.push(vec![1.0 / (n as f64).sqrt(); n]);
        for col in 0..p {
            let raw: Vec<f64> = data.iter().skip(col).step_by(p).copied().collect();
            let raw_peak = raw.iter().fold(0.0_f64, |m, v| m.max(v.abs()));
            if raw_peak == 0.0 {
                continue;
            }
            let mean = SummaryMoments::from_slice(&raw)?.mean;
            let mut centered: Vec<f64> = raw.iter().map(|&v| v - mean).collect();
            let peak = centered.iter().fold(0.0_f64, |m, v| m.max(v.abs()));
            // Skip columns that are constant up to rounding noise (`<= 1e-14 * raw_peak`), so
            // `1 + 1e-15 * noise` is not inflated into a spurious unit-length direction while
            // `1e9 + O(1)` shifted predictors (ratio ~1e-9) remain centered cleanly.
            if peak <= 1.0e-14 * raw_peak {
                continue;
            }
            for v in &mut centered {
                *v /= peak;
            }
            let norm = centered.iter().map(|v| v * v).sum::<f64>().sqrt();
            if norm > 0.0 {
                for v in &mut centered {
                    *v /= norm;
                }
                cols.push(centered);
            }
        }
        let n_cols = cols.len();
        let mut flat = Vec::with_capacity(n * n_cols);
        for row in 0..n {
            for c in &cols {
                flat.push(c[row]);
            }
        }
        svd(&DenseMatrix::from_row_major(n, n_cols, flat)?)?
    } else {
        svd(&x_unit)?
    };
    let rank = svd_res.rank();
    let kappa = if rank == 0 {
        1.0
    } else {
        let s_max = svd_res.singular_values[0];
        let s_min = svd_res.singular_values[rank - 1];
        if s_min > 0.0 && (s_max / s_min).is_finite() { s_max / s_min } else { 1.0 }
    };
    Ok(Some((svd_res.u, rank, kappa, has_const)))
}

/// Verify that every column of `reduced_x` lies in the column space of `full_x` (CB-1624).
///
/// Computes orthonormal bases for both `col(full_x)` and `col(reduced_x)` via thin SVD after
/// centering against `1` whenever `1 in col(full_x)` or `1 in col(reduced_x)` and scaling columns
/// to unit length (van der Sluis 1969, *Numer. Math.*, 14, 14–23; Golub & Van Loan 2013, §5.5.4),
/// so neither predictor units nor large constant offsets (~1e9) mask non-nested components or
/// destabilize rank/projection tests. Checks `rank(reduced_x) <= rank(full_x)` and that every basis
/// vector of `col(reduced_x)` has orthogonal residual `||u - U_F U_F^T u||_2` within a
/// condition-aware tolerance. Returns `Ok(false)` when row counts differ, any entry is non-finite,
/// or any reduced direction has a non-trivial component outside `col(full_x)`.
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
    let Some((u_full, rank_full, kappa_full, full_has_const)) = orthonormal_column_basis(full_x, false)? else { return Ok(false) };
    let Some((u_red, rank_red, _, _)) = orthonormal_column_basis(reduced_x, full_has_const)? else { return Ok(false) };
    if rank_red == 0 {
        return Ok(true);
    }
    if rank_red > rank_full {
        return Ok(false);
    }
    let tol = (1000.0 * (n.max(full_x.ncols()) as f64) * f64::EPSILON * kappa_full).clamp_or_lo(1.0e-11, 1.0e-7);
    for col in 0..rank_red {
        let mut proj = vec![0.0_f64; n];
        for k in 0..rank_full {
            let mut dot = NeumaierSum::new();
            for row in 0..n {
                dot.add(u_full.get(row, k).unwrap_or(0.0) * u_red.get(row, col).unwrap_or(0.0));
            }
            let d = dot.total();
            for (row, dst) in proj.iter_mut().enumerate() {
                *dst += d * u_full.get(row, k).unwrap_or(0.0);
            }
        }
        let mut resid_sq = NeumaierSum::new();
        for (row, &pj) in proj.iter().enumerate() {
            let diff = u_red.get(row, col).unwrap_or(0.0) - pj;
            resid_sq.add(diff * diff);
        }
        if resid_sq.total().sqrt() > tol {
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

    #[test]
    fn issue_647_nested_model_check_resists_1e9_offsets() {
        // oracle: exact linear-algebra subspace inclusion col(R) <= col(F) is invariant to 1e9 shifts.
        let n = 12_usize;
        let x1: Vec<f64> = (1..=n).map(|i| 1.0e9 + (i as f64)).collect();
        let x2: Vec<f64> = [5.0, 1.0, 8.0, 2.0, 9.0, 3.0, 7.0, 4.0, 6.0, 12.0, 10.0, 11.0].into_iter().map(|v| 1.0e9 + v).collect();
        let z: Vec<f64> = (0..n).map(|i| ((i * 7 + 3) % 11) as f64).collect();

        // 1. With intercept: non-nested 1e9-offset predictors must return false, nested must return true.
        let full_int = DenseMatrix::from_fn(n, 3, |r, c| match c {
            0 => 1.0,
            1 => x1[r],
            _ => z[r],
        })
        .unwrap();
        let red_int_non_nested = DenseMatrix::from_fn(n, 2, |r, c| if c == 0 { 1.0 } else { x2[r] }).unwrap();
        let red_int_nested = DenseMatrix::from_fn(n, 2, |r, c| if c == 0 { 1.0 } else { x1[r] }).unwrap();
        let intercept_only = DenseMatrix::from_fn(n, 1, |_, _| 1.0).unwrap();

        assert!(!is_column_space_nested(&full_int, &red_int_non_nested).unwrap(), "[1, 1e9+x2] is not nested in [1, 1e9+x1, z]");
        assert!(!is_column_space_nested(&intercept_only, &red_int_non_nested).unwrap(), "[1, 1e9+x2] is not nested in [1]");
        assert!(is_column_space_nested(&full_int, &red_int_nested).unwrap(), "[1, 1e9+x1] is nested in [1, 1e9+x1, z]");

        // 2. Implicit constant via factor indicators (`0 + g + (1e9 + x1)`).
        let full_factor = DenseMatrix::from_fn(n, 3, |r, c| match c {
            0 => f64::from(u8::from(r < n / 2)),
            1 => f64::from(u8::from(r >= n / 2)),
            _ => x1[r],
        })
        .unwrap();
        assert!(!is_column_space_nested(&full_factor, &red_int_non_nested).unwrap(), "[1, 1e9+x2] is not nested in [g0, g1, 1e9+x1]");
        assert!(is_column_space_nested(&full_factor, &red_int_nested).unwrap(), "[1, 1e9+x1] is nested in [g0, g1, 1e9+x1]");

        // 3. Without intercept in reduced or either design.
        let red_noint_non_nested = DenseMatrix::from_fn(n, 1, |r, _| x2[r]).unwrap();
        let red_noint_nested = DenseMatrix::from_fn(n, 1, |r, _| x1[r]).unwrap();
        let full_noint = DenseMatrix::from_fn(n, 2, |r, c| if c == 0 { x1[r] } else { z[r] }).unwrap();
        assert!(!is_column_space_nested(&full_int, &red_noint_non_nested).unwrap(), "[1e9+x2] is not nested in [1, 1e9+x1, z]");
        assert!(is_column_space_nested(&full_int, &red_noint_nested).unwrap(), "[1e9+x1] is nested in [1, 1e9+x1, z]");
        assert!(!is_column_space_nested(&full_noint, &red_noint_non_nested).unwrap(), "[1e9+x2] is not nested in [1e9+x1, z]");
        assert!(is_column_space_nested(&full_noint, &red_noint_nested).unwrap(), "[1e9+x1] is nested in [1e9+x1, z]");

        // 4. Nearly-constant column (~1e-15 noise) must not inflate rank to a unit noise vector.
        let noisy_const = DenseMatrix::from_fn(n, 1, |r, _| 1.0 + 1.0e-15 * ((r as f64) - 5.5)).unwrap();
        assert!(is_column_space_nested(&full_int, &noisy_const).unwrap(), "[1 + 1e-15*noise] must stay nested in [1, 1e9+x1, z]");
        assert!(is_column_space_nested(&intercept_only, &noisy_const).unwrap(), "[1 + 1e-15*noise] must stay nested in [1]");

        // 5. No-intercept 1e9-offset reduced_x against ill-conditioned / large-n intercept full_x
        //    must still be rejected (centering R against 1 whenever 1 in col(F) keeps residual O(1)).
        let full_poly = DenseMatrix::from_fn(n, 5, |r, c| ((r + 1) as f64).powi(c as i32)).unwrap();
        let x2_unit: Vec<f64> = [0.4, 0.1, 0.8, 0.2, 0.9, 0.3, 0.7, 0.0, 0.6, 1.0, 0.5, 0.25].into_iter().map(|v| 1.0e9 + v).collect();
        let red_noint_small_var = DenseMatrix::from_fn(n, 1, |r, _| x2_unit[r]).unwrap();
        assert!(
            !is_column_space_nested(&full_poly, &red_noint_small_var).unwrap(),
            "[1e9 + unit_x2] must not be reported nested in ill-conditioned intercept polynomial design"
        );

        // 6. Degenerate inputs (NaN, Inf, zero columns, mismatched rows).
        let nan_mat = DenseMatrix::from_row_major(n, 1, vec![f64::NAN; n]).unwrap();
        let inf_mat = DenseMatrix::from_row_major(n, 1, vec![f64::INFINITY; n]).unwrap();
        let zero_mat = DenseMatrix::from_row_major(n, 1, vec![0.0; n]).unwrap();
        let short_mat = DenseMatrix::from_row_major(n - 1, 1, vec![1.0; n - 1]).unwrap();
        assert!(!is_column_space_nested(&full_int, &nan_mat).unwrap());
        assert!(!is_column_space_nested(&full_int, &inf_mat).unwrap());
        assert!(!is_column_space_nested(&full_int, &short_mat).unwrap());
        assert!(is_column_space_nested(&full_int, &zero_mat).unwrap());
    }
}
