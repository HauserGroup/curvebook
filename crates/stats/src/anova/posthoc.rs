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

use curvebook_math::SafeClamp;
use std::collections::{BTreeMap, BTreeSet};

use curvebook_doc::{
    FactorialComparisonFamilyMode, MixedModelDfMethod, MultiplicityMethod, MultiplicitySpec, PValueFormat, PairwiseComparisonRecord,
    RepeatedMeasuresDesign, ResultSheet,
};
use curvebook_math::ConfidenceLevel;
use curvebook_math::dist::{
    StudentizedRangeCache, dunnett_two_sided_crit_loadings, dunnett_two_sided_p_loadings, f_isf, f_sf, student_t_two_sided_isf, student_t_two_sided_p,
};
use curvebook_math::linalg::DenseMatrix;
use curvebook_math::sum::SummaryMoments;

use crate::anova::factorial::{FactorialObservations, OlsPostHocModel};
use crate::anova::results::FactorialAnovaResult;
use crate::anova::rm_two_way::{RmBalancedPostHocModel, RmThreeWayPostHocModel};
use crate::error::StatsError;
use crate::multiplicity::{MultiplicityProcedure, PairwiseComparisonDetail, build_multiplicity_tab, try_adjust_p_values};

#[derive(Debug, Clone)]
pub(in crate::anova) struct RemlContrastModel {
    pub(in crate::anova) factor_levels: Vec<usize>,
    pub(in crate::anova) factor_basis: Vec<Vec<Vec<f64>>>,
    pub(in crate::anova) subsets: Vec<Vec<usize>>,
    pub(in crate::anova) total_cols: usize,
    pub(in crate::anova) row_proj: DenseMatrix,
    pub(in crate::anova) col_map: Vec<Option<usize>>,
    pub(in crate::anova) beta: Vec<f64>,
    pub(in crate::anova) phi: DenseMatrix,
    pub(in crate::anova) phi_a: DenseMatrix,
    pub(in crate::anova) w_info_inv: DenseMatrix,
    pub(in crate::anova) phi_m_phi: Vec<DenseMatrix>,
    pub(in crate::anova) n_minus_p: f64,
    pub(in crate::anova) y_scale: f64,
    pub(in crate::anova) df_method: MixedModelDfMethod,
    pub(in crate::anova) observed_cells: BTreeSet<Vec<usize>>,
}

#[derive(Debug, Clone)]
pub(in crate::anova) enum FactorialPostHocContext {
    Ols(OlsPostHocModel),
    RmBalanced(RmBalancedPostHocModel),
    RmThreeWay(RmThreeWayPostHocModel),
    Reml(RemlContrastModel),
}

pub(in crate::anova) struct ContrastEstimate {
    pub(in crate::anova) diff: f64,
    pub(in crate::anova) se: f64,
    pub(in crate::anova) df: f64,
    pub(in crate::anova) ctrl_var_pair: Option<(f64, f64)>,
    pub(in crate::anova) cov_vectors: Option<(Vec<f64>, Vec<f64>)>,
}

#[derive(Clone, Copy)]
pub(in crate::anova) struct NamedSliceContrast<'a> {
    pub(in crate::anova) id_a: usize,
    pub(in crate::anova) id_b: usize,
    pub(in crate::anova) label_a: &'a str,
    pub(in crate::anova) label_b: &'a str,
    pub(in crate::anova) diff: f64,
    pub(in crate::anova) se: f64,
    pub(in crate::anova) df: f64,
}

#[inline]
pub(in crate::anova) fn dot_slice(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b.iter()).map(|(&x, &y)| x * y).sum()
}

