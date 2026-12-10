//! Unpivoted and column-pivoted rank-revealing Householder QR factorizations (`A = Q R` and
//! `A P = Q R`), parameter covariance `(R^T R)^{-1}`, multicollinearity dependency metrics, and
//! equilibrated rank-safe linear least-squares solvers.
//!
//! Per `docs/implementation/statistics-implementation.md` §1.3, design matrices `X in R^{n x p}` use
//! column-pivoted Householder QR (`qr_col_pivoted`) with explicit rank-deficiency detection
//! `|R_{kk}| <= eps * max(n, p) * |R_{00}|`, falling back cleanly to SVD pseudoinverse or reporting
//! aliased columns rather than dividing by zero.
//!
//! References:
//! - Golub, G. H., & Van Loan, C. F. (2013). *Matrix Computations* (4th ed., §5.2 & §5.4.2).
//! - Bjorck, A. (1996). *Numerical Methods for Least Squares Problems*. SIAM.
//! - Bjorck, A. (1967). Iterative refinement of linear least squares solutions I. *BIT*, 7(4),
//!   257-278. `doi:10.1007/bf01939321`.

use crate::SafeClamp;
use crate::error::MathError;
use crate::linalg::matrix::{DenseMatrix, MAX_MATRIX_ELEMENTS, scale_pow2};
use crate::linalg::svd::svd;
use crate::sum::{NeumaierSum, sum_iter};

/// Compact Householder QR factorization `A P = Q R` (where `perm == 0..n` when unpivoted).
#[derive(Debug, Clone)]
pub struct PivotedQr {
    nrows: usize,
    ncols: usize,
    /// Compact storage: upper triangle is `R`; strict lower triangle in column `k` stores the tail
    /// `v[k+1..nrows]` of unit-leading (`v[k] = 1`) Householder vector `v_k`.
    factors: DenseMatrix,
    /// Scalar Householder weights `tau_k` (`I - tau_k v_k v_k^T`) for `k = 0..min(nrows, ncols)`.
    taus: Vec<f64>,
    /// Column permutation `P`: column `j` of `A P` corresponds to original column `perm[j]` of `A`.
    perm: Vec<usize>,
    /// Detected numerical rank under default threshold `eps * max(m, n) * max_k |R_{kk}|`.
    rank: usize,
    /// Whether column pivoting was enabled during factorization.
    pivoted: bool,
    /// Default diagonal tolerance `eps * max(m, n) * max_k |R_{kk}|`.
    default_tol: f64,
}

/// Structured output of a least-squares linear regression or Jacobian step solve `min_x ||A x - b||_2`.
#[derive(Debug, Clone, PartialEq)]
pub struct LeastSquaresSolution {
    /// Estimated parameter vector `x` (`ncols` elements).
    pub coefficients: Vec<f64>,
    /// Numerical rank of `A`.
    pub rank: usize,
    /// Original column indices (`0..ncols`) detected as collinear/aliased (`empty` when full rank).
    pub aliased_columns: Vec<usize>,
    /// Residual sum of squares `||b - A x||_2^2` computed via compensated summation.
    pub rss: f64,
    /// Degrees of freedom `nrows.saturating_sub(rank)`.
    pub df_residual: usize,
}

/// Compute unpivoted Householder QR factorization `A = Q R` (useful for damped Levenberg-Marquardt
/// augmented systems where column order is fixed).
///
/// # Errors
/// Returns [`MathError::DomainError`] if `a` contains `NaN` or infinite entries.
pub fn qr(a: &DenseMatrix) -> Result<PivotedQr, MathError> {
    factor_householder(a, false)
}

/// Compute rank-revealing column-pivoted Householder QR factorization `A P = Q R` with exact
/// compensated norm recomputation and explicit rank-deficiency threshold
/// `|R_{kk}| <= eps * max(m, n) * |R_{00}|`.
///
/// # Errors
/// Returns [`MathError::DomainError`] if `a` contains `NaN` or infinite entries.
pub fn qr_col_pivoted(a: &DenseMatrix) -> Result<PivotedQr, MathError> {
    factor_householder(a, true)
}

#[derive(Debug, Clone)]
struct HouseholderTrailingScratch {
    prod_acc: Vec<NeumaierSum>,
    err_acc: Vec<NeumaierSum>,
    dots: Vec<f64>,
}

impl HouseholderTrailingScratch {
    fn with_capacity(max_cols: usize) -> Self {
        Self { prod_acc: Vec::with_capacity(max_cols), err_acc: Vec::with_capacity(max_cols), dots: Vec::with_capacity(max_cols) }
    }
}

/// Reusable workspace for allocation-free repeated column-pivoted Householder QR factorizations
/// (`qr_col_pivoted_into`) and basic least-squares solves (`solve_basic_into`).
#[derive(Debug, Clone)]
pub struct PivotedQrWorkspace {
    nrows: usize,
    ncols: usize,
    factors: DenseMatrix,
    taus: Vec<f64>,
    perm: Vec<usize>,
    rank: usize,
    default_tol: f64,
    col_norms: Vec<f64>,
    orig_norms: Vec<f64>,
    trailing: HouseholderTrailingScratch,
    qtb: Vec<f64>,
    z_buf: Vec<f64>,
}

impl Default for PivotedQrWorkspace {
    fn default() -> Self {
        Self::new()
    }
}

/// Upper bound on per-dimension pre-allocation in [`PivotedQrWorkspace::with_capacity`].
/// Larger factorizations still grow dynamically up to [`MAX_MATRIX_ELEMENTS`].
const MAX_QR_WORKSPACE_PREALLOC_DIM: usize = 65_536;
/// Upper bound on element pre-allocation in [`PivotedQrWorkspace::with_capacity`].
const MAX_QR_WORKSPACE_PREALLOC_ELEMS: usize = 1 << 20;

impl PivotedQrWorkspace {
    /// Create an empty reusable QR workspace.
    #[must_use]
    pub fn new() -> Self {
        Self::with_capacity(0, 0)
    }

    /// Create a reusable QR workspace pre-sized for matrices up to `max_rows x max_cols`.
    #[must_use]
    pub fn with_capacity(max_rows: usize, max_cols: usize) -> Self {
        let r_cap = max_rows.min(MAX_QR_WORKSPACE_PREALLOC_DIM).min(MAX_MATRIX_ELEMENTS);
        let c_cap = max_cols.min(MAX_QR_WORKSPACE_PREALLOC_DIM).min(MAX_MATRIX_ELEMENTS);
        let cap_elems = max_rows.saturating_mul(max_cols).min(MAX_QR_WORKSPACE_PREALLOC_ELEMS).min(MAX_MATRIX_ELEMENTS);
        let factors = DenseMatrix::empty_with_capacity(cap_elems);
        let k_cap = r_cap.min(c_cap);
        Self {
            nrows: 0,
            ncols: 0,
            factors,
            taus: Vec::with_capacity(k_cap),
            perm: Vec::with_capacity(c_cap),
            rank: 0,
            default_tol: 0.0,
            col_norms: Vec::with_capacity(c_cap),
            orig_norms: Vec::with_capacity(c_cap),
            trailing: HouseholderTrailingScratch::with_capacity(c_cap),
            qtb: Vec::with_capacity(r_cap),
            z_buf: Vec::with_capacity(c_cap),
        }
    }

    /// Detected numerical rank of the most recently factored matrix.
    #[must_use]
    pub const fn rank(&self) -> usize {
        self.rank
    }

    /// Row count of the most recently factored matrix.
    #[must_use]
    pub const fn nrows(&self) -> usize {
        self.nrows
    }

    /// Column count of the most recently factored matrix.
    #[must_use]
    pub const fn ncols(&self) -> usize {
        self.ncols
    }

    /// Column permutation `P` of the most recently factored matrix.
    #[must_use]
    pub fn permutation(&self) -> &[usize] {
        &self.perm
    }

