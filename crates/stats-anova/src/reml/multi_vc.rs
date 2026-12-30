//! Multi-variance-component REML mixed-effects solver using EM + Average Information (AI-REML)
//! updates with Satterthwaite / Kenward–Roger fixed-effect Wald tests.
//!
//! References:
//! - Gilmour, A. R., Thompson, R., & Cullis, B. R. (1995). *Biometrics* 51(4):1440–1450.
//! - Patterson, H. D., & Thompson, R. (1971). *Biometrika* 58(3):545–554.
//! - Kenward, M. G., & Roger, J. H. (1997). *Biometrics* 53(3):983–997.

use curvebook_doc::{MixedModelDfMethod, RemlZeroVariancePolicy};
use curvebook_math::MathError;
use curvebook_math::linalg::{DenseMatrix, cholesky, solve_linear_least_squares, sym_eigen};
use curvebook_math::sum::NeumaierSum;

use super::{
    MultiVcEvalState, OwnedRemlFisherMats, RemlContrastCore, RemlFisherQ, RemlTermContrast, build_zero_variance_reml_terms,
    eval_reml_wald_terms_for_df, prepare_reml_y, reml_aic_bic, symmetrize_dense, trace_product,
};
use crate::factorial::checked_dense_vec;
use crate::reml_unstructured::unstructured_reduce_design;
use crate::results::MultiVcRemlResult;
use curvebook_stats_core::common::validate_finite_slice;
use curvebook_stats_core::error::StatsError;

/// Sparse structural representation of a variance-component design matrix `G_k` (`n x n`).
enum SparseG {
    /// Residual identity matrix `G_0 = I_n`.
    Identity,
    /// Binary `0/1` symmetric indicator matrix (e.g. `Z_k Z_k'`): sorted nonzero column indices per row.
    BinarySym(Vec<Vec<usize>>),
    /// General sparse matrix stored by rows and by columns (`(idx, val)` sorted by `idx`).
    General { rows: Vec<Vec<(usize, f64)>>, cols: Vec<Vec<(usize, f64)>> },
}

impl SparseG {
    fn from_dense(g: &DenseMatrix, is_identity: bool) -> Self {
        if is_identity {
            return Self::Identity;
        }
        let n = g.nrows();
        let mut is_binary_sym = true;
        let mut rows: Vec<Vec<(usize, f64)>> = Vec::with_capacity(n);
        for i in 0..n {
            let mut row = Vec::new();
            for j in 0..n {
                let v = g.get(i, j).unwrap_or(0.0);
                if v != 0.0 {
                    if v != 1.0 || g.get(j, i).unwrap_or(0.0) != 1.0 {
                        is_binary_sym = false;
                    }
                    row.push((j, v));
                }
            }
            rows.push(row);
        }
        if is_binary_sym {
            let bin_rows = rows.into_iter().map(|r| r.into_iter().map(|(j, _)| j).collect()).collect();
            Self::BinarySym(bin_rows)
        } else {
            let mut cols: Vec<Vec<(usize, f64)>> = vec![Vec::new(); n];
            for (i, row) in rows.iter().enumerate() {
                for &(j, v) in row {
                    cols[j].push((i, v));
                }
            }
            Self::General { rows, cols }
        }
    }

    fn matvec(&self, v: &[f64]) -> Vec<f64> {
        match self {
            Self::Identity => v.to_vec(),
            Self::BinarySym(rows) => {
                let mut out = Vec::with_capacity(rows.len());
                for row in rows {
                    let mut acc = NeumaierSum::new();
                    for &j in row {
                        acc.add(v[j]);
                    }
                    out.push(acc.total());
                }
                out
            }
            Self::General { rows, .. } => {
                let mut out = Vec::with_capacity(rows.len());
                for row in rows {
                    let mut acc = NeumaierSum::new();
                    for &(j, w) in row {
                        acc.add(w * v[j]);
                    }
                    out.push(acc.total());
                }
                out
            }
        }
    }

    fn trace_with(&self, p_mat: &DenseMatrix) -> f64 {
        match self {
            Self::Identity => {
                let mut acc = NeumaierSum::new();
                for i in 0..p_mat.nrows() {
                    acc.add(p_mat.get(i, i).unwrap_or(0.0));
                }
                acc.total()
            }
            Self::BinarySym(rows) => {
                let mut acc = NeumaierSum::new();
                for (i, row) in rows.iter().enumerate() {
                    for &j in row {
                        acc.add(p_mat.get(i, j).unwrap_or(0.0));
                    }
                }
                acc.total()
            }
            Self::General { rows, .. } => {
                let mut acc = NeumaierSum::new();
                for (i, row) in rows.iter().enumerate() {
                    for &(j, w) in row {
                        acc.add(p_mat.get(i, j).unwrap_or(0.0) * w);
                    }
                }
                acc.total()
            }
        }
    }

    fn right_mul_dense(&self, a: &DenseMatrix) -> Result<DenseMatrix, StatsError> {
        match self {
            Self::Identity => Ok(a.clone()),
            Self::BinarySym(rows) => {
                let m = a.nrows();
                let n = a.ncols();
                let mut out = checked_dense_vec(m, n)?;
                for i in 0..m {
                    for (j, col_nz) in rows.iter().enumerate() {
                        let mut acc = NeumaierSum::new();
                        for &k in col_nz {
                            acc.add(a.get(i, k).unwrap_or(0.0));
                        }
                        out[i * n + j] = acc.total();
                    }
                }
                Ok(DenseMatrix::from_row_major(m, n, out)?)
            }
            Self::General { cols, .. } => {
                let m = a.nrows();
                let n = a.ncols();
                let mut out = checked_dense_vec(m, n)?;
                for i in 0..m {
                    for (j, col_nz) in cols.iter().enumerate() {
                        let mut acc = NeumaierSum::new();
                        for &(k, w) in col_nz {
                            acc.add(a.get(i, k).unwrap_or(0.0) * w);
                        }
                        out[i * n + j] = acc.total();
                    }
                }
                Ok(DenseMatrix::from_row_major(m, n, out)?)
            }
        }
    }
}

