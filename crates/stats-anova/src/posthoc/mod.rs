//! Post-hoc contrasts for factorial, repeated-measures, and mixed-model ANOVA: estimability checks,
//! simple effects, contrast families, Dunnett, and Newman–Keuls comparisons.
//!
//! References:
//! - Maxwell, S. E., & Delaney, H. D. (2004). *Designing Experiments and Analyzing Data: A Model
//!   Comparison Perspective* (2nd ed.). Lawrence Erlbaum.
//! - Searle, S. R. (1987). *Linear Models for Unbalanced Data*. Wiley.
//! - Copenhaver, M. D., & Holland, B. S. (1988). Computation of the distribution of the maximum
//!   studentized range statistic with application to multiple significance testing of simple
//!   effects. *Journal of Statistical Computation and Simulation* 30(1):1–15.
//! - Satterthwaite, F. E. (1946). An approximate distribution of estimates of variance components.
//!   *Biometrics Bulletin* 2(6):110–114. doi:10.2307/3002019
//! - Kenward, M. G., & Roger, J. H. (1997). Small sample inference for fixed effects from
//!   restricted maximum likelihood. *Biometrics* 53(3):983–997. doi:10.2307/2533558

use std::collections::{BTreeMap, BTreeSet};

use curvebook_doc::{MixedModelDfMethod, RepeatedMeasuresDesign};
use curvebook_math::SafeClamp;
use curvebook_math::linalg::DenseMatrix;
use curvebook_math::sum::{SummaryMoments, varies_only_by_rounding};

use crate::effect_sizes::scale_pow2;
use crate::factorial::OlsPostHocModel;
use crate::rm_two_way::{RmBalancedPostHocModel, RmThreeWayPostHocModel};
use curvebook_stats_core::common::{
    paired_diffs_vary_only_by_rounding, values_equal_within_rounding, welch_satterthwaite_terms, welch_se_and_df_from_sds,
};
use curvebook_stats_core::error::StatsError;

mod factorial_families;
mod families;
#[cfg(test)]
mod tests;

pub use factorial_families::factorial_family_mode_is_supported;
pub(crate) use factorial_families::{FactorialMultiplicityOpts, run_factorial_multiplicity_with_options};
pub use families::executed_one_way_multiplicity_method;
pub(crate) use families::{
    ContrastFamilyEval, collect_factor_pairs, compare_contrast_family, compare_independent_contrast_family, eval_scheffe_contrast_entries,
    mark_pair_significance, push_pairwise_outputs_with_footnote, zero_se_pair,
};

#[derive(Debug, Clone)]
pub(crate) struct RemlContrastModel {
    pub(crate) factor_levels: Vec<usize>,
    pub(crate) factor_basis: Vec<Vec<Vec<f64>>>,
    pub(crate) subsets: Vec<Vec<usize>>,
    pub(crate) total_cols: usize,
    pub(crate) row_proj: DenseMatrix,
    pub(crate) col_map: Vec<Option<usize>>,
    pub(crate) beta: Vec<f64>,
    pub(crate) phi: DenseMatrix,
    pub(crate) phi_a: DenseMatrix,
    pub(crate) w_info_inv: DenseMatrix,
    pub(crate) phi_m_phi: Vec<DenseMatrix>,
    pub(crate) n_minus_p: f64,
    pub(crate) y_scale: f64,
    pub(crate) df_method: MixedModelDfMethod,
    pub(crate) observed_cells: BTreeSet<Vec<usize>>,
}

#[derive(Debug, Clone)]
pub(crate) enum FactorialPostHocContext {
    Ols(OlsPostHocModel),
    RmBalanced(RmBalancedPostHocModel),
    RmThreeWay(RmThreeWayPostHocModel),
    Reml(RemlContrastModel),
}

pub(crate) struct ContrastEstimate {
    pub(crate) diff: f64,
    pub(crate) se: f64,
    pub(crate) df: f64,
    pub(crate) ctrl_var_pair: Option<(f64, f64)>,
    pub(crate) cov_vectors: Option<(Vec<f64>, Vec<f64>)>,
}

#[derive(Clone, Copy)]
pub(crate) struct NamedSliceContrast<'a> {
    pub(crate) id_a: usize,
    pub(crate) id_b: usize,
    pub(crate) label_a: &'a str,
    pub(crate) label_b: &'a str,
    pub(crate) diff: f64,
    pub(crate) se: f64,
    pub(crate) df: f64,
}

#[inline]
pub(crate) fn dot_slice(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b.iter()).map(|(&x, &y)| x * y).sum()
}

pub(crate) fn quad_form(v: &[f64], mat: &DenseMatrix) -> f64 {
    let n = v.len();
    let mut acc = 0.0_f64;
    for (r, &vr) in v.iter().enumerate() {
        if vr == 0.0 {
            continue;
        }
        let mut row_dot = 0.0_f64;
        for (c, &vc) in v.iter().enumerate() {
            if vc != 0.0 {
                row_dot += mat.get(r, c).unwrap_or(0.0) * vc;
            }
        }
        acc += vr * row_dot;
    }
    let _ = n;
    acc
}

pub(crate) fn is_vec_estimable(row_proj: &DenseMatrix, v: &[f64]) -> Result<bool, StatsError> {
    let norm_sq = dot_slice(v, v);
    if norm_sq <= 0.0 {
        return Ok(true);
    }
    let pv = row_proj.matvec(v)?;
    let err_sq: f64 = v.iter().zip(pv.iter()).map(|(&a, &b)| (a - b) * (a - b)).sum();
    Ok(err_sq <= 1e-12 * norm_sq.max(1.0))
}

pub(crate) fn welch_two_slice_stats(a: &[f64], b: &[f64]) -> Result<(f64, f64, f64), StatsError> {
    let ma = SummaryMoments::from_slice(a)?;
    let mb = SummaryMoments::from_slice(b)?;
    let sd_a = if a.len() >= 2 && !varies_only_by_rounding(a) { ma.sample_sd()? } else { 0.0 };
    let sd_b = if b.len() >= 2 && !varies_only_by_rounding(b) { mb.sample_sd()? } else { 0.0 };
    let dfa = (a.len().saturating_sub(1)).max(1) as f64;
    let dfb = (b.len().saturating_sub(1)).max(1) as f64;
    let (se, df) = welch_se_and_df_from_sds(sd_a, a.len() as f64, sd_b, b.len() as f64).unwrap_or((0.0, dfa.max(dfb)));
    let diff = if sd_a == 0.0 && sd_b == 0.0 && values_equal_within_rounding(ma.mean, mb.mean) { 0.0 } else { ma.mean - mb.mean };
    Ok((diff, se, df))
}

#[cfg(test)]
pub(crate) fn paired_diff_stats(diffs: &[f64]) -> Result<(f64, f64, f64), StatsError> {
    let m = SummaryMoments::from_slice(diffs)?;
    let n = diffs.len();
    let df = (n.saturating_sub(1)).max(1) as f64;
    let se = if n >= 2 && !varies_only_by_rounding(diffs) { m.sem()? } else { 0.0 };
    Ok((m.mean, se, df))
}

