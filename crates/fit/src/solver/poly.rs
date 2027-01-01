//! Centered/scaled polynomial solving for raw polynomial equations (`polynomial_2`..`polynomial_6`).
//!
//! Raw monomials $1, X, X^2, \dots, X^d$ become severely collinear on offset predictors such as
//! calendar years ($X \approx 2000$), spreadsheet date serials ($X \approx 45{,}000$), or Unix
//! timestamps ($X \approx 1.7 \times 10^9$), causing Vandermonde precision loss during optimization
//! and false `dependency > 0.9999` ambiguity triggers. Fitting in centered/scaled coordinates
//! $u = (X - \mu_x) / s_x \in [-1, 1]$ and mapping estimates $\hat{B} = M \hat{c}$ and
//! covariance $\mathrm{Cov}(\hat{B}) = A A^\top$ (where $C_u = L_u L_u^\top$, $A = M (\hat{\sigma}_w L_u)$)
//! back to the raw basis preserves translation invariance, full accuracy, and centered
//! identifiability diagnostics.
//!
//! References:
//! - Bates, D. M. & Watts, D. G. (1988). *Nonlinear Regression Analysis and Its Applications*. Wiley.
//! - Belsley, D. A., Kuh, E. & Welsch, R. E. (1980). *Regression Diagnostics*. Wiley.
//! - Seber, G. A. F. & Wild, C. J. (1989). *Nonlinear Regression*. Wiley.

use curvebook_doc::{CiBound, FitMethod, IdentifiabilityMode};
use curvebook_math::SafeClamp;
use curvebook_math::linalg::{DenseMatrix, sym_eigen};
use curvebook_math::sum::{NeumaierSum, scaled_norm2};

use crate::diagnostics::CovarianceDiagnostics;
use crate::solver::fit::FinalizedUncertainty;
use crate::solver::inference::wald_ci_bounds;
use crate::solver::layout::{ObsRecord, ParameterLayout};
use crate::solver::lm::LmRunOutput;
use crate::solver::results::SolverConfig;
use curvebook_fit_models::library::ParametricModel;
use curvebook_fit_models::types::{DataPoint, DatasetSeries, EquationCategory, HookContext};

/// Return the polynomial degree `2..=6` if `model_id` is a raw built-in polynomial (`polynomial_2`..`polynomial_6`).
pub(crate) fn raw_polynomial_degree(model_id: &str) -> Option<usize> {
    match model_id {
        "polynomial_2" => Some(2),
        "polynomial_3" => Some(3),
        "polynomial_4" => Some(4),
        "polynomial_5" => Some(5),
        "polynomial_6" => Some(6),
        _ => None,
    }
}

/// Centered/scaled proxy model solving $y = \sum_{k=0}^d c_k ((x - \mu_x)/s_x)^k$ while
/// reporting the original raw polynomial equation ID and parameter names.
pub(in crate::solver) struct CenteredRawPolyModel {
    degree: usize,
    id: String,
    name: String,
    category: EquationCategory,
    param_names: Vec<String>,
    mu_x: f64,
    s_x: f64,
}

impl CenteredRawPolyModel {
    pub(in crate::solver) const fn centering(&self) -> (f64, f64) {
        (self.mu_x, self.s_x)
    }

    fn eval_horner_u(&self, u: f64, params: &[f64]) -> Option<f64> {
        let &last = params.get(self.degree)?;
        if !u.is_finite() || !last.is_finite() {
            return None;
        }
        let mut acc = last;
        for &c in params.get(..self.degree)?.iter().rev() {
            if !c.is_finite() {
                return None;
            }
            acc = acc * u + c;
        }
        acc.is_finite().then_some(acc)
    }

