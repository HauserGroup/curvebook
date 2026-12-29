//! Dimensionless scale-safe Hougaard (1985) parameter skewness computation.
//!
//! Reference: Hougaard, P. (1985). The appropriateness of the asymptotic distribution in a
//! nonlinear regression model in relation to curvature. *Journal of the Royal Statistical Society,
//! Series B* 47, 103–114.
//!
//! Reference: Ratkowsky, D. A. (1990). *Handbook of Nonlinear Regression Models*. Marcel Dekker.
//!
//! Reference: Press, W. H., Teukolsky, S. A., Vetterling, W. T. & Flannery, B. P. (2007).
//! *Numerical Recipes*, 3rd ed., §5.7. Cambridge University Press.

use curvebook_math::linalg::DenseMatrix;
use curvebook_math::sum::NeumaierSum;

/// Compute signed Hougaard skewness `g_{1,i}` for each free parameter using second-order
/// finite differences of the model prediction vector `eval_fn(theta) -> Option<Vec<f64>>`.
///
/// Hougaard (1985) skewness in the form given by Ratkowsky (1990):
/// `g_{1,i} = -s * sum_{jkl} L_ij L_ik L_il (W_jkl + W_kjl + W_ljk) / L_ii^{3/2}`, with
/// `L = (J^T J)^{-1}` and `W_jkl = sum_m (d f_m / d theta_j)(d^2 f_m / d theta_k d theta_l)`
/// (weighted). Evaluates in dimensionless standardised coordinates (`SE_j / sigma` and
/// correlation matrix `R_ij`) so extreme parameter/data scales (e.g. `1e-160`) never overflow
/// `1 / h^2` or `(J^T J)^{-1}`. Entries are `f64::NAN` whenever skewness cannot be computed.
pub fn compute_hougaard_skewness<F>(
    theta: &[f64],
    sqrt_weights: &[f64],
    j_mat: &DenseMatrix,
    cov_unscaled: &DenseMatrix,
    sigma: f64,
    mut eval_fn: F,
) -> Vec<f64>
where
    F: FnMut(&[f64]) -> Option<Vec<f64>>,
{
    compute_hougaard_skewness_into(theta, sqrt_weights, j_mat, cov_unscaled, sigma, |th, out| {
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

/// Zero-allocation Hougaard skewness helper from unscaled covariance `L = (J^T J)^{-1}`.
pub(crate) fn compute_hougaard_skewness_into<F>(
    theta: &[f64],
    sqrt_weights: &[f64],
    j_mat: &DenseMatrix,
    cov_unscaled: &DenseMatrix,
    sigma: f64,
    eval_into: F,
) -> Vec<f64>
where
    F: FnMut(&[f64], &mut [f64]) -> bool,
{
    let p = theta.len();
    if p == 0 || !sigma.is_finite() || sigma <= 0.0 {
        return vec![f64::NAN; p];
    }
    let mut se = vec![f64::NAN; p];
    let mut sqrt_diag = vec![f64::NAN; p];
    for (j, (se_slot, sd_slot)) in se.iter_mut().zip(sqrt_diag.iter_mut()).enumerate() {
        let l_jj = cov_unscaled.get(j, j).unwrap_or(f64::NAN);
        if l_jj.is_finite() && l_jj > 0.0 {
            let sd = l_jj.sqrt();
            *sd_slot = sd;
            let s = sigma * sd;
            if s.is_finite() && s > 0.0 {
                *se_slot = s;
            }
        }
    }
    let mut corr = vec![vec![0.0_f64; p]; p];
    for (i, (&sd_i, corr_row)) in sqrt_diag.iter().zip(corr.iter_mut()).enumerate() {
        if !sd_i.is_finite() || sd_i <= 0.0 {
            continue;
        }
        for (j, (&sd_j, cell)) in sqrt_diag.iter().zip(corr_row.iter_mut()).enumerate() {
            if !sd_j.is_finite() || sd_j <= 0.0 {
                continue;
            }
            if i == j {
                *cell = 1.0;
            } else {
                let l_ij = cov_unscaled.get(i, j).unwrap_or(f64::NAN);
                let r = (l_ij / sd_i) / sd_j;
                *cell = if r.is_finite() { r } else { f64::NAN };
            }
        }
    }
    compute_hougaard_skewness_from_cov_into(theta, sqrt_weights, j_mat, &se, &corr, sigma, eval_into)
}

/// Scale-safe zero-allocation Hougaard skewness helper consuming parameter standard errors `se`
/// and correlation matrix `corr` directly (never forming `(J^T J)^{-1}` or `1 / h^2`).
pub(crate) fn compute_hougaard_skewness_from_cov_into<F>(
    theta: &[f64],
    sqrt_weights: &[f64],
    j_mat: &DenseMatrix,
    se: &[f64],
    corr: &[Vec<f64>],
    sigma: f64,
    mut eval_into: F,
) -> Vec<f64>
where
    F: FnMut(&[f64], &mut [f64]) -> bool,
{
    let p = theta.len();
    let n = j_mat.nrows();
    if p == 0 || n == 0 || sqrt_weights.len() != n || j_mat.ncols() != p || se.len() < p || corr.len() < p || !sigma.is_finite() || sigma <= 0.0 {
        return vec![f64::NAN; p];
    }
    let active: Vec<bool> = se.iter().take(p).map(|&s| s.is_finite() && s > 0.0).collect();
    if !active.iter().any(|&a| a) {
        return vec![f64::NAN; p];
    }
    let mut f0 = vec![0.0_f64; n];
    if !eval_into(theta, &mut f0) {
        return vec![f64::NAN; p];
    }

    // Press et al. (2007, §5.7): exact power-of-two step from parameter magnitude and SE.
    let steps: Vec<f64> = theta
        .iter()
        .zip(se.iter())
        .map(|(&t, &se_j)| {
            let at = if t.is_finite() { t.abs() } else { 0.0 };
            let base_t = if at > 0.0 { 2.0_f64.powi((at.log2().floor() as i32 - 12).max(-1020)) } else { 0.0 };
            let base_se = if se_j.is_finite() && se_j > 0.0 { 2.0_f64.powi((se_j.log2().floor() as i32 - 10).max(-1020)) } else { 0.0 };
            let h = base_t.max(base_se);
            if h > 0.0 && h.is_finite() {
                h
            } else if at > 0.0 {
                at
            } else {
                2.0_f64.powi(-13)
            }
        })
        .collect();
    let inputs = HougaardTensorInputs { theta, f0: &f0, steps: &steps, sqrt_weights, j_mat, se, active: &active, sigma };
    let Some(w_hat) = build_hougaard_w_hat_tensor(&inputs, &mut eval_into) else {
        return vec![f64::NAN; p];
    };

    let mut out = Vec::with_capacity(p);
    for (i, &is_act_i) in active.iter().enumerate() {
        if !is_act_i {
            out.push(f64::NAN);
            continue;
        }
        let mut s_acc = NeumaierSum::new();
        for (j, &act_j) in active.iter().enumerate() {
            if !act_j {
                continue;
            }
            let r_ij = corr.get(i).and_then(|r| r.get(j)).copied().unwrap_or(f64::NAN);
            for (k, &act_k) in active.iter().enumerate() {
                if !act_k {
                    continue;
                }
                let r_ik = corr.get(i).and_then(|r| r.get(k)).copied().unwrap_or(f64::NAN);
                for (l, &act_l) in active.iter().enumerate() {
                    if !act_l {
                        continue;
                    }
                    let r_il = corr.get(i).and_then(|r| r.get(l)).copied().unwrap_or(f64::NAN);
                    let (Some(&w_jkl), Some(&w_kjl), Some(&w_ljk)) =
                        (w_hat.get((j * p + k) * p + l), w_hat.get((k * p + j) * p + l), w_hat.get((l * p + j) * p + k))
                    else {
                        return vec![f64::NAN; p];
                    };
                    s_acc.add(r_ij * r_ik * r_il * (w_jkl + w_kjl + w_ljk));
                }
            }
        }
        let g1 = -s_acc.total();
        out.push(if g1.is_finite() { if g1 == 0.0 { 0.0 } else { g1 } } else { f64::NAN });
    }
    out
}

struct HougaardAccum<'a> {
    p: usize,
    n: usize,
    sqrt_weights: &'a [f64],
    j_mat: &'a DenseMatrix,
    se: &'a [f64],
    active: &'a [bool],
    sigma: f64,
    w_flat: &'a mut [f64],
    accs: Vec<NeumaierSum>,
}

impl<'a> HougaardAccum<'a> {
    fn new(sqrt_weights: &'a [f64], j_mat: &'a DenseMatrix, se: &'a [f64], active: &'a [bool], sigma: f64, w_flat: &'a mut [f64]) -> Self {
        let p = se.len();
        let n = sqrt_weights.len();
        Self { p, n, sqrt_weights, j_mat, se, active, sigma, w_flat, accs: vec![NeumaierSum::new(); p] }
    }

    fn record_diag(&mut self, j: usize, se_over_h: f64, f0: &[f64], fp: &[f64], fm: &[f64]) {
        for acc in &mut self.accs {
            *acc = NeumaierSum::new();
        }
        let scale_d2 = se_over_h * se_over_h;
        for (m, (((&fp_m, &f0_m), &fm_m), &sw_m)) in fp.iter().zip(f0.iter()).zip(fm.iter()).zip(self.sqrt_weights.iter()).enumerate().take(self.n) {
            let d2_dimless = ((sw_m * ((fp_m - f0_m) - (f0_m - fm_m))) / self.sigma) * scale_d2;
            for (g, acc) in self.accs.iter_mut().enumerate() {
                if self.active.get(g).copied().unwrap_or(false) {
                    let j_dimless = (self.j_mat.get(m, g).unwrap_or(0.0) * self.se.get(g).copied().unwrap_or(0.0)) / self.sigma;
                    acc.add(j_dimless * d2_dimless);
                }
            }
        }
        for (g, acc) in self.accs.iter().enumerate() {
            if let Some(slot) = self.w_flat.get_mut((g * self.p + j) * self.p + j) {
                *slot = acc.total();
            }
        }
    }

    fn record_mixed(&mut self, pair: (usize, usize), scale_d2: f64, samples: [&[f64]; 4]) {
        let (j, k) = pair;
        let [fpp, fpm, fmp, fmm] = samples;
        for acc in &mut self.accs {
            *acc = NeumaierSum::new();
        }
        for (m, ((((&fpp_m, &fpm_m), &fmp_m), &fmm_m), &sw_m)) in
            fpp.iter().zip(fpm.iter()).zip(fmp.iter()).zip(fmm.iter()).zip(self.sqrt_weights.iter()).enumerate().take(self.n)
        {
            let d2_dimless = ((sw_m * (fpp_m - fpm_m - fmp_m + fmm_m)) / self.sigma) * scale_d2;
            for (g, acc) in self.accs.iter_mut().enumerate() {
                if self.active.get(g).copied().unwrap_or(false) {
                    let j_dimless = (self.j_mat.get(m, g).unwrap_or(0.0) * self.se.get(g).copied().unwrap_or(0.0)) / self.sigma;
                    acc.add(j_dimless * d2_dimless);
                }
            }
        }
        for (g, acc) in self.accs.iter().enumerate() {
            let val = acc.total();
            if let Some(slot) = self.w_flat.get_mut((g * self.p + j) * self.p + k) {
                *slot = val;
            }
            if let Some(slot) = self.w_flat.get_mut((g * self.p + k) * self.p + j) {
                *slot = val;
            }
        }
    }
}

struct HougaardTensorInputs<'a> {
    theta: &'a [f64],
    f0: &'a [f64],
    steps: &'a [f64],
    sqrt_weights: &'a [f64],
    j_mat: &'a DenseMatrix,
    se: &'a [f64],
    active: &'a [bool],
    sigma: f64,
}

fn build_hougaard_w_hat_tensor<F>(inputs: &HougaardTensorInputs<'_>, eval_into: &mut F) -> Option<Vec<f64>>
where
    F: FnMut(&[f64], &mut [f64]) -> bool,
{
    let HougaardTensorInputs { theta, f0, steps, sqrt_weights, j_mat, se, active, sigma } = *inputs;
    let p = theta.len();
    let n = f0.len();
    let mut w_flat = vec![0.0_f64; p * p * p];
    let mut accum = HougaardAccum::new(sqrt_weights, j_mat, se, active, sigma, &mut w_flat);

    let mut work = theta.to_vec();
    let mut fp = vec![0.0_f64; n];
    let mut fm = vec![0.0_f64; n];
    let mut fmp = vec![0.0_f64; n];
    let mut fmm = vec![0.0_f64; n];

    for (j, (&tj, &hj)) in theta.iter().zip(steps.iter()).enumerate() {
        if !active.get(j).copied().unwrap_or(false) {
            continue;
        }
        let se_j = *se.get(j)?;
        let se_over_hj = se_j / hj;
        *work.get_mut(j)? = tj + hj;
        if !eval_into(&work, &mut fp) {
            return None;
        }
        *work.get_mut(j)? = tj - hj;
        if !eval_into(&work, &mut fm) {
            return None;
        }
        *work.get_mut(j)? = tj;
        accum.record_diag(j, se_over_hj, f0, &fp, &fm);

        for (k, (&tk, &hk)) in theta.iter().zip(steps.iter()).enumerate().skip(j + 1) {
            if !active.get(k).copied().unwrap_or(false) {
                continue;
            }
            let se_k = *se.get(k)?;
            let scale_d2 = 0.25 * se_over_hj * (se_k / hk);
            *work.get_mut(j)? = tj + hj;
            *work.get_mut(k)? = tk + hk;
            if !eval_into(&work, &mut fp) {
                return None;
            }
            *work.get_mut(k)? = tk - hk;
            if !eval_into(&work, &mut fm) {
                return None;
            }
            *work.get_mut(j)? = tj - hj;
            *work.get_mut(k)? = tk + hk;
            if !eval_into(&work, &mut fmp) {
                return None;
            }
            *work.get_mut(k)? = tk - hk;
            if !eval_into(&work, &mut fmm) {
                return None;
            }
            *work.get_mut(j)? = tj;
            *work.get_mut(k)? = tk;
            accum.record_mixed((j, k), scale_d2, [&fp, &fm, &fmp, &fmm]);
        }
    }
    Some(w_flat)
}