/// Precomputed block-diagonal and sparse-`G_k` structure of `V(theta) = sum_k theta_k G_k`.
///
/// Every random effect `G_k` in factorial RM ANOVA is block-diagonal by subject, so `V` factors
/// and inverts per connected component with zero cross-block fill-in while preserving global
/// `pivot_tol` and original index summation order.
struct MultiVcPlan {
    n: usize,
    sparse_gs: Vec<SparseG>,
    /// Connected components of the union of all `G_k`, each sorted in ascending original index order.
    blocks: Vec<Vec<usize>>,
    /// Per block `b`, per component `k` (`k >= 1`), local nonzero entries `(local_r, local_c, val)`.
    block_g_entries: Vec<Vec<Vec<(usize, usize, f64)>>>,
}

impl MultiVcPlan {
    fn build(n: usize, gs: &[DenseMatrix], first_is_identity: bool) -> Self {
        let n_vc = gs.len();
        let mut sparse_gs = Vec::with_capacity(n_vc);
        for (k, g) in gs.iter().enumerate() {
            sparse_gs.push(SparseG::from_dense(g, k == 0 && first_is_identity));
        }

        // Union-find over `0..n` for connected components of the union of all `G_k`.
        let mut parent: Vec<usize> = (0..n).collect();
        let find = |parent: &mut [usize], mut x: usize| -> usize {
            while parent[x] != x {
                parent[x] = parent[parent[x]];
                x = parent[x];
            }
            x
        };
        for sg in &sparse_gs {
            match sg {
                SparseG::Identity => {}
                SparseG::BinarySym(rows) => {
                    for (i, row) in rows.iter().enumerate() {
                        let ri = find(&mut parent, i);
                        for &j in row {
                            if j != i {
                                let rj = find(&mut parent, j);
                                if ri != rj {
                                    parent[rj] = ri;
                                }
                            }
                        }
                    }
                }
                SparseG::General { rows, .. } => {
                    for (i, row) in rows.iter().enumerate() {
                        let ri = find(&mut parent, i);
                        for &(j, _) in row {
                            if j != i {
                                let rj = find(&mut parent, j);
                                if ri != rj {
                                    parent[rj] = ri;
                                }
                            }
                        }
                    }
                }
            }
        }

        let mut root_to_block = std::collections::HashMap::<usize, usize>::new();
        let mut blocks: Vec<Vec<usize>> = Vec::new();
        let mut local_pos = vec![(0_usize, 0_usize); n];
        for (i, pos) in local_pos.iter_mut().enumerate() {
            let root = find(&mut parent, i);
            let b_idx = *root_to_block.entry(root).or_insert_with(|| {
                let idx = blocks.len();
                blocks.push(Vec::new());
                idx
            });
            let loc = blocks[b_idx].len();
            blocks[b_idx].push(i);
            *pos = (b_idx, loc);
        }

        let n_blocks = blocks.len();
        let mut block_g_entries: Vec<Vec<Vec<(usize, usize, f64)>>> = vec![vec![Vec::new(); n_vc]; n_blocks];
        for (k, sg) in sparse_gs.iter().enumerate() {
            match sg {
                SparseG::Identity => {}
                SparseG::BinarySym(rows) => {
                    for (i, row) in rows.iter().enumerate() {
                        let (b_idx, loc_i) = local_pos[i];
                        let dst = &mut block_g_entries[b_idx][k];
                        for &j in row {
                            let (_, loc_j) = local_pos[j];
                            dst.push((loc_i, loc_j, 1.0));
                        }
                    }
                }
                SparseG::General { rows, .. } => {
                    for (i, row) in rows.iter().enumerate() {
                        let (b_idx, loc_i) = local_pos[i];
                        let dst = &mut block_g_entries[b_idx][k];
                        for &(j, w) in row {
                            let (_, loc_j) = local_pos[j];
                            dst.push((loc_i, loc_j, w));
                        }
                    }
                }
            }
        }

        Self { n, sparse_gs, blocks, block_g_entries }
    }
}

/// Block-diagonal Cholesky factor `V = L L^T` preserving global `pivot_tol` and original index order.
struct BlockCholesky {
    l_blocks: Vec<Vec<f64>>,
    diag_l: Vec<f64>,
}

impl BlockCholesky {
    fn factor(plan: &MultiVcPlan, theta: &[f64], diag_shift: f64) -> Result<Self, StatsError> {
        let n_blocks = plan.blocks.len();
        let mut v_blocks: Vec<Vec<f64>> = Vec::with_capacity(n_blocks);
        let mut max_diag = 0.0_f64;

        for (b, blk) in plan.blocks.iter().enumerate() {
            let m = blk.len();
            let mut vb = vec![0.0_f64; m * m];
            for (k, &th) in theta.iter().enumerate() {
                if th == 0.0 {
                    continue;
                }
                if matches!(plan.sparse_gs[k], SparseG::Identity) {
                    for r in 0..m {
                        vb[r * m + r] += th;
                    }
                } else {
                    for &(r, c, w) in &plan.block_g_entries[b][k] {
                        vb[r * m + c] += th * w;
                    }
                }
            }
            if diag_shift != 0.0 {
                for r in 0..m {
                    vb[r * m + r] -= diag_shift;
                }
            }
            for r in 0..m {
                let d = vb[r * m + r];
                if !d.is_finite() {
                    return Err(StatsError::Math(MathError::DomainError { name: "matrix", value: d }));
                }
                max_diag = max_diag.max(d.abs());
                for c in (r + 1)..m {
                    let a = vb[r * m + c];
                    let b_val = vb[c * m + r];
                    if !a.is_finite() || !b_val.is_finite() {
                        return Err(StatsError::Math(MathError::DomainError { name: "matrix", value: f64::NAN }));
                    }
                    let avg = 0.5 * (a + b_val);
                    vb[r * m + c] = avg;
                    vb[c * m + r] = avg;
                }
            }
            v_blocks.push(vb);
        }

        let pivot_tol = 32.0 * (plan.n.max(1) as f64) * f64::EPSILON * max_diag;
        let mut l_blocks = Vec::with_capacity(n_blocks);
        let mut diag_l = vec![0.0_f64; plan.n];

        for (b, (blk, vb)) in plan.blocks.iter().zip(v_blocks.iter()).enumerate() {
            let m = blk.len();
            let mut lb = vec![0.0_f64; m * m];
            for i in 0..m {
                for j in 0..=i {
                    let mut acc = NeumaierSum::new();
                    acc.add(vb[i * m + j]);
                    for k in 0..j {
                        acc.add(-lb[i * m + k] * lb[j * m + k]);
                    }
                    let sum_val = acc.total();
                    if i == j {
                        if !sum_val.is_finite() || sum_val <= pivot_tol {
                            return Err(StatsError::Math(MathError::NotPositiveDefinite { index: blk[i], pivot: sum_val }));
                        }
                        let root = sum_val.sqrt();
                        lb[i * m + i] = root;
                        diag_l[blk[i]] = root;
                    } else {
                        lb[i * m + j] = sum_val / lb[j * m + j];
                    }
                }
            }
            let _ = b;
            l_blocks.push(lb);
        }

        Ok(Self { l_blocks, diag_l })
    }

