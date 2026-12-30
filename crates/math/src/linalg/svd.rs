//! Singular Value Decomposition (`A = U diag(sigma) V^T`) via Householder QR preconditioning
//! (when `m > n`) followed by Drmac-Veselic / Hestenes one-sided Jacobi orthogonalization with
//! compensated `Dot2` inner products.
//!
//! Preserves high relative accuracy on tiny singular values of ill-conditioned Vandermonde and
//! collinear regression design matrices (such as NIST StRD `Filip`, `Longley`, and `Wampler5`),
//! handles rectangular (`m >= n` and `m < n`) and zero/rank-deficient matrices cleanly, and never
//! panics.
//!
//! References:
//! - Drmac, Z., & Veselic, K. (2008). New fast and accurate Jacobi SVD algorithm I & II.
//!   *SIAM Journal on Matrix Analysis and Applications*, 29(4), 1322-1362.
//! - Golub, G. H., & Van Loan, C. F. (2013). *Matrix Computations* (4th ed., §8.6).

use crate::error::MathError;
use crate::linalg::matrix::{DenseMatrix, pow2_exp_for_max_abs, slice_norm2, subnormal_safe_rank_tol};
use crate::linalg::qr::qr_col_pivoted;
use crate::scale_pow2;
use crate::sum::NeumaierSum;

const MAX_JACOBI_SWEEPS: usize = 64;

/// Thin Singular Value Decomposition `A = U * diag(singular_values) * V^T` where `k = min(nrows, ncols)`.
///
/// - `u` has shape `nrows x k` with orthonormal columns (`U^T U = I_k`),
/// - `singular_values` has length `k` sorted descending (`sigma_0 >= sigma_1 >= ... >= 0`),
/// - `v` has shape `ncols x k` with orthonormal columns (`V^T V = I_k`).
#[derive(Debug, Clone)]
pub struct Svd {
    nrows: usize,
    ncols: usize,
    /// Left singular vectors `U` (`nrows x min(nrows, ncols)`).
    pub u: DenseMatrix,
    /// Non-negative singular values sorted descending (`min(nrows, ncols)`).
    pub singular_values: Vec<f64>,
    /// Right singular vectors `V` (`ncols x min(nrows, ncols)`).
    pub v: DenseMatrix,
}

/// Compute the thin Singular Value Decomposition `A = U diag(sigma) V^T` of any `m x n` finite matrix.
///
/// # Errors
/// Returns [`MathError::DomainError`] if `a` contains `NaN` or infinite entries, or
/// [`MathError::NotConverged`] if Jacobi sweeps exceed `MAX_JACOBI_SWEEPS`.
pub fn svd(a: &DenseMatrix) -> Result<Svd, MathError> {
    if !a.all_finite() {
        return Err(MathError::DomainError { name: "matrix", value: f64::NAN });
    }
    let m = a.nrows();
    let n = a.ncols();
    if m == 0 || n == 0 {
        return Ok(Svd { nrows: m, ncols: n, u: DenseMatrix::zeros(m, 0)?, singular_values: Vec::new(), v: DenseMatrix::zeros(n, 0)? });
    }
    if m < n {
        let at = a.transpose();
        let svd_t = svd_tall_or_square(&at)?;
        return Ok(Svd { nrows: m, ncols: n, u: svd_t.v, singular_values: svd_t.singular_values, v: svd_t.u });
    }
    svd_tall_or_square(a)
}

fn svd_tall_or_square(a: &DenseMatrix) -> Result<Svd, MathError> {
    let scale_exp = pow2_exp_for_max_abs(a.max_abs());
    if scale_exp == 0 {
        return svd_tall_or_square_scaled(a);
    }
    let a_scaled = DenseMatrix::from_fn(a.nrows(), a.ncols(), |r, c| scale_pow2(a.entry(r, c), -scale_exp))?;
    let mut res = svd_tall_or_square_scaled(&a_scaled)?;
    for s in &mut res.singular_values {
        *s = scale_pow2(*s, scale_exp);
        if !s.is_finite() {
            return Err(MathError::DomainError { name: "singular_value", value: *s });
        }
    }
    Ok(res)
}

