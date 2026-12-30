//! Nested-table unit-mean extraction and generated unit-count summary captions (`R24.8`, `R33.7`, `SP2.3`).

use curvebook_doc::{
    CategoricalTickSource, ErrorBarMetric, GraphSheet, GraphicalDataObject, NestedGroupColumn, NestedTable, SheetId, SmallNErrorBars, SummaryMeasure,
    TickLabelFormat,
};
use curvebook_math::sum::SummaryMoments;
use curvebook_palette::{MarkerStyle, Rgba8};
use curvebook_text::{ExportTypography, RichText};

use super::{CategorySlotItem, ExtractedKind, RawObs, category_axis, resolve_series_style};
use crate::scales::dispersion::small_n_not_drawn;
use crate::scene::{ChartScene, ChartWarning, PointPt, PositionedText, ScenePrimitive, SourceCellId, TextAnchor};

/// Minimum number of experimental (biological) units required to draw a unit-level
/// box-and-whisker or violin distribution on a nested table (`R24.8`, `SP2.3`, `SP3.6`).
pub(crate) const NESTED_DISTRIBUTION_MIN_UNITS: usize = 5;

/// Count biological units in `group` that contain at least one active numeric value.
pub(crate) fn nested_group_active_unit_count(group: &NestedGroupColumn) -> usize {
    group.active_unit_count()
}

/// Vertical bottom margin (in pt) reserved for the generated nested unit-count caption line.
pub(super) const NESTED_CAPTION_EXTRA_BOTTOM_PT: f64 = 14.0;

pub(super) const fn is_inferential_error_bar(metric: ErrorBarMetric) -> bool {
    matches!(metric, ErrorBarMetric::Sem | ErrorBarMetric::ConfidenceInterval95)
}

pub(super) const fn error_bar_metric_label(metric: ErrorBarMetric) -> &'static str {
    match metric {
        ErrorBarMetric::Sd => "SD",
        ErrorBarMetric::Sem => "SEM",
        ErrorBarMetric::ConfidenceInterval95 => "95% CI",
        ErrorBarMetric::InterquartileRange => "IQR",
        ErrorBarMetric::Range => "Range",
        ErrorBarMetric::ExplicitSubcolumns => "Explicit",
    }
}

const fn error_bar_metric_label_for_summary(metric: ErrorBarMetric, summary: Option<SummaryMeasure>) -> &'static str {
    if matches!(summary, Some(SummaryMeasure::GeometricMean)) {
        match metric {
            ErrorBarMetric::Sd => return "geometric SD",
            ErrorBarMetric::Sem => return "geometric SEM",
            _ => {}
        }
    }
    error_bar_metric_label(metric)
}

const fn gdo_summary_measure(gdo: &GraphicalDataObject) -> Option<SummaryMeasure> {
    match gdo {
        GraphicalDataObject::BarWithReplicates { summary, .. } | GraphicalDataObject::AlignedDotPlot { summary, .. } => Some(*summary),
        _ => None,
    }
}

const fn centre_label(summary: SummaryMeasure) -> &'static str {
    match summary {
        SummaryMeasure::Mean => "mean",
        SummaryMeasure::Median => "median",
        SummaryMeasure::GeometricMean => "geometric mean",
    }
}

/// Join labels as `"SD"`, `"SD or SEM"`, or `"SD, SEM or 95% CI"`.
fn join_with_or(labels: &[&str]) -> String {
    match labels.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} or {last}", rest.join(", ")),
        Some((last, _)) => (*last).to_owned(),
        None => String::new(),
    }
}

fn nested_unit_points_fallback_gdo(fill_color: Rgba8, stroke_color: Rgba8) -> GraphicalDataObject {
    GraphicalDataObject::AlignedDotPlot {
        summary: SummaryMeasure::Median,
        marker: MarkerStyle { fill_color, stroke_color, ..MarkerStyle::default() },
        show_crossbar: false,
    }
}

