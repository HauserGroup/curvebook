//! Pairwise correlations (Pearson *r* with Fisher-*z* CI, Spearman *rho*, Kendall *tau_b*) and
//! correlation matrices with Benjamini–Hochberg FDR multiplicity adjustment.
//!
//! References:
//! - Pearson, K. (1896). Mathematical contributions to the theory of evolution. III. Regression,
//!   heredity, and panmixia. *Philosophical Transactions of the Royal Society A*, 187, 253-318.
//!   `doi:10.1098/rsta.1896.0007`.
//! - Fisher, R. A. (1921). On the "probable error" of a coefficient of correlation deduced from a
//!   small sample. *Metron*, 1, 3-32.
//! - Spearman, C. (1904). The proof and measurement of association between two things. *American
//!   Journal of Psychology*, 15(1), 72-101. `doi:10.2307/1412159`.
//! - Kendall, M. G. (1938). A new measure of rank correlation. *Biometrika*, 30(1-2), 81-93.
//!   `doi:10.1093/biomet/30.1-2.81`.
//! - Kendall, M. G. (1945). The treatment of ties in ranking problems. *Biometrika*, 33(3), 239-251.
//!   `doi:10.1093/biomet/33.3.239`.
//! - Knight, W. R. (1966). A computer method for calculating Kendall's tau with ungrouped data.
//!   *Journal of the American Statistical Association*, 61(314), 436-439.
//!   `doi:10.1080/01621459.1966.10480879`.
//! - Benjamini, Y., & Hochberg, Y. (1995). Controlling the false discovery rate: A practical and
//!   powerful approach to multiple testing. *Journal of the Royal Statistical Society B*, 57(1),
//!   289-300.

use std::sync::atomic::{AtomicBool, Ordering};

use curvebook_doc::CorrelationMethod;
use curvebook_math::ConfidenceLevel;
use curvebook_math::SafeClamp;
use curvebook_math::dist::{norm_two_sided_isf, norm_two_sided_p, student_t_two_sided_p};
use curvebook_math::special::ln_gamma;
use curvebook_math::sum::pearson_r;

use super::types::{CorrelationMatrixResult, CorrelationPairResult};
use crate::CancellableStatsError;
use crate::common::{rank_with_ties, validate_finite_slice};
use crate::error::StatsError;
use crate::multiplicity::adjust_benjamini_hochberg;

/// Pearson product-moment correlation with Fisher-*z* confidence interval and exact *t*-test *p*.
///
/// Pearson (1896) *r*; *t* = `r sqrt((n - 2) / (1 - r^2))` on `n - 2` df; CI from Fisher's (1921)
/// `z = atanh(r)` with standard error `1 / sqrt(n - 3)`.
pub fn pearson_correlation(x: &[f64], y: &[f64], confidence: ConfidenceLevel) -> Result<CorrelationPairResult, StatsError> {
    if x.len() != y.len() {
        return Err(StatsError::DimensionMismatch { expected: x.len(), actual: y.len() });
    }
    let n = x.len();
    if n < 3 {
        return Err(StatsError::InsufficientSampleSize { context: "Pearson correlation", required: 3, actual: n });
    }
    let r = pearson_r(x, y)?;
    let df = (n - 2) as f64;
    let (t_stat, p_val) = if (1.0 - r * r).abs() <= 1e-15 {
        (if r >= 0.0 { f64::INFINITY } else { f64::NEG_INFINITY }, 0.0)
    } else {
        let t = r * (df / (1.0 - r * r)).sqrt();
        (t, student_t_two_sided_p(t, df)?)
    };

    let ci = if n >= 4 && r.abs() < 1.0 - 1e-12 {
        let z_r = r.atanh();
        let se_z = 1.0 / ((n - 3) as f64).sqrt();
        let z_crit = norm_two_sided_isf(confidence.alpha())?;
        Some(((z_r - z_crit * se_z).tanh(), (z_r + z_crit * se_z).tanh()))
    } else {
        None
    };

    Ok(CorrelationPairResult { r, r_squared: r * r, ci, statistic: t_stat, df: Some(df), p_value: p_val, n, exact_p_used: None })
}

