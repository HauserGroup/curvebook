//! Comparison-family disclosure helpers for `SPD19`, `VPD9`, and `FIG-A8` (`R38.13`).
//!
//! Keeps displayed, planned, and estimable comparison counts strictly distinct and reads
//! family sizes only from explicit result records (`multiple-row-summary` or
//! `pairwise_comparisons`), never inferring a planned family from visible marks.

use curvebook_doc::{GraphSheet, ProjectDocument, ResultCell, ResultSheet};

use crate::scene::{ChartScene, ChartWarning, PointPt, PositionedText, ScenePrimitive, TextAnchor};
use crate::xy::expand_doc_text;
use curvebook_palette::Rgba8;
use curvebook_text::{ExportTypography, RichText};

/// Structured comparison-family disclosure summary for a figure or dialog (`R38.13`, `SPD19`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComparisonFamilyDisclosure {
    /// Number of result-bound comparisons displayed.
    pub shown: usize,
    /// Explicit planned comparison-family count when known; `None` when unknown.
    pub planned: Option<usize>,
    /// Explicit estimable comparison count when known; `None` when unknown.
    pub estimable: Option<usize>,
    /// Optional human-readable selection/filter rule (e.g. `"significant only"`).
    pub selection_rule: Option<String>,
    /// `true` when displaying a strict subset (`shown < planned`) or an unknown family.
    pub is_subset: bool,
    /// Concise `SPD19`/`VPD9` disclosure label, or `None` when the full estimable family is shown.
    pub label: Option<String>,
}

fn read_summary_integer(res: &ResultSheet, row_label: &str) -> Option<usize> {
    let tab = res.tabs.iter().find(|t| t.id == "multiple-row-summary")?;
    let idx = tab.row_labels.iter().position(|l| l.eq_ignore_ascii_case(row_label))?;
    match tab.rows.get(idx)?.first()? {
        ResultCell::Integer(i) if *i >= 0 => usize::try_from(*i).ok(),
        ResultCell::Number { value, .. } if value.is_finite() && *value >= 0.0 && value.fract() == 0.0 => Some(*value as usize),
        _ => None,
    }
}

/// Extract explicit `(planned, estimable)` counts from `res` without inferring from visible marks.
#[must_use]
pub fn explicit_family_counts(res: &ResultSheet) -> (Option<usize>, Option<usize>) {
    if let Some(planned) = read_summary_integer(res, "Rows planned") {
        let estimable = read_summary_integer(res, "Rows estimable");
        return (Some(planned), estimable);
    }
    if !res.pairwise_comparisons.is_empty() {
        let planned = res.pairwise_comparisons.len();
        let estimable = res.pairwise_comparisons.iter().filter(|c| c.raw_p_or_q.is_finite()).count();
        return (Some(planned), Some(estimable));
    }
    (None, None)
}

/// Describe the displayed vs planned/estimable comparison family for `shown` live-bound brackets.
#[must_use]
pub fn describe_comparison_family_disclosure(shown: usize, res: Option<&ResultSheet>, selection_rule: Option<&str>) -> ComparisonFamilyDisclosure {
    let (planned, estimable) = res.map_or((None, None), explicit_family_counts);
    let rule = selection_rule.map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
    let is_subset = match (planned, estimable) {
        (Some(p), Some(e)) => shown < p || e < p,
        (Some(p), None) => shown < p,
        (None, _) => shown > 0,
    };
    let label = if !is_subset {
        None
    } else {
        let base = match (planned, estimable) {
            (Some(p), Some(e)) if e < p => format!("{shown} of {p} planned comparisons shown ({e} estimable)"),
            (Some(p), _) if shown == 0 => format!("0 of {p} planned comparisons shown"),
            (Some(p), _) => format!("{shown} of {p} comparisons shown"),
            (None, _) => format!("{shown} comparisons shown (planned family size unknown)"),
        };
        Some(match &rule {
            Some(r) => format!("{base}; {r}"),
            None => base,
        })
    };
    ComparisonFamilyDisclosure { shown, planned, estimable, selection_rule: rule, is_subset, label }
}