pub(super) fn extract_nested_group_unit_means(sheet_id: &SheetId, g_idx: usize, group: &NestedGroupColumn) -> Vec<RawObs> {
    let mut unit_means = Vec::new();
    for b in 0..group.biological_unit_count() {
        let mut unit_vals = Vec::new();
        let mut first_row: Option<usize> = None;
        for (r, row_cells) in group.cells.iter().enumerate() {
            if let Some(v) = row_cells.get(b).and_then(curvebook_doc::Cell::active_number) {
                first_row.get_or_insert(r);
                unit_vals.push(v);
            }
        }
        if !unit_vals.is_empty()
            && let Ok(m) = SummaryMoments::from_slice(&unit_vals)
        {
            unit_means.push(RawObs {
                value: m.mean,
                source: SourceCellId { sheet_id: sheet_id.clone(), row: first_row.unwrap_or(0), col: g_idx, subcol: b },
            });
        }
    }
    unit_means
}

pub(super) fn extract_nested_items(
    graph: &GraphSheet,
    sheet_id: &SheetId,
    table: &NestedTable,
    tick_positions: &mut Vec<(f64, String)>,
    warnings: &mut Vec<ChartWarning>,
) -> Vec<CategorySlotItem> {
    let mut items = Vec::with_capacity(table.groups.len());
    let cat_axis = category_axis(graph);
    let mut has_distribution_series = false;
    let mut low_n_dist_groups: Vec<String> = Vec::new();

    for (g_idx, group) in table.groups.iter().enumerate() {
        let style = resolve_series_style(graph, g_idx, table.groups.len());
        let x_pos = (g_idx as f64) + 0.5;
        let label = match cat_axis.tick_format {
            TickLabelFormat::Categorical(CategoricalTickSource::RowNumbers) => format!("{}", g_idx + 1),
            _ => group.title.clone(),
        };
        tick_positions.push((x_pos, label.clone()));

        // Always summarize nested tables at the experimental-unit mean level (`R24.8`, `SP3.6`, `SPA6`).
        let unit_means = extract_nested_group_unit_means(sheet_id, g_idx, group);
        let n_units = unit_means.len();

        let mut gdo = style.gdo;
        let mut y_error_bars = style.y_error_bars;

        if n_units == 1 {
            if let Some(eb) = y_error_bars
                && is_inferential_error_bar(eb.metric)
            {
                y_error_bars = None;
                warnings.push(ChartWarning::new(
                    "nested_single_unit_no_inferential_bar",
                    format!(
                        "group '{}' has n = 1 experimental unit; inferential error bar ({}) omitted rather than computed from technical replicates",
                        group.title,
                        error_bar_metric_label(eb.metric),
                    ),
                ));
            } else {
                y_error_bars = None;
                warnings.push(ChartWarning::new(
                    "nested_single_unit",
                    format!(
                        "group '{}' has n = 1 experimental unit; summary reflects a single biological unit rather than between-unit variability",
                        group.title,
                    ),
                ));
            }
        }

        if let GraphicalDataObject::BoxAndWhisker { fill_color, stroke_color, .. }
        | GraphicalDataObject::Violin { fill_color, stroke_color, .. }
        | GraphicalDataObject::Raincloud { fill_color, stroke_color, .. } = gdo
        {
            has_distribution_series = true;
            if n_units < NESTED_DISTRIBUTION_MIN_UNITS {
                gdo = nested_unit_points_fallback_gdo(fill_color, stroke_color);
                y_error_bars = None;
                low_n_dist_groups.push(format!("'{}' (n = {n_units})", group.title));
            }
        }

        let mut excluded_values = Vec::new();
        for row_cells in &group.cells {
            for cell in row_cells {
                if let Some(value) = cell.excluded_number_value() {
                    excluded_values.push(value);
                }
            }
        }
        items.push(CategorySlotItem {
            group_key: g_idx,
            col_index: g_idx,
            override_series_index: crate::override_series_index_for_col(&graph.spec, &graph.spec.primary_source_sheet_id, g_idx),
            row_index: None,
            match_label: group.title.clone(),
            alt_label: label,
            row_label: None,
            col_label: group.title.clone(),
            x_pos,
            slot_width_data: 0.68,
            bar_width_override_pt: style.bar_width_override_pt,
            gdo,
            fill_pattern: style.fill_pattern,
            style_overrides: style.style_overrides,
            y_error_bars,
            default_color: style.default_color,
            bind_to_right_y2: style.bind_to_right_y2,
            payload: ExtractedKind::Raw(unit_means),
            excluded_values,
            stack_group: None,
            cached_unclipped_kde: None,
        });
    }

    if has_distribution_series {
        warnings.push(if low_n_dist_groups.is_empty() {
            ChartWarning::notice(
                "nested_summary_level",
                "nested box/violin graph summarizes experimental-unit means across all groups (each observation is one biological unit mean)",
            )
        } else {
            // Some groups are not drawn as the box or violin that was asked for.
            let message = format!(
                "nested box/violin graph summarizes experimental-unit means across all groups (never mixing technical replicates); groups below n = {NESTED_DISTRIBUTION_MIN_UNITS} experimental units ({}) are shown as raw unit-mean points. Switch to an individual-points graph to inspect technical-replicate spread alongside unit means.",
                low_n_dist_groups.join(", "),
            );
            ChartWarning::new("nested_summary_level", message)
        });
    }

    items
}