/// Maximum sample size for exact multiset permutation *p*-values on Spearman rank correlation.
const EXACT_SPEARMAN_MAX_N: usize = 9;

fn build_rank_multiset(cy: &[f64]) -> Vec<(f64, usize)> {
    let mut sorted = cy.to_vec();
    sorted.sort_by(f64::total_cmp);
    let mut groups: Vec<(f64, usize)> = Vec::new();
    for v in sorted {
        if let Some((last_v, cnt)) = groups.last_mut()
            && (v - *last_v).abs() <= 1e-12
        {
            *cnt += 1;
        } else {
            groups.push((v, 1));
        }
    }
    groups
}

fn count_spearman_extreme_perms(cx: &[f64], groups: &mut [(f64, usize)], pos: usize, acc: f64, obs_abs: f64, hits: &mut u64, total: &mut u64) {
    if pos == cx.len() {
        *total += 1;
        if acc.abs() >= obs_abs - 1e-11 {
            *hits += 1;
        }
        return;
    }
    let xi = cx[pos];
    for idx in 0..groups.len() {
        if groups[idx].1 > 0 {
            let val = groups[idx].0;
            groups[idx].1 -= 1;
            count_spearman_extreme_perms(cx, groups, pos + 1, acc + xi * val, obs_abs, hits, total);
            groups[idx].1 += 1;
        }
    }
}

fn spearman_two_sided_p(rx: &[f64], ry: &[f64], rho: f64) -> Result<(f64, bool), StatsError> {
    let n = rx.len();
    let mean_r = 0.5 * ((n + 1) as f64);
    let cx: Vec<f64> = rx.iter().map(|&v| v - mean_r).collect();
    let cy: Vec<f64> = ry.iter().map(|&v| v - mean_r).collect();

    if n <= EXACT_SPEARMAN_MAX_N {
        let obs_abs = cx.iter().zip(cy.iter()).map(|(&a, &b)| a * b).sum::<f64>().abs();
        let mut groups = build_rank_multiset(&cy);
        let mut hits = 0_u64;
        let mut total = 0_u64;
        count_spearman_extreme_perms(&cx, &mut groups, 0, 0.0, obs_abs, &mut hits, &mut total);
        let p = if total > 0 { ((hits as f64) / (total as f64)).clamp_or_lo(0.0, 1.0) } else { 1.0 };
        return Ok((p, true));
    }

    if (1.0 - rho * rho).abs() <= 1e-12 {
        // Exact permutation probability of achieving |rho| = 1 over distinct multiset orderings
        // equals (# extreme unit orderings) / (n! / prod t_k!), where +1 occurs once and -1 occurs
        // at most once iff centered sorted ranks match negated reversed sorted ranks.
        let groups = build_rank_multiset(&cy);
        let mut cx_sorted = cx;
        cx_sorted.sort_by(f64::total_cmp);
        let mut cy_sorted = cy;
        cy_sorted.sort_by(f64::total_cmp);
        let can_pos = cx_sorted.iter().zip(cy_sorted.iter()).all(|(&a, &b)| (a - b).abs() <= 1e-11);
        let can_neg = cx_sorted.iter().zip(cy_sorted.iter().rev()).all(|(&a, &b)| (a + b).abs() <= 1e-11);
        let log_n_fact = ln_gamma((n + 1) as f64)?;
        let mut log_tie_denom = 0.0_f64;
        for &(_, cnt) in &groups {
            log_tie_denom += ln_gamma((cnt + 1) as f64)?;
        }
        let log_total = log_n_fact - log_tie_denom;
        let hits = (usize::from(can_pos) + usize::from(can_neg)).max(1) as f64;
        return Ok(((hits * (-log_total).exp()).clamp_or_lo(0.0, 1.0), true));
    }

    let df = (n - 2) as f64;
    let t = rho * (df / (1.0 - rho * rho)).sqrt();
    Ok((student_t_two_sided_p(t, df)?, false))
}