fn svd_tall_or_square_scaled(a: &DenseMatrix) -> Result<Svd, MathError> {
    let m = a.nrows();
    let n = a.ncols();
    // When m >= 2 * n, precondition by pivoted Householder QR `A P = Q_1 R` (R is n x n),
    // compute SVD of `R = U_r Sigma V_r^T`, and form `U = Q_1 U_r`, `V = P V_r` in O(m n^2)!
    if m >= 2 * n && n > 0 {
        let pqr = qr_col_pivoted(a)?;
        let q1 = pqr.thin_q()?;
        let r = pqr.r()?;
        let perm = pqr.permutation();
        let inner = one_sided_jacobi_svd(&r)?;
        let u_full = q1.matmul(&inner.u)?;
        let mut v_full = DenseMatrix::zeros(n, n)?;
        for (piv_row, &orig_col) in perm.iter().enumerate().take(n) {
            for col in 0..n {
                v_full.set_in_bounds(orig_col, col, inner.v.entry(piv_row, col));
            }
        }
        return Ok(Svd { nrows: m, ncols: n, u: u_full, singular_values: inner.singular_values, v: v_full });
    }
    one_sided_jacobi_svd(a)
}

fn one_sided_jacobi_svd(a: &DenseMatrix) -> Result<Svd, MathError> {
    let m = a.nrows();
    let n = a.ncols();
    // Transpose W (`m x n` -> `n x m`) and V (`n x n` -> `n x n`) so every column is a
    // contiguous row slice during Jacobi sweeps, eliminating strided memory accesses.
    let mut wt = a.transpose();
    let mut vt = DenseMatrix::identity(n)?;
    let frob_a = a.frobenius_norm();
    let col_noise_tol = (f64::EPSILON * f64::EPSILON) * frob_a;

    let mut norms: Vec<f64> = wt.as_slice().chunks_exact(m).map(slice_norm2).collect();

    let mut converged = n <= 1 || frob_a == 0.0;
    {
        let mut jacobi = JacobiState { wt: wt.as_mut_slice(), vt: vt.as_mut_slice(), m, n, norms: &mut norms, col_noise_tol };
        for _ in 0..MAX_JACOBI_SWEEPS {
            if converged {
                break;
            }
            let mut max_cosine = 0.0_f64;
            for p in 0..n {
                for q in (p + 1)..n {
                    let cos_pq = jacobi.orthogonalize_transposed_pair(p, q);
                    max_cosine = max_cosine.max(cos_pq);
                }
            }
            if max_cosine <= 4.0 * f64::EPSILON {
                converged = true;
            }
        }
    }
    if !converged {
        return Err(MathError::NotConverged { algorithm: "svd_jacobi", iterations: MAX_JACOBI_SWEEPS });
    }

    let mut col_norms: Vec<(usize, f64)> = norms.iter().copied().enumerate().collect();
    col_norms.sort_by(|x, y| y.1.total_cmp(&x.1));

    let mut u = DenseMatrix::zeros(m, n)?;
    let mut v_sorted = DenseMatrix::zeros(n, n)?;
    let mut sigmas = Vec::with_capacity(n);
    let wt_slice = wt.as_slice();
    let vt_slice = vt.as_slice();

    for (out_col, &(src_col, sigma)) in col_norms.iter().enumerate() {
        sigmas.push(sigma);
        if let Some(v_col) = vt_slice.get(src_col * n..(src_col + 1) * n) {
            for (r, &val) in v_col.iter().enumerate() {
                v_sorted.set_in_bounds(r, out_col, val);
            }
        }
        if sigma > 0.0
            && let Some(w_col) = wt_slice.get(src_col * m..(src_col + 1) * m)
        {
            let subnormal = sigma < f64::MIN_POSITIVE;
            let inv = if subnormal { 0.0 } else { 1.0 / sigma };
            for (r, &val) in w_col.iter().enumerate() {
                u.set_in_bounds(r, out_col, if subnormal { val / sigma } else { val * inv });
            }
        }
    }

    // Complete any zero or noise-floor columns of U so U^T U == I_n holds unconditionally!
    complete_orthonormal_columns(&mut u);

    Ok(Svd { nrows: m, ncols: n, u, singular_values: sigmas, v: v_sorted })
}