/// Strip a trailing index suffix (`" 1"`, `":2"`, `" #3"`, `"-4"`, `"_5"`) from a label to recover
/// the underlying unit or replicate noun (e.g. `"Mouse 1"` -> `"Mouse"`, `"Well #2"` -> `"Well"`).
fn extract_label_noun(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let without_digits = trimmed.trim_end_matches(|c: char| c.is_ascii_digit());
    let cleaned = without_digits.trim_end_matches([' ', ':', '#', '-', '_']);
    let noun = cleaned.trim();
    if noun.len() < 2 || !noun.chars().any(char::is_alphabetic) {
        return None;
    }
    let normalized = if noun.chars().all(|c| !c.is_alphabetic() || c.is_uppercase()) { noun.to_owned() } else { noun.to_lowercase() };
    Some(normalized)
}

/// Infer a common noun from a slice of labels when all non-empty labels share the same non-default
/// noun (excluding labels that simply mirror `excluded_prefixes`, such as default `"A:1"`).
fn infer_common_noun(labels: &[&str], excluded_prefixes: &[&str]) -> Option<String> {
    let mut candidate: Option<String> = None;
    for &raw in labels {
        if raw.trim().is_empty() {
            continue;
        }
        let noun = extract_label_noun(raw)?;
        if excluded_prefixes.iter().any(|p| p.trim().eq_ignore_ascii_case(&noun)) {
            return None;
        }
        match &candidate {
            None => candidate = Some(noun),
            Some(prev) if prev == &noun => {}
            Some(_) => return None,
        }
    }
    candidate
}

/// Pluralize a short English unit/replicate noun for display when `count != 1`.
#[must_use]
pub fn pluralize_nested_noun(noun: &str, count: usize) -> String {
    if count == 1 {
        return noun.to_owned();
    }
    let lower = noun.to_ascii_lowercase();
    match lower.as_str() {
        "mouse" => return String::from("mice"),
        "mice" | "species" | "series" | "fish" | "sheep" | "data" | "criteria" => return noun.to_owned(),
        "person" => return String::from("people"),
        "child" => return String::from("children"),
        "criterion" => return String::from("criteria"),
        "datum" => return String::from("data"),
        "matrix" => return String::from("matrices"),
        "index" => return String::from("indices"),
        "analysis" => return String::from("analyses"),
        _ => {}
    }
    if lower.ends_with('s') || lower.ends_with('x') || lower.ends_with('z') || lower.ends_with("ch") || lower.ends_with("sh") {
        if lower.ends_with('s') && !lower.ends_with("ss") {
            // Already plural (e.g., "wells", "donors", "cells").
            noun.to_owned()
        } else {
            format!("{noun}es")
        }
    } else if lower.ends_with('y') && lower.len() >= 2 {
        let prev = lower.as_bytes().get(lower.len() - 2).copied().unwrap_or(b'a');
        if matches!(prev, b'a' | b'e' | b'i' | b'o' | b'u') {
            format!("{noun}s")
        } else {
            let prefix_len = noun.len().saturating_sub(1);
            format!("{}ies", noun.get(..prefix_len).unwrap_or(noun))
        }
    } else {
        format!("{noun}s")
    }
}

/// Infer the experimental-unit noun from `NestedTable` subcolumn titles (falling back to `"unit"`).
#[must_use]
pub fn infer_nested_unit_noun(table: &NestedTable) -> String {
    let group_titles: Vec<&str> = table.groups.iter().map(|g| g.title.as_str()).collect();
    let sub_titles: Vec<&str> = table.groups.iter().flat_map(|g| g.subcolumn_titles.iter().map(String::as_str)).collect();
    infer_common_noun(&sub_titles, &group_titles).unwrap_or_else(|| String::from("unit"))
}