    fn ln_det(&self) -> f64 {
        let mut acc = NeumaierSum::new();
        for &d in &self.diag_l {
            acc.add(d.ln());
        }
        2.0 * acc.total()
    }

    fn solve_block(lb: &[f64], m: usize, rhs: &[f64], y_buf: &mut [f64], x_buf: &mut [f64]) {
        for i in 0..m {
            let mut acc = NeumaierSum::new();
            acc.add(rhs[i]);
            for k in 0..i {
                acc.add(-lb[i * m + k] * y_buf[k]);
            }
            y_buf[i] = acc.total() / lb[i * m + i];
        }
        for i in (0..m).rev() {
            let mut acc = NeumaierSum::new();
            acc.add(y_buf[i]);
            for k in (i + 1)..m {
                acc.add(-lb[k * m + i] * x_buf[k]);
            }
            x_buf[i] = acc.total() / lb[i * m + i];
        }
    }

    fn solve(&self, plan: &MultiVcPlan, b_vec: &[f64]) -> Vec<f64> {
        let mut out = vec![0.0_f64; plan.n];
        let mut rhs_buf = Vec::new();
        let mut y_buf = Vec::new();
        let mut x_buf = Vec::new();
        for (blk, lb) in plan.blocks.iter().zip(self.l_blocks.iter()) {
            let m = blk.len();
            rhs_buf.resize(m, 0.0);
            y_buf.resize(m, 0.0);
            x_buf.resize(m, 0.0);
            for (loc, &gi) in blk.iter().enumerate() {
                rhs_buf[loc] = b_vec[gi];
            }
            Self::solve_block(lb, m, &rhs_buf, &mut y_buf, &mut x_buf);
            for (loc, &gi) in blk.iter().enumerate() {
                out[gi] = x_buf[loc];
            }
        }
        out
    }

    fn invert_blocks(&self, plan: &MultiVcPlan) -> Vec<Vec<f64>> {
        let mut inv_blocks = Vec::with_capacity(plan.blocks.len());
        let mut e_buf = Vec::new();
        let mut y_buf = Vec::new();
        let mut x_buf = Vec::new();
        for (blk, lb) in plan.blocks.iter().zip(self.l_blocks.iter()) {
            let m = blk.len();
            let mut inv_b = vec![0.0_f64; m * m];
            e_buf.clear();
            e_buf.resize(m, 0.0);
            y_buf.resize(m, 0.0);
            x_buf.resize(m, 0.0);
            for col in 0..m {
                e_buf[col] = 1.0;
                Self::solve_block(lb, m, &e_buf, &mut y_buf, &mut x_buf);
                e_buf[col] = 0.0;
                for row in 0..m {
                    inv_b[row * m + col] = x_buf[row];
                }
            }
            inv_blocks.push(inv_b);
        }
        inv_blocks
    }
}

/// Compute `V^{-1} - proj` directly from block-diagonal `V^{-1}` and dense `proj`, then symmetrize.
fn block_sym_minus_dense(plan: &MultiVcPlan, vi_blocks: &[Vec<f64>], proj: &DenseMatrix) -> Result<DenseMatrix, StatsError> {
    let n = plan.n;
    let mut out: Vec<f64> = proj.as_slice().iter().map(|&v| -v).collect();
    for (blk, mat) in plan.blocks.iter().zip(vi_blocks.iter()) {
        let m = blk.len();
        for (r, &gi) in blk.iter().enumerate() {
            for (c, &gj) in blk.iter().enumerate() {
                out[gi * n + gj] += mat[r * m + c];
            }
        }
    }
    symmetrize_dense(&DenseMatrix::from_row_major(n, n, out)?)
}

/// Compute `X^T V^{-1}` (`p x n`) using the block-diagonal structure of `V^{-1}`.
fn xt_mul_block_sym(x: &DenseMatrix, plan: &MultiVcPlan, vi_blocks: &[Vec<f64>]) -> Result<DenseMatrix, StatsError> {
    let n = plan.n;
    let p = x.ncols();
    let mut out = checked_dense_vec(p, n)?;
    for (blk, vib) in plan.blocks.iter().zip(vi_blocks.iter()) {
        let m = blk.len();
        for col_x in 0..p {
            for (c, &gj) in blk.iter().enumerate() {
                let mut acc = NeumaierSum::new();
                for (r, &gi) in blk.iter().enumerate() {
                    acc.add(x.get(gi, col_x).unwrap_or(0.0) * vib[r * m + c]);
                }
                out[col_x * n + gj] = acc.total();
            }
        }
    }
    Ok(DenseMatrix::from_row_major(p, n, out)?)
}

/// Compute `V^{-1} v` (`n`) using the block-diagonal structure of `V^{-1}`.
fn block_sym_matvec(plan: &MultiVcPlan, vi_blocks: &[Vec<f64>], v: &[f64]) -> Vec<f64> {
    let mut out = vec![0.0_f64; plan.n];
    for (blk, vib) in plan.blocks.iter().zip(vi_blocks.iter()) {
        let m = blk.len();
        for (r, &gi) in blk.iter().enumerate() {
            let mut acc = NeumaierSum::new();
            for (c, &gj) in blk.iter().enumerate() {
                acc.add(vib[r * m + c] * v[gj]);
            }
            out[gi] = acc.total();
        }
    }
    out
}

