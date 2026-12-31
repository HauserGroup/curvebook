//! Core data structures and procedure enum for multiple-comparison and FDR adjustments.
//!
//! # References
//!
//! - Hsu, J. C. (1996). *Multiple Comparisons: Theory and Methods*. Chapman & Hall.
//! - Holm, S. (1979). A simple sequentially rejective multiple test procedure. *Scandinavian Journal
//!   of Statistics*, 6(2), 65-70.
//! - Benjamini, Y., & Hochberg, Y. (1995). Controlling the false discovery rate: a practical and
//!   powerful approach to multiple testing. *Journal of the Royal Statistical Society, Series B*,
//!   57(1), 289-300.

use curvebook_doc::{MultiplicityMethod, PairwiseComparisonRecord};
use serde::{Deserialize, Serialize};

/// Unified familywise error-rate and FDR adjustment selector (extends [`MultiplicityMethod`] with
/// standalone Holm–Bonferroni, Fisher LSD, and Newman–Keuls options).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MultiplicityProcedure {
    /// Unadjusted pairwise comparisons without multiplicity control (`adjusted == raw_p`).
    None,
    /// Tukey–Kramer studentized range procedure for unequal or equal sample sizes (FWER; Tukey 1953 / Kramer 1956).
    TukeyKramer,
    /// Dunn–Šidák multiplicative correction `1 - (1 - p)^m` (FWER; Šidák 1967).
    Sidak,
    /// Bonferroni multiplicative correction `min(1, p * m)` (FWER; Dunn 1961).
    Bonferroni,
    /// Holm–Šidák step-down sequential FWER procedure (Holm 1979 / Šidák 1967).
    HolmSidak,
    /// Holm–Bonferroni step-down sequential FWER procedure (Holm 1979).
    HolmBonferroni,
    /// Hochberg step-up sequential FWER procedure valid under independence or positive dependence (Hochberg 1988; Wright 1992; Sarkar & Chang 1997).
    Hochberg,
    /// Hommel closed-testing FWER procedure based on Simes' test, valid under independence or positive dependence (Hommel 1988; Wright 1992; Sarkar 1998).
    Hommel,
    /// Dunnett many-to-one multivariate *t* comparison against `control_column` (FWER; Dunnett 1955).
    Dunnett {
        /// Zero-based group/dataset index designated as the shared control arm.
        control_column: usize,
    },
    /// Dunnett T3 unequal-variance pairwise comparison using Welch *df* and Šidák-adjusted *t* (FWER; Dunnett 1980).
    DunnettT3,
    /// Games–Howell unequal-variance studentized range comparison with Welch–Satterthwaite *df* (FWER; Games & Howell 1976).
    GamesHowell,
    /// Tamhane T2 unequal-variance conservative Šidák-adjusted pairwise *t* test (FWER; Tamhane 1979).
    TamhaneT2,
    /// Dunn nonparametric rank-sum pairwise multiple comparisons following Kruskal–Wallis (Bonferroni-adjusted *z*; Dunn 1964).
    DunnRankSum,
    /// Single-degree-of-freedom polynomial linear-trend contrast across ordered group means (Maxwell & Delaney 2004).
    LinearTrend,
    /// Unprotected Fisher's Least Significant Difference pairwise *t* tests (`raw_p`; Fisher 1935).
    FisherLsd,
    /// Scheffé's simultaneous FWER procedure across all linear contrasts (`sqrt((k - 1) F_{alpha, k-1, df_err})`; Scheffé 1953).
    Scheffe,
    /// Student–Newman–Keuls step-down studentized range comparison (FWER stepwise; Newman 1939 / Keuls 1952).
    NewmanKeuls,
    /// Duncan's new multiple range test using Studentized range critical values with protection levels `alpha_p = 1 - (1 - alpha)^(p - 1)` (Duncan 1955; Kramer 1956 for unequal `n`).
    Duncan,
    /// Benjamini–Hochberg linear step-up FDR procedure producing monotonic *q* values (Benjamini & Hochberg 1995).
    BenjaminiHochbergFdr,
    /// Benjamini–Yekutieli FDR procedure valid under arbitrary dependence via $c(m) = \sum_{i=1}^m 1/i$ (Benjamini & Yekutieli 2001).
    BenjaminiYekutieliFdr,
    /// Two-stage adaptive Benjamini–Krieger–Yekutieli step-up FDR procedure (Benjamini, Krieger & Yekutieli 2006).
    TwoStageBkyFdr,
}