fn spearman_from_ranks(rx: &[f64], ry: &[f64]) -> Result<CorrelationPairResult, StatsError> {
    let n = rx.len();
    let rho = pearson_r(rx, ry)?;
    let df = (n - 2) as f64;
    let t_stat = if (1.0 - rho * rho).abs() <= 1e-15 {
        if rho >= 0.0 { f64::INFINITY } else { f64::NEG_INFINITY }
    } else {
        rho * (df / (1.0 - rho * rho)).sqrt()
    };
    let (p_val, exact_p_used) = spearman_two_sided_p(rx, ry, rho)?;
    Ok(CorrelationPairResult {
        r: rho,
        r_squared: rho * rho,
        ci: None,
        statistic: t_stat,
        df: Some(df),
        p_value: p_val,
        n,
        exact_p_used: Some(exact_p_used),
    })
}

/// Spearman rank-order correlation (`O(n log n)` with exact average tie handling).
///
/// Spearman (1904) *rho* computed as the Pearson correlation of mid-ranks. Exact two-sided
/// permutation *P*-values are evaluated for `n <= 9` (and for `|rho| = 1` at any `n`); larger
/// samples with `|rho| < 1` use the Student *t* approximation on `n - 2` df.
pub fn spearman_correlation(x: &[f64], y: &[f64]) -> Result<CorrelationPairResult, StatsError> {
    if x.len() != y.len() {
        return Err(StatsError::DimensionMismatch { expected: x.len(), actual: y.len() });
    }
    let n = x.len();
    if n < 3 {
        return Err(StatsError::InsufficientSampleSize { context: "Spearman correlation", required: 3, actual: n });
    }
    let rx = rank_with_ties(x)?.ranks;
    let ry = rank_with_ties(y)?.ranks;
    spearman_from_ranks(&rx, &ry)
}

fn merge_count_inversions(vals: &mut [f64], buf: &mut [f64]) -> u128 {
    let n = vals.len();
    if n <= 1 {
        return 0;
    }
    let mid = n / 2;
    let mut swaps = merge_count_inversions(&mut vals[..mid], &mut buf[..mid]) + merge_count_inversions(&mut vals[mid..], &mut buf[mid..]);
    let (left, right) = vals.split_at(mid);
    let (mut li, mut ri, mut oi) = (0_usize, 0_usize, 0_usize);
    while li < left.len() && ri < right.len() {
        if left[li] <= right[ri] {
            buf[oi] = left[li];
            li += 1;
        } else {
            buf[oi] = right[ri];
            ri += 1;
            swaps += (left.len() - li) as u128;
        }
        oi += 1;
    }
    if li < left.len() {
        buf[oi..n].copy_from_slice(&left[li..]);
    } else if ri < right.len() {
        buf[oi..n].copy_from_slice(&right[ri..]);
    }
    vals.copy_from_slice(&buf[..n]);
    swaps
}

/// Accumulate `(pair_ties, sum c(c-1)(2c+5), sum c(c-1)(c-2), sum c(c-1))` along a sorted slice.
fn scan_sorted_tie_moments<T>(sorted: &[T], mut eq: impl FnMut(&T, &T) -> bool) -> (u128, f64, f64, f64) {
    let n = sorted.len();
    let mut pair_ties = 0_u128;
    let (mut v_sum, mut t2_sum, mut t1_sum) = (0.0_f64, 0.0_f64, 0.0_f64);
    let mut i = 0_usize;
    while i < n {
        let mut j = i + 1;
        while j < n && eq(&sorted[i], &sorted[j]) {
            j += 1;
        }
        let c = j - i;
        if c >= 2 {
            let cu = c as u128;
            pair_ties += cu * (cu - 1) / 2;
            let cf = c as f64;
            v_sum += cf * (cf - 1.0) * (2.0 * cf + 5.0);
            t2_sum += cf * (cf - 1.0) * (cf - 2.0);
            t1_sum += cf * (cf - 1.0);
        }
        i = j;
    }
    (pair_ties, v_sum, t2_sum, t1_sum)
}

