//! Result-tab formatting helper for pairwise multiplicity comparisons (Holm 1979; Benjamini & Hochberg 1995; `SP8.6`).

use curvebook_doc::{IntervalCoverage, MultiplicityMethod, MultiplicitySpec, ResultCell, ResultTab};
use curvebook_math::ConfidenceLevel;

use super::PairwiseComparisonDetail;

/// Column header for the adjusted *P* / FDR *q* column (`SP8.6`).
#[must_use]
pub fn adjusted_p_column_header(method: Option<MultiplicityMethod>, is_fdr_q: bool) -> &'static str {
    if is_fdr_q || method.is_some_and(MultiplicityMethod::is_fdr) {
        "FDR q value"
    } else if method.is_some_and(MultiplicityMethod::is_unadjusted) {
        "Unadjusted P"
    } else {
        "Adjusted P"
    }
}

/// Column header for the difference CI column, explicitly distinguishing simultaneous vs. marginal coverage (`SP8.6`).
#[must_use]
pub fn difference_ci_column_header(confidence: ConfidenceLevel, coverage: IntervalCoverage) -> String {
    match coverage {
        IntervalCoverage::Simultaneous => format!("{}% Simultaneous CI of Diff.", confidence.percent()),
        IntervalCoverage::Marginal => format!("{}% Marginal CI of Diff.", confidence.percent()),
        IntervalCoverage::Omitted => format!("{}% CI of Diff.", confidence.percent()),
    }
}

/// Format the canonical `SP8.6` family-size, correction/error-rate, interval-coverage, and
/// unadjusted expected-false-positive footnote for any multiple-comparisons result tab.
#[must_use]
pub fn format_sp8_6_family_footnote(
    spec: &MultiplicitySpec,
    m: usize,
    confidence: ConfidenceLevel,
    has_ci: bool,
    override_coverage: Option<IntervalCoverage>,
) -> String {
    let family = spec.family_description();
    let method = spec.method;
    let alpha = confidence.alpha();
    let mut parts = Vec::with_capacity(4);
    parts.push(format!("Family: {family} (m = {m}); all {m} comparisons reported."));
    if method.is_fdr() {
        parts.push(format!(
            "Correction: {} (controls {}, Q = {:.4}; FDR q values reported).",
            method.display_name(),
            method.error_rate_label(),
            spec.threshold
        ));
    } else if method.is_unadjusted() {
        parts.push(format!("Correction: {} (error rate: {}; P values unadjusted).", method.display_name(), method.error_rate_label()));
    } else {
        parts.push(format!(
            "Correction: {} (controls {} at alpha = {:.4}; P values adjusted).",
            method.display_name(),
            method.error_rate_label(),
            alpha
        ));
    }
    let coverage = override_coverage.unwrap_or_else(|| {
        if !has_ci {
            IntervalCoverage::Omitted
        } else if m <= 1 {
            IntervalCoverage::Marginal
        } else {
            match method.interval_coverage() {
                IntervalCoverage::Omitted => IntervalCoverage::Simultaneous,
                other => other,
            }
        }
    });
    match coverage {
        IntervalCoverage::Simultaneous => {
            parts.push(format!("Intervals are simultaneous (family-wide {}% coverage).", confidence.percent()));
        }
        IntervalCoverage::Marginal => {
            parts.push(format!("Intervals are marginal (single-contrast {}% coverage, unadjusted for multiplicity).", confidence.percent()));
        }
        IntervalCoverage::Omitted => {
            parts.push(String::from("Simultaneous intervals are omitted because adjusting P values alone does not adjust confidence intervals."));
        }
    }
    if method.is_unadjusted() {
        let expected_fp = (m as f64) * alpha;
        parts.push(format!("Expected false positives under the universal null: m * alpha = {m} * {alpha:.4} = {expected_fp:.2}."));
    }
    parts.join(" ")
}

/// Convert pairwise details into a [`curvebook_doc::ResultTab`] and attach
/// [`curvebook_doc::PairwiseComparisonRecord`] entries (emitting an informational note if `m == 1`).
///
/// Omits the dichotomous `"Significant"` column and P-value summary stars by default; use
/// [`build_multiplicity_tab_with_options`] when the caller has opted into significance stars.
pub fn build_multiplicity_tab(
    details: &[PairwiseComparisonDetail],
    title: &str,
    p_fmt: curvebook_doc::PValueFormat,
    confidence: ConfidenceLevel,
) -> ResultTab {
    build_multiplicity_tab_with_options(details, title, p_fmt, confidence, false)
}

