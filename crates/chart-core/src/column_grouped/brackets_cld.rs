//! Pairwise significance bracket resolution/stacking and Compact Letter Display (CLD) overlays.

use curvebook_math::SafeClamp;
use std::collections::BTreeMap;

use curvebook_doc::{
    AnalysisKind, BracketLabelMode, BracketStyle, ComparedCell, GraphSheet, GraphSpec, GroupedArrangement, GroupedTable, PairwiseBracketSpec,
    PairwiseComparisonRecord, PairwiseDisplayMode, ProjectDocument, ResultSheet, ResultStatus,
};
use curvebook_palette::Rgba8;
use curvebook_stats::cld::{CldOptions, compute_cld_from_result_sheet, format_cld_caption};
use curvebook_text::{ExportTypography, LocaleNumberPolicy, RichText, format_pvalue_label, measure_text_pt_with_typography};

use super::{CategorySlotItem, ExtractedKind, RenderedSlotBound, gdo_summary_measure, raw_values, row_display_label};
use crate::scene::{ChartScene, ChartWarning, Path2D, PathCmd, PointPt, PositionedText, ScenePrimitive, StrokePaint, TextAnchor};
use crate::xy::{compute_central_tendency, expand_doc_text, primary_info_sheet_id};

#[doc(hidden)]
#[derive(Debug, Clone, Copy)]
pub struct CldSlotMeta<'a> {
    pub group_key: usize,
    pub match_label: &'a str,
    pub alt_label: &'a str,
    pub row_label: Option<&'a str>,
    pub col_label: &'a str,
    pub summary_value: Option<f64>,
    pub x_pos: f64,
}

#[derive(Debug, Clone, Copy)]
struct SlotIdentity<'a> {
    group_key: usize,
    /// Table cell drawn in this slot of a Grouped graph.
    cell: Option<ComparedCell>,
    match_label: &'a str,
    alt_label: &'a str,
    row_label: Option<&'a str>,
    col_label: &'a str,
}

#[doc(hidden)]
#[derive(Debug, Clone)]
pub struct ResolvedCldSlot {
    pub group_key: usize,
    pub label: String,
    pub letters: String,
}

#[doc(hidden)]
#[derive(Debug, Clone)]
pub struct ResolvedCldLabels {
    pub font_size_pt: f64,
    pub offset_pt: f64,
    pub color: Rgba8,
    pub labels: Vec<ResolvedCldSlot>,
    pub caption: String,
    pub prefer_row_colon_col: bool,
}

#[derive(Debug, Clone)]
pub(super) struct ResolvedBracket {
    pub(super) slot_a_idx: usize,
    pub(super) slot_b_idx: usize,
    pub(super) x_lo: f64,
    pub(super) x_hi: f64,
    pub(super) style: BracketStyle,
    pub(super) label: RichText,
    pub(super) is_custom_label: bool,
    pub(super) status_tag: Option<&'static str>,
    pub(super) stroke_width_pt: f64,
    pub(super) font_size_pt: f64,
    pub(super) step_pt: f64,
}

pub(super) fn count_active_brackets(graph: &GraphSheet, doc: &ProjectDocument, items: &[CategorySlotItem]) -> usize {
    graph
        .spec
        .comparisons
        .iter()
        .filter(|b| {
            let res_opt = doc.result_sheet(&b.result_sheet_id);
            if res_opt.is_some_and(|res| matches!(res.status, ResultStatus::Failed { .. })) {
                return false;
            }
            let needs_result = !matches!(b.label_mode, BracketLabelMode::Custom(_)) || b.hide_if_non_significant;
            if needs_result
                && let Some(res) = res_opt
                && res.analysis.source_sheet_id.as_ref().is_some_and(|src| *src != graph.spec.primary_source_sheet_id)
            {
                return false;
            }
            let rec_opt = res_opt.and_then(|res| find_bracket_record(res, b));
            if b.hide_if_non_significant && !rec_opt.is_some_and(|rec| rec.significant) {
                return false;
            }
            if !items.is_empty() {
                let Ok((pos_a, pos_b)) = resolve_bracket_slot_indices(items, b, res_opt, rec_opt, |it| SlotIdentity {
                    group_key: it.group_key,
                    cell: it.row_index.map(|row| ComparedCell { row, column: it.col_index }),
                    match_label: it.match_label.as_str(),
                    alt_label: it.alt_label.as_str(),
                    row_label: it.row_label.as_deref(),
                    col_label: it.col_label.as_str(),
                }) else {
                    return false;
                };
                if matches!(graph.spec.grouped_arrangement, GroupedArrangement::Stacked)
                    && let (Some(a), Some(b)) = (items.get(pos_a), items.get(pos_b))
                    && (a.x_pos - b.x_pos).abs() < 1e-6
                {
                    return false;
                }
            }
            true
        })
        .count()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BracketSlotMiss {
    MissingGroup,
    MarginalMainEffect,
}

fn grouped_cell_matches(label: &str, r_lbl: &str, c_lbl: &str, format: u8) -> bool {
    let needle = label.trim();
    let r = r_lbl.trim();
    let c = c_lbl.trim();
    match format {
        0 => needle == format!("{c} | {r}"),
        1 => needle == format!("{r} | {c}"),
        2 => needle == format!("{r}:{c}"),
        _ => needle == format!("{c}:{r}"),
    }
}

fn find_grouped_cell_pair<T>(
    slice: &[T],
    label_a: &str,
    label_b: &str,
    prefer_row_colon_col: bool,
    cell_labels: impl Fn(&T) -> Option<(&str, &str)>,
) -> Option<(usize, usize)> {
    let la = label_a.trim();
    let lb = label_b.trim();
    if la.is_empty() || lb.is_empty() {
        return None;
    }

    // 1. Simple-effect pipe format ("cond | target"): require a shared conditioning factor
    //    when matching pairs so symmetric row/column level names resolve unambiguously.
    for (same_col, fmt) in [(true, 0_u8), (false, 1_u8)] {
        for (ia, sa) in slice.iter().enumerate() {
            let Some((ra, ca)) = cell_labels(sa) else { continue };
            if !grouped_cell_matches(la, ra, ca, fmt) {
                continue;
            }
            if let Some(ib) = slice.iter().position(|sb| {
                let Some((rb, cb)) = cell_labels(sb) else { return false };
                let same_cond = if same_col { ca.trim() == cb.trim() } else { ra.trim() == rb.trim() };
                same_cond && grouped_cell_matches(lb, rb, cb, fmt)
            }) {
                return Some((ia, ib));
            }
        }
    }

    // 2. General pipe or colon cell formats ("row:col" from factorial post-hoc vs "col:row").
    let formats: [u8; 4] = if prefer_row_colon_col { [2, 3, 0, 1] } else { [3, 2, 0, 1] };
    for fmt in formats {
        let pos_a = slice.iter().position(|s| cell_labels(s).is_some_and(|(r, c)| grouped_cell_matches(la, r, c, fmt)));
        let pos_b = slice.iter().position(|s| cell_labels(s).is_some_and(|(r, c)| grouped_cell_matches(lb, r, c, fmt)));
        if let (Some(ia), Some(ib)) = (pos_a, pos_b) {
            return Some((ia, ib));
        }
    }
    None
}

fn find_grouped_single_cell<T>(
    slice: &[T],
    label: &str,
    prefer_row_colon_col: bool,
    cell_labels: impl Fn(&T) -> Option<(&str, &str)>,
) -> Option<usize> {
    let trimmed = label.trim();
    if trimmed.is_empty() {
        return None;
    }
    let formats: [u8; 4] = if prefer_row_colon_col { [2, 3, 0, 1] } else { [3, 2, 0, 1] };
    for fmt in formats {
        if let Some(pos) = slice.iter().position(|s| cell_labels(s).is_some_and(|(r, c)| grouped_cell_matches(trimmed, r, c, fmt))) {
            return Some(pos);
        }
    }
    None
}

/// Return `true` when both labels of a pairwise comparison resolve to `(row, col)` cells
/// on `table` (simple-effect or cell-pair comparisons) rather than marginal main effects.
#[must_use]
pub fn is_grouped_cell_comparison(table: &GroupedTable, label_a: &str, label_b: &str, prefer_row_colon_col: bool) -> bool {
    let nrows = table.row_count();
    let ncols = table.data_sets.len();
    if nrows == 0 || ncols == 0 {
        return false;
    }
    let mut cells: Vec<(String, String)> = Vec::with_capacity(nrows * ncols);
    for r in 0..nrows {
        let r_lbl = row_display_label(&table.row_titles, r);
        for c in 0..ncols {
            let c_lbl = table.data_sets.get(c).map_or_else(|| format!("Col {}", c + 1), |d| d.title.clone());
            cells.push((r_lbl.clone(), c_lbl));
        }
    }
    find_grouped_cell_pair(&cells, label_a, label_b, prefer_row_colon_col, |(r, c)| Some((r.as_str(), c.as_str()))).is_some()
}

fn is_marginal_label_against_slots<T>(slice: &[T], label: &str, meta: &impl Fn(&T) -> SlotIdentity<'_>) -> bool {
    let needle = label.trim();
    if needle.is_empty() {
        return false;
    }
    slice.iter().any(|item| {
        let id = meta(item);
        id.col_label.trim() == needle || id.row_label.is_some_and(|rl| rl.trim() == needle)
    })
}

fn resolve_bracket_slot_indices<T>(
    slice: &[T],
    spec: &PairwiseBracketSpec,
    res_opt: Option<&ResultSheet>,
    rec_opt: Option<&PairwiseComparisonRecord>,
    meta: impl Fn(&T) -> SlotIdentity<'_>,
) -> Result<(usize, usize), BracketSlotMiss> {
    let is_grouped = slice.iter().any(|it| meta(it).row_label.is_some());
    let prefer_row_colon_col = res_opt.is_some_and(|r| matches!(r.analysis.kind, AnalysisKind::FactorialAnova(_)));

    if is_grouped && let Some(cells) = spec.cells {
        let [a, b] = cells.map(|cell| slice.iter().position(|it| meta(it).cell == Some(cell)));
        return a.zip(b).ok_or(BracketSlotMiss::MissingGroup);
    }

    if let Some(rec) = rec_opt {
        if is_grouped {
            return find_grouped_cell_pair(slice, &rec.label_a, &rec.label_b, prefer_row_colon_col, |it| {
                let id = meta(it);
                id.row_label.map(|r| (r, id.col_label))
            })
            .ok_or_else(|| {
                if is_marginal_label_against_slots(slice, &rec.label_a, &meta) || is_marginal_label_against_slots(slice, &rec.label_b, &meta) {
                    BracketSlotMiss::MarginalMainEffect
                } else {
                    BracketSlotMiss::MissingGroup
                }
            });
        }

        // Non-grouped categorical table: verify group label identity when both sides carry labels.
        let pos_a = find_ungrouped_slot_for_record(slice, spec.group_a, &rec.label_a, &meta).ok_or(BracketSlotMiss::MissingGroup)?;
        let pos_b = find_ungrouped_slot_for_record(slice, spec.group_b, &rec.label_b, &meta).ok_or(BracketSlotMiss::MissingGroup)?;
        return Ok((pos_a, pos_b));
    }

    // Custom bracket without an upstream comparison record: resolve by slot key.
    let pos_a = find_matched_index(slice, spec.group_a, None, |it| {
        let id = meta(it);
        (id.group_key, id.match_label, id.alt_label)
    })
    .ok_or(BracketSlotMiss::MissingGroup)?;
    let pos_b = find_matched_index(slice, spec.group_b, None, |it| {
        let id = meta(it);
        (id.group_key, id.match_label, id.alt_label)
    })
    .ok_or(BracketSlotMiss::MissingGroup)?;
    Ok((pos_a, pos_b))
}

fn find_ungrouped_slot_for_record<T>(slice: &[T], group_idx: usize, label: &str, meta: &impl Fn(&T) -> SlotIdentity<'_>) -> Option<usize> {
    let needle = label.trim();
    let label_matches = |id: &SlotIdentity<'_>| {
        needle.is_empty()
            || id.match_label.trim() == needle
            || id.alt_label.trim() == needle
            || id.col_label.trim() == needle
            || (id.match_label.trim().is_empty() && id.alt_label.trim().is_empty() && id.col_label.trim().is_empty())
    };
    if let Some(pos) = slice.iter().position(|item| {
        let id = meta(item);
        id.group_key == group_idx && label_matches(&id)
    }) {
        return Some(pos);
    }
    if !needle.is_empty() {
        if let Some(pos) = slice.iter().position(|item| {
            let id = meta(item);
            id.match_label.trim() == needle || id.alt_label.trim() == needle || id.col_label.trim() == needle
        }) {
            return Some(pos);
        }
        // If plotted slots have non-empty labels and none matched, do not silently fall back to index.
        if slice.iter().any(|item| !meta(item).match_label.trim().is_empty()) {
            return None;
        }
    }
    slice.iter().position(|item| meta(item).group_key == group_idx)
}