pub(crate) fn paired_slice_diff_stats(a: &[f64], b: &[f64]) -> Result<(f64, f64, f64), StatsError> {
    let diffs: Vec<f64> = a.iter().zip(b).map(|(&x, &y)| x - y).collect();
    let m = SummaryMoments::from_slice(&diffs)?;
    let n = diffs.len();
    let df = (n.saturating_sub(1)).max(1) as f64;
    let all_eq = a.iter().zip(b).all(|(&x, &y)| values_equal_within_rounding(x, y));
    let diff = if all_eq { 0.0 } else { m.mean };
    let se = if n >= 2 && !paired_diffs_vary_only_by_rounding(a, b, &diffs) { m.sem()? } else { 0.0 };
    Ok((diff, se, df))
}

pub(crate) fn enumerate_cartesian(radices: &[usize]) -> Result<Vec<Vec<usize>>, StatsError> {
    let mut total = 1usize;
    for &r in radices {
        total = total.saturating_mul(r.max(1));
        if total > 8192 {
            return Err(StatsError::InvalidParameter { name: "factorial_levels", value: total as f64 });
        }
    }
    let mut out = vec![Vec::with_capacity(radices.len())];
    for &r in radices {
        let mut next = Vec::with_capacity(out.len() * r.max(1));
        for prefix in &out {
            for lvl in 0..r.max(1) {
                let mut row = prefix.clone();
                row.push(lvl);
                next.push(row);
            }
        }
        out = next;
    }
    Ok(out)
}

pub(crate) fn factorial_design_vector(total_cols: usize, subsets: &[Vec<usize>], factor_basis: &[Vec<Vec<f64>>], cell: &[usize]) -> Vec<f64> {
    let mut row = Vec::with_capacity(total_cols);
    row.push(1.0);
    for sub in subsets {
        let mut prod = vec![1.0_f64];
        for &f_idx in sub {
            // A factor with a single observed level has no contrast columns, so terms with it are
            // left out here as they are from the fitted design.
            let Some(b_row) = factor_basis.get(f_idx).zip(cell.get(f_idx)).and_then(|(basis, &lvl)| basis.get(lvl)).filter(|b| !b.is_empty()) else {
                prod.clear();
                break;
            };
            let mut next = Vec::with_capacity(prod.len() * b_row.len());
            for &pv in &prod {
                for &bv in b_row {
                    next.push(pv * bv);
                }
            }
            prod = next;
        }
        row.extend(prod);
    }
    row
}

pub(crate) fn avg_factorial_design_over(
    total_cols: usize,
    subsets: &[Vec<usize>],
    factor_basis: &[Vec<Vec<f64>>],
    n_factors: usize,
    other_factors: &[usize],
    tuples: &[Vec<usize>],
    fixed: &[(usize, usize)],
) -> Vec<f64> {
    let mut sum_vec = vec![0.0_f64; total_cols];
    let mut cell = vec![0_usize; n_factors];
    for &(f, lvl) in fixed {
        cell[f] = lvl;
    }
    for tup in tuples {
        for (&f, &v) in other_factors.iter().zip(tup.iter()) {
            cell[f] = v;
        }
        let dv = factorial_design_vector(total_cols, subsets, factor_basis, &cell);
        for (dst, &val) in sum_vec.iter_mut().zip(dv.iter()) {
            *dst += val;
        }
    }
    let inv = 1.0 / (tuples.len().max(1) as f64);
    for dst in &mut sum_vec {
        *dst *= inv;
    }
    sum_vec
}

pub(crate) fn pair_cells_exist_with(
    n_factors: usize,
    other_factors: &[usize],
    tup: &[usize],
    fixed_a: &[(usize, usize)],
    fixed_b: &[(usize, usize)],
    contains: impl Fn(&[usize]) -> bool,
) -> bool {
    let mut cell = vec![0_usize; n_factors];
    for (&f, &v) in other_factors.iter().zip(tup.iter()) {
        cell[f] = v;
    }
    for &(f, lvl) in fixed_a {
        cell[f] = lvl;
    }
    if !contains(&cell) {
        return false;
    }
    for &(f, lvl) in fixed_b {
        cell[f] = lvl;
    }
    contains(&cell)
}

pub(crate) fn factorial_pair_cells_exist(
    observed: &BTreeSet<Vec<usize>>,
    n_factors: usize,
    other_factors: &[usize],
    tup: &[usize],
    fixed_a: &[(usize, usize)],
    fixed_b: &[(usize, usize)],
) -> bool {
    pair_cells_exist_with(n_factors, other_factors, tup, fixed_a, fixed_b, |c| observed.contains(c))
}

impl OlsPostHocModel {
    pub(crate) fn avg_design_over(&self, other_factors: &[usize], tuples: &[Vec<usize>], fixed: &[(usize, usize)]) -> Vec<f64> {
        avg_factorial_design_over(self.total_cols, &self.subsets, &self.factor_basis, self.factor_levels.len(), other_factors, tuples, fixed)
    }

    pub(crate) fn pair_cells_exist(&self, other_factors: &[usize], tup: &[usize], fixed_a: &[(usize, usize)], fixed_b: &[(usize, usize)]) -> bool {
        pair_cells_exist_with(self.factor_levels.len(), other_factors, tup, fixed_a, fixed_b, |c| self.cell_stats.contains_key(c))
    }

