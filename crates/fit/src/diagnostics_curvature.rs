//! Bates & Watts (1980, 1988) RMS relative curvature measures (`c^iota`, `c^theta`) and
//! relative-offset orthogonality convergence diagnostic.
//!
//! Computes scale-safe intrinsic (expectation-surface) and parameter-effects RMS curvatures
//! using column-equilibrated thin QR factorization `J D^{-1} = Q_1 R_eq` and two-pass
//! Gram–Schmidt orthogonal projection without forming an `n x n` normal basis `Q_2`. Shares the
//! single `O(p^2)` power-of-two central second-difference sweep with [`super::hougaard`].
//!
//! Reference: Bates, D. M. & Watts, D. G. (1980). Relative curvature measures of nonlinearity.
//! *Journal of the Royal Statistical Society, Series B* 42(1), 1–25.
//!
//! Reference: Bates, D. M. & Watts, D. G. (1988). *Nonlinear Regression Analysis and Its
//! Applications*, Ch. 2 (§2.2.3) & Ch. 7 (§7.2–7.3). Wiley.
//!
//! Reference: Press, W. H., Teukolsky, S. A., Vetterling, W. T. & Flannery, B. P. (2007).
//! *Numerical Recipes*, 3rd ed., §5.7. Cambridge University Press.

use curvebook_doc::{ChecklistItem, ChecklistStatus, ResultScalarEntry, ResultSheet};
use curvebook_math::ConfidenceLevel;
use curvebook_math::dist::f_isf;
use curvebook_math::format_adaptive_scalar;
use curvebook_math::linalg::{DenseMatrix, qr, qr_col_pivoted, svd};
use curvebook_math::sum::{NeumaierSum, scaled_norm2, scaled_sum_squares};

use super::hougaard::{HougaardAccum, SecondDiffSink, compute_hougaard_steps, finalize_hougaard_g1, sweep_second_differences};
use crate::solver::NonlinearFitResult;

/// Maximum free parameter count `p` for `O(p^2)` Bates–Watts second-derivative curvature.
const MAX_CURVATURE_PARAMS: usize = 10;

/// Maximum acceptable 2-norm condition number `kappa_2(R_eq)` for equilibrated Jacobian QR.
const MAX_R_EQ_CONDITION: f64 = 1e8;

/// Maximum total `NeumaierSum` elements allocated for the symmetric acceleration buffer `U`.
const MAX_CURVATURE_BUFFER_ELEMS: usize = 4_000_000;

/// Bates & Watts (1988, §7.3.1) planar-approximation scaled curvature guide (`c * sqrt(F) > 0.5`).
pub(crate) const CURVATURE_SCALED_GUIDE: f64 = 0.5;

/// Bates & Watts (1980, 1988 Ch. 7) RMS relative curvature measures of nonlinearity.
///
/// Reference: Bates, D. M. & Watts, D. G. (1980). Relative curvature measures of nonlinearity.
/// *Journal of the Royal Statistical Society, Series B* 42(1), 1–25.
///
/// Reference: Bates, D. M. & Watts, D. G. (1988). *Nonlinear Regression Analysis and Its
/// Applications*, Ch. 7 (§7.2–7.3). Wiley.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BatesWattsCurvature {
    /// RMS intrinsic (expectation-surface) curvature `c^iota` (parameterization-invariant).
    pub intrinsic_rms: f64,
    /// RMS parameter-effects curvature `c^theta` (depends on parameterization).
    pub parameter_effects_rms: f64,
    /// Scaled intrinsic curvature `c^iota * sqrt(F_{p, df; alpha})` (guide threshold `0.5`).
    pub intrinsic_scaled: f64,
    /// Scaled parameter-effects curvature `c^theta * sqrt(F_{p, df; alpha})` (guide threshold `0.5`).
    pub parameter_effects_scaled: f64,
    /// Critical curvature guide `1 / (2 * sqrt(F_{p, df; alpha}))`.
    pub critical_curvature: f64,
    /// Numerator degrees of freedom `p` (active free parameter count) used for `F_{p, df; alpha}`.
    pub df_num: usize,
    /// Denominator degrees of freedom `df` (residual degrees of freedom) used for `F_{p, df; alpha}`.
    pub df_den: usize,
}

/// Column-equilibrated thin QR factorization `J D^{-1} = Q_1 R_eq` with explicit upper-triangular
/// inverse `R_eq^{-1}` and condition-number verification.
struct EquilibratedThinQr {
    q1: DenseMatrix,
    r_eq_inv: DenseMatrix,
    col_norms: Vec<f64>,
}