/// Emit the combined `[Comparisons: ...]` status/custom-text/subset badge and dismissible
/// `comparison_subset_shown` advisory without mutating saved scene geometry (`R38.13`, `FIG-A8`).
pub(super) fn emit_bracket_family_disclosure(
    scene: &mut ChartScene,
    graph: &GraphSheet,
    doc: &ProjectDocument,
    tags: &mut Vec<String>,
    shown_live: usize,
    typography: &ExportTypography,
) {
    let primary_res = graph
        .spec
        .comparisons
        .iter()
        .find(|b| !matches!(b.label_mode, curvebook_doc::BracketLabelMode::Custom(_)))
        .and_then(|b| doc.result_sheet(&b.result_sheet_id));
    let any_live_ref = graph.spec.comparisons.iter().any(|b| !matches!(b.label_mode, curvebook_doc::BracketLabelMode::Custom(_)));
    let legacy_v1 = matches!(graph.spec.figure_style.profile, curvebook_doc::FigureStyleProfile::LegacyV1);
    if any_live_ref {
        let filter_rule = graph
            .spec
            .comparison_selection_rule
            .as_deref()
            .or_else(|| graph.spec.comparisons.iter().any(|b| b.hide_if_non_significant).then_some("significant only"));
        let disclosure = describe_comparison_family_disclosure(shown_live, primary_res, filter_rule);
        if let Some(lbl) = disclosure.label {
            if !graph.spec.dismissed_advisories.iter().any(|c| c == "comparison_subset_shown") {
                scene.warnings.push(ChartWarning::advisory(
                    "comparison_subset_shown",
                    lbl.clone(),
                    "Keep all planned comparisons visible by default, or state the exact selection rule and adjustment set in the caption.",
                ));
            }
            // Keep saved LegacyV1 figures unchanged (dismissible notice only; `F2.11`).
            if !legacy_v1 {
                tags.push(lbl);
            }
        }
    }
    if !tags.is_empty() {
        let badge = expand_doc_text(&format!("[Comparisons: {}]", tags.join("; ")), doc, None);
        let font_size_pt = super::brackets_cld::fit_bottom_caption_font_size_pt_pub(&badge, 7.0, scene.width_pt, typography);
        let anchor_pt = PointPt::new((scene.width_pt - 4.0).max(4.0), (font_size_pt + 2.0).min((scene.height_pt - 2.0).max(font_size_pt)));
        scene.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: badge,
            anchor_pt,
            anchor: TextAnchor::End,
            font_size_pt,
            rotation_deg: 0.0,
            color: Rgba8::rgb(146, 64, 14),
        }));
    }
    let _ = RichText::plain("");
}

#[cfg(test)]
mod tests {
    use super::*;
    use curvebook_doc::{AnalysisKind, AnalysisSpec, MultiplicitySpec, OneWayAnovaSpec, PairwiseComparisonRecord, ResultTab, ResultTabKind};

    fn dummy_one_way_with_pairs(pairs: Vec<PairwiseComparisonRecord>) -> ResultSheet {
        let spec = AnalysisSpec::new(
            "res-10",
            "ds-10",
            AnalysisKind::OneWayAnova(OneWayAnovaSpec { multiplicity: MultiplicitySpec::default(), ..OneWayAnovaSpec::default() }),
        )
        .expect("spec");
        let mut res = ResultSheet::new(spec).expect("res");
        res.pairwise_comparisons = pairs;
        res
    }

    fn make_pair(i: usize, p: f64) -> PairwiseComparisonRecord {
        PairwiseComparisonRecord {
            group_a: i,
            group_b: i + 1,
            label_a: format!("A{i}"),
            label_b: format!("B{i}"),
            estimate_diff: Some(1.0),
            raw_p_or_q: p,
            is_fdr_q: false,
            significant: p < 0.05,
            ci_lower: None,
            ci_upper: None,
            ci_coverage: None,
            standard_error: None,
        }
    }

