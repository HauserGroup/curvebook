//! Accessible figure description, omission summary, exact source values, and signed two-series
//! comparisons built on top of [`FigureCaptionFacts`] (`R38.6`).
//!
//! All numeric outputs (`exact_values`, `signed_comparisons`) stay in original data units so
//! linear vs logarithmic display scales and visual restyling (palette, typography, size, legend)
//! never alter reported values. Missing units remain `None` rather than being invented.

use std::collections::HashMap;
use std::fmt::Write as _;

use curvebook_doc::{AxisScale, AxisSegment, AxisSpec, Cell, DataSheet, GraphSheet, ProjectDocument, TableArchetype};
use curvebook_math::format_exact_float;
use serde::{Deserialize, Serialize};

use crate::{ChartScene, DisplayLayerKind, DisplayOmissionReason, FigureCaptionFacts, omission_reason_label};

/// Serializable per-series, per-layer display accounting summary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisplayAccountingSummary {
    /// Zero-based series index.
    pub series_index: usize,
    /// Display label of the series.
    pub series_label: String,
    /// Layer (`ActivePoints` vs `ExcludedPoints`).
    pub layer: DisplayLayerKind,
    /// Count of visibly drawn observations in this layer.
    pub visible_count: usize,
    /// Subset of `NonPositiveOnLogAxis` that were exact `0.0` (never double-counted).
    pub zero_on_log_count: usize,
    /// Count of omitted observations grouped by single primary reason.
    pub omitted_by_reason: Vec<(DisplayOmissionReason, usize)>,
}

/// One exact source observation exposed in original data units alongside its visibility state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExactPointValue {
    /// Zero-based source row index.
    pub row_index: usize,
    /// Zero-based series index on the graph.
    pub series_index: usize,
    /// Series display label.
    pub series_label: String,
    /// Original numeric *X* value (when the source table has an *X* axis).
    pub x: Option<f64>,
    /// Original numeric *Y* value (when finite or recorded).
    pub y: Option<f64>,
    /// Whether this observation is flagged as excluded in the source table.
    pub excluded: bool,
    /// Whether this observation is visibly drawn on the current compiled scene.
    pub visible: bool,
    /// Primary omission reason when `visible` is `false`.
    pub omission_reason: Option<DisplayOmissionReason>,
}

/// Signed two-series comparison (`A - B`) evaluated at a uniquely matched *X* coordinate without
/// requiring a fitted statistical model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SignedSeriesGap {
    /// Matched *X* coordinate in original data units.
    pub x: f64,
    /// Zero-based index of the minuend series (`A`).
    pub series_a_index: usize,
    /// Label of the minuend series (`A`).
    pub series_a_label: String,
    /// Zero-based index of the reference series (`B`).
    pub series_b_index: usize,
    /// Label of the reference series (`B`).
    pub series_b_label: String,
    /// Exact value of series `A` in original data units.
    pub value_a: f64,
    /// Exact value of series `B` in original data units.
    pub value_b: f64,
    /// Signed difference `value_a - value_b` in original data units.
    pub signed_diff: f64,
    /// Explicit subtraction direction (`"<A> minus <B>"`).
    pub direction_label: String,
    /// Explicit *X* unit parsed from the axis title, or `None` when absent.
    pub x_unit: Option<String>,
    /// Explicit value unit parsed from the series/axis title, or `None` when absent.
    pub value_unit: Option<String>,
    /// Unit for `signed_diff` (`"percentage points"` when `value_unit` is `"%"`).
    pub diff_unit: Option<String>,
}

/// Unified accessible description, omissions, signed comparisons, and exact source values shared
/// by headless (`engine`, `cli`, `mcp`) and desktop (`ui-egui`) figure readers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FigureDescription {
    /// Graph sheet ID.
    pub graph_sheet_id: String,
    /// Graph title.
    pub title: String,
    /// Concise factual overview suitable for screen readers, CLI summaries, and metadata descriptions.
    pub overview: String,
    /// `true` when zero marks (active or excluded) are visibly drawn on the current scene.
    pub is_empty_view: bool,
    /// Plain factual explanation when `is_empty_view` is `true`.
    pub empty_view_reason: Option<String>,
    /// Explicit *X*-axis unit when stated in the axis title (`None` when absent).
    pub x_unit: Option<String>,
    /// Explicit *Y*-axis unit when stated in the axis title (`None` when absent).
    pub y_unit: Option<String>,
    /// Primary *X*-axis display scale.
    pub x_scale: AxisScale,
    /// Primary *Y*-axis display scale.
    pub y_scale: AxisScale,
    /// Per-series, per-layer display accounting records copied from the compiled scene.
    pub omissions: Vec<DisplayAccountingSummary>,
    /// Exact recorded source observations in original data units (retained even on an empty view).
    pub exact_values: Vec<ExactPointValue>,
    /// Signed `A - B` comparisons at uniquely matched *X* coordinates (without a fitted model).
    pub signed_comparisons: Vec<SignedSeriesGap>,
    /// Reason why signed comparisons were withheld (e.g. unit mismatch or ambiguous repeated X).
    pub comparison_unavailable_reason: Option<String>,
    /// Full factual caption produced by [`FigureCaptionFacts::render_english`].
    pub caption: String,
}