/// Compute `A V^{-1}` (`m_rows x n`) using the block-diagonal structure of `V^{-1}`.
fn dense_mul_block_sym(a: &DenseMatrix, plan: &MultiVcPlan, vi_blocks: &[Vec<f64>]) -> Result<DenseMatrix, StatsError> {
    let m_rows = a.nrows();
    let n = plan.n;
    let mut out = checked_dense_vec(m_rows, n)?;
    for (blk, vib) in plan.blocks.iter().zip(vi_blocks.iter()) {
        let m = blk.len();
        for row_a in 0..m_rows {
            for (c, &gj) in blk.iter().enumerate() {
                let mut acc = NeumaierSum::new();
                for (r, &gi) in blk.iter().enumerate() {
                    acc.add(a.get(row_a, gi).unwrap_or(0.0) * vib[r * m + c]);
                }
                out[row_a * n + gj] = acc.total();
            }
        }
    }
    Ok(DenseMatrix::from_row_major(m_rows, n, out)?)
}

pub(crate) fn cluster_ids_to_g_matrix(cluster_ids: &[usize]) -> Result<(DenseMatrix, usize), StatsError> {
    let n = cluster_ids.len();
    let mut remap = std::collections::BTreeMap::<usize, usize>::new();
    let mut mapped = Vec::with_capacity(n);
    for &cid in cluster_ids {
        let next = remap.len();
        let idx = *remap.entry(cid).or_insert(next);
        mapped.push(idx);
    }
    let c_count = remap.len();
    let mut g = checked_dense_vec(n, n)?;
    for i in 0..n {
        g[i * n + i] = 1.0;
        for j in (i + 1)..n {
            if mapped[i] == mapped[j] {
                g[i * n + j] = 1.0;
                g[j * n + i] = 1.0;
            }
        }
    }
    Ok((DenseMatrix::from_row_major(n, n, g)?, c_count))
}

/// Evaluate only the REML log-likelihood and quadratic form `(ll, quad)` without forming
/// `V^{-1}`, `P`, score, or average information (used during AI-REML line-search backtracking).
fn multi_vc_eval_ll_only(x: &DenseMatrix, y: &[f64], plan: &MultiVcPlan, theta: &[f64]) -> Result<(f64, f64), StatsError> {
    let n = x.nrows();
    let p = x.ncols();
    let chol_v = BlockCholesky::factor(plan, theta, 0.0)?;
    let ld_v = chol_v.ln_det();

    // Solve V^{-1} X (p columns) and V^{-1} y (1 vector) directly via block Cholesky factors.
    let mut vi_x_cols: Vec<Vec<f64>> = Vec::with_capacity(p);
    let mut x_col = vec![0.0_f64; n];
    for c in 0..p {
        for (r, dst) in x_col.iter_mut().enumerate() {
            *dst = x.get(r, c).unwrap_or(0.0);
        }
        vi_x_cols.push(chol_v.solve(plan, &x_col));
    }
    let vi_y = chol_v.solve(plan, y);

    let mut xtvix_data = vec![0.0_f64; p * p];
    let mut xtvi_y = vec![0.0_f64; p];
    for c1 in 0..p {
        let mut sy = 0.0_f64;
        for (r, &viy_r) in vi_y.iter().enumerate() {
            sy += x.get(r, c1).unwrap_or(0.0) * viy_r;
        }
        xtvi_y[c1] = sy;
        for c2 in c1..p {
            let mut s = 0.0_f64;
            for (r, &vix_r) in vi_x_cols[c2].iter().enumerate() {
                s += x.get(r, c1).unwrap_or(0.0) * vix_r;
            }
            xtvix_data[c1 * p + c2] = s;
            xtvix_data[c2 * p + c1] = s;
        }
    }
    let xtvix = symmetrize_dense(&DenseMatrix::from_row_major(p, p, xtvix_data)?)?;
    let chol_m = cholesky(&xtvix)?;
    let ld_m = chol_m.ln_det();
    let beta = chol_m.solve(&xtvi_y)?;

    let mut quad = 0.0_f64;
    for r in 0..n {
        let mut xb_r = 0.0_f64;
        let mut vixb_r = 0.0_f64;
        for c in 0..p {
            let bc = beta[c];
            xb_r += x.get(r, c).unwrap_or(0.0) * bc;
            vixb_r += vi_x_cols[c][r] * bc;
        }
        let resid_r = y[r] - xb_r;
        let vir_r = vi_y[r] - vixb_r;
        quad += resid_r * vir_r;
    }
    let ll = -0.5 * (ld_v + ld_m + quad);
    Ok((ll, quad))
}

struct MultiVcEvalWithBlocks {
    state: MultiVcEvalState,
    vi_blocks: Vec<Vec<f64>>,
}

fn multi_vc_eval_state(x: &DenseMatrix, y: &[f64], plan: &MultiVcPlan, theta: &[f64]) -> Result<MultiVcEvalWithBlocks, StatsError> {
    let n_vc = plan.sparse_gs.len();
    let chol_v = BlockCholesky::factor(plan, theta, 0.0)?;
    let ld_v = chol_v.ln_det();
    let vi_blocks = chol_v.invert_blocks(plan);

    let xt_vi = xt_mul_block_sym(x, plan, &vi_blocks)?;
    let xtvix = symmetrize_dense(&xt_vi.matmul(x)?)?;
    let chol_m = cholesky(&xtvix)?;
    let ld_m = chol_m.ln_det();
    let phi = chol_m.inverse()?;
    let xtvi_y = xt_vi.matvec(y)?;
    let beta = chol_m.solve(&xtvi_y)?;
    let x_beta = x.matvec(&beta)?;
    let resid: Vec<f64> = y.iter().zip(x_beta.iter()).map(|(&yv, &xb)| yv - xb).collect();
    let vir = block_sym_matvec(plan, &vi_blocks, &resid);
    let quad: f64 = resid.iter().zip(vir.iter()).map(|(&r, &vr)| r * vr).sum();
    let ll = -0.5 * (ld_v + ld_m + quad);

    let proj = xt_vi.transpose().matmul(&phi)?.matmul(&xt_vi)?;
    let p_mat = block_sym_minus_dense(plan, &vi_blocks, &proj)?;

    let mut g_vir = Vec::with_capacity(n_vc);
    let mut score = Vec::with_capacity(n_vc);
    for sg in &plan.sparse_gs {
        let gv = sg.matvec(&vir);
        let tr_pg = sg.trace_with(&p_mat);
        let q_g: f64 = vir.iter().zip(gv.iter()).map(|(&a, &b)| a * b).sum();
        score.push(-0.5 * (tr_pg - q_g));
        g_vir.push(gv);
    }
    let mut ai_data = vec![0.0_f64; n_vc * n_vc];
    for i in 0..n_vc {
        let p_g_vir_i = p_mat.matvec(&g_vir[i])?;
        for j in i..n_vc {
            let val: f64 = g_vir[j].iter().zip(p_g_vir_i.iter()).map(|(&a, &b)| a * b).sum();
            let ai_ij = 0.5 * val;
            ai_data[i * n_vc + j] = ai_ij;
            ai_data[j * n_vc + i] = ai_ij;
        }
    }
    let ai = DenseMatrix::from_row_major(n_vc, n_vc, ai_data)?;
    Ok(MultiVcEvalWithBlocks { state: MultiVcEvalState { ll, score, ai, beta, phi, p_mat, vir }, vi_blocks })
}

