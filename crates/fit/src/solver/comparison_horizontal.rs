//! Aggregation helper for horizontal-line null-model comparison reports (Burnham & Anderson 2002; Motulsky & Christopoulos 2004).

use super::{HorizontalLineClassification, HorizontalLineComparisonReport, HorizontalLineDatasetDiagnostic};
use crate::NonlinearFitResult;

pub(super) fn finalize_horizontal_line_report(
    primary_fit: &NonlinearFitResult,
    per_dataset: Vec<HorizontalLineDatasetDiagnostic>,
    alpha: f64,
) -> HorizontalLineComparisonReport {
    if per_dataset.len() == 1 {
        let only = &per_dataset[0];
        return HorizontalLineComparisonReport {
            equation_id: primary_fit.equation_id.clone(),
            equation_name: primary_fit.equation_name.clone(),
            overall_classification: only.classification,
            overall_summary: only.summary.clone(),
            p_value: only.p_value,
            delta_aicc: only.delta_aicc,
            per_dataset,
        };
    }

    let flat_labels: Vec<&str> = per_dataset
        .iter()
        .filter(|d| d.classification == HorizontalLineClassification::NotDistinguishableFromHorizontalLine)
        .map(|d| d.label.as_str())
        .collect();
    let partial_labels: Vec<&str> = per_dataset
        .iter()
        .filter(|d| d.classification == HorizontalLineClassification::IncompleteOrUnboundedCurve && d.primary_ambiguous)
        .map(|d| d.label.as_str())
        .collect();
    let not_converged_labels: Vec<&str> =
        per_dataset.iter().filter(|d| d.classification == HorizontalLineClassification::PrimaryFitDidNotConverge).map(|d| d.label.as_str()).collect();

    let (overall_classification, overall_summary) = if !not_converged_labels.is_empty() && not_converged_labels.len() == per_dataset.len() {
        (
            HorizontalLineClassification::PrimaryFitDidNotConverge,
            format!("Primary nonlinear fit did not converge in all {} datasets ({})", not_converged_labels.len(), not_converged_labels.join(", ")),
        )
    } else if !flat_labels.is_empty() && partial_labels.is_empty() && not_converged_labels.is_empty() && flat_labels.len() == per_dataset.len() {
        (
            HorizontalLineClassification::NotDistinguishableFromHorizontalLine,
            format!("Not distinguishable from horizontal line in all {} datasets ({})", flat_labels.len(), flat_labels.join(", ")),
        )
    } else if !flat_labels.is_empty() || !partial_labels.is_empty() || !not_converged_labels.is_empty() {
        let mut parts = Vec::new();
        if !not_converged_labels.is_empty() {
            parts.push(format!("Primary fit did not converge in {} dataset(s) ({})", not_converged_labels.len(), not_converged_labels.join(", ")));
        }
        if !flat_labels.is_empty() {
            parts.push(format!("Not distinguishable from horizontal line in {} dataset(s) ({})", flat_labels.len(), flat_labels.join(", ")));
        }
        if !partial_labels.is_empty() {
            parts.push(format!(
                "Incomplete / unbounded curve (plateau or EC50 outside tested range) in {} ambiguous dataset(s) ({})",
                partial_labels.len(),
                partial_labels.join(", ")
            ));
        }
        let overall = if !flat_labels.is_empty() {
            HorizontalLineClassification::NotDistinguishableFromHorizontalLine
        } else if !partial_labels.is_empty() {
            HorizontalLineClassification::IncompleteOrUnboundedCurve
        } else {
            HorizontalLineClassification::PrimaryFitDidNotConverge
        };
        (overall, parts.join("; "))
    } else {
        (
            HorizontalLineClassification::DistinctFromHorizontalLine,
            format!("All {} datasets significantly outperform a horizontal line (P < {alpha:.2})", per_dataset.len()),
        )
    };

    let (p_value, delta_aicc) = if per_dataset.len() == 1 { (per_dataset[0].p_value, per_dataset[0].delta_aicc) } else { (None, None) };

    HorizontalLineComparisonReport {
        equation_id: primary_fit.equation_id.clone(),
        equation_name: primary_fit.equation_name.clone(),
        per_dataset,
        overall_classification,
        overall_summary,
        p_value,
        delta_aicc,
    }
}