impl FigureDescription {
    /// Build a [`FigureDescription`] from `graph`, its compiled `scene`, and `doc` from the same
    /// revision.
    #[must_use]
    pub fn from_graph(graph: &GraphSheet, scene: &ChartScene, doc: &ProjectDocument) -> Self {
        let facts = FigureCaptionFacts::resolve(graph, scene, doc);
        let caption = facts.render_english();
        let x_unit = extract_explicit_unit(&graph.spec.x_axis.title);
        let y_unit = extract_explicit_unit(&graph.spec.y_axis.title);
        let x_scale = graph.spec.x_axis.segments.first().map_or(AxisScale::Linear, |s| s.scale);
        let y_scale = graph.spec.y_axis.segments.first().map_or(AxisScale::Linear, |s| s.scale);

        let omissions: Vec<DisplayAccountingSummary> = scene
            .display_accounting
            .iter()
            .map(|entry| DisplayAccountingSummary {
                series_index: entry.series_index,
                series_label: entry.series_label.clone(),
                layer: entry.layer,
                visible_count: entry.visible_count,
                zero_on_log_count: entry.zero_on_log_count,
                omitted_by_reason: entry.omitted_by_reason.clone(),
            })
            .collect();

        let exact_values = collect_exact_values(graph, doc);
        let visible_total = scene.display_accounting.iter().fold(0_usize, |acc, d| acc.saturating_add(d.visible_count));
        let is_empty_view = if scene.display_accounting.is_empty() {
            scene.plotted_points.is_empty() && exact_values.iter().all(|v| !v.visible) && !draws_unlisted_values(graph, doc)
        } else {
            visible_total == 0
        };
        let empty_view_reason = is_empty_view.then(|| explain_empty_view(&omissions, &exact_values, y_scale));

        let (signed_comparisons, comparison_unavailable_reason) = compute_signed_xy_comparisons(graph, doc, x_unit.as_deref(), y_unit.as_deref());

        let mut overview = caption.clone();
        if let Some(reason) = &empty_view_reason {
            if !overview.is_empty() {
                overview.push(' ');
            }
            let _ = write!(overview, "Empty view: {reason}");
        }
        if let Some(gap_summary) = format_largest_gap_sentence(&signed_comparisons) {
            if !overview.is_empty() {
                overview.push(' ');
            }
            overview.push_str(&gap_summary);
        } else if let Some(reason) = &comparison_unavailable_reason {
            if !overview.is_empty() {
                overview.push(' ');
            }
            let _ = write!(overview, "Signed comparison unavailable: {reason}");
        }

        Self {
            graph_sheet_id: facts.graph_sheet_id.as_str().to_owned(),
            title: facts.graph_title,
            overview,
            is_empty_view,
            empty_view_reason,
            x_unit,
            y_unit,
            x_scale,
            y_scale,
            omissions,
            exact_values,
            signed_comparisons,
            comparison_unavailable_reason,
            caption,
        }
    }
}

/// Extract an explicit trailing parenthetical unit token from a title (for example `"Dose (nM)"`
/// -> `Some("nM")`, `"Response A (%)"` -> `Some("%")`). Returns `None` when no explicit unit is
/// present so units are never fabricated.
#[must_use]
pub fn extract_explicit_unit(title: &str) -> Option<String> {
    let trimmed = title.trim();
    let without_close = trimmed.strip_suffix(')')?;
    let open = without_close.rfind('(')?;
    let unit = without_close.get(open + 1..)?.trim();
    if unit.is_empty() || unit.len() > 24 || unit.contains('(') || unit.contains(')') {
        return None;
    }
    Some(unit.to_owned())
}

fn series_display_label(graph: &GraphSheet, idx: usize, fallback: &str) -> String {
    graph.spec.series.get(idx).and_then(|s| s.legend_label.as_deref()).map(str::trim).filter(|s| !s.is_empty()).map_or_else(
        || {
            let trimmed = fallback.trim();
            if trimmed.is_empty() { format!("Series {}", idx + 1) } else { trimmed.to_owned() }
        },
        ToOwned::to_owned,
    )
}