fn multi_vc_em_step(st: &MultiVcEvalState, plan: &MultiVcPlan, dofs: &[f64], theta: &[f64], floor_positive: bool) -> Vec<f64> {
    let mut next = Vec::with_capacity(theta.len());
    for k in 0..theta.len() {
        let th = theta[k];
        let g_vir = plan.sparse_gs[k].matvec(&st.vir);
        let uhat_sq = th * th * st.vir.iter().zip(g_vir.iter()).map(|(&a, &b)| a * b).sum::<f64>();
        let cov_trace = dofs[k] * th - th * th * plan.sparse_gs[k].trace_with(&st.p_mat);
        let floor = if k == 0 || floor_positive { 1e-12 } else { 0.0 };
        next.push(((uhat_sq + cov_trace) / dofs[k]).max(floor));
    }
    next
}

fn v_is_well_conditioned_spd(plan: &MultiVcPlan, theta: &[f64], min_eig_ratio: f64) -> bool {
    if theta.is_empty() || !theta[0].is_finite() || theta[0] <= 1e-12 {
        return false;
    }
    let shift = min_eig_ratio * theta[0];
    BlockCholesky::factor(plan, theta, shift).is_ok()
}

fn solve_info_step(info: &DenseMatrix, grad: &[f64]) -> Result<Vec<f64>, StatsError> {
    if let Ok(chol) = cholesky(info)
        && let Ok(sol) = chol.solve(grad)
    {
        return Ok(sol);
    }
    let eig = sym_eigen(info)?;
    let max_ev = eig.eigenvalues.iter().map(|&v| v.abs()).fold(0.0_f64, f64::max).max(1e-12);
    let qtg = eig.eigenvectors.t_matvec(grad)?;
    let scaled: Vec<f64> = qtg.iter().zip(eig.eigenvalues.iter()).map(|(&c, &ev)| c / ev.max(1e-6 * max_ev)).collect();
    Ok(eig.eigenvectors.matvec(&scaled)?)
}

fn expected_info_submatrix(p_mat: &DenseMatrix, plan: &MultiVcPlan, free: &[usize]) -> Result<DenseMatrix, StatsError> {
    let nf = free.len();
    let mut pg_free = Vec::with_capacity(nf);
    for &k in free {
        pg_free.push(plan.sparse_gs[k].right_mul_dense(p_mat)?);
    }
    let mut ie_data = vec![0.0_f64; nf * nf];
    for i in 0..nf {
        for j in i..nf {
            let val = 0.5 * trace_product(&pg_free[i], &pg_free[j]);
            ie_data[i * nf + j] = val;
            ie_data[j * nf + i] = val;
        }
    }
    symmetrize_dense(&DenseMatrix::from_row_major(nf, nf, ie_data)?)
}

struct MultiVcModelRef<'a> {
    x: &'a DenseMatrix,
    y: &'a [f64],
    plan: &'a MultiVcPlan,
    dofs: &'a [f64],
}

fn multi_vc_ai_step(
    model: &MultiVcModelRef<'_>,
    theta: &mut [f64],
    n_minus_p: f64,
    allow_negative: bool,
    cached_state: &mut Option<MultiVcEvalWithBlocks>,
) -> Result<(bool, bool), StatsError> {
    let MultiVcModelRef { x, y, plan, dofs } = *model;
    let eval = match cached_state.take() {
        Some(s) => s,
        None => multi_vc_eval_state(x, y, plan, theta)?,
    };
    let st = &eval.state;
    let n_vc = theta.len();
    let free: Vec<usize> = if allow_negative { (0..n_vc).collect() } else { (0..n_vc).filter(|&k| theta[k] > 1e-11 || st.score[k] > 1e-9).collect() };
    if free.is_empty() {
        *cached_state = Some(eval);
        return Ok((true, true));
    }
    let max_active_grad = free.iter().map(|&k| st.score[k].abs()).fold(0.0_f64, f64::max);
    if max_active_grad < 1e-9 {
        *cached_state = Some(eval);
        return Ok((true, true));
    }

    let nf = free.len();
    let g_f: Vec<f64> = free.iter().map(|&k| st.score[k]).collect();
    let mut ai_f_data = Vec::with_capacity(nf * nf);
    for &i in &free {
        for &j in &free {
            ai_f_data.push(st.ai.get(i, j).unwrap_or(0.0));
        }
    }
    let ai_f = symmetrize_dense(&DenseMatrix::from_row_major(nf, nf, ai_f_data)?)?;

    // Check whether Average Information is well-conditioned SPD; when a random effect has zero
    // empirical BLUP (G_k P y = 0), AI loses rank whereas Expected Fisher Information stays SPD.
    let ai_well_conditioned = !allow_negative
        && sym_eigen(&ai_f).is_ok_and(|eig| {
            let max_ev = eig.eigenvalues.iter().copied().fold(0.0_f64, f64::max);
            let min_ev = eig.eigenvalues.iter().copied().fold(f64::INFINITY, f64::min);
            max_ev > 1e-12 && min_ev > 1e-6 * max_ev
        });
    let mut step_f = if ai_well_conditioned {
        solve_info_step(&ai_f, &g_f)?
    } else {
        let ie_f = expected_info_submatrix(&st.p_mat, plan, &free)?;
        solve_info_step(&ie_f, &g_f)?
    };
    let directional: f64 = step_f.iter().zip(g_f.iter()).map(|(&d, &g)| d * g).sum();
    if directional <= 0.0 || !directional.is_finite() {
        step_f = g_f;
    }

    let mut step = vec![0.0_f64; n_vc];
    for (&k, &df) in free.iter().zip(step_f.iter()) {
        step[k] = df;
    }

    let max_halvings = if allow_negative { 45 } else { 25 };
    let mut alpha = 1.0_f64;
    for _ in 0..max_halvings {
        let mut cand: Vec<f64> = theta
            .iter()
            .zip(step.iter())
            .enumerate()
            .map(|(idx, (&t, &d))| {
                let v = t + alpha * d;
                if allow_negative && idx > 0 { v } else { v.max(0.0) }
            })
            .collect();
        cand[0] = cand[0].max(1e-12);
        if allow_negative && !v_is_well_conditioned_spd(plan, &cand, 1e-4) {
            alpha *= 0.5;
            continue;
        }
        if let Ok((cand_ll, cand_quad)) = multi_vc_eval_ll_only(x, y, plan, &cand)
            && cand_ll >= st.ll - 1e-13
        {
            let c_scale = cand_quad / n_minus_p;
            let mut chosen = cand.clone();
            let mut chosen_ll = cand_ll;
            if c_scale.is_finite() && c_scale > 1e-12 {
                let mut cand_r: Vec<f64> = cand.iter().map(|&v| v * c_scale).collect();
                cand_r[0] = cand_r[0].max(1e-12);
                if (!allow_negative || v_is_well_conditioned_spd(plan, &cand_r, 1e-4))
                    && let Ok((rescaled_ll, _)) = multi_vc_eval_ll_only(x, y, plan, &cand_r)
                    && rescaled_ll > chosen_ll
                {
                    chosen = cand_r;
                    chosen_ll = rescaled_ll;
                }
            }
            let max_delta = theta.iter().zip(chosen.iter()).map(|(&a, &b)| (a - b).abs()).fold(0.0_f64, f64::max);
            let improved = chosen_ll > st.ll + 1e-13;
            theta.copy_from_slice(&chosen);
            return Ok((max_delta < 1e-11 && !improved, true));
        }
        alpha *= 0.5;
    }

    if allow_negative {
        *cached_state = Some(eval);
        return Ok((true, true));
    }

    // Backtracking failed: take one guaranteed-monotone EM step.
    let em_next = multi_vc_em_step(st, plan, dofs, theta, false);
    let max_delta = theta.iter().zip(em_next.iter()).map(|(&a, &b)| (a - b).abs()).fold(0.0_f64, f64::max);
    theta.copy_from_slice(&em_next);
    Ok((max_delta < 1e-11, false))
}