impl MultiplicityProcedure {
    /// Convert a document-layer [`MultiplicityMethod`] specification into a [`MultiplicityProcedure`].
    #[must_use]
    pub fn from_spec(method: MultiplicityMethod) -> Self {
        Self::from(method)
    }
}

impl From<MultiplicityMethod> for MultiplicityProcedure {
    fn from(value: MultiplicityMethod) -> Self {
        match value {
            MultiplicityMethod::None => Self::None,
            MultiplicityMethod::TukeyHsd => Self::TukeyKramer,
            MultiplicityMethod::NewmanKeuls => Self::NewmanKeuls,
            MultiplicityMethod::Duncan => Self::Duncan,
            MultiplicityMethod::Dunnett { control_column } => Self::Dunnett { control_column },
            MultiplicityMethod::Sidak => Self::Sidak,
            MultiplicityMethod::Bonferroni => Self::Bonferroni,
            MultiplicityMethod::HolmSidak => Self::HolmSidak,
            MultiplicityMethod::HolmBonferroni => Self::HolmBonferroni,
            MultiplicityMethod::Hochberg => Self::Hochberg,
            MultiplicityMethod::Hommel => Self::Hommel,
            MultiplicityMethod::FisherLsd => Self::FisherLsd,
            MultiplicityMethod::Scheffe => Self::Scheffe,
            MultiplicityMethod::DunnettT3 => Self::DunnettT3,
            MultiplicityMethod::GamesHowell => Self::GamesHowell,
            MultiplicityMethod::TamhaneT2 => Self::TamhaneT2,
            MultiplicityMethod::DunnRankSum => Self::DunnRankSum,
            MultiplicityMethod::LinearTrend => Self::LinearTrend,
            MultiplicityMethod::BenjaminiHochbergFdr => Self::BenjaminiHochbergFdr,
            MultiplicityMethod::BenjaminiYekutieliFdr => Self::BenjaminiYekutieliFdr,
            MultiplicityMethod::TwoStageBkyFdr => Self::TwoStageBkyFdr,
        }
    }
}

/// Group summary statistics consumed by pairwise comparison engines.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GroupComparisonInput {
    /// Zero-based group or dataset column index.
    pub index: usize,
    /// Human-readable group header label.
    pub label: String,
    /// Group sample size `n_i >= 1` (`f64` to support summarized or fractional effective weight designs).
    pub n: f64,
    /// Sample mean of observations in this group.
    pub mean: f64,
    /// Sample standard deviation (`N - 1` denominator) within this group (`0.0` if `n == 1`).
    pub sd: f64,
}

/// Single detailed pairwise comparison output.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PairwiseComparisonDetail {
    /// Zero-based index of the first group (`A`).
    pub group_a: usize,
    /// Zero-based index of the second group (`B`).
    pub group_b: usize,
    /// Display label of `group_a`.
    pub label_a: String,
    /// Display label of `group_b`.
    pub label_b: String,
    /// Signed difference `mean_a - mean_b` (or `mean_rank_a - mean_rank_b` for rank procedures).
    pub mean_diff: f64,
    /// Standard error of `mean_diff` (pooled MSE or Welch unpooled depending on `MultiplicityProcedure`).
    pub se_diff: f64,
    /// Test statistic (`t`, `q / sqrt(2)`, or Dunn `|z|` depending on procedure).
    pub statistic: f64,
    /// Denominator degrees of freedom (`f64::INFINITY` for asymptotic normal rank tests like Dunn).
    pub df: f64,
    /// Unadjusted two-sided single-contrast *P* value (`NaN` if contrast variance is zero).
    pub raw_p: f64,
    /// Multiplicity-adjusted two-sided *P* value (or FDR-adjusted *q* value when `is_fdr_q == true`) in `[0, 1]`.
    pub adjusted_p_or_q: f64,
    /// True when `adjusted_p_or_q` represents a false discovery rate *q* value; false for FWER-adjusted or raw *P*.
    pub is_fdr_q: bool,
    /// Simultaneous or individual confidence interval `(lower, upper)` for `mean_diff` at configured `ConfidenceLevel`; `None` for rank tests or step-down/FDR methods without simultaneous CIs.
    pub ci: Option<(f64, f64)>,
    /// True when this contrast passes the family significance rule under the chosen procedure and threshold.
    pub significant: bool,
    /// Effective significance `alpha` (or FDR `Q`) used to evaluate `significant` and star formatting (`None` falls back to `ConfidenceLevel::alpha()`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub significance_alpha: Option<f64>,
}