fn factor_equilibrated_thin_qr(j_mat: &DenseMatrix) -> Option<EquilibratedThinQr> {
    let n = j_mat.nrows();
    let p = j_mat.ncols();
    if p == 0 || n <= p || !j_mat.all_finite() {
        return None;
    }
    let mut col_norms = Vec::with_capacity(p);
    let mut j_eq = DenseMatrix::zeros(n, p).ok()?;
    for c in 0..p {
        let d = j_mat.col_norm2(c);
        if !d.is_finite() || d <= 0.0 {
            return None;
        }
        col_norms.push(d);
        let inv_d = 1.0 / d;
        let use_inv = inv_d.is_finite() && inv_d > 0.0;
        for r in 0..n {
            let v = j_mat.get(r, c)?;
            let scaled = if use_inv { v * inv_d } else { v / d };
            if !scaled.is_finite() {
                return None;
            }
            if let Some(slot) = j_eq.get_mut(r, c) {
                *slot = scaled;
            }
        }
    }

    let qr_eq = qr(&j_eq).ok()?;
    if qr_eq.rank() < p {
        return None;
    }
    let r_eq = qr_eq.r().ok()?;
    let sv = svd(&r_eq).ok()?;
    let s_max = sv.singular_values.first().copied()?;
    let s_min = sv.singular_values.get(p - 1).copied()?;
    if !s_max.is_finite() || !s_min.is_finite() || s_min <= 0.0 || s_max / s_min > MAX_R_EQ_CONDITION {
        return None;
    }
    let r_eq_inv = invert_upper_triangular(&r_eq)?;
    let q1 = qr_eq.thin_q().ok()?;
    Some(EquilibratedThinQr { q1, r_eq_inv, col_norms })
}

/// Invert a `p x p` nonsingular upper-triangular matrix `R` via compensated back-substitution.
fn invert_upper_triangular(r: &DenseMatrix) -> Option<DenseMatrix> {
    let p = r.nrows();
    if p == 0 || r.ncols() != p {
        return None;
    }
    let mut max_diag = 0.0_f64;
    for i in 0..p {
        let d = r.get(i, i)?.abs();
        if !d.is_finite() {
            return None;
        }
        max_diag = max_diag.max(d);
    }
    if max_diag <= 0.0 {
        return None;
    }
    let diag_floor = 1e-12 * max_diag;
    let mut inv = DenseMatrix::zeros(p, p).ok()?;
    for col in (0..p).rev() {
        let diag_col = r.get(col, col)?;
        if !diag_col.is_finite() || diag_col.abs() <= diag_floor {
            return None;
        }
        let inv_diag_col = 1.0 / diag_col;
        if !inv_diag_col.is_finite() {
            return None;
        }
        if let Some(slot) = inv.get_mut(col, col) {
            *slot = inv_diag_col;
        }
        for row in (0..col).rev() {
            let diag_row = r.get(row, row)?;
            if !diag_row.is_finite() || diag_row.abs() <= diag_floor {
                return None;
            }
            let mut acc = NeumaierSum::new();
            for k in (row + 1)..=col {
                let r_rk = r.get(row, k)?;
                let inv_kc = inv.get(k, col)?;
                acc.add(-r_rk * inv_kc);
            }
            let val = acc.total() / diag_row;
            if !val.is_finite() {
                return None;
            }
            if let Some(slot) = inv.get_mut(row, col) {
                *slot = val;
            }
        }
    }
    Some(inv)
}

#[inline]
fn sym_pair_index(p: usize, a: usize, b: usize) -> usize {
    let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
    lo * p - (lo * (lo.saturating_sub(1))) / 2 + (hi - lo)
}

/// IEEE-754 evaluation roundoff floor for central second differences (Press et al. 2007, §5.7).
/// A second difference `|(f+ - f0) - (f0 - f-)| <= 16 * eps * max(|f+|, |f0|, |f-|)` carries
/// zero significant bits above floating-point rounding and would otherwise amplify into
/// permutation-sensitive `O(eps / h^2)` noise on linear models.
#[inline]
fn zero_sub_roundoff_second_diff(diff: f64, scale: f64) -> f64 {
    if diff.abs() <= 16.0 * f64::EPSILON * scale { 0.0 } else { diff }
}

#[inline]
fn scale_weighted_diff(sw_m: f64, diff: f64, sigma_w: f64) -> f64 {
    if sw_m == 1.0 {
        diff / sigma_w
    } else {
        let sw_over_sigma = sw_m / sigma_w;
        if sw_over_sigma.is_finite() && sw_over_sigma != 0.0 { sw_over_sigma * diff } else { (sw_m * diff) / sigma_w }
    }
}

/// Accumulates the rotated acceleration array `U0_{:, a, b} = sum_{j,k} tilde_H_{:, j, k}
/// (R_eq^{-1})_{j, a} (R_eq^{-1})_{k, b}` for upper-triangle pairs `a <= b` directly during the
/// shared second-difference sweep, avoiding any separate `tilde_H` tensor allocation.
struct CurvatureAccum<'a> {
    p: usize,
    n: usize,
    n_pairs: usize,
    sqrt_weights: &'a [f64],
    sigma_w: f64,
    eq_qr: &'a EquilibratedThinQr,
    /// Dimensionless step ratios `u_j = (sigma_w / d_j) / h_j`.
    u_ratios: Vec<f64>,
    /// Flat `[pair_idx * n + row]` compensated sums for `U0_{:, a, b}` (`a <= b`).
    u_acc: Vec<NeumaierSum>,
}