/// Fit a multi-variance-component linear mixed model `V = sigma_e^2 I + sum_k sigma_k^2 G_k`
/// via EM warm-start followed by projected Average-Information REML (Gilmour, Thompson & Cullis,
/// 1995), with genuine Fai & Cornelius (1996) Satterthwaite and Kenward & Roger (1997) fixed-effect
/// inference across all `(r + 1)` variance components.
pub fn fit_multi_vc_reml(
    x: &DenseMatrix,
    y: &[f64],
    random_effects: &[(&str, DenseMatrix, usize)],
    terms: &[(&str, usize, usize)],
) -> Result<MultiVcRemlResult, StatsError> {
    fit_multi_vc_reml_with_policy_and_core(x, y, random_effects, terms, MixedModelDfMethod::KenwardRoger, RemlZeroVariancePolicy::BoundAtZero)
        .map(|(res, _)| res)
}

/// Variant of [`fit_multi_vc_reml`] selecting Kenward–Roger vs Fai–Cornelius Satterthwaite fixed-effect inference.
pub fn fit_multi_vc_reml_with_df_method(
    x: &DenseMatrix,
    y: &[f64],
    random_effects: &[(&str, DenseMatrix, usize)],
    terms: &[(&str, usize, usize)],
    df_method: MixedModelDfMethod,
) -> Result<MultiVcRemlResult, StatsError> {
    fit_multi_vc_reml_with_policy_and_core(x, y, random_effects, terms, df_method, RemlZeroVariancePolicy::BoundAtZero).map(|(res, _)| res)
}

/// Variant of [`fit_multi_vc_reml`] selecting both denominator *df* method and zero/negative
/// variance-component boundary policy.
pub fn fit_multi_vc_reml_with_policy(
    x: &DenseMatrix,
    y: &[f64],
    random_effects: &[(&str, DenseMatrix, usize)],
    terms: &[(&str, usize, usize)],
    df_method: MixedModelDfMethod,
    policy: RemlZeroVariancePolicy,
) -> Result<MultiVcRemlResult, StatsError> {
    fit_multi_vc_reml_with_policy_and_core(x, y, random_effects, terms, df_method, policy).map(|(res, _)| res)
}