    pub(crate) fn eval_contrast_from_tuples(
        &self,
        other_factors: &[usize],
        tuples: &[Vec<usize>],
        fixed_a: &[(usize, usize)],
        fixed_b: &[(usize, usize)],
        unequal_var: bool,
    ) -> Result<Option<ContrastEstimate>, StatsError> {
        let shared: Vec<Vec<usize>> = tuples.iter().filter(|t| self.pair_cells_exist(other_factors, t, fixed_a, fixed_b)).cloned().collect();
        let all_a = self.avg_design_over(other_factors, tuples, fixed_a);
        let all_b = self.avg_design_over(other_factors, tuples, fixed_b);
        let all_l: Vec<f64> = all_a.iter().zip(all_b.iter()).map(|(&a, &b)| a - b).collect();

        let (w_a, w_b, l) = if is_vec_estimable(&self.row_proj, &all_l)? {
            let use_tups = if shared.len() == tuples.len() {
                tuples
            } else if !shared.is_empty() && unequal_var {
                shared.as_slice()
            } else {
                tuples
            };
            let wa = self.avg_design_over(other_factors, use_tups, fixed_a);
            let wb = self.avg_design_over(other_factors, use_tups, fixed_b);
            let lv: Vec<f64> = wa.iter().zip(wb.iter()).map(|(&a, &b)| a - b).collect();
            (wa, wb, lv)
        } else if !shared.is_empty() {
            let wa = self.avg_design_over(other_factors, &shared, fixed_a);
            let wb = self.avg_design_over(other_factors, &shared, fixed_b);
            let lv: Vec<f64> = wa.iter().zip(wb.iter()).map(|(&a, &b)| a - b).collect();
            if !is_vec_estimable(&self.row_proj, &lv)? {
                return Ok(None);
            }
            (wa, wb, lv)
        } else {
            return Ok(None);
        };

        let diff = dot_slice(&l, &self.beta);
        let cov_l = self.cov_unscaled.matvec(&l)?;
        if unequal_var {
            // CB-1609: Express the OLS contrast `l^T beta_hat = l^T (X^T X)^+ X^T y` as exact
            // linear weights `a_c = n_c * x_c^T (X^T X)^+ l` on every observed cell mean `ybar_c`.
            // Under heteroscedastic cell variances `sigma_c^2`, `Var(l^T beta_hat) = sum_c (a_c^2 / n_c) * sigma_c^2`,
            // which reduces to `w^2 / n_c` on full saturated models and stays exact when interactions
            // are omitted (reduced `max_interaction_order` or selective formula).
            let l_cov_l = dot_slice(&l, &cov_l).max(0.0);
            let zero_tol = 1e-24 * l_cov_l.max(1e-300);
            let mut cell_var_weights: BTreeMap<Vec<usize>, f64> = BTreeMap::new();
            let mut singleton_weight = 0.0_f64;
            for (k_cell, st) in &self.cell_stats {
                if st.count == 0 {
                    continue;
                }
                let x_c = factorial_design_vector(self.total_cols, &self.subsets, &self.factor_basis, k_cell);
                let nc_f = st.count as f64;
                let a_c = nc_f * dot_slice(&x_c, &cov_l);
                let weight = (a_c * a_c) / nc_f;
                if weight <= zero_tol {
                    continue;
                }
                if st.count >= 2 {
                    *cell_var_weights.entry(k_cell.clone()).or_insert(0.0) += weight;
                } else {
                    singleton_weight += weight;
                }
            }
            let mut s_max = self.sd_resid;
            for st in self.cell_stats.values() {
                if st.count >= 2 && st.sd_unbiased.is_finite() {
                    s_max = s_max.max(st.sd_unbiased);
                }
            }
            if !s_max.is_finite() || s_max <= 0.0 {
                return Ok(Some(ContrastEstimate { diff, se: 0.0, df: self.df_resid.max(1.0), ctrl_var_pair: None, cov_vectors: None }));
            }
            let ms_resid_rel = (self.sd_resid / s_max).powi(2);
            let mut terms = Vec::with_capacity(self.cell_stats.len() + 1);
            if singleton_weight > 0.0 && self.df_resid > 0.0 {
                let mut df_pure = 0.0_f64;
                let mut ss_pure_rel = 0.0_f64;
                for (k_cell, st) in &self.cell_stats {
                    if st.count >= 2 {
                        let df_k = (st.count - 1) as f64;
                        let r_k = st.sd_unbiased / s_max;
                        df_pure += df_k;
                        ss_pure_rel += df_k * r_k * r_k;
                        *cell_var_weights.entry(k_cell.clone()).or_insert(0.0) += singleton_weight * (df_k / self.df_resid);
                    }
                }
                let df_lof = (self.df_resid - df_pure).max(0.0);
                let ss_lof_rel = (ms_resid_rel * self.df_resid - ss_pure_rel).max(0.0);
                if df_pure <= 0.0 {
                    terms.push((singleton_weight * ms_resid_rel, self.df_resid));
                } else if df_lof > 1e-9 && ss_lof_rel > 0.0 {
                    terms.push((singleton_weight * (ss_lof_rel / self.df_resid), df_lof));
                }
            }
            for (k_cell, weight) in cell_var_weights {
                if weight > 0.0
                    && let Some(st) = self.cell_stats.get(&k_cell)
                    && st.count >= 2
                {
                    let r_k = st.sd_unbiased / s_max;
                    terms.push((weight * r_k * r_k, (st.count - 1) as f64));
                }
            }
            let (se_rel, df) = welch_satterthwaite_terms(&terms);
            let se = s_max * se_rel;
            return Ok(Some(ContrastEstimate { diff, se, df, ctrl_var_pair: None, cov_vectors: None }));
        }

        let se = self.sd_resid * dot_slice(&l, &cov_l).max(0.0).sqrt();
        let ctrl_var_pair = if is_vec_estimable(&self.row_proj, &w_a)? && is_vec_estimable(&self.row_proj, &w_b)? {
            Some((quad_form(&w_a, &self.cov_unscaled).max(0.0), quad_form(&w_b, &self.cov_unscaled).max(0.0)))
        } else {
            None
        };
        Ok(Some(ContrastEstimate { diff, se, df: self.df_resid, ctrl_var_pair, cov_vectors: Some((l, cov_l)) }))
    }

    pub(crate) fn eval_marginal_pair(
        &self,
        f_idx: usize,
        lvl_a: usize,
        lvl_b: usize,
        unequal_var: bool,
    ) -> Result<Option<ContrastEstimate>, StatsError> {
        let other_factors: Vec<usize> = (0..self.factor_levels.len()).filter(|&f| f != f_idx).collect();
        let radices: Vec<usize> = other_factors.iter().map(|&f| self.factor_levels[f].len()).collect();
        let tuples = enumerate_cartesian(&radices)?;
        self.eval_contrast_from_tuples(&other_factors, &tuples, &[(f_idx, lvl_a)], &[(f_idx, lvl_b)], unequal_var)
    }

    pub(crate) fn eval_simple_pair(
        &self,
        cond_f: usize,
        cond_lvl: usize,
        tgt_f: usize,
        t_a: usize,
        t_b: usize,
        unequal_var: bool,
    ) -> Result<Option<ContrastEstimate>, StatsError> {
        let other_factors: Vec<usize> = (0..self.factor_levels.len()).filter(|&f| f != cond_f && f != tgt_f).collect();
        let radices: Vec<usize> = other_factors.iter().map(|&f| self.factor_levels[f].len()).collect();
        let tuples = enumerate_cartesian(&radices)?;
        let has_shared =
            tuples.iter().any(|t| self.pair_cells_exist(&other_factors, t, &[(cond_f, cond_lvl), (tgt_f, t_a)], &[(cond_f, cond_lvl), (tgt_f, t_b)]));
        if !has_shared {
            return Ok(None);
        }
        self.eval_contrast_from_tuples(&other_factors, &tuples, &[(cond_f, cond_lvl), (tgt_f, t_a)], &[(cond_f, cond_lvl), (tgt_f, t_b)], unequal_var)
    }

    pub(crate) fn level_mean_estimate(&self, f_idx: usize, lvl: usize) -> Result<Option<f64>, StatsError> {
        let other_factors: Vec<usize> = (0..self.factor_levels.len()).filter(|&f| f != f_idx).collect();
        let radices: Vec<usize> = other_factors.iter().map(|&f| self.factor_levels[f].len()).collect();
        let tuples = enumerate_cartesian(&radices)?;
        let w = self.avg_design_over(&other_factors, &tuples, &[(f_idx, lvl)]);
        if is_vec_estimable(&self.row_proj, &w)? { Ok(Some(dot_slice(&w, &self.beta))) } else { Ok(None) }
    }