/// Kendall's *tau_b* rank correlation via Knight's (1966) `O(n log n)` merge-sort inversion count
/// with exact joint tie-group accounting and Kendall (1945) / Kendall (1970) variance adjustment.
pub fn kendall_tau_b(x: &[f64], y: &[f64]) -> Result<CorrelationPairResult, StatsError> {
    if x.len() != y.len() {
        return Err(StatsError::DimensionMismatch { expected: x.len(), actual: y.len() });
    }
    validate_finite_slice(x)?;
    validate_finite_slice(y)?;
    let n = x.len();
    if n < 3 {
        return Err(StatsError::InsufficientSampleSize { context: "Kendall tau-b correlation", required: 3, actual: n });
    }

    let mut pairs: Vec<(f64, f64)> =
        x.iter().zip(y.iter()).map(|(&xv, &yv)| (if xv == 0.0 { 0.0 } else { xv }, if yv == 0.0 { 0.0 } else { yv })).collect();
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));

    let (ties_x, vt, t2, t1) = scan_sorted_tie_moments(&pairs, |a, b| a.0 == b.0);
    let (ties_xy, _, _, _) = scan_sorted_tie_moments(&pairs, |a, b| a.0 == b.0 && a.1 == b.1);

    let mut ys: Vec<f64> = pairs.iter().map(|p| p.1).collect();
    let mut buf = vec![0.0_f64; n];
    let discordant = merge_count_inversions(&mut ys, &mut buf);
    let (ties_y, vu, u2, u1) = scan_sorted_tie_moments(&ys, |a, b| *a == *b);

    let nu = n as u128;
    let n0 = nu * (nu - 1) / 2;
    if ties_x >= n0 || ties_y >= n0 {
        return Err(StatsError::ZeroVariance { context: "Kendall tau-b correlation" });
    }
    let denom = (((n0 - ties_x) as f64) * ((n0 - ties_y) as f64)).sqrt();
    if !(denom.is_finite() && denom > 0.0) {
        return Err(StatsError::ZeroVariance { context: "Kendall tau-b correlation" });
    }

    // By inclusion-exclusion on all n*(n-1)/2 pairs:
    // n0 = concordant + discordant + ties_x + ties_y - ties_xy => S = concordant - discordant.
    let s_num = (n0 as i128) - (ties_x as i128) - (ties_y as i128) + (ties_xy as i128) - 2 * (discordant as i128);
    let s_f = s_num as f64;
    let tau = (s_f / denom).clamp_or_lo(-1.0, 1.0);

    // Tie-corrected variance for S = C - D (Kendall 1970).
    let nf = n as f64;
    let v0 = nf * (nf - 1.0) * (2.0 * nf + 5.0);
    let term1 = (v0 - vt - vu) / 18.0;
    let term2 = (t2 * u2) / (9.0 * nf * (nf - 1.0) * (nf - 2.0));
    let term3 = (t1 * u1) / (2.0 * nf * (nf - 1.0));
    let var_s = (term1 + term2 + term3).max(1e-12);
    let z = s_f / var_s.sqrt();
    let p_val = norm_two_sided_p(z);

    Ok(CorrelationPairResult { r: tau, r_squared: tau * tau, ci: None, statistic: z, df: None, p_value: p_val, n, exact_p_used: None })
}

/// Pairwise correlation matrix across columns (using pairwise complete finite observations)
/// with Benjamini–Hochberg FDR *q*-values across the upper triangle.
pub fn correlation_matrix(columns: &[(&str, &[Option<f64>])], spearman: bool) -> Result<CorrelationMatrixResult, StatsError> {
    let method = if spearman { CorrelationMethod::Spearman } else { CorrelationMethod::Pearson };
    correlation_matrix_with_method(columns, method)
}