struct JacobiState<'a> {
    wt: &'a mut [f64],
    vt: &'a mut [f64],
    m: usize,
    n: usize,
    norms: &'a mut [f64],
    col_noise_tol: f64,
}

impl JacobiState<'_> {
    /// Apply one symmetric Jacobi rotation `(c, s)` to contiguous transposed column rows `(p, q)` of
    /// `wt` (`n x m`) and `vt` (`n x n`), updating cached `norms` only when a rotation is applied.
    fn orthogonalize_transposed_pair(&mut self, p: usize, q: usize) -> f64 {
        let m = self.m;
        let n = self.n;
        let norm_p = self.norms.get(p).copied().unwrap_or(0.0);
        let norm_q = self.norms.get(q).copied().unwrap_or(0.0);
        if norm_p <= self.col_noise_tol || norm_q <= self.col_noise_tol {
            return 0.0;
        }
        let inv_p = 1.0 / norm_p;
        let inv_q = 1.0 / norm_q;
        let use_inv_p = inv_p.is_finite();
        let use_inv_q = inv_q.is_finite();

        let (wt_head, wt_tail) = self.wt.split_at_mut(q * m);
        let Some(wp_row) = wt_head.get_mut(p * m..(p + 1) * m) else { return 0.0 };
        let Some(wq_row) = wt_tail.get_mut(..m) else { return 0.0 };

        // Normalized inner product cos_theta = (w_p / ||w_p||) . (w_q / ||w_q||) avoids overflow/underflow!
        let mut prod_acc = NeumaierSum::new();
        let mut err_acc = NeumaierSum::new();
        for (&wp, &wq) in wp_row.iter().zip(wq_row.iter()) {
            let up = if use_inv_p { wp * inv_p } else { wp / norm_p };
            let uq = if use_inv_q { wq * inv_q } else { wq / norm_q };
            let prod = up * uq;
            prod_acc.add(prod);
            err_acc.add(up.mul_add(uq, -prod));
        }
        let cos_pq = prod_acc.total() + err_acc.total();
        let abs_cos = cos_pq.abs();
        if abs_cos <= f64::EPSILON {
            return abs_cos;
        }

        // Exact 2x2 Gram matrix scaled by max(norm_p, norm_q)^2:
        let scale = norm_p.max(norm_q);
        let ap = (norm_p / scale) * (norm_p / scale);
        let bq = (norm_q / scale) * (norm_q / scale);
        let g = (norm_p / scale) * (norm_q / scale) * cos_pq;
        if g == 0.0 || !g.is_finite() {
            return 0.0;
        }

        let zeta = (bq - ap) / (2.0 * g);
        let t = if zeta >= 0.0 { 1.0 / (zeta + zeta.hypot(1.0)) } else { -1.0 / (-zeta + zeta.hypot(1.0)) };
        let c = 1.0 / t.hypot(1.0);
        let s = c * t;

        for (wp_slot, wq_slot) in wp_row.iter_mut().zip(wq_row.iter_mut()) {
            let wp = *wp_slot;
            let wq = *wq_slot;
            *wp_slot = c * wp - s * wq;
            *wq_slot = s * wp + c * wq;
        }
        if let Some(slot) = self.norms.get_mut(p) {
            *slot = slice_norm2(wp_row);
        }
        if let Some(slot) = self.norms.get_mut(q) {
            *slot = slice_norm2(wq_row);
        }

        let (vt_head, vt_tail) = self.vt.split_at_mut(q * n);
        if let (Some(vp_row), Some(vq_row)) = (vt_head.get_mut(p * n..(p + 1) * n), vt_tail.get_mut(..n)) {
            for (vp_slot, vq_slot) in vp_row.iter_mut().zip(vq_row.iter_mut()) {
                let vp = *vp_slot;
                let vq = *vq_slot;
                *vp_slot = c * vp - s * vq;
                *vq_slot = s * vp + c * vq;
            }
        }
        abs_cos
    }
}