    /// Solve `min_x ||A x - b||_2` using the basic QR solution on non-aliased columns, writing
    /// the `ncols` solution coefficients into `out` without allocating when capacity suffices.
    ///
    /// # Errors
    /// Returns [`MathError::DimensionMismatch`] if `b.len() != self.nrows`.
    pub fn solve_basic_into(&mut self, b: &[f64], out: &mut Vec<f64>) -> Result<(), MathError> {
        if b.len() != self.nrows {
            return Err(MathError::DimensionMismatch { expected: self.nrows, actual: b.len() });
        }
        self.qtb.clear();
        self.qtb.extend_from_slice(b);
        for (k, &tau) in self.taus.iter().enumerate() {
            apply_reflector_compensated_raw(&self.factors, self.nrows, k, tau, &mut self.qtb);
        }
        let active_cols = self.rank;
        self.z_buf.clear();
        self.z_buf.resize(self.ncols, 0.0);
        for i in (0..active_cols).rev() {
            let diag = self.factors.entry(i, i);
            let mut acc = NeumaierSum::new();
            acc.add(self.qtb.get(i).copied().unwrap_or(0.0));
            for (j, &zj) in self.z_buf.iter().enumerate().take(active_cols).skip(i + 1) {
                acc.add(-self.factors.entry(i, j) * zj);
            }
            if let Some(slot) = self.z_buf.get_mut(i) {
                *slot = acc.total() / diag;
            }
        }
        out.clear();
        out.resize(self.ncols, 0.0);
        for (piv_idx, &orig_col) in self.perm.iter().enumerate() {
            let z_val = self.z_buf.get(piv_idx).copied().unwrap_or(0.0);
            if let Some(slot) = out.get_mut(orig_col) {
                *slot = z_val;
            }
        }
        Ok(())
    }
}

/// Compute rank-revealing column-pivoted Householder QR factorization `A P = Q R` from a row-major
/// `nrows x ncols` slice directly into a reusable [`PivotedQrWorkspace`].
///
/// Produces the same factorization and basic least-squares solution as [`qr_col_pivoted`] while
/// reusing heap allocations across repeated solves (e.g., sliding-window Savitzky–Golay fits).
///
/// # Errors
/// Returns [`MathError::DomainError`] if `row_major` contains non-finite entries, or
/// [`MathError::DimensionMismatch`] / [`MathError::InvalidParameter`] if dimensions are invalid.
pub fn qr_col_pivoted_into(nrows: usize, ncols: usize, row_major: &[f64], ws: &mut PivotedQrWorkspace) -> Result<(), MathError> {
    if !row_major.iter().all(|v| v.is_finite()) {
        return Err(MathError::DomainError { name: "matrix", value: f64::NAN });
    }
    ws.factors.copy_from_row_major(nrows, ncols, row_major)?;
    let m = nrows;
    let n = ncols;
    let k_max = m.min(n);
    ws.nrows = m;
    ws.ncols = n;

    ws.perm.clear();
    ws.perm.extend(0..n);
    ws.taus.clear();
    ws.taus.resize(k_max, 0.0);
    ws.col_norms.clear();
    ws.col_norms.extend((0..n).map(|c| ws.factors.col_norm2_from(c, 0)));
    ws.orig_norms.clear();
    ws.orig_norms.extend_from_slice(&ws.col_norms);

    for k in 0..k_max {
        let best_col = select_max_norm_column_cached(&ws.col_norms, k, n);
        if best_col != k {
            swap_matrix_columns(&mut ws.factors, k, best_col);
            ws.perm.swap(k, best_col);
            ws.col_norms.swap(k, best_col);
            ws.orig_norms.swap(k, best_col);
        }
        let tau = compute_householder_column(&mut ws.factors, k, m);
        if let Some(slot) = ws.taus.get_mut(k) {
            *slot = tau;
        }
        if tau != 0.0 && k + 1 < n {
            apply_householder_to_trailing(&mut ws.factors, k, m, n, tau, &mut ws.trailing);
        }
        if k + 1 < n {
            downdate_trailing_norms(&ws.factors, k, n, &mut ws.col_norms, &mut ws.orig_norms);
        }
    }

    let diag_raw = if k_max > 0 { ws.factors.entry(0, 0).abs() } else { 0.0 };
    let diag_scale = if diag_raw.is_finite() { diag_raw } else { f64::MAX };
    ws.default_tol = f64::EPSILON * (m.max(n) as f64) * diag_scale;
    ws.rank = count_rank(&ws.factors, k_max, ws.default_tol, true);
    Ok(())
}

fn factor_householder(a: &DenseMatrix, pivot_columns: bool) -> Result<PivotedQr, MathError> {
    if !a.all_finite() {
        return Err(MathError::DomainError { name: "matrix", value: f64::NAN });
    }
    let m = a.nrows();
    let n = a.ncols();
    let k_max = m.min(n);
    let mut work = a.clone();
    let mut perm: Vec<usize> = (0..n).collect();
    let mut taus = vec![0.0_f64; k_max];
    let mut col_norms: Vec<f64> = if pivot_columns { (0..n).map(|c| work.col_norm2_from(c, 0)).collect() } else { Vec::new() };
    let mut orig_norms = col_norms.clone();
    let mut scratch = HouseholderTrailingScratch::with_capacity(n);

    for (k, tau_slot) in taus.iter_mut().enumerate().take(k_max) {
        if pivot_columns {
            let best_col = select_max_norm_column_cached(&col_norms, k, n);
            if best_col != k {
                swap_matrix_columns(&mut work, k, best_col);
                perm.swap(k, best_col);
                col_norms.swap(k, best_col);
                orig_norms.swap(k, best_col);
            }
        }
        let tau = compute_householder_column(&mut work, k, m);
        *tau_slot = tau;
        if tau != 0.0 && k + 1 < n {
            apply_householder_to_trailing(&mut work, k, m, n, tau, &mut scratch);
        }
        if pivot_columns && k + 1 < n {
            downdate_trailing_norms(&work, k, n, &mut col_norms, &mut orig_norms);
        }
    }

    let diag_raw = if pivot_columns {
        if k_max > 0 { work.entry(0, 0).abs() } else { 0.0 }
    } else {
        (0..k_max).fold(0.0_f64, |acc, k| acc.max(work.entry(k, k).abs()))
    };
    let diag_scale = if diag_raw.is_finite() { diag_raw } else { f64::MAX };
    let default_tol = f64::EPSILON * (m.max(n) as f64) * diag_scale;
    let rank = count_rank(&work, k_max, default_tol, pivot_columns);

    Ok(PivotedQr { nrows: m, ncols: n, factors: work, taus, perm, rank, pivoted: pivot_columns, default_tol })
}

fn select_max_norm_column_cached(col_norms: &[f64], k: usize, n: usize) -> usize {
    let mut best_col = k;
    let mut best_norm = col_norms.get(k).copied().unwrap_or(0.0);
    for c in (k + 1)..n {
        let cand = col_norms.get(c).copied().unwrap_or(0.0);
        // Only swap when strictly larger beyond ULP rounding noise so exact/scaled duplicate
        // columns preserve left-to-right column order matching R `lm()` / LINPACK `dqrdc2`.
        if cand > best_norm * (1.0 + 16.0 * f64::EPSILON) {
            best_norm = cand;
            best_col = c;
        }
    }
    best_col
}

/// LAPACK `dgeqp3` norm downdating with exact recomputation upon severe cancellation.
fn downdate_trailing_norms(work: &DenseMatrix, k: usize, n: usize, col_norms: &mut [f64], orig_norms: &mut [f64]) {
    for c in (k + 1)..n {
        let old = col_norms.get(c).copied().unwrap_or(0.0);
        if old == 0.0 {
            continue;
        }
        let r_kc = work.entry(k, c).abs();
        let ratio = r_kc / old;
        let temp = (1.0 - ratio) * (1.0 + ratio);
        let orig = orig_norms.get(c).copied().unwrap_or(old);
        let rel = if orig > 0.0 { old / orig } else { 0.0 };
        let needs_recompute = !temp.is_finite() || temp <= 0.0 || temp * rel * rel <= 1e-8;
        if needs_recompute {
            let exact = work.col_norm2_from(c, k + 1);
            if let Some(slot) = col_norms.get_mut(c) {
                *slot = exact;
            }
            if let Some(slot) = orig_norms.get_mut(c) {
                *slot = exact;
            }
        } else if let Some(slot) = col_norms.get_mut(c) {
            *slot = old * temp.sqrt();
        }
    }
}