    pub(crate) fn eval_cell_pair(&self, cell_a: &[usize], cell_b: &[usize], unequal_var: bool) -> Result<Option<ContrastEstimate>, StatsError> {
        let fixed_a: Vec<(usize, usize)> = cell_a.iter().copied().enumerate().collect();
        let fixed_b: Vec<(usize, usize)> = cell_b.iter().copied().enumerate().collect();
        self.eval_contrast_from_tuples(&[], &[Vec::new()], &fixed_a, &fixed_b, unequal_var)
    }

    pub(crate) fn predict_cell(&self, cell: &[usize]) -> f64 {
        let dv = factorial_design_vector(self.total_cols, &self.subsets, &self.factor_basis, cell);
        dot_slice(&dv, &self.beta)
    }
}

impl RmBalancedPostHocModel {
    pub(crate) fn subject_marginal_values(&self, factor_idx: usize, lvl: usize) -> Vec<f64> {
        if factor_idx == 0 {
            let n = self.cell_samples[lvl][0].len();
            let inv_b = 1.0 / (self.b_count as f64);
            (0..n).map(|si| (0..self.b_count).map(|bi| self.cell_samples[lvl][bi][si]).sum::<f64>() * inv_b).collect()
        } else {
            let n = self.cell_samples[0][lvl].len();
            let inv_a = 1.0 / (self.a_count as f64);
            (0..n).map(|si| (0..self.a_count).map(|ai| self.cell_samples[ai][lvl][si]).sum::<f64>() * inv_a).collect()
        }
    }

    pub(crate) fn eval_marginal_pair(
        &self,
        f_idx: usize,
        lvl_a: usize,
        lvl_b: usize,
        unequal_var: bool,
    ) -> Result<Option<ContrastEstimate>, StatsError> {
        let diff = if f_idx == 0 { self.row_means[lvl_a] - self.row_means[lvl_b] } else { self.col_means[lvl_a] - self.col_means[lvl_b] };
        let is_between =
            matches!((self.design, f_idx), (RepeatedMeasuresDesign::ColumnFactorMatched, 0) | (RepeatedMeasuresDesign::RowFactorMatched, 1));
        let is_split_plot_within =
            matches!((self.design, f_idx), (RepeatedMeasuresDesign::ColumnFactorMatched, 1) | (RepeatedMeasuresDesign::RowFactorMatched, 0));

        if !unequal_var {
            let (ms_s, df) = if f_idx == 0 { (self.err_a_ms, self.err_a_df) } else { (self.err_b_ms, self.err_b_df) };
            let other = if f_idx == 0 { self.b_count as f64 } else { self.a_count as f64 };
            if is_between {
                let n_a = self.group_counts[lvl_a] as f64;
                let n_b = self.group_counts[lvl_b] as f64;
                let v_a = (ms_s / (n_a * other)).max(0.0);
                let v_b = (ms_s / (n_b * other)).max(0.0);
                let se = scale_pow2((v_a + v_b).sqrt(), self.err_exp);
                return Ok(Some(ContrastEstimate { diff, se, df, ctrl_var_pair: Some((v_a, v_b)), cov_vectors: None }));
            }
            if is_split_plot_within {
                let g_f = self.group_counts.len() as f64;
                let inv_sum: f64 = self.group_counts.iter().map(|&n| 1.0 / (n as f64)).sum();
                let n_h = g_f / inv_sum;
                let v_lvl = (ms_s / (g_f * n_h)).max(0.0);
                let se = scale_pow2((2.0 * v_lvl).sqrt(), self.err_exp);
                return Ok(Some(ContrastEstimate { diff, se, df, ctrl_var_pair: Some((v_lvl, v_lvl)), cov_vectors: None }));
            }
            let n_eff = (self.s_count as f64) * other;
            let v_lvl = (ms_s / n_eff).max(0.0);
            let se = scale_pow2((2.0 * v_lvl).sqrt(), self.err_exp);
            return Ok(Some(ContrastEstimate { diff, se, df, ctrl_var_pair: Some((v_lvl, v_lvl)), cov_vectors: None }));
        }

        if is_between {
            let va = self.subject_marginal_values(f_idx, lvl_a);
            let vb = self.subject_marginal_values(f_idx, lvl_b);
            let (d, se, df) = welch_two_slice_stats(&va, &vb)?;
            return Ok(Some(ContrastEstimate { diff: d, se, df, ctrl_var_pair: None, cov_vectors: None }));
        }

        if self.design == RepeatedMeasuresDesign::BothFactorsMatched {
            let va = self.subject_marginal_values(f_idx, lvl_a);
            let vb = self.subject_marginal_values(f_idx, lvl_b);
            let (d, se, df) = paired_slice_diff_stats(&va, &vb)?;
            return Ok(Some(ContrastEstimate { diff: d, se, df, ctrl_var_pair: None, cov_vectors: None }));
        }

        // Mixed design within-subject factor: paired diffs stratified by the between-subject factor.
        let n_between = if f_idx == 1 { self.a_count } else { self.b_count };
        let inv_g = 1.0 / (n_between as f64);
        let w2 = inv_g * inv_g;
        let mut terms = Vec::with_capacity(n_between);
        let mut pooled_fallback_var = 0.0_f64;
        for g in 0..n_between {
            let (sa, sb) = if f_idx == 1 {
                (&self.cell_samples[g][lvl_a], &self.cell_samples[g][lvl_b])
            } else {
                (&self.cell_samples[lvl_a][g], &self.cell_samples[lvl_b][g])
            };
            if sa.len().min(sb.len()) >= 2 {
                let (_, g_se, g_df) = paired_slice_diff_stats(sa, sb)?;
                let g_se_s = scale_pow2(g_se, -self.err_exp);
                terms.push((w2 * g_se_s * g_se_s, g_df));
            } else {
                pooled_fallback_var += w2 * 2.0 * self.err_ab_ms;
            }
        }
        if pooled_fallback_var > 0.0 {
            terms.push((pooled_fallback_var, self.err_ab_df));
        }
        let (se_s, raw_df) = welch_satterthwaite_terms(&terms);
        let df = if pooled_fallback_var > 0.0 { raw_df.min(self.err_ab_df) } else { raw_df };
        Ok(Some(ContrastEstimate { diff, se: scale_pow2(se_s, self.err_exp), df, ctrl_var_pair: None, cov_vectors: None }))
    }