fn check_axis_omission(val: f64, axis: &AxisSpec) -> Option<DisplayOmissionReason> {
    if !val.is_finite() {
        return Some(DisplayOmissionReason::NonFinite);
    }
    let first_seg = axis.segments.first()?;
    // Check single-segment scale domain & manual bounds first.
    if axis.segments.len() == 1 {
        if let Some(reason) = scale_domain_omission(val, first_seg.scale) {
            return Some(reason);
        }
        if first_seg.min.is_some_and(|lo| val < lo) || first_seg.max.is_some_and(|hi| val > hi) {
            return Some(DisplayOmissionReason::FrameClipped);
        }
        return None;
    }
    // Multi-segment broken axis: check if value lands inside any defined segment.
    let in_any_segment = axis.segments.iter().any(|seg: &AxisSegment| {
        if scale_domain_omission(val, seg.scale).is_some() {
            return false;
        }
        let ge_min = seg.min.is_none_or(|lo| val >= lo);
        let le_max = seg.max.is_none_or(|hi| val <= hi);
        ge_min && le_max
    });
    if in_any_segment {
        None
    } else if axis.segments.iter().all(|seg| scale_domain_omission(val, seg.scale).is_some()) {
        axis.segments.first().and_then(|seg| scale_domain_omission(val, seg.scale))
    } else {
        Some(DisplayOmissionReason::AxisBreakGap)
    }
}

fn scale_domain_omission(val: f64, scale: AxisScale) -> Option<DisplayOmissionReason> {
    match scale {
        AxisScale::Linear | AxisScale::Symlog10 { .. } | AxisScale::Asinh { .. } => None,
        AxisScale::Log10 | AxisScale::Log2 | AxisScale::Ln => (val <= 0.0).then_some(DisplayOmissionReason::NonPositiveOnLogAxis),
        AxisScale::Logit(domain) => {
            let hi = match domain {
                curvebook_math::LogitDomain::Percent => 100.0,
                curvebook_math::LogitDomain::Proportion => 1.0,
            };
            (val <= 0.0 || val >= hi).then_some(DisplayOmissionReason::OutOfScaleDomain)
        }
        AxisScale::Probit => (val <= 0.0 || val >= 100.0).then_some(DisplayOmissionReason::OutOfScaleDomain),
        AxisScale::Reciprocal => (val == 0.0).then_some(DisplayOmissionReason::OutOfScaleDomain),
    }
}

/// Axis the series is drawn against (right Y axis when bound to it and present).
fn series_y_axis(graph: &GraphSheet, s_idx: usize) -> &AxisSpec {
    let on_right = graph.spec.series.get(s_idx).is_some_and(|s| s.bind_to_right_y2);
    graph.spec.y2_axis.as_ref().filter(|_| on_right).unwrap_or(&graph.spec.y_axis)
}

fn collect_exact_values(graph: &GraphSheet, doc: &ProjectDocument) -> Vec<ExactPointValue> {
    let mut out = Vec::new();
    let hidden = crate::PointOverrideIndex::new(&graph.spec);
    for (s_idx, series) in graph.spec.series.iter().enumerate() {
        let Some(ds) = doc.resolve_source_data_sheet(&series.source_sheet_id) else {
            continue;
        };
        collect_series_exact_values(graph, &hidden, s_idx, series.data_set_index, ds, &mut out);
    }
    out
}

/// Whether the graph draws from a table type whose values [`collect_exact_values`] does not list, so
/// that an empty list does not mean an empty figure.
fn draws_unlisted_values(graph: &GraphSheet, doc: &ProjectDocument) -> bool {
    graph.spec.series.iter().filter_map(|s| doc.resolve_source_data_sheet(&s.source_sheet_id)).any(|ds| {
        !matches!(ds.archetype, TableArchetype::Xy(_) | TableArchetype::Column(_) | TableArchetype::Grouped(_))
            && ds.archetype.allocated_cell_slots() > 0
    })
}

