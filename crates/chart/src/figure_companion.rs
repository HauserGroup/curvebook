//! Self-contained accessible figure companion (`R38.14`, `03a-scientific-figure-contract.md`).
//!
//! Composes [`FigureDescription`] (`R38.6`), live caption clauses (`R38.9`), comparison-family
//! subset disclosures (`R38.13`), and uncertainty disclosures (`R38.12`) into a portable record
//! that lets readers recover the visible caption, meaningful description, signed comparisons, and
//! exact source values outside CurveBook (DOCX reading order and detached PNG/SVG/PDF companions).

use std::fmt::Write as _;

use curvebook_doc::{CaptionBindingTarget, CaptionSpanKind, CaptionSpanReviewState, GraphSheet, ProjectDocument};
use curvebook_math::format_exact_float;
use serde::{Deserialize, Serialize};

use crate::{ChartScene, ExactPointValue, FigureDescription, SignedSeriesGap, omission_reason_label};

/// Portable accessible companion bound to a single figure revision (`R38.14`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FigureCompanion {
    /// Unambiguous figure identifier (`GraphSheet::id`).
    pub figure_id: String,
    /// Caller-supplied document/figure revision tag keeping companions matched to the exported image.
    pub revision: u64,
    /// Figure title.
    pub title: String,
    /// Visible caption text (incorporating comparison subset disclosures and factual clauses).
    pub caption: String,
    /// Meaningful non-visual description (never a bare sheet title).
    pub description: String,
    /// Exact source values in original data units (including hidden/omitted entries).
    pub exact_values: Vec<ExactPointValue>,
    /// Signed two-series comparisons at uniquely matched *X* coordinates.
    pub signed_comparisons: Vec<SignedSeriesGap>,
    /// `true` when an author-edited caption lost a required fact (broken link or omitted subset/uncertainty),
    /// instructing export/preview compositions to keep standalone on-figure labels restored.
    pub standalone_labels_restored: bool,
}

impl FigureCompanion {
    /// Build a [`FigureCompanion`] from a compiled preview/export scene and its owning `doc`.
    ///
    /// Never mutates `scene`, keeping the preview scene identical while determining whether
    /// standalone on-figure labels must remain visible (`standalone_labels_restored`).
    #[must_use]
    pub fn build(graph: &GraphSheet, scene: &ChartScene, doc: &ProjectDocument, revision: u64) -> Self {
        let desc = FigureDescription::from_graph(graph, scene, doc);
        let mut caption_parts = Vec::new();
        if !desc.caption.trim().is_empty() {
            caption_parts.push(desc.caption.clone());
        }
        // Append comparison-subset disclosure (`R38.13`) when present on the compiled scene.
        let primary_res = graph
            .spec
            .comparisons
            .iter()
            .find(|b| !matches!(b.label_mode, curvebook_doc::BracketLabelMode::Custom(_)))
            .and_then(|b| doc.result_sheet(&b.result_sheet_id));
        let shown_live = graph.spec.comparisons.iter().filter(|b| !matches!(b.label_mode, curvebook_doc::BracketLabelMode::Custom(_))).count();
        if shown_live > 0 || (primary_res.is_some() && !graph.spec.comparisons.is_empty()) {
            let rule = graph.spec.comparisons.iter().any(|b| b.hide_if_non_significant).then_some("significant only");
            let disclosure = crate::column_grouped::describe_comparison_family_disclosure(shown_live, primary_res, rule);
            if let Some(lbl) = disclosure.label
                && !caption_parts.iter().any(|p| p.contains(&lbl))
            {
                caption_parts.push(format!("{lbl}."));
            }
        }
        let caption = if caption_parts.is_empty() { graph.title.clone() } else { caption_parts.join(" ") };
        let standalone_labels_restored = caption_lost_required_fact(graph, &caption);

        let mut description = desc.overview;
        if let Some(reason) = desc.empty_view_reason {
            let _ = write!(description, " {reason}");
        }
        if !desc.signed_comparisons.is_empty() {
            let first_gaps: Vec<String> = desc
                .signed_comparisons
                .iter()
                .take(4)
                .map(|g| {
                    let unit = g.diff_unit.as_deref().map(|u| format!(" {u}")).unwrap_or_default();
                    let x_u = g.x_unit.as_deref().map(|u| format!(" {u}")).unwrap_or_default();
                    format!("at X={}{x_u}: {} = {}{unit}", format_exact_float(g.x), g.direction_label, format_exact_float(g.signed_diff))
                })
                .collect();
            let _ = write!(description, " Signed gaps: {}.", first_gaps.join("; "));
        }

        Self {
            figure_id: graph.id.as_str().to_owned(),
            revision,
            title: graph.title.clone(),
            caption,
            description,
            exact_values: desc.exact_values,
            signed_comparisons: desc.signed_comparisons,
            standalone_labels_restored,
        }
    }