    /// Build the $(d+1) \times (d+1)$ upper-triangular transformation matrix $M$ mapping
    /// centered coefficients $c$ to raw monomial coefficients $B = M c$:
    /// $M_{j,k} = \binom{k}{j} (-\mu_x)^{k-j} / s_x^k$ for $j \le k$.
    fn basis_matrix(&self) -> Option<Vec<Vec<f64>>> {
        let p = self.degree + 1;
        let inv_s = 1.0 / self.s_x;
        let ratio = -self.mu_x * inv_s;
        if !inv_s.is_finite() || inv_s <= 0.0 || !ratio.is_finite() {
            return None;
        }
        // Build via Pascal / binomial recurrence on column polynomials:
        // col k has coefficients of ((x - mu_x)/s_x)^k = (x / s_x - mu_x / s_x)^k.
        // Multiply column k-1 by (inv_s * x + ratio): M[j, k] = ratio * M[j, k-1] + inv_s * M[j-1, k-1].
        let mut m = vec![vec![0.0_f64; p]; p];
        *m.first_mut().and_then(|r| r.first_mut())? = 1.0;
        for k in 1..p {
            for j in 0..=k {
                let mut val = ratio * m.get(j).and_then(|r| r.get(k - 1)).copied()?;
                if j > 0 {
                    val += inv_s * m.get(j - 1).and_then(|r| r.get(k - 1)).copied()?;
                }
                if !val.is_finite() || (j == k && val == 0.0) {
                    return None;
                }
                *m.get_mut(j).and_then(|r| r.get_mut(k))? = val;
            }
        }
        Some(m)
    }
}

impl ParametricModel for CenteredRawPolyModel {
    fn id(&self) -> &str {
        &self.id
    }

    fn name(&self) -> &str {
        &self.name
    }

    fn category(&self) -> EquationCategory {
        self.category
    }

    fn param_names(&self) -> &[String] {
        &self.param_names
    }

    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let x0 = x.first().copied()?;
        if !x0.is_finite() || params.len() < self.degree + 1 {
            return None;
        }
        let u = (x0 - self.mu_x) / self.s_x;
        self.eval_horner_u(u, params)
    }

    fn grad(&self, x: &[f64], _params: &[f64], _dataset_index: usize, out: &mut [f64]) -> bool {
        let Some(&x0) = x.first() else {
            return false;
        };
        if !x0.is_finite() || out.len() < self.degree + 1 {
            return false;
        }
        let u = (x0 - self.mu_x) / self.s_x;
        if !u.is_finite() {
            return false;
        }
        let Some(out_slice) = out.get_mut(..=self.degree) else {
            return false;
        };
        let mut pow = 1.0_f64;
        for slot in out_slice {
            if !pow.is_finite() {
                return false;
            }
            *slot = pow;
            pow *= u;
        }
        true
    }

    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let mut finite_ys = Vec::with_capacity(points.len());
        let mut y_sum = NeumaierSum::new();
        for pt in points {
            if pt.y.is_finite() {
                finite_ys.push(pt.y);
                y_sum.add(pt.y);
            }
        }
        let mean_y = if finite_ys.is_empty() {
            0.0
        } else if curvebook_math::varies_only_by_rounding(&finite_ys) {
            finite_ys.first().copied().unwrap_or(0.0)
        } else {
            y_sum.total() / (finite_ys.len() as f64)
        };
        let mut init = vec![0.0_f64; self.degree + 1];
        if let Some(first) = init.first_mut() {
            *first = mean_y;
        }
        init
    }
}

/// Active centering context and centered parameter layout for an unconstrained single-dataset raw polynomial.
pub(in crate::solver) struct PreparedCenteredPoly {
    pub(in crate::solver) ctx: CenteredPolyContext,
    pub(in crate::solver) c_layout: ParameterLayout,
}

/// Raw-basis parameters and uncertainty diagnostics mapped back from a centered polynomial solve.
pub(in crate::solver) struct MappedRawUncertainty {
    pub(in crate::solver) theta: Vec<f64>,
    pub(in crate::solver) cov: CovarianceDiagnostics,
    pub(in crate::solver) hougaard: Vec<f64>,
    pub(in crate::solver) profile_cis: Vec<(CiBound, CiBound)>,
}

/// Prepare a centered/scaled polynomial proxy model and layout if `orig_model` is an unconstrained,
/// non-relational, single-dataset raw polynomial (`polynomial_2`..`polynomial_6`).
pub(in crate::solver) fn prepare_centered_solve(
    orig_model: &dyn ParametricModel,
    orig_layout: &ParameterLayout,
    obs: &[ObsRecord],
    datasets: &[DatasetSeries],
) -> Option<PreparedCenteredPoly> {
    let ctx = CenteredPolyContext::try_new(orig_model, orig_layout, obs)?;
    let c_layout = ParameterLayout::build_with_constraints(&ctx.model, datasets, &HookContext::default(), &[], &[]).ok()?;
    Some(PreparedCenteredPoly { ctx, c_layout })
}