impl<'a> CurvatureAccum<'a> {
    fn try_new(sqrt_weights: &'a [f64], steps: &[f64], sigma_w: f64, eq_qr: &'a EquilibratedThinQr) -> Option<Self> {
        let p = eq_qr.col_norms.len();
        let n = sqrt_weights.len();
        let n_pairs = p.checked_mul(p + 1)? / 2;
        let total = n_pairs.checked_mul(n)?;
        if total == 0 || total > MAX_CURVATURE_BUFFER_ELEMS {
            return None;
        }
        let mut u_ratios = Vec::with_capacity(p);
        for (&d_j, &h_j) in eq_qr.col_norms.iter().zip(steps.iter()) {
            if !h_j.is_finite() || h_j <= 0.0 {
                return None;
            }
            let u_j = (sigma_w / d_j) / h_j;
            if !u_j.is_finite() {
                return None;
            }
            u_ratios.push(u_j);
        }
        let mut u_acc = Vec::new();
        u_acc.try_reserve_exact(total).ok()?;
        u_acc.resize(total, NeumaierSum::new());
        Some(Self { p, n, n_pairs, sqrt_weights, sigma_w, eq_qr, u_ratios, u_acc })
    }

    fn record_diag(&mut self, j: usize, f0: &[f64], fp: &[f64], fm: &[f64]) {
        let Some(&u_j) = self.u_ratios.get(j) else {
            return;
        };
        let scale_jj = u_j * u_j;
        // `R_eq^{-1}` is upper triangular, so `(R_eq^{-1})_{j, a} == 0` for `a < j`.
        let mut coeffs: Vec<(usize, f64)> = Vec::new();
        for a in j..self.p {
            let r_ja = self.eq_qr.r_eq_inv.get(j, a).unwrap_or(0.0);
            if r_ja == 0.0 {
                continue;
            }
            for b in a..self.p {
                let r_jb = self.eq_qr.r_eq_inv.get(j, b).unwrap_or(0.0);
                let c = r_ja * r_jb;
                if c != 0.0 {
                    coeffs.push((sym_pair_index(self.p, a, b), c));
                }
            }
        }
        if coeffs.is_empty() {
            return;
        }
        for (m, (((&fp_m, &f0_m), &fm_m), &sw_m)) in fp.iter().zip(f0.iter()).zip(fm.iter()).zip(self.sqrt_weights.iter()).enumerate().take(self.n) {
            let scale = fp_m.abs().max(f0_m.abs()).max(fm_m.abs());
            let diff = zero_sub_roundoff_second_diff((fp_m - f0_m) - (f0_m - fm_m), scale);
            let h_jj = scale_weighted_diff(sw_m, diff, self.sigma_w) * scale_jj;
            for &(pair_idx, c) in &coeffs {
                if let Some(slot) = self.u_acc.get_mut(pair_idx * self.n + m) {
                    slot.add(h_jj * c);
                }
            }
        }
    }

    fn record_mixed(&mut self, j: usize, k: usize, samples: [&[f64]; 4]) {
        let (Some(&u_j), Some(&u_k)) = (self.u_ratios.get(j), self.u_ratios.get(k)) else {
            return;
        };
        let scale_jk = 0.25 * u_j * u_k;
        let mut coeffs: Vec<(usize, f64)> = Vec::new();
        for a in 0..self.p {
            let r_ja = self.eq_qr.r_eq_inv.get(j, a).unwrap_or(0.0);
            let r_ka = self.eq_qr.r_eq_inv.get(k, a).unwrap_or(0.0);
            if r_ja == 0.0 && r_ka == 0.0 {
                continue;
            }
            for b in a..self.p {
                let r_jb = self.eq_qr.r_eq_inv.get(j, b).unwrap_or(0.0);
                let r_kb = self.eq_qr.r_eq_inv.get(k, b).unwrap_or(0.0);
                let c = r_ja * r_kb + r_ka * r_jb;
                if c != 0.0 {
                    coeffs.push((sym_pair_index(self.p, a, b), c));
                }
            }
        }
        if coeffs.is_empty() {
            return;
        }
        let [fpp, fpm, fmp, fmm] = samples;
        for (m, ((((&fpp_m, &fpm_m), &fmp_m), &fmm_m), &sw_m)) in
            fpp.iter().zip(fpm.iter()).zip(fmp.iter()).zip(fmm.iter()).zip(self.sqrt_weights.iter()).enumerate().take(self.n)
        {
            let scale = fpp_m.abs().max(fpm_m.abs()).max(fmp_m.abs()).max(fmm_m.abs());
            let diff = zero_sub_roundoff_second_diff((fpp_m - fpm_m) - (fmp_m - fmm_m), scale);
            let h_jk = scale_weighted_diff(sw_m, diff, self.sigma_w) * scale_jk;
            for &(pair_idx, c) in &coeffs {
                if let Some(slot) = self.u_acc.get_mut(pair_idx * self.n + m) {
                    slot.add(h_jk * c);
                }
            }
        }
    }