/// Infer the technical-replicate noun from `NestedTable::row_titles`, if consistently labelled.
#[must_use]
pub fn infer_nested_replicate_noun(table: &NestedTable) -> Option<String> {
    let row_refs: Vec<&str> = table.row_titles.iter().map(String::as_str).collect();
    infer_common_noun(&row_refs, &[])
}

fn format_nested_unit_head(table: &NestedTable, unit_counts: &[usize], total_units: usize) -> String {
    let unit_noun = infer_nested_unit_noun(table);
    let min_u = unit_counts.iter().copied().min().unwrap_or(0);
    let max_u = unit_counts.iter().copied().max().unwrap_or(0);
    let mut head = if min_u == max_u {
        let noun = pluralize_nested_noun(&unit_noun, min_u);
        if unit_counts.len() == 1 { format!("n = {min_u} {noun}") } else { format!("n = {min_u} {noun}/group") }
    } else {
        let noun = pluralize_nested_noun(&unit_noun, max_u);
        format!("n = {min_u}\u{2013}{max_u} {noun}/group ({total_units} total)")
    };
    if let Some(rep_noun) = infer_nested_replicate_noun(table) {
        let rep_plural = pluralize_nested_noun(&rep_noun, 2);
        head.push_str(&format!(" (from {rep_plural})"));
    }
    head
}