fn swap_matrix_columns(m: &mut DenseMatrix, c1: usize, c2: usize) {
    let rows = m.nrows();
    for r in 0..rows {
        let v1 = m.entry(r, c1);
        let v2 = m.entry(r, c2);
        m.set_in_bounds(r, c1, v2);
        m.set_in_bounds(r, c2, v1);
    }
}

/// Form Householder reflector `H_k = I - tau v v^T` (`v[k] = 1`) zeroing `work[k+1..m, k]`,
/// storing `-sign(alpha) * ||x||_2` in `work[k, k]` and `v[k+1..m]` in `work[k+1..m, k]`.
fn compute_householder_column(work: &mut DenseMatrix, k: usize, m: usize) -> f64 {
    if k + 1 >= m {
        return 0.0;
    }
    let mut col_max = 0.0_f64;
    for r in k..m {
        col_max = col_max.max(work.entry(r, k).abs());
    }
    if col_max == 0.0 || !col_max.is_finite() {
        return 0.0;
    }
    let subnormal_scale = col_max < f64::MIN_POSITIVE;
    let inv_max = if subnormal_scale { 0.0 } else { 1.0 / col_max };
    let scale_entry = |v: f64| if subnormal_scale { v / col_max } else { v * inv_max };

    let mut acc = NeumaierSum::new();
    for r in k..m {
        let u = scale_entry(work.entry(r, k));
        let sq = u * u;
        acc.add(sq);
        acc.add(u.mul_add(u, -sq));
    }
    let norm_s = acc.total().max(0.0).sqrt();
    if norm_s == 0.0 {
        return 0.0;
    }
    let alpha_s = scale_entry(work.entry(k, k));
    // Choose beta with opposite sign to alpha to avoid subtraction cancellation in `alpha - beta`.
    let beta_s = if alpha_s >= 0.0 { -norm_s } else { norm_s };
    let v0_s = alpha_s - beta_s;
    if v0_s == 0.0 {
        return 0.0;
    }
    let inv_v0_s = 1.0 / v0_s;
    for r in (k + 1)..m {
        let scaled = scale_entry(work.entry(r, k)) * inv_v0_s;
        work.set_in_bounds(r, k, scaled);
    }
    work.set_in_bounds(k, k, col_max * beta_s);
    (beta_s - alpha_s) / beta_s
}

fn apply_householder_to_trailing(work: &mut DenseMatrix, k: usize, m: usize, n: usize, tau: f64, scratch: &mut HouseholderTrailingScratch) {
    let trail_cols = n.saturating_sub(k + 1);
    if trail_cols == 0 || k >= m {
        return;
    }
    scratch.prod_acc.clear();
    scratch.prod_acc.resize(trail_cols, NeumaierSum::new());
    scratch.err_acc.clear();
    scratch.err_acc.resize(trail_cols, NeumaierSum::new());
    scratch.dots.clear();

    let data = work.as_mut_slice();
    let Some(rows_from_k) = data.get_mut(k * n..m * n) else {
        return;
    };
    let (row_k, trailing_rows) = rows_from_k.split_at_mut(n);

    if let Some(row_k_tail) = row_k.get((k + 1)..n) {
        for (acc, &v) in scratch.prod_acc.iter_mut().zip(row_k_tail.iter()) {
            acc.add(v);
        }
    }

    for row in trailing_rows.chunks_exact(n) {
        let vr = row.get(k).copied().unwrap_or(0.0);
        if vr == 0.0 {
            continue;
        }
        if let Some(row_tail) = row.get((k + 1)..n) {
            for ((prod_acc, err_acc), &xrc) in scratch.prod_acc.iter_mut().zip(scratch.err_acc.iter_mut()).zip(row_tail.iter()) {
                let p = vr * xrc;
                prod_acc.add(p);
                err_acc.add(vr.mul_add(xrc, -p));
            }
        }
    }

    for (prod_acc, err_acc) in scratch.prod_acc.iter().zip(scratch.err_acc.iter()) {
        scratch.dots.push(tau * (prod_acc.total() + err_acc.total()));
    }

    if let Some(row_k_tail) = row_k.get_mut((k + 1)..n) {
        for (x, &dot_val) in row_k_tail.iter_mut().zip(scratch.dots.iter()) {
            *x -= dot_val;
        }
    }

    for row in trailing_rows.chunks_exact_mut(n) {
        let vr = row.get(k).copied().unwrap_or(0.0);
        if vr == 0.0 {
            continue;
        }
        if let Some(row_tail) = row.get_mut((k + 1)..n) {
            for (x, &dot_val) in row_tail.iter_mut().zip(scratch.dots.iter()) {
                *x -= dot_val * vr;
            }
        }
    }
}

fn count_rank(factors: &DenseMatrix, k_max: usize, tol: f64, pivoted: bool) -> usize {
    if k_max == 0 {
        return 0;
    }
    if pivoted {
        if factors.entry(0, 0).abs() == 0.0 {
            return 0;
        }
        let mut r = 0;
        for k in 0..k_max {
            if factors.entry(k, k).abs() > tol {
                r += 1;
            } else {
                break;
            }
        }
        r
    } else {
        let mut r = 0;
        for k in 0..k_max {
            if factors.entry(k, k).abs() > tol {
                r += 1;
            }
        }
        r
    }
}

impl PivotedQr {
    /// Row count `m` of the factored matrix.
    #[must_use]
    pub const fn nrows(&self) -> usize {
        self.nrows
    }

    /// Column count `n` of the factored matrix.
    #[must_use]
    pub const fn ncols(&self) -> usize {
        self.ncols
    }

    /// Detected numerical rank under `|R_{kk}| > eps * max(m, n) * max_j |R_{jj}|`.
    #[must_use]
    pub const fn rank(&self) -> usize {
        self.rank
    }

    /// Default diagonal rank tolerance `eps * max(nrows, ncols) * |R_{00}|` (or `max_k |R_{kk}|` when unpivoted).
    #[must_use]
    pub const fn default_tol(&self) -> f64 {
        self.default_tol
    }

    /// Re-evaluate numerical rank with a caller-supplied diagonal tolerance `tol >= 0`.
    #[must_use]
    pub fn rank_with_tol(&self, tol: f64) -> usize {
        count_rank(&self.factors, self.nrows.min(self.ncols), tol, self.pivoted)
    }

    /// Whether `rank == min(nrows, ncols)`.
    #[must_use]
    pub fn is_full_rank(&self) -> bool {
        self.rank == self.nrows.min(self.ncols)
    }

    /// Column permutation `P` (`A[:, perm[j]]` is column `j` of `A P`).
    #[must_use]
    pub fn permutation(&self) -> &[usize] {
        &self.perm
    }

    /// Original column indices detected as linearly dependent / aliased (sorted).
    #[must_use]
    pub fn aliased_columns(&self) -> Vec<usize> {
        if self.pivoted {
            let mut cols: Vec<usize> = self.perm.get(self.rank..).unwrap_or(&[]).to_vec();
            cols.sort_unstable();
            cols
        } else {
            let k_max = self.nrows.min(self.ncols);
            let mut cols = Vec::new();
            for j in 0..self.ncols {
                if j >= k_max || self.factors.entry(j, j).abs() <= self.default_tol {
                    cols.push(j);
                }
            }
            cols
        }
    }

    /// Extract the thin upper-trapezoidal factor `R` (`min(m, n) x n`).
    ///
    /// # Errors
    /// Propagates allocation errors if dimensions are out of bounds.
    pub fn r(&self) -> Result<DenseMatrix, MathError> {
        let k = self.nrows.min(self.ncols);
        let mut r_mat = DenseMatrix::zeros(k, self.ncols)?;
        for i in 0..k {
            for j in i..self.ncols {
                r_mat.set_in_bounds(i, j, self.factors.entry(i, j));
            }
        }
        Ok(r_mat)
    }

