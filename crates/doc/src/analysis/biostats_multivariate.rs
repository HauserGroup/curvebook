//! Multivariate analysis, clustering, PCA, and correlation specifications.

use super::is_default;

/// Pairwise distance metric for hierarchical and multivariate clustering.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum ClusterDistance {
    /// L2 Euclidean distance `sqrt(sum_k (x_{ik} - x_{jk})^2)`.
    #[default]
    #[serde(alias = "euclidean", alias = "l2")]
    Euclidean,
    /// L1 city-block Manhattan distance `sum_k |x_{ik} - x_{jk}|`.
    #[serde(alias = "manhattan", alias = "l1")]
    Manhattan,
    /// Correlation dissimilarity `1 - r_{ij}` based on Pearson's correlation across features.
    #[serde(alias = "pearson", alias = "correlation")]
    Pearson,
    /// Angular cosine dissimilarity `1 - (x_i . x_j) / (||x_i||_2 ||x_j||_2)`.
    #[serde(alias = "cosine")]
    Cosine,
}

/// Agglomerative linkage criterion for hierarchical clustering (Lance & Williams 1967).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum ClusterLinkage {
    /// Ward's minimum within-cluster variance increase (`Delta ESS`; Ward 1963).
    #[default]
    #[serde(alias = "ward", alias = "ward_d2", alias = "ward.d2")]
    Ward,
    /// Farthest-neighbor maximum pairwise inter-cluster distance.
    #[serde(alias = "complete")]
    Complete,
    /// Nearest-neighbor minimum pairwise inter-cluster distance.
    #[serde(alias = "single")]
    Single,
    /// Unweighted Pair Group Method with Arithmetic Mean (`|A| * |B|`-weighted average pairwise distance; Sokal & Michener 1958).
    #[serde(alias = "upgma", alias = "average")]
    Upgma,
    /// Weighted Pair Group Method with Arithmetic Mean (equal `0.5` weight to each merged branch).
    #[serde(alias = "wpgma", alias = "weighted_average")]
    Wpgma,
    /// Squared/Euclidean distance between cluster centroids (UPGMC).
    #[serde(alias = "centroid", alias = "upgmc")]
    Centroid,
    /// Gower's unweighted midpoint centroid linkage (WPGMC; Gower 1967).
    #[serde(alias = "median", alias = "wpgmc")]
    Median,
}

/// Partitioning algorithm for *k*-means clustering inside [`MultivariateSpec::Clustering`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum KMeansAlgorithm {
    /// Classical Lloyd (1982) batch assignment and centroid update iterations (default).
    #[default]
    #[serde(alias = "lloyd")]
    Lloyd,
    /// Hartigan–Wong (1979) live-transfer greedy local search minimizing within-cluster SSE.
    #[serde(alias = "hartigan_wong", alias = "hw")]
    HartiganWong,
    /// MacQueen (1967) incremental online centroid update algorithm.
    #[serde(alias = "macqueen", alias = "mac_queen")]
    MacQueen,
}

/// Clustering orientation for hierarchical clustering inside [`MultivariateSpec::Clustering`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum ClusterDirection {
    /// Cluster rows / observations (default).
    #[default]
    #[serde(alias = "rows")]
    Rows,
    /// Cluster columns / variables.
    #[serde(alias = "columns", alias = "cols")]
    Columns,
    /// Cluster both rows and columns independently (biclustering / clustered heatmap).
    #[serde(alias = "both")]
    Both,
}

/// Component retention criterion for Principal Component Analysis ([`MultivariateSpec::Pca`]).
#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub enum PcaRetentionRule {
    /// Default Kaiser (`lambda > 1` when standardized) or Horn parallel-analysis rule when a seed is provided.
    #[default]
    KaiserOrParallel,
    /// Retain all principal components with eigenvalue strictly greater than the specified threshold.
    EigenvalueCutoff(f64),
    /// Retain an explicit fixed number of leading principal components (`>= 1`).
    FixedCount(usize),
    /// Retain the smallest prefix of components explaining at least the target cumulative variance percentage in `(0, 100]`.
    CumulativeVariancePercent(f64),
    /// Retain every non-trivial principal component.
    SelectAll,
}

/// Correlation coefficient family for [`MultivariateSpec::CorrelationMatrix`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum CorrelationMethod {
    /// Pearson product-moment linear correlation *r* with Fisher-*z* confidence intervals (Pearson 1896).
    #[default]
    #[serde(alias = "pearson")]
    Pearson,
    /// Spearman rank-order correlation *rho* with mid-rank tie handling (Spearman 1904).
    #[serde(alias = "spearman", alias = "spearman_rank")]
    Spearman,
    /// Kendall's *tau_b* rank correlation with tie-adjusted asymptotic normal *p*-value (Kendall 1938, 1945).
    #[serde(alias = "kendall", alias = "kendall_tau_b", alias = "tau_b")]
    KendallTauB,
}