    pub(crate) fn eval_simple_pair(
        &self,
        cond_f: usize,
        cond_lvl: usize,
        tgt_f: usize,
        t_a: usize,
        t_b: usize,
        unequal_var: bool,
    ) -> Result<Option<ContrastEstimate>, StatsError> {
        let _ = cond_f;
        let cell = |tgt: usize| -> (usize, usize) { if tgt_f == 0 { (tgt, cond_lvl) } else { (cond_lvl, tgt) } };
        let (ra, ca) = cell(t_a);
        let (rb, cb) = cell(t_b);
        let diff = self.cell_means[ra][ca] - self.cell_means[rb][cb];
        let va = &self.cell_samples[ra][ca];
        let vb = &self.cell_samples[rb][cb];
        let n_a = va.len() as f64;
        let n_b = vb.len() as f64;

        if !unequal_var {
            let is_pure_within =
                matches!((self.design, tgt_f), (RepeatedMeasuresDesign::ColumnFactorMatched, 1) | (RepeatedMeasuresDesign::RowFactorMatched, 0));
            let (ms_pool_s, df_pool) = if is_pure_within {
                (self.err_ab_ms, self.err_ab_df)
            } else {
                let (err_t_ms, err_t_df, n_other) = if tgt_f == 0 {
                    (self.err_a_ms, self.err_a_df, self.b_count as f64)
                } else {
                    (self.err_b_ms, self.err_b_df, self.a_count as f64)
                };
                let ms_num = err_t_ms + (n_other - 1.0) * self.err_ab_ms;
                let df = welch_satterthwaite_terms(&[(err_t_ms, err_t_df), ((n_other - 1.0) * self.err_ab_ms, self.err_ab_df)]).1;
                (ms_num / n_other, df)
            };
            let v_a = (ms_pool_s / n_a).max(0.0);
            let v_b = (ms_pool_s / n_b).max(0.0);
            let se = scale_pow2((v_a + v_b).sqrt(), self.err_exp);
            return Ok(Some(ContrastEstimate { diff, se, df: df_pool, ctrl_var_pair: Some((v_a, v_b)), cov_vectors: None }));
        }

        let is_between =
            matches!((self.design, tgt_f), (RepeatedMeasuresDesign::ColumnFactorMatched, 0) | (RepeatedMeasuresDesign::RowFactorMatched, 1));
        if is_between {
            let (d, se, df) = welch_two_slice_stats(va, vb)?;
            Ok(Some(ContrastEstimate { diff: d, se, df, ctrl_var_pair: None, cov_vectors: None }))
        } else {
            let (d, se, df) = paired_slice_diff_stats(va, vb)?;
            Ok(Some(ContrastEstimate { diff: d, se, df, ctrl_var_pair: None, cov_vectors: None }))
        }
    }

    pub(crate) fn eval_cell_pair(&self, cell_a: &[usize], cell_b: &[usize], unequal_var: bool) -> Result<Option<ContrastEstimate>, StatsError> {
        if cell_a.len() != 2 || cell_b.len() != 2 {
            return Ok(None);
        }
        let (ra, ca) = (cell_a[0], cell_a[1]);
        let (rb, cb) = (cell_b[0], cell_b[1]);
        if ra == rb {
            return self.eval_simple_pair(0, ra, 1, ca, cb, unequal_var);
        }
        if ca == cb {
            return self.eval_simple_pair(1, ca, 0, ra, rb, unequal_var);
        }
        let diff = self.cell_means[ra][ca] - self.cell_means[rb][cb];
        let va = &self.cell_samples[ra][ca];
        let vb = &self.cell_samples[rb][cb];
        let n_a = va.len() as f64;
        let n_b = vb.len() as f64;
        if !unequal_var {
            let af = self.a_count as f64;
            let bf = self.b_count as f64;
            let (ms_pooled_s, df) = match self.design {
                RepeatedMeasuresDesign::ColumnFactorMatched => {
                    let t1 = self.err_a_ms;
                    let t2 = (bf - 1.0) * self.err_ab_ms;
                    ((t1 + t2) / bf, welch_satterthwaite_terms(&[(t1, self.err_a_df), (t2, self.err_ab_df)]).1)
                }
                RepeatedMeasuresDesign::RowFactorMatched => {
                    let t1 = self.err_b_ms;
                    let t2 = (af - 1.0) * self.err_ab_ms;
                    ((t1 + t2) / af, welch_satterthwaite_terms(&[(t1, self.err_b_df), (t2, self.err_ab_df)]).1)
                }
                RepeatedMeasuresDesign::BothFactorsMatched | RepeatedMeasuresDesign::None => {
                    // Var(Ybar_{ra,ca} - Ybar_{rb,cb}) = (2/S) * ((1/b)*MS_SA + (1/a)*MS_SB + (1 - 1/a - 1/b)*MS_SAB).
                    let w_a = (1.0 / bf) * self.err_a_ms;
                    let w_b = (1.0 / af) * self.err_b_ms;
                    let w_ab = (1.0 - 1.0 / af - 1.0 / bf).max(0.0) * self.err_ab_ms;
                    let (_, df_sat) = welch_satterthwaite_terms(&[(w_a, self.err_a_df), (w_b, self.err_b_df), (w_ab, self.err_ab_df)]);
                    (w_a + w_b + w_ab, df_sat)
                }
            };
            let v_a = (ms_pooled_s / n_a).max(0.0);
            let v_b = (ms_pooled_s / n_b).max(0.0);
            let se = scale_pow2((v_a + v_b).sqrt(), self.err_exp);
            return Ok(Some(ContrastEstimate { diff, se, df, ctrl_var_pair: Some((v_a, v_b)), cov_vectors: None }));
        }
        if self.design == RepeatedMeasuresDesign::BothFactorsMatched {
            let (d, se, df) = paired_slice_diff_stats(va, vb)?;
            Ok(Some(ContrastEstimate { diff: d, se, df, ctrl_var_pair: None, cov_vectors: None }))
        } else {
            let (d, se, df) = welch_two_slice_stats(va, vb)?;
            Ok(Some(ContrastEstimate { diff: d, se, df, ctrl_var_pair: None, cov_vectors: None }))
        }
    }

    pub(crate) fn predict_cell(&self, cell: &[usize]) -> f64 {
        if cell.len() >= 2 { self.cell_means[cell[0]][cell[1]] } else { 0.0 }
    }
}

fn project_three_way_within_stratum(v: &[f64], dims3: [usize; 3], rm_factors: [bool; 3], u_mask: usize) -> Vec<f64> {
    let mut cur = v.to_vec();
    let [la, lb, lc] = dims3;
    for (axis, &is_rm) in rm_factors.iter().enumerate() {
        if !is_rm {
            continue;
        }
        let center = (u_mask & (1 << axis)) != 0;
        let inv = 1.0 / (dims3[axis] as f64);
        match axis {
            0 => {
                for b in 0..lb {
                    for c in 0..lc {
                        let mean = (0..la).map(|a| cur[(a * lb + b) * lc + c]).sum::<f64>() * inv;
                        for a in 0..la {
                            let idx = (a * lb + b) * lc + c;
                            cur[idx] = if center { cur[idx] - mean } else { mean };
                        }
                    }
                }
            }
            1 => {
                for a in 0..la {
                    for c in 0..lc {
                        let mean = (0..lb).map(|b| cur[(a * lb + b) * lc + c]).sum::<f64>() * inv;
                        for b in 0..lb {
                            let idx = (a * lb + b) * lc + c;
                            cur[idx] = if center { cur[idx] - mean } else { mean };
                        }
                    }
                }
            }
            _ => {
                for a in 0..la {
                    for b in 0..lb {
                        let base = (a * lb + b) * lc;
                        let mean = cur[base..base + lc].iter().sum::<f64>() * inv;
                        for c in 0..lc {
                            let idx = base + c;
                            cur[idx] = if center { cur[idx] - mean } else { mean };
                        }
                    }
                }
            }
        }
    }
    cur
}