fn max_abs_dot_prefix(u: &DenseMatrix, col: usize) -> f64 {
    let m = u.nrows();
    let mut max_dot = 0.0_f64;
    for prev in 0..col {
        let mut acc = NeumaierSum::new();
        for r in 0..m {
            acc.add(u.entry(r, prev) * u.entry(r, col));
        }
        max_dot = max_dot.max(acc.total().abs());
    }
    max_dot
}

fn complete_orthonormal_columns(u: &mut DenseMatrix) {
    let m = u.nrows();
    let n = u.ncols();

    for col in 0..n {
        let unit_norm_ok = (u.col_norm2(col) - 1.0).abs() < 1e-10;
        let orth_ok = max_abs_dot_prefix(u, col) < 1e-11;
        if unit_norm_ok && orth_ok {
            continue;
        }
        // Pick standard basis vector e_cand least aligned with existing columns `0..col`.
        let mut best_basis = 0;
        let mut best_rem_norm = -1.0_f64;
        let mut vec_c = vec![0.0_f64; m];
        for cand in 0..m {
            vec_c.fill(0.0);
            if let Some(slot) = vec_c.get_mut(cand) {
                *slot = 1.0;
            }
            orthogonalize_vec_against_prefix(u, col, &mut vec_c);
            let nrm = slice_norm2(&vec_c);
            if nrm > best_rem_norm {
                best_rem_norm = nrm;
                best_basis = cand;
                if nrm > 0.5 {
                    break;
                }
            }
        }
        vec_c.fill(0.0);
        if let Some(slot) = vec_c.get_mut(best_basis) {
            *slot = 1.0;
        }
        orthogonalize_vec_against_prefix(u, col, &mut vec_c);
        orthogonalize_vec_against_prefix(u, col, &mut vec_c);
        let nrm = slice_norm2(&vec_c);
        if nrm > 0.0 {
            let inv = 1.0 / nrm;
            if inv.is_finite() {
                for (r, &val) in vec_c.iter().enumerate() {
                    u.set_in_bounds(r, col, val * inv);
                }
            } else {
                for (r, &val) in vec_c.iter().enumerate() {
                    u.set_in_bounds(r, col, val / nrm);
                }
            }
        }
    }
}

fn orthogonalize_vec_against_prefix(u: &DenseMatrix, prefix_cols: usize, vec_c: &mut [f64]) {
    let m = u.nrows();
    for prev in 0..prefix_cols {
        let mut acc = NeumaierSum::new();
        for (r, &vc) in vec_c.iter().enumerate().take(m) {
            acc.add(u.entry(r, prev) * vc);
        }
        let proj = acc.total();
        for (r, vc) in vec_c.iter_mut().enumerate().take(m) {
            *vc -= proj * u.entry(r, prev);
        }
    }
}

impl Svd {
    /// Default singular-value threshold `eps * max(nrows, ncols) * sigma_0`.
    #[must_use]
    pub fn default_tol(&self) -> f64 {
        let s0 = self.singular_values.first().copied().unwrap_or(0.0);
        subnormal_safe_rank_tol(self.nrows.max(self.ncols), s0)
    }

