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
            scene.plotted_points.is_empty() && exact_values.iter().all(|v| !v.visible)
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

fn collect_exact_values(graph: &GraphSheet, doc: &ProjectDocument) -> Vec<ExactPointValue> {
    let mut out = Vec::new();
    for (s_idx, series) in graph.spec.series.iter().enumerate() {
        let Some(ds) = doc.resolve_source_data_sheet(&series.source_sheet_id) else {
            continue;
        };
        collect_series_exact_values(graph, s_idx, series.data_set_index, ds, &mut out);
    }
    out
}

fn collect_series_exact_values(graph: &GraphSheet, s_idx: usize, col_idx: usize, ds: &DataSheet, out: &mut Vec<ExactPointValue>) {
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
                for y_cell in y_cells {
                    let y_raw = y_cell.as_f64();
                    if y_raw.is_none() && !y_cell.excluded && (iter_all_subcols || x_raw.is_none()) {
                        continue;
                    }
                    let excluded = y_cell.excluded || x_excluded;
                    let (visible, omission_reason) = classify_xy_point(graph, x_raw, y_raw, excluded);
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
        TableArchetype::Column(t) => collect_column_exact_values(graph, s_idx, &t.data_sets, col_idx, out),
        TableArchetype::Grouped(t) => collect_column_exact_values(graph, s_idx, &t.data_sets, col_idx, out),
        _ => {}
    }
}

fn collect_column_exact_values(
    graph: &GraphSheet,
    s_idx: usize,
    cols: &[curvebook_doc::DataSetColumn],
    col_idx: usize,
    out: &mut Vec<ExactPointValue>,
) {
    let Some(col) = cols.get(col_idx) else {
        return;
    };
    let label = series_display_label(graph, s_idx, &col.title);
    for (r, row) in col.cells.iter().enumerate() {
        for cell in row {
            let Some(val) = cell.as_f64() else {
                continue;
            };
            let (visible, omission_reason) = if cell.excluded {
                if crate::should_draw_excluded_points(&graph.spec) { (true, None) } else { (false, Some(DisplayOmissionReason::ExcludedHidden)) }
            } else if let Some(reason) = check_axis_omission(val, &graph.spec.y_axis) {
                (false, Some(reason))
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

fn classify_xy_point(graph: &GraphSheet, x_raw: Option<f64>, y_raw: Option<f64>, excluded: bool) -> (bool, Option<DisplayOmissionReason>) {
    let (Some(x), Some(y)) = (x_raw, y_raw) else {
        return (false, Some(DisplayOmissionReason::NonFinite));
    };
    if !x.is_finite() || !y.is_finite() {
        return (false, Some(DisplayOmissionReason::NonFinite));
    }
    if excluded {
        return if crate::should_draw_excluded_points(&graph.spec) { (true, None) } else { (false, Some(DisplayOmissionReason::ExcludedHidden)) };
    }
    if let Some(reason) = check_axis_omission(x, &graph.spec.x_axis).or_else(|| check_axis_omission(y, &graph.spec.y_axis)) {
        (false, Some(reason))
    } else {
        (true, None)
    }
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

    let unit_a = extract_explicit_unit(&label_a).or_else(|| y_unit.map(ToOwned::to_owned));
    let unit_b = extract_explicit_unit(&label_b).or_else(|| y_unit.map(ToOwned::to_owned));
    if let (Some(ua), Some(ub)) = (&unit_a, &unit_b)
        && ua != ub
    {
        return (Vec::new(), Some(format!("Series units differ (`{ua}` vs `{ub}`); convert to a common unit before subtracting.")));
    }
    let value_unit = unit_a.or(unit_b);
    let diff_unit = value_unit.as_deref().map(|u| if u == "%" { String::from("percentage points") } else { u.to_owned() });

    let collect_unique = |xy: &curvebook_doc::XyTable, col: &curvebook_doc::DataSetColumn| -> Result<HashMap<u64, (f64, f64)>, f64> {
        let mut map = HashMap::new();
        for (r, row) in col.cells.iter().enumerate() {
            let (Some(x), Some(yc)) = (xy.x_value_at(r), row.first()) else {
                continue;
            };
            if yc.excluded {
                continue;
            }
            let Some(y) = yc.active_number() else {
                continue;
            };
            if !x.is_finite() || !y.is_finite() {
                continue;
            }
            let norm_x = if x == 0.0 { 0.0 } else { x };
            if map.insert(norm_x.to_bits(), (norm_x, y)).is_some() {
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
    Some(format!("Largest signed gap ({}): {diff_str} at {x_str} ({a_str} vs {b_str}).", largest.direction_label))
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