pub(crate) fn fit_multi_vc_reml_with_policy_and_core(
    x: &DenseMatrix,
    y: &[f64],
    random_effects: &[(&str, DenseMatrix, usize)],
    terms: &[(&str, usize, usize)],
    df_method: MixedModelDfMethod,
    policy: RemlZeroVariancePolicy,
) -> Result<(MultiVcRemlResult, RemlContrastCore), StatsError> {
    let n = x.nrows();
    let p = x.ncols();
    if y.len() != n {
        return Err(StatsError::DimensionMismatch { expected: n, actual: y.len() });
    }
    if !x.all_finite() {
        return Err(StatsError::Math(curvebook_math::MathError::DomainError { name: "x", value: f64::NAN }));
    }
    validate_finite_slice(y)?;
    for &(_, start, len) in terms {
        if start > p || start.checked_add(len).is_none_or(|end| end > p) {
            return Err(StatsError::InvalidParameter { name: "terms", value: start as f64 });
        }
    }
    let (x_red, reduced_terms, col_map, p_eff) = unstructured_reduce_design(x, terms)?;
    if n <= p_eff {
        return Err(StatsError::InsufficientSampleSize { context: "multi-VC REML model", required: p_eff + 1, actual: n });
    }
    let n_minus_p = (n - p_eff) as f64;
    let n_vc = 1 + random_effects.len();
    let mut gs = Vec::with_capacity(n_vc);
    let mut dofs = Vec::with_capacity(n_vc);
    let mut names = Vec::with_capacity(random_effects.len());
    gs.push(DenseMatrix::identity(n)?);
    dofs.push(n as f64);
    for (name, g_mat, rank_c) in random_effects {
        if g_mat.nrows() != n || g_mat.ncols() != n {
            return Err(StatsError::DimensionMismatch { expected: n, actual: g_mat.nrows().min(g_mat.ncols()) });
        }
        if !g_mat.all_finite() {
            return Err(StatsError::Math(curvebook_math::MathError::DomainError { name: "random_effects", value: f64::NAN }));
        }
        gs.push(g_mat.clone());
        dofs.push((*rank_c).max(1) as f64);
        names.push((*name).to_owned());
    }

    let prep_y = prepare_reml_y(&x_red, y, &reduced_terms)?;
    if prep_y.is_zero_variance {
        let ((fixed_terms, satterthwaite_df, kenward_roger_df), core) =
            build_zero_variance_reml_terms(&x_red, &prep_y, &reduced_terms, col_map, n_minus_p, df_method)?;
        let res = MultiVcRemlResult {
            variance_components: names.into_iter().map(|nm| (nm, 0.0)).collect(),
            sigma2_error: 0.0,
            reml_log_lik: f64::NAN,
            aic: f64::NAN,
            bic: f64::NAN,
            fixed_terms,
            satterthwaite_df,
            kenward_roger_df,
            converged: true,
            at_boundary: true,
        };
        return Ok((res, core));
    }
    let y_scale = prep_y.y_scale;
    let y_scaled = prep_y.y_scaled;
    let y_shift = prep_y.y_shift;

    let plan = MultiVcPlan::build(n, &gs, true);

    let allow_negative = policy == RemlZeroVariancePolicy::Unbounded;
    let var0 = solve_linear_least_squares(&x_red, &y_scaled).map_or(1.0, |(sol, _)| (sol.rss / n_minus_p).max(1e-6));
    let mut theta = if allow_negative {
        let mut t = vec![0.0_f64; n_vc];
        t[0] = var0.max(1e-8);
        t
    } else {
        vec![(var0 / (n_vc as f64)).max(1e-8); n_vc]
    };
    if !allow_negative {
        for _ in 0..25 {
            if let Ok(eval) = multi_vc_eval_state(&x_red, &y_scaled, &plan, &theta) {
                theta = multi_vc_em_step(&eval.state, &plan, &dofs, &theta, true);
            } else {
                break;
            }
        }
    }
    let mut loop_converged = false;
    let mut cached_state: Option<MultiVcEvalWithBlocks> = None;
    for _ in 0..80 {
        let (step_conv, used_ai) = multi_vc_ai_step(
            &MultiVcModelRef { x: &x_red, y: &y_scaled, plan: &plan, dofs: &dofs },
            &mut theta,
            n_minus_p,
            allow_negative,
            &mut cached_state,
        )?;
        if step_conv {
            let eval_chk = match cached_state.take() {
                Some(s) => s,
                None => multi_vc_eval_state(&x_red, &y_scaled, &plan, &theta)?,
            };
            let max_g = (0..n_vc)
                .filter(|&k| allow_negative || theta[k] > 1e-11 || eval_chk.state.score[k] > 1e-9)
                .map(|k| eval_chk.state.score[k].abs())
                .fold(0.0_f64, f64::max);
            if max_g.is_finite() && max_g < 1e-5 {
                cached_state = Some(eval_chk);
                loop_converged = true;
                break;
            }
            if used_ai && !allow_negative {
                // Stalled AI backtrack away from stationarity: advance with a monotone EM step.
                let em_next = multi_vc_em_step(&eval_chk.state, &plan, &dofs, &theta, false);
                theta.copy_from_slice(&em_next);
            } else if allow_negative {
                cached_state = Some(eval_chk);
                break;
            } else {
                cached_state = Some(eval_chk);
            }
        }
    }

    // DropZeroRandomTerm: if any random VC converged at zero, drop those random terms and refit.
    if policy == RemlZeroVariancePolicy::DropZeroRandomTerm && !random_effects.is_empty() {
        let kept_indices: Vec<usize> = (0..random_effects.len()).filter(|&idx| theta[1 + idx] > 1e-11).collect();
        if kept_indices.len() < random_effects.len() {
            if kept_indices.is_empty() {
                return fit_multi_vc_ols_fallback(MultiVcOlsFallbackCtx {
                    x_red: &x_red,
                    y_scaled: &y_scaled,
                    y_scale,
                    y_shift,
                    names: &names,
                    reduced_terms: &reduced_terms,
                    col_map,
                    n_minus_p,
                    df_method,
                });
            }
            let reduced_re: Vec<(&str, DenseMatrix, usize)> = kept_indices.iter().map(|&i| random_effects[i].clone()).collect();
            let (mut sub_res, sub_core) =
                fit_multi_vc_reml_with_policy_and_core(x, y, &reduced_re, terms, df_method, RemlZeroVariancePolicy::DropZeroRandomTerm)?;
            let mut full_vcs = vec![0.0_f64; random_effects.len()];
            for (pos, &orig_idx) in kept_indices.iter().enumerate() {
                if let Some(&(_, v)) = sub_res.variance_components.get(pos) {
                    full_vcs[orig_idx] = v;
                }
            }
            sub_res.variance_components = names.into_iter().zip(full_vcs).collect();
            sub_res.at_boundary = true;
            return Ok((sub_res, sub_core));
        }
    }

    // LegacyFallback: if any random VC hit zero boundary, fall back to ordinary OLS fixed-effects ANOVA.
    if policy == RemlZeroVariancePolicy::LegacyFallback && theta.iter().skip(1).any(|&v| v <= 1e-11) {
        return fit_multi_vc_ols_fallback(MultiVcOlsFallbackCtx {
            x_red: &x_red,
            y_scaled: &y_scaled,
            y_scale,
            y_shift,
            names: &names,
            reduced_terms: &reduced_terms,
            col_map,
            n_minus_p,
            df_method,
        });
    }

    let eval = match cached_state {
        Some(s) => s,
        None => multi_vc_eval_state(&x_red, &y_scaled, &plan, &theta)?,
    };
    let st = eval.state;
    let vi_blocks = eval.vi_blocks;
    let max_active_grad =
        (0..n_vc).filter(|&k| allow_negative || theta[k] > 1e-11 || st.score[k] > 1e-9).map(|k| st.score[k].abs()).fold(0.0_f64, f64::max);
    let converged = st.ll.is_finite() && max_active_grad.is_finite() && (loop_converged || max_active_grad < 1e-9);
    let at_boundary = !allow_negative && theta.iter().any(|&v| v <= 1e-11);

    let mut ie_data = vec![0.0_f64; n_vc * n_vc];
    let mut m_mats = Vec::with_capacity(n_vc);
    let xt_vi = xt_mul_block_sym(&x_red, &plan, &vi_blocks)?;
    let vi_x = xt_vi.transpose();
    for sg in &plan.sparse_gs {
        m_mats.push(symmetrize_dense(&sg.right_mul_dense(&xt_vi)?.matmul(&vi_x)?)?);
    }
    let mut q_mats = vec![Vec::with_capacity(n_vc); n_vc];
    let mut pg_mats = Vec::with_capacity(n_vc);
    for (r, sgr) in plan.sparse_gs.iter().enumerate() {
        pg_mats.push(sgr.right_mul_dense(&st.p_mat)?);
        let xt_vi_gr = sgr.right_mul_dense(&xt_vi)?;
        let xt_vi_gr_vi = dense_mul_block_sym(&xt_vi_gr, &plan, &vi_blocks)?;
        for sgs in &plan.sparse_gs {
            q_mats[r].push(sgs.right_mul_dense(&xt_vi_gr_vi)?.matmul(&vi_x)?);
        }
    }
    for r in 0..n_vc {
        for s in r..n_vc {
            let ie_rs = 0.5 * trace_product(&pg_mats[r], &pg_mats[s]);
            ie_data[r * n_vc + s] = ie_rs;
            ie_data[s * n_vc + r] = ie_rs;
        }
    }
    let fisher = OwnedRemlFisherMats {
        info_e: DenseMatrix::from_row_major(n_vc, n_vc, ie_data)?,
        w_info_inv: None,
        m_mats,
        q_term: RemlFisherQ::Grid(q_mats),
    };
    let sigma2_error = theta[0] * y_scale * y_scale;
    let ((mut fixed_terms, satterthwaite_df, kenward_roger_df), mut core) =
        eval_reml_wald_terms_for_df(&st.phi, &st.beta, theta[0], &fisher, &reduced_terms, n_minus_p, df_method)?;
    core.y_scale = y_scale;
    core.col_map = col_map;
    if y_shift != 0.0 {
        core.restore_intercept(y_shift);
    }
    for term in &mut fixed_terms {
        if let Some(f_val) = term.f_statistic {
            let ms = f_val * sigma2_error;
            term.ms = ms;
            term.ss = ms * term.df;
        }
    }
    let variance_components = names.into_iter().zip(theta.iter().skip(1).map(|&v| v * y_scale * y_scale)).collect();
    let reml_log_lik = st.ll - n_minus_p * y_scale.ln();
    let (aic, bic) = reml_aic_bic(reml_log_lik, n_minus_p, p_eff, n_vc);

    let res = MultiVcRemlResult {
        variance_components,
        sigma2_error,
        reml_log_lik,
        aic,
        bic,
        fixed_terms,
        satterthwaite_df,
        kenward_roger_df,
        converged,
        at_boundary,
    };
    Ok((res, core))
}