/// Convert pairwise details into a [`curvebook_doc::ResultTab`], gating the dichotomous
/// `"Significant"` column and P-value summary stars on `show_significance_stars`.
pub fn build_multiplicity_tab_with_options(
    details: &[PairwiseComparisonDetail],
    title: &str,
    p_fmt: curvebook_doc::PValueFormat,
    confidence: ConfidenceLevel,
    show_significance_stars: bool,
) -> ResultTab {
    build_multiplicity_tab_with_spec(details, title, p_fmt, confidence, show_significance_stars, None)
}

/// Convert pairwise details into a [`curvebook_doc::ResultTab`] using `spec` for family footnotes
/// and CI-coverage headers, gating the `"Significant"` column and stars on `show_significance_stars`.
pub fn build_multiplicity_tab_with_spec(
    details: &[PairwiseComparisonDetail],
    title: &str,
    p_fmt: curvebook_doc::PValueFormat,
    confidence: ConfidenceLevel,
    show_significance_stars: bool,
    spec: Option<&MultiplicitySpec>,
) -> ResultTab {
    let any_fdr_q = details.iter().any(|d| d.is_fdr_q);
    let any_ci = details.iter().any(|d| d.ci.is_some());
    let method_opt = spec.map(|s| s.method);
    let ci_coverage = if !any_ci {
        IntervalCoverage::Omitted
    } else if details.len() <= 1 {
        IntervalCoverage::Marginal
    } else if let Some(m) = method_opt {
        match m.interval_coverage() {
            // e.g. Duncan/SNK mapped to Games-Howell fallback on Welch ANOVA produce simultaneous CIs.
            IntervalCoverage::Omitted => IntervalCoverage::Simultaneous,
            other => other,
        }
    } else {
        IntervalCoverage::Simultaneous
    };

    let mut headers = vec![
        String::from("Mean Diff."),
        String::from("SE of Diff."),
        String::from("Statistic"),
        String::from("df"),
        String::from("Raw P"),
        String::from(adjusted_p_column_header(method_opt, any_fdr_q)),
        difference_ci_column_header(confidence, ci_coverage),
    ];
    if show_significance_stars {
        headers.push(String::from("Significant"));
    }
    let mut row_labels = Vec::with_capacity(details.len());
    let mut rows = Vec::with_capacity(details.len());
    for d in details {
        row_labels.push(format!("{} vs. {}", d.label_a, d.label_b));
        let ci_cell_val = match d.ci {
            Some((lo, hi)) => crate::common::ci_cell(lo, hi),
            None => ResultCell::Empty,
        };
        let sig_alpha = d.significance_alpha.filter(|a| a.is_finite() && *a > 0.0 && *a < 1.0).unwrap_or(confidence.alpha());
        let mut raw_cell = crate::common::p_cell_at_alpha(d.raw_p, p_fmt, sig_alpha);
        let mut adj_cell = crate::common::p_cell_at_alpha(d.adjusted_p_or_q, p_fmt, sig_alpha);
        if show_significance_stars {
            if let ResultCell::PValue { stars, .. } = &mut adj_cell {
                if !d.significant {
                    *stars = String::from("ns");
                } else if stars == "ns" {
                    *stars = String::from("*");
                }
            }
        } else {
            if let ResultCell::PValue { stars, .. } = &mut raw_cell {
                stars.clear();
            }
            if let ResultCell::PValue { stars, .. } = &mut adj_cell {
                stars.clear();
            }
        }
        let mut row = vec![
            crate::common::num_cell(d.mean_diff),
            crate::common::num_cell(d.se_diff),
            crate::common::num_cell(d.statistic),
            crate::common::num_cell(d.df),
            raw_cell,
            adj_cell,
            ci_cell_val,
        ];
        if show_significance_stars {
            row.push(ResultCell::Boolean(d.significant));
        }
        rows.push(row);
    }
    let mut tab =
        crate::common::build_tab("multiple-comparisons", title, curvebook_doc::ResultTabKind::MultipleComparisons, headers, row_labels, rows);
    if let Some(s) = spec {
        tab.footnotes.push(format_sp8_6_family_footnote(s, details.len(), confidence, any_ci, Some(ci_coverage)));
    }
    if details.len() == 1 {
        tab.footnotes.push(String::from("Only m = 1 comparison in family; multiplicity adjustment leaves the unadjusted P value unchanged."));
    }
    tab
}