    /// Render a deterministic detached plain-text accessible companion suitable for pairing with
    /// PNG, SVG, or PDF exports so captions and exact values stay recoverable outside CurveBook.
    #[must_use]
    pub fn to_companion_text(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "Figure ID: {}", self.figure_id);
        let _ = writeln!(out, "Revision: {}", self.revision);
        let _ = writeln!(out, "Title: {}", self.title);
        let _ = writeln!(out, "Caption: {}", self.caption);
        let _ = writeln!(out, "Description: {}", self.description);
        let _ = writeln!(out, "Standalone labels restored: {}", self.standalone_labels_restored);
        if !self.signed_comparisons.is_empty() {
            out.push_str("\nSigned Comparisons:\n");
            for g in &self.signed_comparisons {
                let du = g.diff_unit.as_deref().map(|u| format!(" {u}")).unwrap_or_default();
                let xu = g.x_unit.as_deref().map(|u| format!(" {u}")).unwrap_or_default();
                let _ = writeln!(
                    out,
                    "- X={}{xu}: {} ({} - {}) = {}{du}",
                    format_exact_float(g.x),
                    g.direction_label,
                    format_exact_float(g.value_a),
                    format_exact_float(g.value_b),
                    format_exact_float(g.signed_diff)
                );
            }
        }
        if !self.exact_values.is_empty() {
            out.push_str("\nExact Values:\nSeries\tRow\tX\tY\tExcluded\tVisible\tOmission\n");
            for v in &self.exact_values {
                let xs = v.x.map(format_exact_float).unwrap_or_default();
                let ys = v.y.map(format_exact_float).unwrap_or_default();
                let om = v.omission_reason.map(omission_reason_label).unwrap_or("");
                let _ = writeln!(out, "{}\t{}\t{xs}\t{ys}\t{}\t{}\t{om}", v.series_label, v.row_index, v.excluded, v.visible);
            }
        }
        out
    }
}

/// Returns `true` when `graph`'s editable caption lost a required fact (poisoned `Broken` live
/// binding, overridden required qualification, or pending/missing review from `R38.9`), requiring
/// standalone on-figure labels to remain restored rather than suppressed in a composed DOCX export.
#[must_use]
pub fn caption_lost_required_fact(graph: &GraphSheet, composed_caption: &str) -> bool {
    if composed_caption.trim().is_empty() {
        return true;
    }
    let Some(cap) = graph.spec.caption.as_ref() else {
        return false;
    };
    cap.spans.iter().any(|span| match &span.kind {
        CaptionSpanKind::LinkedClause { binding, .. } => matches!(binding, CaptionBindingTarget::Broken { .. }),
        CaptionSpanKind::OverriddenFact { binding, review_state, required_qualification, .. } => {
            *required_qualification
                || matches!(binding, CaptionBindingTarget::Broken { .. })
                || matches!(review_state, CaptionSpanReviewState::PendingReview { .. } | CaptionSpanReviewState::SourceMissing { .. })
        }
        CaptionSpanKind::AuthorProse { text } => text.contains("[broken link]"),
        CaptionSpanKind::RemovedOptionalPlaceholder { .. } => false,
    })
}