pub(super) fn find_matched_index<T>(
    slice: &[T],
    group_idx: usize,
    label_hint: Option<&str>,
    meta: impl Fn(&T) -> (usize, &str, &str),
) -> Option<usize> {
    let needle = label_hint.map(str::trim).filter(|s| !s.is_empty());
    if let Some(pos) = slice.iter().position(|item| {
        let (key, lbl, alt) = meta(item);
        key == group_idx && needle.is_none_or(|n| lbl.trim() == n || alt.trim() == n || (lbl.trim().is_empty() && alt.trim().is_empty()))
    }) {
        return Some(pos);
    }
    if let Some(n) = needle
        && let Some((pos, _)) = slice.iter().enumerate().find(|(_, item)| {
            let (_, lbl, alt) = meta(item);
            lbl.trim() == n || alt.trim() == n
        })
    {
        return Some(pos);
    }
    slice.iter().enumerate().find(|(_, item)| meta(item).0 == group_idx).map(|(pos, _)| pos)
}

/// Comparison that `bracket` marks in `result`, following its table cells when it has them.
fn find_bracket_record<'a>(result: &'a ResultSheet, bracket: &PairwiseBracketSpec) -> Option<&'a PairwiseComparisonRecord> {
    let (a, b) = result.bracket_groups(bracket)?;
    find_comparison_record(&result.pairwise_comparisons, a, b)
}

fn find_comparison_record(records: &[PairwiseComparisonRecord], a: usize, b: usize) -> Option<&PairwiseComparisonRecord> {
    records.iter().find(|r| (r.group_a == a && r.group_b == b) || (r.group_a == b && r.group_b == a))
}

pub(super) fn item_summary_value(item: &CategorySlotItem) -> Option<f64> {
    match &item.payload {
        ExtractedKind::PreSummarized { center, .. } => center.is_finite().then_some(*center),
        ExtractedKind::Raw(obs) => {
            let vals = raw_values(obs);
            let mut unused = Vec::new();
            compute_central_tendency(&vals, gdo_summary_measure(&item.gdo), &mut unused)
        }
    }
}

#[doc(hidden)]
pub fn cld_reserved_top_margin_pt(spec: &GraphSpec) -> f64 {
    if !matches!(spec.pairwise_display_mode, PairwiseDisplayMode::CompactLetterDisplayOnly | PairwiseDisplayMode::BracketsAndCompactLetterDisplay) {
        return 0.0;
    }
    let Some(cld) = &spec.compact_letter_display else {
        return 0.0;
    };
    let font = if cld.font_size_pt.is_finite() && cld.font_size_pt > 0.0 { cld.font_size_pt } else { 9.5 };
    let offset = cld.offset_pt.filter(|v| v.is_finite() && *v >= 0.0).unwrap_or(6.0);
    (font + offset + 6.0).clamp_or_lo(16.0, 34.0)
}

#[doc(hidden)]
pub fn cld_reserved_bottom_margin_pt(has_cld: bool) -> f64 {
    if has_cld { 14.0 } else { 0.0 }
}