    /// Project `U0` into tangential slices `A0^theta` and two-pass Gram–Schmidt normal residuals
    /// `U0^perp`, then evaluate Bates & Watts (1980, Eq. 2.27; 1988, §7.3.1 Eq. 7.21) RMS
    /// curvatures. Note that factoring `sqrt(p)` out of `U = sqrt(p) * U0` cancels the `p` in
    /// `1 / (p * (p + 2))`, giving an algebraically identical `1 / (p + 2)` denominator.
    fn finalize(self, df: usize, confidence: ConfidenceLevel) -> Option<BatesWattsCurvature> {
        let p = self.p;
        let n = self.n;
        let alpha = confidence.alpha();
        let f_crit = f_isf(alpha, p as f64, df as f64).ok()?;
        if !f_crit.is_finite() || f_crit <= 0.0 {
            return None;
        }
        let sqrt_f = f_crit.sqrt();
        let critical_curvature = 1.0 / (2.0 * sqrt_f);
        if !critical_curvature.is_finite() {
            return None;
        }

        // Tangential slices `a0_theta[m * n_pairs + pair_idx]` and normal-trace accumulator.
        let mut a0_theta = vec![0.0_f64; p * self.n_pairs];
        let mut trace_perp = vec![NeumaierSum::new(); n];
        let mut u_vec = vec![0.0_f64; n];
        let mut proj = vec![0.0_f64; p];
        let mut iota_terms: Vec<f64> = Vec::with_capacity(self.n_pairs * n + n);

        let sqrt_2 = std::f64::consts::SQRT_2;

        for a in 0..p {
            for b in a..p {
                let pair_idx = sym_pair_index(p, a, b);
                let base = pair_idx * n;
                for (dst, acc) in u_vec.iter_mut().zip(self.u_acc.get(base..base + n)?.iter()) {
                    let v = acc.total();
                    if !v.is_finite() {
                        return None;
                    }
                    *dst = v;
                }

                // Two-pass classical Gram–Schmidt against orthonormal columns of `Q_1` so
                // tangential cancellation cannot pollute `U^perp` when `c^iota == 0`.
                two_pass_project_out(&self.eq_qr.q1, &mut u_vec, &mut proj)?;

                for (m, &coord) in proj.iter().enumerate() {
                    if let Some(slot) = a0_theta.get_mut(m * self.n_pairs + pair_idx) {
                        *slot = coord;
                    }
                }

                let weight = if a == b { sqrt_2 } else { 2.0 };
                for &v in &u_vec {
                    iota_terms.push(weight * v);
                }
                if a == b {
                    for (t_acc, &v) in trace_perp.iter_mut().zip(u_vec.iter()) {
                        t_acc.add(v);
                    }
                }
            }
        }

        // Re-orthogonalize `sum_a U0^perp_{:, a, a}` once more against `Q_1` to prevent drift.
        let mut trace_vec: Vec<f64> = trace_perp.iter().map(NeumaierSum::total).collect();
        two_pass_project_out(&self.eq_qr.q1, &mut trace_vec, &mut proj)?;
        iota_terms.extend_from_slice(&trace_vec);

        let mut theta_terms: Vec<f64> = Vec::with_capacity(p * (self.n_pairs + 1));
        for m in 0..p {
            let mut tr_m = NeumaierSum::new();
            for a in 0..p {
                for b in a..p {
                    let pair_idx = sym_pair_index(p, a, b);
                    let val = *a0_theta.get(m * self.n_pairs + pair_idx)?;
                    if a == b {
                        tr_m.add(val);
                        theta_terms.push(sqrt_2 * val);
                    } else {
                        theta_terms.push(2.0 * val);
                    }
                }
            }
            theta_terms.push(tr_m.total());
        }

        let denom = (p + 2) as f64;
        let (th_scale, th_ssq) = scaled_sum_squares(theta_terms);
        let (io_scale, io_ssq) = scaled_sum_squares(iota_terms);
        if !th_scale.is_finite() || !th_ssq.is_finite() || !io_scale.is_finite() || !io_ssq.is_finite() {
            return None;
        }
        let parameter_effects_rms = normalize_zero(th_scale * (th_ssq / denom).sqrt());
        let intrinsic_rms = normalize_zero(io_scale * (io_ssq / denom).sqrt());
        let intrinsic_scaled = normalize_zero(intrinsic_rms * sqrt_f);
        let parameter_effects_scaled = normalize_zero(parameter_effects_rms * sqrt_f);
        if !intrinsic_rms.is_finite() || !parameter_effects_rms.is_finite() || !intrinsic_scaled.is_finite() || !parameter_effects_scaled.is_finite()
        {
            return None;
        }

        Some(BatesWattsCurvature {
            intrinsic_rms,
            parameter_effects_rms,
            intrinsic_scaled,
            parameter_effects_scaled,
            critical_curvature,
            df_num: p,
            df_den: df,
        })
    }
}

#[inline]
fn normalize_zero(v: f64) -> f64 {
    if v == 0.0 { 0.0 } else { v }
}