/// Numeric payload fields shared across pairwise comparison constructors.
pub struct ContrastDetailFields {
    /// Difference between group means (`mean_a - mean_b`).
    pub mean_diff: f64,
    /// Standard error of the mean difference.
    pub se_diff: f64,
    /// Test statistic (`t`, `q`, or `z`).
    pub statistic: f64,
    /// Degrees of freedom (`INFINITY` for normal approximations).
    pub df: f64,
    /// Unadjusted two-sided *P* value.
    pub raw_p: f64,
    /// Multiplicity-adjusted *P* value or FDR *q* value.
    pub adjusted_p_or_q: f64,
    /// True when `adjusted_p_or_q` is an FDR *q* value rather than an FWER-adjusted *P* value.
    pub is_fdr_q: bool,
    /// Optional confidence interval `(lower, upper)` for `mean_diff`.
    pub ci: Option<(f64, f64)>,
}

impl PairwiseComparisonDetail {
    /// Construct a [`PairwiseComparisonDetail`] with `significant` evaluated against `threshold`.
    #[must_use]
    pub fn from_contrast(
        group_a: usize,
        group_b: usize,
        label_a: impl Into<String>,
        label_b: impl Into<String>,
        stats: ContrastDetailFields,
        threshold: f64,
    ) -> Self {
        Self {
            group_a,
            group_b,
            label_a: label_a.into(),
            label_b: label_b.into(),
            mean_diff: stats.mean_diff,
            se_diff: stats.se_diff,
            statistic: stats.statistic,
            df: stats.df,
            raw_p: stats.raw_p,
            adjusted_p_or_q: stats.adjusted_p_or_q,
            is_fdr_q: stats.is_fdr_q,
            ci: stats.ci,
            significant: threshold.is_finite() && stats.adjusted_p_or_q.is_finite() && stats.adjusted_p_or_q <= threshold,
            significance_alpha: threshold.is_finite().then_some(threshold),
        }
    }

    /// Convert to [`PairwiseComparisonRecord`] for [`curvebook_doc::ResultSheet`] without
    /// declaring interval coverage.
    #[must_use]
    pub fn to_record(&self) -> PairwiseComparisonRecord {
        self.to_record_with_coverage(None)
    }

    /// Convert to [`PairwiseComparisonRecord`] carrying the producing procedure's exact
    /// confidence interval, standard error, and [`curvebook_doc::IntervalCoverage`].
    #[must_use]
    pub fn to_record_with_coverage(&self, coverage: Option<curvebook_doc::IntervalCoverage>) -> PairwiseComparisonRecord {
        let (ci_lower, ci_upper) = match self.ci {
            Some((lo, hi)) if lo.is_finite() && hi.is_finite() => (Some(lo), Some(hi)),
            _ => (None, None),
        };
        let ci_coverage = if ci_lower.is_some() { coverage } else { coverage.map(|_| curvebook_doc::IntervalCoverage::Omitted) };
        let standard_error = (self.se_diff.is_finite() && self.se_diff >= 0.0).then_some(self.se_diff);
        PairwiseComparisonRecord {
            group_a: self.group_a,
            group_b: self.group_b,
            label_a: self.label_a.clone(),
            label_b: self.label_b.clone(),
            estimate_diff: Some(self.mean_diff),
            raw_p_or_q: self.adjusted_p_or_q,
            is_fdr_q: self.is_fdr_q,
            significant: self.significant,
            ci_lower,
            ci_upper,
            ci_coverage,
            standard_error,
        }
    }
}