pub(super) fn fit_bottom_caption_font_size_pt(rich: &RichText, base_pt: f64, canvas_width_pt: f64, typography: &ExportTypography) -> f64 {
    let mut font_size_pt = base_pt;
    let max_width_pt = (canvas_width_pt - 12.0).max(40.0);
    let measured = measure_text_pt_with_typography(rich, font_size_pt, typography, None);
    if measured.width_pt > max_width_pt && measured.width_pt.is_finite() && measured.width_pt > 0.0 {
        font_size_pt = (font_size_pt * (max_width_pt / measured.width_pt)).clamp_or_lo(5.0, font_size_pt);
    }
    font_size_pt
}

fn collect_cld_means_override(res: &ResultSheet, slot_metas: &[CldSlotMeta<'_>]) -> Option<Vec<(usize, f64)>> {
    let needs_override = res.pairwise_comparisons.iter().any(|r| r.estimate_diff.is_none()) || matches!(res.analysis.kind, AnalysisKind::Survival(_));
    if !needs_override {
        return None;
    }
    let is_grouped = slot_metas.iter().any(|m| m.row_label.is_some());
    let prefer_row_colon_col = matches!(res.analysis.kind, AnalysisKind::FactorialAnova(_));
    let mut seen: BTreeMap<usize, String> = BTreeMap::new();
    for rec in &res.pairwise_comparisons {
        seen.entry(rec.group_a).or_insert_with(|| rec.label_a.clone());
        seen.entry(rec.group_b).or_insert_with(|| rec.label_b.clone());
    }
    let mut out = Vec::new();
    for (idx, lbl) in seen {
        let pos_opt = if is_grouped {
            find_grouped_single_cell(slot_metas, lbl.as_str(), prefer_row_colon_col, |m| m.row_label.map(|r| (r, m.col_label)))
        } else {
            find_ungrouped_slot_for_record(slot_metas, idx, lbl.as_str(), &|m| SlotIdentity {
                group_key: m.group_key,
                cell: None,
                match_label: m.match_label,
                alt_label: m.alt_label,
                row_label: m.row_label,
                col_label: m.col_label,
            })
        };
        if let Some(meta) = pos_opt.and_then(|pos| slot_metas.get(pos))
            && let Some(mean) = meta.summary_value
            && mean.is_finite()
        {
            out.push((idx, mean));
        }
    }
    (!out.is_empty()).then_some(out)
}

fn match_cld_assignments_to_slots(
    assignments: &[curvebook_stats::cld::CldGroupAssignment],
    slot_metas: &[CldSlotMeta<'_>],
    grouped_arrangement: GroupedArrangement,
    prefer_row_colon_col: bool,
    warnings: &mut Vec<ChartWarning>,
) -> Option<Vec<ResolvedCldSlot>> {
    let is_grouped = slot_metas.iter().any(|m| m.row_label.is_some());
    let mut matched_slots: Vec<(usize, f64)> = Vec::new();
    let mut labels = Vec::new();

    for assign in assignments {
        let pos_opt = if is_grouped {
            find_grouped_single_cell(slot_metas, assign.label.as_str(), prefer_row_colon_col, |m| m.row_label.map(|r| (r, m.col_label)))
        } else {
            find_ungrouped_slot_for_record(slot_metas, assign.group_index, assign.label.as_str(), &|m| SlotIdentity {
                group_key: m.group_key,
                cell: None,
                match_label: m.match_label,
                alt_label: m.alt_label,
                row_label: m.row_label,
                col_label: m.col_label,
            })
        };
        let Some(pos) = pos_opt else {
            continue;
        };
        let Some(meta) = slot_metas.get(pos) else {
            continue;
        };
        let x_pos = meta.x_pos;
        if let Some(&(_, prev_x)) = matched_slots.iter().find(|&&(prev_pos, prev_x)| prev_pos == pos || (prev_x - x_pos).abs() < 1e-6) {
            let reason = if matches!(grouped_arrangement, GroupedArrangement::Stacked | GroupedArrangement::Superimposed) {
                "stacked_cld_guarded"
            } else {
                "overlapping_cld_x_guarded"
            };
            warnings.push(ChartWarning::new(reason, format!("skipped compact letter display for overlapping groups at X={prev_x:.2}")));
            return None;
        }
        matched_slots.push((pos, x_pos));
        labels.push(ResolvedCldSlot { group_key: meta.group_key, label: assign.label.clone(), letters: assign.letters.clone() });
    }

    (!labels.is_empty()).then_some(labels)
}

#[doc(hidden)]
pub fn resolve_cld_overlay(
    graph: &GraphSheet,
    doc: &ProjectDocument,
    slot_metas: &[CldSlotMeta<'_>],
    warnings: &mut Vec<ChartWarning>,
) -> Option<ResolvedCldLabels> {
    if !matches!(
        graph.spec.pairwise_display_mode,
        PairwiseDisplayMode::CompactLetterDisplayOnly | PairwiseDisplayMode::BracketsAndCompactLetterDisplay
    ) {
        return None;
    }
    let cld_spec = graph.spec.compact_letter_display.as_ref()?;
    let Some(res) = doc.result_sheet(&cld_spec.result_sheet_id) else {
        warnings.push(ChartWarning::new("missing_cld_result", format!("CLD skipped: result sheet '{}' not found", cld_spec.result_sheet_id)));
        return None;
    };
    if let ResultStatus::Failed { message, .. } = &res.status {
        let detail = if message.trim().is_empty() { "result sheet failed" } else { message.trim() };
        warnings.push(ChartWarning::new("failed_cld_result", format!("CLD skipped: {detail}")));
        return None;
    }
    if matches!(res.status, ResultStatus::Dirty | ResultStatus::FrozenStale | ResultStatus::ImportedStale) {
        warnings.push(ChartWarning::new(
            "stale_cld_result",
            format!("CLD uses outdated result sheet '{}' ({:?}); data may have changed since calculation", cld_spec.result_sheet_id, res.status),
        ));
    }
    if let Some(res_src) = res.analysis.source_sheet_id.as_ref()
        && *res_src != graph.spec.primary_source_sheet_id
    {
        warnings.push(ChartWarning::new(
            "mismatched_cld_source",
            format!(
                "CLD skipped: result sheet '{}' targets source sheet '{}', not graph source '{}'",
                cld_spec.result_sheet_id, res_src, graph.spec.primary_source_sheet_id
            ),
        ));
        return None;
    }

    let options = CldOptions { ordering: cld_spec.ordering, uppercase: cld_spec.uppercase, alpha_override: cld_spec.alpha_override };
    let means_override = collect_cld_means_override(res, slot_metas);
    let cld_res = match compute_cld_from_result_sheet(res, means_override.as_deref(), options) {
        Ok(r) => r,
        Err(err) => {
            warnings.push(ChartWarning::new("incompatible_cld_result", format!("CLD skipped: {err}")));
            return None;
        }
    };
    let prefer_row_colon_col = matches!(res.analysis.kind, AnalysisKind::FactorialAnova(_));
    let labels =
        match_cld_assignments_to_slots(&cld_res.sorted_assignments, slot_metas, graph.spec.grouped_arrangement, prefer_row_colon_col, warnings)?;
    let resolved_style = crate::resolve_figure_style(doc, &graph.spec);
    let font_size_pt = if cld_spec.font_size_pt.is_finite() && cld_spec.font_size_pt > 0.0 { cld_spec.font_size_pt } else { 9.5 };
    let offset_pt = cld_spec.offset_pt.filter(|v| v.is_finite() && *v >= 0.0).unwrap_or(resolved_style.spacing_md_pt);
    let mut caption = format_cld_caption(res, cld_spec.alpha_override);
    if let Some(tag) = result_status_tag(res) {
        caption.push_str(&if tag == "stale" { String::from(" (stale)") } else { format!(" [{tag}]") });
    }
    Some(ResolvedCldLabels { font_size_pt, offset_pt, color: cld_spec.color, labels, caption, prefer_row_colon_col })
}

fn find_cld_bound_index(bounds: &[RenderedSlotBound], group_key: usize, label: &str, prefer_row_colon_col: bool) -> Option<usize> {
    if bounds.iter().any(|b| b.row_label.is_some()) {
        return bounds.iter().position(|b| b.group_key == group_key).or_else(|| {
            find_grouped_single_cell(bounds, label, prefer_row_colon_col, |b| b.row_label.as_deref().map(|rl| (rl, b.col_label.as_str())))
        });
    }
    find_matched_index(bounds, group_key, Some(label), |b| (b.group_key, b.label.as_str(), b.alt_label.as_str()))
}

#[doc(hidden)]
pub fn render_cld_labels(
    scene: &mut ChartScene,
    graph: &GraphSheet,
    cld: &ResolvedCldLabels,
    bounds: &mut [RenderedSlotBound],
    typography: &ExportTypography,
) {
    render_cld_labels_oriented(scene, graph, cld, bounds, false, typography);
}

pub(super) fn render_cld_labels_oriented(
    scene: &mut ChartScene,
    graph: &GraphSheet,
    cld: &ResolvedCldLabels,
    bounds: &mut [RenderedSlotBound],
    is_horizontal: bool,
    typography: &ExportTypography,
) {
    let title_floor_y: f64 = if graph.spec.title.trim().is_empty() { 4.0 } else { 24.0 };
    let max_x_floor = (scene.width_pt - 8.0).max(scene.plot_rect_pt.x + 12.0);
    for entry in &cld.labels {
        let Some(pos) = find_cld_bound_index(bounds, entry.group_key, entry.label.as_str(), cld.prefer_row_colon_col) else {
            continue;
        };
        let Some(bound) = bounds.get_mut(pos) else {
            continue;
        };
        let rich = RichText::plain(entry.letters.clone());
        let metrics = measure_text_pt_with_typography(&rich, cld.font_size_pt, typography, None);
        if is_horizontal {
            let label_w = metrics.width_pt.max(cld.font_size_pt * 0.6);
            let desired_x = (bound.val_ext_pt + cld.offset_pt).min((max_x_floor - label_w).max(scene.plot_rect_pt.x + 4.0));
            scene.primitives.push(ScenePrimitive::Text(PositionedText {
                rich,
                anchor_pt: PointPt::new(desired_x, bound.cat_pt + cld.font_size_pt * 0.35),
                anchor: TextAnchor::Start,
                font_size_pt: cld.font_size_pt,
                rotation_deg: 0.0,
                color: cld.color,
            }));
            bound.val_ext_pt = bound.val_ext_pt.max(desired_x + label_w + 2.0);
        } else {
            let label_h = metrics.height_pt().max(cld.font_size_pt);
            let min_baseline_y = title_floor_y + label_h + 2.0;
            let max_baseline_y = (scene.plot_rect_pt.bottom() - 6.0).max(min_baseline_y);
            let desired_y = bound.val_ext_pt - cld.offset_pt - 0.15 * cld.font_size_pt;
            let cld_y = crate::clamp_f64_safe(desired_y, min_baseline_y, max_baseline_y);

            scene.primitives.push(ScenePrimitive::Text(PositionedText {
                rich,
                anchor_pt: PointPt::new(bound.cat_pt, cld_y),
                anchor: TextAnchor::Middle,
                font_size_pt: cld.font_size_pt,
                rotation_deg: 0.0,
                color: cld.color,
            }));
            bound.val_ext_pt = bound.val_ext_pt.min(cld_y - label_h - 1.5);
        }
    }
    if !cld.caption.trim().is_empty() {
        let base_pt = cld.font_size_pt.clamp_or_lo(6.5, 7.5);
        let max_width_pt = (scene.width_pt - 12.0).max(40.0);
        let single_rich = RichText::plain(cld.caption.clone());
        let measured = measure_text_pt_with_typography(&single_rich, 5.0, typography, None);
        if measured.width_pt <= max_width_pt {
            let caption_pt = fit_bottom_caption_font_size_pt(&single_rich, base_pt, scene.width_pt, typography);
            let caption_y = (scene.height_pt - 4.0).max(scene.plot_rect_pt.bottom() + 12.0);
            scene.primitives.push(ScenePrimitive::Text(PositionedText {
                rich: single_rich,
                anchor_pt: PointPt::new(scene.width_pt * 0.5, caption_y),
                anchor: TextAnchor::Middle,
                font_size_pt: caption_pt,
                rotation_deg: 0.0,
                color: cld.color,
            }));
        } else {
            // Wrap to two lines at a word boundary so font size stays >= 5.0 pt on narrow figures (`F2.3`).
            let words: Vec<&str> = cld.caption.split_whitespace().collect();
            let mid = words.len() / 2;
            let mut best_split = mid.max(1);
            let mut best_diff = usize::MAX;
            for idx in 1..words.len() {
                let l1 = words.get(..idx).unwrap_or_default().iter().map(|w| w.len() + 1).sum::<usize>();
                let l2 = words.get(idx..).unwrap_or_default().iter().map(|w| w.len() + 1).sum::<usize>();
                let diff = l1.abs_diff(l2);
                if diff < best_diff {
                    best_diff = diff;
                    best_split = idx;
                }
            }
            let line1 = words.get(..best_split).unwrap_or_default().join(" ");
            let line2 = words.get(best_split..).unwrap_or_default().join(" ");
            let l1_pt = fit_bottom_caption_font_size_pt(&RichText::plain(line1.clone()), base_pt, scene.width_pt, typography);
            let l2_pt = fit_bottom_caption_font_size_pt(&RichText::plain(line2.clone()), base_pt, scene.width_pt, typography);
            let caption_pt = l1_pt.min(l2_pt).max(5.0);
            let line_h = caption_pt * 1.2;
            let y2 = (scene.height_pt - 3.0).max(scene.plot_rect_pt.bottom() + 12.0 + line_h);
            let y1 = y2 - line_h;
            for (text, y) in [(line1, y1), (line2, y2)] {
                if !text.is_empty() {
                    scene.primitives.push(ScenePrimitive::Text(PositionedText {
                        rich: RichText::plain(text),
                        anchor_pt: PointPt::new(scene.width_pt * 0.5, y),
                        anchor: TextAnchor::Middle,
                        font_size_pt: caption_pt,
                        rotation_deg: 0.0,
                        color: cld.color,
                    }));
                }
            }
        }
    }
}

fn render_horizontal_pairwise_brackets(
    scene: &mut ChartScene,
    bounds: &[RenderedSlotBound],
    resolved: Vec<ResolvedBracket>,
    max_bar_x: f64,
    typography: &ExportTypography,
) {
    let mut placed: Vec<(f64, f64, f64)> = Vec::with_capacity(resolved.len());
    for br in resolved {
        let metrics = measure_text_pt_with_typography(&br.label, br.font_size_pt, typography, None);
        let data_right_x = bounds
            .iter()
            .filter(|b| b.cat_pt >= br.x_lo - 1.0 && b.cat_pt <= br.x_hi + 1.0)
            .map(|b| b.val_ext_pt)
            .fold(scene.plot_rect_pt.x, f64::max);
        let label_w = metrics.width_pt.max(br.font_size_pt);
        let min_step = br.step_pt.max(label_w + 8.0);
        let mut bar_x = (data_right_x + 8.0).max(scene.plot_rect_pt.x + 8.0);
        for &(p0, p1, p_right) in &placed {
            if p1 >= br.x_lo - 2.0 && p0 <= br.x_hi + 2.0 {
                bar_x = bar_x.max(p_right + min_step);
            }
        }
        bar_x = crate::clamp_f64_safe(bar_x, scene.plot_rect_pt.x + 8.0, (max_bar_x - label_w).max(scene.plot_rect_pt.x + 8.0));
        emit_horizontal_bracket_geometry(&mut scene.primitives, &br, bar_x);
        scene.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: br.label,
            anchor_pt: PointPt::new(bar_x + 4.0, 0.5 * (br.x_lo + br.x_hi) + br.font_size_pt * 0.35),
            anchor: TextAnchor::Start,
            font_size_pt: br.font_size_pt,
            rotation_deg: 0.0,
            color: Rgba8::BLACK,
        }));
        placed.push((br.x_lo, br.x_hi, bar_x + label_w + 4.0));
    }
}