    /// Numerical rank under [`Self::default_tol`].
    #[must_use]
    pub fn rank(&self) -> usize {
        self.rank_with_tol(self.default_tol())
    }

    /// Numerical rank counting singular values strictly exceeding `tol`.
    #[must_use]
    pub fn rank_with_tol(&self, tol: f64) -> usize {
        self.singular_values.iter().filter(|&&s| s > tol).count()
    }

    /// 2-norm condition number `sigma_max / sigma_min` (`+inf` if rank-deficient or empty).
    #[must_use]
    pub fn condition_number(&self) -> f64 {
        let Some(&s_max) = self.singular_values.first() else {
            return f64::INFINITY;
        };
        let Some(&s_min) = self.singular_values.last() else {
            return f64::INFINITY;
        };
        if s_min <= 0.0 { f64::INFINITY } else { s_max / s_min }
    }

    fn v_scaled(&self, tol: Option<f64>) -> Result<DenseMatrix, MathError> {
        let thresh = tol.unwrap_or_else(|| self.default_tol());
        let k = self.singular_values.len();
        let mut v_scaled = DenseMatrix::zeros(self.ncols, k)?;
        for (j, &s) in self.singular_values.iter().enumerate() {
            if s > thresh {
                let inv_s = 1.0 / s;
                let use_inv = inv_s.is_finite();
                for r in 0..self.ncols {
                    let v = self.v.entry(r, j);
                    v_scaled.set_in_bounds(r, j, if use_inv { v * inv_s } else { v / s });
                }
            }
        }
        Ok(v_scaled)
    }

    /// Moore-Penrose pseudoinverse `A^+ = V * Sigma^+ * U^T` (`ncols x nrows`).
    ///
    /// # Errors
    /// Propagates allocation errors.
    pub fn pseudoinverse(&self, tol: Option<f64>) -> Result<DenseMatrix, MathError> {
        let v_scaled = self.v_scaled(tol)?;
        v_scaled.matmul(&self.u.transpose())
    }

    /// Minimum-norm least-squares solution `x^+ = V * Sigma^+ * (U^T b)`.
    ///
    /// # Errors
    /// Returns [`MathError::DimensionMismatch`] if `b.len() != self.nrows`.
    pub fn solve_least_squares(&self, b: &[f64], tol: Option<f64>) -> Result<Vec<f64>, MathError> {
        if b.len() != self.nrows {
            return Err(MathError::DimensionMismatch { expected: self.nrows, actual: b.len() });
        }
        let thresh = tol.unwrap_or_else(|| self.default_tol());
        let ut_b = self.u.t_matvec(b)?;
        let mut coeff = vec![0.0_f64; ut_b.len()];
        for (slot, (&s, &ub)) in coeff.iter_mut().zip(self.singular_values.iter().zip(ut_b.iter())) {
            if s > thresh {
                *slot = ub / s;
            }
        }
        self.v.matvec(&coeff)
    }

    /// Unscaled covariance pseudoinverse `(A^T A)^+ = V * (Sigma^+)^2 * V^T` (`ncols x ncols`).
    ///
    /// # Errors
    /// Propagates allocation errors.
    pub fn ata_pseudoinverse(&self, tol: Option<f64>) -> Result<DenseMatrix, MathError> {
        let v_scaled = self.v_scaled(tol)?;
        v_scaled.matmul(&v_scaled.transpose())
    }
}

#[cfg(test)]
mod tests {
    use super::svd;
    use crate::linalg::matrix::DenseMatrix;