/// Active centering context for a single-dataset, unconstrained raw polynomial solve.
pub(in crate::solver) struct CenteredPolyContext {
    pub(in crate::solver) model: CenteredRawPolyModel,
    pub(in crate::solver) basis_m: Vec<Vec<f64>>,
}

impl CenteredPolyContext {
    /// Construct a centered solver proxy when `orig_model` is an unconstrained, non-relational,
    /// single-dataset raw polynomial (`polynomial_2`..`polynomial_6`) with finite nonzero $X$ spread.
    pub(in crate::solver) fn try_new(orig_model: &dyn ParametricModel, layout: &ParameterLayout, obs: &[ObsRecord]) -> Option<Self> {
        let degree = raw_polynomial_degree(orig_model.id())?;
        if layout.n_datasets != 1 || layout.has_relational || layout.k_free() != degree + 1 {
            return None;
        }
        if layout.free_slots.iter().any(|s| s.lower.is_some() || s.upper.is_some()) {
            return None;
        }
        let mut x_sum = NeumaierSum::new();
        let mut n = 0_usize;
        for rec in obs {
            let x0 = rec.point.x.first().copied()?;
            if !x0.is_finite() {
                return None;
            }
            x_sum.add(x0);
            n += 1;
        }
        if n == 0 {
            return None;
        }
        let mu_x = x_sum.total() / (n as f64);
        if !mu_x.is_finite() {
            return None;
        }
        let mut s_x = 0.0_f64;
        for rec in obs {
            let x0 = rec.point.x.first().copied()?;
            let d = (x0 - mu_x).abs();
            if d.is_finite() && d > s_x {
                s_x = d;
            }
        }
        if !s_x.is_finite() || s_x <= 0.0 {
            return None;
        }
        let model = CenteredRawPolyModel {
            degree,
            id: orig_model.id().to_owned(),
            name: orig_model.name().to_owned(),
            category: orig_model.category(),
            param_names: orig_model.param_names().to_vec(),
            mu_x,
            s_x,
        };
        let basis_m = model.basis_matrix()?;
        Some(Self { model, basis_m })
    }

    /// Convert raw monomial coefficients `B` (`sum_j B_j x^j`) into centered/scaled coordinates
    /// `c` (`sum_k c_k ((x - mu_x)/s_x)^k`) via Horner Taylor shift at `mu_x` followed by `s_x^k`
    /// scaling. Returns `None` if dimensions mismatch or any intermediate overflows.
    pub(in crate::solver) fn raw_to_centered_theta(&self, raw: &[f64]) -> Option<Vec<f64>> {
        let p = self.model.degree + 1;
        if raw.len() != p || raw.iter().any(|v| !v.is_finite()) {
            return None;
        }
        let mu = self.model.mu_x;
        let sx = self.model.s_x;
        let mut coeffs = raw.to_vec();
        for k in 0..self.model.degree {
            for j in (k..self.model.degree).rev() {
                let next = coeffs.get(j + 1).copied()?;
                let cur = coeffs.get_mut(j)?;
                *cur += mu * next;
                if !cur.is_finite() {
                    return None;
                }
            }
        }
        let mut s_pow = 1.0_f64;
        for c in &mut coeffs {
            *c *= s_pow;
            if !c.is_finite() {
                return None;
            }
            s_pow *= sx;
        }
        Some(coeffs)
    }