fn plan_vertical_brackets(
    resolved: Vec<ResolvedBracket>,
    bounds: &[RenderedSlotBound],
    plot_bottom_y: f64,
    legacy_v1: bool,
    typography: &ExportTypography,
) -> Vec<PlannedVerticalBracket> {
    let mut planned: Vec<PlannedVerticalBracket> = Vec::with_capacity(resolved.len());
    // Each placed entry stores `(eff_x_lo, eff_x_hi, bar_y, label_top_y, leg_h)`.
    let mut placed_v: Vec<(f64, f64, f64, f64, f64)> = Vec::with_capacity(resolved.len());
    let default_label_gap = if legacy_v1 { 3.0_f64 } else { 2.5_f64 };
    let tier_clearance = if legacy_v1 { 3.5_f64 } else { 4.0_f64 };

    for br in resolved {
        let metrics = measure_text_pt_with_typography(&br.label, br.font_size_pt, typography, None);
        let label_w = metrics.width_pt.max(br.font_size_pt * 0.8);
        let label_h = metrics.height_pt().max(br.font_size_pt);
        let leg_h = bracket_leg_height(br.style);
        let cx = 0.5 * (br.x_lo + br.x_hi);
        let eff_lo = br.x_lo.min(cx - 0.5 * label_w);
        let eff_hi = br.x_hi.max(cx + 0.5 * label_w);

        let data_top_y = bounds
            .iter()
            .filter(|b| b.cat_pt >= br.x_lo - 1.0 && b.cat_pt <= br.x_hi + 1.0)
            .map(|b| b.val_ext_pt)
            .fold(f64::INFINITY, f64::min)
            .min(plot_bottom_y);

        let initial_bar_y = (data_top_y - (leg_h + 3.0)).min(plot_bottom_y - 12.0);
        let mut bar_y = initial_bar_y;
        if legacy_v1 {
            for &(p_lo, p_hi, p_bar_y, p_top_y, _) in &placed_v {
                if p_hi >= eff_lo - 2.0 && p_lo <= eff_hi + 2.0 {
                    let clear_prev = (p_top_y - leg_h - tier_clearance).min(p_bar_y - br.step_pt);
                    bar_y = bar_y.min(clear_prev);
                }
            }
        } else {
            for _ in 0..=placed_v.len() {
                let mut bumped = false;
                let cand_top_y = bar_y - default_label_gap - label_h;
                let cand_bot_y = bar_y + leg_h;
                for &(p_lo, p_hi, p_bar_y, p_top_y, p_leg_h) in &placed_v {
                    if p_hi >= eff_lo - 2.0 && p_lo <= eff_hi + 2.0 {
                        let p_bot_y = p_bar_y + p_leg_h;
                        if cand_top_y < p_bot_y + tier_clearance && p_top_y < cand_bot_y + tier_clearance {
                            let clear_prev = (p_top_y - leg_h - tier_clearance).min(p_bar_y - br.step_pt);
                            if clear_prev < bar_y - 1e-6 {
                                bar_y = clear_prev;
                                bumped = true;
                            }
                        }
                    }
                }
                if !bumped {
                    break;
                }
            }
        }
        let label_top_y = bar_y - default_label_gap - label_h;
        placed_v.push((eff_lo, eff_hi, bar_y, label_top_y, leg_h));
        planned.push(PlannedVerticalBracket { br, initial_bar_y, raw_bar_y: bar_y, label_h });
    }
    planned
}