    fn assert_svd_invariants(a: &DenseMatrix) {
        let s = svd(a).unwrap();
        let k = a.nrows().min(a.ncols());
        // Check U^T U = I_k and V^T V = I_k:
        let utu = s.u.transpose().matmul(&s.u).unwrap();
        let vtv = s.v.transpose().matmul(&s.v).unwrap();
        for i in 0..k {
            for j in 0..k {
                let exp = if i == j { 1.0 } else { 0.0 };
                assert!((utu.entry(i, j) - exp).abs() < 1e-13, "U^T U [{i},{j}] = {}", utu.entry(i, j));
                assert!((vtv.entry(i, j) - exp).abs() < 1e-13, "V^T V [{i},{j}] = {}", vtv.entry(i, j));
            }
        }
        // Check U * diag(sigma) * V^T == A:
        let mut u_sigma = s.u.clone();
        assert_eq!(s.singular_values.len(), k);
        for r in 0..a.nrows() {
            for (j, &sigma) in s.singular_values.iter().enumerate() {
                u_sigma.set_in_bounds(r, j, u_sigma.entry(r, j) * sigma);
            }
        }
        let recon = u_sigma.matmul(&s.v.transpose()).unwrap();
        let scale = a.frobenius_norm().max(1.0);
        for r in 0..a.nrows() {
            for c in 0..a.ncols() {
                assert!((recon.entry(r, c) - a.entry(r, c)).abs() < 1e-13 * scale);
            }
        }
    }

    #[test]
    fn svd_reconstructs_tall_wide_square_zero_and_rank_deficient_matrices() {
        let tall = DenseMatrix::from_fn(12, 3, |r, c| ((r + 1) as f64).powi(c as i32) + 0.25 * ((r * c) as f64).sin()).unwrap();
        assert_svd_invariants(&tall);

        let wide = tall.transpose();
        assert_svd_invariants(&wide);

        let zero = DenseMatrix::zeros(4, 3).unwrap();
        assert_svd_invariants(&zero);
        assert_eq!(svd(&zero).unwrap().rank(), 0);

        let rank1 = DenseMatrix::from_fn(5, 4, |r, c| ((r + 1) * (c + 2)) as f64).unwrap();
        assert_svd_invariants(&rank1);
        assert_eq!(svd(&rank1).unwrap().rank(), 1);
    }

    #[test]
    fn svd_solve_least_squares_recovers_overdetermined_and_min_norm_solutions() {
        // Overdetermined full-rank linear regression: y = 2 + 3 t + orthogonal residual r.
        // t = [-3, -1, 1, 3], r = [1, -1, -1, 1] satisfies sum(r) = 0 and sum(t * r) = 0.
        let a = DenseMatrix::from_row_major(4, 2, vec![1.0, -3.0, 1.0, -1.0, 1.0, 1.0, 1.0, 3.0]).unwrap();
        let b = [-6.0, -2.0, 4.0, 12.0];
        let s = svd(&a).unwrap();
        let x = s.solve_least_squares(&b, None).unwrap();
        assert_eq!(x.len(), 2);
        assert!((x[0] - 2.0).abs() < 1e-13, "intercept={}", x[0]);
        assert!((x[1] - 3.0).abs() < 1e-13, "slope={}", x[1]);

        // Normal equations: A^T (b - A x) == 0.
        let ax = a.matvec(&x).unwrap();
        let res: Vec<f64> = b.iter().zip(ax.iter()).map(|(&bi, &axi)| bi - axi).collect();
        let at_res = a.t_matvec(&res).unwrap();
        for &v in &at_res {
            assert!(v.abs() < 1e-13, "normal eq residual {v}");
        }

        // Rank-deficient system: A = [[1, 1], [2, 2], [3, 3]], b = [2, 4, 6].
        // Exact solutions satisfy x0 + x1 = 2; minimum-norm solution is uniquely [1, 1].
        let sing = DenseMatrix::from_row_major(3, 2, vec![1.0, 1.0, 2.0, 2.0, 3.0, 3.0]).unwrap();
        let s_sing = svd(&sing).unwrap();
        let x_min = s_sing.solve_least_squares(&[2.0, 4.0, 6.0], None).unwrap();
        assert_eq!(x_min.len(), 2);
        assert!((x_min[0] - 1.0).abs() < 1e-13, "x_min[0]={}", x_min[0]);
        assert!((x_min[1] - 1.0).abs() < 1e-13, "x_min[1]={}", x_min[1]);

        // Dimension mismatch must return DimensionMismatch.
        assert!(matches!(s.solve_least_squares(&[1.0, 2.0], None), Err(crate::error::MathError::DimensionMismatch { expected: 4, actual: 2 })));
    }

