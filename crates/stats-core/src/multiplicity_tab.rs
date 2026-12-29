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
    format_sp8_6_family_footnote_with_overrides(spec, m, confidence, None, None, has_ci, override_coverage)
}

/// Format the canonical `SP8.6` family footnote with optional overrides for the executed
/// significance `alpha` (e.g. threshold-screening `MultipleRowTTests`) and executed correction
/// name (e.g. conservative Studentized Maximum Modulus fallback for Dunnett contrasts).
#[must_use]
pub fn format_sp8_6_family_footnote_with_overrides(
    spec: &MultiplicitySpec,
    m: usize,
    confidence: ConfidenceLevel,
    alpha_override: Option<f64>,
    correction_name_override: Option<&str>,
    has_ci: bool,
    override_coverage: Option<IntervalCoverage>,
) -> String {
    let family = spec.family_description();
    let method = spec.method;
    let method_name = correction_name_override.unwrap_or_else(|| method.display_name());
    let alpha = alpha_override.filter(|a| a.is_finite() && *a > 0.0 && *a < 1.0).unwrap_or_else(|| confidence.alpha());
    let mut parts = Vec::with_capacity(4);
    parts.push(format!("Family: {family} (m = {m}); all {m} comparisons reported."));
    if method.is_fdr() {
        parts.push(format!("Correction: {method_name} (controls {}, Q = {:.4}; FDR q values reported).", method.error_rate_label(), spec.threshold));
    } else if method.is_unadjusted() {
        parts.push(format!("Correction: {method_name} (error rate: {}; P values unadjusted).", method.error_rate_label()));
    } else {
        parts.push(format!("Correction: {method_name} (controls {} at alpha = {:.4}; P values adjusted).", method.error_rate_label(), alpha));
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

/// Per-slice separate-family metadata when one result tab displays multiple independently adjusted
/// slice families (`FactorialComparisonFamilyMode::PerSliceFamilies`; `SP8.6`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PerSliceFamilyMeta {
    /// Number of separate slice families shown in this tab (`>= 2`).
    pub n_slices: usize,
    /// Largest comparison count within any single slice family.
    pub max_slice_comparisons: usize,
}

fn format_sp8_6_per_slice_footnote(
    spec: &MultiplicitySpec,
    total_m: usize,
    slice_meta: PerSliceFamilyMeta,
    confidence: ConfidenceLevel,
    ci_coverage: IntervalCoverage,
    correction_name_override: Option<&str>,
) -> String {
    let method = spec.method;
    let method_name = correction_name_override.unwrap_or_else(|| method.display_name());
    let alpha = spec.effective_significance_alpha(confidence.alpha());
    let s = slice_meta.n_slices;
    let mut parts = Vec::with_capacity(4);
    if total_m.is_multiple_of(s) {
        let per = total_m / s;
        parts.push(format!("Family: {s} separate per-slice families ({per} comparison(s) per slice; all {total_m} comparisons reported)."));
    } else {
        parts.push(format!(
            "Family: {s} separate per-slice families (up to {} comparison(s) per slice; all {total_m} comparisons reported).",
            slice_meta.max_slice_comparisons
        ));
    }
    if method.is_fdr() {
        parts.push(format!(
            "Correction: {method_name} (controls {} within each slice family, Q = {:.4}; FDR q values reported).",
            method.error_rate_label(),
            spec.threshold
        ));
    } else if method.is_unadjusted() {
        parts.push(format!("Correction: {method_name} (error rate: {}; P values unadjusted).", method.error_rate_label()));
    } else if slice_meta.max_slice_comparisons <= 1 {
        parts.push(format!("Correction: {method_name} (1 comparison per slice; within-slice adjustment leaves unadjusted P values unchanged)."));
    } else {
        parts.push(format!(
            "Correction: {method_name} (controls {} within each slice family at alpha = {:.4}; P values adjusted per slice).",
            method.error_rate_label(),
            alpha
        ));
    }
    match ci_coverage {
        IntervalCoverage::Simultaneous => {
            parts.push(format!(
                "Intervals are simultaneous within each slice family (per-slice {}% coverage, not table-wide across slices).",
                confidence.percent()
            ));
        }
        IntervalCoverage::Marginal => {
            parts.push(format!("Intervals are marginal (single-contrast {}% coverage, unadjusted for multiplicity).", confidence.percent()));
        }
        IntervalCoverage::Omitted => {
            parts.push(String::from("Simultaneous intervals are omitted because adjusting P values alone does not adjust confidence intervals."));
        }
    }
    if method.is_unadjusted() {
        let expected_fp = (total_m as f64) * alpha;
        parts.push(format!(
            "Expected false positives across the table under the universal null: m * alpha = {total_m} * {alpha:.4} = {expected_fp:.2}."
        ));
    }
    parts.join(" ")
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
    build_multiplicity_tab_with_slice_families(details, title, p_fmt, confidence, show_significance_stars, spec, None)
}

/// Convert pairwise details into a [`curvebook_doc::ResultTab`] with optional per-slice separate
/// family disclosure (`SP8.6`) so multi-slice tables never claim table-wide family size or
/// table-wide simultaneous CI coverage when each slice was adjusted independently.
pub fn build_multiplicity_tab_with_slice_families(
    details: &[PairwiseComparisonDetail],
    title: &str,
    p_fmt: curvebook_doc::PValueFormat,
    confidence: ConfidenceLevel,
    show_significance_stars: bool,
    spec: Option<&MultiplicitySpec>,
    per_slice_meta: Option<PerSliceFamilyMeta>,
) -> ResultTab {
    build_multiplicity_tab_with_overrides(
        details,
        title,
        p_fmt,
        confidence,
        show_significance_stars,
        spec,
        MultiplicityTabOverrides { per_slice_meta, ..MultiplicityTabOverrides::default() },
    )
}

/// Optional per-slice and executed-fallback overrides for [`build_multiplicity_tab_with_overrides`].
#[derive(Debug, Clone, Copy, Default)]
pub struct MultiplicityTabOverrides<'a> {
    /// Optional per-slice family metadata when one tab displays independently adjusted slice families.
    pub per_slice_meta: Option<PerSliceFamilyMeta>,
    /// Override for the adjusted *P* / FDR *q* column header (e.g. `"Adjusted P (SMM)"`).
    pub adj_p_header: Option<&'a str>,
    /// Override for the `Correction: ...` label in the `SP8.6` family footnote.
    pub correction_name: Option<&'a str>,
}