struct MultiVcOlsFallbackCtx<'a> {
    x_red: &'a DenseMatrix,
    y_scaled: &'a [f64],
    y_scale: f64,
    y_shift: f64,
    names: &'a [String],
    reduced_terms: &'a [RemlTermContrast],
    col_map: Vec<Option<usize>>,
    n_minus_p: f64,
    df_method: MixedModelDfMethod,
}

fn fit_multi_vc_ols_fallback(ctx: MultiVcOlsFallbackCtx<'_>) -> Result<(MultiVcRemlResult, RemlContrastCore), StatsError> {
    let MultiVcOlsFallbackCtx { x_red, y_scaled, y_scale, y_shift, names, reduced_terms, col_map, n_minus_p, df_method } = ctx;
    let n = x_red.nrows();
    let id_n = DenseMatrix::identity(n)?;
    let plan = MultiVcPlan::build(n, &[id_n], true);
    let (sol, _) = solve_linear_least_squares(x_red, y_scaled)?;
    if !sol.rss.is_finite() || sol.rss <= 0.0 {
        let prep_y = super::PreparedRemlY { y_scaled: y_scaled.to_vec(), y_scale, y_shift, is_zero_variance: true, constant_level: None };
        let ((fixed_terms, satterthwaite_df, kenward_roger_df), core) =
            build_zero_variance_reml_terms(x_red, &prep_y, reduced_terms, col_map, n_minus_p, df_method)?;
        let res = MultiVcRemlResult {
            variance_components: names.iter().map(|nm| (nm.clone(), 0.0_f64)).collect(),
            sigma2_error: 0.0,
            reml_log_lik: f64::NAN,
            aic: f64::NAN,
            bic: f64::NAN,
            fixed_terms,
            satterthwaite_df,
            kenward_roger_df,
            converged: true,
            at_boundary: true,
        };
        return Ok((res, core));
    }
    let sigma2_e_scaled = sol.rss / n_minus_p;
    let st = multi_vc_eval_state(x_red, y_scaled, &plan, &[sigma2_e_scaled])?.state;
    let fisher = OwnedRemlFisherMats { info_e: DenseMatrix::zeros(0, 0)?, w_info_inv: None, m_mats: Vec::new(), q_term: RemlFisherQ::None };
    let sigma2_error = sigma2_e_scaled * y_scale * y_scale;
    let ((mut fixed_terms, satterthwaite_df, kenward_roger_df), mut core) =
        eval_reml_wald_terms_for_df(&st.phi, &st.beta, sigma2_e_scaled, &fisher, reduced_terms, n_minus_p, df_method)?;
    core.y_scale = y_scale;
    core.col_map = col_map;
    if y_shift != 0.0 {
        core.restore_intercept(y_shift);
    }
    for term in &mut fixed_terms {
        if let Some(f_val) = term.f_statistic {
            let ms = f_val * sigma2_error;
            term.ms = ms;
            term.ss = ms * term.df;
        }
    }
    let variance_components = names.iter().map(|nm| (nm.clone(), 0.0_f64)).collect();
    let reml_log_lik = st.ll - n_minus_p * y_scale.ln();
    let (aic, bic) = reml_aic_bic(reml_log_lik, n_minus_p, x_red.ncols(), 1);
    let res = MultiVcRemlResult {
        variance_components,
        sigma2_error,
        reml_log_lik,
        aic,
        bic,
        fixed_terms,
        satterthwaite_df,
        kenward_roger_df,
        converged: true,
        at_boundary: true,
    };
    Ok((res, core))
}
