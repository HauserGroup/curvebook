//! Contrast-family forest-plot extraction and `SP8.6`/`FIG-A4` coverage disclosure (`R38.38`).
//!
//! Plots complete `ResultTabKind::MultipleComparisons` families against the correct null (`0` for
//! differences/log-ratios, `1` for ratios/OR/HR/RR), honors all three
//! [`IntervalCoverage`] branches (`Simultaneous`, `Marginal`, `Omitted`), preserves
//! unavailable/unestimable rows with explicit reasons, and reuses `R38.13`'s family disclosure so
//! display filtering never changes the underlying adjustment set or family identity.

use curvebook_doc::{CiBound, GraphSheet, IntervalCoverage, ResultCell, ResultSheet, ResultTab, ResultTabKind};
use curvebook_math::ConfidenceLevel;
use curvebook_palette::{LineDashStyle, Rgba8};

use super::roc_forest::{ForestEntry, title_implies_ratio_scale};
use super::scatter_common::format_diag_compact_value;
use crate::column_grouped::describe_comparison_family_disclosure;
use crate::scene::{ChartScene, ChartWarning, Path2D, PathCmd, PointPt, RectPt, ScenePrimitive};
use crate::survival_cat::solid_stroke;

/// Returns `true` when `tab` is a `MultipleComparisons` contrast-family tab.
pub(super) fn is_contrast_family_tab(tab: &ResultTab) -> bool {
    tab.kind == ResultTabKind::MultipleComparisons && !tab.rows.is_empty()
}

/// Returns `true` when `res` carries at least one `MultipleComparisons` contrast-family tab.
pub(super) fn is_contrast_family_result(res: &ResultSheet) -> bool {
    res.tabs.iter().any(is_contrast_family_tab)
}

/// Extracted contrast-family metadata passed from `contrast_forest` to `roc_forest`.
pub(super) struct ContrastForestExtracted {
    pub(super) entries: Vec<ForestEntry>,
    pub(super) is_ratio_scale: bool,
    pub(super) is_log_difference: bool,
    pub(super) confidence: ConfidenceLevel,
    pub(super) coverage: Option<IntervalCoverage>,
    pub(super) is_fdr: bool,
    pub(super) is_unadjusted: bool,
    pub(super) disclosure_label: Option<String>,
}

fn find_est_col(tab: &ResultTab) -> Option<usize> {
    let is_excluded = |l: &str| {
        l.contains("ci")
            || l.contains("se ")
            || l == "se"
            || l.contains("std. error")
            || l.contains("p value")
            || l.contains("p-value")
            || l.contains("raw p")
            || l.contains("adjusted p")
            || l.contains("unadjusted p")
            || l.contains("fdr q")
            || l.contains("statistic")
            || l == "df"
            || l.contains("significant")
    };
    tab.column_headers
        .iter()
        .position(|h| {
            let l = h.to_ascii_lowercase();
            !is_excluded(&l)
                && !l.contains("concentration")
                && (l.contains("diff") || l.contains("ratio") || l.contains("shift") || l.contains("contrast") || l == "hr" || l == "or" || l == "rr")
        })
        .or_else(|| {
            tab.column_headers.iter().position(|h| {
                let l = h.to_ascii_lowercase();
                !is_excluded(&l) && l.contains("estimate")
            })
        })
        .or_else(|| {
            tab.column_headers.iter().position(|h| {
                let l = h.to_ascii_lowercase();
                !is_excluded(&l)
            })
        })
}

/// Back-transformed ratio column of a lognormal contrast family and the column of its interval.
fn find_back_transformed_ratio_cols(tab: &ResultTab) -> Option<(usize, Option<usize>)> {
    let position = |needle: &str| tab.column_headers.iter().position(|h| h.contains(needle));
    position("Geometric Mean Ratio").map(|est| (est, position("CI of Ratio")))
}

fn has_log_x_axis(spec: &curvebook_doc::GraphSpec) -> bool {
    use curvebook_doc::AxisScale;
    spec.x_axis.segments.first().is_some_and(|s| matches!(s.scale, AxisScale::Log10 | AxisScale::Log2 | AxisScale::Ln))
}