fn compute_vertical_bracket_compression(planned: &[PlannedVerticalBracket], ceiling_y: f64, legacy_v1: bool) -> ModernBracketLayoutParams {
    let default_label_gap = if legacy_v1 { 3.0_f64 } else { 2.5_f64 };
    let tier_clearance = if legacy_v1 { 3.5_f64 } else { 4.0_f64 };
    let highest_top_y = planned.iter().map(|p| p.raw_bar_y - default_label_gap - p.label_h).fold(f64::INFINITY, f64::min);
    let min_raw_bar_y = planned.iter().map(|p| p.raw_bar_y).fold(f64::INFINITY, f64::min);
    let max_label_h = planned.iter().map(|p| p.label_h).fold(0.0_f64, f64::max);
    let max_font_pt = planned.iter().map(|p| p.br.font_size_pt).fold(0.0_f64, f64::max);
    let anchor_y = if legacy_v1 {
        planned.iter().map(|p| p.raw_bar_y).fold(f64::NEG_INFINITY, f64::max)
    } else {
        planned.iter().map(|p| p.initial_bar_y).fold(f64::INFINITY, f64::min)
    };

    let compress = if highest_top_y < ceiling_y && anchor_y > ceiling_y + 6.0 {
        let prelim_avail = (anchor_y - ceiling_y).max(4.0);
        let prelim_needed = (anchor_y - highest_top_y).max(prelim_avail);
        let prelim_c = (prelim_avail / prelim_needed).clamp_or_lo(0.35, 1.0);
        let est_top_label_h = if legacy_v1 {
            (max_label_h * prelim_c.sqrt().clamp_or_lo(0.68, 1.0)).max(5.5)
        } else {
            (max_font_pt * prelim_c.clamp_or_lo(0.68, 1.0)).max(5.5)
        };
        let est_gap = (default_label_gap * prelim_c).max(if legacy_v1 { 1.5 } else { 1.8 });
        let target_min_bar_y = ceiling_y + est_top_label_h + est_gap;
        if anchor_y > target_min_bar_y + 2.0 && min_raw_bar_y < target_min_bar_y {
            let avail_bars = (anchor_y - target_min_bar_y).max(2.0);
            let needed_bars = (anchor_y - min_raw_bar_y).max(avail_bars);
            (avail_bars / needed_bars).clamp_or_lo(0.30, 1.0)
        } else {
            prelim_c
        }
    } else {
        1.0
    };

    let leg_scale = compress.clamp_or_lo(if legacy_v1 { 0.5 } else { 0.45 }, 1.0);
    let font_scale = if legacy_v1 { compress.sqrt().clamp_or_lo(0.68, 1.0) } else { compress.clamp_or_lo(0.68, 1.0) };
    let label_gap = (default_label_gap * compress).max(if legacy_v1 { 1.5 } else { 1.8 });
    ModernBracketLayoutParams { anchor_y, ceiling_y, compress, font_scale, label_gap, leg_scale, tier_clearance }
}

pub(super) fn render_pairwise_brackets_oriented(
    scene: &mut ChartScene,
    graph: &GraphSheet,
    doc: &ProjectDocument,
    bounds: &[RenderedSlotBound],
    is_horizontal: bool,
    typography: &ExportTypography,
) {
    if graph.spec.comparisons.is_empty() {
        return;
    }
    let mut resolved = resolve_brackets(graph, doc, bounds, &mut scene.warnings);
    let mut status_tags: Vec<String> = Vec::new();
    for tag in resolved.iter().filter_map(|br| br.status_tag) {
        if !status_tags.iter().any(|t| t == tag) {
            status_tags.push(tag.to_owned());
        }
    }
    if resolved.iter().any(|br| br.is_custom_label) {
        status_tags.push(String::from("custom text"));
    }
    let shown_live = resolved.iter().filter(|br| !br.is_custom_label).count();
    super::comparison_family::emit_bracket_family_disclosure(scene, graph, doc, &mut status_tags, shown_live, typography);
    if resolved.is_empty() {
        return;
    }
    for br in &resolved {
        if br.is_custom_label {
            scene.custom_bracket_labels.push(br.label.plain_text());
        }
    }

    // Sort shortest spans first so wider comparison brackets auto-stack cleanly beyond inner ones.
    resolved.sort_by(|a, b| {
        let span_a = a.slot_a_idx.abs_diff(a.slot_b_idx);
        let span_b = b.slot_a_idx.abs_diff(b.slot_b_idx);
        span_a.cmp(&span_b).then_with(|| a.x_lo.total_cmp(&b.x_lo))
    });

    let title_floor_y: f64 = if graph.spec.title.trim().is_empty() { 4.0 } else { 24.0 };
    let max_bar_x = (scene.width_pt - 14.0).max(scene.plot_rect_pt.x + 12.0);

    if is_horizontal {
        render_horizontal_pairwise_brackets(scene, bounds, resolved, max_bar_x, typography);
        return;
    }

    let style = crate::resolve_figure_style(doc, &graph.spec);
    let legacy_v1 = matches!(style.profile, curvebook_doc::FigureStyleProfile::LegacyV1);
    let planned = plan_vertical_brackets(resolved, bounds, scene.plot_rect_pt.bottom(), legacy_v1, typography);
    let subtitle_floor = crate::scales::dispersion::dispersion_subtitle_bottom_y(&graph.spec, doc, &style, typography, scene).unwrap_or(0.0);
    let ceiling_y = (title_floor_y + 3.0).max(subtitle_floor + 3.0);
    let params = compute_vertical_bracket_compression(&planned, ceiling_y, legacy_v1);

    if legacy_v1 {
        for item in planned {
            let font_size_pt = (item.br.font_size_pt * params.font_scale).max(5.5);
            let min_bar_y = ceiling_y + font_size_pt + params.label_gap;
            let max_bar_y = (scene.plot_rect_pt.bottom() - 8.0).max(min_bar_y);
            let bar_y = if params.compress < 1.0 {
                let scaled = params.anchor_y - (params.anchor_y - item.raw_bar_y) * params.compress;
                crate::clamp_f64_safe(scaled, min_bar_y, max_bar_y)
            } else {
                crate::clamp_f64_safe(item.raw_bar_y, min_bar_y, max_bar_y)
            };

            emit_bracket_geometry(&mut scene.primitives, &item.br, bar_y, params.leg_scale);
            let half_w = 0.5 * measure_text_pt_with_typography(&item.br.label, font_size_pt, typography, None).width_pt;
            let lo_x = (2.0 + half_w).min(scene.width_pt * 0.5);
            let label_x = crate::clamp_f64_safe(0.5 * (item.br.x_lo + item.br.x_hi), lo_x, (scene.width_pt - 2.0 - half_w).max(lo_x));
            scene.primitives.push(ScenePrimitive::Text(PositionedText {
                rich: item.br.label,
                anchor_pt: PointPt::new(label_x, bar_y - params.label_gap),
                anchor: TextAnchor::Middle,
                font_size_pt,
                rotation_deg: 0.0,
                color: Rgba8::BLACK,
            }));
        }
        return;
    }

    finalize_and_emit_modern_vertical_brackets(scene, planned, params, typography);
}