impl RmThreeWayPostHocModel {
    fn dims3(&self) -> [usize; 3] {
        [self.dims[1], self.dims[2], self.dims[3]]
    }

    fn flat_len(&self) -> usize {
        self.dims[1] * self.dims[2] * self.dims[3]
    }

    fn flat_idx(&self, a: usize, b: usize, c: usize) -> usize {
        (a * self.dims[2] + b) * self.dims[3] + c
    }

    fn eval_contrast_weights(&self, w_a: &[f64], w_b: &[f64], unequal_var: bool) -> Result<Option<ContrastEstimate>, StatsError> {
        let [s_count, la, lb, lc] = self.dims;
        let total_cells = self.flat_len();
        if w_a.len() != total_cells || w_b.len() != total_cells {
            return Ok(None);
        }
        let c_vec: Vec<f64> = w_a.iter().zip(w_b.iter()).map(|(&a, &b)| a - b).collect();
        // Contrast weights sum to zero, so measuring from one cell mean changes nothing but rounding,
        // and equal cell means give a difference of exactly zero.
        let origin = self.cell_means[0][0][0];
        let mut diff = 0.0_f64;
        for a in 0..la {
            for b in 0..lb {
                for c in 0..lc {
                    let w = c_vec[self.flat_idx(a, b, c)];
                    if w != 0.0 {
                        diff += w * (self.cell_means[a][b][c] - origin);
                    }
                }
            }
        }

        if !unequal_var {
            let mut wth_mask_3 = 0_usize;
            for (f_idx, &is_rm) in self.rm_factors.iter().enumerate() {
                if is_rm {
                    wth_mask_3 |= 1_usize << f_idx;
                }
            }
            let inv_s = 1.0 / (s_count as f64);
            let dims3 = self.dims3();
            let mut terms = Vec::with_capacity(8);
            let mut cov_c = vec![0.0_f64; total_cells];
            for u_mask in 0..8_usize {
                if (u_mask & wth_mask_3) != u_mask {
                    continue;
                }
                let qc = project_three_way_within_stratum(&c_vec, dims3, self.rm_factors, u_mask);
                let norm_sq = dot_slice(&qc, &qc);
                if norm_sq > 1e-24 {
                    let (ms_u, df_u) = self.stratum_ms_df[u_mask];
                    let scale = ms_u * inv_s;
                    terms.push((norm_sq * scale, df_u));
                    for (dst, &qv) in cov_c.iter_mut().zip(qc.iter()) {
                        *dst += scale * qv;
                    }
                }
            }
            let (se_s, df) = welch_satterthwaite_terms(&terms);
            return Ok(Some(ContrastEstimate {
                diff,
                se: scale_pow2(se_s, self.err_exp),
                df,
                ctrl_var_pair: None,
                cov_vectors: Some((c_vec, cov_c)),
            }));
        }

        // Unequal-variance / non-sphericity path: form one subject-level scalar contrast score per
        // independent between-subject stratum, then combine independent strata via Welch–Satterthwaite.
        let bet_axes: Vec<usize> = (0..3).filter(|&f| !self.rm_factors[f]).collect();
        let wth_axes: Vec<usize> = (0..3).filter(|&f| self.rm_factors[f]).collect();
        let dims3 = self.dims3();
        let bet_radices: Vec<usize> = bet_axes.iter().map(|&f| dims3[f]).collect();
        let wth_radices: Vec<usize> = wth_axes.iter().map(|&f| dims3[f]).collect();
        let bet_tuples = enumerate_cartesian(&bet_radices)?;
        let wth_tuples = enumerate_cartesian(&wth_radices)?;
        let mut terms = Vec::with_capacity(bet_tuples.len());
        let sf = s_count as f64;
        let df_s = (s_count.saturating_sub(1)).max(1) as f64;
        for b_tup in &bet_tuples {
            let mut active = false;
            for w_tup in &wth_tuples {
                let mut coord = [0_usize; 3];
                for (&ax, &v) in bet_axes.iter().zip(b_tup.iter()) {
                    coord[ax] = v;
                }
                for (&ax, &v) in wth_axes.iter().zip(w_tup.iter()) {
                    coord[ax] = v;
                }
                if c_vec[self.flat_idx(coord[0], coord[1], coord[2])].abs() > 1e-15 {
                    active = true;
                    break;
                }
            }
            if !active {
                continue;
            }
            let mut subj_scores = Vec::with_capacity(s_count);
            for s in 0..s_count {
                let mut score = 0.0_f64;
                for w_tup in &wth_tuples {
                    let mut coord = [0_usize; 3];
                    for (&ax, &v) in bet_axes.iter().zip(b_tup.iter()) {
                        coord[ax] = v;
                    }
                    for (&ax, &v) in wth_axes.iter().zip(w_tup.iter()) {
                        coord[ax] = v;
                    }
                    let w = c_vec[self.flat_idx(coord[0], coord[1], coord[2])];
                    if w != 0.0 {
                        score += w * (self.subject_data[s][coord[0]][coord[1]][coord[2]] - origin);
                    }
                }
                subj_scores.push(score);
            }
            let mom = SummaryMoments::from_slice(&subj_scores)?;
            let v_b_s = if s_count >= 2 && !varies_only_by_rounding(&subj_scores) {
                let (s_m, m2_m) = mom.scaled_m2();
                let r = scale_pow2(s_m, -self.err_exp);
                ((r * r * m2_m) / df_s).max(0.0) / sf
            } else {
                0.0
            };
            terms.push((v_b_s, df_s));
        }
        let (se_s, df) = welch_satterthwaite_terms(&terms);
        Ok(Some(ContrastEstimate { diff, se: scale_pow2(se_s, self.err_exp), df, ctrl_var_pair: None, cov_vectors: None }))
    }

    pub(crate) fn eval_marginal_pair(
        &self,
        f_idx: usize,
        lvl_a: usize,
        lvl_b: usize,
        unequal_var: bool,
    ) -> Result<Option<ContrastEstimate>, StatsError> {
        let [la, lb, lc] = self.dims3();
        if f_idx >= 3 || lvl_a >= self.dims3()[f_idx] || lvl_b >= self.dims3()[f_idx] {
            return Ok(None);
        }
        let other_count = (self.flat_len() / self.dims3()[f_idx]) as f64;
        let inv = 1.0 / other_count;
        let mut wa = vec![0.0_f64; self.flat_len()];
        let mut wb = vec![0.0_f64; self.flat_len()];
        for a in 0..la {
            for b in 0..lb {
                for c in 0..lc {
                    let coord = [a, b, c];
                    let idx = self.flat_idx(a, b, c);
                    if coord[f_idx] == lvl_a {
                        wa[idx] = inv;
                    } else if coord[f_idx] == lvl_b {
                        wb[idx] = inv;
                    }
                }
            }
        }
        self.eval_contrast_weights(&wa, &wb, unequal_var)
    }