    #[test]
    fn comparison_family_disclosure_covers_3_of_10_8_estimable_empty_and_unknown() {
        // 1. All 10 estimable, full family shown -> no subset warning.
        let full_10 = dummy_one_way_with_pairs((0..10).map(|i| make_pair(i, 0.01)).collect());
        let all = describe_comparison_family_disclosure(10, Some(&full_10), None);
        assert!(!all.is_subset);
        assert_eq!(all.label, None);

        // 2. Manual subset: 3 of 10 comparisons shown.
        let sub_3 = describe_comparison_family_disclosure(3, Some(&full_10), None);
        assert!(sub_3.is_subset);
        assert_eq!(sub_3.label.as_deref(), Some("3 of 10 comparisons shown"));

        // 3. R39.9 canonical 10 planned / 8 estimable / 2 unestimable fixture via multiple-row-summary.
        let mut res_10_8 = dummy_one_way_with_pairs(Vec::new());
        res_10_8.tabs.push(ResultTab {
            id: String::from("multiple-row-summary"),
            title: String::from("Summary"),
            kind: ResultTabKind::MainSummary,
            column_headers: vec![String::from("Value")],
            row_labels: vec![String::from("Rows planned"), String::from("Rows estimable"), String::from("Rows tested")],
            rows: vec![vec![ResultCell::Integer(10)], vec![ResultCell::Integer(8)], vec![ResultCell::Integer(8)]],
            footnotes: Vec::new(),
        });
        let d_3_10_8 = describe_comparison_family_disclosure(3, Some(&res_10_8), Some("significant only"));
        assert_eq!(d_3_10_8.planned, Some(10));
        assert_eq!(d_3_10_8.estimable, Some(8));
        assert_eq!(d_3_10_8.label.as_deref(), Some("3 of 10 planned comparisons shown (8 estimable); significant only"));

        // 4. Empty subset (0 shown of 10 planned / 8 estimable).
        let d_empty = describe_comparison_family_disclosure(0, Some(&res_10_8), Some("significant only"));
        assert!(d_empty.is_subset);
        assert_eq!(d_empty.label.as_deref(), Some("0 of 10 planned comparisons shown (8 estimable); significant only"));

        // 5. Unknown family size (never inferred from visible marks).
        let d_unknown = describe_comparison_family_disclosure(3, None, None);
        assert!(d_unknown.is_subset);
        assert_eq!(d_unknown.planned, None);
        assert_eq!(d_unknown.label.as_deref(), Some("3 comparisons shown (planned family size unknown)"));
    }

    #[test]
    fn legacy_v1_comparison_subset_emits_advisory_without_on_figure_badge() {
        use curvebook_doc::{
            BracketLabelMode, BracketStyle, Cell, ColumnDesignHint, ColumnTable, DataSheet, FigureStyleProfile, GraphSheet, PairwiseBracketSpec,
            SheetId, TableArchetype,
        };

        let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 2).expect("col");
        for (c, col_ds) in col.data_sets.iter_mut().enumerate().take(3) {
            col_ds.title = format!("G{c}");
            col_ds.cells[0][0] = Cell::number(c as f64 + 1.0);
        }
        let ds = DataSheet::new(SheetId::new("ds-leg"), "Data", TableArchetype::Column(col)).expect("ds");
        let mut res = dummy_one_way_with_pairs(vec![make_pair(0, 0.01), make_pair(1, 0.02), make_pair(0, 0.04)]);
        res.id = SheetId::new("res-leg");
        res.analysis.source_sheet_id = Some(ds.id.clone());
        let mut doc = ProjectDocument::new("Leg").expect("doc");
        doc.add_data_sheet(ds.clone()).expect("add ds");
        doc.add_result_sheet(res.clone()).expect("add res");

        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-leg"), &ds).expect("gs");
        gs.spec.comparisons = vec![PairwiseBracketSpec {
            result_sheet_id: res.id.clone(),
            group_a: 0,
            group_b: 1,
            style: BracketStyle::Square,
            label_mode: BracketLabelMode::NumericPOrQ,
            hide_if_non_significant: false,
            stroke_width_pt: 0.9,
            font_size_pt: 8.5,
            bracket_step_pt: None,
            cells: None,
        }];
        gs.spec.comparison_selection_rule = Some(String::from("author-picked pairs"));
        gs.spec.figure_style.profile = FigureStyleProfile::LegacyV1;
        let mut scene_leg = ChartScene::new("g-leg", "Leg", 252.0, 200.0, None);
        let mut tags_leg = Vec::new();
        emit_bracket_family_disclosure(&mut scene_leg, &gs, &doc, &mut tags_leg, 1, &ExportTypography::default());
        assert!(tags_leg.is_empty(), "LegacyV1 must not add on-figure comparison-count badge: {tags_leg:?}");
        assert!(scene_leg.warnings.iter().any(|w| w.code == "comparison_subset_shown"));

        gs.spec.figure_style.profile = FigureStyleProfile::UnifiedV1;
        let mut scene_u = ChartScene::new("g-u", "Unified", 252.0, 200.0, None);
        let mut tags_u = Vec::new();
        emit_bracket_family_disclosure(&mut scene_u, &gs, &doc, &mut tags_u, 1, &ExportTypography::default());
        assert_eq!(tags_u.len(), 1);
        assert!(tags_u[0].contains("author-picked pairs"), "got {tags_u:?}");
    }
}