    /// Materialize the thin orthonormal factor `Q_1` (`m x min(m, n)`, `Q_1^T Q_1 = I`).
    ///
    /// # Errors
    /// Propagates allocation errors.
    pub fn thin_q(&self) -> Result<DenseMatrix, MathError> {
        let k_max = self.nrows.min(self.ncols);
        let mut q = DenseMatrix::zeros(self.nrows, k_max)?;
        for i in 0..k_max {
            q.set_in_bounds(i, i, 1.0);
        }
        self.apply_q_left_in_place(&mut q)?;
        Ok(q)
    }

    /// Materialize the full orthogonal factor `Q` (`m x m`, `Q^T Q = Q Q^T = I_m`).
    ///
    /// # Errors
    /// Propagates allocation errors.
    pub fn full_q(&self) -> Result<DenseMatrix, MathError> {
        let mut q = DenseMatrix::identity(self.nrows)?;
        self.apply_q_left_in_place(&mut q)?;
        Ok(q)
    }

    fn apply_q_left_in_place(&self, mat: &mut DenseMatrix) -> Result<(), MathError> {
        if mat.nrows() != self.nrows {
            return Err(MathError::DimensionMismatch { expected: self.nrows, actual: mat.nrows() });
        }
        let cols = mat.ncols();
        if cols == 0 {
            return Ok(());
        }
        let mut accs = vec![NeumaierSum::new(); cols];
        let mut ws = Vec::with_capacity(cols);
        for (k, &tau) in self.taus.iter().enumerate().rev() {
            if tau == 0.0 {
                continue;
            }
            accs.fill(NeumaierSum::new());
            ws.clear();
            let data = mat.as_mut_slice();
            let Some(rows_from_k) = data.get_mut(k * cols..self.nrows * cols) else {
                continue;
            };
            let (row_k, trailing_rows) = rows_from_k.split_at_mut(cols);
            for (acc, &v) in accs.iter_mut().zip(row_k.iter()) {
                acc.add(v);
            }
            for (offset, row) in trailing_rows.chunks_exact(cols).enumerate() {
                let vr = self.factors.entry(k + 1 + offset, k);
                if vr == 0.0 {
                    continue;
                }
                for (acc, &v) in accs.iter_mut().zip(row.iter()) {
                    acc.add(vr * v);
                }
            }
            for acc in &accs {
                ws.push(tau * acc.total());
            }
            for (x, &w) in row_k.iter_mut().zip(ws.iter()) {
                *x -= w;
            }
            for (offset, row) in trailing_rows.chunks_exact_mut(cols).enumerate() {
                let vr = self.factors.entry(k + 1 + offset, k);
                if vr == 0.0 {
                    continue;
                }
                for (x, &w) in row.iter_mut().zip(ws.iter()) {
                    *x -= w * vr;
                }
            }
        }
        Ok(())
    }

    /// Apply the `k`-th Householder reflector `H_k = I - tau * v_k * v_k^T` in place to `vec`
    /// using compensated (`Dot2` FMA) inner-product accumulation.
    fn apply_reflector_compensated(&self, k: usize, tau: f64, vec: &mut [f64]) {
        apply_reflector_compensated_raw(&self.factors, self.nrows, k, tau, vec);
    }

    /// Compute `Q^T * b` (`m` elements) implicitly from the stored Householder vectors without
    /// allocating `m x m` `Q`.
    ///
    /// # Errors
    /// Returns [`MathError::DimensionMismatch`] if `b.len() != self.nrows`.
    pub fn apply_qt(&self, b: &[f64]) -> Result<Vec<f64>, MathError> {
        if b.len() != self.nrows {
            return Err(MathError::DimensionMismatch { expected: self.nrows, actual: b.len() });
        }
        let mut y = b.to_vec();
        for (k, &tau) in self.taus.iter().enumerate() {
            self.apply_reflector_compensated(k, tau, &mut y);
        }
        Ok(y)
    }

    /// Compute `Q * v` (`m` elements) implicitly from stored Householder reflectors.
    fn apply_q_vec(&self, v: &[f64]) -> Result<Vec<f64>, MathError> {
        if v.len() != self.nrows {
            return Err(MathError::DimensionMismatch { expected: self.nrows, actual: v.len() });
        }
        let mut out = v.to_vec();
        for (k, &tau) in self.taus.iter().enumerate().rev() {
            self.apply_reflector_compensated(k, tau, &mut out);
        }
        Ok(out)
    }

    /// Solve `R^T u = rhs` (`ncols` elements, full-rank `nrows >= ncols`).
    fn solve_rt_full(&self, rhs: &[f64]) -> Vec<f64> {
        let p = self.ncols;
        let mut u = vec![0.0_f64; p];
        for i in 0..p {
            let mut acc = NeumaierSum::new();
            acc.add(rhs.get(i).copied().unwrap_or(0.0));
            for (k, &uk) in u.iter().enumerate().take(i) {
                acc.add(-self.factors.entry(k, i) * uk);
            }
            if let Some(slot) = u.get_mut(i) {
                *slot = acc.total() / self.factors.entry(i, i);
            }
        }
        u
    }

    /// Solve `R w = rhs` (`ncols` elements, full-rank `nrows >= ncols`).
    fn solve_r_full(&self, rhs: &[f64]) -> Vec<f64> {
        let p = self.ncols;
        let mut w = vec![0.0_f64; p];
        for i in (0..p).rev() {
            let mut acc = NeumaierSum::new();
            acc.add(rhs.get(i).copied().unwrap_or(0.0));
            for (j, &wj) in w.iter().enumerate().take(p).skip(i + 1) {
                acc.add(-self.factors.entry(i, j) * wj);
            }
            if let Some(slot) = w.get_mut(i) {
                *slot = acc.total() / self.factors.entry(i, i);
            }
        }
        w
    }

    /// Solve `min_x ||A x - b||_2` using the basic QR solution on non-aliased columns
    /// (setting aliased columns to `0.0`).
    ///
    /// # Errors
    /// Returns [`MathError::DimensionMismatch`] if `b.len() != self.nrows`.
    pub fn solve_basic(&self, b: &[f64]) -> Result<Vec<f64>, MathError> {
        let qtb = self.apply_qt(b)?;
        let active_cols = if self.pivoted { self.rank } else { self.nrows.min(self.ncols) };
        let mut z = vec![0.0_f64; self.ncols];
        for i in (0..active_cols).rev() {
            let diag = self.factors.entry(i, i);
            if !self.pivoted && diag.abs() <= self.default_tol {
                continue;
            }
            let mut acc = NeumaierSum::new();
            acc.add(qtb.get(i).copied().unwrap_or(0.0));
            for (j, &zj) in z.iter().enumerate().take(active_cols).skip(i + 1) {
                acc.add(-self.factors.entry(i, j) * zj);
            }
            if let Some(slot) = z.get_mut(i) {
                *slot = acc.total() / diag;
            }
        }
        let mut x = vec![0.0_f64; self.ncols];
        for (piv_idx, &orig_col) in self.perm.iter().enumerate() {
            let z_val = z.get(piv_idx).copied().unwrap_or(0.0);
            if let Some(slot) = x.get_mut(orig_col) {
                *slot = z_val;
            }
        }
        Ok(x)
    }

    /// Compute the unscaled covariance inverse `(A^T A)^{-1} = P R^{-1} R^{-T} P^T` (`ncols x ncols`)
    /// directly via triangular back-substitution on `R` without forming `A^T A`.
    ///
    /// # Errors
    /// Returns [`MathError::SingularMatrix`] if `self.rank < self.ncols` or `nrows < ncols`.
    pub fn xtx_inverse(&self) -> Result<DenseMatrix, MathError> {
        self.unpermute_covariance(&self.inverse_r()?)
    }

