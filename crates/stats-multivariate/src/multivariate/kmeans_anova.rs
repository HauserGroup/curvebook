//! Per-feature descriptive one-way ANOVA summary across *k*-means clusters.
//!
//! # References
//! - Hartigan, J. A. (1975). *Clustering Algorithms*. New York: Wiley (cluster separation ANOVA
//!   summaries; note that *F* statistics computed on data-derived clusters are descriptive rather
//!   than valid post-selection null hypothesis tests — see Gao, Bien & Witten 2024, *JASA*).

use curvebook_math::SafeClamp;
use curvebook_math::dist::f_sf;
use curvebook_math::sum::{SummaryMoments, varies_only_by_rounding};
use curvebook_stats_core::error::StatsError;
use serde::{Deserialize, Serialize};

fn pow2_scale_for_max(max_abs: f64) -> (f64, f64) {
    if !max_abs.is_finite() || max_abs <= 0.0 || (1.0e-120..=1.0e120).contains(&max_abs) {
        return (1.0, 1.0);
    }
    let exp_bits = ((max_abs.to_bits() >> 52) & 0x7ff) as i32;
    let unbiased = (exp_bits - 1023).clamp_or_lo(-900, 900);
    let scale = f64::from_bits(((unbiased + 1023) as u64) << 52);
    let inv_scale = f64::from_bits(((-unbiased + 1023) as u64) << 52);
    (scale, inv_scale)
}

/// Per-feature one-way ANOVA summary across *k*-means clusters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KMeansFeatureAnovaRow {
    /// Feature variable label.
    pub variable: String,
    /// Between-cluster sum of squares.
    pub ss_between: f64,
    /// Between-cluster degrees of freedom `k - 1`.
    pub df_between: f64,
    /// Between-cluster mean square.
    pub ms_between: f64,
    /// Within-cluster residual sum of squares.
    pub ss_within: f64,
    /// Within-cluster degrees of freedom `n - k`.
    pub df_within: f64,
    /// Within-cluster mean square.
    pub ms_within: f64,
    /// One-way ANOVA *F* statistic `ms_between / ms_within` (descriptive only for data-derived clusters).
    pub f_statistic: f64,
    /// Nominal upper-tail *F* *P* value (not a valid post-selection hypothesis test when clusters
    /// were fitted on the same variables).
    pub p_value: f64,
    /// Variance explained `R^2 = ss_between / (ss_between + ss_within)`.
    pub r_squared: f64,
}