struct PlannedVerticalBracket {
    br: ResolvedBracket,
    initial_bar_y: f64,
    raw_bar_y: f64,
    label_h: f64,
}

struct ModernBracketLayoutParams {
    anchor_y: f64,
    ceiling_y: f64,
    compress: f64,
    font_scale: f64,
    label_gap: f64,
    leg_scale: f64,
    tier_clearance: f64,
}

struct FinalizedVerticalBracket {
    bar_y: f64,
    font_size_pt: f64,
    label_gap: f64,
    label_x_lo: f64,
    label_x_hi: f64,
    label_top_y: f64,
    eff_lo: f64,
    eff_hi: f64,
    leg_len: f64,
}

struct ModernLayoutPassConfig {
    font_scale: f64,
    min_font_pt: f64,
    label_gap: f64,
    leg_scale: f64,
    clearance: f64,
}

fn compute_modern_vertical_layout_pass(
    planned: &[PlannedVerticalBracket],
    plot_bottom_y: f64,
    params: &ModernBracketLayoutParams,
    cfg: &ModernLayoutPassConfig,
    typography: &ExportTypography,
) -> Vec<FinalizedVerticalBracket> {
    let mut out: Vec<FinalizedVerticalBracket> = Vec::with_capacity(planned.len());
    for item in planned {
        let font_size_pt = (item.br.font_size_pt * cfg.font_scale).max(item.br.font_size_pt.min(cfg.min_font_pt));
        let metrics = measure_text_pt_with_typography(&item.br.label, font_size_pt, typography, None);
        let label_w = metrics.width_pt.max(font_size_pt * 0.8);
        let label_ascent = metrics.ascent_pt.max(font_size_pt * 0.80);
        let leg_len = nominal_bracket_leg_len(item.br.style, cfg.leg_scale);
        let cx = 0.5 * (item.br.x_lo + item.br.x_hi);
        let label_x_lo = cx - 0.5 * label_w;
        let label_x_hi = cx + 0.5 * label_w;
        let eff_lo = item.br.x_lo.min(label_x_lo);
        let eff_hi = item.br.x_hi.max(label_x_hi);

        let min_bar_y = params.ceiling_y + label_ascent + cfg.label_gap;
        let max_bar_y = (plot_bottom_y - 8.0).max(min_bar_y);
        let mut bar_y = if params.compress < 1.0 && item.raw_bar_y <= params.anchor_y {
            let scaled = params.anchor_y - (params.anchor_y - item.raw_bar_y) * params.compress;
            crate::clamp_f64_safe(scaled, min_bar_y, max_bar_y)
        } else {
            crate::clamp_f64_safe(item.raw_bar_y, min_bar_y, max_bar_y)
        };

        for _ in 0..=out.len() {
            let mut bumped = false;
            let cand_top_y = bar_y - cfg.label_gap - label_ascent;
            let cand_bot_y = bar_y + leg_len;
            for prev in &out {
                if prev.eff_hi >= eff_lo - 2.0 && prev.eff_lo <= eff_hi + 2.0 {
                    let prev_bot_y = prev.bar_y + prev.leg_len;
                    if cand_top_y < prev_bot_y + cfg.clearance && prev.label_top_y < cand_bot_y + cfg.clearance {
                        let clear_prev = prev.label_top_y - leg_len - cfg.clearance;
                        if clear_prev < bar_y - 1e-6 {
                            bar_y = clear_prev;
                            bumped = true;
                        }
                    }
                }
            }
            if !bumped {
                break;
            }
        }

        let label_top_y = bar_y - cfg.label_gap - label_ascent;
        out.push(FinalizedVerticalBracket {
            bar_y,
            font_size_pt,
            label_gap: cfg.label_gap,
            label_x_lo,
            label_x_hi,
            label_top_y,
            eff_lo,
            eff_hi,
            leg_len,
        });
    }
    out
}

fn clamp_modern_bracket_legs_to_clear_labels(planned: &[PlannedVerticalBracket], finalized: &mut [FinalizedVerticalBracket]) {
    for i in 0..finalized.len() {
        let (Some(cur_fin), Some(cur_plan)) = (finalized.get(i), planned.get(i)) else {
            continue;
        };
        let mut safe_leg = cur_fin.leg_len;
        if safe_leg <= 0.0 {
            continue;
        }
        let bar_y = cur_fin.bar_y;
        let x_lo = cur_plan.br.x_lo;
        let x_hi = cur_plan.br.x_hi;
        for (j, (other, other_plan)) in finalized.iter().zip(planned.iter()).enumerate() {
            if i == j {
                continue;
            }
            let leg_hits_label_x = (x_lo >= other.label_x_lo - 1.5 && x_lo <= other.label_x_hi + 1.5)
                || (x_hi >= other.label_x_lo - 1.5 && x_hi <= other.label_x_hi + 1.5);
            if leg_hits_label_x && other.bar_y > bar_y {
                safe_leg = safe_leg.min((other.label_top_y - bar_y - 1.2).max(0.0));
            }
            let other_br = &other_plan.br;
            let leg_hits_bar_x =
                (x_lo >= other_br.x_lo - 1.0 && x_lo <= other_br.x_hi + 1.0) || (x_hi >= other_br.x_lo - 1.0 && x_hi <= other_br.x_hi + 1.0);
            if leg_hits_bar_x && other.bar_y > bar_y {
                safe_leg = safe_leg.min((other.bar_y - bar_y - 1.2).max(0.0));
            }
        }
        if let Some(slot) = finalized.get_mut(i) {
            slot.leg_len = safe_leg;
        }
    }
}