    fn inverse_r(&self) -> Result<DenseMatrix, MathError> {
        if self.nrows < self.ncols || self.rank < self.ncols {
            return Err(MathError::SingularMatrix { rank: self.rank, expected_rank: self.ncols });
        }
        let p = self.ncols;
        let mut r_inv = DenseMatrix::zeros(p, p)?;
        for i in (0..p).rev() {
            let diag = self.factors.entry(i, i);
            r_inv.set_in_bounds(i, i, 1.0 / diag);
            for j in (i + 1)..p {
                let mut acc = NeumaierSum::new();
                for k in (i + 1)..=j {
                    acc.add(-self.factors.entry(i, k) * r_inv.entry(k, j));
                }
                r_inv.set_in_bounds(i, j, acc.total() / diag);
            }
        }
        Ok(r_inv)
    }

    fn unpermute_covariance(&self, r_inv: &DenseMatrix) -> Result<DenseMatrix, MathError> {
        // (R^T R)^{-1} = R^{-1} * R^{-T}, then unpermute rows and columns by `perm`.
        let rtr_inv_piv = r_inv.matmul(&r_inv.transpose())?;
        let mut unpermuted = DenseMatrix::zeros(self.ncols, self.ncols)?;
        for (i, &oi) in self.perm.iter().enumerate() {
            for (j, &oj) in self.perm.iter().enumerate() {
                unpermuted.set_in_bounds(oi, oj, rtr_inv_piv.entry(i, j));
            }
        }
        Ok(unpermuted)
    }
}

fn apply_reflector_compensated_raw(factors: &DenseMatrix, nrows: usize, k: usize, tau: f64, vec: &mut [f64]) {
    if tau == 0.0 {
        return;
    }
    let mut prod_acc = NeumaierSum::new();
    let mut err_acc = NeumaierSum::new();
    prod_acc.add(vec.get(k).copied().unwrap_or(0.0));
    for r in (k + 1)..nrows {
        let vr = factors.entry(r, k);
        let xr = vec.get(r).copied().unwrap_or(0.0);
        let p = vr * xr;
        prod_acc.add(p);
        err_acc.add(vr.mul_add(xr, -p));
    }
    let w = tau * (prod_acc.total() + err_acc.total());
    if let Some(xk) = vec.get_mut(k) {
        *xk -= w;
    }
    for r in (k + 1)..nrows {
        let vr = factors.entry(r, k);
        if let Some(xr) = vec.get_mut(r) {
            *xr -= w * vr;
        }
    }
}

#[derive(Clone, Copy)]
struct ColScale {
    exp2: i32,
    norm: f64,
}

fn equilibrate_columns(x: &DenseMatrix) -> Result<(Vec<ColScale>, DenseMatrix, DenseMatrix), MathError> {
    let n = x.nrows();
    let p = x.ncols();
    let mut scales = vec![ColScale { exp2: 0, norm: 1.0 }; p];
    let mut x_pow2 = DenseMatrix::zeros(n, p)?;
    let mut x_scaled = DenseMatrix::zeros(n, p)?;
    for (j, scale_slot) in scales.iter_mut().enumerate().take(p) {
        let mut col_max = 0.0_f64;
        for i in 0..n {
            col_max = col_max.max(x.entry(i, j).abs());
        }
        if col_max > 0.0 && col_max.is_finite() {
            let exp2 = (col_max.log2().floor() as i32).clamp_or_lo(-1060, 1020);
            for i in 0..n {
                x_pow2.set_in_bounds(i, j, scale_pow2(x.entry(i, j), -exp2));
            }
            let norm = x_pow2.col_norm2(j);
            if norm > 0.0 && norm.is_finite() {
                *scale_slot = ColScale { exp2, norm };
                let inv_norm = 1.0 / norm;
                for i in 0..n {
                    x_scaled.set_in_bounds(i, j, x_pow2.entry(i, j) * inv_norm);
                }
            }
        }
    }
    Ok((scales, x_pow2, x_scaled))
}

/// Compute nonlinear/linear regression parameter dependencies
/// `Dependency_k = 1 - 1 / ((A^T A)_{kk} * [(A^T A)^{-1}]_{kk})` in `[0, 1)`
/// per `docs/implementation/curve-fitting-implementation.md` §2.1.
///
/// # Errors
/// Returns [`MathError::SingularMatrix`] if `a` does not have full column rank.
pub fn parameter_dependencies(a: &DenseMatrix) -> Result<Vec<f64>, MathError> {
    let (_, _, a_scaled) = equilibrate_columns(a)?;
    let pqr = qr_col_pivoted(&a_scaled)?;
    let xtx_inv = pqr.xtx_inverse()?;
    let mut deps = Vec::with_capacity(a.ncols());
    for k in 0..a.ncols() {
        // Since each column of `a_scaled` has unit 2-norm, `(A_s^T A_s)_{kk} == 1`, so
        // `(A^T A)_{kk} * [(A^T A)^{-1}]_{kk} == [(A_s^T A_s)^{-1}]_{kk}` analytically without squaring!
        let prod = xtx_inv.entry(k, k);
        let dep = if prod <= 1.0 { 0.0 } else { (1.0 - 1.0 / prod).clamp_or_lo(0.0, 1.0) };
        deps.push(dep);
    }
    Ok(deps)
}

/// High-accuracy column-equilibrated linear least-squares solver `min_x ||X beta - y||_2`
/// (`statistics-implementation.md` §1.3):
/// 1. Equilibrates non-zero columns by Euclidean norm `D_j = ||X_{:, j}||_2` so multiscale / polynomial
///    Vandermonde design matrices (`Filip`, `Wampler1`-`Wampler5`) do not suffer artificial conditioning loss,
/// 2. Factors `X D^{-1}` via column-pivoted Householder QR (`qr_col_pivoted`) with one compensated
///    Bjorck residual-refinement solve when full rank. Refactors the preconditioned original
///    design to recover covariance precision when the QR rank is clear.
/// 3. Falls back cleanly to the basic QR solution on the `rank` retained columns (matched to SVD
///    rank) when rank-deficient or underdetermined, setting `aliased_columns` coefficients and
///    covariance rows/columns to `0.0` (matching `PivotedQr::solve_basic` and R `lm`).
///
/// Also returns the unscaled covariance factor `(X^T X)^+` (`p x p`) so parameter standard errors
/// `SE_j = sqrt(sigma^2 * cov_unscaled[j, j])` can be read directly without squaring `X^T X`.
///
/// # Errors
/// Returns an error on dimension mismatch or non-finite inputs.
pub fn solve_linear_least_squares(x: &DenseMatrix, y: &[f64]) -> Result<(LeastSquaresSolution, DenseMatrix), MathError> {
    if x.nrows() != y.len() {
        return Err(MathError::DimensionMismatch { expected: x.nrows(), actual: y.len() });
    }
    if !x.all_finite() {
        return Err(MathError::DomainError { name: "X", value: f64::NAN });
    }
    for &yi in y {
        if !yi.is_finite() {
            return Err(MathError::DomainError { name: "y", value: yi });
        }
    }

    let n = x.nrows();
    let p = x.ncols();
    if p == 0 {
        let rss = sum_iter(y.iter().map(|&v| v * v));
        return Ok((
            LeastSquaresSolution { coefficients: Vec::new(), rank: 0, aliased_columns: Vec::new(), rss, df_residual: n },
            DenseMatrix::zeros(0, 0)?,
        ));
    }

    // Column equilibration X_scaled[:, j] = X[:, j] / scale[j] factored into power-of-two + [1, sqrt(n)].
    let (scales, x_pow2, x_scaled) = equilibrate_columns(x)?;

    let pqr = qr_col_pivoted(&x_scaled)?;
    if pqr.rank() == p && n >= p {
        let r_inv = pqr.inverse_r()?;
        let cov_s = pqr.unpermute_covariance(&r_inv)?;
        if !is_borderline_singular_cov(&cov_s, pqr.default_tol, p) {
            let (beta_refined, rss_refined) = bjorck_refined_qr_solve(&x_pow2, y, &scales, &pqr)?;
            let max_scaled_diag = (0..p).fold(0.0_f64, |acc, i| acc.max(cov_s.entry(i, i).abs()));
            // Well-conditioned column-equilibrated designs (kappa <= 1e4) already have full
            // precision in `cov_s`; reserve the second `n x p` QR pass for ill-conditioned designs.
            let cov_u = if max_scaled_diag.is_finite() && max_scaled_diag <= 1e8 {
                unscale_covariance(&cov_s, &scales)?
            } else {
                refined_covariance(&x_pow2, &scales, &pqr, &r_inv)?
            };
            return Ok((
                LeastSquaresSolution { coefficients: beta_refined, rank: p, aliased_columns: Vec::new(), rss: rss_refined, df_residual: n - p },
                cov_u,
            ));
        }
        // Borderline near-singular R: verify via SVD so hidden Kahan-like collinearity cannot
        // slip through as full rank with an inflated covariance or mismatched df_residual.
        let svd_s = svd(&x_scaled)?;
        let svd_tol = svd_s.default_tol().max(pqr.default_tol);
        if svd_s.rank_with_tol(svd_tol) == p {
            let (beta_refined, rss_refined) = bjorck_refined_qr_solve(&x_pow2, y, &scales, &pqr)?;
            let cov_u = unscale_covariance(&cov_s, &scales)?;
            return Ok((
                LeastSquaresSolution { coefficients: beta_refined, rank: p, aliased_columns: Vec::new(), rss: rss_refined, df_residual: n - p },
                cov_u,
            ));
        }
        return finish_basic_least_squares(x, y, &scales, pqr.permutation(), svd_s.rank_with_tol(svd_tol));
    }

    // Rank-deficient or underdetermined design matrix: solve the basic QR system on the `rank`
    // retained columns selected by column-pivoted QR (matching `aliased_columns`, `PivotedQr::solve_basic`,
    // and R `lm()`), setting aliased coefficients and covariance rows/columns to `0.0`.
    let svd_s = svd(&x_scaled)?;
    let svd_tol = svd_s.default_tol().max(pqr.default_tol);
    let rank = svd_s.rank_with_tol(svd_tol).min(n).min(p);
    finish_basic_least_squares(x, y, &scales, pqr.permutation(), rank)
}