/// Convert pairwise details into a [`curvebook_doc::ResultTab`] with optional per-slice metadata
/// and executed-fallback header/footnote overrides.
pub fn build_multiplicity_tab_with_overrides(
    details: &[PairwiseComparisonDetail],
    title: &str,
    p_fmt: curvebook_doc::PValueFormat,
    confidence: ConfidenceLevel,
    show_significance_stars: bool,
    spec: Option<&MultiplicitySpec>,
    overrides: MultiplicityTabOverrides<'_>,
) -> ResultTab {
    let any_fdr_q = details.iter().any(|d| d.is_fdr_q);
    let any_ci = details.iter().any(|d| d.ci.is_some());
    let method_opt = spec.map(|s| s.method);
    let active_slice_meta = overrides.per_slice_meta.filter(|m| m.n_slices >= 2);
    let effective_family_size = active_slice_meta.map_or(details.len(), |m| m.max_slice_comparisons);
    let ci_coverage = if !any_ci {
        IntervalCoverage::Omitted
    } else if effective_family_size <= 1 {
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
    let ci_header = if active_slice_meta.is_some() && ci_coverage == IntervalCoverage::Simultaneous {
        format!("{}% Per-Slice Simultaneous CI of Diff.", confidence.percent())
    } else {
        difference_ci_column_header(confidence, ci_coverage)
    };

    let adj_col_hdr = overrides.adj_p_header.unwrap_or_else(|| adjusted_p_column_header(method_opt, any_fdr_q));
    let mut headers = vec![
        String::from("Mean Diff."),
        String::from("SE of Diff."),
        String::from("Statistic"),
        String::from("df"),
        String::from("Raw P"),
        String::from(adj_col_hdr),
        ci_header,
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
    let any_zero_se_omitted_ci = details.iter().any(|d| d.se_diff <= 0.0 && d.ci.is_none())
        && spec.is_none_or(|s| s.report_confidence_intervals && s.method.interval_coverage() != IntervalCoverage::Omitted);
    const ZERO_SE_CI_NOTE: &str = "Confidence intervals are omitted for contrasts with zero standard error (SE = 0) because no finite sampling-error interval is defined when within-group variance is zero.";
    if let Some(s) = spec {
        let mut note = if let Some(slice_meta) = active_slice_meta {
            format_sp8_6_per_slice_footnote(s, details.len(), slice_meta, confidence, ci_coverage, overrides.correction_name)
        } else {
            format_sp8_6_family_footnote_with_overrides(s, details.len(), confidence, None, overrides.correction_name, any_ci, Some(ci_coverage))
        };
        if any_zero_se_omitted_ci && !any_ci {
            note = note.replace(
                "Simultaneous intervals are omitted because adjusting P values alone does not adjust confidence intervals.",
                ZERO_SE_CI_NOTE,
            );
        }
        tab.footnotes.push(note);
        if any_zero_se_omitted_ci && any_ci {
            tab.footnotes.push(String::from(ZERO_SE_CI_NOTE));
        }
    } else if any_zero_se_omitted_ci {
        tab.footnotes.push(String::from(ZERO_SE_CI_NOTE));
    }
    if active_slice_meta.is_none() && details.len() == 1 {
        tab.footnotes.push(String::from("Only m = 1 comparison in family; multiplicity adjustment leaves the unadjusted P value unchanged."));
    }
    tab
}
