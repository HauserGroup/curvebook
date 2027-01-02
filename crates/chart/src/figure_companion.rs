//! Self-contained accessible figure companion (`R38.14`, `03a-scientific-figure-contract.md`).
//!
//! Composes [`FigureDescription`] (`R38.6`), live caption clauses (`R38.9`), comparison-family
//! subset disclosures (`R38.13`), and uncertainty disclosures (`R38.12`) into a portable record
//! that lets readers recover the visible caption, meaningful description, signed comparisons, and
//! exact source values outside CurveBook (DOCX reading order and detached PNG/SVG/PDF companions).

use std::fmt::Write as _;

use curvebook_doc::{BracketLabelMode, CaptionBindingTarget, CaptionSpanKind, CaptionSpanReviewState, GraphSheet, ProjectDocument};
use curvebook_math::format_exact_float;
use serde::{Deserialize, Serialize};

use crate::{ChartScene, ExactPointValue, FigureCaptionFacts, FigureDescription, SignedSeriesGap, omission_reason_label};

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
        let caption = edited_caption(graph, scene, doc).unwrap_or(desc.caption);
        if !caption.trim().is_empty() {
            caption_parts.push(caption);
        }
        // Repeat the comparison-subset disclosure (`R38.13`) the figure itself shows.
        let disclosure = scene.comparison_disclosure.clone().or_else(|| undrawn_comparison_disclosure(graph, doc));
        if let Some(lbl) = disclosure
            && !caption_parts.iter().any(|p| p.contains(&lbl))
        {
            caption_parts.push(format!("{lbl}."));
        }
        let caption = if caption_parts.is_empty() { graph.title.clone() } else { caption_parts.join(" ") };
        let standalone_labels_restored = caption_lost_required_fact(graph, &caption);

        let mut description = desc.overview;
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
                let _ = writeln!(out, "{}\t{}\t{xs}\t{ys}\t{}\t{}\t{om}", v.series_label, v.row_index + 1, v.excluded, v.visible);
            }
        }
        out
    }
}

fn count_displayed_live_brackets(graph: &GraphSheet, doc: &ProjectDocument) -> usize {
    graph
        .spec
        .comparisons
        .iter()
        .filter(|b| {
            if matches!(b.label_mode, BracketLabelMode::Custom(_)) {
                return false;
            }
            let res_opt = doc.result_sheet(&b.result_sheet_id);
            if res_opt.is_some_and(|res| matches!(res.status, curvebook_doc::ResultStatus::Failed { .. })) {
                return false;
            }
            if res_opt.and_then(|res| res.analysis.source_sheet_id.as_ref()).is_some_and(|src| *src != graph.spec.primary_source_sheet_id) {
                return false;
            }
            if b.hide_if_non_significant {
                let rec = res_opt.and_then(|res| {
                    let (a, g_b) = res.bracket_groups(b)?;
                    res.pairwise_comparisons.iter().find(|r| (r.group_a == a && r.group_b == g_b) || (r.group_a == g_b && r.group_b == a))
                });
                if !rec.is_some_and(|r| r.significant) {
                    return false;
                }
            }
            true
        })
        .count()
}

/// Comparison disclosure for figure families that store comparisons without drawing the badge.
fn undrawn_comparison_disclosure(graph: &GraphSheet, doc: &ProjectDocument) -> Option<String> {
    let any_live_ref = graph.spec.comparisons.iter().any(|b| !matches!(b.label_mode, BracketLabelMode::Custom(_)));
    if !any_live_ref {
        return None;
    }
    let source = graph
        .spec
        .comparisons
        .iter()
        .find(|b| !matches!(b.label_mode, BracketLabelMode::Custom(_)))
        .and_then(|b| doc.result_sheet(&b.result_sheet_id));
    let rule = graph
        .spec
        .comparison_selection_rule
        .as_deref()
        .or_else(|| graph.spec.comparisons.iter().any(|b| b.hide_if_non_significant).then_some("significant only"));
    let shown = count_displayed_live_brackets(graph, doc);
    crate::column_grouped::describe_comparison_family_disclosure(shown, source, rule).label
}