/// Factor the nearly orthonormal design `X H = Q_c R_c`, where `H = D^{-1} P R^{-1}`.
/// Operates in power-of-two scaled space `X_pow2` so subnormal/huge columns never overflow `1 / scale`
/// inside `preconditioner`, then unscales covariance by exact exponents `-exp2_i - exp2_j`.
fn refined_covariance(x_pow2: &DenseMatrix, scales: &[ColScale], pqr: &PivotedQr, r_inv: &DenseMatrix) -> Result<DenseMatrix, MathError> {
    let p = x_pow2.ncols();
    let mut preconditioner = DenseMatrix::zeros(p, p)?;
    for (i, &orig) in pqr.perm.iter().enumerate() {
        let scale = scales.get(orig).copied().ok_or(MathError::DimensionMismatch { expected: p, actual: scales.len() })?;
        for j in i..p {
            preconditioner.set_in_bounds(orig, j, r_inv.entry(i, j) / scale.norm);
        }
    }
    let corrected_qr = qr(&x_pow2.matmul(&preconditioner)?)?;
    let covariance_factor = preconditioner.matmul(&corrected_qr.inverse_r()?)?;
    let cov_pow2 = covariance_factor.matmul(&covariance_factor.transpose())?;
    unscale_pow2_covariance(&cov_pow2, scales)
}

fn unscale_pow2_covariance(cov_pow2: &DenseMatrix, scales: &[ColScale]) -> Result<DenseMatrix, MathError> {
    let p = scales.len();
    let mut cov_unscaled = DenseMatrix::zeros(p, p)?;
    for (i, &si) in scales.iter().enumerate() {
        for (j, &sj) in scales.iter().enumerate() {
            let v = scale_pow2(scale_pow2(cov_pow2.entry(i, j), -si.exp2), -sj.exp2);
            cov_unscaled.set_in_bounds(i, j, v);
        }
    }
    Ok(cov_unscaled)
}

fn is_borderline_singular_cov(cov_scaled: &DenseMatrix, qr_tol: f64, p: usize) -> bool {
    let mut max_diag = 0.0_f64;
    for j in 0..p {
        let v = cov_scaled.entry(j, j);
        if !v.is_finite() || v < 0.0 {
            return true;
        }
        max_diag = max_diag.max(v);
    }
    // Since max_j sqrt(cov_scaled[j, j]) >= 1 / (sqrt(p) * sigma_min(X_scaled)) and sigma_0 <= sqrt(p),
    // sigma_min <= eps * max(n, p) * sigma_0 implies sqrt(max_diag) * qr_tol * p >= 1.
    max_diag.sqrt() * qr_tol * (p as f64) >= 0.5
}

fn finish_basic_least_squares(
    x: &DenseMatrix,
    y: &[f64],
    scales: &[ColScale],
    qr_perm: &[usize],
    initial_rank: usize,
) -> Result<(LeastSquaresSolution, DenseMatrix), MathError> {
    let n = x.nrows();
    let p = x.ncols();
    let mut active_cols: Vec<usize> = qr_perm.get(..initial_rank.min(n).min(p)).unwrap_or(&[]).to_vec();
    active_cols.sort_unstable();

    let (retained_cols, beta_basic, cov_basic) = solve_basic_subset(x, y, scales, active_cols)?;
    let rank = retained_cols.len();

    let mut beta = vec![0.0_f64; p];
    let mut cov_u = DenseMatrix::zeros(p, p)?;
    for (bi, &orig_col) in retained_cols.iter().enumerate() {
        if let Some(slot) = beta.get_mut(orig_col) {
            *slot = beta_basic.get(bi).copied().unwrap_or(0.0);
        }
        for (bj, &orig_col_j) in retained_cols.iter().enumerate() {
            cov_u.set_in_bounds(orig_col, orig_col_j, cov_basic.entry(bi, bj));
        }
    }

    let mut aliased = Vec::with_capacity(p.saturating_sub(rank));
    for col in 0..p {
        if !retained_cols.contains(&col) {
            aliased.push(col);
        }
    }
    let rss = compensated_rss(x, y, &beta);
    let df_residual = n.saturating_sub(rank);
    Ok((LeastSquaresSolution { coefficients: beta, rank, aliased_columns: aliased, rss, df_residual }, cov_u))
}

fn solve_basic_subset(
    x: &DenseMatrix,
    y: &[f64],
    scales: &[ColScale],
    mut active_cols: Vec<usize>,
) -> Result<(Vec<usize>, Vec<f64>, DenseMatrix), MathError> {
    let n = x.nrows();
    while !active_cols.is_empty() {
        let r = active_cols.len();
        let (_x_sub, scales_sub, x_pow2_sub, x_scaled_sub) = extract_basic_submatrix(x, scales, &active_cols)?;
        let pqr_sub = qr_col_pivoted(&x_scaled_sub)?;
        if pqr_sub.rank() < r || n < r {
            let next_r = pqr_sub.rank().min(n);
            active_cols = pqr_sub.permutation().iter().take(next_r).filter_map(|&idx| active_cols.get(idx).copied()).collect();
            active_cols.sort_unstable();
            continue;
        }
        let r_inv_sub = pqr_sub.inverse_r()?;
        let cov_s_sub = pqr_sub.unpermute_covariance(&r_inv_sub)?;
        if !is_borderline_singular_cov(&cov_s_sub, pqr_sub.default_tol, r) {
            let (beta_sub, _) = bjorck_refined_qr_solve(&x_pow2_sub, y, &scales_sub, &pqr_sub)?;
            let cov_u_sub = refined_covariance(&x_pow2_sub, &scales_sub, &pqr_sub, &r_inv_sub)?;
            return Ok((active_cols, beta_sub, cov_u_sub));
        }
        let svd_sub = svd(&x_scaled_sub)?;
        let svd_tol = svd_sub.default_tol().max(pqr_sub.default_tol);
        let svd_rank = svd_sub.rank_with_tol(svd_tol);
        if svd_rank < r {
            active_cols = pqr_sub.permutation().iter().take(svd_rank).filter_map(|&idx| active_cols.get(idx).copied()).collect();
            active_cols.sort_unstable();
            continue;
        }
        let (beta_sub, _) = bjorck_refined_qr_solve(&x_pow2_sub, y, &scales_sub, &pqr_sub)?;
        let cov_u_sub = unscale_covariance(&cov_s_sub, &scales_sub)?;
        return Ok((active_cols, beta_sub, cov_u_sub));
    }
    Ok((Vec::new(), Vec::new(), DenseMatrix::zeros(0, 0)?))
}