fn find_ci_col(tab: &ResultTab) -> Option<usize> {
    tab.column_headers
        .iter()
        .position(|h| h.to_ascii_lowercase().contains("ci"))
        .filter(|&idx| tab.rows.iter().any(|r| matches!(r.get(idx), Some(ResultCell::ConfidenceInterval { .. }))))
        .or_else(|| tab.rows.iter().find_map(|r| r.iter().position(|c| matches!(c, ResultCell::ConfidenceInterval { .. }))))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ContrastPColumnKind {
    FdrQ,
    AdjustedP,
    UnadjustedP,
}

fn find_adj_p_col(tab: &ResultTab) -> Option<(usize, ContrastPColumnKind)> {
    if let Some(idx) = tab.column_headers.iter().position(|h| {
        let l = h.to_ascii_lowercase();
        l.contains("fdr") || l.contains("q value") || l.contains("q-value")
    }) {
        return Some((idx, ContrastPColumnKind::FdrQ));
    }
    if let Some(idx) = tab.column_headers.iter().position(|h| {
        let l = h.to_ascii_lowercase();
        !l.contains("unadj") && (l.contains("adjusted p") || l.contains("adj. p") || l.contains("adj p") || l.contains("p_adj") || l.contains("padj"))
    }) {
        return Some((idx, ContrastPColumnKind::AdjustedP));
    }
    if let Some(idx) = tab.column_headers.iter().position(|h| {
        let l = h.to_ascii_lowercase();
        l.contains("unadjusted p") || l.contains("unadj. p") || l.contains("unadj p") || l.contains("raw p") || l == "p value" || l == "p-value"
    }) {
        return Some((idx, ContrastPColumnKind::UnadjustedP));
    }
    None
}

fn find_sig_col(tab: &ResultTab) -> Option<usize> {
    tab.column_headers.iter().position(|h| h.to_ascii_lowercase().contains("significant"))
}

fn resolve_coverage(tab: &ResultTab, ci_col: Option<usize>, res: &ResultSheet) -> Option<IntervalCoverage> {
    let header_ci = ci_col.and_then(|c| tab.column_headers.get(c)).map(|h| h.to_ascii_lowercase()).unwrap_or_default();
    if header_ci.contains("simultaneous") {
        return Some(IntervalCoverage::Simultaneous);
    }
    if header_ci.contains("marginal") {
        return Some(IntervalCoverage::Marginal);
    }
    if let Some(spec) = res.analysis.kind.multiplicity_spec() {
        let spec_cov = spec.method.interval_coverage();
        if spec_cov == IntervalCoverage::Omitted {
            return Some(IntervalCoverage::Omitted);
        }
        if !spec.report_confidence_intervals || ci_col.is_none() {
            return Some(IntervalCoverage::Omitted);
        }
        return Some(spec_cov);
    }
    if ci_col.is_none() { Some(IntervalCoverage::Omitted) } else { None }
}

fn cell_p_value(cell: Option<&ResultCell>) -> Option<f64> {
    match cell? {
        ResultCell::PValue { raw, .. } => raw.is_finite().then_some(*raw),
        ResultCell::Number { value, .. } => value.is_finite().then_some(*value),
        _ => None,
    }
}

fn format_p_label(is_fdr: bool, is_unadjusted: bool, p_val: Option<f64>) -> String {
    let tag = if is_fdr {
        "FDR q"
    } else if is_unadjusted {
        "unadj. P"
    } else {
        "adj. P"
    };
    match p_val {
        Some(p) if p < 0.0001 => format!("{tag} < 0.0001"),
        Some(p) => format!("{tag} = {}", format_diag_compact_value(p)),
        None => format!("{tag} unavailable"),
    }
}

fn unavailable_reason_from_row(tab: &ResultTab, row: &[ResultCell], est_col: Option<usize>) -> String {
    if let Some(ResultCell::Text(t)) = est_col.and_then(|c| row.get(c))
        && !t.trim().is_empty()
    {
        return format!("unavailable ({})", t.trim());
    }
    if let Some(se_col) = tab.column_headers.iter().position(|h| h.to_ascii_lowercase().starts_with("se"))
        && let Some(se) = row.get(se_col).and_then(ResultCell::as_f64)
        && se == 0.0
    {
        return String::from("unavailable (SE = 0)");
    }
    if tab.footnotes.iter().any(|f| f.to_ascii_lowercase().contains("unestimable") || f.to_ascii_lowercase().contains("insufficient")) {
        return String::from("unavailable (unestimable)");
    }
    String::from("unavailable (no estimate)")
}

/// Extract a full contrast-family forest plot from `res`'s `MultipleComparisons` tab.
pub(super) fn extract_contrast_forest_entries(
    graph: &GraphSheet,
    res: &ResultSheet,
    warnings: &mut Vec<ChartWarning>,
) -> Option<ContrastForestExtracted> {
    let mc_tabs: Vec<&ResultTab> = res.tabs.iter().filter(|t| is_contrast_family_tab(t)).collect();
    let &first_tab = mc_tabs.first()?;
    let tab = graph.spec.forest_family_tab_id.as_deref().and_then(|want| mc_tabs.iter().copied().find(|t| t.id == want)).unwrap_or(first_tab);
    if mc_tabs.len() > 1 {
        let others: Vec<&str> = mc_tabs.iter().filter(|t| t.id != tab.id).map(|t| t.title.as_str()).collect();
        warnings.push(ChartWarning::notice(
            "multiple_contrast_families",
            format!("Plotting family '{}'; other comparison families not shown: {}.", tab.title, others.join(", ")),
        ));
    }
    // A lognormal family holds the ln difference and its back-transformed ratio side by side. Plot the
    // ratio when the figure asks for ratios, so that ln values never stand under a ratio title.
    let wants_ratio =
        graph.spec.forest_ratio_scale.unwrap_or_else(|| title_implies_ratio_scale(&graph.spec.x_axis.title) || has_log_x_axis(&graph.spec));
    let ratio_cols = wants_ratio.then(|| find_back_transformed_ratio_cols(tab)).flatten();
    let est_col = ratio_cols.map(|(est, _)| est).or_else(|| find_est_col(tab));
    let ci_col = ratio_cols.map_or_else(|| find_ci_col(tab), |(_, ci)| ci);
    let p_col_match = find_adj_p_col(tab);
    let adj_p_col = p_col_match.map(|(idx, _)| idx);
    let p_col_kind = p_col_match.map(|(_, kind)| kind);
    let sig_col = find_sig_col(tab);
    let is_fdr = p_col_kind == Some(ContrastPColumnKind::FdrQ) || res.analysis.kind.multiplicity_spec().is_some_and(|m| m.method.is_fdr());
    let is_unadjusted = !is_fdr
        && (p_col_kind == Some(ContrastPColumnKind::UnadjustedP) || res.analysis.kind.multiplicity_spec().is_some_and(|m| m.method.is_unadjusted()));
    let coverage = resolve_coverage(tab, ci_col, res);
    let est_header = est_col.and_then(|c| tab.column_headers.get(c)).map(String::as_str).unwrap_or("");
    let is_ratio_scale = title_implies_ratio_scale(est_header);
    let threshold = res
        .analysis
        .kind
        .multiplicity_spec()
        .map_or_else(|| res.analysis.confidence_level.alpha(), |m| m.effective_significance_alpha(res.analysis.confidence_level.alpha()));

    let mut entries = Vec::with_capacity(tab.rows.len());
    let mut estimable_count = 0usize;

    let pair_len_matches = res.pairwise_comparisons.len() == tab.rows.len();
    for (r, row) in tab.rows.iter().enumerate() {
        let label = tab.row_labels.get(r).filter(|s| !s.trim().is_empty()).cloned().unwrap_or_else(|| format!("Contrast {}", r + 1));
        let pair_rec = if pair_len_matches {
            res.pairwise_comparisons.get(r)
        } else {
            res.pairwise_comparisons
                .iter()
                .find(|p| label == format!("{} vs. {}", p.label_a, p.label_b) || label == format!("{} vs {}", p.label_a, p.label_b))
        };
        let est_opt = est_col
            .and_then(|c| row.get(c))
            .and_then(ResultCell::as_f64)
            .filter(|v| v.is_finite())
            .or_else(|| pair_rec.filter(|_| ratio_cols.is_none()).and_then(|p| p.estimate_diff));
        let p_opt = cell_p_value(adj_p_col.and_then(|c| row.get(c))).or_else(|| pair_rec.map(|p| p.raw_p_or_q).filter(|v| v.is_finite()));
        let row_is_fdr = is_fdr || pair_rec.is_some_and(|p| p.is_fdr_q);
        let significant = match sig_col.and_then(|c| row.get(c)) {
            Some(ResultCell::Boolean(b)) => *b,
            _ => pair_rec.map_or_else(|| p_opt.is_some_and(|p| p < threshold), |p| p.significant),
        };

        let Some(est) = est_opt else {
            let reason = unavailable_reason_from_row(tab, row, est_col);
            entries.push(ForestEntry {
                label,
                estimate: f64::NAN,
                lower: f64::NAN,
                upper: f64::NAN,
                lower_open: false,
                upper_open: false,
                is_pooled: false,
                is_point_only: false,
                is_unavailable: true,
                is_dimmed: graph.spec.forest_significant_only,
                right_text_override: Some(reason),
            });
            continue;
        };
        estimable_count += 1;

        let is_dimmed = graph.spec.forest_significant_only && !significant;
        let p_lbl = format_p_label(row_is_fdr, is_unadjusted, p_opt);
        if coverage == Some(IntervalCoverage::Omitted) {
            entries.push(ForestEntry {
                label,
                estimate: est,
                lower: est,
                upper: est,
                lower_open: false,
                upper_open: false,
                is_pooled: false,
                is_point_only: true,
                is_unavailable: false,
                is_dimmed,
                right_text_override: Some(format!("{} ({p_lbl}; CI omitted)", format_diag_compact_value(est))),
            });
            continue;
        }

        let ci_cell = ci_col.and_then(|c| match row.get(c) {
            Some(ResultCell::ConfidenceInterval { lower, upper }) => Some((*lower, *upper)),
            _ => None,
        });
        match ci_cell {
            Some((CiBound::Finite(lo), CiBound::Finite(hi))) if lo.is_finite() && hi.is_finite() && lo <= hi => {
                entries.push(ForestEntry {
                    label,
                    estimate: est,
                    lower: lo,
                    upper: hi,
                    lower_open: false,
                    upper_open: false,
                    is_pooled: false,
                    is_point_only: false,
                    is_unavailable: false,
                    is_dimmed,
                    right_text_override: Some(format!(
                        "{} [{}, {}] ({p_lbl})",
                        format_diag_compact_value(est),
                        format_diag_compact_value(lo),
                        format_diag_compact_value(hi)
                    )),
                });
            }
            Some((CiBound::Open, CiBound::Finite(hi))) if hi.is_finite() && est <= hi + 1e-12 => {
                entries.push(ForestEntry {
                    label,
                    estimate: est,
                    lower: est,
                    upper: hi,
                    lower_open: true,
                    upper_open: false,
                    is_pooled: false,
                    is_point_only: false,
                    is_unavailable: false,
                    is_dimmed,
                    right_text_override: Some(format!("{} (-\u{221E}, {}] ({p_lbl})", format_diag_compact_value(est), format_diag_compact_value(hi))),
                });
            }
            Some((CiBound::Finite(lo), CiBound::Open)) if lo.is_finite() && est >= lo - 1e-12 => {
                entries.push(ForestEntry {
                    label,
                    estimate: est,
                    lower: lo,
                    upper: est,
                    lower_open: false,
                    upper_open: true,
                    is_pooled: false,
                    is_point_only: false,
                    is_unavailable: false,
                    is_dimmed,
                    right_text_override: Some(format!("{} [{}, +\u{221E}) ({p_lbl})", format_diag_compact_value(est), format_diag_compact_value(lo))),
                });
            }
            _ => {
                // Preserve row with explicit CI-unavailable disclosure instead of dropping it.
                entries.push(ForestEntry {
                    label,
                    estimate: est,
                    lower: est,
                    upper: est,
                    lower_open: false,
                    upper_open: false,
                    is_pooled: false,
                    is_point_only: true,
                    is_unavailable: false,
                    is_dimmed,
                    right_text_override: Some(format!("{} ({p_lbl}; CI unavailable)", format_diag_compact_value(est))),
                });
            }
        }
    }

    let planned = tab.rows.len();
    let shown = entries.iter().filter(|e| !e.is_dimmed).count();
    let filter_rule = graph.spec.forest_significant_only.then_some("significant only");
    let mut disclosure_label = None;
    if shown < planned || estimable_count < planned {
        let mut temp_res = res.clone();
        if temp_res.pairwise_comparisons.is_empty() {
            let mut disc = describe_comparison_family_disclosure(shown, None, filter_rule);
            disc.planned = Some(planned);
            disc.estimable = Some(estimable_count);
            let base = if estimable_count < planned {
                format!("{shown} of {planned} planned comparisons shown ({estimable_count} estimable)")
            } else {
                format!("{shown} of {planned} comparisons shown")
            };
            disc.label = Some(match filter_rule {
                Some(r) => format!("{base}; {r}"),
                None => base,
            });
            disclosure_label = disc.label;
        } else {
            let mut disc = describe_comparison_family_disclosure(shown, Some(&temp_res), filter_rule);
            if disc.planned != Some(planned) || disc.estimable != Some(estimable_count) {
                let base = if estimable_count < planned {
                    format!("{shown} of {planned} planned comparisons shown ({estimable_count} estimable)")
                } else {
                    format!("{shown} of {planned} comparisons shown")
                };
                disc.label = Some(match filter_rule {
                    Some(r) => format!("{base}; {r}"),
                    None => base,
                });
            }
            disclosure_label = disc.label;
        }
        temp_res.pairwise_comparisons.clear();
        if let Some(ref lbl) = disclosure_label
            && !graph.spec.dismissed_advisories.iter().any(|c| c == "comparison_subset_shown")
        {
            warnings.push(ChartWarning::advisory(
                "comparison_subset_shown",
                lbl.clone(),
                "Keep all planned comparisons visible by default, or state the exact selection rule and adjustment set in the caption.",
            ));
        }
    }

    match coverage {
        Some(IntervalCoverage::Marginal) => {
            if !graph.spec.dismissed_advisories.iter().any(|c| c == "marginal_ci_coverage") {
                warnings.push(ChartWarning::advisory(
                    "marginal_ci_coverage",
                    "Intervals are marginal (single-contrast coverage, unadjusted for multiplicity).",
                    "Do not interpret marginal intervals as simultaneous family-wide coverage.",
                ));
            }
        }
        Some(IntervalCoverage::Omitted) => {
            let p_note = if is_fdr {
                "FDR q"
            } else if is_unadjusted {
                "unadjusted P"
            } else {
                "adjusted P"
            };
            warnings.push(ChartWarning::new(
                "contrast_ci_omitted",
                format!("Confidence intervals are omitted; point estimates and {p_note} values are shown."),
            ));
        }
        Some(IntervalCoverage::Simultaneous) | None => {}
    }

    Some(ContrastForestExtracted {
        entries,
        is_ratio_scale,
        is_log_difference: est_header.eq_ignore_ascii_case("Log Mean Diff."),
        confidence: res.analysis.confidence_level,
        coverage,
        is_fdr,
        is_unadjusted,
        disclosure_label,
    })
}

pub(super) fn emit_forest_ci_whisker(
    scene: &mut ChartScene,
    entry: &ForestEntry,
    x_axis: &crate::xy::SegmentedAxis,
    r: RectPt,
    cy: f64,
    color: Rgba8,
) {
    let ci_stroke = solid_stroke(color, 1.2, LineDashStyle::Solid);
    let draw_lo = if entry.lower_open { x_axis.segments.first().map_or(entry.lower, |s| s.domain_min.min(s.domain_max)) } else { entry.lower };
    let draw_hi = if entry.upper_open { x_axis.segments.last().map_or(entry.upper, |s| s.domain_min.max(s.domain_max)) } else { entry.upper };
    for span in x_axis.map_interval(draw_lo, draw_hi) {
        let seg_clip = x_axis.segment_clip_rect(r, span.segment_index);
        scene.primitives.push(ScenePrimitive::Path {
            path: Path2D::line(PointPt::new(span.start_pt, cy), PointPt::new(span.end_pt, cy)),
            fill: None,
            stroke: Some(ci_stroke),
            clip: Some(seg_clip),
        });
    }
    if entry.lower_open {
        let tip_x = r.x + 1.5;
        let arrow = Path2D {
            commands: vec![
                PathCmd::MoveTo(PointPt::new(tip_x + 4.0, cy - 2.8)),
                PathCmd::LineTo(PointPt::new(tip_x, cy)),
                PathCmd::LineTo(PointPt::new(tip_x + 4.0, cy + 2.8)),
            ],
        };
        scene.primitives.push(ScenePrimitive::Path { path: arrow, fill: None, stroke: Some(ci_stroke), clip: Some(r) });
    }
    if entry.upper_open {
        let tip_x = r.right() - 1.5;
        let arrow = Path2D {
            commands: vec![
                PathCmd::MoveTo(PointPt::new(tip_x - 4.0, cy - 2.8)),
                PathCmd::LineTo(PointPt::new(tip_x, cy)),
                PathCmd::LineTo(PointPt::new(tip_x - 4.0, cy + 2.8)),
            ],
        };
        scene.primitives.push(ScenePrimitive::Path { path: arrow, fill: None, stroke: Some(ci_stroke), clip: Some(r) });
    }
}

pub(super) fn fit_forest_text(label: &str, bold: bool, max_w: f64, font_pt: f64, typography: &curvebook_text::ExportTypography) -> String {
    let weight = if bold { curvebook_text::SpanWeight::Bold } else { curvebook_text::SpanWeight::Regular };
    crate::scales::truncate_plain_to_width_pt_with_weight(label, max_w, font_pt, weight, typography)
}

pub(super) fn default_forest_x_title(
    is_ratio: bool,
    coverage: Option<IntervalCoverage>,
    is_fdr: bool,
    is_unadjusted: bool,
    is_contrast_family: bool,
    is_log_difference: bool,
    ci_pct: &str,
) -> String {
    let difference = if is_log_difference { "Difference of ln Means" } else { "Contrast Estimate" };
    let p_tag = if is_fdr {
        "FDR q"
    } else if is_unadjusted {
        "unadjusted P"
    } else {
        "adjusted P"
    };
    match (is_ratio, coverage) {
        (true, Some(IntervalCoverage::Simultaneous)) => format!("Effect Ratio ({ci_pct}% simultaneous CI)"),
        (false, Some(IntervalCoverage::Simultaneous)) => format!("{difference} ({ci_pct}% simultaneous CI)"),
        (true, Some(IntervalCoverage::Marginal)) => format!("Effect Ratio ({ci_pct}% marginal CI, unadjusted)"),
        (false, Some(IntervalCoverage::Marginal)) => format!("{difference} ({ci_pct}% marginal CI, unadjusted)"),
        (true, Some(IntervalCoverage::Omitted)) => format!("Effect Ratio (CI omitted; {p_tag} shown)"),
        (false, Some(IntervalCoverage::Omitted)) => format!("{difference} (CI omitted; {p_tag} shown)"),
        (true, None) if is_contrast_family => format!("Effect Ratio ({ci_pct}% CI; coverage not stated)"),
        (false, None) if is_contrast_family => format!("{difference} ({ci_pct}% CI; coverage not stated)"),
        (true, None) => format!("Effect Ratio ({ci_pct}% CI)"),
        (false, None) => format!("Effect Estimate ({ci_pct}% CI)"),
    }
}

pub(super) fn emit_comparison_disclosure_badge(scene: &mut ChartScene, label: &str, typography: &curvebook_text::ExportTypography) {
    let badge_text = format!("[Comparisons: {label}]");
    let max_w = (scene.width_pt - 8.0).max(24.0);
    let raw_w = crate::survival_cat::text_metrics(&badge_text, 7.0, typography).width_pt;
    let font_size_pt = if raw_w > max_w && raw_w > 0.0 { crate::clamp_f64_safe(7.0 * (max_w / raw_w), 4.5, 7.0) } else { 7.0 };
    scene.primitives.push(ScenePrimitive::Text(crate::scene::PositionedText {
        rich: curvebook_text::RichText::plain(badge_text),
        anchor_pt: PointPt::new((scene.width_pt - 4.0).max(4.0), (font_size_pt + 2.0).min((scene.height_pt - 2.0).max(font_size_pt))),
        anchor: crate::scene::TextAnchor::End,
        font_size_pt,
        rotation_deg: 0.0,
        color: Rgba8::rgb(146, 64, 14),
    }));
}