/// Pairwise correlation matrix across columns using the requested [`CorrelationMethod`]
/// (`Pearson`, `Spearman`, or `KendallTauB`) with Benjamini–Hochberg FDR *q*-values across the
/// upper triangle.
pub fn correlation_matrix_with_method(columns: &[(&str, &[Option<f64>])], method: CorrelationMethod) -> Result<CorrelationMatrixResult, StatsError> {
    match correlation_matrix_with_method_cancellable(columns, method, None) {
        Ok(res) => Ok(res),
        Err(CancellableStatsError::Stats(e)) => Err(e),
        Err(CancellableStatsError::Cancelled) => Err(StatsError::EmptyInput),
    }
}

/// Pairwise correlation matrix across columns using `method` with cooperative cancellation between pairs.
pub(crate) fn correlation_matrix_with_method_cancellable(
    columns: &[(&str, &[Option<f64>])],
    method: CorrelationMethod,
    cancelled: Option<&AtomicBool>,
) -> Result<CorrelationMatrixResult, CancellableStatsError> {
    let p = columns.len();
    if p < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "correlation matrix variables", required: 2, actual: p }.into());
    }
    let mut r_mat = vec![vec![1.0_f64; p]; p];
    let mut p_mat = vec![vec![f64::NAN; p]; p];
    let mut q_mat = vec![vec![f64::NAN; p]; p];
    let mut n_mat = vec![vec![0_usize; p]; p];

    let mut upper_pairs = Vec::new();
    let mut raw_p = Vec::new();
    let mut spearman_exact_count = 0_usize;
    let mut spearman_asymp_count = 0_usize;

    let mut xs = Vec::new();
    let mut ys = Vec::new();
    let mut col_finite_counts = vec![0_usize; p];
    let mut col_ranks: Vec<Option<Vec<f64>>> = vec![None; p];
    for i in 0..p {
        if cancelled.is_some_and(|c| c.load(Ordering::Relaxed)) {
            return Err(CancellableStatsError::Cancelled);
        }
        if method == CorrelationMethod::Spearman {
            xs.clear();
            for &v in columns[i].1 {
                if let Some(fv) = v
                    && fv.is_finite()
                {
                    xs.push(fv);
                }
            }
            col_finite_counts[i] = xs.len();
            n_mat[i][i] = xs.len();
            if xs.len() >= 3 {
                col_ranks[i] = rank_with_ties(&xs).ok().map(|r| r.ranks);
            }
        } else {
            let cnt = columns[i].1.iter().filter(|v| v.is_some_and(f64::is_finite)).count();
            col_finite_counts[i] = cnt;
            n_mat[i][i] = cnt;
        }
    }

    for i in 0..p {
        for j in (i + 1)..p {
            if cancelled.is_some_and(|c| c.load(Ordering::Relaxed)) {
                return Err(CancellableStatsError::Cancelled);
            }
            xs.clear();
            ys.clear();
            for (&a, &b) in columns[i].1.iter().zip(columns[j].1.iter()) {
                if let (Some(av), Some(bv)) = (a, b)
                    && av.is_finite()
                    && bv.is_finite()
                {
                    xs.push(av);
                    ys.push(bv);
                }
            }
            n_mat[i][j] = xs.len();
            n_mat[j][i] = xs.len();
            let res = if xs.len() >= 3 {
                match method {
                    CorrelationMethod::Pearson => pearson_correlation(&xs, &ys, ConfidenceLevel::DEFAULT_95),
                    CorrelationMethod::Spearman => {
                        if xs.len() == col_finite_counts[i]
                            && xs.len() == col_finite_counts[j]
                            && let (Some(rx), Some(ry)) = (&col_ranks[i], &col_ranks[j])
                        {
                            spearman_from_ranks(rx, ry)
                        } else {
                            spearman_correlation(&xs, &ys)
                        }
                    }
                    CorrelationMethod::KendallTauB => kendall_tau_b(&xs, &ys),
                }
            } else {
                Err(StatsError::InsufficientSampleSize { context: "pairwise correlation", required: 3, actual: xs.len() })
            };
            let (r_val, p_val) = match res {
                Ok(c) => {
                    if let Some(exact) = c.exact_p_used {
                        if exact {
                            spearman_exact_count += 1;
                        } else {
                            spearman_asymp_count += 1;
                        }
                    }
                    (c.r, c.p_value)
                }
                Err(_) => (f64::NAN, f64::NAN),
            };
            r_mat[i][j] = r_val;
            r_mat[j][i] = r_val;
            p_mat[i][j] = p_val;
            p_mat[j][i] = p_val;
            upper_pairs.push((i, j));
            raw_p.push(p_val);
        }
    }

    let q_vals = adjust_benjamini_hochberg(&raw_p);
    for (&(i, j), q) in upper_pairs.iter().zip(q_vals) {
        q_mat[i][j] = q;
        q_mat[j][i] = q;
    }

    let p_value_method = match (spearman_exact_count > 0, spearman_asymp_count > 0) {
        (true, false) => Some(curvebook_doc::RuntimePValueMethod::ExactConditionalPermutation),
        (false, true) => Some(curvebook_doc::RuntimePValueMethod::AsymptoticStudentT),
        (true, true) => Some(curvebook_doc::RuntimePValueMethod::MixedExactAndAsymptotic),
        (false, false) => None,
    };

    Ok(CorrelationMatrixResult {
        labels: columns.iter().map(|(l, _)| (*l).to_owned()).collect(),
        r_matrix: r_mat,
        p_matrix: p_mat,
        fdr_q_matrix: q_mat,
        n_matrix: n_mat,
        spearman: method == CorrelationMethod::Spearman,
        method,
        p_value_method,
    })
}