/// Compute a feature-by-feature one-way ANOVA summary table across *k*-means clusters.
pub fn kmeans_feature_anova(
    rows: &[Vec<f64>],
    var_labels: &[String],
    assignments: &[usize],
    k: usize,
) -> Result<Vec<KMeansFeatureAnovaRow>, StatsError> {
    let n = rows.len();
    let p = var_labels.len();
    if k < 2 {
        return Err(StatsError::InvalidParameter { name: "k", value: k as f64 });
    }
    if p == 0 {
        return Err(StatsError::EmptyInput);
    }
    if assignments.len() != n {
        return Err(StatsError::DimensionMismatch { expected: n, actual: assignments.len() });
    }
    if n <= k {
        return Err(StatsError::InsufficientSampleSize { context: "k-means cluster ANOVA", required: k + 1, actual: n });
    }
    for row in rows {
        if row.len() != p {
            return Err(StatsError::DimensionMismatch { expected: p, actual: row.len() });
        }
        if let Some(&bad) = row.iter().find(|v| !v.is_finite()) {
            return Err(StatsError::InvalidParameter { name: "kmeans_anova_value", value: bad });
        }
    }
    let mut cluster_counts = vec![0_usize; k];
    for &c in assignments {
        if c >= k {
            return Err(StatsError::InvalidParameter { name: "cluster_assignment", value: c as f64 });
        }
        cluster_counts[c] += 1;
    }
    let populated_clusters = cluster_counts.iter().filter(|&&cnt| cnt > 0).count();
    if populated_clusters < k {
        return Err(StatsError::InsufficientSampleSize {
            context: "k-means cluster ANOVA (non-empty clusters)",
            required: k,
            actual: populated_clusters,
        });
    }
    let df_b = (k - 1) as f64;
    let df_w = (n - k) as f64;
    let mut out = Vec::with_capacity(p);
    let mut col = vec![0.0_f64; n];
    for (j, label) in var_labels.iter().enumerate() {
        for (i, row) in rows.iter().enumerate() {
            col[i] = row[j];
        }
        let (ss_b, ss_w, ms_b, ms_w, f_val, p_val, r2) = if varies_only_by_rounding(&col) {
            (0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0)
        } else {
            let grand_mean = SummaryMoments::from_slice(&col)?.mean;
            let max_dev = col.iter().map(|&v| (v - grand_mean).abs()).fold(0.0_f64, f64::max);
            if max_dev == 0.0 || !max_dev.is_finite() {
                (0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0)
            } else {
                let (scale, inv_scale) = pow2_scale_for_max(max_dev);
                let mut c_sums = vec![0.0_f64; k];
                let mut c_counts = vec![0_usize; k];
                let mut cluster_vals: Vec<Vec<f64>> = vec![Vec::new(); k];
                for (&v, &c) in col.iter().zip(assignments.iter()) {
                    c_sums[c] += (v - grand_mean) * inv_scale;
                    c_counts[c] += 1;
                    cluster_vals[c].push(v);
                }
                let c_means: Vec<f64> = c_sums.iter().zip(c_counts.iter()).map(|(&s, &cnt)| if cnt > 0 { s / (cnt as f64) } else { 0.0 }).collect();
                let b_raw: f64 = c_means.iter().zip(c_counts.iter()).map(|(&m, &cnt)| (cnt as f64) * m * m).sum();
                let mut w_raw = 0.0_f64;
                for vals in &cluster_vals {
                    if vals.len() <= 1 || varies_only_by_rounding(vals) {
                        continue;
                    }
                    let c_mean = SummaryMoments::from_slice(vals)?.mean;
                    for &v in vals {
                        let d = (v - c_mean) * inv_scale;
                        w_raw += d * d;
                    }
                }
                let max_u = max_dev * inv_scale;
                let ss_tol_u = (n as f64) * (16.0 * f64::EPSILON * max_u).powi(2);
                let b_u = if b_raw <= ss_tol_u { 0.0 } else { b_raw };
                let w_u = if w_raw <= ss_tol_u { 0.0 } else { w_raw };
                let (ms_b_u, ms_w_u) = (b_u / df_b, w_u / df_w);
                let (f_val, p_val, r2) = if ms_w_u > 0.0 {
                    let f = ms_b_u / ms_w_u;
                    let r2 = if b_u + w_u > 0.0 { b_u / (b_u + w_u) } else { 0.0 };
                    (f, f_sf(f, df_b, df_w)?, r2)
                } else if ms_b_u > 0.0 {
                    // Zero within-cluster variance across distinct cluster means: F is undefined
                    // rather than emitting F = +Inf, P = 0, R^2 = 1.
                    (f64::NAN, f64::NAN, f64::NAN)
                } else {
                    (0.0, 1.0, 0.0)
                };
                ((b_u * scale) * scale, (w_u * scale) * scale, (ms_b_u * scale) * scale, (ms_w_u * scale) * scale, f_val, p_val, r2)
            }
        };
        out.push(KMeansFeatureAnovaRow {
            variable: label.clone(),
            ss_between: ss_b,
            df_between: df_b,
            ms_between: ms_b,
            ss_within: ss_w,
            df_within: df_w,
            ms_within: ms_w,
            f_statistic: f_val,
            p_value: p_val,
            r_squared: r2,
        });
    }
    Ok(out)
}