fn collect_series_exact_values(
    graph: &GraphSheet,
    hidden: &crate::PointOverrideIndex<'_>,
    s_idx: usize,
    col_idx: usize,
    ds: &DataSheet,
    out: &mut Vec<ExactPointValue>,
) {
    match &ds.archetype {
        TableArchetype::Xy(xy) => {
            let Some(col) = xy.data_sets.get(col_idx) else {
                return;
            };
            let label = series_display_label(graph, s_idx, &col.title);
            let iter_all_subcols = matches!(xy.y_subcolumn_mode, curvebook_doc::SubcolumnMode::RawReplicates(_));
            for (r, row) in col.cells.iter().enumerate() {
                let x_cell = xy.x_cells.get(r).and_then(|xr| xr.first());
                let x_raw = x_cell.and_then(|c| c.as_f64()).or_else(|| xy.raw_x_value_at(r));
                let x_excluded = x_cell.is_some_and(|c| c.excluded);
                let y_cells: &[Cell] = if iter_all_subcols { row.as_slice() } else { row.first().map_or(&[], std::slice::from_ref) };
                for (subcol, y_cell) in y_cells.iter().enumerate() {
                    let y_raw = y_cell.as_f64();
                    if y_raw.is_none() && !y_cell.excluded && (iter_all_subcols || x_raw.is_none()) {
                        continue;
                    }
                    let excluded = y_cell.excluded || x_excluded;
                    let (visible, omission_reason) =
                        classify_xy_point(graph, s_idx, x_raw, y_raw, excluded, !excluded && hidden.is_point_hidden(s_idx, r, Some(subcol)));
                    out.push(ExactPointValue {
                        row_index: r,
                        series_index: s_idx,
                        series_label: label.clone(),
                        x: x_raw,
                        y: y_raw,
                        excluded,
                        visible,
                        omission_reason,
                    });
                }
            }
        }
        TableArchetype::Column(t) => {
            collect_column_exact_values(graph, hidden, s_idx, &t.data_sets, col_idx, t.subcolumn_mode.is_pre_summarized(), out)
        }
        TableArchetype::Grouped(t) => {
            collect_column_exact_values(graph, hidden, s_idx, &t.data_sets, col_idx, t.subcolumn_mode.is_pre_summarized(), out)
        }
        _ => {}
    }
}

fn collect_column_exact_values(
    graph: &GraphSheet,
    hidden: &crate::PointOverrideIndex<'_>,
    s_idx: usize,
    cols: &[curvebook_doc::DataSetColumn],
    col_idx: usize,
    pre_summarized: bool,
    out: &mut Vec<ExactPointValue>,
) {
    let Some(col) = cols.get(col_idx) else {
        return;
    };
    let label = series_display_label(graph, s_idx, &col.title);
    // In a summary table only the first subcolumn is a Y value; the others hold its SD, N or limits.
    for (r, row) in col.cells.iter().enumerate() {
        let cells: &[Cell] = if pre_summarized { row.first().map_or(&[], std::slice::from_ref) } else { row.as_slice() };
        for (subcol, cell) in cells.iter().enumerate() {
            let Some(val) = cell.as_f64() else {
                continue;
            };
            let (visible, omission_reason) = if !cell.excluded && hidden.is_point_hidden(s_idx, r, Some(subcol)) {
                (false, Some(DisplayOmissionReason::PointHidden))
            } else if let Some(reason) = check_axis_omission(val, series_y_axis(graph, s_idx)) {
                (false, Some(reason))
            } else if cell.excluded {
                if crate::should_draw_excluded_points(&graph.spec) { (true, None) } else { (false, Some(DisplayOmissionReason::ExcludedHidden)) }
            } else {
                (true, None)
            };
            out.push(ExactPointValue {
                row_index: r,
                series_index: s_idx,
                series_label: label.clone(),
                x: None,
                y: Some(val),
                excluded: cell.excluded,
                visible,
                omission_reason,
            });
        }
    }
}

fn classify_xy_point(
    graph: &GraphSheet,
    s_idx: usize,
    x_raw: Option<f64>,
    y_raw: Option<f64>,
    excluded: bool,
    hidden: bool,
) -> (bool, Option<DisplayOmissionReason>) {
    let (Some(x), Some(y)) = (x_raw, y_raw) else {
        return (false, Some(DisplayOmissionReason::NonFinite));
    };
    if !x.is_finite() || !y.is_finite() {
        return (false, Some(DisplayOmissionReason::NonFinite));
    }
    if hidden {
        return (false, Some(DisplayOmissionReason::PointHidden));
    }
    if let Some(reason) = check_axis_omission(x, &graph.spec.x_axis).or_else(|| check_axis_omission(y, series_y_axis(graph, s_idx))) {
        return (false, Some(reason));
    }
    if excluded {
        return if crate::should_draw_excluded_points(&graph.spec) { (true, None) } else { (false, Some(DisplayOmissionReason::ExcludedHidden)) };
    }
    (true, None)
}