/// Generate a concise, truthful legend/report summary line for a nested graph stating the
/// experimental-unit count, unit/replicate labels, and summary/error-bar level (`R33.7`, `SP2.3`).
///
/// Examples:
/// - `"n = 4 mice/group (from wells); points are unit means; bars show 95% CI of unit means"`
/// - `"n = 1–5 units/group (8 total); bars show SEM of unit means"`
#[must_use]
pub fn nested_graph_unit_summary(graph: &GraphSheet, table: &NestedTable) -> Option<String> {
    let mut unit_counts = Vec::new();
    let mut total_units = 0_usize;
    let mut shows_points = false;
    let mut shows_bars = false;
    let mut shows_distributions = false;
    let mut has_dist_fallback = false;
    let mut single_unit_omitted_err = false;
    let mut err_label_list: Vec<&'static str> = Vec::new();
    let mut centres: Vec<&str> = Vec::new();
    let mut small_n_omitted = 0_usize;

    for (g_idx, group) in table.groups.iter().enumerate() {
        let n_units = nested_group_active_unit_count(group);
        if n_units == 0 {
            continue;
        }
        unit_counts.push(n_units);
        total_units = total_units.saturating_add(n_units);

        let style = resolve_series_style(graph, g_idx, table.groups.len());
        let legacy_v1 = matches!(graph.spec.figure_style.profile, curvebook_doc::FigureStyleProfile::LegacyV1);
        let mut effective_err = style.y_error_bars;
        let mut hides_bar = false;
        let draws_y_error_bars = matches!(
            style.gdo,
            GraphicalDataObject::BarWithReplicates { .. } | GraphicalDataObject::AlignedDotPlot { .. } | GraphicalDataObject::ScatterAndLine { .. }
        );
        if !draws_y_error_bars
            || effective_err.is_some_and(|eb| {
                eb.metric == ErrorBarMetric::ExplicitSubcolumns
                    || matches!(
                        (gdo_summary_measure(&style.gdo), eb.metric),
                        (Some(SummaryMeasure::Median), ErrorBarMetric::Sd | ErrorBarMetric::Sem)
                    )
            })
        {
            effective_err = None;
        } else if n_units == 1 {
            if effective_err.is_some_and(|eb| is_inferential_error_bar(eb.metric)) {
                single_unit_omitted_err = true;
            }
            effective_err = None;
        } else if effective_err
            .as_ref()
            .is_some_and(|eb| super::summary_bars::should_omit_default_small_n_error_bar(&style.gdo, eb, n_units, false, legacy_v1))
        {
            // A bar saved before schema v16 is drawn without its fill here, so it shows points only.
            hides_bar = effective_err.is_some_and(|eb| eb.small_n == SmallNErrorBars::BeforeSchema16);
            small_n_omitted += usize::from(!hides_bar);
            effective_err = None;
        }
        if let GraphicalDataObject::BarWithReplicates { summary, .. } | GraphicalDataObject::AlignedDotPlot { summary, .. } = style.gdo
            && !centres.contains(&centre_label(summary))
        {
            centres.push(centre_label(summary));
        }
        match style.gdo {
            GraphicalDataObject::BarWithReplicates { replicate_overlay, .. } => {
                shows_bars |= !hides_bar;
                if replicate_overlay.is_some() {
                    shows_points = true;
                }
            }
            GraphicalDataObject::AlignedDotPlot { .. } | GraphicalDataObject::BeforeAfterLines { .. } => {
                shows_points = true;
            }
            GraphicalDataObject::BoxAndWhisker { .. } | GraphicalDataObject::Violin { .. } | GraphicalDataObject::Raincloud { .. } => {
                if n_units < NESTED_DISTRIBUTION_MIN_UNITS {
                    shows_points = true;
                    has_dist_fallback = true;
                } else {
                    shows_distributions = true;
                }
            }
            GraphicalDataObject::ScatterAndLine { marker: Some(_), .. } => {
                shows_points = true;
            }
            _ => {}
        }
        if let Some(eb) = effective_err {
            let lbl = error_bar_metric_label_for_summary(eb.metric, gdo_summary_measure(&style.gdo));
            if !err_label_list.contains(&lbl) {
                err_label_list.push(lbl);
            }
        }
    }

    if unit_counts.is_empty() || total_units == 0 {
        return None;
    }

    let head = format_nested_unit_head(table, &unit_counts, total_units);

    // Groups may carry different error bars, so name every type in use (`CB-2021`).
    let err_labels = (!err_label_list.is_empty()).then(|| join_with_or(&err_label_list));

    let not_drawn = if small_n_omitted > 0 && err_label_list.contains(&"95% CI") {
        let subject = if err_label_list.len() > 1 { "95% CI " } else { "" };
        format!(" ({subject}{})", small_n_not_drawn(small_n_omitted, "group"))
    } else {
        String::new()
    };
    // Summaries other than the mean are named; "unit means" alone would misstate them.
    let centre =
        if centres.iter().all(|c| *c == "mean") { String::from("unit means") } else { format!("the {} of unit means", join_with_or(&centres)) };
    let bar_centre = if centres.iter().all(|c| *c == "mean") { String::from("mean of unit means") } else { centre.clone() };

    let mut parts = vec![head];
    if shows_points {
        parts.push(String::from("points are unit means"));
    }
    if shows_bars {
        if let Some(labels) = &err_labels {
            parts.push(format!("bars show {labels} of {centre}{not_drawn}"));
        } else if single_unit_omitted_err {
            parts.push(format!("bars show {bar_centre} (inferential error bars omitted for n = 1)"));
        } else {
            parts.push(format!("bars show {bar_centre}"));
        }
    } else if let Some(labels) = &err_labels {
        parts.push(format!("error bars show {labels} of {centre}{not_drawn}"));
    } else if single_unit_omitted_err {
        parts.push(String::from("inferential error bars omitted for n = 1"));
    } else if shows_distributions {
        if has_dist_fallback {
            parts.push(format!("distributions summarize unit means (points shown for n < {NESTED_DISTRIBUTION_MIN_UNITS})"));
        } else {
            parts.push(String::from("distributions summarize unit means"));
        }
    }

    Some(parts.join("; "))
}

/// Render the generated nested unit-count caption centered along the bottom margin of `scene`,
/// scaling font size cleanly on narrow single-column canvases so it never clips outside canvas bounds.
pub(super) fn render_nested_unit_caption(scene: &mut ChartScene, caption: &str, bottom_offset_pt: f64, typography: &ExportTypography) {
    let rich = RichText::plain(caption);
    let font_size_pt = super::brackets_cld::fit_bottom_caption_font_size_pt(&rich, 7.0, scene.width_pt, typography);
    let x = 0.5 * scene.width_pt;
    let y = (scene.height_pt - 5.0 - bottom_offset_pt.max(0.0)).max(scene.plot_rect_pt.bottom() + 9.0);
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich,
        anchor_pt: PointPt { x, y },
        anchor: TextAnchor::Middle,
        font_size_pt,
        rotation_deg: 0.0,
        color: Rgba8::rgba(0x4B, 0x55, 0x63, 0xFF),
    }));
}