pub(in crate::anova) fn quad_form(v: &[f64], mat: &DenseMatrix) -> f64 {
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

pub(in crate::anova) fn is_vec_estimable(row_proj: &DenseMatrix, v: &[f64]) -> Result<bool, StatsError> {
    let norm_sq = dot_slice(v, v);
    if norm_sq <= 0.0 {
        return Ok(true);
    }
    let pv = row_proj.matvec(v)?;
    let err_sq: f64 = v.iter().zip(pv.iter()).map(|(&a, &b)| (a - b) * (a - b)).sum();
    Ok(err_sq <= 1e-12 * norm_sq.max(1.0))
}

pub(in crate::anova) fn satterthwaite_two_term_df(t1_ms: f64, df1: f64, t2_ms: f64, df2: f64) -> f64 {
    let num = t1_ms + t2_ms;
    let den = (t1_ms * t1_ms) / df1.max(1.0) + (t2_ms * t2_ms) / df2.max(1.0);
    if den > 0.0 { (num * num / den).max(1.0) } else { df1.max(df2).max(1.0) }
}

pub(in crate::anova) fn welch_stats_from_weighted_terms(terms: &[(f64, f64)]) -> (f64, f64) {
    let v_sum: f64 = terms.iter().map(|&(v, _)| v.max(0.0)).sum();
    if v_sum <= 0.0 {
        let df_fallback = terms.iter().map(|&(_, df)| df).fold(0.0_f64, f64::max).max(1.0);
        return (0.0, df_fallback);
    }
    let denom: f64 = terms.iter().filter(|&&(v, _)| v > 0.0).map(|&(v, df)| (v * v) / df.max(1.0)).sum();
    let df = if denom > 0.0 { (v_sum * v_sum / denom).max(1.0) } else { 1.0 };
    (v_sum.sqrt(), df)
}

pub(in crate::anova) fn welch_two_slice_stats(a: &[f64], b: &[f64]) -> Result<(f64, f64, f64), StatsError> {
    let ma = SummaryMoments::from_slice(a)?;
    let mb = SummaryMoments::from_slice(b)?;
    let va = if a.len() >= 2 { (ma.css / ((a.len() - 1) as f64)).max(0.0) / (a.len() as f64) } else { 0.0 };
    let vb = if b.len() >= 2 { (mb.css / ((b.len() - 1) as f64)).max(0.0) / (b.len() as f64) } else { 0.0 };
    let dfa = (a.len().saturating_sub(1)).max(1) as f64;
    let dfb = (b.len().saturating_sub(1)).max(1) as f64;
    let (se, df) = welch_stats_from_weighted_terms(&[(va, dfa), (vb, dfb)]);
    Ok((ma.mean - mb.mean, se, df))
}

pub(in crate::anova) fn paired_diff_stats(diffs: &[f64]) -> Result<(f64, f64, f64), StatsError> {
    let m = SummaryMoments::from_slice(diffs)?;
    let n = diffs.len();
    let df = (n.saturating_sub(1)).max(1) as f64;
    let se = if n >= 2 { ((m.css / df).max(0.0) / (n as f64)).sqrt() } else { 0.0 };
    Ok((m.mean, se, df))
}

pub(in crate::anova) fn enumerate_cartesian(radices: &[usize]) -> Result<Vec<Vec<usize>>, StatsError> {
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

pub(in crate::anova) fn factorial_design_vector(
    total_cols: usize,
    subsets: &[Vec<usize>],
    factor_basis: &[Vec<Vec<f64>>],
    cell: &[usize],
) -> Vec<f64> {
    let mut row = Vec::with_capacity(total_cols);
    row.push(1.0);
    for sub in subsets {
        let mut prod = vec![1.0_f64];
        for &f_idx in sub {
            let b_row = &factor_basis[f_idx][cell[f_idx]];
            if b_row.is_empty() {
                prod.clear();
                break;
            }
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

pub(in crate::anova) fn avg_factorial_design_over(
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

pub(in crate::anova) fn factorial_pair_cells_exist(
    observed: &BTreeSet<Vec<usize>>,
    n_factors: usize,
    other_factors: &[usize],
    tup: &[usize],
    fixed_a: &[(usize, usize)],
    fixed_b: &[(usize, usize)],
) -> bool {
    let mut cell = vec![0_usize; n_factors];
    for (&f, &v) in other_factors.iter().zip(tup.iter()) {
        cell[f] = v;
    }
    for &(f, lvl) in fixed_a {
        cell[f] = lvl;
    }
    if !observed.contains(&cell) {
        return false;
    }
    for &(f, lvl) in fixed_b {
        cell[f] = lvl;
    }
    observed.contains(&cell)
}

impl OlsPostHocModel {
    pub(in crate::anova) fn avg_design_over(&self, other_factors: &[usize], tuples: &[Vec<usize>], fixed: &[(usize, usize)]) -> Vec<f64> {
        avg_factorial_design_over(self.total_cols, &self.subsets, &self.factor_basis, self.factor_levels.len(), other_factors, tuples, fixed)
    }

    pub(in crate::anova) fn pair_cells_exist(
        &self,
        other_factors: &[usize],
        tup: &[usize],
        fixed_a: &[(usize, usize)],
        fixed_b: &[(usize, usize)],
    ) -> bool {
        let mut cell = vec![0_usize; self.factor_levels.len()];
        for (&f, &v) in other_factors.iter().zip(tup.iter()) {
            cell[f] = v;
        }
        for &(f, lvl) in fixed_a {
            cell[f] = lvl;
        }
        if !self.cell_stats.contains_key(&cell) {
            return false;
        }
        for &(f, lvl) in fixed_b {
            cell[f] = lvl;
        }
        self.cell_stats.contains_key(&cell)
    }

    pub(in crate::anova) fn eval_contrast_from_tuples(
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

        let (chosen, w_a, w_b, l) = if is_vec_estimable(&self.row_proj, &all_l)? {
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
            (use_tups, wa, wb, lv)
        } else if !shared.is_empty() {
            let wa = self.avg_design_over(other_factors, &shared, fixed_a);
            let wb = self.avg_design_over(other_factors, &shared, fixed_b);
            let lv: Vec<f64> = wa.iter().zip(wb.iter()).map(|(&a, &b)| a - b).collect();
            if !is_vec_estimable(&self.row_proj, &lv)? {
                return Ok(None);
            }
            (shared.as_slice(), wa, wb, lv)
        } else {
            return Ok(None);
        };

        let diff = dot_slice(&l, &self.beta);
        if unequal_var && chosen.iter().all(|t| self.pair_cells_exist(other_factors, t, fixed_a, fixed_b)) {
            let w = 1.0 / (chosen.len() as f64);
            let w2 = w * w;
            // Accumulate weights on independent cell variances `s_c^2` (`n_c >= 2`) directly, and
            // collect total singleton weight `W_sing` for cells with `n_c < 2` whose variance is
            // estimated by `self.ms_resid`. Expanding `W_sing * MS_resid` into its underlying
            // independent within-cell variances `(n_k - 1) / df_resid * s_k^2` (plus independent
            // lack-of-fit residual SS, if any) guarantees every term passed to Welch–Satterthwaite
            // is mutually independent and `df <= df_resid`.
            let mut cell_var_weights: BTreeMap<Vec<usize>, f64> = BTreeMap::new();
            let mut singleton_weight = 0.0_f64;
            let mut cell = vec![0_usize; self.factor_levels.len()];
            for tup in chosen {
                for (&f, &v) in other_factors.iter().zip(tup.iter()) {
                    cell[f] = v;
                }
                for fixed in [fixed_a, fixed_b] {
                    for &(f, lvl) in fixed {
                        cell[f] = lvl;
                    }
                    if let Some(st) = self.cell_stats.get(&cell) {
                        if st.count >= 2 {
                            *cell_var_weights.entry(cell.clone()).or_insert(0.0) += w2 / (st.count as f64);
                        } else {
                            singleton_weight += w2;
                        }
                    }
                }
            }
            let mut terms = Vec::with_capacity(self.cell_stats.len() + 1);
            if singleton_weight > 0.0 && self.df_resid > 0.0 {
                let mut df_pure = 0.0_f64;
                let mut ss_pure = 0.0_f64;
                for (k_cell, st) in &self.cell_stats {
                    if st.count >= 2 {
                        let df_k = (st.count - 1) as f64;
                        df_pure += df_k;
                        ss_pure += df_k * st.var_unbiased;
                        *cell_var_weights.entry(k_cell.clone()).or_insert(0.0) += singleton_weight * (df_k / self.df_resid);
                    }
                }
                let df_lof = (self.df_resid - df_pure).max(0.0);
                let ss_lof = (self.ms_resid * self.df_resid - ss_pure).max(0.0);
                if df_pure <= 0.0 {
                    terms.push((singleton_weight * self.ms_resid, self.df_resid));
                } else if df_lof > 1e-9 && ss_lof > 0.0 {
                    terms.push((singleton_weight * (ss_lof / self.df_resid), df_lof));
                }
            }
            for (k_cell, weight) in cell_var_weights {
                if weight > 0.0
                    && let Some(st) = self.cell_stats.get(&k_cell)
                    && st.count >= 2
                {
                    terms.push((weight * st.var_unbiased, (st.count - 1) as f64));
                }
            }
            let (se, df) = welch_stats_from_weighted_terms(&terms);
            return Ok(Some(ContrastEstimate { diff, se, df, ctrl_var_pair: None, cov_vectors: None }));
        }

        let cov_l_raw = self.cov_unscaled.matvec(&l)?;
        let cov_l: Vec<f64> = cov_l_raw.into_iter().map(|v| v * self.ms_resid).collect();
        let se = dot_slice(&l, &cov_l).max(0.0).sqrt();
        let ctrl_var_pair = if is_vec_estimable(&self.row_proj, &w_a)? && is_vec_estimable(&self.row_proj, &w_b)? {
            Some(((self.ms_resid * quad_form(&w_a, &self.cov_unscaled)).max(0.0), (self.ms_resid * quad_form(&w_b, &self.cov_unscaled)).max(0.0)))
        } else {
            None
        };
        Ok(Some(ContrastEstimate { diff, se, df: self.df_resid, ctrl_var_pair, cov_vectors: Some((l, cov_l)) }))
    }

    pub(in crate::anova) fn eval_marginal_pair(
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

    pub(in crate::anova) fn eval_simple_pair(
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

    pub(in crate::anova) fn level_mean_estimate(&self, f_idx: usize, lvl: usize) -> Result<Option<f64>, StatsError> {
        let other_factors: Vec<usize> = (0..self.factor_levels.len()).filter(|&f| f != f_idx).collect();
        let radices: Vec<usize> = other_factors.iter().map(|&f| self.factor_levels[f].len()).collect();
        let tuples = enumerate_cartesian(&radices)?;
        let w = self.avg_design_over(&other_factors, &tuples, &[(f_idx, lvl)]);
        if is_vec_estimable(&self.row_proj, &w)? { Ok(Some(dot_slice(&w, &self.beta))) } else { Ok(None) }
    }

    pub(in crate::anova) fn eval_cell_pair(
        &self,
        cell_a: &[usize],
        cell_b: &[usize],
        unequal_var: bool,
    ) -> Result<Option<ContrastEstimate>, StatsError> {
        let fixed_a: Vec<(usize, usize)> = cell_a.iter().copied().enumerate().collect();
        let fixed_b: Vec<(usize, usize)> = cell_b.iter().copied().enumerate().collect();
        self.eval_contrast_from_tuples(&[], &[Vec::new()], &fixed_a, &fixed_b, unequal_var)
    }

    pub(in crate::anova) fn predict_cell(&self, cell: &[usize]) -> f64 {
        let dv = factorial_design_vector(self.total_cols, &self.subsets, &self.factor_basis, cell);
        dot_slice(&dv, &self.beta)
    }
}

impl RmBalancedPostHocModel {
    pub(in crate::anova) fn subject_marginal_values(&self, factor_idx: usize, lvl: usize) -> Vec<f64> {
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

    pub(in crate::anova) fn eval_marginal_pair(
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
            let (ms, df) = if f_idx == 0 { (self.err_a_ms, self.err_a_df) } else { (self.err_b_ms, self.err_b_df) };
            let other = if f_idx == 0 { self.b_count as f64 } else { self.a_count as f64 };
            if is_between {
                let n_a = self.group_counts[lvl_a] as f64;
                let n_b = self.group_counts[lvl_b] as f64;
                let v_a = (ms / (n_a * other)).max(0.0);
                let v_b = (ms / (n_b * other)).max(0.0);
                return Ok(Some(ContrastEstimate { diff, se: (v_a + v_b).sqrt(), df, ctrl_var_pair: Some((v_a, v_b)), cov_vectors: None }));
            }
            if is_split_plot_within {
                let g_f = self.group_counts.len() as f64;
                let inv_sum: f64 = self.group_counts.iter().map(|&n| 1.0 / (n as f64)).sum();
                let n_h = g_f / inv_sum;
                let v_lvl = (ms / (g_f * n_h)).max(0.0);
                return Ok(Some(ContrastEstimate { diff, se: (2.0 * v_lvl).sqrt(), df, ctrl_var_pair: Some((v_lvl, v_lvl)), cov_vectors: None }));
            }
            let n_eff = (self.s_count as f64) * other;
            let v_lvl = (ms / n_eff).max(0.0);
            return Ok(Some(ContrastEstimate { diff, se: (2.0 * v_lvl).sqrt(), df, ctrl_var_pair: Some((v_lvl, v_lvl)), cov_vectors: None }));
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
            let diffs: Vec<f64> = va.into_iter().zip(vb).map(|(x, y)| x - y).collect();
            let (d, se, df) = paired_diff_stats(&diffs)?;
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
            let diffs: Vec<f64> = sa.iter().zip(sb.iter()).map(|(&x, &y)| x - y).collect();
            if diffs.len() >= 2 {
                let (_, g_se, g_df) = paired_diff_stats(&diffs)?;
                terms.push((w2 * g_se * g_se, g_df));
            } else {
                pooled_fallback_var += w2 * 2.0 * self.err_ab_ms;
            }
        }
        if pooled_fallback_var > 0.0 {
            terms.push((pooled_fallback_var, self.err_ab_df));
        }
        let (se, raw_df) = welch_stats_from_weighted_terms(&terms);
        let df = if pooled_fallback_var > 0.0 { raw_df.min(self.err_ab_df) } else { raw_df };
        Ok(Some(ContrastEstimate { diff, se, df, ctrl_var_pair: None, cov_vectors: None }))
    }

    pub(in crate::anova) fn eval_simple_pair(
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
            let (ms_pool, df_pool) = if is_pure_within {
                (self.err_ab_ms, self.err_ab_df)
            } else {
                let (err_t_ms, err_t_df, n_other) = if tgt_f == 0 {
                    (self.err_a_ms, self.err_a_df, self.b_count as f64)
                } else {
                    (self.err_b_ms, self.err_b_df, self.a_count as f64)
                };
                let ms_num = err_t_ms + (n_other - 1.0) * self.err_ab_ms;
                let df = satterthwaite_two_term_df(err_t_ms, err_t_df, (n_other - 1.0) * self.err_ab_ms, self.err_ab_df);
                (ms_num / n_other, df)
            };
            let v_a = (ms_pool / n_a).max(0.0);
            let v_b = (ms_pool / n_b).max(0.0);
            return Ok(Some(ContrastEstimate { diff, se: (v_a + v_b).sqrt(), df: df_pool, ctrl_var_pair: Some((v_a, v_b)), cov_vectors: None }));
        }

        let is_between =
            matches!((self.design, tgt_f), (RepeatedMeasuresDesign::ColumnFactorMatched, 0) | (RepeatedMeasuresDesign::RowFactorMatched, 1));
        if is_between {
            let (d, se, df) = welch_two_slice_stats(va, vb)?;
            Ok(Some(ContrastEstimate { diff: d, se, df, ctrl_var_pair: None, cov_vectors: None }))
        } else {
            let diffs: Vec<f64> = va.iter().zip(vb.iter()).map(|(&x, &y)| x - y).collect();
            let (d, se, df) = paired_diff_stats(&diffs)?;
            Ok(Some(ContrastEstimate { diff: d, se, df, ctrl_var_pair: None, cov_vectors: None }))
        }
    }

    pub(in crate::anova) fn eval_cell_pair(
        &self,
        cell_a: &[usize],
        cell_b: &[usize],
        unequal_var: bool,
    ) -> Result<Option<ContrastEstimate>, StatsError> {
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
            let (ms_pooled, df) = match self.design {
                RepeatedMeasuresDesign::ColumnFactorMatched => {
                    let t1 = self.err_a_ms;
                    let t2 = (bf - 1.0) * self.err_ab_ms;
                    ((t1 + t2) / bf, satterthwaite_two_term_df(t1, self.err_a_df, t2, self.err_ab_df))
                }
                RepeatedMeasuresDesign::RowFactorMatched => {
                    let t1 = self.err_b_ms;
                    let t2 = (af - 1.0) * self.err_ab_ms;
                    ((t1 + t2) / af, satterthwaite_two_term_df(t1, self.err_b_df, t2, self.err_ab_df))
                }
                RepeatedMeasuresDesign::BothFactorsMatched | RepeatedMeasuresDesign::None => {
                    // Var(Ybar_{ra,ca} - Ybar_{rb,cb}) = (2/S) * ((1/b)*MS_SA + (1/a)*MS_SB + (1 - 1/a - 1/b)*MS_SAB).
                    let w_a = (1.0 / bf) * self.err_a_ms;
                    let w_b = (1.0 / af) * self.err_b_ms;
                    let w_ab = (1.0 - 1.0 / af - 1.0 / bf).max(0.0) * self.err_ab_ms;
                    let (_, df_sat) = welch_stats_from_weighted_terms(&[(w_a, self.err_a_df), (w_b, self.err_b_df), (w_ab, self.err_ab_df)]);
                    (w_a + w_b + w_ab, df_sat)
                }
            };
            let v_a = (ms_pooled / n_a).max(0.0);
            let v_b = (ms_pooled / n_b).max(0.0);
            return Ok(Some(ContrastEstimate { diff, se: (v_a + v_b).sqrt(), df, ctrl_var_pair: Some((v_a, v_b)), cov_vectors: None }));
        }
        if self.design == RepeatedMeasuresDesign::BothFactorsMatched {
            let diffs: Vec<f64> = va.iter().zip(vb.iter()).map(|(&x, &y)| x - y).collect();
            let (d, se, df) = paired_diff_stats(&diffs)?;
            Ok(Some(ContrastEstimate { diff: d, se, df, ctrl_var_pair: None, cov_vectors: None }))
        } else {
            let (d, se, df) = welch_two_slice_stats(va, vb)?;
            Ok(Some(ContrastEstimate { diff: d, se, df, ctrl_var_pair: None, cov_vectors: None }))
        }
    }

    pub(in crate::anova) fn predict_cell(&self, cell: &[usize]) -> f64 {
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
        let mut diff = 0.0_f64;
        for a in 0..la {
            for b in 0..lb {
                for c in 0..lc {
                    let w = c_vec[self.flat_idx(a, b, c)];
                    if w != 0.0 {
                        diff += w * self.cell_means[a][b][c];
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
            let (se, df) = welch_stats_from_weighted_terms(&terms);
            return Ok(Some(ContrastEstimate { diff, se, df, ctrl_var_pair: None, cov_vectors: Some((c_vec, cov_c)) }));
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
                        score += w * self.subject_data[s][coord[0]][coord[1]][coord[2]];
                    }
                }
                subj_scores.push(score);
            }
            let mom = SummaryMoments::from_slice(&subj_scores)?;
            let v_b = if s_count >= 2 { (mom.css / df_s).max(0.0) / sf } else { 0.0 };
            terms.push((v_b, df_s));
        }
        let (se, df) = welch_stats_from_weighted_terms(&terms);
        Ok(Some(ContrastEstimate { diff, se, df, ctrl_var_pair: None, cov_vectors: None }))
    }

    pub(in crate::anova) fn eval_marginal_pair(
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

    pub(in crate::anova) fn eval_simple_pair(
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

    pub(in crate::anova) fn eval_cell_pair(
        &self,
        cell_a: &[usize],
        cell_b: &[usize],
        unequal_var: bool,
    ) -> Result<Option<ContrastEstimate>, StatsError> {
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

    pub(in crate::anova) fn level_mean_estimate(&self, f_idx: usize, lvl: usize) -> Option<f64> {
        let dims3 = self.dims3();
        if f_idx >= 3 || lvl >= dims3[f_idx] {
            return None;
        }
        let [la, lb, lc] = dims3;
        let mut sum = 0.0_f64;
        let mut cnt = 0_usize;
        for a in 0..la {
            for b in 0..lb {
                for c in 0..lc {
                    if [a, b, c][f_idx] == lvl {
                        sum += self.cell_means[a][b][c];
                        cnt += 1;
                    }
                }
            }
        }
        (cnt > 0).then(|| sum / (cnt as f64))
    }

    pub(in crate::anova) fn predict_cell(&self, cell: &[usize]) -> f64 {
        if cell.len() >= 3 && cell[0] < self.dims[1] && cell[1] < self.dims[2] && cell[2] < self.dims[3] {
            self.cell_means[cell[0]][cell[1]][cell[2]]
        } else {
            0.0
        }
    }
}

impl RemlContrastModel {
    pub(in crate::anova) fn avg_design_over(&self, other_factors: &[usize], tuples: &[Vec<usize>], fixed: &[(usize, usize)]) -> Vec<f64> {
        avg_factorial_design_over(self.total_cols, &self.subsets, &self.factor_basis, self.factor_levels.len(), other_factors, tuples, fixed)
    }

    pub(in crate::anova) fn map_to_eff(&self, v_orig: &[f64]) -> Vec<f64> {
        let mut out = vec![0.0_f64; self.beta.len()];
        for (&src, opt_dst) in v_orig.iter().zip(self.col_map.iter()) {
            if let Some(dst) = *opt_dst {
                out[dst] = src;
            }
        }
        out
    }

    pub(in crate::anova) fn eval_weight_vecs(&self, wa_orig: &[f64], wb_orig: &[f64]) -> Result<Option<ContrastEstimate>, StatsError> {
        let l_orig: Vec<f64> = wa_orig.iter().zip(wb_orig.iter()).map(|(&a, &b)| a - b).collect();
        if !is_vec_estimable(&self.row_proj, &l_orig)? {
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

        let y2 = self.y_scale * self.y_scale;
        let cov_l_raw = cov_mat.matvec(&l)?;
        let cov_l: Vec<f64> = cov_l_raw.into_iter().map(|val| val * y2).collect();
        let ctrl_var_pair = if is_vec_estimable(&self.row_proj, wa_orig)? && is_vec_estimable(&self.row_proj, wb_orig)? {
            let wa = self.map_to_eff(wa_orig);
            let wb = self.map_to_eff(wb_orig);
            Some(((quad_form(&wa, cov_mat) * y2).max(0.0), (quad_form(&wb, cov_mat) * y2).max(0.0)))
        } else {
            None
        };
        Ok(Some(ContrastEstimate { diff, se, df, ctrl_var_pair, cov_vectors: Some((l, cov_l)) }))
    }

    pub(in crate::anova) fn eval_contrast_over(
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

    pub(in crate::anova) fn eval_marginal_pair(&self, f_idx: usize, lvl_a: usize, lvl_b: usize) -> Result<Option<ContrastEstimate>, StatsError> {
        let other_factors: Vec<usize> = (0..self.factor_levels.len()).filter(|&f| f != f_idx).collect();
        let radices: Vec<usize> = other_factors.iter().map(|&f| self.factor_levels[f]).collect();
        let tuples = enumerate_cartesian(&radices)?;
        self.eval_contrast_over(&other_factors, &tuples, &[(f_idx, lvl_a)], &[(f_idx, lvl_b)], false)
    }

    pub(in crate::anova) fn eval_simple_pair(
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

    pub(in crate::anova) fn level_mean_estimate(&self, f_idx: usize, lvl: usize) -> Result<Option<f64>, StatsError> {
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

    pub(in crate::anova) fn eval_cell_pair(&self, cell_a: &[usize], cell_b: &[usize]) -> Result<Option<ContrastEstimate>, StatsError> {
        let wa = factorial_design_vector(self.total_cols, &self.subsets, &self.factor_basis, cell_a);
        let wb = factorial_design_vector(self.total_cols, &self.subsets, &self.factor_basis, cell_b);
        self.eval_weight_vecs(&wa, &wb)
    }

    pub(in crate::anova) fn predict_cell(&self, cell: &[usize]) -> f64 {
        let dv = factorial_design_vector(self.total_cols, &self.subsets, &self.factor_basis, cell);
        let mapped = self.map_to_eff(&dv);
        dot_slice(&mapped, &self.beta) * self.y_scale
    }
}

impl FactorialPostHocContext {
    pub(in crate::anova) fn eval_marginal_pair(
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

    pub(in crate::anova) fn eval_simple_pair(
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

    pub(in crate::anova) fn eval_cell_pair(
        &self,
        cell_a: &[usize],
        cell_b: &[usize],
        unequal_var: bool,
    ) -> Result<Option<ContrastEstimate>, StatsError> {
        match self {
            Self::Ols(m) => m.eval_cell_pair(cell_a, cell_b, unequal_var),
            Self::RmBalanced(m) => m.eval_cell_pair(cell_a, cell_b, unequal_var),
            Self::RmThreeWay(m) => m.eval_cell_pair(cell_a, cell_b, unequal_var),
            Self::Reml(m) => m.eval_cell_pair(cell_a, cell_b),
        }
    }

    pub(in crate::anova) fn predict_cell(&self, cell: &[usize]) -> f64 {
        match self {
            Self::Ols(m) => m.predict_cell(cell),
            Self::RmBalanced(m) => m.predict_cell(cell),
            Self::RmThreeWay(m) => m.predict_cell(cell),
            Self::Reml(m) => m.predict_cell(cell),
        }
    }

    pub(in crate::anova) fn level_mean_estimate(&self, f_idx: usize, lvl: usize) -> Result<Option<f64>, StatsError> {
        match self {
            Self::Ols(m) => m.level_mean_estimate(f_idx, lvl),
            Self::RmBalanced(m) => Ok(Some(if f_idx == 0 { m.row_means[lvl] } else { m.col_means[lvl] })),
            Self::RmThreeWay(m) => Ok(m.level_mean_estimate(f_idx, lvl)),
            Self::Reml(m) => m.level_mean_estimate(f_idx, lvl),
        }
    }
}

pub(in crate::anova) fn push_pairwise_outputs_with_footnote(
    out: &mut ResultSheet,
    details: &[PairwiseComparisonDetail],
    tab_id: &str,
    title: &str,
    p_fmt: PValueFormat,
    confidence: ConfidenceLevel,
    extra_footnote: Option<String>,
) {
    if details.is_empty() {
        return;
    }
    let mut tab = build_multiplicity_tab(details, title, p_fmt, confidence);
    tab.id = tab_id.to_owned();
    if let Some(note) = extra_footnote {
        tab.footnotes.push(note);
    }
    out.tabs.push(tab);
    for d in details {
        out.pairwise_comparisons.push(PairwiseComparisonRecord {
            group_a: d.group_a,
            group_b: d.group_b,
            label_a: d.label_a.clone(),
            label_b: d.label_b.clone(),
            estimate_diff: Some(d.mean_diff),
            raw_p_or_q: d.adjusted_p_or_q,
            is_fdr_q: d.is_fdr_q,
            significant: d.significant,
        });
    }
}

/// Set `significant` on a pairwise comparison: true when the adjusted *p* (or FDR *q*) is finite and
/// at or below `threshold`.
pub(in crate::anova) fn mark_pair_significance(mut detail: PairwiseComparisonDetail, threshold: f64) -> PairwiseComparisonDetail {
    detail.significant = threshold.is_finite() && detail.adjusted_p_or_q.is_finite() && detail.adjusted_p_or_q <= threshold;
    detail
}

pub(in crate::anova) fn zero_se_pair(diff: f64, unsigned: bool) -> (f64, f64) {
    if diff != 0.0 { (if unsigned { f64::INFINITY } else { diff.signum() * f64::INFINITY }, 0.0) } else { (0.0, 1.0) }
}

pub(in crate::anova) fn compare_independent_newman_keuls(
    entries: &[NamedSliceContrast<'_>],
    stats: &[f64],
    raw_p: &[f64],
    threshold: f64,
    crit_memo: &mut CriticalValueMemo,
    use_duncan: bool,
) -> Result<Vec<PairwiseComparisonDetail>, StatsError> {
    let m = entries.len();
    let mut order: Vec<usize> = (0..m).collect();
    order.sort_by(|&a, &b| raw_p[a].total_cmp(&raw_p[b]).then_with(|| stats[b].abs().total_cmp(&stats[a].abs())));

    let mut adj_vec = vec![1.0_f64; m];
    let mut running_max = 0.0_f64;
    for (rank, &orig_idx) in order.iter().enumerate() {
        let e = &entries[orig_idx];
        let m_rem = m - rank;
        let cand = if e.se > 0.0 {
            let t_abs = (e.diff / e.se).abs();
            // Each independent 2-level slice spans `c = 2` means (`m_rem` remaining slices),
            // where Duncan's protection level `alpha_2 = alpha` coincides with step-down SNK
            // Studentized Maximum Modulus `max_sf(sqrt(2)*|t|, m_rem, 2, df)`.
            let p_rng = crit_memo.max_sf(std::f64::consts::SQRT_2 * t_abs, m_rem, 2, e.df)?;
            if use_duncan { crate::multiplicity::duncan_range_adjusted_p(p_rng, 2) } else { p_rng }
        } else {
            raw_p[orig_idx]
        };
        running_max = running_max.max(cand).max(raw_p[orig_idx]).clamp_or_lo(0.0, 1.0);
        adj_vec[orig_idx] = running_max;
    }

    let mut out = Vec::with_capacity(m);
    for (idx, e) in entries.iter().enumerate() {
        out.push(mark_pair_significance(
            PairwiseComparisonDetail {
                group_a: e.id_a,
                group_b: e.id_b,
                label_a: e.label_a.to_owned(),
                label_b: e.label_b.to_owned(),
                mean_diff: e.diff,
                se_diff: e.se,
                df: e.df,
                statistic: stats[idx],
                raw_p: raw_p[idx],
                adjusted_p_or_q: adj_vec[idx],
                is_fdr_q: false,
                ci: None,
                significant: false,
            },
            threshold,
        ));
    }
    Ok(out)
}

pub(in crate::anova) fn compare_independent_contrast_family(
    entries: &[NamedSliceContrast<'_>],
    proc_req: MultiplicityProcedure,
    threshold: f64,
    ci_alpha: f64,
    report_ci: bool,
) -> Result<Vec<PairwiseComparisonDetail>, StatsError> {
    compare_independent_contrast_family_with_memo(entries, proc_req, threshold, ci_alpha, report_ci, &mut CriticalValueMemo::new())
}

pub(in crate::anova) fn compare_independent_contrast_family_with_memo(
    entries: &[NamedSliceContrast<'_>],
    proc_req: MultiplicityProcedure,
    threshold: f64,
    ci_alpha: f64,
    report_ci: bool,
    crit_memo: &mut CriticalValueMemo,
) -> Result<Vec<PairwiseComparisonDetail>, StatsError> {
    let m = entries.len();
    if matches!(proc_req, MultiplicityProcedure::DunnRankSum | MultiplicityProcedure::LinearTrend) {
        return Err(StatsError::IncompatibleAnalysisSpec {
            expected: "parametric pairwise or vs-control contrast multiplicity procedure (None, TukeyKramer, NewmanKeuls, Dunnett, GamesHowell, TamhaneT2, DunnettT3, Bonferroni, Sidak, HolmBonferroni, HolmSidak, FisherLsd, or FDR)",
        });
    }
    if m == 0 {
        return Ok(Vec::new());
    }
    if !threshold.is_finite() || threshold <= 0.0 || threshold >= 1.0 {
        return Err(StatsError::InvalidParameter { name: "threshold", value: threshold });
    }
    if report_ci && (!ci_alpha.is_finite() || ci_alpha <= 0.0 || ci_alpha >= 1.0) {
        return Err(StatsError::InvalidParameter { name: "ci_alpha", value: ci_alpha });
    }
    let uses_q_stat = matches!(
        proc_req,
        MultiplicityProcedure::TukeyKramer | MultiplicityProcedure::NewmanKeuls | MultiplicityProcedure::Duncan | MultiplicityProcedure::GamesHowell
    );
    let mut raw_p = Vec::with_capacity(m);
    let mut stats = Vec::with_capacity(m);
    for e in entries {
        if !e.diff.is_finite() || !e.se.is_finite() || e.se < 0.0 || !e.df.is_finite() || e.df <= 0.0 {
            return Err(StatsError::Math(curvebook_math::MathError::DomainError { name: "contrast_estimate", value: f64::NAN }));
        }
        if e.se > 0.0 {
            let t = e.diff / e.se;
            let rp = student_t_two_sided_p(t, e.df)?;
            if !rp.is_finite() {
                return Err(StatsError::Math(curvebook_math::MathError::DomainError { name: "contrast_p_value", value: rp }));
            }
            raw_p.push(rp);
            stats.push(if uses_q_stat { t.abs() * std::f64::consts::SQRT_2 } else { t });
        } else {
            let (st, rp) = zero_se_pair(e.diff, uses_q_stat);
            raw_p.push(rp);
            stats.push(st);
        }
    }

    if m == 1 || matches!(proc_req, MultiplicityProcedure::None | MultiplicityProcedure::FisherLsd) {
        let mut out = Vec::with_capacity(m);
        for (idx, e) in entries.iter().enumerate() {
            let ci = if report_ci && !matches!(proc_req, MultiplicityProcedure::NewmanKeuls | MultiplicityProcedure::Duncan) {
                let tc = student_t_two_sided_isf(ci_alpha.clamp_or_lo(1e-12, 0.9999), e.df)?;
                Some((e.diff - tc * e.se, e.diff + tc * e.se))
            } else {
                None
            };
            out.push(mark_pair_significance(
                PairwiseComparisonDetail {
                    group_a: e.id_a,
                    group_b: e.id_b,
                    label_a: e.label_a.to_owned(),
                    label_b: e.label_b.to_owned(),
                    mean_diff: e.diff,
                    se_diff: e.se,
                    df: e.df,
                    statistic: stats[idx],
                    raw_p: raw_p[idx],
                    adjusted_p_or_q: raw_p[idx],
                    is_fdr_q: false,
                    ci,
                    significant: false,
                },
                threshold,
            ));
        }
        return Ok(out);
    }

    match proc_req {
        MultiplicityProcedure::NewmanKeuls => compare_independent_newman_keuls(entries, &stats, &raw_p, threshold, crit_memo, false),
        MultiplicityProcedure::Duncan => compare_independent_newman_keuls(entries, &stats, &raw_p, threshold, crit_memo, true),
        MultiplicityProcedure::TukeyKramer
        | MultiplicityProcedure::GamesHowell
        | MultiplicityProcedure::DunnettT3
        | MultiplicityProcedure::Dunnett { .. } => {
            let mut active_indices = Vec::with_capacity(m);
            let mut queries = Vec::with_capacity(m);
            for (idx, e) in entries.iter().enumerate() {
                if e.se > 0.0 {
                    let t_abs = (e.diff / e.se).abs();
                    active_indices.push(idx);
                    queries.push((std::f64::consts::SQRT_2 * t_abs, e.df));
                }
            }
            let batched_p = crit_memo.batch_max_sf(m, 2, &queries)?;
            let mut adj_ps = raw_p.clone();
            for (&orig_idx, &p_val) in active_indices.iter().zip(batched_p.iter()) {
                adj_ps[orig_idx] = p_val;
            }
            let mut out = Vec::with_capacity(m);
            for (idx, e) in entries.iter().enumerate() {
                let adj_p = adj_ps[idx];
                let ci = if report_ci {
                    let crit = crit_memo.max_isf(ci_alpha, m, 2, e.df)? * std::f64::consts::FRAC_1_SQRT_2;
                    Some((e.diff - crit * e.se, e.diff + crit * e.se))
                } else {
                    None
                };
                out.push(mark_pair_significance(
                    PairwiseComparisonDetail {
                        group_a: e.id_a,
                        group_b: e.id_b,
                        label_a: e.label_a.to_owned(),
                        label_b: e.label_b.to_owned(),
                        mean_diff: e.diff,
                        se_diff: e.se,
                        df: e.df,
                        statistic: stats[idx],
                        raw_p: raw_p[idx],
                        adjusted_p_or_q: adj_p,
                        is_fdr_q: false,
                        ci,
                        significant: false,
                    },
                    threshold,
                ));
            }
            Ok(out)
        }
        _ => {
            let eff_proc = if matches!(proc_req, MultiplicityProcedure::TamhaneT2) { MultiplicityProcedure::Sidak } else { proc_req };
            let (adj_p, is_fdr) = try_adjust_p_values(&raw_p, eff_proc, threshold)?;
            let per_alpha = match eff_proc {
                MultiplicityProcedure::Bonferroni => Some(ci_alpha / (m as f64)),
                MultiplicityProcedure::Sidak => Some(1.0 - (1.0 - ci_alpha).powf(1.0 / (m as f64))),
                _ => None,
            };
            let mut out = Vec::with_capacity(m);
            for (idx, e) in entries.iter().enumerate() {
                let ci = match (report_ci, per_alpha) {
                    (true, Some(a)) => {
                        let tc = student_t_two_sided_isf(a.clamp_or_lo(1e-12, 0.9999), e.df)?;
                        Some((e.diff - tc * e.se, e.diff + tc * e.se))
                    }
                    _ => None,
                };
                out.push(mark_pair_significance(
                    PairwiseComparisonDetail {
                        group_a: e.id_a,
                        group_b: e.id_b,
                        label_a: e.label_a.to_owned(),
                        label_b: e.label_b.to_owned(),
                        mean_diff: e.diff,
                        se_diff: e.se,
                        df: e.df,
                        statistic: stats[idx],
                        raw_p: raw_p[idx],
                        adjusted_p_or_q: adj_p[idx],
                        is_fdr_q: is_fdr,
                        ci,
                        significant: false,
                    },
                    threshold,
                ));
            }
            Ok(out)
        }
    }
}

/// Memo for simultaneous Studentized-range critical values and batched *p*-value caches at one
/// confidence level.
///
/// Inverting the Studentized-range family takes a root search over nested quadrature, and
/// evaluating thousands of adjusted *p*-values per pair repeats outer chi-scale and inner Gaussian
/// range integrals. Sharing both the critical-value map and [`StudentizedRangeCache`] across every
/// pair under a pooled error term and across every slice of a simple-effects family keeps every
/// interval sharing `(r, c, df)` bit-identical to one another (and within `1e-11` relative of
/// uncached scalar quadrature) while reducing per-pair *p*-value work to microseconds. One memo
/// must only serve a single confidence level.
pub(in crate::anova) struct CriticalValueMemo {
    cached: Vec<((usize, usize, u64), f64)>,
    range_cache: StudentizedRangeCache,
}

impl CriticalValueMemo {
    pub(in crate::anova) fn new() -> Self {
        Self { cached: Vec::new(), range_cache: StudentizedRangeCache::new() }
    }

    #[cfg_attr(not(test), allow(dead_code))]
    fn get(&mut self, r: usize, c: usize, df: f64, compute: impl FnOnce(f64) -> Result<f64, StatsError>) -> Result<f64, StatsError> {
        let key = (r, c, df.to_bits());
        if let Some(&(_, value)) = self.cached.iter().find(|(k, _)| *k == key) {
            return Ok(value);
        }
        let value = compute(df)?;
        self.cached.push((key, value));
        Ok(value)
    }

    fn max_isf(&mut self, alpha: f64, r: usize, c: usize, df: f64) -> Result<f64, StatsError> {
        let key = (r, c, df.to_bits());
        if let Some(&(_, value)) = self.cached.iter().find(|(k, _)| *k == key) {
            return Ok(value);
        }
        let value = self.range_cache.max_isf(alpha, r, c, df)?;
        self.cached.push((key, value));
        Ok(value)
    }

    fn max_sf(&mut self, q: f64, r: usize, c: usize, df: f64) -> Result<f64, StatsError> {
        Ok(self.range_cache.max_sf(q, r, c, df)?)
    }

    fn batch_max_sf(&mut self, r: usize, c: usize, queries: &[(f64, f64)]) -> Result<Vec<f64>, StatsError> {
        if queries.is_empty() {
            return Ok(Vec::new());
        }
        let first_df = queries[0].1;
        let first_bits = first_df.to_bits();
        if queries.iter().all(|&(_, df)| df.to_bits() == first_bits) {
            let qs: Vec<f64> = queries.iter().map(|&(q, _)| q).collect();
            return Ok(self.range_cache.max_sf_batch(&qs, r, c, first_df)?);
        }
        let mut by_df: BTreeMap<u64, Vec<(usize, f64)>> = BTreeMap::new();
        for (idx, &(q, df)) in queries.iter().enumerate() {
            by_df.entry(df.to_bits()).or_default().push((idx, q));
        }
        let mut out = vec![0.0_f64; queries.len()];
        for (df_bits, group) in by_df {
            let df = f64::from_bits(df_bits);
            let qs: Vec<f64> = group.iter().map(|&(_, q)| q).collect();
            let ps = self.range_cache.max_sf_batch(&qs, r, c, df)?;
            for (&(orig_idx, _), &p) in group.iter().zip(ps.iter()) {
                out[orig_idx] = p;
            }
        }
        Ok(out)
    }
}

pub(in crate::anova) struct ContrastFamilyEval<'a> {
    pub(in crate::anova) levels: &'a [(usize, String)],
    pub(in crate::anova) level_means: &'a [Option<f64>],
    pub(in crate::anova) mult_spec: &'a MultiplicitySpec,
    pub(in crate::anova) confidence: ConfidenceLevel,
    pub(in crate::anova) n_slices: usize,
    pub(in crate::anova) pairs: Vec<(usize, usize, ContrastEstimate)>,
}

pub(in crate::anova) type ContrastFamilyOutcome = (Vec<PairwiseComparisonDetail>, Option<String>);

pub(in crate::anova) fn compare_contrast_family(eval: ContrastFamilyEval<'_>) -> Result<ContrastFamilyOutcome, StatsError> {
    compare_contrast_family_with_memo(eval, &mut CriticalValueMemo::new())
}

/// [`compare_contrast_family`] sharing critical values and Studentized-range quadrature caches
/// with other families at the same confidence level (the slices of one simple-effects family).
pub(in crate::anova) fn compare_contrast_family_with_memo(
    eval: ContrastFamilyEval<'_>,
    crit_memo: &mut CriticalValueMemo,
) -> Result<ContrastFamilyOutcome, StatsError> {
    let k = eval.levels.len();
    let proc_req = MultiplicityProcedure::from(eval.mult_spec.method);
    let threshold = eval.mult_spec.threshold;
    let ci_alpha = eval.confidence.alpha();
    let report_ci = eval.mult_spec.report_confidence_intervals;
    let n_slices = eval.n_slices.max(1);
    if !threshold.is_finite() || threshold <= 0.0 || threshold >= 1.0 {
        return Err(StatsError::InvalidParameter { name: "threshold", value: threshold });
    }
    if eval.pairs.is_empty() {
        return Ok((Vec::new(), None));
    }

    let mut used = vec![false; k];
    for &(i, j, _) in &eval.pairs {
        used[i] = true;
        used[j] = true;
    }
    let k_eff = used.iter().filter(|&&u| u).count().max(2);

    match proc_req {
        MultiplicityProcedure::Dunnett { .. } => compare_contrast_dunnett(&eval, threshold, ci_alpha, report_ci, crit_memo),
        MultiplicityProcedure::TukeyKramer | MultiplicityProcedure::GamesHowell => {
            let n_pairs = eval.pairs.len();
            let mut active_indices = Vec::with_capacity(n_pairs);
            let mut queries = Vec::with_capacity(n_pairs);
            let mut base_stats = Vec::with_capacity(n_pairs);
            for (idx, (_, _, est)) in eval.pairs.iter().enumerate() {
                let se_q = est.se * std::f64::consts::FRAC_1_SQRT_2;
                if se_q > 0.0 {
                    let q = est.diff.abs() / se_q;
                    let rp = student_t_two_sided_p(est.diff / est.se, est.df)?;
                    active_indices.push(idx);
                    queries.push((q, est.df));
                    base_stats.push((q, rp, rp));
                } else {
                    let (st, rp) = zero_se_pair(est.diff, true);
                    base_stats.push((st, rp, rp));
                }
            }
            let batched_p = crit_memo.batch_max_sf(n_slices, k_eff, &queries)?;
            for (&orig_idx, &ap) in active_indices.iter().zip(batched_p.iter()) {
                base_stats[orig_idx].2 = ap;
            }

            let mut out = Vec::with_capacity(n_pairs);
            for (idx, &(i, j, ref est)) in eval.pairs.iter().enumerate() {
                let se_q = est.se * std::f64::consts::FRAC_1_SQRT_2;
                let (q_stat, raw_p, adj_p) = base_stats[idx];
                let ci = if report_ci {
                    let qc = crit_memo.max_isf(ci_alpha, n_slices, k_eff, est.df)?;
                    Some((est.diff - qc * se_q, est.diff + qc * se_q))
                } else {
                    None
                };
                out.push(mark_pair_significance(
                    PairwiseComparisonDetail {
                        group_a: eval.levels[i].0,
                        group_b: eval.levels[j].0,
                        label_a: eval.levels[i].1.clone(),
                        label_b: eval.levels[j].1.clone(),
                        mean_diff: est.diff,
                        se_diff: est.se,
                        df: est.df,
                        statistic: q_stat,
                        raw_p,
                        adjusted_p_or_q: adj_p,
                        is_fdr_q: false,
                        ci,
                        significant: false,
                    },
                    threshold,
                ));
            }
            Ok((out, None))
        }
        MultiplicityProcedure::NewmanKeuls => Ok((compare_contrast_newman_keuls(&eval, threshold, crit_memo, false)?, None)),
        MultiplicityProcedure::Duncan => Ok((compare_contrast_newman_keuls(&eval, threshold, crit_memo, true)?, None)),
        MultiplicityProcedure::Scheffe => {
            let df1 = k.saturating_sub(1).max(1) as f64;
            let slice_ci_alpha = if n_slices > 1 { -((-ci_alpha.clamp_or_lo(1e-12, 0.9999)).ln_1p() / (n_slices as f64)).exp_m1() } else { ci_alpha };
            let mut out = Vec::with_capacity(eval.pairs.len());
            for &(i, j, ref est) in &eval.pairs {
                let (t_stat, raw_p, adj_p) = if est.se > 0.0 {
                    let t = est.diff / est.se;
                    let rp = student_t_two_sided_p(t, est.df)?;
                    let ap_slice = f_sf((t * t) / df1, df1, est.df)?;
                    let ap = if n_slices > 1 {
                        let pc = ap_slice.clamp_or_lo(0.0, 1.0);
                        if pc >= 1.0 { 1.0 } else { (-((n_slices as f64) * (-pc).ln_1p()).exp_m1()).clamp_or_lo(pc, 1.0) }
                    } else {
                        ap_slice
                    };
                    (t, rp, ap)
                } else {
                    let (st, rp) = zero_se_pair(est.diff, false);
                    (st, rp, rp)
                };
                let ci = if report_ci {
                    let s_crit = (df1 * f_isf(slice_ci_alpha.clamp_or_lo(1e-12, 0.9999), df1, est.df)?).max(0.0).sqrt();
                    Some((est.diff - s_crit * est.se, est.diff + s_crit * est.se))
                } else {
                    None
                };
                out.push(mark_pair_significance(
                    PairwiseComparisonDetail {
                        group_a: eval.levels[i].0,
                        group_b: eval.levels[j].0,
                        label_a: eval.levels[i].1.clone(),
                        label_b: eval.levels[j].1.clone(),
                        mean_diff: est.diff,
                        se_diff: est.se,
                        df: est.df,
                        statistic: t_stat,
                        raw_p,
                        adjusted_p_or_q: adj_p,
                        is_fdr_q: false,
                        ci,
                        significant: false,
                    },
                    threshold,
                ));
            }
            Ok((out, None))
        }
        _ => {
            let entries: Vec<NamedSliceContrast<'_>> = eval
                .pairs
                .iter()
                .map(|&(i, j, ref est)| NamedSliceContrast {
                    id_a: eval.levels[i].0,
                    id_b: eval.levels[j].0,
                    label_a: eval.levels[i].1.as_str(),
                    label_b: eval.levels[j].1.as_str(),
                    diff: est.diff,
                    se: est.se,
                    df: est.df,
                })
                .collect();
            let details = compare_independent_contrast_family_with_memo(&entries, proc_req, threshold, ci_alpha, report_ci, crit_memo)?;
            Ok((details, None))
        }
    }
}

pub(in crate::anova) fn factor_loadings_from_cov_vectors(pairs: &[(usize, usize, ContrastEstimate)]) -> Option<Vec<f64>> {
    let m = pairs.len();
    if m <= 1 {
        return Some(vec![std::f64::consts::FRAC_1_SQRT_2; m]);
    }
    if pairs.iter().all(|(_, _, e)| e.se <= 0.0) {
        return Some(vec![std::f64::consts::FRAC_1_SQRT_2; m]);
    }
    if !pairs.iter().all(|(_, _, e)| e.se > 0.0 && e.cov_vectors.is_some()) {
        return None;
    }
    let mut rhos = vec![vec![0.0_f64; m]; m];
    let mut max_abs_rho = 0.0_f64;
    for a in 0..m {
        let (la, _) = pairs[a].2.cov_vectors.as_ref()?;
        for b in (a + 1)..m {
            let (_, cov_lb) = pairs[b].2.cov_vectors.as_ref()?;
            let denom = pairs[a].2.se * pairs[b].2.se;
            if denom <= 0.0 {
                return None;
            }
            let r = dot_slice(la, cov_lb) / denom;
            if !r.is_finite() {
                return None;
            }
            max_abs_rho = max_abs_rho.max(r.abs());
            rhos[a][b] = r;
            rhos[b][a] = r;
        }
    }
    if max_abs_rho <= 1e-12 {
        return Some(vec![0.0; m]);
    }
    if m == 2 {
        let r01 = rhos[0][1];
        if (0.0..0.999_999).contains(&r01) {
            let lam = r01.sqrt();
            return Some(vec![lam, lam]);
        }
        return None;
    }
    let mut log_row_sums = vec![0.0_f64; m];
    for a in 0..m {
        for (b, &r) in rhos[a].iter().enumerate() {
            if a == b {
                continue;
            }
            if !(1e-12..0.999_999).contains(&r) {
                return None;
            }
            log_row_sums[a] += r.ln();
        }
    }
    let sum_s: f64 = log_row_sums.iter().sum();
    let offset = sum_s / (2.0 * ((m - 1) as f64));
    let denom_m = (m - 2) as f64;
    let loadings: Vec<f64> = log_row_sums.iter().map(|&sa| ((sa - offset) / denom_m).exp().clamp_or_lo(0.0, 0.999_999)).collect();
    for a in 0..m {
        for b in (a + 1)..m {
            if (rhos[a][b] - loadings[a] * loadings[b]).abs() > 1e-4 {
                return None;
            }
        }
    }
    Some(loadings)
}

pub(in crate::anova) fn resolve_dunnett_loadings(pairs: &[(usize, usize, ContrastEstimate)]) -> Option<Vec<f64>> {
    if pairs.len() > 1 && pairs.iter().all(|(_, _, e)| e.se > 0.0 && e.cov_vectors.is_some()) {
        return factor_loadings_from_cov_vectors(pairs);
    }
    if let Some(loadings) = factor_loadings_from_cov_vectors(pairs) {
        return Some(loadings);
    }
    let first_vc = pairs.first().and_then(|(_, _, e)| e.ctrl_var_pair.map(|(_, vc)| vc))?;
    if pairs.iter().all(|(_, _, e)| matches!(e.ctrl_var_pair, Some((vt, vc)) if vt + vc > 0.0 && (vc - first_vc).abs() <= 1e-9 * first_vc.max(1.0))) {
        return Some(
            pairs
                .iter()
                .map(|(_, _, e)| match e.ctrl_var_pair {
                    Some((v_tr, v_ctrl)) if v_tr + v_ctrl > 0.0 => (v_ctrl / (v_tr + v_ctrl)).sqrt().clamp_or_lo(0.0, 0.999_999),
                    _ => 0.0,
                })
                .collect(),
        );
    }
    None
}

pub(in crate::anova) fn compare_contrast_dunnett(
    eval: &ContrastFamilyEval<'_>,
    threshold: f64,
    ci_alpha: f64,
    report_ci: bool,
    crit_memo: &mut CriticalValueMemo,
) -> Result<ContrastFamilyOutcome, StatsError> {
    let m = eval.pairs.len();
    let n_slices = eval.n_slices.max(1);
    let Some(loadings) = resolve_dunnett_loadings(&eval.pairs) else {
        let m_tot = (m * n_slices).max(1);
        let mut active_indices = Vec::with_capacity(m);
        let mut queries = Vec::with_capacity(m);
        let mut base_stats = Vec::with_capacity(m);
        for (idx, (_, _, est)) in eval.pairs.iter().enumerate() {
            if est.se > 0.0 {
                let t = est.diff / est.se;
                let rp = student_t_two_sided_p(t, est.df)?;
                active_indices.push(idx);
                queries.push((std::f64::consts::SQRT_2 * t.abs(), est.df));
                base_stats.push((t, rp, rp));
            } else {
                let (st, rp) = zero_se_pair(est.diff, false);
                base_stats.push((st, rp, rp));
            }
        }
        let batched_p = crit_memo.batch_max_sf(m_tot, 2, &queries)?;
        for (&orig_idx, &ap) in active_indices.iter().zip(batched_p.iter()) {
            base_stats[orig_idx].2 = ap;
        }
        let mut out = Vec::with_capacity(m);
        for (idx, &(i, j, ref est)) in eval.pairs.iter().enumerate() {
            let (t_stat, raw_p, adj_p) = base_stats[idx];
            let ci = if report_ci {
                let crit = crit_memo.max_isf(ci_alpha, m_tot, 2, est.df)? * std::f64::consts::FRAC_1_SQRT_2;
                Some((est.diff - crit * est.se, est.diff + crit * est.se))
            } else {
                None
            };
            out.push(mark_pair_significance(
                PairwiseComparisonDetail {
                    group_a: eval.levels[i].0,
                    group_b: eval.levels[j].0,
                    label_a: eval.levels[i].1.clone(),
                    label_b: eval.levels[j].1.clone(),
                    mean_diff: est.diff,
                    se_diff: est.se,
                    df: est.df,
                    statistic: t_stat,
                    raw_p,
                    adjusted_p_or_q: adj_p,
                    is_fdr_q: false,
                    ci,
                    significant: false,
                },
                threshold,
            ));
        }
        let note = String::from(
            "Contrast correlation structure is non-estimable in single-factor Dunnett form; conservative Studentized Maximum Modulus adjustment applied.",
        );
        return Ok((out, Some(note)));
    };

    let df_joint = eval.pairs.iter().map(|(_, _, e)| e.df).fold(f64::INFINITY, f64::min).max(1.0);
    let slice_ci_alpha = if n_slices > 1 { -((-ci_alpha.clamp_or_lo(1e-12, 0.9999)).ln_1p() / (n_slices as f64)).exp_m1() } else { ci_alpha };
    let d_crit = if report_ci {
        Some(if m == 1 {
            student_t_two_sided_isf(slice_ci_alpha.clamp_or_lo(1e-12, 0.9999), df_joint)?
        } else {
            dunnett_two_sided_crit_loadings(slice_ci_alpha.clamp_or_lo(1e-12, 0.9999), df_joint, &loadings)?
        })
    } else {
        None
    };

    let mut out = Vec::with_capacity(m);
    for &(i, j, ref est) in &eval.pairs {
        let (t_stat, raw_p, adj_p) = if est.se > 0.0 {
            let t = est.diff / est.se;
            let rp = student_t_two_sided_p(t, est.df)?;
            let ap_slice = if m == 1 { rp } else { dunnett_two_sided_p_loadings(t.abs(), df_joint, &loadings)? };
            let ap = if n_slices > 1 {
                let pc = ap_slice.clamp_or_lo(0.0, 1.0);
                if pc >= 1.0 { 1.0 } else { (-((n_slices as f64) * (-pc).ln_1p()).exp_m1()).clamp_or_lo(pc, 1.0) }
            } else {
                ap_slice
            };
            (t, rp, ap)
        } else {
            let (st, rp) = zero_se_pair(est.diff, false);
            (st, rp, rp)
        };
        let ci = d_crit.map(|dc| (est.diff - dc * est.se, est.diff + dc * est.se));
        out.push(mark_pair_significance(
            PairwiseComparisonDetail {
                group_a: eval.levels[i].0,
                group_b: eval.levels[j].0,
                label_a: eval.levels[i].1.clone(),
                label_b: eval.levels[j].1.clone(),
                mean_diff: est.diff,
                se_diff: est.se,
                df: est.df,
                statistic: t_stat,
                raw_p,
                adjusted_p_or_q: adj_p,
                is_fdr_q: false,
                ci,
                significant: false,
            },
            threshold,
        ));
    }
    Ok((out, None))
}

pub(in crate::anova) fn resolve_level_order_for_nk(k: usize, eval: &ContrastFamilyEval<'_>) -> Vec<usize> {
    let mut means = vec![None; k];
    for (idx, m) in means.iter_mut().enumerate() {
        *m = eval.level_means.get(idx).copied().flatten();
    }
    let mut part: Vec<usize> = Vec::new();
    for i in 0..k {
        if eval.pairs.iter().any(|&(a, b, _)| a == i || b == i) {
            part.push(i);
        }
    }
    let propagate = |means: &mut [Option<f64>]| {
        for _ in 0..part.len() {
            let mut changed = false;
            for &(a, b, ref est) in &eval.pairs {
                if let (Some(ma), None) = (means[a], means[b]) {
                    means[b] = Some(ma - est.diff);
                    changed = true;
                } else if let (None, Some(mb)) = (means[a], means[b]) {
                    means[a] = Some(mb + est.diff);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
    };
    propagate(&mut means);
    while let Some(&seed) = part.iter().find(|&&idx| means[idx].is_none()) {
        means[seed] = Some(0.0);
        propagate(&mut means);
    }
    part.sort_by(|&a, &b| means[a].unwrap_or(0.0).total_cmp(&means[b].unwrap_or(0.0)));
    part
}

pub(in crate::anova) fn compare_contrast_newman_keuls(
    eval: &ContrastFamilyEval<'_>,
    threshold: f64,
    crit_memo: &mut CriticalValueMemo,
    use_duncan: bool,
) -> Result<Vec<PairwiseComparisonDetail>, StatsError> {
    let k_total = eval.levels.len();
    let n_slices = eval.n_slices.max(1);
    let sorted_idx = resolve_level_order_for_nk(k_total, eval);
    let k = sorted_idx.len();
    if k < 2 {
        return Ok(Vec::new());
    }
    let mut pair_map: BTreeMap<(usize, usize), &ContrastEstimate> = BTreeMap::new();
    for &(i, j, ref est) in &eval.pairs {
        pair_map.insert((i.min(j), i.max(j)), est);
    }

    let mut p_mat = vec![vec![1.0_f64; k]; k];
    for span in (2..=k).rev() {
        let count = k - span + 1;
        let mut row_raw_p = vec![0.0_f64; count];
        let mut active_lo = Vec::with_capacity(count);
        let mut queries = Vec::with_capacity(count);
        for lo in 0..count {
            let hi = lo + span - 1;
            let u = sorted_idx[lo];
            let v = sorted_idx[hi];
            if let Some(&est) = pair_map.get(&(u.min(v), u.max(v))) {
                let se_q = est.se * std::f64::consts::FRAC_1_SQRT_2;
                if se_q > 0.0 {
                    active_lo.push(lo);
                    queries.push((est.diff.abs() / se_q, est.df));
                } else {
                    row_raw_p[lo] = zero_se_pair(est.diff, true).1;
                }
            }
        }
        let batched_p = crit_memo.batch_max_sf(n_slices, span, &queries)?;
        for (&lo, &p_val) in active_lo.iter().zip(batched_p.iter()) {
            row_raw_p[lo] = if use_duncan { crate::multiplicity::duncan_range_adjusted_p(p_val, span) } else { p_val };
        }
        for lo in 0..count {
            let hi = lo + span - 1;
            let mut adj = row_raw_p[lo];
            if lo > 0 {
                adj = adj.max(p_mat[lo - 1][hi]);
            }
            if hi + 1 < k {
                adj = adj.max(p_mat[lo][hi + 1]);
            }
            p_mat[lo][hi] = adj.clamp_or_lo(0.0, 1.0);
        }
    }

    let mut pos_of = vec![0_usize; k_total];
    for (pos, &orig) in sorted_idx.iter().enumerate() {
        pos_of[orig] = pos;
    }

    let mut out = Vec::with_capacity(eval.pairs.len());
    for &(i, j, ref est) in &eval.pairs {
        let se_q = est.se * std::f64::consts::FRAC_1_SQRT_2;
        let (q_stat, raw_p) =
            if se_q > 0.0 { (est.diff.abs() / se_q, student_t_two_sided_p(est.diff / est.se, est.df)?) } else { zero_se_pair(est.diff, true) };
        let (p_lo, p_hi) = (pos_of[i].min(pos_of[j]), pos_of[i].max(pos_of[j]));
        let adj_p = p_mat[p_lo][p_hi];
        out.push(mark_pair_significance(
            PairwiseComparisonDetail {
                group_a: eval.levels[i].0,
                group_b: eval.levels[j].0,
                label_a: eval.levels[i].1.clone(),
                label_b: eval.levels[j].1.clone(),
                mean_diff: est.diff,
                se_diff: est.se,
                df: est.df,
                statistic: q_stat,
                raw_p,
                adjusted_p_or_q: adj_p,
                is_fdr_q: false,
                ci: None,
                significant: false,
            },
            threshold,
        ));
    }
    Ok(out)
}

pub(in crate::anova) struct SimpleEffectsSpec<'a> {
    pub(in crate::anova) cond_factor: usize,
    pub(in crate::anova) target_factor: usize,
    pub(in crate::anova) mult_spec: &'a MultiplicitySpec,
    pub(in crate::anova) tab_id: &'a str,
    pub(in crate::anova) title: &'a str,
    pub(in crate::anova) p_fmt: PValueFormat,
    pub(in crate::anova) confidence: ConfidenceLevel,
}

/// Resolved single-factor target for either a control-versus-all or selected-pairs factorial family.
pub(in crate::anova) enum FactorialFamilyTarget {
    Control { factor: usize, control: usize },
    SelectedPairs { factor: usize, pairs: Vec<(usize, usize)> },
}

impl FactorialFamilyTarget {
    const fn factor(&self) -> usize {
        match self {
            Self::Control { factor, .. } | Self::SelectedPairs { factor, .. } => *factor,
        }
    }

    fn pair_indices(&self, k_var: usize) -> Vec<(usize, usize)> {
        match self {
            Self::Control { control, .. } => (0..k_var).filter(|&tr| tr != *control).map(|tr| (tr, *control)).collect(),
            Self::SelectedPairs { pairs, .. } => pairs.clone(),
        }
    }
}

pub(in crate::anova) fn validate_dunnett_ctrl(mult_spec: &MultiplicitySpec, n_levels: usize) -> Result<(), StatsError> {
    match crate::multiplicity::validate_multiplicity_family_spec(mult_spec)? {
        crate::multiplicity::MultiplicityFamilySelection::AllPairs => {}
        crate::multiplicity::MultiplicityFamilySelection::ControlVsAll(control_column) => {
            if control_column >= n_levels {
                return Err(StatsError::InvalidParameter { name: "control_column", value: control_column as f64 });
            }
        }
        crate::multiplicity::MultiplicityFamilySelection::SelectedPairs(pairs) => {
            for &(a, b) in pairs {
                if a >= n_levels {
                    return Err(StatsError::InvalidParameter { name: "selected_pairs", value: a as f64 });
                }
                if b >= n_levels {
                    return Err(StatsError::InvalidParameter { name: "selected_pairs", value: b as f64 });
                }
            }
        }
    }
    Ok(())
}

/// Resolve the single factorial factor targeted by a control-versus-all or selected-pairs post-hoc
/// comparison.
///
/// When `control_factor` is `Some(f)`, validates that factor `f` exists, has at least 2 levels,
/// and contains `control_column` or every pair member in `selected_pairs`. Otherwise selects the
/// first factor with at least 2 levels whose level count contains the requested indices.
pub(in crate::anova) fn resolve_factorial_family_target(
    obs: &FactorialObservations,
    mult_spec: &MultiplicitySpec,
    control_factor: Option<usize>,
) -> Result<Option<FactorialFamilyTarget>, StatsError> {
    match crate::multiplicity::validate_multiplicity_family_spec(mult_spec)? {
        crate::multiplicity::MultiplicityFamilySelection::AllPairs => Ok(None),
        crate::multiplicity::MultiplicityFamilySelection::ControlVsAll(control_column) => {
            let target_f = match control_factor {
                Some(f) => {
                    let Some(levels) = obs.factor_levels.get(f) else {
                        return Err(StatsError::InvalidParameter { name: "control_factor", value: f as f64 });
                    };
                    if levels.len() < 2 {
                        return Err(StatsError::InvalidParameter { name: "control_factor", value: f as f64 });
                    }
                    if control_column >= levels.len() {
                        return Err(StatsError::InvalidParameter { name: "control_column", value: control_column as f64 });
                    }
                    f
                }
                None => resolve_factorial_dunnett_target(obs, control_column)?,
            };
            Ok(Some(FactorialFamilyTarget::Control { factor: target_f, control: control_column }))
        }
        crate::multiplicity::MultiplicityFamilySelection::SelectedPairs(pairs) => {
            let max_idx = pairs.iter().map(|&(a, b)| a.max(b)).max().unwrap_or(0);
            let target_f = match control_factor {
                Some(f) => {
                    let Some(levels) = obs.factor_levels.get(f) else {
                        return Err(StatsError::InvalidParameter { name: "control_factor", value: f as f64 });
                    };
                    if levels.len() < 2 {
                        return Err(StatsError::InvalidParameter { name: "control_factor", value: f as f64 });
                    }
                    if max_idx >= levels.len() {
                        return Err(StatsError::InvalidParameter { name: "selected_pairs", value: max_idx as f64 });
                    }
                    f
                }
                None => obs
                    .factor_levels
                    .iter()
                    .enumerate()
                    .find_map(|(f_idx, levels)| (levels.len() >= 2 && max_idx < levels.len()).then_some(f_idx))
                    .ok_or(StatsError::InvalidParameter { name: "selected_pairs", value: max_idx as f64 })?,
            };
            Ok(Some(FactorialFamilyTarget::SelectedPairs { factor: target_f, pairs: pairs.to_vec() }))
        }
    }
}

/// Resolve the single factorial factor targeted by `MultiplicityMethod::Dunnett { control_column }`.
///
/// Prefers primary factor `0` when `control_column` is in bounds there, otherwise falls back to the
/// first factor with at least 2 levels where `control_column < levels.len()`, returning
/// `StatsError::InvalidParameter` when `control_column` is out of bounds for every factor.
pub(in crate::anova) fn resolve_factorial_dunnett_target(obs: &FactorialObservations, control_column: usize) -> Result<usize, StatsError> {
    for (f_idx, levels) in obs.factor_levels.iter().enumerate() {
        if levels.len() >= 2 && control_column < levels.len() {
            return Ok(f_idx);
        }
    }
    Err(StatsError::InvalidParameter { name: "control_column", value: control_column as f64 })
}

pub(in crate::anova) fn is_unequal_variance_method(method: MultiplicityMethod) -> bool {
    matches!(method, MultiplicityMethod::GamesHowell | MultiplicityMethod::TamhaneT2 | MultiplicityMethod::DunnettT3)
}

pub(in crate::anova) fn is_contrast_count_multiplicity_method(method: MultiplicityMethod) -> bool {
    matches!(
        method,
        MultiplicityMethod::None
            | MultiplicityMethod::FisherLsd
            | MultiplicityMethod::Bonferroni
            | MultiplicityMethod::Sidak
            | MultiplicityMethod::HolmSidak
            | MultiplicityMethod::HolmBonferroni
            | MultiplicityMethod::TamhaneT2
            | MultiplicityMethod::DunnettT3
            | MultiplicityMethod::BenjaminiHochbergFdr
            | MultiplicityMethod::BenjaminiYekutieliFdr
            | MultiplicityMethod::TwoStageBkyFdr
    )
}

pub(in crate::anova) fn collect_factor_pairs<F>(
    n_levels: usize,
    mult_spec: &MultiplicitySpec,
    mut eval_pair: F,
) -> Result<Vec<(usize, usize, ContrastEstimate)>, StatsError>
where
    F: FnMut(usize, usize) -> Result<Option<ContrastEstimate>, StatsError>,
{
    let mut pairs = Vec::new();
    match crate::multiplicity::validate_multiplicity_family_spec(mult_spec)? {
        crate::multiplicity::MultiplicityFamilySelection::SelectedPairs(chosen) => {
            for &(i, j) in chosen {
                if i >= n_levels {
                    return Err(StatsError::InvalidParameter { name: "selected_pairs", value: i as f64 });
                }
                if j >= n_levels {
                    return Err(StatsError::InvalidParameter { name: "selected_pairs", value: j as f64 });
                }
                if let Some(est) = eval_pair(i, j)? {
                    pairs.push((i, j, est));
                }
            }
        }
        crate::multiplicity::MultiplicityFamilySelection::ControlVsAll(control_column) => {
            for tr in 0..n_levels {
                if tr == control_column {
                    continue;
                }
                if let Some(est) = eval_pair(tr, control_column)? {
                    pairs.push((tr, control_column, est));
                }
            }
        }
        crate::multiplicity::MultiplicityFamilySelection::AllPairs => {
            for i in 0..n_levels {
                for j in (i + 1)..n_levels {
                    if let Some(est) = eval_pair(i, j)? {
                        pairs.push((i, j, est));
                    }
                }
            }
        }
    }
    Ok(pairs)
}

pub(in crate::anova) fn run_simple_effects_for_pair(
    out: &mut ResultSheet,
    obs: &FactorialObservations,
    post_hoc: &FactorialPostHocContext,
    cfg: &SimpleEffectsSpec<'_>,
    next_group_id: &mut usize,
    crit_memo: &mut CriticalValueMemo,
) -> Result<(), StatsError> {
    let cond_levels = &obs.factor_levels[cfg.cond_factor];
    let target_levels = &obs.factor_levels[cfg.target_factor];
    let k_t = target_levels.len();
    if k_t < 2 {
        return Ok(());
    }
    validate_dunnett_ctrl(cfg.mult_spec, k_t)?;
    let unequal = is_unequal_variance_method(cfg.mult_spec.method);
    let ci_alpha = cfg.confidence.alpha();

    if k_t == 2 {
        let (idx_a, idx_b) = if let Some(pairs) = cfg.mult_spec.selected_pairs.as_deref()
            && let Some(&(a, b)) = pairs.first()
        {
            (a, b)
        } else {
            match cfg.mult_spec.effective_control_column() {
                Some(0) => (1, 0),
                _ => (0, 1),
            }
        };
        struct TwoLvlItem {
            id_a: usize,
            id_b: usize,
            lbl_a: String,
            lbl_b: String,
            est: ContrastEstimate,
        }
        let mut items = Vec::with_capacity(cond_levels.len());
        for (c_idx, cond_label) in cond_levels.iter().enumerate() {
            if let Some(est) = post_hoc.eval_simple_pair(cfg.cond_factor, c_idx, cfg.target_factor, idx_a, idx_b, unequal)? {
                let id_a = *next_group_id;
                let id_b = *next_group_id + 1;
                *next_group_id += 2;
                items.push(TwoLvlItem {
                    id_a,
                    id_b,
                    lbl_a: format!("{cond_label} | {}", target_levels[idx_a]),
                    lbl_b: format!("{cond_label} | {}", target_levels[idx_b]),
                    est,
                });
            }
        }
        let slice_refs: Vec<NamedSliceContrast<'_>> = items
            .iter()
            .map(|it| NamedSliceContrast {
                id_a: it.id_a,
                id_b: it.id_b,
                label_a: it.lbl_a.as_str(),
                label_b: it.lbl_b.as_str(),
                diff: it.est.diff,
                se: it.est.se,
                df: it.est.df,
            })
            .collect();
        let eff_proc = match MultiplicityProcedure::from(cfg.mult_spec.method) {
            MultiplicityProcedure::Scheffe => MultiplicityProcedure::Sidak,
            other => other,
        };
        let combined = compare_independent_contrast_family_with_memo(
            &slice_refs,
            eff_proc,
            cfg.mult_spec.threshold,
            ci_alpha,
            cfg.mult_spec.report_confidence_intervals,
            crit_memo,
        )?;
        let note = if combined.len() >= 2 && !matches!(cfg.mult_spec.method, MultiplicityMethod::None | MultiplicityMethod::FisherLsd) {
            Some(format!("Multiplicity adjusted across all {} simple-effect comparisons.", combined.len()))
        } else {
            None
        };
        push_pairwise_outputs_with_footnote(out, &combined, cfg.tab_id, cfg.title, cfg.p_fmt, cfg.confidence, note);
        return Ok(());
    }

    let mut slice_groups = Vec::with_capacity(cond_levels.len());
    for (c_idx, cond_label) in cond_levels.iter().enumerate() {
        let base_id = *next_group_id;
        *next_group_id += k_t;
        let slice_levels: Vec<(usize, String)> =
            target_levels.iter().enumerate().map(|(i, l)| (base_id + i, format!("{cond_label} | {l}"))).collect();
        let pairs =
            collect_factor_pairs(k_t, cfg.mult_spec, |i, j| post_hoc.eval_simple_pair(cfg.cond_factor, c_idx, cfg.target_factor, i, j, unequal))?;
        if !pairs.is_empty() {
            slice_groups.push((slice_levels, pairs));
        }
    }
    if slice_groups.is_empty() {
        return Ok(());
    }

    let n_slices = slice_groups.len();
    let mut dunnett_fallback_note: Option<String> = None;
    let combined = if is_contrast_count_multiplicity_method(cfg.mult_spec.method) {
        let mut flat_refs = Vec::new();
        for (slice_levels, pairs) in &slice_groups {
            for &(i, j, ref est) in pairs {
                flat_refs.push(NamedSliceContrast {
                    id_a: slice_levels[i].0,
                    id_b: slice_levels[j].0,
                    label_a: slice_levels[i].1.as_str(),
                    label_b: slice_levels[j].1.as_str(),
                    diff: est.diff,
                    se: est.se,
                    df: est.df,
                });
            }
        }
        compare_independent_contrast_family_with_memo(
            &flat_refs,
            cfg.mult_spec.method.into(),
            cfg.mult_spec.threshold,
            ci_alpha,
            cfg.mult_spec.report_confidence_intervals,
            crit_memo,
        )?
    } else {
        let level_means: Vec<Option<f64>> = vec![None; k_t];
        let mut all_details = Vec::new();
        for (slice_levels, pairs) in slice_groups {
            let (details, note_opt) = compare_contrast_family_with_memo(
                ContrastFamilyEval {
                    levels: &slice_levels,
                    level_means: &level_means,
                    mult_spec: cfg.mult_spec,
                    confidence: cfg.confidence,
                    n_slices,
                    pairs,
                },
                crit_memo,
            )?;
            if dunnett_fallback_note.is_none() {
                dunnett_fallback_note = note_opt;
            }
            all_details.extend(details);
        }
        all_details
    };

    let mut notes = Vec::new();
    if combined.len() >= 2 && !matches!(cfg.mult_spec.method, MultiplicityMethod::None | MultiplicityMethod::FisherLsd) {
        notes.push(format!("Multiplicity adjusted across all {} simple-effect comparisons.", combined.len()));
    }
    if let Some(dn) = dunnett_fallback_note {
        notes.push(dn);
    }
    let merged_note = if notes.is_empty() { None } else { Some(notes.join(" ")) };
    push_pairwise_outputs_with_footnote(out, &combined, cfg.tab_id, cfg.title, cfg.p_fmt, cfg.confidence, merged_note);
    Ok(())
}

fn format_cell_label(obs: &FactorialObservations, cell: &[usize]) -> String {
    cell.iter()
        .enumerate()
        .map(|(f_idx, &lvl)| obs.factor_levels.get(f_idx).and_then(|v| v.get(lvl)).map_or("?", String::as_str))
        .collect::<Vec<_>>()
        .join(":")
}

fn flatten_cell_index(radices: &[usize], cell: &[usize]) -> usize {
    let mut idx = 0_usize;
    for (&r, &c) in radices.iter().zip(cell.iter()) {
        idx = idx * r + c;
    }
    idx
}

fn unflatten_cell_index(radices: &[usize], mut flat: usize) -> Option<Vec<usize>> {
    let total: usize = radices.iter().try_fold(1_usize, |acc, &r| acc.checked_mul(r))?;
    if flat >= total {
        return None;
    }
    let mut out = vec![0_usize; radices.len()];
    for pos in (0..radices.len()).rev() {
        let r = radices[pos];
        out[pos] = flat % r;
        flat /= r;
    }
    Some(out)
}

fn apply_swap_direction(details: &mut [PairwiseComparisonDetail], proc_eff: MultiplicityProcedure) {
    let is_unsigned_q = matches!(
        proc_eff,
        MultiplicityProcedure::TukeyKramer | MultiplicityProcedure::NewmanKeuls | MultiplicityProcedure::Duncan | MultiplicityProcedure::GamesHowell
    );
    for d in details {
        std::mem::swap(&mut d.group_a, &mut d.group_b);
        std::mem::swap(&mut d.label_a, &mut d.label_b);
        d.mean_diff = -d.mean_diff;
        if !is_unsigned_q {
            d.statistic = -d.statistic;
        }
        if let Some((lo, hi)) = d.ci {
            d.ci = Some((-hi, -lo));
        }
    }
}

struct CellPairFamilyOptions<'a> {
    mult_spec: &'a MultiplicitySpec,
    confidence: ConfidenceLevel,
    swap_direction: bool,
    tukey_family_hint: Option<(usize, usize)>,
}

fn evaluate_cell_pair_family(
    obs: &FactorialObservations,
    post_hoc: &FactorialPostHocContext,
    cell_pairs: &[(Vec<usize>, Vec<usize>)],
    opts: &CellPairFamilyOptions<'_>,
    crit_memo: &mut CriticalValueMemo,
) -> Result<Vec<PairwiseComparisonDetail>, StatsError> {
    if cell_pairs.is_empty() {
        return Ok(Vec::new());
    }
    let mult_spec = opts.mult_spec;
    let unequal = is_unequal_variance_method(mult_spec.method);
    let radices: Vec<usize> = obs.factor_levels.iter().map(Vec::len).collect();
    let ci_alpha = opts.confidence.alpha();

    let mut labels_owned: Vec<(usize, usize, String, String, ContrastEstimate)> = Vec::with_capacity(cell_pairs.len());
    for (ca, cb) in cell_pairs {
        let Some(est) = post_hoc.eval_cell_pair(ca, cb, unequal)? else {
            continue;
        };
        labels_owned.push((
            flatten_cell_index(&radices, ca),
            flatten_cell_index(&radices, cb),
            format_cell_label(obs, ca),
            format_cell_label(obs, cb),
            est,
        ));
    }
    if labels_owned.is_empty() {
        return Ok(Vec::new());
    }

    let mut details = if matches!(mult_spec.method, MultiplicityMethod::TukeyHsd | MultiplicityMethod::GamesHowell) {
        let (n_slices, k_means) = opts.tukey_family_hint.unwrap_or_else(|| {
            let mut uniq = BTreeSet::new();
            for &(ia, ib, _, _, _) in &labels_owned {
                uniq.insert(ia);
                uniq.insert(ib);
            }
            (1, uniq.len().max(2))
        });
        let n_pairs = labels_owned.len();
        let mut active_indices = Vec::with_capacity(n_pairs);
        let mut queries = Vec::with_capacity(n_pairs);
        let mut base_stats = Vec::with_capacity(n_pairs);
        for (idx, (_, _, _, _, est)) in labels_owned.iter().enumerate() {
            if est.se > 0.0 {
                let t_abs = (est.diff / est.se).abs();
                let q = std::f64::consts::SQRT_2 * t_abs;
                let rp = student_t_two_sided_p(t_abs, est.df)?;
                active_indices.push(idx);
                queries.push((q, est.df));
                base_stats.push((q, rp, rp));
            } else {
                let (st, p) = zero_se_pair(est.diff, true);
                base_stats.push((st, p, p));
            }
        }
        let batched_p = crit_memo.batch_max_sf(n_slices, k_means, &queries)?;
        for (&orig_idx, &ap) in active_indices.iter().zip(batched_p.iter()) {
            base_stats[orig_idx].2 = ap;
        }
        let mut out_det = Vec::with_capacity(n_pairs);
        for (idx, (id_a, id_b, label_a, label_b, est)) in labels_owned.into_iter().enumerate() {
            let (q_stat, raw_p, adj_p) = base_stats[idx];
            let ci = if mult_spec.report_confidence_intervals {
                let q_crit = crit_memo.max_isf(ci_alpha, n_slices, k_means, est.df)?;
                let half = (q_crit / std::f64::consts::SQRT_2) * est.se;
                Some((est.diff - half, est.diff + half))
            } else {
                None
            };
            out_det.push(mark_pair_significance(
                PairwiseComparisonDetail {
                    group_a: id_a,
                    group_b: id_b,
                    label_a,
                    label_b,
                    mean_diff: est.diff,
                    se_diff: est.se,
                    statistic: q_stat,
                    df: est.df,
                    raw_p,
                    adjusted_p_or_q: adj_p,
                    is_fdr_q: false,
                    ci,
                    significant: false,
                },
                mult_spec.threshold,
            ));
        }
        out_det
    } else if mult_spec.method == MultiplicityMethod::Scheffe {
        let (n_slices, k_means) = opts.tukey_family_hint.unwrap_or_else(|| {
            let total_cells: usize = obs.factor_levels.iter().map(Vec::len).product();
            (1, total_cells.max(2))
        });
        let n_slices = n_slices.max(1);
        let df1 = k_means.saturating_sub(1).max(1) as f64;
        let slice_ci_alpha = if n_slices > 1 { -((-ci_alpha.clamp_or_lo(1e-12, 0.9999)).ln_1p() / (n_slices as f64)).exp_m1() } else { ci_alpha };
        let mut out_det = Vec::with_capacity(labels_owned.len());
        for (id_a, id_b, label_a, label_b, est) in labels_owned {
            let (t_stat, raw_p, adj_p) = if est.se > 0.0 {
                let t = est.diff / est.se;
                let rp = student_t_two_sided_p(t, est.df)?;
                let ap_slice = f_sf((t * t) / df1, df1, est.df)?;
                let ap = if n_slices > 1 {
                    let pc = ap_slice.clamp_or_lo(0.0, 1.0);
                    if pc >= 1.0 { 1.0 } else { (-((n_slices as f64) * (-pc).ln_1p()).exp_m1()).clamp_or_lo(pc, 1.0) }
                } else {
                    ap_slice
                };
                (t, rp, ap)
            } else {
                let (st, p) = zero_se_pair(est.diff, false);
                (st, p, p)
            };
            let ci = if mult_spec.report_confidence_intervals {
                let s_crit = (df1 * f_isf(slice_ci_alpha.clamp_or_lo(1e-12, 0.9999), df1, est.df)?).max(0.0).sqrt();
                Some((est.diff - s_crit * est.se, est.diff + s_crit * est.se))
            } else {
                None
            };
            out_det.push(mark_pair_significance(
                PairwiseComparisonDetail {
                    group_a: id_a,
                    group_b: id_b,
                    label_a,
                    label_b,
                    mean_diff: est.diff,
                    se_diff: est.se,
                    statistic: t_stat,
                    df: est.df,
                    raw_p,
                    adjusted_p_or_q: adj_p,
                    is_fdr_q: false,
                    ci,
                    significant: false,
                },
                mult_spec.threshold,
            ));
        }
        out_det
    } else {
        let proc_req = MultiplicityProcedure::from(mult_spec.method);
        if matches!(proc_req, MultiplicityProcedure::Dunnett { .. } | MultiplicityProcedure::NewmanKeuls | MultiplicityProcedure::Duncan) {
            return Err(StatsError::IncompatibleAnalysisSpec {
                expected: "a multiplicity procedure supported for arbitrary cell-pair subsets (None, TukeyHsd, GamesHowell, Scheffe, Bonferroni, Sidak, HolmBonferroni, HolmSidak, TamhaneT2, DunnettT3, FisherLsd, or FDR); use Standard, PerSliceFamilies, TwoFactorFamilies, or SingleGrandFamily for Duncan/NewmanKeuls",
            });
        }
        let entries: Vec<NamedSliceContrast<'_>> = labels_owned
            .iter()
            .map(|(ia, ib, la, lb, est)| NamedSliceContrast {
                id_a: *ia,
                id_b: *ib,
                label_a: la.as_str(),
                label_b: lb.as_str(),
                diff: est.diff,
                se: est.se,
                df: est.df,
            })
            .collect();
        compare_independent_contrast_family_with_memo(
            &entries,
            proc_req,
            mult_spec.threshold,
            ci_alpha,
            mult_spec.report_confidence_intervals,
            crit_memo,
        )?
    };
    if opts.swap_direction {
        apply_swap_direction(&mut details, MultiplicityProcedure::from(mult_spec.method));
    }
    Ok(details)
}

type CellCoordPair = (Vec<usize>, Vec<usize>);

fn collect_one_factor_diff_pairs_by_factor(obs: &FactorialObservations, varying_factor: usize) -> Result<Vec<CellCoordPair>, StatsError> {
    let n_factors = obs.factor_levels.len();
    let other_factors: Vec<usize> = (0..n_factors).filter(|&f| f != varying_factor).collect();
    let other_radices: Vec<usize> = other_factors.iter().map(|&f| obs.factor_levels[f].len()).collect();
    let other_tuples = enumerate_cartesian(&other_radices)?;
    let k_var = obs.factor_levels[varying_factor].len();
    let mut pairs = Vec::new();
    for tup in &other_tuples {
        for a in 0..k_var {
            for b in (a + 1)..k_var {
                let mut ca = vec![0_usize; n_factors];
                let mut cb = vec![0_usize; n_factors];
                for (&f, &v) in other_factors.iter().zip(tup.iter()) {
                    ca[f] = v;
                    cb[f] = v;
                }
                ca[varying_factor] = a;
                cb[varying_factor] = b;
                pairs.push((ca, cb));
            }
        }
    }
    Ok(pairs)
}

fn swap_standard_multiplicity_outputs(out: &mut ResultSheet, start_tabs: usize, start_pairs: usize, method: MultiplicityMethod) {
    let is_unsigned_q = matches!(
        method,
        MultiplicityMethod::TukeyHsd | MultiplicityMethod::NewmanKeuls | MultiplicityMethod::Duncan | MultiplicityMethod::GamesHowell
    );
    for rec in &mut out.pairwise_comparisons[start_pairs..] {
        std::mem::swap(&mut rec.group_a, &mut rec.group_b);
        std::mem::swap(&mut rec.label_a, &mut rec.label_b);
        if let Some(d) = rec.estimate_diff {
            rec.estimate_diff = Some(-d);
        }
    }
    for tab in &mut out.tabs[start_tabs..] {
        if tab.kind != curvebook_doc::ResultTabKind::MultipleComparisons {
            continue;
        }
        for lbl in &mut tab.row_labels {
            if let Some((a, b)) = lbl.split_once(" vs. ") {
                *lbl = format!("{b} vs. {a}");
            }
        }
        for row in &mut tab.rows {
            if let Some(curvebook_doc::ResultCell::Number { value, .. }) = row.first_mut() {
                *value = -*value;
            }
            if !is_unsigned_q && let Some(curvebook_doc::ResultCell::Number { value, .. }) = row.get_mut(2) {
                *value = -*value;
            }
            if let Some(curvebook_doc::ResultCell::ConfidenceInterval { lower, upper }) = row.get_mut(6) {
                let new_lo = match *upper {
                    curvebook_doc::CiBound::Finite(u) => curvebook_doc::CiBound::Finite(-u),
                    curvebook_doc::CiBound::Open => curvebook_doc::CiBound::Open,
                    curvebook_doc::CiBound::Unavailable => curvebook_doc::CiBound::Unavailable,
                };
                let new_hi = match *lower {
                    curvebook_doc::CiBound::Finite(l) => curvebook_doc::CiBound::Finite(-l),
                    curvebook_doc::CiBound::Open => curvebook_doc::CiBound::Open,
                    curvebook_doc::CiBound::Unavailable => curvebook_doc::CiBound::Unavailable,
                };
                *lower = new_lo;
                *upper = new_hi;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn evaluate_target_factor_slices(
    obs: &FactorialObservations,
    post_hoc: &FactorialPostHocContext,
    target_f: usize,
    target_pairs: &[(usize, usize)],
    mult_spec: &MultiplicitySpec,
    confidence: ConfidenceLevel,
    swap_direction: bool,
    per_slice: bool,
) -> Result<(Vec<PairwiseComparisonDetail>, usize, Option<String>), StatsError> {
    let n_factors = obs.factor_levels.len();
    let k_var = obs.factor_levels[target_f].len();
    if k_var < 2 || target_pairs.is_empty() {
        return Ok((Vec::new(), 0, None));
    }
    let unequal = is_unequal_variance_method(mult_spec.method);
    let radices: Vec<usize> = obs.factor_levels.iter().map(Vec::len).collect();
    let other_factors: Vec<usize> = (0..n_factors).filter(|&f| f != target_f).collect();
    let other_radices: Vec<usize> = other_factors.iter().map(|&f| obs.factor_levels[f].len()).collect();
    let other_tuples = enumerate_cartesian(&other_radices)?;

    let mut slice_groups = Vec::with_capacity(other_tuples.len());
    for tup in &other_tuples {
        let slice_levels: Vec<(usize, String)> = (0..k_var)
            .map(|lvl| {
                let mut cell = vec![0_usize; n_factors];
                for (&f, &v) in other_factors.iter().zip(tup.iter()) {
                    cell[f] = v;
                }
                cell[target_f] = lvl;
                (flatten_cell_index(&radices, &cell), format_cell_label(obs, &cell))
            })
            .collect();
        let mut pairs = Vec::with_capacity(target_pairs.len());
        for &(i, j) in target_pairs {
            let est_opt = if other_factors.len() == 1 {
                post_hoc.eval_simple_pair(other_factors[0], tup[0], target_f, i, j, unequal)?
            } else {
                let mut ca = vec![0_usize; n_factors];
                let mut cb = vec![0_usize; n_factors];
                for (&f, &v) in other_factors.iter().zip(tup.iter()) {
                    ca[f] = v;
                    cb[f] = v;
                }
                ca[target_f] = i;
                cb[target_f] = j;
                post_hoc.eval_cell_pair(&ca, &cb, unequal)?
            };
            if let Some(est) = est_opt {
                pairs.push((i, j, est));
            }
        }
        if !pairs.is_empty() {
            slice_groups.push((slice_levels, pairs));
        }
    }
    if slice_groups.is_empty() {
        return Ok((Vec::new(), 0, None));
    }
    let n_slices = slice_groups.len();
    let mut extra_note: Option<String> = None;
    let mut details = if !per_slice && is_contrast_count_multiplicity_method(mult_spec.method) {
        let mut flat_refs = Vec::new();
        for (slice_levels, pairs) in &slice_groups {
            for &(i, j, ref est) in pairs {
                flat_refs.push(NamedSliceContrast {
                    id_a: slice_levels[i].0,
                    id_b: slice_levels[j].0,
                    label_a: slice_levels[i].1.as_str(),
                    label_b: slice_levels[j].1.as_str(),
                    diff: est.diff,
                    se: est.se,
                    df: est.df,
                });
            }
        }
        compare_independent_contrast_family(
            &flat_refs,
            mult_spec.method.into(),
            mult_spec.threshold,
            confidence.alpha(),
            mult_spec.report_confidence_intervals,
        )?
    } else {
        let level_means: Vec<Option<f64>> = vec![None; k_var];
        let eff_slices = if per_slice { 1 } else { n_slices };
        let mut all_det = Vec::new();
        let mut crit_memo = CriticalValueMemo::new();
        for (slice_levels, pairs) in slice_groups {
            let (slice_det, note_opt) = compare_contrast_family_with_memo(
                ContrastFamilyEval { levels: &slice_levels, level_means: &level_means, mult_spec, confidence, n_slices: eff_slices, pairs },
                &mut crit_memo,
            )?;
            if extra_note.is_none() {
                extra_note = note_opt;
            }
            all_det.extend(slice_det);
        }
        all_det
    };
    if swap_direction {
        apply_swap_direction(&mut details, MultiplicityProcedure::from(mult_spec.method));
    }
    Ok((details, n_slices, extra_note))
}

#[allow(clippy::too_many_arguments)]
fn run_single_grand_family_posthoc(
    out: &mut ResultSheet,
    obs: &FactorialObservations,
    post_hoc: &FactorialPostHocContext,
    mult_spec: &MultiplicitySpec,
    swap_direction: bool,
    p_fmt: PValueFormat,
    confidence: ConfidenceLevel,
) -> Result<(), StatsError> {
    let radices: Vec<usize> = obs.factor_levels.iter().map(Vec::len).collect();
    let all_cells = enumerate_cartesian(&radices)?;
    let total_cells = all_cells.len();
    let mut crit_memo = CriticalValueMemo::new();
    let details = if matches!(mult_spec.method, MultiplicityMethod::Duncan | MultiplicityMethod::NewmanKeuls) {
        let unequal = is_unequal_variance_method(mult_spec.method);
        let cell_levels: Vec<(usize, String)> = all_cells.iter().map(|c| (flatten_cell_index(&radices, c), format_cell_label(obs, c))).collect();
        let cell_means: Vec<Option<f64>> = all_cells.iter().map(|c| Some(post_hoc.predict_cell(c))).collect();
        let mut pairs = Vec::with_capacity(total_cells * total_cells.saturating_sub(1) / 2);
        for i in 0..total_cells {
            for j in (i + 1)..total_cells {
                if let Some(est) = post_hoc.eval_cell_pair(&all_cells[i], &all_cells[j], unequal)? {
                    pairs.push((i, j, est));
                }
            }
        }
        let (mut det, _) = compare_contrast_family_with_memo(
            ContrastFamilyEval { levels: &cell_levels, level_means: &cell_means, mult_spec, confidence, n_slices: 1, pairs },
            &mut crit_memo,
        )?;
        if swap_direction {
            apply_swap_direction(&mut det, MultiplicityProcedure::from(mult_spec.method));
        }
        det
    } else {
        let mut all_pairs = Vec::with_capacity(total_cells * total_cells.saturating_sub(1) / 2);
        for i in 0..total_cells {
            for j in (i + 1)..total_cells {
                all_pairs.push((all_cells[i].clone(), all_cells[j].clone()));
            }
        }
        evaluate_cell_pair_family(
            obs,
            post_hoc,
            &all_pairs,
            &CellPairFamilyOptions { mult_spec, confidence, swap_direction, tukey_family_hint: Some((1, total_cells)) },
            &mut crit_memo,
        )?
    };
    let note = format!("Single grand family pooling all {} pairwise cell comparisons across {} cells.", details.len(), total_cells);
    push_pairwise_outputs_with_footnote(
        out,
        &details,
        "multiple-comparisons-grand-family",
        "Multiple comparisons: single grand family",
        p_fmt,
        confidence,
        Some(note),
    );
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn run_one_factor_diff_posthoc(
    out: &mut ResultSheet,
    obs: &FactorialObservations,
    post_hoc: &FactorialPostHocContext,
    mult_spec: &MultiplicitySpec,
    swap_direction: bool,
    p_fmt: PValueFormat,
    confidence: ConfidenceLevel,
) -> Result<(), StatsError> {
    let mut all_pairs = Vec::new();
    // Order: within-row (varying column factor = 1 first for 2-way, matching R oracle), then within-col (varying row = 0), then remaining factors.
    let factor_order: Vec<usize> = if obs.factor_levels.len() >= 2 {
        let mut ord = vec![1, 0];
        ord.extend(2..obs.factor_levels.len());
        ord
    } else {
        (0..obs.factor_levels.len()).collect()
    };
    for f_var in factor_order {
        all_pairs.extend(collect_one_factor_diff_pairs_by_factor(obs, f_var)?);
    }
    let total_cells: usize = obs.factor_levels.iter().map(Vec::len).product();
    let mut crit_memo = CriticalValueMemo::new();
    let details = evaluate_cell_pair_family(
        obs,
        post_hoc,
        &all_pairs,
        &CellPairFamilyOptions { mult_spec, confidence, swap_direction, tukey_family_hint: Some((1, total_cells)) },
        &mut crit_memo,
    )?;
    let note = format!("Single family across all {} cell pairs differing by exactly one factor.", details.len());
    push_pairwise_outputs_with_footnote(
        out,
        &details,
        "multiple-comparisons-one-factor-diff",
        "Multiple comparisons: cells differing by one factor",
        p_fmt,
        confidence,
        Some(note),
    );
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(in crate::anova) fn run_factorial_multiplicity_with_options(
    out: &mut ResultSheet,
    obs: &FactorialObservations,
    post_hoc: &FactorialPostHocContext,
    result: &FactorialAnovaResult,
    mult_spec: &MultiplicitySpec,
    control_factor: Option<usize>,
    family_mode: FactorialComparisonFamilyMode,
    preselected_pairs: &[(usize, usize)],
    swap_direction: bool,
    p_fmt: PValueFormat,
    confidence: ConfidenceLevel,
) -> Result<(), StatsError> {
    if mult_spec.method == MultiplicityMethod::None {
        if mult_spec.control_column.is_some() || mult_spec.selected_pairs.is_some() {
            let _ = crate::multiplicity::validate_multiplicity_family_spec(mult_spec)?;
        }
        return Ok(());
    }
    if matches!(mult_spec.method, MultiplicityMethod::DunnRankSum | MultiplicityMethod::LinearTrend) {
        return Err(StatsError::IncompatibleAnalysisSpec {
            expected: "parametric pairwise, vs-control, or selected-pairs factorial post-hoc procedure (None, TukeyHsd, NewmanKeuls, Dunnett, GamesHowell, TamhaneT2, DunnettT3, Bonferroni, Sidak, HolmSidak, FisherLsd, or FDR)",
        });
    }
    let family_target = resolve_factorial_family_target(obs, mult_spec, control_factor)?;
    if !result.df_residual.is_finite() || result.df_residual < 1.0 || !result.ms_residual.is_finite() || result.ms_residual < 0.0 {
        return Ok(());
    }

    match family_mode {
        FactorialComparisonFamilyMode::Standard => {
            let start_tabs = out.tabs.len();
            let start_pairs = out.pairwise_comparisons.len();
            run_factorial_multiplicity_standard(out, obs, post_hoc, mult_spec, family_target.as_ref(), p_fmt, confidence)?;
            if swap_direction {
                swap_standard_multiplicity_outputs(out, start_tabs, start_pairs, mult_spec.method);
            }
            Ok(())
        }
        FactorialComparisonFamilyMode::CellsDifferingByOneFactor => {
            if family_target.is_some() {
                return Err(StatsError::IncompatibleAnalysisSpec {
                    expected: "Standard, PerSliceFamilies, or TwoFactorFamilies comparison_family_mode for control-vs-all or selected-pairs factorial comparisons",
                });
            }
            run_one_factor_diff_posthoc(out, obs, post_hoc, mult_spec, swap_direction, p_fmt, confidence)
        }
        FactorialComparisonFamilyMode::SingleGrandFamily => {
            if family_target.is_some() {
                return Err(StatsError::IncompatibleAnalysisSpec {
                    expected: "Standard, PerSliceFamilies, or TwoFactorFamilies comparison_family_mode for control-vs-all or selected-pairs factorial comparisons",
                });
            }
            run_single_grand_family_posthoc(out, obs, post_hoc, mult_spec, swap_direction, p_fmt, confidence)
        }
        FactorialComparisonFamilyMode::TwoFactorFamilies => {
            if let Some(target) = family_target.as_ref() {
                let target_f = target.factor();
                let k_var = obs.factor_levels[target_f].len();
                let target_pairs = target.pair_indices(k_var);
                let (details, _n_slices, extra_note) =
                    evaluate_target_factor_slices(obs, post_hoc, target_f, &target_pairs, mult_spec, confidence, swap_direction, false)?;
                if !details.is_empty() {
                    let f_name = obs.factor_names.get(target_f).map_or("Factor", String::as_str);
                    let tab_id = format!("multiple-comparisons-family-factor-{}", target_f + 1);
                    let title = format!("Multiple comparisons: family varying {f_name}");
                    let mut note = match target {
                        FactorialFamilyTarget::Control { control, .. } => {
                            let ctrl_lbl = obs.factor_levels[target_f].get(*control).map_or("control", String::as_str);
                            format!(
                                "Multiplicity adjusted across the single family of {} control-versus-all comparisons varying {f_name} against `{ctrl_lbl}`.",
                                details.len()
                            )
                        }
                        FactorialFamilyTarget::SelectedPairs { pairs, .. } => format!(
                            "Multiplicity adjusted across the single family of {} planned comparison(s) ({} selected pair(s) per slice) varying {f_name}.",
                            details.len(),
                            pairs.len()
                        ),
                    };
                    if let Some(extra) = extra_note {
                        note.push(' ');
                        note.push_str(&extra);
                    }
                    push_pairwise_outputs_with_footnote(out, &details, &tab_id, &title, p_fmt, confidence, Some(note));
                }
                return Ok(());
            }
            let n_factors = obs.factor_levels.len();
            let factor_order: Vec<usize> = if n_factors >= 2 {
                let mut ord = vec![1, 0];
                ord.extend(2..n_factors);
                ord
            } else {
                (0..n_factors).collect()
            };
            for f_var in factor_order {
                let k_var = obs.factor_levels[f_var].len();
                if k_var < 2 {
                    continue;
                }
                let mut all_pairs = Vec::with_capacity(k_var * (k_var - 1) / 2);
                for a in 0..k_var {
                    for b in (a + 1)..k_var {
                        all_pairs.push((a, b));
                    }
                }
                let (details, _n_slices, extra_note) =
                    evaluate_target_factor_slices(obs, post_hoc, f_var, &all_pairs, mult_spec, confidence, swap_direction, false)?;
                if details.is_empty() {
                    continue;
                }
                let f_name = obs.factor_names.get(f_var).map_or("Factor", String::as_str);
                let tab_id = format!("multiple-comparisons-family-factor-{}", f_var + 1);
                let title = format!("Multiple comparisons: family varying {f_name}");
                let mut note = format!("Multiplicity adjusted within the factor family of {} comparisons varying {f_name}.", details.len());
                if let Some(extra) = extra_note {
                    note.push(' ');
                    note.push_str(&extra);
                }
                push_pairwise_outputs_with_footnote(out, &details, &tab_id, &title, p_fmt, confidence, Some(note));
            }
            Ok(())
        }
        FactorialComparisonFamilyMode::PerSliceFamilies => {
            if let Some(target) = family_target.as_ref() {
                let target_f = target.factor();
                let k_var = obs.factor_levels[target_f].len();
                let target_pairs = target.pair_indices(k_var);
                let (details, n_slices, extra_note) =
                    evaluate_target_factor_slices(obs, post_hoc, target_f, &target_pairs, mult_spec, confidence, swap_direction, true)?;
                if !details.is_empty() {
                    let f_name = obs.factor_names.get(target_f).map_or("Factor", String::as_str);
                    let tab_id = format!("multiple-comparisons-per-slice-factor-{}", target_f + 1);
                    let title = format!("Multiple comparisons (per-slice families): {f_name}");
                    let mut note = match target {
                        FactorialFamilyTarget::Control { control, .. } => {
                            let ctrl_lbl = obs.factor_levels[target_f].get(*control).map_or("control", String::as_str);
                            format!(
                                "Each slice compares {} non-control levels of {f_name} against `{ctrl_lbl}` as its own comparison family ({n_slices} slices).",
                                k_var.saturating_sub(1)
                            )
                        }
                        FactorialFamilyTarget::SelectedPairs { pairs, .. } => format!(
                            "Each slice compares {} selected pair(s) of {f_name} as its own comparison family ({n_slices} slices).",
                            pairs.len()
                        ),
                    };
                    if let Some(extra) = extra_note {
                        note.push(' ');
                        note.push_str(&extra);
                    }
                    push_pairwise_outputs_with_footnote(out, &details, &tab_id, &title, p_fmt, confidence, Some(note));
                }
                return Ok(());
            }
            let n_factors = obs.factor_levels.len();
            let factor_order: Vec<usize> = if n_factors >= 2 {
                let mut ord = vec![1, 0];
                ord.extend(2..n_factors);
                ord
            } else {
                (0..n_factors).collect()
            };
            for f_var in factor_order {
                let k_var = obs.factor_levels[f_var].len();
                if k_var < 2 {
                    continue;
                }
                let mut all_pairs = Vec::with_capacity(k_var * (k_var - 1) / 2);
                for a in 0..k_var {
                    for b in (a + 1)..k_var {
                        all_pairs.push((a, b));
                    }
                }
                let (all_slice_details, n_slices, extra_note) =
                    evaluate_target_factor_slices(obs, post_hoc, f_var, &all_pairs, mult_spec, confidence, swap_direction, true)?;
                if !all_slice_details.is_empty() {
                    let f_name = obs.factor_names.get(f_var).map_or("Factor", String::as_str);
                    let tab_id = format!("multiple-comparisons-per-slice-factor-{}", f_var + 1);
                    let title = format!("Multiple comparisons (per-slice families): {f_name}");
                    let mut note = format!(
                        "Each slice of {} levels of {f_name} is adjusted independently as its own comparison family ({} slices).",
                        k_var, n_slices
                    );
                    if let Some(extra) = extra_note {
                        note.push(' ');
                        note.push_str(&extra);
                    }
                    push_pairwise_outputs_with_footnote(out, &all_slice_details, &tab_id, &title, p_fmt, confidence, Some(note));
                }
            }
            Ok(())
        }
        FactorialComparisonFamilyMode::PreselectedPairs => {
            if family_target.is_some() {
                return Err(StatsError::IncompatibleAnalysisSpec {
                    expected: "Standard, PerSliceFamilies, or TwoFactorFamilies comparison_family_mode for control-vs-all or selected-pairs factorial comparisons",
                });
            }
            if preselected_pairs.is_empty() {
                return Err(StatsError::EmptyInput);
            }
            let radices: Vec<usize> = obs.factor_levels.iter().map(Vec::len).collect();
            let mut pairs = Vec::with_capacity(preselected_pairs.len());
            for &(idx_a, idx_b) in preselected_pairs {
                if idx_a == idx_b {
                    return Err(StatsError::InvalidParameter { name: "preselected_pairs", value: idx_a as f64 });
                }
                let ca =
                    unflatten_cell_index(&radices, idx_a).ok_or(StatsError::InvalidParameter { name: "preselected_pairs", value: idx_a as f64 })?;
                let cb =
                    unflatten_cell_index(&radices, idx_b).ok_or(StatsError::InvalidParameter { name: "preselected_pairs", value: idx_b as f64 })?;
                pairs.push((ca, cb));
            }
            let mut crit_memo = CriticalValueMemo::new();
            let details = evaluate_cell_pair_family(
                obs,
                post_hoc,
                &pairs,
                &CellPairFamilyOptions { mult_spec, confidence, swap_direction, tukey_family_hint: None },
                &mut crit_memo,
            )?;
            let note = format!("Multiplicity adjusted across {} user-preselected cell pair(s).", details.len());
            push_pairwise_outputs_with_footnote(
                out,
                &details,
                "multiple-comparisons-preselected",
                "Multiple comparisons: preselected pairs",
                p_fmt,
                confidence,
                Some(note),
            );
            Ok(())
        }
    }
}

fn run_factorial_multiplicity_standard(
    out: &mut ResultSheet,
    obs: &FactorialObservations,
    post_hoc: &FactorialPostHocContext,
    mult_spec: &MultiplicitySpec,
    family_target: Option<&FactorialFamilyTarget>,
    p_fmt: PValueFormat,
    confidence: ConfidenceLevel,
) -> Result<(), StatsError> {
    let unequal = is_unequal_variance_method(mult_spec.method);
    let mut next_group_id = 0_usize;
    let mut crit_memo = CriticalValueMemo::new();

    for (f_idx, levels) in obs.factor_levels.iter().enumerate() {
        let k = levels.len();
        if k < 2 {
            continue;
        }
        if let Some(target) = family_target
            && f_idx != target.factor()
        {
            continue;
        }
        validate_dunnett_ctrl(mult_spec, k)?;
        let base_id = next_group_id;
        next_group_id += k;
        let numbered_levels: Vec<(usize, String)> = levels.iter().enumerate().map(|(i, l)| (base_id + i, l.clone())).collect();
        let pairs = collect_factor_pairs(k, mult_spec, |i, j| post_hoc.eval_marginal_pair(f_idx, i, j, unequal))?;
        if pairs.is_empty() {
            continue;
        }
        let mut level_means = Vec::with_capacity(k);
        for lvl in 0..k {
            level_means.push(post_hoc.level_mean_estimate(f_idx, lvl)?);
        }
        let (details, fam_note) = compare_contrast_family_with_memo(
            ContrastFamilyEval { levels: &numbered_levels, level_means: &level_means, mult_spec, confidence, n_slices: 1, pairs },
            &mut crit_memo,
        )?;
        let tab_id = match f_idx {
            0 => String::from("multiple-comparisons-factor-a"),
            1 => String::from("multiple-comparisons-factor-b"),
            n => format!("multiple-comparisons-factor-{}", n + 1),
        };
        let f_name = obs.factor_names.get(f_idx).map_or("Factor", String::as_str);
        let title = format!("Multiple comparisons: {f_name} (marginal means)");
        let mut notes = Vec::new();
        if let Some(target) = family_target
            && obs.factor_levels.len() >= 2
        {
            match target {
                FactorialFamilyTarget::Control { control, .. } => {
                    let ctrl_lbl = levels.get(*control).map_or("control", String::as_str);
                    let label = if matches!(mult_spec.method, MultiplicityMethod::Dunnett { .. }) {
                        "Dunnett many-to-one comparisons"
                    } else {
                        "Control-versus-all comparisons"
                    };
                    notes.push(format!("{label} target {f_name} against control level `{ctrl_lbl}` (index {control})."));
                }
                FactorialFamilyTarget::SelectedPairs { pairs, .. } => {
                    notes.push(format!("Planned pairwise comparisons target {f_name} across {} selected pair(s).", pairs.len()));
                }
            }
        }
        if let Some(fn_str) = fam_note {
            notes.push(fn_str);
        }
        let extra_note = if notes.is_empty() { None } else { Some(notes.join(" ")) };
        push_pairwise_outputs_with_footnote(out, &details, &tab_id, &title, p_fmt, confidence, extra_note);
    }

    if obs.factor_levels.len() >= 2 {
        let name_a = obs.factor_names.first().map_or("Factor A", String::as_str);
        let name_b = obs.factor_names.get(1).map_or("Factor B", String::as_str);
        if family_target.is_none_or(|t| t.factor() == 0) {
            let title_a_within_b = format!("Simple effects: {name_a} within {name_b}");
            run_simple_effects_for_pair(
                out,
                obs,
                post_hoc,
                &SimpleEffectsSpec {
                    cond_factor: 1,
                    target_factor: 0,
                    mult_spec,
                    tab_id: "multiple-comparisons-simple-a-within-b",
                    title: &title_a_within_b,
                    p_fmt,
                    confidence,
                },
                &mut next_group_id,
                &mut crit_memo,
            )?;
        }
        if family_target.is_none_or(|t| t.factor() == 1) {
            let title_b_within_a = format!("Simple effects: {name_b} within {name_a}");
            run_simple_effects_for_pair(
                out,
                obs,
                post_hoc,
                &SimpleEffectsSpec {
                    cond_factor: 0,
                    target_factor: 1,
                    mult_spec,
                    tab_id: "multiple-comparisons-simple-b-within-a",
                    title: &title_b_within_a,
                    p_fmt,
                    confidence,
                },
                &mut next_group_id,
                &mut crit_memo,
            )?;
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, Cell, ColumnDesignHint, ColumnTable, DataSheet, MultiplicityMethod, MultiplicitySpec, OneWayAnovaSpec,
        OneWayMethod, SheetId, TableArchetype,
    };
    use curvebook_math::dist::student_t_two_sided_p;

    use super::{CriticalValueMemo, NamedSliceContrast, compare_independent_newman_keuls};
    use crate::{StatsError, run_analysis};

    #[test]
    fn critical_value_is_computed_once_per_distinct_df_and_errors_are_not_cached() {
        let mut memo = CriticalValueMemo::new();
        let mut calls = 0usize;
        let mut eval = |memo: &mut CriticalValueMemo, df: f64| {
            memo.get(6, 3, df, |d| {
                calls += 1;
                Ok(d.sqrt())
            })
            .unwrap()
        };
        // A pooled-df family of many pairs evaluates the inverse once; values stay bit-identical.
        let first = eval(&mut memo, 37.0);
        for _ in 0..500 {
            assert_eq!(eval(&mut memo, 37.0).to_bits(), first.to_bits());
        }
        // Welch-style families with distinct df evaluate each df once.
        for df in [12.5, 19.25, 12.5, 19.25] {
            assert_eq!(eval(&mut memo, df).to_bits(), df.sqrt().to_bits());
        }
        assert_eq!(calls, 3);

        // A failed inversion propagates and is retried rather than cached.
        let err = memo.get(6, 3, 4.0, |_| Err(StatsError::InvalidParameter { name: "df", value: 4.0 }));
        assert!(err.is_err());
        assert_eq!(memo.get(6, 3, 4.0, |d| Ok(d * 2.0)).unwrap(), 8.0);
        // Different family sizes at the same df are separate entries.
        assert_eq!(memo.get(7, 3, 37.0, |d| Ok(d + 1.0)).unwrap(), 38.0);
    }

    #[test]
    fn rm_nonsphericity_duncan_exceeds_raw_p_and_matches_studentized_range() -> Result<(), Box<dyn std::error::Error>> {
        // 1a. Independent 2-level slice contrasts (N6-2): each slice spans c = 2 means, so Duncan
        //     protection alpha_2 = alpha coincides with step-down SNK across m_rem slices.
        let df = 12.0;
        let entries = [
            NamedSliceContrast { id_a: 0, id_b: 3, label_a: "A", label_b: "D", diff: 3.0, se: 1.0, df },
            NamedSliceContrast { id_a: 0, id_b: 2, label_a: "A", label_b: "C", diff: 2.5, se: 1.0, df },
            NamedSliceContrast { id_a: 0, id_b: 1, label_a: "A", label_b: "B", diff: 2.0, se: 1.0, df },
        ];
        let stats: Vec<f64> = entries.iter().map(|e| e.diff / e.se).collect();
        let raw_p: Vec<f64> = stats.iter().map(|&t| student_t_two_sided_p(t, df)).collect::<Result<_, _>>()?;
        let mut memo = CriticalValueMemo::new();
        let duncan = compare_independent_newman_keuls(&entries, &stats, &raw_p, 0.05, &mut memo, true)?;
        let snk = compare_independent_newman_keuls(&entries, &stats, &raw_p, 0.05, &mut memo, false)?;
        for i in 0..3 {
            assert!((duncan[i].adjusted_p_or_q - snk[i].adjusted_p_or_q).abs() < 1e-12, "2-level slice Duncan == SNK at {i}");
        }
        assert!(duncan[0].adjusted_p_or_q > raw_p[0] + 1e-3);
        assert!((duncan[2].adjusted_p_or_q - raw_p[2]).abs() < 1e-12, "final 1-slice step equals raw_p");

        // 1b. Direct 4-mean Duncan contrast-family check against R 4.5.2 Studentized range formula:
        //     df = 12, span 4 (t = 3.0) -> 0.016051, span 3 (t = 2.5) -> 0.034091.
        let levels = vec![(0, "A".into()), (1, "B".into()), (2, "C".into()), (3, "D".into())];
        let level_means = vec![Some(0.0), Some(1.0), Some(2.5), Some(3.0)];
        let pairs = vec![
            (0, 3, super::ContrastEstimate { diff: -3.0, se: 1.0, df, ctrl_var_pair: None, cov_vectors: None }),
            (0, 2, super::ContrastEstimate { diff: -2.5, se: 1.0, df, ctrl_var_pair: None, cov_vectors: None }),
            (1, 3, super::ContrastEstimate { diff: -2.0, se: 1.0, df, ctrl_var_pair: None, cov_vectors: None }),
            (0, 1, super::ContrastEstimate { diff: -1.0, se: 1.0, df, ctrl_var_pair: None, cov_vectors: None }),
            (1, 2, super::ContrastEstimate { diff: -1.5, se: 1.0, df, ctrl_var_pair: None, cov_vectors: None }),
            (2, 3, super::ContrastEstimate { diff: -0.5, se: 1.0, df, ctrl_var_pair: None, cov_vectors: None }),
        ];
        let mspec = MultiplicitySpec { method: MultiplicityMethod::Duncan, ..MultiplicitySpec::default() };
        let (fam_dunc, _) = super::compare_contrast_family(super::ContrastFamilyEval {
            levels: &levels,
            level_means: &level_means,
            mult_spec: &mspec,
            confidence: curvebook_math::ConfidenceLevel::DEFAULT_95,
            n_slices: 1,
            pairs,
        })?;
        assert!((fam_dunc[0].adjusted_p_or_q - 0.016_051).abs() < 1e-4, "span 4 Duncan vs R 4.5.2: got {}", fam_dunc[0].adjusted_p_or_q);
        assert!((fam_dunc[1].adjusted_p_or_q - 0.034_091).abs() < 1e-4, "span 3 Duncan vs R 4.5.2: got {}", fam_dunc[1].adjusted_p_or_q);

        // 2. End-to-end non-sphericity RM one-way ANOVA (Geisser-Greenhouse) with Duncan vs Fisher LSD vs SNK.
        let mut tbl = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 4, 6)?;
        let data = [
            ("T0", [10.0, 11.2, 9.8, 10.5, 10.9, 10.1]),
            ("T1", [10.7, 11.8, 10.9, 11.1, 11.5, 10.9]),
            ("T2", [11.6, 12.9, 11.4, 12.2, 12.8, 12.0]),
            ("T3", [13.2, 15.1, 12.6, 14.0, 14.9, 13.7]),
        ];
        for (c, (title, vals)) in data.into_iter().enumerate() {
            tbl.data_sets[c].title = String::from(title);
            for (r, v) in vals.into_iter().enumerate() {
                tbl.data_sets[c].cells[r][0] = Cell::number(v);
            }
        }
        let ds = DataSheet::new(SheetId::new("rm-duncan"), "RM Non-Sphericity", TableArchetype::Column(tbl))?;
        let run_rm = |method: MultiplicityMethod| -> Result<Vec<f64>, Box<dyn std::error::Error>> {
            let spec = AnalysisSpec::new(
                SheetId::new("res-rm"),
                SheetId::new("rm-duncan"),
                AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                    method: OneWayMethod::RepeatedMeasures { geisser_greenhouse: true },
                    multiplicity: MultiplicitySpec { method, ..MultiplicitySpec::default() },
                    ..OneWayAnovaSpec::default()
                }),
            )?;
            let rs = run_analysis(&ds, &spec)?;
            Ok(rs.pairwise_comparisons.iter().map(|p| p.raw_p_or_q).collect())
        };
        let p_lsd = run_rm(MultiplicityMethod::FisherLsd)?;
        let p_dunc = run_rm(MultiplicityMethod::Duncan)?;
        let p_snk = run_rm(MultiplicityMethod::NewmanKeuls)?;
        assert_eq!(p_dunc.len(), 6);
        let strictly_adjusted = p_dunc.iter().zip(&p_lsd).filter(|&(&d, &raw)| d > raw * 1.05 && d > raw + 1e-12).count();
        assert!(strictly_adjusted >= 3, "expected RM non-sphericity Duncan to adjust multi-span contrasts above raw_p: {p_dunc:?} vs {p_lsd:?}");
        for i in 0..6 {
            assert!(p_dunc[i] >= p_lsd[i] - 1e-12 && p_dunc[i] <= p_snk[i] + 1e-12, "pair {i}: lsd={} dunc={} snk={}", p_lsd[i], p_dunc[i], p_snk[i]);
        }
        Ok(())
    }
}