fn explain_empty_view(omissions: &[DisplayAccountingSummary], exact_values: &[ExactPointValue], y_scale: AxisScale) -> String {
    if exact_values.is_empty() {
        return String::from("No source observations are recorded for this figure.");
    }
    let mut parts = Vec::new();
    let mut reason_totals: Vec<(DisplayOmissionReason, usize)> = Vec::new();
    for entry in omissions {
        for &(reason, count) in &entry.omitted_by_reason {
            if let Some((_, existing)) = reason_totals.iter_mut().find(|(r, _)| *r == reason) {
                *existing = existing.saturating_add(count);
            } else {
                reason_totals.push((reason, count));
            }
        }
    }
    if reason_totals.is_empty() {
        for v in exact_values {
            if let Some(reason) = v.omission_reason {
                if let Some((_, existing)) = reason_totals.iter_mut().find(|(r, _)| *r == reason) {
                    *existing = existing.saturating_add(1);
                } else {
                    reason_totals.push((reason, 1));
                }
            }
        }
    }
    for (reason, count) in reason_totals {
        parts.push(format!("{count} {}", omission_reason_label(reason)));
    }
    if parts.is_empty() {
        format!(
            "No observations can be displayed on the {} Y axis; {} source observation(s) remain accessible.",
            format!("{y_scale:?}").to_ascii_lowercase(),
            exact_values.len()
        )
    } else {
        format!("0 visible observations ({}); {} source observation(s) remain accessible.", parts.join(", "), exact_values.len())
    }
}

fn compute_signed_xy_comparisons(
    graph: &GraphSheet,
    doc: &ProjectDocument,
    x_unit: Option<&str>,
    y_unit: Option<&str>,
) -> (Vec<SignedSeriesGap>, Option<String>) {
    let [s0, s1] = graph.spec.series.as_slice() else {
        return (Vec::new(), None);
    };
    let (Some(ds0), Some(ds1)) = (doc.resolve_source_data_sheet(&s0.source_sheet_id), doc.resolve_source_data_sheet(&s1.source_sheet_id)) else {
        return (Vec::new(), None);
    };
    let (TableArchetype::Xy(xy0), TableArchetype::Xy(xy1)) = (&ds0.archetype, &ds1.archetype) else {
        return (Vec::new(), None);
    };
    let (Some(col0), Some(col1)) = (xy0.data_sets.get(s0.data_set_index), xy1.data_sets.get(s1.data_set_index)) else {
        return (Vec::new(), None);
    };
    let label_a = series_display_label(graph, 0, &col0.title);
    let label_b = series_display_label(graph, 1, &col1.title);

    let right_y_unit = graph.spec.y2_axis.as_ref().and_then(|ax| extract_explicit_unit(&ax.title));
    let axis_unit_for =
        |s: &curvebook_doc::SeriesSpec| -> Option<String> { if s.bind_to_right_y2 { right_y_unit.clone() } else { y_unit.map(ToOwned::to_owned) } };
    let unit_a = extract_explicit_unit(&label_a).or_else(|| axis_unit_for(s0));
    let unit_b = extract_explicit_unit(&label_b).or_else(|| axis_unit_for(s1));
    if s0.bind_to_right_y2 != s1.bind_to_right_y2 && (unit_a.is_none() || unit_b.is_none()) {
        return (Vec::new(), Some(String::from("Series use separate Y axes without matching recorded units; cross-axis gaps were withheld.")));
    }
    if let (Some(ua), Some(ub)) = (&unit_a, &unit_b)
        && ua != ub
    {
        return (Vec::new(), Some(format!("Series units differ (`{ua}` vs `{ub}`); convert to a common unit before subtracting.")));
    }
    let value_unit = unit_a.or(unit_b);
    let diff_unit = value_unit.as_deref().map(|u| if u == "%" { String::from("percentage points") } else { u.to_owned() });

    let collect_unique = |xy: &curvebook_doc::XyTable, col: &curvebook_doc::DataSetColumn| -> Result<HashMap<u64, (f64, f64)>, f64> {
        let pre_summarized = xy.y_subcolumn_mode.is_pre_summarized();
        let mut map = HashMap::new();
        for (r, row) in col.cells.iter().enumerate() {
            let Some(x) = xy.x_value_at(r) else {
                continue;
            };
            if !x.is_finite() {
                continue;
            }
            let mut sum = 0.0_f64;
            let mut count = 0_usize;
            let y_cells: &[Cell] = if pre_summarized { row.first().map_or(&[], std::slice::from_ref) } else { row.as_slice() };
            for yc in y_cells {
                if yc.excluded {
                    continue;
                }
                if let Some(y) = yc.active_number()
                    && y.is_finite()
                {
                    sum += y;
                    count += 1;
                }
            }
            if count == 0 {
                continue;
            }
            let y_mean = sum / (count as f64);
            let norm_x = if x == 0.0 { 0.0 } else { x };
            if map.insert(norm_x.to_bits(), (norm_x, y_mean)).is_some() {
                return Err(norm_x);
            }
        }
        Ok(map)
    };

    let map_a = match collect_unique(xy0, col0) {
        Ok(m) => m,
        Err(dup_x) => {
            return (
                Vec::new(),
                Some(format!("Repeated X value ({}) in `{label_a}` makes direct subtraction ambiguous.", format_exact_float(dup_x))),
            );
        }
    };
    let map_b = match collect_unique(xy1, col1) {
        Ok(m) => m,
        Err(dup_x) => {
            return (
                Vec::new(),
                Some(format!("Repeated X value ({}) in `{label_b}` makes direct subtraction ambiguous.", format_exact_float(dup_x))),
            );
        }
    };

    let direction_label = format!("{label_a} minus {label_b}");
    let mut gaps = Vec::new();
    for (key, (x, va)) in map_a {
        if let Some(&(_, vb)) = map_b.get(&key) {
            let diff = va - vb;
            gaps.push(SignedSeriesGap {
                x,
                series_a_index: 0,
                series_a_label: label_a.clone(),
                series_b_index: 1,
                series_b_label: label_b.clone(),
                value_a: va,
                value_b: vb,
                signed_diff: diff,
                direction_label: direction_label.clone(),
                x_unit: x_unit.map(ToOwned::to_owned),
                value_unit: value_unit.clone(),
                diff_unit: diff_unit.clone(),
            });
        }
    }
    gaps.sort_by(|a, b| a.x.total_cmp(&b.x));
    (gaps, None)
}