fn extract_basic_submatrix(
    x: &DenseMatrix,
    scales: &[ColScale],
    active_cols: &[usize],
) -> Result<(DenseMatrix, Vec<ColScale>, DenseMatrix, DenseMatrix), MathError> {
    let n = x.nrows();
    let r = active_cols.len();
    let mut x_sub = DenseMatrix::zeros(n, r)?;
    let mut x_pow2_sub = DenseMatrix::zeros(n, r)?;
    let mut x_scaled_sub = DenseMatrix::zeros(n, r)?;
    let mut scales_sub = Vec::with_capacity(r);
    for (sub_c, &orig_c) in active_cols.iter().enumerate() {
        let s = scales.get(orig_c).copied().unwrap_or(ColScale { exp2: 0, norm: 1.0 });
        scales_sub.push(s);
        let inv_norm = 1.0 / s.norm;
        for row in 0..n {
            let v = x.entry(row, orig_c);
            let v_pow2 = scale_pow2(v, -s.exp2);
            x_sub.set_in_bounds(row, sub_c, v);
            x_pow2_sub.set_in_bounds(row, sub_c, v_pow2);
            x_scaled_sub.set_in_bounds(row, sub_c, v_pow2 * inv_norm);
        }
    }
    Ok((x_sub, scales_sub, x_pow2_sub, x_scaled_sub))
}

fn unscale_covariance(cov_scaled: &DenseMatrix, scales: &[ColScale]) -> Result<DenseMatrix, MathError> {
    let p = scales.len();
    let mut cov_unscaled = DenseMatrix::zeros(p, p)?;
    for (i, &si) in scales.iter().enumerate() {
        for (j, &sj) in scales.iter().enumerate() {
            let denom = si.norm * sj.norm;
            let raw = if denom > 0.0 { cov_scaled.entry(i, j) / denom } else { 0.0 };
            cov_unscaled.set_in_bounds(i, j, scale_pow2(scale_pow2(raw, -si.exp2), -sj.exp2));
        }
    }
    Ok(cov_unscaled)
}

/// Compensated `Dot2` evaluation of `r_i = y_i - sum_j X_{i,j} beta_j` without intermediate rounding.
fn compensated_residual_vec(x: &DenseMatrix, y: &[f64], beta: &[f64]) -> Vec<f64> {
    let n = x.nrows();
    let p = x.ncols();
    let mut out = Vec::with_capacity(n);
    for (i, &yi) in y.iter().enumerate().take(n) {
        let mut main = NeumaierSum::new();
        let mut err = NeumaierSum::new();
        main.add(yi);
        for (j, &bj) in beta.iter().enumerate().take(p) {
            let xij = x.entry(i, j);
            let prod = -xij * bj;
            main.add(prod);
            err.add((-xij).mul_add(bj, -prod));
        }
        out.push(main.total() + err.total());
    }
    out
}

fn compensated_rss(x: &DenseMatrix, y: &[f64], beta: &[f64]) -> f64 {
    let res = compensated_residual_vec(x, y, beta);
    let mut main = NeumaierSum::new();
    let mut err = NeumaierSum::new();
    for r in res {
        let sq = r * r;
        main.add(sq);
        err.add(r.mul_add(r, -sq));
    }
    (main.total() + err.total()).max(0.0)
}

/// Bjorck (1967) mixed-precision augmented KKT iterative refinement using `Dot2` FMA inner products
/// against the unscaled matrix `X` so equilibration rounding and moderate-to-high condition numbers
/// retain near-full `f64` accuracy even when residuals are large (`Wampler1`-`Wampler5`).
fn bjorck_refined_qr_solve(x_pow2: &DenseMatrix, y: &[f64], scales: &[ColScale], pqr: &PivotedQr) -> Result<(Vec<f64>, f64), MathError> {
    let n = x_pow2.nrows();
    let p = x_pow2.ncols();
    let y_max = y.iter().fold(0.0_f64, |acc, &v| acc.max(v.abs()));
    let y_exp2 = if y_max == 0.0 || !y_max.is_finite() { 0 } else { (y_max.log2().floor() as i32).clamp_or_lo(-1060, 1020) };
    let y_p2: Vec<f64> = y.iter().map(|&v| scale_pow2(v, -y_exp2)).collect();

    let qty = pqr.apply_qt(&y_p2)?;
    let z_piv0 = pqr.solve_r_full(qty.get(..p).unwrap_or(&[]));
    let mut z = vec![0.0_f64; p];
    for (piv_idx, &orig_col) in pqr.perm.iter().enumerate() {
        if let (Some(slot), Some(&val)) = (z.get_mut(orig_col), z_piv0.get(piv_idx)) {
            *slot = val;
        }
    }
    let mut q_rhs0 = vec![0.0_f64; n];
    if let (Some(dst), Some(src)) = (q_rhs0.get_mut(p..n), qty.get(p..n)) {
        dst.copy_from_slice(src);
    }
    let mut r_vec = pqr.apply_q_vec(&q_rhs0)?;

    for _ in 0..3 {
        let gamma: Vec<f64> = z.iter().zip(scales.iter()).map(|(&zj, &sj)| zj / sj.norm).collect();
        if !gamma.iter().all(|v| v.is_finite()) {
            break;
        }
        // Primal defect: f = y_p2 - r - X_pow2 * gamma (evaluated in Dot2 precision, O(1) exponent scale).
        let mut f_def = Vec::with_capacity(n);
        for i in 0..n {
            let mut main = NeumaierSum::new();
            let mut err = NeumaierSum::new();
            main.add(y_p2.get(i).copied().unwrap_or(0.0));
            main.add(-r_vec.get(i).copied().unwrap_or(0.0));
            for (j, &gj) in gamma.iter().enumerate() {
                let xij_p2 = x_pow2.entry(i, j);
                let prod = -xij_p2 * gj;
                main.add(prod);
                err.add((-xij_p2).mul_add(gj, -prod));
            }
            f_def.push(main.total() + err.total());
        }

        // Dual defect: g_j = -(X^T r)_j / scales[j] (evaluated in pow2-scaled space without overflow/underflow).
        let mut g_def = vec![0.0_f64; p];
        for (j, (g_slot, &sj)) in g_def.iter_mut().zip(scales.iter()).enumerate() {
            let mut main = NeumaierSum::new();
            let mut err = NeumaierSum::new();
            for (i, &ri) in r_vec.iter().enumerate() {
                let xij_p2 = x_pow2.entry(i, j);
                let prod = -xij_p2 * ri;
                main.add(prod);
                err.add((-xij_p2).mul_add(ri, -prod));
            }
            *g_slot = (main.total() + err.total()) / sj.norm;
        }
        if !f_def.iter().all(|v| v.is_finite()) || !g_def.iter().all(|v| v.is_finite()) {
            break;
        }

        let g_piv: Vec<f64> = pqr.perm.iter().map(|&orig| g_def.get(orig).copied().unwrap_or(0.0)).collect();
        let u1 = pqr.solve_rt_full(&g_piv);
        let c = pqr.apply_qt(&f_def)?;
        let mut u_full = vec![0.0_f64; n];
        if let Some(dst) = u_full.get_mut(..p) {
            dst.copy_from_slice(&u1);
        }
        if let (Some(dst), Some(src)) = (u_full.get_mut(p..n), c.get(p..n)) {
            dst.copy_from_slice(src);
        }
        let dr = pqr.apply_q_vec(&u_full)?;

        let rhs_dz: Vec<f64> = c.get(..p).unwrap_or(&[]).iter().zip(u1.iter()).map(|(&ci, &ui)| ci - ui).collect();
        let dz_piv = pqr.solve_r_full(&rhs_dz);

        // Guard against non-finite refinement steps so `z` and `r_vec` are never corrupted.
        if !dr.iter().all(|v| v.is_finite()) || !dz_piv.iter().all(|v| v.is_finite()) {
            break;
        }
        let steps_keep_finite = pqr.perm.iter().enumerate().all(|(piv_idx, &orig_col)| {
            let z_cur = z.get(orig_col).copied().unwrap_or(0.0);
            let step = dz_piv.get(piv_idx).copied().unwrap_or(0.0);
            (z_cur + step).is_finite()
        }) && r_vec.iter().zip(dr.iter()).all(|(&ri, &dri)| (ri + dri).is_finite());
        if !steps_keep_finite {
            break;
        }

        let mut max_rel = 0.0_f64;
        for (piv_idx, &orig_col) in pqr.perm.iter().enumerate() {
            let step = dz_piv.get(piv_idx).copied().unwrap_or(0.0);
            if let Some(slot) = z.get_mut(orig_col) {
                *slot += step;
                let denom = slot.abs().max(1e-30);
                max_rel = max_rel.max(step.abs() / denom);
            }
        }
        for (ri, &dri) in r_vec.iter_mut().zip(dr.iter()) {
            *ri += dri;
        }
        if max_rel <= f64::EPSILON {
            break;
        }
    }

    let gamma_final: Vec<f64> = z.iter().zip(scales.iter()).map(|(&zj, &sj)| zj / sj.norm).collect();
    let rss_p2 = compensated_rss(x_pow2, &y_p2, &gamma_final);
    let rss = scale_pow2(scale_pow2(rss_p2, y_exp2), y_exp2);
    let beta_final: Vec<f64> = gamma_final.iter().zip(scales.iter()).map(|(&gj, &sj)| scale_pow2(gj, y_exp2 - sj.exp2)).collect();
    Ok((beta_final, rss))
}

