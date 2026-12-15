//! Result-tab formatting helper for pairwise multiplicity comparisons (Holm 1979; Benjamini & Hochberg 1995).

use curvebook_doc::{ResultCell, ResultTab};

use super::PairwiseComparisonDetail;

pub(super) fn build_multiplicity_tab_with_options(
    details: &[PairwiseComparisonDetail],
    title: &str,
    p_fmt: curvebook_doc::PValueFormat,
    confidence: curvebook_math::ConfidenceLevel,
    show_significance_stars: bool,
) -> ResultTab {
    let mut headers = vec![
        String::from("Mean Diff."),
        String::from("SE of Diff."),
        String::from("Statistic"),
        String::from("df"),
        String::from("Raw P"),
        String::from("Adjusted P / q"),
        format!("{}% CI of Diff.", confidence.percent()),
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
    if details.len() == 1 {
        tab.footnotes.push(String::from("Only m = 1 comparison in family; multiplicity adjustment leaves the unadjusted P value unchanged."));
    }
    tab
}