fn format_value_with_unit(val: f64, unit: Option<&str>) -> String {
    let s = format_exact_float(val);
    match unit {
        Some("%") => format!("{s}%"),
        Some(u) if !u.is_empty() => format!("{s} {u}"),
        _ => s,
    }
}

fn format_largest_gap_sentence(gaps: &[SignedSeriesGap]) -> Option<String> {
    let largest = gaps.iter().max_by(|a, b| a.signed_diff.abs().total_cmp(&b.signed_diff.abs()))?;
    let sign = if largest.signed_diff > 0.0 { "+" } else { "" };
    let diff_str = format!("{sign}{}", format_value_with_unit(largest.signed_diff, largest.diff_unit.as_deref()));
    let x_str = format_value_with_unit(largest.x, largest.x_unit.as_deref());
    let a_str = format_value_with_unit(largest.value_a, largest.value_unit.as_deref());
    let b_str = format_value_with_unit(largest.value_b, largest.value_unit.as_deref());
    let k = gaps.len();
    let qual = if k > 1 {
        format!("Largest of {k} observed gaps (difference of means; descriptive only)")
    } else {
        String::from("Observed gap (difference of means; descriptive only)")
    };
    Some(format!("{qual} ({}): {diff_str} at {x_str} ({a_str} vs {b_str}).", largest.direction_label))
}

trait CellFloatExt {
    fn as_f64(&self) -> Option<f64>;
}