/// Perform two-pass classical Gram–Schmidt projection of `vec` onto the orthonormal columns of
/// `q1` (`n x p`), storing the total tangential coordinates `Q_1^T vec_orig` in `coords_out`
/// and overwriting `vec` with the normal residual `vec_orig - Q_1 (Q_1^T vec_orig)`.
fn two_pass_project_out(q1: &DenseMatrix, vec: &mut [f64], coords_out: &mut [f64]) -> Option<()> {
    let n = q1.nrows();
    let p = q1.ncols();
    if vec.len() != n || coords_out.len() != p {
        return None;
    }
    coords_out.fill(0.0);
    let mut delta = vec![0.0_f64; p];
    for _pass in 0..2 {
        for (m, d_slot) in delta.iter_mut().enumerate() {
            let mut dot = NeumaierSum::new();
            for (r, &vr) in vec.iter().enumerate() {
                dot.add(q1.get(r, m)? * vr);
            }
            let c = dot.total();
            if !c.is_finite() {
                return None;
            }
            *d_slot = c;
            if let Some(tot) = coords_out.get_mut(m) {
                *tot += c;
            }
        }
        for (r, vr) in vec.iter_mut().enumerate() {
            let mut sub = NeumaierSum::new();
            for (m, &dm) in delta.iter().enumerate() {
                sub.add(q1.get(r, m)? * dm);
            }
            *vr -= sub.total();
            if !vr.is_finite() {
                return None;
            }
        }
    }
    Some(())
}

/// Compute the Bates & Watts (1988, §2.2.3) relative-offset orthogonality measure from an
/// already-factored orthonormal tangent basis `Q_1` (`n x p`), weighted residual vector
/// `weighted_res`, and residual degrees of freedom `df`.
fn relative_offset_from_q1(q1: &DenseMatrix, weighted_res: &[f64], df: usize) -> Option<f64> {
    let n = q1.nrows();
    let p = q1.ncols();
    if p == 0 || df == 0 || n <= p || weighted_res.len() != n || !weighted_res.iter().all(|v| v.is_finite()) {
        return None;
    }
    let mut r_perp = weighted_res.to_vec();
    let mut coords = vec![0.0_f64; p];
    two_pass_project_out(q1, &mut r_perp, &mut coords)?;

    let (tan_scale, tan_ssq) = scaled_sum_squares(coords);
    let (perp_scale, perp_ssq) = scaled_sum_squares(r_perp);
    if !perp_scale.is_finite() || perp_scale <= 0.0 || !perp_ssq.is_finite() || perp_ssq <= 0.0 {
        return None;
    }
    if !tan_scale.is_finite() || !tan_ssq.is_finite() || tan_ssq < 0.0 {
        return None;
    }
    if tan_scale == 0.0 || tan_ssq == 0.0 {
        return Some(0.0);
    }
    let ratio = (tan_scale / perp_scale) * ((tan_ssq / (p as f64)) / (perp_ssq / (df as f64))).sqrt();
    ratio.is_finite().then_some(normalize_zero(ratio))
}

/// Compute the Bates & Watts (1988, §2.2.3) relative-offset orthogonality convergence criterion
/// `sqrt((||Q_1^T r||_2^2 / p) / (||r - Q_1 (Q_1^T r)||_2^2 / df))`.
///
/// Uses column-equilibrated thin QR with two-pass Gram–Schmidt re-orthogonalization and scale-safe
/// `scaled_sum_squares`. Returns `None` on rank-deficient or ill-conditioned Jacobians, zero
/// normal residual (exact zero-residual fits), `p == 0`, `df == 0`, `n <= p`, or non-finite inputs.
///
/// Reference: Bates, D. M. & Watts, D. G. (1988). *Nonlinear Regression Analysis and Its
/// Applications*, §2.2.3 (Eq. 2.26). Wiley.
pub fn compute_relative_offset_orthogonality(j_mat: &DenseMatrix, weighted_res: &[f64], df: usize) -> Option<f64> {
    let n = j_mat.nrows();
    let p = j_mat.ncols();
    if p == 0 || df == 0 || n <= p || weighted_res.len() != n || !j_mat.all_finite() || !weighted_res.iter().all(|v| v.is_finite()) {
        return None;
    }
    let mut j_eq = DenseMatrix::zeros(n, p).ok()?;
    for c in 0..p {
        let d = j_mat.col_norm2(c);
        if !d.is_finite() || d <= 0.0 {
            return None;
        }
        let inv_d = 1.0 / d;
        let use_inv = inv_d.is_finite() && inv_d > 0.0;
        for r in 0..n {
            let v = j_mat.get(r, c)?;
            let scaled = if use_inv { v * inv_d } else { v / d };
            if !scaled.is_finite() {
                return None;
            }
            if let Some(slot) = j_eq.get_mut(r, c) {
                *slot = scaled;
            }
        }
    }
    let qr_eq = qr_col_pivoted(&j_eq).ok()?;
    if qr_eq.rank() < p {
        return None;
    }
    let q1 = qr_eq.thin_q().ok()?;
    relative_offset_from_q1(&q1, weighted_res, df)
}