#[cfg(test)]
mod tests {
    use super::{parameter_dependencies, qr, qr_col_pivoted, solve_linear_least_squares};
    use crate::linalg::matrix::DenseMatrix;

    #[test]
    fn qr_and_pivoted_qr_reconstruct_a_and_detect_collinearity() {
        let a = DenseMatrix::from_row_major(
            4,
            3,
            vec![
                1.0, 2.0, 3.0, //
                4.0, 5.0, 6.0, //
                7.0, 8.0, 10.0, //
                2.0, 1.0, 0.0,
            ],
        )
        .unwrap();
        let uqr = qr(&a).unwrap();
        let q = uqr.thin_q().unwrap();
        let r = uqr.r().unwrap();
        let recon = q.matmul(&r).unwrap();
        for i in 0..4 {
            for j in 0..3 {
                assert!((recon.entry(i, j) - a.entry(i, j)).abs() < 1e-14);
            }
        }

        // Exact collinear column: col 2 == 2 * col 0 + col 1.
        let sing = DenseMatrix::from_row_major(
            5,
            3,
            vec![
                1.0, 1.0, 3.0, //
                2.0, 0.0, 4.0, //
                3.0, -1.0, 5.0, //
                4.0, 2.0, 10.0, //
                5.0, 3.0, 13.0,
            ],
        )
        .unwrap();
        let pqr = qr_col_pivoted(&sing).unwrap();
        assert_eq!(pqr.rank(), 2);
        assert!(!pqr.is_full_rank());
        assert_eq!(pqr.aliased_columns().len(), 1);

        // Fallback least-squares must succeed without dividing by zero or panicking!
        let y = [4.0, 4.0, 4.0, 12.0, 16.0];
        let (sol, _cov) = solve_linear_least_squares(&sing, &y).unwrap();
        assert_eq!(sol.rank, 2);
        assert!(sol.rss < 1e-24);

        let deps = parameter_dependencies(&a).unwrap();
        assert_eq!(deps.len(), 3);
        assert!(deps.iter().all(|&d| (0.0..1.0).contains(&d)));
    }

    #[test]
    fn unpivoted_qr_handles_leading_zero_column_rank_and_refinement_stays_finite() {
        let leading_zero = DenseMatrix::from_row_major(2, 2, vec![0.0, 1.0, 0.0, 2.0]).unwrap();
        let uqr = qr(&leading_zero).unwrap();
        assert_eq!(uqr.rank(), 1);
        assert!(!uqr.is_full_rank());
        assert_eq!(uqr.aliased_columns(), vec![0]);

        let q = uqr.full_q().unwrap();
        let r = uqr.r().unwrap();
        let recon = q.matmul(&r).unwrap();
        for i in 0..2 {
            for j in 0..2 {
                assert!((recon.entry(i, j) - leading_zero.entry(i, j)).abs() < 1e-14);
            }
        }
        let basic = uqr.solve_basic(&[3.0, 6.0]).unwrap();
        assert!(basic.iter().all(|v| v.is_finite()));
        assert_eq!(basic[0], 0.0);

        let pqr = qr_col_pivoted(&leading_zero).unwrap();
        assert_eq!(pqr.rank(), 1);
        assert_eq!(pqr.aliased_columns(), vec![0]);
    }

    #[test]
    fn pivoted_qr_workspace_matches_qr_col_pivoted_across_reuses() {
        let mut ws = super::PivotedQrWorkspace::with_capacity(8, 4);
        let mut out = Vec::new();
        let cases: &[(&[f64], usize, usize, &[f64])] = &[
            // Full-rank Vandermonde-like system
            (&[1.0, -1.0, 1.0, 1.0, -0.5, 0.25, 1.0, 0.0, 0.0, 1.0, 0.5, 0.25, 1.0, 1.0, 1.0], 5, 3, &[2.1, 1.2, 0.9, 1.4, 2.7]),
            // Rank-deficient system
            (&[1.0, 2.0, 3.0, 1.0, 4.0, 5.0, 1.0, 6.0, 7.0, 1.0, 8.0, 9.0], 4, 3, &[4.0, 6.0, 8.0, 10.0]),
            // Larger dimensions exceeding initial capacity
            (
                &[
                    1.0, 0.1, 0.01, 0.001, 1.0, 0.2, 0.04, 0.008, 1.0, 0.4, 0.16, 0.064, 1.0, 0.7, 0.49, 0.343, 1.0, 0.9, 0.81, 0.729, 1.0, 1.1,
                    1.21, 1.331, 1.0, 1.5, 2.25, 3.375, 1.0, 2.0, 4.0, 8.0, 1.0, 2.5, 6.25, 15.625,
                ],
                9,
                4,
                &[1.0, 1.5, 2.3, 3.1, 4.0, 5.2, 7.8, 11.4, 17.0],
            ),
        ];
        for &(data, m, n, b) in cases {
            let mat = DenseMatrix::from_row_major(m, n, data.to_vec()).unwrap();
            let pqr = qr_col_pivoted(&mat).unwrap();
            let expected = pqr.solve_basic(b).unwrap();

            super::qr_col_pivoted_into(m, n, data, &mut ws).unwrap();
            assert_eq!(ws.rank(), pqr.rank());
            assert_eq!(ws.permutation(), pqr.permutation());
            ws.solve_basic_into(b, &mut out).unwrap();
            assert_eq!(out.len(), expected.len());
            for (&got, &exp) in out.iter().zip(expected.iter()) {
                assert!((got - exp).abs() <= 1e-14, "got={got} vs exp={exp}");
            }
        }
    }

    #[test]
    fn pivoted_qr_workspace_with_capacity_clamps_extreme_dimensions() {
        for (rows, cols) in [(usize::MAX, 1), (1, usize::MAX), (usize::MAX, usize::MAX)] {
            let mut ws = super::PivotedQrWorkspace::with_capacity(rows, cols);
            assert_eq!(ws.nrows(), 0);
            assert_eq!(ws.ncols(), 0);
            // Workspace remains usable after clamping hostile pre-allocation hints.
            super::qr_col_pivoted_into(2, 2, &[1.0, 0.0, 0.0, 2.0], &mut ws).unwrap();
            assert_eq!(ws.rank(), 2);
            let mut out = Vec::new();
            ws.solve_basic_into(&[3.0, 8.0], &mut out).unwrap();
            assert!((out[0] - 3.0).abs() < 1e-14);
            assert!((out[1] - 4.0).abs() < 1e-14);
        }
    }
}