/// Caption as the author edited it, with linked facts at their current values, or `None` when the
/// caption is automatic. Required facts the edited caption no longer mentions are added at the end.
fn edited_caption(graph: &GraphSheet, scene: &ChartScene, doc: &ProjectDocument) -> Option<String> {
    let edited = graph.spec.caption.as_ref().filter(|c| !c.auto_generated && !c.spans.is_empty())?;
    let facts = FigureCaptionFacts::resolve(graph, scene, doc);
    let keyed = facts.keyed_clauses(graph);
    let mut caption = edited.render_with_resolver(&|key, binding| {
        // A fact that no longer exists is left out, and a count is never given to another group.
        let Some(live) = keyed.iter().find(|k| k.key == key) else { return Some(String::new()) };
        match (binding, live.group) {
            (CaptionBindingTarget::Group { expected_label: Some(expected), .. }, Some((_, g))) if *expected != g.label => {
                Some(String::from("[source removed]"))
            }
            _ => Some(live.rendered_english.clone()),
        }
    });
    for k in keyed.iter().filter(|k| k.required_qualification && !edited.spans.iter().any(|s| s.clause_key() == Some(k.key.as_str()))) {
        let _ = write!(caption, " {}", k.rendered_english);
    }
    Some(caption.trim().to_owned())
>>>>>>> a7a88aa0c (Report true sample sizes, signed gaps and edited captions in figure text (CB-2122, CB-2124 to CB-2130))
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

#[cfg(test)]
mod tests {
    use super::*;
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, BracketLabelMode, BracketStyle, Cell, ColumnDesignHint, ColumnTable, DataSheet, MultiplicitySpec,
        OneWayAnovaSpec, PairwiseBracketSpec, PairwiseComparisonRecord, ResultSheet, ResultStatus, SheetId, TableArchetype,
    };

    fn make_pair(a: usize, b: usize, p: f64, sig: bool) -> PairwiseComparisonRecord {
        PairwiseComparisonRecord {
            group_a: a,
            group_b: b,
            label_a: format!("G{a}"),
            label_b: format!("G{b}"),
            estimate_diff: Some(1.0),
            raw_p_or_q: p,
            is_fdr_q: false,
            significant: sig,
            ci_lower: None,
            ci_upper: None,
            ci_coverage: None,
            standard_error: None,
        }
    }

    fn make_bracket(res_id: &SheetId, a: usize, b: usize, hide_ns: bool) -> PairwiseBracketSpec {
        PairwiseBracketSpec {
            result_sheet_id: res_id.clone(),
            group_a: a,
            group_b: b,
            style: BracketStyle::Square,
            label_mode: BracketLabelMode::NumericPOrQ,
            hide_if_non_significant: hide_ns,
            stroke_width_pt: 0.9,
            font_size_pt: 8.5,
            bracket_step_pt: None,
            cells: None,
        }
    }

    #[test]
    fn figure_companion_counts_only_visible_brackets_and_honors_selection_rule() {
        let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 2).expect("col");
        for (c, col_ds) in col.data_sets.iter_mut().enumerate().take(3) {
            col_ds.title = format!("G{c}");
            col_ds.cells[0][0] = Cell::number(c as f64 + 1.0);
        }
        let ds = DataSheet::new(SheetId::new("ds-fc"), "Data", TableArchetype::Column(col)).expect("ds");
        let spec = AnalysisSpec::new(
            "res-fc",
            "ds-fc",
            AnalysisKind::OneWayAnova(OneWayAnovaSpec { multiplicity: MultiplicitySpec::default(), ..OneWayAnovaSpec::default() }),
        )
        .expect("spec");
        let mut res = ResultSheet::new(spec).expect("res");
        res.status = ResultStatus::UpToDate;
        res.pairwise_comparisons = vec![make_pair(0, 1, 0.01, true), make_pair(0, 2, 0.42, false), make_pair(1, 2, 0.85, false)];

        let mut doc = ProjectDocument::new("FC").expect("doc");
        doc.add_data_sheet(ds.clone()).expect("add ds");
        doc.add_result_sheet(res.clone()).expect("add res");

        // 1. All 3 brackets attached with hide_if_non_significant=true (only 1 significant).
        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-fc"), &ds).expect("gs");
        gs.spec.comparisons = vec![make_bracket(&res.id, 0, 1, true), make_bracket(&res.id, 0, 2, true), make_bracket(&res.id, 1, 2, true)];
        let scene = ChartScene::new("g-fc", "FC", 252.0, 200.0, None);
        let comp = FigureCompanion::build(&gs, &scene, &doc, 1);
        assert!(
            comp.caption.contains("1 of 3 comparisons shown; significant only"),
            "hidden non-significant brackets must not inflate shown_live: {}",
            comp.caption
        );

        // 2. Manual subset with explicit comparison_selection_rule must preserve the author's rule.
        gs.spec.comparisons = vec![make_bracket(&res.id, 0, 1, false)];
        gs.spec.comparison_selection_rule = Some(String::from("pre-specified vs control"));
        let comp_rule = FigureCompanion::build(&gs, &scene, &doc, 2);
        assert!(
            comp_rule.caption.contains("1 of 3 comparisons shown; pre-specified vs control"),
            "explicit comparison_selection_rule must appear in companion caption: {}",
            comp_rule.caption
        );
    }
}