/// Compute Bates & Watts (1980, 1988 Ch. 7) RMS intrinsic (`c^iota`) and parameter-effects
/// (`c^theta`) relative curvatures at `theta` using column-equilibrated thin QR and scale-safe
/// power-of-two central second differences.
///
/// Returns `None` on degenerate inputs (`p == 0`, `p > 10`, `df == 0`, `n <= p`,
/// `!sigma_w.is_finite() || sigma_w <= 0.0`, non-finite entries, rank-deficient or ill-conditioned
/// equilibrated `R_eq`, or failed model evaluations).
///
/// Reference: Bates, D. M. & Watts, D. G. (1980). Relative curvature measures of nonlinearity.
/// *Journal of the Royal Statistical Society, Series B* 42(1), 1–25.
///
/// Reference: Bates, D. M. & Watts, D. G. (1988). *Nonlinear Regression Analysis and Its
/// Applications*, Ch. 7 (§7.2–7.3). Wiley.
pub fn compute_bates_watts_curvature<F>(
    theta: &[f64],
    sqrt_weights: &[f64],
    j_mat: &DenseMatrix,
    sigma_w: f64,
    df: usize,
    confidence: ConfidenceLevel,
    mut eval_fn: F,
) -> Option<BatesWattsCurvature>
where
    F: FnMut(&[f64]) -> Option<Vec<f64>>,
{
    compute_bates_watts_curvature_into(theta, sqrt_weights, j_mat, sigma_w, df, confidence, |th, out| {
        if let Some(vals) = eval_fn(th)
            && vals.len() == out.len()
        {
            out.copy_from_slice(&vals);
            true
        } else {
            false
        }
    })
}

/// Zero-allocation Bates–Watts RMS curvature helper.
pub(crate) fn compute_bates_watts_curvature_into<F>(
    theta: &[f64],
    sqrt_weights: &[f64],
    j_mat: &DenseMatrix,
    sigma_w: f64,
    df: usize,
    confidence: ConfidenceLevel,
    mut eval_into: F,
) -> Option<BatesWattsCurvature>
where
    F: FnMut(&[f64], &mut [f64]) -> bool,
{
    let p = theta.len();
    let n = j_mat.nrows();
    if p == 0
        || p > MAX_CURVATURE_PARAMS
        || df == 0
        || n <= p
        || sqrt_weights.len() != n
        || j_mat.ncols() != p
        || !sigma_w.is_finite()
        || sigma_w <= 0.0
        || !theta.iter().all(|v| v.is_finite())
        || !sqrt_weights.iter().all(|v| v.is_finite() && *v >= 0.0)
    {
        return None;
    }
    let eq_qr = factor_equilibrated_thin_qr(j_mat)?;
    // Derive asymptotic standard errors directly from `R_eq^{-1}` and column norms `d_j` so the
    // power-of-two finite-difference step sizes match `diagnostics_hougaard.rs` identically.
    let mut se = Vec::with_capacity(p);
    let mut row_buf = vec![0.0_f64; p];
    for (j, &d_j) in eq_qr.col_norms.iter().enumerate() {
        for (a, slot) in row_buf.iter_mut().enumerate() {
            *slot = eq_qr.r_eq_inv.get(j, a).unwrap_or(0.0);
        }
        let row_norm = scaled_norm2(&row_buf);
        let se_j = (sigma_w / d_j) * row_norm;
        if !se_j.is_finite() || se_j <= 0.0 {
            return None;
        }
        se.push(se_j);
    }
    let mut f0 = vec![0.0_f64; n];
    if !eval_into(theta, &mut f0) || !f0.iter().all(|v| v.is_finite()) {
        return None;
    }
    let steps = compute_hougaard_steps(theta, &se);
    let active = vec![true; p];
    let mut sink = CurvatureOnlySink { accum: CurvatureAccum::try_new(sqrt_weights, &steps, sigma_w, &eq_qr)?, f0: &f0 };
    if !sweep_second_differences(theta, &steps, &active, n, &mut eval_into, &mut sink) {
        return None;
    }
    sink.accum.finalize(df, confidence)
}

struct CurvatureOnlySink<'a> {
    accum: CurvatureAccum<'a>,
    f0: &'a [f64],
}

impl SecondDiffSink for CurvatureOnlySink<'_> {
    fn on_diag(&mut self, j: usize, fp: &[f64], fm: &[f64]) {
        self.accum.record_diag(j, self.f0, fp, fm);
    }

    fn on_mixed(&mut self, j: usize, k: usize, samples: [&[f64]; 4]) {
        self.accum.record_mixed(j, k, samples);
    }
}

struct JointHougaardCurvatureSink<'a> {
    hougaard: HougaardAccum<'a>,
    curvature: Option<CurvatureAccum<'a>>,
    f0: &'a [f64],
    se: &'a [f64],
    steps: &'a [f64],
}

impl SecondDiffSink for JointHougaardCurvatureSink<'_> {
    fn on_diag(&mut self, j: usize, fp: &[f64], fm: &[f64]) {
        if let (Some(&se_j), Some(&hj)) = (self.se.get(j), self.steps.get(j)) {
            self.hougaard.record_diag(j, se_j / hj, self.f0, fp, fm);
        }
        if let Some(ca) = self.curvature.as_mut() {
            ca.record_diag(j, self.f0, fp, fm);
        }
    }

    fn on_mixed(&mut self, j: usize, k: usize, samples: [&[f64]; 4]) {
        if let (Some(&se_j), Some(&hj), Some(&se_k), Some(&hk)) = (self.se.get(j), self.steps.get(j), self.se.get(k), self.steps.get(k)) {
            self.hougaard.record_mixed((j, k), 0.25 * (se_j / hj) * (se_k / hk), samples);
        }
        if let Some(ca) = self.curvature.as_mut() {
            ca.record_mixed(j, k, samples);
        }
    }
}

