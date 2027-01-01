//! Pairwise group comparison record consumed by live significance brackets on [`crate::GraphSpec`]
//! (`docs/implementation/graphing-and-layouts.md` §4).

/// Pairwise group comparison record consumed by live significance brackets on [`crate::GraphSpec`]
/// (`docs/implementation/graphing-and-layouts.md` §4).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PairwiseComparisonRecord {
    /// Zero-based index of the first compared group or column on the plotted categorical axis.
    pub group_a: usize,
    /// Zero-based index of the second compared group or column on the plotted categorical axis.
    pub group_b: usize,
    /// Display label of `group_a`.
    pub label_a: String,
    /// Display label of `group_b`.
    pub label_b: String,
    /// Point estimate of the contrast (`mean_a - mean_b`, Hodges–Lehmann shift, log-rank ratio, etc.); `None` for omnibus/rank procedures that do not define an additive location contrast.
    pub estimate_diff: Option<f64>,
    /// Exact unrounded adjusted *p*-value (FWER/unadjusted, `is_fdr_q == false`) or *q*-value (FDR procedures such as Benjamini–Hochberg, Benjamini–Krieger–Yekutieli, or Benjamini–Yekutieli, `is_fdr_q == true`) in `[0.0, 1.0]`.
    pub raw_p_or_q: f64,
    /// `true` when `raw_p_or_q` is an FDR *q*-value compared against `fdr_q`, `false` when it is an unadjusted or FWER-adjusted *p*-value compared against `alpha = 1 - confidence_level`.
    pub is_fdr_q: bool,
    /// `true` when the comparison crosses the configured family-wise `alpha` or FDR `Q` threshold.
    pub significant: bool,
    /// Lower bound of the contrast confidence interval from the producing analysis, when reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ci_lower: Option<f64>,
    /// Upper bound of the contrast confidence interval from the producing analysis, when reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ci_upper: Option<f64>,
    /// Coverage semantics of `[ci_lower, ci_upper]` (simultaneous, marginal, or omitted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ci_coverage: Option<crate::IntervalCoverage>,
    /// Standard error of `estimate_diff` from the producing analysis, when available.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub standard_error: Option<f64>,
}

impl PairwiseComparisonRecord {
    /// Construct a pairwise record without confidence-interval bounds, coverage, or standard error.
    #[must_use]
    pub fn unestimated(
        groups: (usize, usize),
        labels: (String, String),
        estimate_diff: Option<f64>,
        raw_p_or_q: f64,
        is_fdr_q: bool,
        significant: bool,
    ) -> Self {
        Self {
            group_a: groups.0,
            group_b: groups.1,
            label_a: labels.0,
            label_b: labels.1,
            estimate_diff,
            raw_p_or_q,
            is_fdr_q,
            significant,
            ci_lower: None,
            ci_upper: None,
            ci_coverage: None,
            standard_error: None,
        }
    }

    /// Return the finite confidence interval `(lower, upper)` when both bounds are present and ordered.
    #[must_use]
    pub fn interval(&self) -> Option<(f64, f64)> {
        let (lo, hi) = (self.ci_lower?, self.ci_upper?);
        (lo.is_finite() && hi.is_finite() && lo < hi).then_some((lo, hi))
    }
}