fn finalize_and_emit_modern_vertical_brackets(
    scene: &mut ChartScene,
    planned: Vec<PlannedVerticalBracket>,
    params: ModernBracketLayoutParams,
    typography: &ExportTypography,
) {
    let plot_bottom_y = scene.plot_rect_pt.bottom();
    let post_clearance = (params.tier_clearance * params.compress).max(1.6);
    let mut finalized = compute_modern_vertical_layout_pass(
        &planned,
        plot_bottom_y,
        &params,
        &ModernLayoutPassConfig {
            font_scale: params.font_scale,
            min_font_pt: 5.5,
            label_gap: params.label_gap,
            leg_scale: params.leg_scale,
            clearance: post_clearance,
        },
        typography,
    );
    let min_top_y = finalized.iter().map(|f| f.label_top_y).fold(f64::INFINITY, f64::min);
    if min_top_y < params.ceiling_y {
        let tight_cfg = ModernLayoutPassConfig {
            font_scale: (params.font_scale * 0.88).clamp_or_lo(0.58, 1.0),
            min_font_pt: 5.0,
            label_gap: (params.label_gap * 0.80).max(1.3),
            leg_scale: (params.leg_scale * 0.70).clamp_or_lo(0.30, 1.0),
            clearance: 1.2,
        };
        finalized = compute_modern_vertical_layout_pass(&planned, plot_bottom_y, &params, &tight_cfg, typography);
        let tight_min_top_y = finalized.iter().map(|f| f.label_top_y).fold(f64::INFINITY, f64::min);
        if tight_min_top_y < params.ceiling_y {
            let compact_cfg = ModernLayoutPassConfig {
                font_scale: (params.font_scale * 0.78).clamp_or_lo(0.55, 1.0),
                min_font_pt: 5.0,
                label_gap: 1.0,
                leg_scale: 0.25,
                clearance: 0.8,
            };
            finalized = compute_modern_vertical_layout_pass(&planned, plot_bottom_y, &params, &compact_cfg, typography);
        }
    }

    let final_min_top_y = finalized.iter().map(|f| f.label_top_y).fold(f64::INFINITY, f64::min);
    if final_min_top_y < params.ceiling_y {
        let stack_bot_y = finalized.iter().map(|f| f.bar_y).fold(f64::NEG_INFINITY, f64::max);
        let avail = (stack_bot_y - params.ceiling_y).max(1.0);
        let needed = (stack_bot_y - final_min_top_y).max(avail);
        let scale = (avail / needed).clamp_or_lo(0.25, 1.0);
        for f in &mut finalized {
            let label_h = f.bar_y - f.label_top_y;
            let new_top_y = stack_bot_y - (stack_bot_y - f.label_top_y) * scale;
            let clamped_top = new_top_y.max(params.ceiling_y);
            f.label_top_y = clamped_top;
            f.bar_y = clamped_top + label_h;
        }
    }

    clamp_modern_bracket_legs_to_clear_labels(&planned, &mut finalized);

    for (item, fin) in planned.into_iter().zip(finalized) {
        emit_bracket_geometry_with_leg_len(&mut scene.primitives, &item.br, fin.bar_y, fin.leg_len);
        let half_w = 0.5 * measure_text_pt_with_typography(&item.br.label, fin.font_size_pt, typography, None).width_pt;
        let lo_x = (2.0 + half_w).min(scene.width_pt * 0.5);
        let label_x = crate::clamp_f64_safe(0.5 * (item.br.x_lo + item.br.x_hi), lo_x, (scene.width_pt - 2.0 - half_w).max(lo_x));
        scene.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: item.br.label,
            anchor_pt: PointPt::new(label_x, fin.bar_y - fin.label_gap),
            anchor: TextAnchor::Middle,
            font_size_pt: fin.font_size_pt,
            rotation_deg: 0.0,
            color: Rgba8::BLACK,
        }));
    }
}

pub(super) fn resolve_brackets(
    graph: &GraphSheet,
    doc: &ProjectDocument,
    bounds: &[RenderedSlotBound],
    warnings: &mut Vec<ChartWarning>,
) -> Vec<ResolvedBracket> {
    let info_id = primary_info_sheet_id(doc, &graph.spec.primary_source_sheet_id);
    let mut out = Vec::with_capacity(graph.spec.comparisons.len());
    let mut warned_stale_sheets: Vec<&str> = Vec::new();
    for spec in &graph.spec.comparisons {
        let res_opt = doc.result_sheet(&spec.result_sheet_id);
        if let Some(res) = res_opt
            && let ResultStatus::Failed { message, .. } = &res.status
        {
            let detail = if message.trim().is_empty() { "result sheet failed" } else { message.trim() };
            warnings.push(ChartWarning::new("failed_comparison_result", format!("comparison bracket skipped: {detail}")));
            continue;
        }
        let needs_result = !matches!(spec.label_mode, BracketLabelMode::Custom(_)) || spec.hide_if_non_significant;
        if needs_result
            && let Some(res) = res_opt
            && matches!(res.status, ResultStatus::Dirty | ResultStatus::FrozenStale | ResultStatus::ImportedStale)
            && !warned_stale_sheets.contains(&spec.result_sheet_id.as_str())
        {
            warned_stale_sheets.push(spec.result_sheet_id.as_str());
            warnings.push(ChartWarning::new(
                "stale_comparison_result",
                format!(
                    "comparison brackets use outdated result sheet '{}' ({:?}); data may have changed since calculation",
                    spec.result_sheet_id, res.status
                ),
            ));
        }
        if needs_result
            && let Some(res) = res_opt
            && let Some(res_src) = res.analysis.source_sheet_id.as_ref()
            && *res_src != graph.spec.primary_source_sheet_id
        {
            warnings.push(ChartWarning::new(
                "mismatched_comparison_source",
                format!(
                    "comparison bracket {} vs {} skipped: result sheet '{}' targets source sheet '{}', not graph source '{}'",
                    spec.group_a, spec.group_b, spec.result_sheet_id, res_src, graph.spec.primary_source_sheet_id
                ),
            ));
            continue;
        }
        let rec_opt = res_opt.and_then(|res| find_bracket_record(res, spec));

        if spec.hide_if_non_significant {
            let Some(rec) = rec_opt else {
                continue;
            };
            if !rec.significant {
                continue;
            }
        }

        let Some(label) = build_bracket_label(spec, res_opt, rec_opt, doc, info_id, warnings) else {
            continue;
        };
        let (idx_a, idx_b) = match resolve_bracket_slot_indices(bounds, spec, res_opt, rec_opt, |b| SlotIdentity {
            group_key: b.group_key,
            cell: b.cell,
            match_label: b.label.as_str(),
            alt_label: b.alt_label.as_str(),
            row_label: b.row_label.as_deref(),
            col_label: b.col_label.as_str(),
        }) {
            Ok(pair) => pair,
            Err(BracketSlotMiss::MarginalMainEffect) => {
                let (la, lb) = rec_opt.map_or(("", ""), |r| (r.label_a.as_str(), r.label_b.as_str()));
                warnings.push(ChartWarning::new(
                    "marginal_comparison_bracket_skipped",
                    format!(
                        "skipped marginal main-effect comparison bracket ({la} vs {lb}): grouped graphs require cell-level simple-effect comparisons"
                    ),
                ));
                continue;
            }
            Err(BracketSlotMiss::MissingGroup) => {
                warnings.push(ChartWarning::new(
                    "missing_comparison_group",
                    format!("comparison bracket {} vs {} skipped: target group not plotted", spec.group_a, spec.group_b),
                ));
                continue;
            }
        };
        let (Some(slot_a), Some(slot_b)) = (bounds.get(idx_a), bounds.get(idx_b)) else {
            continue;
        };
        if (slot_a.cat_pt - slot_b.cat_pt).abs() < 1e-6 {
            if matches!(graph.spec.grouped_arrangement, GroupedArrangement::Stacked) {
                warnings.push(ChartWarning::new(
                    "stacked_bracket_guarded",
                    format!("skipped intra-stack comparison bracket ({}, {}) at X={:.1}", spec.group_a, spec.group_b, slot_a.cat_pt),
                ));
            }
            continue;
        }
        let resolved_style = crate::resolve_figure_style(doc, &graph.spec);
        out.push(ResolvedBracket {
            slot_a_idx: idx_a,
            slot_b_idx: idx_b,
            x_lo: slot_a.cat_pt.min(slot_b.cat_pt),
            x_hi: slot_a.cat_pt.max(slot_b.cat_pt),
            style: spec.style,
            label,
            is_custom_label: matches!(spec.label_mode, BracketLabelMode::Custom(_)),
            status_tag: (!matches!(spec.label_mode, BracketLabelMode::Custom(_))).then(|| res_opt.and_then(result_status_tag)).flatten(),
            stroke_width_pt: if spec.stroke_width_pt > 0.0 { spec.stroke_width_pt } else { resolved_style.axis_pt },
            font_size_pt: if spec.font_size_pt > 0.0 { spec.font_size_pt } else { resolved_style.annotation_pt },
            step_pt: match spec.bracket_step_pt {
                Some(v) if v > 0.0 => v,
                Some(_) => 14.0,
                None => resolved_style.spacing_xl_pt,
            },
        });
    }
    out
}

