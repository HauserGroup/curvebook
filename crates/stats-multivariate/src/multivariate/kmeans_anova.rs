//! Per-feature descriptive one-way ANOVA summary across *k*-means clusters.
//!
//! # References
//! - Hartigan, J. A. (1975). *Clustering Algorithms*. New York: Wiley (cluster separation ANOVA
//!   summaries; note that *F* statistics computed on data-derived clusters are descriptive rather
//!   than valid post-selection null hypothesis tests — see Gao, Bien & Witten 2024, *JASA*).

use curvebook_math::dist::f_sf;
use curvebook_stats_core::error::StatsError;
use serde::{Deserialize, Serialize};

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
    for (j, label) in var_labels.iter().enumerate() {
        let (mut grand_sum, mut col_min, mut col_max) = (0.0_f64, f64::INFINITY, f64::NEG_INFINITY);
        let mut c_sums = vec![0.0_f64; k];
        let mut c_counts = vec![0_usize; k];
        for (i, row) in rows.iter().enumerate() {
            let v = row[j];
            col_min = col_min.min(v);
            col_max = col_max.max(v);
            grand_sum += v;
            c_sums[assignments[i]] += v;
            c_counts[assignments[i]] += 1;
        }
        let grand_mean = grand_sum / (n as f64);
        let c_means: Vec<f64> = c_sums.iter().zip(c_counts.iter()).map(|(&s, &cnt)| if cnt > 0 { s / (cnt as f64) } else { grand_mean }).collect();
        let data_scale = col_min.abs().max(col_max.abs()).max(1.0);
        let ss_tol = (n as f64) * (16.0 * f64::EPSILON * data_scale).powi(2);
        let (ss_b, ss_w) = if col_min == col_max {
            (0.0, 0.0)
        } else {
            let b: f64 = c_means.iter().zip(c_counts.iter()).map(|(&m, &cnt)| (cnt as f64) * (m - grand_mean).powi(2)).sum();
            let w: f64 = rows.iter().zip(assignments.iter()).map(|(row, &c)| (row[j] - c_means[c]).powi(2)).sum();
            if b <= ss_tol && w <= ss_tol { (0.0, 0.0) } else { (b, w) }
        };
        let (ms_b, ms_w) = (ss_b / df_b, ss_w / df_w);
        let (f_val, p_val) = if ms_w > 0.0 {
            let f = ms_b / ms_w;
            (f, f_sf(f, df_b, df_w)?)
        } else if ms_b > 0.0 {
            (f64::INFINITY, 0.0)
        } else {
            (0.0, 1.0)
        };
        let r2 = if ss_b + ss_w > 0.0 { ss_b / (ss_b + ss_w) } else { 0.0 };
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