    /// Map centered fitted parameters, covariance, symmetric Wald CIs, Hougaard skewness, and
    /// profile CIs back to raw polynomial coordinates $B = M c$, preserving centered
    /// `dependencies`, `numerical_rank`, and `ambiguous` status.
    pub(in crate::solver) fn transform_to_raw(
        &self,
        c_lm: &LmRunOutput,
        c_unc: &FinalizedUncertainty,
        df: usize,
        config: &SolverConfig,
    ) -> MappedRawUncertainty {
        let p = self.basis_m.len();
        let mut raw_theta = vec![0.0_f64; p];
        for (dst, row) in raw_theta.iter_mut().zip(self.basis_m.iter()) {
            let mut acc = NeumaierSum::new();
            for (k, &m_jk) in row.iter().enumerate() {
                let c_k = c_lm.theta.get(k).copied().unwrap_or(0.0);
                acc.add(m_jk * c_k);
            }
            *dst = acc.total();
        }

        let is_robust = config.method == FitMethod::RobustCauchy;
        let report_all = config.identifiability_mode == Some(IdentifiabilityMode::ReportAll);
        let can_compute_cov = !is_robust
            && c_unc.sigma_w.is_finite()
            && (!c_unc.cov.ambiguous || report_all)
            && c_unc.cov.standard_errors.iter().all(|v| v.is_finite());

        let raw_cov = if can_compute_cov && let Some(cov_u) = c_unc.cov_unscaled.as_ref() {
            self.transformed_covariance(&raw_theta, cov_u, c_unc)
        } else {
            None
        }
        .unwrap_or_else(|| CovarianceDiagnostics {
            standard_errors: vec![f64::NAN; p],
            symmetric_ci_lower: vec![f64::NAN; p],
            symmetric_ci_upper: vec![f64::NAN; p],
            covariance_matrix: vec![vec![f64::NAN; p]; p],
            correlation_matrix: vec![vec![f64::NAN; p]; p],
            dependencies: c_unc.cov.dependencies.clone(),
            numerical_rank: c_unc.cov.numerical_rank,
            ambiguous: c_unc.cov.ambiguous,
        });

        let raw_profile_cis = if !is_robust
            && !c_unc.profile_cis.is_empty()
            && c_unc.profile_cis.iter().all(|&(lo, hi)| matches!((lo, hi), (CiBound::Unavailable, CiBound::Unavailable)))
        {
            vec![(CiBound::Unavailable, CiBound::Unavailable); p]
        } else if is_robust || !raw_cov.standard_errors.iter().all(|v| v.is_finite()) {
            vec![(CiBound::Open, CiBound::Open); p]
        } else if report_all {
            let mut cov_tmp = raw_cov.clone();
            cov_tmp.ambiguous = false;
            wald_ci_bounds(&cov_tmp, df)
        } else {
            wald_ci_bounds(&raw_cov, df)
        };

        // Polynomial models are linear in coefficients; Hougaard skewness is identically 0
        // whenever inference is available and valid (NaN when robust or ambiguous/unmasked).
        let raw_hougaard: Vec<f64> = (0..p)
            .map(|j| {
                if !is_robust
                    && !c_unc.identifiability.unstable.get(j).copied().unwrap_or(false)
                    && raw_cov.standard_errors.get(j).is_some_and(|v| v.is_finite())
                {
                    0.0
                } else {
                    f64::NAN
                }
            })
            .collect();

        MappedRawUncertainty { theta: raw_theta, cov: raw_cov, hougaard: raw_hougaard, profile_cis: raw_profile_cis }
    }