/// Inputs for the combined single-sweep Hougaard skewness + Bates–Watts curvature +
/// relative-offset orthogonality computation in `finalize_fit_uncertainty`.
pub(crate) struct JointCurvatureInputs<'a> {
    pub(crate) theta: &'a [f64],
    pub(crate) sqrt_weights: &'a [f64],
    pub(crate) weighted_res: &'a [f64],
    pub(crate) j_mat: &'a DenseMatrix,
    pub(crate) se: &'a [f64],
    pub(crate) corr: &'a [Vec<f64>],
    pub(crate) sigma_w: f64,
    pub(crate) df: usize,
    pub(crate) confidence: ConfidenceLevel,
    pub(crate) compute_curvature: bool,
}

/// Compute Hougaard skewness `g1`, Bates–Watts RMS curvature `(c^iota, c^theta)`, and
/// relative-offset orthogonality in a single shared `O(p^2)` second-difference sweep with zero
/// extra model evaluations.
pub(crate) fn compute_hougaard_and_curvature_from_cov_into<F>(
    inputs: &JointCurvatureInputs<'_>,
    mut eval_into: F,
) -> (Vec<f64>, Option<BatesWattsCurvature>, Option<f64>)
where
    F: FnMut(&[f64], &mut [f64]) -> bool,
{
    let JointCurvatureInputs { theta, sqrt_weights, weighted_res, j_mat, se, corr, sigma_w, df, confidence, compute_curvature } = *inputs;
    let p = theta.len();
    let n = j_mat.nrows();
    if p == 0 || n == 0 || sqrt_weights.len() != n || j_mat.ncols() != p || se.len() < p || corr.len() < p || !sigma_w.is_finite() || sigma_w <= 0.0 {
        return (vec![f64::NAN; p], None, None);
    }
    let active: Vec<bool> = se.iter().take(p).map(|&s| s.is_finite() && s > 0.0).collect();
    if !active.iter().any(|&a| a) {
        return (vec![f64::NAN; p], None, None);
    }
    let mut f0 = vec![0.0_f64; n];
    if !eval_into(theta, &mut f0) {
        return (vec![f64::NAN; p], None, None);
    }
    let steps = compute_hougaard_steps(theta, se);

    let all_active = active.iter().all(|&a| a);
    let can_curvature = compute_curvature
        && all_active
        && p <= MAX_CURVATURE_PARAMS
        && df > 0
        && n > p
        && theta.iter().all(|v| v.is_finite())
        && sqrt_weights.iter().all(|v| v.is_finite() && *v >= 0.0)
        && f0.iter().all(|v| v.is_finite());

    let eq_qr = if can_curvature { factor_equilibrated_thin_qr(j_mat) } else { None };
    let rel_offset = eq_qr.as_ref().and_then(|qr_ref| relative_offset_from_q1(&qr_ref.q1, weighted_res, df));
    let curv_accum = eq_qr.as_ref().and_then(|qr_ref| CurvatureAccum::try_new(sqrt_weights, &steps, sigma_w, qr_ref));

    let mut w_flat = vec![0.0_f64; p * p * p];
    let mut sink = JointHougaardCurvatureSink {
        hougaard: HougaardAccum::new(sqrt_weights, j_mat, se, &active, sigma_w, &mut w_flat),
        curvature: curv_accum,
        f0: &f0,
        se,
        steps: &steps,
    };
    let ok = sweep_second_differences(theta, &steps, &active, n, &mut eval_into, &mut sink);
    let JointHougaardCurvatureSink { hougaard: _, curvature: curv_opt, .. } = sink;
    if !ok {
        return (vec![f64::NAN; p], None, rel_offset);
    }
    let curvature = curv_opt.and_then(|ca| ca.finalize(df, confidence));
    let hougaard = finalize_hougaard_g1(p, &active, corr, &w_flat);
    (hougaard, curvature, rel_offset)
}

/// Format an RMS + scaled curvature summary cell for the Goodness of Fit tab.
pub(crate) fn format_curvature_cell(rms: f64, scaled: f64) -> String {
    format!("{} (scaled: {})", format_adaptive_scalar(rms, 4), format_adaptive_scalar(scaled, 4))
}