impl CellFloatExt for Cell {
    fn as_f64(&self) -> Option<f64> {
        match self.value {
            curvebook_doc::CellValue::Number(v) => Some(v),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use curvebook_doc::{AxisSegment, AxisSpec, SheetId, SubcolumnMode, XyTable};

    #[test]
    fn figure_description_checks_log_omission_before_excluded_y2_units_and_averages_replicates() {
        let mut xy = XyTable::new(SubcolumnMode::RawReplicates(2), 2, 1).expect("xy");
        xy.x_cells = vec![vec![Cell::number(1.0)]].into();
        xy.data_sets[0].title = String::from("Drug");
        xy.data_sets[0].cells[0] = vec![Cell::number(-10.0), Cell::number(30.0)]; // mean = 10.0 (opposite signs!)
        xy.data_sets[1].title = String::from("Ctrl");
        xy.data_sets[1].cells[0] = vec![Cell::number(2.0), Cell::number(2.0)]; // mean = 2.0
        let ds = DataSheet::new(SheetId::new("xy-fd"), "XY", TableArchetype::Xy(xy)).expect("ds");
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds.clone()).expect("add ds");
        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-fd"), &ds).expect("gs");
        gs.spec.y_axis = AxisSpec::linear("Response (mM)");
        gs.spec.y_axis.segments = vec![AxisSegment { scale: AxisScale::Log10, ..AxisSegment::default() }];

        // Excluded 0 on log Y axis must be omitted (not visible).
        let (vis, reason) = classify_xy_point(&gs, 0, Some(1.0), Some(0.0), true, false);
        assert!(!vis && reason == Some(DisplayOmissionReason::NonPositiveOnLogAxis), "got ({vis}, {reason:?})");

        // Opposite-sign replicates average to mean = 10 vs 2 -> gap = +8.
        let (gaps, note) = compute_signed_xy_comparisons(&gs, &doc, None, Some("mM"));
        assert!(note.is_none(), "unexpected note: {note:?}");
        assert_eq!(gaps.len(), 1);
        assert!((gaps[0].signed_diff - 8.0).abs() < 1e-12, "expected diff of means +8, got {}", gaps[0].signed_diff);
        let sent = format_largest_gap_sentence(&gaps).expect("sentence");
        assert!(sent.contains("difference of means; descriptive only"), "{sent}");

        // CB-2124: a `[mean, SD, N]` row contributes its mean, not the average of the three cells.
        let mut summary = XyTable::new(SubcolumnMode::MeanSdN, 2, 1).expect("summary xy");
        summary.x_cells = vec![vec![Cell::number(1.0)]].into();
        summary.data_sets[0].cells[0] = [10.0, 2.0, 6.0].map(Cell::number).to_vec();
        summary.data_sets[1].cells[0] = [4.0, 1.0, 60.0].map(Cell::number).to_vec();
        let mut summary_doc = ProjectDocument::default();
        summary_doc.add_data_sheet(DataSheet::new(SheetId::new("xy-fd"), "XY", TableArchetype::Xy(summary)).expect("ds")).expect("add");
        let (summary_gaps, _) = compute_signed_xy_comparisons(&gs, &summary_doc, None, Some("mM"));
        assert_eq!(summary_gaps.iter().map(|g| g.signed_diff).collect::<Vec<_>>(), [6.0]);

        // CB-2125: visibility follows the axis a series is drawn on and hidden-point overrides.
        gs.spec.y_axis.segments = vec![AxisSegment { min: Some(0.0), max: Some(5.0), ..AxisSegment::default() }];
        let visible = |gs: &GraphSheet| collect_exact_values(gs, &doc).iter().map(|v| (v.series_index, v.visible)).collect::<Vec<_>>();
        assert_eq!(visible(&gs), [(0, false), (0, false), (1, true), (1, true)]);
        gs.spec.series[0].bind_to_right_y2 = true;
        gs.spec.y2_axis = Some(AxisSpec::linear("Signal (AU)"));
        gs.spec.point_overrides =
            vec![curvebook_doc::PointStyleOverride { series_index: 1, point_index: 0, subcol: Some(1), hidden: true, ..Default::default() }];
        assert_eq!(visible(&gs), [(0, true), (0, true), (1, true), (1, false)]);
        gs.spec.series[0].bind_to_right_y2 = false;

        // Cross-axis (y vs y2) without matching units withholds gaps.
        gs.spec.series[1].bind_to_right_y2 = true;
        gs.spec.y2_axis = Some(AxisSpec::linear("Signal (AU)"));
        let (y2_gaps, y2_note) = compute_signed_xy_comparisons(&gs, &doc, None, Some("mM"));
        assert!(y2_gaps.is_empty() && y2_note.as_deref().is_some_and(|m| m.contains("differ")), "{y2_note:?}");
    }

    #[test]
    fn pre_summarized_tables_read_only_central_subcolumn_for_comparisons_and_exact_values() {
        use curvebook_doc::{ColumnDesignHint, ColumnTable, GroupedTable};

        // Pre-summarized MeanSdN XY table: SD and N subcolumns must never be averaged into means.
        let mut xy = XyTable::new(SubcolumnMode::MeanSdN, 2, 1).expect("xy");
        xy.x_cells = vec![vec![Cell::number(1.0)]].into();
        xy.data_sets[0].title = String::from("Drug");
        xy.data_sets[0].cells[0] = vec![Cell::number(10.0), Cell::number(2.0), Cell::number(6.0)];
        xy.data_sets[1].title = String::from("Ctrl");
        xy.data_sets[1].cells[0] = vec![Cell::number(4.0), Cell::number(1.0), Cell::number(6.0)];
        let ds_xy = DataSheet::new(SheetId::new("xy-sum"), "XY Summary", TableArchetype::Xy(xy)).expect("ds");
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds_xy.clone()).expect("add xy");
        let gs_xy = GraphSheet::new_uninitialized_for_data(SheetId::new("g-xy-sum"), &ds_xy).expect("gs");

        let (gaps, note) = compute_signed_xy_comparisons(&gs_xy, &doc, None, None);
        assert!(note.is_none(), "unexpected note: {note:?}");
        assert_eq!(gaps.len(), 1);
        assert!((gaps[0].value_a - 10.0).abs() < 1e-12, "value_a={}", gaps[0].value_a);
        assert!((gaps[0].value_b - 4.0).abs() < 1e-12, "value_b={}", gaps[0].value_b);
        assert!((gaps[0].signed_diff - 6.0).abs() < 1e-12, "signed_diff={}", gaps[0].signed_diff);

        // Pre-summarized Column and Grouped tables must emit only the central-tendency subcolumn.
        let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).expect("col");
        col.subcolumn_mode = SubcolumnMode::MeanSdN;
        col.data_sets[0].title = String::from("G1");
        col.data_sets[0].cells[0] = vec![Cell::number(12.0), Cell::number(1.5), Cell::number(5.0)];
        col.data_sets[0].cells[1] = vec![Cell::number(15.0), Cell::number(2.0), Cell::number(5.0)];
        let ds_col = DataSheet::new(SheetId::new("col-sum"), "Col Summary", TableArchetype::Column(col)).expect("ds");
        doc.add_data_sheet(ds_col.clone()).expect("add col");
        let gs_col = GraphSheet::new_uninitialized_for_data(SheetId::new("g-col-sum"), &ds_col).expect("gs");
        let col_vals = collect_exact_values(&gs_col, &doc);
        assert_eq!(col_vals.len(), 2, "must not emit SD/N subcolumns: {col_vals:?}");
        assert_eq!(col_vals[0].y, Some(12.0));
        assert_eq!(col_vals[1].y, Some(15.0));