    pub(crate) fn eval_simple_pair(
        &self,
        cond_f: usize,
        cond_lvl: usize,
        tgt_f: usize,
        t_a: usize,
        t_b: usize,
        unequal_var: bool,
    ) -> Result<Option<ContrastEstimate>, StatsError> {
        let dims3 = self.dims3();
        if cond_f >= 3 || tgt_f >= 3 || cond_f == tgt_f || cond_lvl >= dims3[cond_f] || t_a >= dims3[tgt_f] || t_b >= dims3[tgt_f] {
            return Ok(None);
        }
        let rem_f = 3 - cond_f - tgt_f;
        let inv = 1.0 / (dims3[rem_f] as f64);
        let [la, lb, lc] = dims3;
        let mut wa = vec![0.0_f64; self.flat_len()];
        let mut wb = vec![0.0_f64; self.flat_len()];
        for a in 0..la {
            for b in 0..lb {
                for c in 0..lc {
                    let coord = [a, b, c];
                    if coord[cond_f] != cond_lvl {
                        continue;
                    }
                    let idx = self.flat_idx(a, b, c);
                    if coord[tgt_f] == t_a {
                        wa[idx] = inv;
                    } else if coord[tgt_f] == t_b {
                        wb[idx] = inv;
                    }
                }
            }
        }
        self.eval_contrast_weights(&wa, &wb, unequal_var)
    }

    pub(crate) fn eval_cell_pair(&self, cell_a: &[usize], cell_b: &[usize], unequal_var: bool) -> Result<Option<ContrastEstimate>, StatsError> {
        let dims3 = self.dims3();
        if cell_a.len() != 3 || cell_b.len() != 3 {
            return Ok(None);
        }
        for f in 0..3 {
            if cell_a[f] >= dims3[f] || cell_b[f] >= dims3[f] {
                return Ok(None);
            }
        }
        let mut wa = vec![0.0_f64; self.flat_len()];
        let mut wb = vec![0.0_f64; self.flat_len()];
        wa[self.flat_idx(cell_a[0], cell_a[1], cell_a[2])] = 1.0;
        wb[self.flat_idx(cell_b[0], cell_b[1], cell_b[2])] = 1.0;
        self.eval_contrast_weights(&wa, &wb, unequal_var)
    }

    pub(crate) fn level_mean_estimate(&self, f_idx: usize, lvl: usize) -> Option<f64> {
        let dims3 = self.dims3();
        if f_idx >= 3 || lvl >= dims3[f_idx] {
            return None;
        }
        let [la, lb, lc] = dims3;
        let mut sum = 0.0_f64;
        let mut cnt = 0_usize;
        for (a, plane) in self.cell_means.iter().enumerate().take(la) {
            for (b, row) in plane.iter().enumerate().take(lb) {
                for (c, &val) in row.iter().enumerate().take(lc) {
                    if [a, b, c][f_idx] == lvl {
                        sum += val;
                        cnt += 1;
                    }
                }
            }
        }
        (cnt > 0).then_some(sum / (cnt as f64))
    }

    pub(crate) fn predict_cell(&self, cell: &[usize]) -> f64 {
        if cell.len() >= 3 && cell[0] < self.dims[1] && cell[1] < self.dims[2] && cell[2] < self.dims[3] {
            self.cell_means[cell[0]][cell[1]][cell[2]]
        } else {
            0.0
        }
    }
}

impl RemlContrastModel {
    pub(crate) fn avg_design_over(&self, other_factors: &[usize], tuples: &[Vec<usize>], fixed: &[(usize, usize)]) -> Vec<f64> {
        avg_factorial_design_over(self.total_cols, &self.subsets, &self.factor_basis, self.factor_levels.len(), other_factors, tuples, fixed)
    }

    pub(crate) fn map_to_eff(&self, v_orig: &[f64]) -> Vec<f64> {
        let mut out = vec![0.0_f64; self.beta.len()];
        for (&src, opt_dst) in v_orig.iter().zip(self.col_map.iter()) {
            if let Some(dst) = *opt_dst {
                out[dst] = src;
            }
        }
        out
    }

    pub(crate) fn eval_weight_vecs(&self, wa_orig: &[f64], wb_orig: &[f64]) -> Result<Option<ContrastEstimate>, StatsError> {
        let l_orig: Vec<f64> = wa_orig.iter().zip(wb_orig.iter()).map(|(&a, &b)| a - b).collect();
        // All-zero weights mean that the model formula leaves out every term with the compared factor.
        if l_orig.iter().all(|&w| w == 0.0) || !is_vec_estimable(&self.row_proj, &l_orig)? {
            return Ok(None);
        }
        let l = self.map_to_eff(&l_orig);
        let diff = dot_slice(&l, &self.beta) * self.y_scale;
        let v = quad_form(&l, &self.phi).max(0.0);
        let cov_mat = match self.df_method {
            MixedModelDfMethod::KenwardRoger => &self.phi_a,
            MixedModelDfMethod::Satterthwaite => &self.phi,
        };
        let v_cov = quad_form(&l, cov_mat).max(0.0);
        let se = v_cov.sqrt() * self.y_scale;
        let grad: Vec<f64> = self.phi_m_phi.iter().map(|pmp| quad_form(&l, pmp)).collect();
        let wg = self.w_info_inv.matvec(&grad)?;
        let denom = dot_slice(&grad, &wg);
        let df = if v > 0.0 && denom > 1e-30 * v * v { (2.0 * v * v / denom).clamp_or_lo(1.0, self.n_minus_p) } else { self.n_minus_p };

        let cov_l = cov_mat.matvec(&l)?;
        let ctrl_var_pair = if is_vec_estimable(&self.row_proj, wa_orig)? && is_vec_estimable(&self.row_proj, wb_orig)? {
            let wa = self.map_to_eff(wa_orig);
            let wb = self.map_to_eff(wb_orig);
            Some((quad_form(&wa, cov_mat).max(0.0), quad_form(&wb, cov_mat).max(0.0)))
        } else {
            None
        };
        Ok(Some(ContrastEstimate { diff, se, df, ctrl_var_pair, cov_vectors: Some((l, cov_l)) }))
    }