/// Emit hookable curvature and relative-offset orthogonality scalar entries onto `result`.
pub(crate) fn append_curvature_scalars(result: &mut ResultSheet, fit: &NonlinearFitResult) {
    let push_pair = |scalars: &mut Vec<ResultScalarEntry>, curv: Option<&BatesWattsCurvature>, rel_off: Option<f64>, ds_idx: Option<usize>| {
        if let Some(c) = curv {
            if c.intrinsic_rms.is_finite() {
                scalars.push(ResultScalarEntry {
                    key: "bates_watts_c_intrinsic".to_owned(),
                    data_set_index: ds_idx,
                    value: c.intrinsic_rms,
                    units: None,
                });
            }
            if c.parameter_effects_rms.is_finite() {
                scalars.push(ResultScalarEntry {
                    key: "bates_watts_c_param_effects".to_owned(),
                    data_set_index: ds_idx,
                    value: c.parameter_effects_rms,
                    units: None,
                });
            }
        }
        if let Some(ro) = rel_off.filter(|v| v.is_finite()) {
            scalars.push(ResultScalarEntry { key: "relative_offset_orthogonality".to_owned(), data_set_index: ds_idx, value: ro, units: None });
        }
    };
    if fit.is_independent_multi_dataset() {
        for ds in &fit.datasets {
            if ds.is_converged_or_ambiguous() {
                push_pair(&mut result.scalars, ds.curvature.as_ref(), ds.relative_offset_orthogonality, Some(ds.data_set_index));
            }
        }
    } else {
        push_pair(&mut result.scalars, fit.curvature.as_ref(), fit.relative_offset_orthogonality, None);
    }
}

/// Build an `SP3.3`-compliant factual checklist warning for a single [`BatesWattsCurvature`] when
/// `intrinsic_scaled > 0.5` or `parameter_effects_scaled > 0.5` (returns `None` otherwise).
pub(crate) fn build_curvature_checklist_item(curv: &BatesWattsCurvature, ds_suffix: Option<&str>) -> Option<ChecklistItem> {
    let high_intrinsic = curv.intrinsic_scaled.is_finite() && curv.intrinsic_scaled > CURVATURE_SCALED_GUIDE;
    let high_param = curv.parameter_effects_scaled.is_finite() && curv.parameter_effects_scaled > CURVATURE_SCALED_GUIDE;
    if !high_intrinsic && !high_param {
        return None;
    }
    let ci_s = format_adaptive_scalar(curv.intrinsic_scaled, 3);
    let ct_s = format_adaptive_scalar(curv.parameter_effects_scaled, 3);
    let with_suffix = |base: &str| match ds_suffix {
        Some(name) => format!("{base} ({name})"),
        None => base.to_owned(),
    };
    let (assumption, metric, explanation) = match (high_intrinsic, high_param) {
        (true, true) => (
            with_suffix("Bates-Watts relative curvature"),
            format!("c_iota*sqrt(F) = {ci_s}, c_theta*sqrt(F) = {ct_s} (guide 0.5)"),
            format!(
                "Both intrinsic expectation-surface curvature (c_iota*sqrt(F) = {ci_s} > 0.5) and parameter-effects curvature (c_theta*sqrt(F) = {ct_s} > 0.5) exceed the planar-approximation guide; linear-approximation F-tests, delta-method bands, and symmetric Wald CIs may be inaccurate."
            ),
        ),
        (true, false) => (
            with_suffix("Intrinsic curvature (Bates-Watts)"),
            format!("c_iota*sqrt(F) = {ci_s} (guide 0.5)"),
            format!(
                "Expectation-surface (intrinsic) curvature exceeds the planar-approximation guide (c_iota*sqrt(F) = {ci_s} > 0.5); linear-approximation F-tests and delta-method bands may be distorted."
            ),
        ),
        (false, true) => (
            with_suffix("Parameter-effects curvature (Bates-Watts)"),
            format!("c_theta*sqrt(F) = {ct_s}, c_iota*sqrt(F) = {ci_s} (guide 0.5)"),
            format!(
                "Parameter-effects curvature exceeds the planar-approximation guide (c_theta*sqrt(F) = {ct_s} > 0.5) while intrinsic curvature is small (c_iota*sqrt(F) = {ci_s}); symmetric Wald CIs may be inaccurate relative to profile-likelihood intervals."
            ),
        ),
        (false, false) => return None,
    };
    Some(ChecklistItem { assumption, status: ChecklistStatus::Warn, diagnostic_metric: Some(metric), explanation, remediation: None })
}

/// Append Bates–Watts curvature checklist warnings for global/single or independent multi-dataset fits.
pub(crate) fn append_curvature_checklist_items(
    result: &mut ResultSheet,
    fit: &NonlinearFitResult,
    ds_names: &std::collections::HashMap<usize, String>,
    is_robust: bool,
) {
    if is_robust {
        return;
    }
    if fit.is_independent_multi_dataset() {
        for ds in &fit.datasets {
            if ds.is_converged_or_ambiguous()
                && let Some(curv) = &ds.curvature
            {
                let fallback = format!("DS{}", ds.data_set_index + 1);
                let name = ds_names.get(&ds.data_set_index).map_or(fallback.as_str(), String::as_str);
                if let Some(item) = build_curvature_checklist_item(curv, Some(name)) {
                    result.checklist.push(item);
                }
            }
        }
    } else if let Some(curv) = &fit.curvature
        && let Some(item) = build_curvature_checklist_item(curv, None)
    {
        result.checklist.push(item);
    }
}

#[cfg(test)]
#[path = "diagnostics_curvature_tests.rs"]
mod tests;