        let mut grp = GroupedTable::new(SubcolumnMode::MeanSemN, 1, 1).expect("grp");
        grp.data_sets[0].title = String::from("Treated");
        grp.data_sets[0].cells[0] = vec![Cell::number(20.0), Cell::number(0.8), Cell::number(4.0)];
        let ds_grp = DataSheet::new(SheetId::new("grp-sum"), "Grp Summary", TableArchetype::Grouped(grp)).expect("ds");
        doc.add_data_sheet(ds_grp.clone()).expect("add grp");
        let gs_grp = GraphSheet::new_uninitialized_for_data(SheetId::new("g-grp-sum"), &ds_grp).expect("gs");
        let grp_vals = collect_exact_values(&gs_grp, &doc);
        assert_eq!(grp_vals.len(), 1, "must not emit SEM/N subcolumns: {grp_vals:?}");
        assert_eq!(grp_vals[0].y, Some(20.0));
    }

    /// CB-2154: SD and N of a summary table are not Y observations.
    #[test]
    fn exact_values_of_a_summary_table_list_only_its_means() {
        use curvebook_doc::{ColumnDesignHint, ColumnTable, ContingencyTable};
        let mut table = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 1).expect("table");
        table.subcolumn_mode = SubcolumnMode::MeanSdN;
        table.data_sets[0].cells[0] = [10.0, 2.0, 6.0].map(Cell::number).to_vec();
        table.data_sets[1].cells[0] = [14.0, 3.0, 7.0].map(Cell::number).to_vec();
        let ds = DataSheet::new(SheetId::new("sum"), "Sum", TableArchetype::Column(table)).expect("ds");
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds.clone()).expect("add");
        let gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g"), &ds).expect("gs");
        let listed: Vec<_> = collect_exact_values(&gs, &doc).iter().map(|v| v.y).collect();
        assert_eq!(listed, [Some(10.0), Some(14.0)]);

        // CB-2155: a table type without an exact-value list is not an empty figure.
        let mut table = ContingencyTable::new(2, 2).expect("2x2");
        for (i, cell) in table.data_sets.iter_mut().flat_map(|d| d.cells.iter_mut().flatten()).enumerate() {
            *cell = Cell::number(5.0 + i as f64);
        }
        let counts = DataSheet::new(SheetId::new("counts"), "Counts", TableArchetype::Contingency(table)).expect("ds");
        doc.add_data_sheet(counts.clone()).expect("add");
        let gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g2"), &counts).expect("gs");
        let scene = crate::compile_graph(&gs, &doc).expect("scene");
        let description = FigureDescription::from_graph(&gs, &scene, &doc);
        assert_eq!(description.empty_view_reason, None);
    }
}