fn result_status_tag(res: &ResultSheet) -> Option<&'static str> {
    match res.status {
        ResultStatus::Dirty => Some("stale"),
        ResultStatus::FrozenStale => Some("Frozen (stale)"),
        ResultStatus::ImportedStale => Some("Imported (stale)"),
        ResultStatus::Imported => Some("Imported"),
        ResultStatus::UpToDate if res.is_imported() => Some("Imported"),
        _ => None,
    }
}

pub(super) fn fit_bottom_caption_font_size_pt_pub(rich: &RichText, max_pt: f64, width_pt: f64, typography: &ExportTypography) -> f64 {
    fit_bottom_caption_font_size_pt(rich, max_pt, width_pt, typography)
}

fn comparison_threshold(res: &ResultSheet, rec: &PairwiseComparisonRecord) -> f64 {
    let ci_alpha = res.analysis.confidence_level.alpha();
    let candidate = match &res.analysis.kind {
        AnalysisKind::MultipleRowTTests(s) => Some(s.multiplicity.threshold),
        AnalysisKind::PValueStack(s) => Some(s.threshold),
        kind => kind.multiplicity_spec().map(|m| if rec.is_fdr_q { m.threshold } else { m.effective_significance_alpha(ci_alpha) }),
    };
    candidate.filter(|&t| t.is_finite() && t > 0.0 && t < 1.0).unwrap_or(ci_alpha)
}

fn build_bracket_label(
    spec: &PairwiseBracketSpec,
    res_opt: Option<&curvebook_doc::ResultSheet>,
    rec_opt: Option<&PairwiseComparisonRecord>,
    doc: &ProjectDocument,
    info_id: Option<&curvebook_doc::SheetId>,
    warnings: &mut Vec<ChartWarning>,
) -> Option<RichText> {
    if let BracketLabelMode::Custom(raw) = &spec.label_mode {
        return Some(expand_doc_text(raw, doc, info_id));
    }
    let (Some(res), Some(rec)) = (res_opt, rec_opt) else {
        warnings.push(ChartWarning::new(
            "missing_comparison_record",
            format!("pairwise comparison ({}, {}) not found in '{}'", spec.group_a, spec.group_b, spec.result_sheet_id),
        ));
        return None;
    };
    match &spec.label_mode {
        BracketLabelMode::SummaryStars => {
            let alpha = comparison_threshold(res, rec);
            let stars = match (rec.significant, res.analysis.p_value_format.stars_at_alpha(rec.raw_p_or_q, alpha)) {
                (false, _) => "ns",
                (true, "ns") => "*",
                (true, s) => s,
            };
            Some(RichText::plain(stars))
        }
        BracketLabelMode::NumericPOrQ => {
            let mut text = format_pvalue_label(rec.raw_p_or_q, res.analysis.p_value_format, true, false, &LocaleNumberPolicy::default());
            if rec.is_fdr_q
                && let Some(rest) = text.strip_prefix('P')
            {
                text = format!("q{rest}");
            }
            Some(RichText::plain(text))
        }
        BracketLabelMode::Custom(_) => None,
    }
}

fn emit_horizontal_bracket_geometry(primitives: &mut Vec<ScenePrimitive>, br: &ResolvedBracket, bar_x: f64) {
    let stroke = StrokePaint::solid(Rgba8::BLACK, br.stroke_width_pt);
    let path = match br.style {
        BracketStyle::FlatLine => Path2D::line(PointPt::new(bar_x, br.x_lo), PointPt::new(bar_x, br.x_hi)),
        BracketStyle::HalfTick => bracket_legs_path(br.x_lo, br.x_hi, bar_x, 2.5, true),
        BracketStyle::Square => bracket_legs_path(br.x_lo, br.x_hi, bar_x, 4.0, true),
        BracketStyle::CurlyBrace => curly_brace_path(br.x_lo, br.x_hi, bar_x, 4.0, true),
    };
    primitives.push(ScenePrimitive::Path { path, fill: None, stroke: Some(stroke), clip: None });
}

fn bracket_leg_height(style: BracketStyle) -> f64 {
    match style {
        BracketStyle::FlatLine => 0.0,
        BracketStyle::HalfTick => 2.5,
        BracketStyle::Square => 5.0,
        BracketStyle::CurlyBrace => 4.5,
    }
}

fn nominal_bracket_leg_len(style: BracketStyle, leg_scale: f64) -> f64 {
    match style {
        BracketStyle::FlatLine => 0.0,
        BracketStyle::HalfTick => (2.5 * leg_scale).max(1.2),
        BracketStyle::Square => (4.5 * leg_scale).max(1.6),
        BracketStyle::CurlyBrace => (4.0 * leg_scale).max(1.6),
    }
}

fn emit_bracket_geometry(primitives: &mut Vec<ScenePrimitive>, br: &ResolvedBracket, bar_y: f64, leg_scale: f64) {
    let leg_len = match br.style {
        BracketStyle::FlatLine => 0.0,
        BracketStyle::HalfTick => (2.5 * leg_scale).max(1.5),
        BracketStyle::Square => (5.0 * leg_scale).max(2.0),
        BracketStyle::CurlyBrace => (4.5 * leg_scale).max(2.0),
    };
    emit_bracket_geometry_with_leg_len(primitives, br, bar_y, leg_len);
}

fn emit_bracket_geometry_with_leg_len(primitives: &mut Vec<ScenePrimitive>, br: &ResolvedBracket, bar_y: f64, leg_len: f64) {
    let stroke = StrokePaint::solid(Rgba8::BLACK, br.stroke_width_pt);
    let clamped = leg_len.max(0.0);
    let path = match br.style {
        BracketStyle::FlatLine => Path2D::line(PointPt::new(br.x_lo, bar_y), PointPt::new(br.x_hi, bar_y)),
        BracketStyle::HalfTick | BracketStyle::Square => bracket_legs_path(br.x_lo, br.x_hi, bar_y, clamped, false),
        BracketStyle::CurlyBrace => curly_brace_path(br.x_lo, br.x_hi, bar_y, clamped, false),
    };
    primitives.push(ScenePrimitive::Path { path, fill: None, stroke: Some(stroke), clip: None });
}

fn bracket_legs_path(a0: f64, a1: f64, bar: f64, tick_len: f64, horizontal: bool) -> Path2D {
    let pt = |along: f64, perp: f64| if horizontal { PointPt::new(perp, along) } else { PointPt::new(along, perp) };
    let tip = if horizontal { bar - tick_len } else { bar + tick_len };
    Path2D { commands: vec![PathCmd::MoveTo(pt(a0, tip)), PathCmd::LineTo(pt(a0, bar)), PathCmd::LineTo(pt(a1, bar)), PathCmd::LineTo(pt(a1, tip))] }
}

fn curly_brace_path(a0: f64, a1: f64, bar: f64, amp: f64, horizontal: bool) -> Path2D {
    let pt = |along: f64, perp: f64| if horizontal { PointPt::new(perp, along) } else { PointPt::new(along, perp) };
    let mid = 0.5 * (a0 + a1);
    let (base, peak) = if horizontal { (bar - amp, bar + 1.5) } else { (bar + amp, bar - 1.5) };
    Path2D {
        commands: vec![
            PathCmd::MoveTo(pt(a0, base)),
            PathCmd::CubicTo { c1: pt(a0, bar), c2: pt(mid, base), to: pt(mid, peak) },
            PathCmd::CubicTo { c1: pt(mid, base), c2: pt(a1, bar), to: pt(a1, base) },
        ],
    }
}
#[cfg(test)]
#[path = "brackets_cld_tests.rs"]
mod tests;