impl CorrelationMethod {
    /// Resolve the active correlation coefficient from the optional [`CorrelationMethod`] override
    /// and the legacy `spearman_rank` boolean (`Some(m)` takes precedence over `spearman_rank`).
    #[must_use]
    pub const fn resolve(spearman_rank: bool, method: Option<Self>) -> Self {
        match method {
            Some(m) => m,
            None => {
                if spearman_rank {
                    Self::Spearman
                } else {
                    Self::Pearson
                }
            }
        }
    }
}

/// Exploratory multivariate analysis or Rubin multiple-imputation specification (`crates/stats::multivariate`).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum MultivariateSpec {
    /// Principal Component Analysis via SVD of the centered (and optionally standardized) data matrix (Jolliffe 2002),
    /// or supervised Principal Component Regression (PCR) when `pcr_outcome_column` is specified.
    Pca {
        /// When `true`, centers and scales each continuous variable to unit variance (correlation-matrix PCA); when `false`, centers only (covariance-matrix PCA).
        standardize: bool,
        /// Optional deterministic PRNG seed enabling Horn (1965) Monte Carlo parallel analysis eigenvalue retention thresholds; `None` uses Kaiser (`lambda > 1`) / cumulative-variance criteria only.
        parallel_analysis_seed: Option<u64>,
        /// Optional zero-based continuous outcome variable column index enabling supervised Principal Component Regression (PCR); `None` runs unsupervised PCA.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pcr_outcome_column: Option<usize>,
        /// Principal component retention rule (`KaiserOrParallel`, `EigenvalueCutoff`, `FixedCount`, `CumulativeVariancePercent`, or `SelectAll`).
        #[serde(default, skip_serializing_if = "is_default")]
        retention_rule: PcaRetentionRule,
        /// When `true`, emits additional diagnostic matrix tabs (standardized data, covariance/correlation, squared cosines, and contributions).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        emit_extra_matrices: bool,
    },
    /// Pairwise correlation matrix across continuous columns (Pearson *r*, Spearman *rho*, or Kendall's *tau_b*) with two-sided *p*-values and BH FDR adjustment.
    CorrelationMatrix {
        /// Legacy flag selecting Spearman rank-order correlation when `method` is `None`.
        #[serde(default)]
        spearman_rank: bool,
        /// Correlation coefficient family (`Pearson`, `Spearman`, or `KendallTauB`); when `None`, falls back to `spearman_rank` for backward compatibility.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        method: Option<CorrelationMethod>,
    },
    /// Agglomerative hierarchical clustering and optional *k*-means++ partitioning with silhouette diagnostics (Arthur & Vassilvitskii 2007; Rousseeuw 1987).
    Clustering {
        /// Optional cluster count `k >= 2` for *k*-means++ partitioning; `None` runs agglomerative hierarchical clustering only.
        k_means_k: Option<usize>,
        /// Observation-to-observation dissimilarity metric for hierarchical clustering.
        #[serde(default)]
        distance: ClusterDistance,
        /// Inter-cluster agglomerative merge criterion.
        #[serde(default)]
        linkage: ClusterLinkage,
        /// Optional upper cluster count `K_max >= 2` for a `k = 2..=K_max` elbow/silhouette sweep; `None` uses the default bounded sweep when applicable.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        k_sweep_max: Option<usize>,
        /// When `true`, evaluates the 17-index consensus optimal-*k* suite (including Tibshirani et al. 2001 Gap statistic) and emits cluster metrics tabs.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        consensus_optimal_k: bool,
        /// Partitioning algorithm used for *k*-means (`Lloyd`, `HartiganWong`, or `MacQueen`).
        #[serde(default, skip_serializing_if = "is_default")]
        kmeans_algorithm: KMeansAlgorithm,
        /// Orientation for hierarchical clustering (`Rows`, `Columns`, or `Both`).
        #[serde(default, skip_serializing_if = "is_default")]
        cluster_direction: ClusterDirection,
        /// Optional dendrogram cut height extracting flat cluster assignments from hierarchical merges.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cut_height: Option<f64>,
        /// When `true`, emits a one-way ANOVA feature-separation summary tab across *k*-means clusters.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        emit_anova_tab: bool,
    },
    /// Chained-equations / predictive-mean-matching Multiple Imputation with Rubin's (1987) pooling rules across `m` completed datasets.
    MultipleImputation {
        /// Number of imputed completed datasets `m >= 2` (commonly `5`–`20`).
        imputations_m: usize,
        /// Number of Gibbs / chained-equations sweep iterations per imputation.
        max_iters: usize,
        /// Deterministic PRNG seed ensuring reproducible imputations.
        seed: u64,
        /// Optional zero-based outcome variable column index for pooled linear regression across the `m` imputations; `None` reports pooled column means/SDs only.
        #[serde(default)]
        response_column: Option<usize>,
        /// Zero-based predictor variable column indices when `response_column` is `Some(_)`.
        #[serde(default)]
        predictor_columns: Vec<usize>,
    },
}