    pub(crate) fn eval_contrast_over(
        &self,
        other_factors: &[usize],
        tuples: &[Vec<usize>],
        fixed_a: &[(usize, usize)],
        fixed_b: &[(usize, usize)],
        require_shared: bool,
    ) -> Result<Option<ContrastEstimate>, StatsError> {
        let n_factors = self.factor_levels.len();
        let shared: Vec<Vec<usize>> = tuples
            .iter()
            .filter(|t| factorial_pair_cells_exist(&self.observed_cells, n_factors, other_factors, t, fixed_a, fixed_b))
            .cloned()
            .collect();
        if require_shared && shared.is_empty() {
            return Ok(None);
        }
        let all_a = self.avg_design_over(other_factors, tuples, fixed_a);
        let all_b = self.avg_design_over(other_factors, tuples, fixed_b);
        if let Some(est) = self.eval_weight_vecs(&all_a, &all_b)? {
            return Ok(Some(est));
        }
        if shared.is_empty() {
            return Ok(None);
        }
        let wa = self.avg_design_over(other_factors, &shared, fixed_a);
        let wb = self.avg_design_over(other_factors, &shared, fixed_b);
        self.eval_weight_vecs(&wa, &wb)
    }

    pub(crate) fn eval_marginal_pair(&self, f_idx: usize, lvl_a: usize, lvl_b: usize) -> Result<Option<ContrastEstimate>, StatsError> {
        let other_factors: Vec<usize> = (0..self.factor_levels.len()).filter(|&f| f != f_idx).collect();
        let radices: Vec<usize> = other_factors.iter().map(|&f| self.factor_levels[f]).collect();
        let tuples = enumerate_cartesian(&radices)?;
        self.eval_contrast_over(&other_factors, &tuples, &[(f_idx, lvl_a)], &[(f_idx, lvl_b)], false)
    }

    pub(crate) fn eval_simple_pair(
        &self,
        cond_f: usize,
        cond_lvl: usize,
        tgt_f: usize,
        t_a: usize,
        t_b: usize,
    ) -> Result<Option<ContrastEstimate>, StatsError> {
        let other_factors: Vec<usize> = (0..self.factor_levels.len()).filter(|&f| f != cond_f && f != tgt_f).collect();
        let radices: Vec<usize> = other_factors.iter().map(|&f| self.factor_levels[f]).collect();
        let tuples = enumerate_cartesian(&radices)?;
        self.eval_contrast_over(&other_factors, &tuples, &[(cond_f, cond_lvl), (tgt_f, t_a)], &[(cond_f, cond_lvl), (tgt_f, t_b)], true)
    }

    pub(crate) fn level_mean_estimate(&self, f_idx: usize, lvl: usize) -> Result<Option<f64>, StatsError> {
        let other_factors: Vec<usize> = (0..self.factor_levels.len()).filter(|&f| f != f_idx).collect();
        let radices: Vec<usize> = other_factors.iter().map(|&f| self.factor_levels[f]).collect();
        let tuples = enumerate_cartesian(&radices)?;
        let w_orig = self.avg_design_over(&other_factors, &tuples, &[(f_idx, lvl)]);
        if is_vec_estimable(&self.row_proj, &w_orig)? {
            let w = self.map_to_eff(&w_orig);
            Ok(Some(dot_slice(&w, &self.beta) * self.y_scale))
        } else {
            Ok(None)
        }
    }

    pub(crate) fn eval_cell_pair(&self, cell_a: &[usize], cell_b: &[usize]) -> Result<Option<ContrastEstimate>, StatsError> {
        let wa = factorial_design_vector(self.total_cols, &self.subsets, &self.factor_basis, cell_a);
        let wb = factorial_design_vector(self.total_cols, &self.subsets, &self.factor_basis, cell_b);
        self.eval_weight_vecs(&wa, &wb)
    }

    pub(crate) fn predict_cell(&self, cell: &[usize]) -> f64 {
        let dv = factorial_design_vector(self.total_cols, &self.subsets, &self.factor_basis, cell);
        let mapped = self.map_to_eff(&dv);
        dot_slice(&mapped, &self.beta) * self.y_scale
    }
}

impl FactorialPostHocContext {
    pub(crate) fn eval_marginal_pair(
        &self,
        f_idx: usize,
        lvl_a: usize,
        lvl_b: usize,
        unequal_var: bool,
    ) -> Result<Option<ContrastEstimate>, StatsError> {
        match self {
            Self::Ols(m) => m.eval_marginal_pair(f_idx, lvl_a, lvl_b, unequal_var),
            Self::RmBalanced(m) => m.eval_marginal_pair(f_idx, lvl_a, lvl_b, unequal_var),
            Self::RmThreeWay(m) => m.eval_marginal_pair(f_idx, lvl_a, lvl_b, unequal_var),
            Self::Reml(m) => m.eval_marginal_pair(f_idx, lvl_a, lvl_b),
        }
    }

    pub(crate) fn eval_simple_pair(
        &self,
        cond_f: usize,
        cond_lvl: usize,
        tgt_f: usize,
        t_a: usize,
        t_b: usize,
        unequal_var: bool,
    ) -> Result<Option<ContrastEstimate>, StatsError> {
        match self {
            Self::Ols(m) => m.eval_simple_pair(cond_f, cond_lvl, tgt_f, t_a, t_b, unequal_var),
            Self::RmBalanced(m) => m.eval_simple_pair(cond_f, cond_lvl, tgt_f, t_a, t_b, unequal_var),
            Self::RmThreeWay(m) => m.eval_simple_pair(cond_f, cond_lvl, tgt_f, t_a, t_b, unequal_var),
            Self::Reml(m) => m.eval_simple_pair(cond_f, cond_lvl, tgt_f, t_a, t_b),
        }
    }

    pub(crate) fn eval_cell_pair(&self, cell_a: &[usize], cell_b: &[usize], unequal_var: bool) -> Result<Option<ContrastEstimate>, StatsError> {
        match self {
            Self::Ols(m) => m.eval_cell_pair(cell_a, cell_b, unequal_var),
            Self::RmBalanced(m) => m.eval_cell_pair(cell_a, cell_b, unequal_var),
            Self::RmThreeWay(m) => m.eval_cell_pair(cell_a, cell_b, unequal_var),
            Self::Reml(m) => m.eval_cell_pair(cell_a, cell_b),
        }
    }

    pub(crate) fn predict_cell(&self, cell: &[usize]) -> f64 {
        match self {
            Self::Ols(m) => m.predict_cell(cell),
            Self::RmBalanced(m) => m.predict_cell(cell),
            Self::RmThreeWay(m) => m.predict_cell(cell),
            Self::Reml(m) => m.predict_cell(cell),
        }
    }

    pub(crate) fn level_mean_estimate(&self, f_idx: usize, lvl: usize) -> Result<Option<f64>, StatsError> {
        match self {
            Self::Ols(m) => m.level_mean_estimate(f_idx, lvl),
            Self::RmBalanced(m) => Ok(Some(if f_idx == 0 { m.row_means[lvl] } else { m.col_means[lvl] })),
            Self::RmThreeWay(m) => Ok(m.level_mean_estimate(f_idx, lvl)),
            Self::Reml(m) => m.level_mean_estimate(f_idx, lvl),
        }
    }
}