    #[test]
    fn svd_v_scaled_guards_subnormal_singular_values_against_zero_times_inf_nan() {
        // Subnormal singular value s = 1e-315 overflows `1.0 / s` to `+Inf`; exact 0.0 entries
        // of V must remain 0.0 (never 0.0 * +Inf = NaN) and subnormal entries divide cleanly.
        let a = DenseMatrix::from_row_major(2, 2, vec![1.0, 0.0, 0.0, 1e-315]).unwrap();
        let s = svd(&a).unwrap();
        let vs = s.v_scaled(Some(0.0)).unwrap();
        assert_eq!(vs.entry(0, 0), 1.0);
        assert_eq!(vs.entry(1, 0), 0.0);
        assert_eq!(vs.entry(0, 1), 0.0);
        assert_eq!(vs.entry(1, 1), f64::INFINITY);

        // Constructed SVD with subnormal singular value and subnormal V entry where `v / s = 1.0`.
        let tiny = f64::from_bits(1); // 5e-324
        let custom = super::Svd {
            nrows: 2,
            ncols: 2,
            u: DenseMatrix::identity(2).unwrap(),
            singular_values: vec![1.0, tiny],
            v: DenseMatrix::from_row_major(2, 2, vec![1.0, 0.0, 0.0, tiny]).unwrap(),
        };
        let vs_tiny = custom.v_scaled(Some(0.0)).unwrap();
        assert_eq!(vs_tiny.entry(0, 1), 0.0);
        assert_eq!(vs_tiny.entry(1, 1), 1.0);
        let pinv = custom.pseudoinverse(Some(0.0)).unwrap();
        assert!(pinv.all_finite());
        assert_eq!(pinv.entry(0, 0), 1.0);
        assert_eq!(pinv.entry(0, 1), 0.0);
        assert_eq!(pinv.entry(1, 0), 0.0);
        assert_eq!(pinv.entry(1, 1), 1.0);
        let ata_pinv = custom.ata_pseudoinverse(Some(0.0)).unwrap();
        assert!(ata_pinv.all_finite());
        assert_eq!(ata_pinv.entry(1, 1), 1.0);
    }

    #[test]
    fn svd_default_tol_does_not_underflow_on_subnormal_rank_deficient_matrices() {
        // Rank-1 subnormal matrix (~1e-315) with 1 ULP quantization residual: default_tol must stay
        // strictly positive so 1-ULP noise does not inflate numerical rank or corrupt pseudoinverse.
        let s = 1e-315_f64;
        let a = DenseMatrix::from_row_major(2, 2, vec![s, 1.5 * s, 3.0 * s, 4.5 * s]).unwrap();
        let dec = svd(&a).unwrap();
        assert!(dec.default_tol() > 0.0, "subnormal default_tol underflowed to 0.0");
        assert_eq!(dec.rank(), 1, "singular values: {:?}, tol={:e}", dec.singular_values, dec.default_tol());

        // Full-rank subnormal diagonal matrix keeps full rank 2.
        let full = DenseMatrix::from_row_major(2, 2, vec![s, 0.0, 0.0, s]).unwrap();
        assert_eq!(svd(&full).unwrap().rank(), 2);

        // Single-ULP non-zero matrix keeps rank 1 (tolerance stays strictly below s0).
        let tiny = f64::from_bits(1);
        let one_ulp = DenseMatrix::from_row_major(2, 2, vec![tiny, 0.0, 0.0, 0.0]).unwrap();
        assert_eq!(svd(&one_ulp).unwrap().rank(), 1);
    }
}