#[cfg(test)]
mod tests {
    use curvebook_doc::CorrelationMethod;

    use super::{correlation_matrix_with_method, kendall_tau_b};
    use crate::error::StatsError;

    /// Cross-validated against R 4.5.2 `cor.test(x, y, method = "kendall", exact = FALSE)`.
    #[test]
    fn d1_oracle_kendall_tau_b_and_matrix_match_r_4_5_2() -> Result<(), Box<dyn std::error::Error>> {
        let oracles = curvebook_testkit::oracle::CaseFile::from_json_str("unit_oracles.json", include_str!("../../tests/oracles/unit_oracles.json"))?;
        let c1_case = oracles.case("kendall_tau_b_tied")?;
        let kx = c1_case.input_f64_vec(&oracles.file, "x")?;
        let ky = c1_case.input_f64_vec(&oracles.file, "y")?;
        let res = kendall_tau_b(&kx, &ky)?;
        oracles.assert_case("kendall_tau_b_tied", &[("tau_b", res.r.into()), ("z", res.statistic.into()), ("p_value", res.p_value.into())]);

        let c2_case = oracles.case("kendall_tau_b_untied")?;
        let kx2 = c2_case.input_f64_vec(&oracles.file, "x")?;
        let ky2 = c2_case.input_f64_vec(&oracles.file, "y")?;
        let res2 = kendall_tau_b(&kx2, &ky2)?;
        oracles.assert_case("kendall_tau_b_untied", &[("tau_b", res2.r.into()), ("z", res2.statistic.into()), ("p_value", res2.p_value.into())]);

        // Constant vector -> ZeroVariance error (and NaN excluded from BH FDR in matrix).
        assert!(matches!(kendall_tau_b(&[3.0, 3.0, 3.0, 3.0], &[1.0, 2.0, 3.0, 4.0]), Err(StatsError::ZeroVariance { .. })));

        let c1: Vec<Option<f64>> = kx.iter().copied().map(Some).collect();
        let c2: Vec<Option<f64>> = ky.iter().copied().map(Some).collect();
        let c3: Vec<Option<f64>> = vec![Some(5.0); kx.len()];
        let mat = correlation_matrix_with_method(&[("X", &c1), ("Y", &c2), ("Const", &c3)], CorrelationMethod::KendallTauB)?;
        assert_eq!(mat.method, CorrelationMethod::KendallTauB);
        assert!(!mat.spearman);
        assert!((mat.r_matrix[0][1] - res.r).abs() < 1e-12);
        assert!(mat.r_matrix[0][2].is_nan());
        assert!(mat.fdr_q_matrix[0][2].is_nan());
        Ok(())
    }
}