    fn transformed_covariance(&self, raw_theta: &[f64], cov_unscaled: &DenseMatrix, c_unc: &FinalizedUncertainty) -> Option<CovarianceDiagnostics> {
        let sigma_w = c_unc.sigma_w;
        let t_crit = c_unc.t_crit;
        let numerical_rank = c_unc.cov.numerical_rank;
        let ambiguous = c_unc.cov.ambiguous;
        let centered_deps = c_unc.cov.dependencies.as_slice();
        let p = self.basis_m.len();
        if raw_theta.len() < p {
            return None;
        }
        let eig = sym_eigen(cov_unscaled).ok()?;
        let eigvals = &eig.eigenvalues;
        let eigvecs = &eig.eigenvectors;

        // Factor C_u = sum_r lambda_r v_r v_r^T, so Cov(B) = A A^T with A = M * (sigma_w * V * sqrt(lambda_+)).
        let mut a = vec![vec![0.0_f64; p]; p];
        for (r, &lam) in eigvals.iter().enumerate().take(p) {
            if !lam.is_finite() || lam <= 0.0 {
                continue;
            }
            let scale = sigma_w * lam.sqrt();
            for (a_row, b_row) in a.iter_mut().zip(self.basis_m.iter()) {
                let mut acc = NeumaierSum::new();
                for (k, &m_jk) in b_row.iter().enumerate().take(p) {
                    acc.add(m_jk * eigvecs.get(k, r)?);
                }
                let val = scale * acc.total();
                if !val.is_finite() {
                    return None;
                }
                *a_row.get_mut(r)? = val;
            }
        }

        let mut se = vec![f64::NAN; p];
        let mut sym_lo = vec![f64::NAN; p];
        let mut sym_hi = vec![f64::NAN; p];
        let mut cov_mat = vec![vec![0.0_f64; p]; p];
        let mut corr_mat = vec![vec![0.0_f64; p]; p];

        let centered_has_var = sigma_w.is_finite() && sigma_w > 0.0 && c_unc.cov.standard_errors.iter().any(|&s| s.is_finite() && s > 0.0);
        for (i, (((((a_row, cov_row), se_slot), lo_slot), hi_slot), &theta_i)) in
            a.iter().zip(cov_mat.iter_mut()).zip(se.iter_mut()).zip(sym_lo.iter_mut()).zip(sym_hi.iter_mut()).zip(raw_theta.iter()).enumerate()
        {
            let se_i = scaled_norm2(a_row);
            if !se_i.is_finite() || (centered_has_var && se_i <= 0.0) {
                return None;
            }
            *cov_row.get_mut(i)? = se_i * se_i;
            *se_slot = se_i;
            if t_crit.is_finite() {
                *lo_slot = theta_i - t_crit * se_i;
                *hi_slot = theta_i + t_crit * se_i;
            }
        }

        for (i, (a_i, &se_i)) in a.iter().zip(se.iter()).enumerate() {
            *corr_mat.get_mut(i).and_then(|r| r.get_mut(i))? = if se_i > 0.0 { 1.0 } else { f64::NAN };
            for (j, (a_j, &se_j)) in a.iter().zip(se.iter()).enumerate().skip(i + 1) {
                let rho = if se_i > 0.0 && se_j > 0.0 {
                    let mut corr_dot = NeumaierSum::new();
                    for (&air, &ajr) in a_i.iter().zip(a_j.iter()) {
                        corr_dot.add((air / se_i) * (ajr / se_j));
                    }
                    let val = corr_dot.total();
                    if val.is_finite() { val.clamp_or_lo(-1.0, 1.0) } else { f64::NAN }
                } else {
                    f64::NAN
                };
                let mut dot = NeumaierSum::new();
                for (&air, &ajr) in a_i.iter().zip(a_j.iter()) {
                    dot.add(air * ajr);
                }
                let raw_cov_ij = dot.total();
                let cov_ij = if raw_cov_ij.is_finite() {
                    raw_cov_ij
                } else if rho.is_finite() {
                    (se_i * rho) * se_j
                } else {
                    raw_cov_ij
                };
                *cov_mat.get_mut(i).and_then(|r| r.get_mut(j))? = cov_ij;
                *cov_mat.get_mut(j).and_then(|r| r.get_mut(i))? = cov_ij;
                *corr_mat.get_mut(i).and_then(|r| r.get_mut(j))? = rho;
                *corr_mat.get_mut(j).and_then(|r| r.get_mut(i))? = rho;
            }
        }

        Some(CovarianceDiagnostics {
            standard_errors: se,
            symmetric_ci_lower: sym_lo,
            symmetric_ci_upper: sym_hi,
            covariance_matrix: cov_mat,
            correlation_matrix: corr_mat,
            dependencies: centered_deps.to_vec(),
            numerical_rank,
            ambiguous,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_centered_model(degree: usize, mu_x: f64, s_x: f64) -> CenteredRawPolyModel {
        CenteredRawPolyModel {
            degree,
            id: format!("polynomial_{degree}"),
            name: format!("Polynomial {degree}"),
            category: EquationCategory::Polynomial,
            param_names: (0..=degree).map(|k| format!("B{k}")).collect(),
            mu_x,
            s_x,
        }
    }

    #[test]
    fn centered_raw_poly_grad_matches_central_finite_differences() {
        let h = 1e-6_f64;
        for degree in 2..=6 {
            let model = make_centered_model(degree, 2020.0, 15.0);
            let params: Vec<f64> = (0..=degree).map(|k| 1.25 - 0.35 * (k as f64)).collect();
            for &x0 in &[1995.0, 2020.0, 2042.5] {
                let mut g = vec![f64::NAN; degree + 1];
                assert!(model.grad(&[x0], &params, 0, &mut g), "grad must succeed for degree {degree} at x={x0}");
                let u = (x0 - 2020.0) / 15.0;
                for k in 0..=degree {
                    let mut p_plus = params.clone();
                    let mut p_minus = params.clone();
                    p_plus[k] += h;
                    p_minus[k] -= h;
                    let f_plus = model.eval(&[x0], &p_plus, 0).expect("eval +h");
                    let f_minus = model.eval(&[x0], &p_minus, 0).expect("eval -h");
                    let fd = (f_plus - f_minus) / (2.0 * h);
                    let exact = u.powi(k as i32);
                    assert!((g[k] - fd).abs() < 1e-9 * exact.abs().max(1.0), "degree={degree} k={k} x={x0}: grad={} fd={fd}", g[k]);
                    assert!((g[k] - exact).abs() < 1e-12 * exact.abs().max(1.0), "degree={degree} k={k} x={x0}: grad={} exact={exact}", g[k]);
                }
            }
        }
    }

    #[test]
    fn centered_raw_poly_grad_rejects_degenerate_inputs() {
        let model = make_centered_model(3, 100.0, 10.0);
        let params = [1.0, 2.0, 3.0, 4.0];
        let mut out = vec![0.0; 4];

        assert!(!model.grad(&[], &params, 0, &mut out));
        assert!(!model.grad(&[f64::NAN], &params, 0, &mut out));
        assert!(!model.grad(&[f64::INFINITY], &params, 0, &mut out));
        let mut short_out = vec![0.0; 3];
        assert!(!model.grad(&[105.0], &params, 0, &mut short_out));

        let zero_scale = make_centered_model(2, 100.0, 0.0);
        assert!(!zero_scale.grad(&[105.0], &params, 0, &mut out));

        let huge_model = make_centered_model(4, 0.0, 1.0);
        assert!(!huge_model.grad(&[1e100], &[1.0, 1.0, 1.0, 1.0, 1.0], 0, &mut [0.0; 5]));
    }

    #[test]
    fn transformed_covariance_preserves_finite_se_and_corr_at_extreme_offset() {
        // large offset where |a[0][r]| > 1e154 must still yield finite SEs, CIs, and correlations.
        let mu_x = 1e55_f64;
        let s_x = 1.0_f64;
        let model = make_centered_model(3, mu_x, s_x);
        let basis_m = model.basis_matrix().expect("basis_m");
        assert!(basis_m[0][3].abs() > 1e160, "expected |M[0][3]| > 1e160, got {:e}", basis_m[0][3]);
        let ctx = CenteredPolyContext { model, basis_m };
        let mut cov_u = DenseMatrix::zeros(4, 4).expect("cov_u");
        for i in 0..4 {
            cov_u.set(i, i, 1.0).expect("set diag");
        }
        let raw_theta = [0.0; 4];
        let c_unc = FinalizedUncertainty {
            cov: CovarianceDiagnostics {
                standard_errors: vec![1.0; 4],
                symmetric_ci_lower: vec![-2.0; 4],
                symmetric_ci_upper: vec![2.0; 4],
                covariance_matrix: vec![vec![0.0; 4]; 4],
                correlation_matrix: vec![vec![0.0; 4]; 4],
                dependencies: vec![0.0; 4],
                numerical_rank: 4,
                ambiguous: false,
            },
            cov_unscaled: Some(cov_u.clone()),
            sigma_w: 1.0,
            t_crit: 2.0,
            hougaard: vec![0.0; 4],
            curvature: None,
            relative_offset_orthogonality: None,
            profile_cis: vec![(CiBound::Finite(-2.0), CiBound::Finite(2.0)); 4],
            identifiability: crate::solver::identifiability::Assessment::default(),
            exact_zero_var: false,
        };
        let cov = ctx.transformed_covariance(&raw_theta, &cov_u, &c_unc).expect("finite transformed covariance");
        for i in 0..4 {
            assert!(cov.standard_errors[i].is_finite() && cov.standard_errors[i] > 0.0, "se[{i}]={}", cov.standard_errors[i]);
            assert!(cov.symmetric_ci_lower[i].is_finite() && cov.symmetric_ci_upper[i].is_finite());
            assert_eq!(cov.correlation_matrix[i][i], 1.0);
            assert_eq!(cov.correlation_matrix[i].len(), 4);
            for (j, &corr) in cov.correlation_matrix[i].iter().enumerate() {
                assert!(corr.is_finite() && (-1.0..=1.0).contains(&corr), "corr[{i}][{j}]={corr}");
            }
        }
    }
}
