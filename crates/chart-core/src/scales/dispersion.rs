//! Active error-bar dispersion metric and box-plot whisker labelling (`F4.5`).
//!
//! Ensures every figure with active error bars or box-plot whiskers states what those marks represent.

use std::borrow::Cow;

use curvebook_doc::{
    ErrorBarMetric, ErrorBarSpec, GraphKind, GraphSpec, GraphicalDataObject, GroupedArrangement, MultivariatePlotMode, ProjectDocument,
    SMALL_N_ERROR_BAR_LIMIT, SeriesSpec, SmallNErrorBars, SubcolumnMode, SummaryMeasure, TableArchetype, WhiskerMethod, XColumnMode,
};
use curvebook_math::{ConfidenceLevel, SafeClamp};
use curvebook_palette::Rgba8;
use curvebook_text::{ExportTypography, RichText, measure_text_pt_with_typography, metrics::split_rich_text_lines, parse_markup};

use crate::figure_style::ResolvedFigureStyle;
use crate::scene::{ChartScene, ChartWarning, PointPt, PositionedText, ScenePrimitive, TextAnchor};

const DISPERSION_SUBTITLE_COLOR: Rgba8 = Rgba8::rgb(82, 88, 98);
const MIN_SUBTITLE_FONT_PT: f64 = 5.5;

/// Canonical human-readable label for an [`ErrorBarMetric`] (`F4.5`, `CB-1848`, `CB-1849`).
#[must_use]
pub const fn error_bar_metric_label(metric: ErrorBarMetric, subcolumn_mode: Option<SubcolumnMode>) -> &'static str {
    if matches!(subcolumn_mode, Some(SubcolumnMode::MeanLowHigh | SubcolumnMode::UpperLowerLimits)) {
        return "entered limits";
    }
    match metric {
        ErrorBarMetric::Sd => "SD",
        ErrorBarMetric::Sem => "SEM",
        ErrorBarMetric::ConfidenceInterval95 => "95% CI",
        ErrorBarMetric::InterquartileRange => "IQR",
        ErrorBarMetric::Range => "Range",
        ErrorBarMetric::ExplicitSubcolumns => match subcolumn_mode {
            Some(SubcolumnMode::MeanSd | SubcolumnMode::MeanSdN | SubcolumnMode::MeanCvN) => "SD",
            Some(SubcolumnMode::MeanSem | SubcolumnMode::MeanSemN) => "SEM",
            Some(SubcolumnMode::MedianIqr) => "IQR",
            Some(SubcolumnMode::MeanLowHigh | SubcolumnMode::UpperLowerLimits) => "entered limits",
            None | Some(SubcolumnMode::Single | SubcolumnMode::RawReplicates(_)) => "explicit bounds",
        },
    }
}

const fn error_bar_metric_label_for_summary(
    metric: ErrorBarMetric,
    subcolumn_mode: Option<SubcolumnMode>,
    summary: Option<SummaryMeasure>,
) -> &'static str {
    if matches!(subcolumn_mode, Some(SubcolumnMode::MeanLowHigh | SubcolumnMode::UpperLowerLimits)) {
        return "entered limits";
    }
    if matches!(summary, Some(SummaryMeasure::GeometricMean)) {
        match metric {
            ErrorBarMetric::Sd => return "geometric SD",
            ErrorBarMetric::Sem => return "geometric SEM",
            _ => {}
        }
    }
    error_bar_metric_label(metric, subcolumn_mode)
}

const fn gdo_summary_measure(gdo: &GraphicalDataObject) -> Option<SummaryMeasure> {
    match gdo {
        GraphicalDataObject::BarWithReplicates { summary, .. } | GraphicalDataObject::AlignedDotPlot { summary, .. } => Some(*summary),
        GraphicalDataObject::FloatingBar { summary, .. } => *summary,
        _ => None,
    }
}

/// Summary measure the error bars are really drawn around. Tables of entered means and XY rows are
/// plotted with their arithmetic mean whatever summary the series asks for.
fn drawn_summary_measure(gdo: &GraphicalDataObject, table: Option<&TableArchetype>, mode: Option<SubcolumnMode>) -> Option<SummaryMeasure> {
    if matches!(table, Some(TableArchetype::Xy(_))) || mode.is_some_and(SubcolumnMode::is_pre_summarized) {
        return None;
    }
    gdo_summary_measure(gdo)
}

/// Canonical human-readable label for a box-plot [`WhiskerMethod`] (`F4.5`).
#[must_use]
pub const fn whisker_method_label(method: WhiskerMethod) -> &'static str {
    match method {
        WhiskerMethod::Tukey1_5Iqr => "Tukey 1.5\u{00d7}IQR",
        WhiskerMethod::MinToMax => "min\u{2013}max",
        WhiskerMethod::Percentile10To90 => "10\u{2013}90th percentile",
        WhiskerMethod::Percentile5To95 => "5\u{2013}95th percentile",
        WhiskerMethod::Percentile2_5To97_5 => "2.5\u{2013}97.5th percentile",
        WhiskerMethod::Percentile1To99 => "1\u{2013}99th percentile",
    }
}

fn push_unique_str(out: &mut Vec<&'static str>, value: &'static str) {
    if !out.contains(&value) {
        out.push(value);
    }
}

fn push_unique_cow(out: &mut Vec<Cow<'static, str>>, value: Cow<'static, str>) {
    if !out.iter().any(|existing| existing == &value) {
        out.push(value);
    }
}

fn static_ci_label(conf: ConfidenceLevel) -> Option<&'static str> {
    let p = conf.percent();
    if (p - 95.0).abs() < 1e-6 {
        Some("95% CI")
    } else if (p - 99.0).abs() < 1e-6 {
        Some("99% CI")
    } else if (p - 90.0).abs() < 1e-6 {
        Some("90% CI")
    } else if (p - 99.9).abs() < 1e-6 {
        Some("99.9% CI")
    } else if (p - 99.5).abs() < 1e-6 {
        Some("99.5% CI")
    } else if (p - 98.0).abs() < 1e-6 {
        Some("98% CI")
    } else if (p - 80.0).abs() < 1e-6 {
        Some("80% CI")
    } else if (p - 50.0).abs() < 1e-6 {
        Some("50% CI")
    } else {
        None
    }
}

fn format_ci_label(conf: ConfidenceLevel) -> Cow<'static, str> {
    if let Some(s) = static_ci_label(conf) {
        Cow::Borrowed(s)
    } else {
        let raw = format!("{:.2}", conf.percent());
        let trimmed = curvebook_math::format::trim_decimal_trailing_zeros(&raw);
        Cow::Owned(format!("{trimmed}% CI"))
    }
}

fn nested_series_emits_distribution(graph: &GraphSpec, nested: &curvebook_doc::NestedTable, series_idx: usize) -> bool {
    nested.groups.iter().enumerate().any(|(g_idx, group)| {
        let owner_idx = graph.series.iter().position(|s| s.data_set_index == g_idx).unwrap_or(0);
        owner_idx == series_idx
            && crate::column_grouped::nested::nested_group_active_unit_count(group) >= crate::column_grouped::nested::NESTED_DISTRIBUTION_MIN_UNITS
    })
}

/// Whether the app leaves the interval `eb` of `series` out of a group of `n` values (`F4.1`).
fn omits_interval_at(graph: &GraphSpec, series: &SeriesSpec, eb: &ErrorBarSpec, n: usize) -> bool {
    if graph.kind == GraphKind::Xy {
        return eb.is_omitted_at(n);
    }
    let stacked = graph.kind == GraphKind::Grouped && graph.grouped_arrangement == GroupedArrangement::Stacked;
    crate::column_grouped::summary_bars::should_omit_default_small_n_error_bar(&series.gdo, eb, n, stacked)
}

/// Data sets drawn in the style of `graph.series[series_idx]`. Group graphs draw data sets without a
/// series of their own like the first one.
fn styled_data_sets(graph: &GraphSpec, table: &TableArchetype, series_idx: usize) -> Vec<usize> {
    let Some(series) = graph.series.get(series_idx) else {
        return Vec::new();
    };
    let count = match table {
        TableArchetype::Column(t) => t.data_sets.len(),
        TableArchetype::Grouped(t) => t.data_sets.len(),
        TableArchetype::Nested(t) => t.groups.len(),
        _ => 0,
    };
    let mut out = vec![series.data_set_index];
    if series_idx == 0 {
        out.extend((0..count).filter(|i| graph.series.iter().all(|s| s.data_set_index != *i)));
    }
    out
}

/// One group whose interval the app left out because it has few values.
struct SmallNOmission {
    series_idx: usize,
    row: usize,
    is_x: bool,
    label: String,
    n: usize,
    /// The figure was saved before schema v16, so its caption stays as it was.
    before_schema_16: bool,
}

fn error_bar_metric_is_compatible(metric: ErrorBarMetric, subcol_mode: Option<SubcolumnMode>, summary: Option<SummaryMeasure>) -> bool {
    if let Some(mode) = subcol_mode {
        if !mode.supports_error_bar_metric(metric) {
            return false;
        }
        if mode.is_pre_summarized() {
            return true;
        }
    } else if metric == ErrorBarMetric::ExplicitSubcolumns {
        return false;
    }
    !matches!((summary, metric), (Some(SummaryMeasure::Median), ErrorBarMetric::Sd | ErrorBarMetric::Sem))
}

fn gdo_draws_cartesian_error_bars(gdo: &GraphicalDataObject) -> bool {
    matches!(
        gdo,
        GraphicalDataObject::BarWithReplicates { .. } | GraphicalDataObject::AlignedDotPlot { .. } | GraphicalDataObject::ScatterAndLine { .. }
    )
}

fn series_small_n_omissions(graph: &GraphSpec, doc: &ProjectDocument, series_idx: usize) -> (Vec<SmallNOmission>, usize) {
    let mut omitted = Vec::new();
    let mut drawn = 0;
    let Some(series) = graph.series.get(series_idx) else {
        return (omitted, drawn);
    };
    let (Some(eb), Some(ds)) = (series.y_error_bars, crate::resolve_data_sheet_or_upstream(doc, &series.source_sheet_id)) else {
        return (omitted, drawn);
    };
    for index in styled_data_sets(graph, &ds.archetype, series_idx) {
        let (title, rows): (&str, &[String]) = match &ds.archetype {
            TableArchetype::Column(t) => (t.data_sets.get(index).map_or("", |d| d.title.as_str()), &[]),
            TableArchetype::Grouped(t) => (t.data_sets.get(index).map_or("", |d| d.title.as_str()), &t.row_titles),
            TableArchetype::Nested(t) => (t.groups.get(index).map_or("", |g| g.title.as_str()), &[]),
            TableArchetype::Xy(t) => (t.data_sets.get(index).map_or("", |d| d.title.as_str()), &[]),
            _ => continue,
        };
        let by_row = matches!(ds.archetype, TableArchetype::Grouped(_) | TableArchetype::Xy(_));
        for (row, n) in ds.archetype.raw_group_sizes(index).unwrap_or_default().into_iter().enumerate().filter(|&(_, n)| n > 0) {
            if !omits_interval_at(graph, series, &eb, n) {
                drawn += usize::from(n > 1);
                continue;
            }
            let title = if title.trim().is_empty() { format!("column {}", index + 1) } else { title.to_owned() };
            let label = match rows.get(row).filter(|r| !r.trim().is_empty()) {
                Some(row_title) => format!("{title}, {row_title}"),
                None if by_row => format!("{title}, row {}", row + 1),
                None => title,
            };
            omitted.push(SmallNOmission { series_idx, row, is_x: false, label, n, before_schema_16: eb.small_n == SmallNErrorBars::BeforeSchema16 });
        }
    }
    (omitted, drawn)
}

fn series_x_small_n_omissions(graph: &GraphSpec, doc: &ProjectDocument, series_idx: usize) -> (Vec<SmallNOmission>, usize) {
    let mut omitted = Vec::new();
    let mut drawn = 0;
    if graph.kind != GraphKind::Xy {
        return (omitted, drawn);
    }
    let Some(series) = graph.series.get(series_idx) else {
        return (omitted, drawn);
    };
    let (Some(eb), Some(ds)) = (series.x_error_bars, crate::resolve_data_sheet_or_upstream(doc, &series.source_sheet_id)) else {
        return (omitted, drawn);
    };
    let TableArchetype::Xy(xy) = &ds.archetype else {
        return (omitted, drawn);
    };
    let XColumnMode::Numbers { subcolumn_mode } = xy.x_mode else {
        return (omitted, drawn);
    };
    if !matches!(subcolumn_mode, SubcolumnMode::RawReplicates(_)) || subcolumn_mode.subcolumn_count() <= 1 {
        return (omitted, drawn);
    }
    let y_ds = xy.data_sets.get(series.data_set_index);
    let y_presum = xy.y_subcolumn_mode.is_pre_summarized();
    let base_title = y_ds
        .map(|d| d.title.as_str())
        .filter(|t| !t.trim().is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| format!("column {}", series.data_set_index + 1));
    for row in 0..xy.row_count() {
        let has_active_y = y_ds.and_then(|d| d.cells.get(row)).is_some_and(|cells| {
            if y_presum {
                cells.first().and_then(curvebook_doc::Cell::active_number).is_some()
            } else {
                cells.iter().any(|c| c.active_number().is_some())
            }
        });
        if !has_active_y {
            continue;
        }
        let n = xy.x_cells.get(row).map_or(0, |cells| cells.iter().filter(|c| c.active_number().is_some()).count());
        if n == 0 {
            continue;
        }
        if !omits_interval_at(graph, series, &eb, n) {
            drawn += usize::from(n > 1);
            continue;
        }
        let row_part = xy.row_titles.get(row).filter(|r| !r.trim().is_empty()).cloned().unwrap_or_else(|| format!("row {}", row + 1));
        omitted.push(SmallNOmission {
            series_idx,
            row,
            is_x: true,
            label: format!("{base_title} (X), {row_part}"),
            n,
            before_schema_16: eb.small_n == SmallNErrorBars::BeforeSchema16,
        });
    }
    (omitted, drawn)
}

/// Groups without an interval in a figure that draws one for others, and so looks uneven.
fn small_n_omissions(graph: &GraphSpec, doc: &ProjectDocument) -> Vec<SmallNOmission> {
    if !matches!(graph.kind, GraphKind::Xy | GraphKind::Column | GraphKind::Grouped) {
        return Vec::new();
    }
    let mut all_omitted = Vec::new();
    let mut total_drawn = 0_usize;
    for i in 0..graph.series.len() {
        if !graph.series.get(i).is_some_and(|s| s.show_raw_data) {
            continue;
        }
        if series_can_draw_y_error_bars(graph, doc, i) {
            let (omitted, drawn) = series_small_n_omissions(graph, doc, i);
            total_drawn += drawn;
            all_omitted.extend(omitted);
        }
        if series_can_draw_x_error_bars(graph, doc, i) {
            let (omitted, drawn) = series_x_small_n_omissions(graph, doc, i);
            total_drawn += drawn;
            all_omitted.extend(omitted);
        }
    }
    if total_drawn == 0 {
        return Vec::new();
    }
    all_omitted
}

fn series_can_draw_y_error_bars(graph: &GraphSpec, doc: &ProjectDocument, series_idx: usize) -> bool {
    let Some(series) = graph.series.get(series_idx) else {
        return false;
    };
    let Some(eb) = series.y_error_bars else {
        return false;
    };
    if !gdo_draws_cartesian_error_bars(&series.gdo) {
        return false;
    }
    let table = crate::resolve_data_sheet_or_upstream(doc, &series.source_sheet_id).map(|d| &d.archetype);
    let subcol_mode = table.and_then(|t| match t {
        TableArchetype::Xy(xy) => Some(xy.y_subcolumn_mode),
        TableArchetype::Column(c) => Some(c.subcolumn_mode),
        TableArchetype::Grouped(g) => Some(g.subcolumn_mode),
        _ => None,
    });
    let summary = drawn_summary_measure(&series.gdo, table, subcol_mode);
    if !error_bar_metric_is_compatible(eb.metric, subcol_mode, summary) {
        return false;
    }
    match table {
        Some(TableArchetype::Xy(t)) => t.y_subcolumn_mode.subcolumn_count() > 1,
        Some(TableArchetype::Grouped(t)) => t.subcolumn_mode.subcolumn_count() > 1,
        Some(TableArchetype::Column(_) | TableArchetype::Nested(_)) | None => true,
        _ => false,
    }
}

fn series_can_draw_x_error_bars(graph: &GraphSpec, doc: &ProjectDocument, series_idx: usize) -> bool {
    let Some(series) = graph.series.get(series_idx) else {
        return false;
    };
    let Some(eb) = series.x_error_bars else {
        return false;
    };
    if graph.kind != GraphKind::Xy || !gdo_draws_cartesian_error_bars(&series.gdo) {
        return false;
    }
    match crate::resolve_data_sheet_or_upstream(doc, &series.source_sheet_id).map(|d| &d.archetype) {
        Some(TableArchetype::Xy(t)) => match t.x_mode {
            XColumnMode::Numbers { subcolumn_mode } => {
                subcolumn_mode.subcolumn_count() > 1 && error_bar_metric_is_compatible(eb.metric, Some(subcolumn_mode), None)
            }
            _ => false,
        },
        _ => false,
    }
}

/// `"not drawn for 2 groups with n ≤ 3"`.
pub(crate) fn small_n_not_drawn(count: usize, noun: &str) -> String {
    format!("not drawn for {count} {noun}{} with n \u{2264} {SMALL_N_ERROR_BAR_LIMIT}", if count == 1 { "" } else { "s" })
}

/// Text to add after the error-bar labels `error_bars` when the app left the interval out of some
/// groups, such as `" (not drawn for 2 groups with n ≤ 3)"`; empty when there is nothing to say.
#[must_use]
pub fn small_n_omission_note(graph: &GraphSpec, doc: &ProjectDocument, error_bars: &[&str]) -> String {
    const CI_LABEL: &str = "95% CI";
    if !error_bars.contains(&CI_LABEL) {
        return String::new();
    }
    let omitted = small_n_omissions(graph, doc);
    let active: Vec<&SmallNOmission> = omitted.iter().filter(|o| !o.before_schema_16).collect();
    if active.is_empty() {
        return String::new();
    }
    if graph.kind == GraphKind::Xy {
        let x_only = active.iter().all(|o| o.is_x);
        let y_only = active.iter().all(|o| !o.is_x);
        let mut seen: Vec<(usize, usize)> = Vec::new();
        for o in active {
            let key = (o.series_idx, o.row);
            if !seen.contains(&key) {
                seen.push(key);
            }
        }
        let subject = if x_only {
            "X 95% CI "
        } else if !y_only || error_bars.len() > 1 {
            "95% CI "
        } else {
            ""
        };
        return format!(" ({subject}{})", small_n_not_drawn(seen.len(), "point"));
    }
    let subject = if error_bars.len() > 1 { "95% CI " } else { "" };
    format!(" ({subject}{})", small_n_not_drawn(active.len(), "group"))
}

/// Name the groups that have no error bar because the app left it out (`F4.1`).
fn small_n_omission_notice(graph: &GraphSpec, doc: &ProjectDocument) -> Option<ChartWarning> {
    const MAX_NAMED: usize = 6;
    let omitted = small_n_omissions(graph, doc);
    if omitted.is_empty() {
        return None;
    }
    let mut names: Vec<String> = omitted.iter().take(MAX_NAMED).map(|o| format!("{} (n = {})", o.label, o.n)).collect();
    if omitted.len() > MAX_NAMED {
        names.push(format!("and {} more", omitted.len() - MAX_NAMED));
    }
    Some(ChartWarning::notice(
        "small_n_error_bar_omitted",
        format!(
            "the default 95% CI is not drawn at n \u{2264} {SMALL_N_ERROR_BAR_LIMIT}: {}. Choose an error bar for the series to draw one.",
            names.join("; ")
        ),
    ))
}

/// Collect deduplicated active error-bar and whisker labels for `graph` (`F4.5`).
#[must_use]
pub fn collect_graph_dispersion_labels(graph: &GraphSpec, doc: &ProjectDocument) -> (Vec<&'static str>, Vec<&'static str>) {
    let (eb_cow, whiskers) = collect_graph_dispersion_cow_labels(graph, doc);
    let mut error_bars = Vec::with_capacity(eb_cow.len());
    for label in eb_cow {
        match label {
            Cow::Borrowed(s) => push_unique_str(&mut error_bars, s),
            Cow::Owned(_) => push_unique_str(&mut error_bars, "CI"),
        }
    }
    (error_bars, whiskers)
}

fn collect_graph_dispersion_cow_labels(graph: &GraphSpec, doc: &ProjectDocument) -> (Vec<Cow<'static, str>>, Vec<&'static str>) {
    let mut error_bars: Vec<Cow<'static, str>> = Vec::new();
    let mut whiskers: Vec<&'static str> = Vec::new();

    match graph.kind {
        GraphKind::Survival => {
            let (ci_levels, draws_se) = crate::survival_cat::survival_drawn_dispersion(graph, doc);
            for conf in ci_levels {
                push_unique_cow(&mut error_bars, format_ci_label(conf));
            }
            if draws_se {
                push_unique_cow(&mut error_bars, Cow::Borrowed("SE"));
            }
        }
        GraphKind::Xy | GraphKind::Column | GraphKind::Grouped => {
            for (s_idx, series) in graph.series.iter().enumerate() {
                if !series.show_raw_data {
                    continue;
                }
                let ds = crate::resolve_data_sheet_or_upstream(doc, &series.source_sheet_id);
                let subcol_mode = ds.and_then(|d| match &d.archetype {
                    TableArchetype::Xy(t) => Some(t.y_subcolumn_mode),
                    TableArchetype::Column(t) => Some(t.subcolumn_mode),
                    TableArchetype::Grouped(t) => Some(t.subcolumn_mode),
                    _ => None,
                });
                match &series.gdo {
                    GraphicalDataObject::BoxAndWhisker { whiskers: method, .. } | GraphicalDataObject::Raincloud { whiskers: method, .. } => {
                        let emits_whiskers = if subcol_mode.is_some_and(SubcolumnMode::is_pre_summarized) {
                            false
                        } else {
                            match ds.map(|d| &d.archetype) {
                                Some(TableArchetype::Nested(nested)) => nested_series_emits_distribution(graph, nested, s_idx),
                                _ => true,
                            }
                        };
                        if emits_whiskers {
                            push_unique_str(&mut whiskers, whisker_method_label(*method));
                        }
                    }
                    GraphicalDataObject::BarWithReplicates { .. }
                    | GraphicalDataObject::AlignedDotPlot { .. }
                    | GraphicalDataObject::ScatterAndLine { .. } => {
                        // A series that has every interval left out shows none to label.
                        let can_draw_y_err = series_can_draw_y_error_bars(graph, doc, s_idx)
                            && !matches!(series_small_n_omissions(graph, doc, s_idx), (omitted, 0) if !omitted.is_empty());
                        if can_draw_y_err && let Some(eb) = series.y_error_bars {
                            push_unique_cow(
                                &mut error_bars,
                                Cow::Borrowed(error_bar_metric_label_for_summary(
                                    eb.metric,
                                    subcol_mode,
                                    drawn_summary_measure(&series.gdo, ds.map(|d| &d.archetype), subcol_mode),
                                )),
                            );
                        }
                        let x_subcol_mode = ds.and_then(|d| match &d.archetype {
                            TableArchetype::Xy(t) => match t.x_mode {
                                XColumnMode::Numbers { subcolumn_mode, .. } => Some(subcolumn_mode),
                                _ => None,
                            },
                            _ => None,
                        });
                        let can_draw_x_err = series_can_draw_x_error_bars(graph, doc, s_idx)
                            && !matches!(series_x_small_n_omissions(graph, doc, s_idx), (omitted, 0) if !omitted.is_empty());
                        if can_draw_x_err && let Some(eb) = series.x_error_bars {
                            push_unique_cow(&mut error_bars, Cow::Borrowed(error_bar_metric_label(eb.metric, x_subcol_mode)));
                        }
                    }
                    GraphicalDataObject::FloatingBar { .. }
                    | GraphicalDataObject::Violin { .. }
                    | GraphicalDataObject::BeforeAfterLines { .. }
                    | GraphicalDataObject::KaplanMeierStep { .. }
                    | GraphicalDataObject::PartsOfWhole { .. } => {}
                }
            }
        }
        GraphKind::MultipleVariables => {
            if let Some(mv) = &graph.multivariate
                && let MultivariatePlotMode::CategoricalSummary { gdo, y_error_bars } = &mv.plot_mode
            {
                if let GraphicalDataObject::BoxAndWhisker { whiskers: method, .. } | GraphicalDataObject::Raincloud { whiskers: method, .. } = gdo {
                    push_unique_str(&mut whiskers, whisker_method_label(*method));
                }
                if let Some(eb) = y_error_bars
                    && error_bar_metric_is_compatible(eb.metric, None, gdo_summary_measure(gdo))
                {
                    push_unique_cow(&mut error_bars, Cow::Borrowed(error_bar_metric_label_for_summary(eb.metric, None, gdo_summary_measure(gdo))));
                }
            }
        }
        GraphKind::Histogram | GraphKind::Contingency | GraphKind::PartsOfWhole | GraphKind::Diagnostic(_) => {}
    }

    (error_bars, whiskers)
}

/// Per-series active uncertainty encoding summary used to name mixed measures by series (`FD24`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeriesDispersionEntry {
    /// Zero-based series index within `GraphSpec::series`.
    pub series_index: usize,
    /// Display label for the series (legend label, data-set column title, or `"Series <k>"`).
    pub series_label: String,
    /// Active Y error-bar label (for example `"SD"`, `"SEM"`, `"95% CI"`), if drawn.
    pub y_error_bar: Option<Cow<'static, str>>,
    /// Active X error-bar label (for example `"SEM"`), if drawn.
    pub x_error_bar: Option<Cow<'static, str>>,
    /// Active box-plot / raincloud whisker rule label (for example `"Tukey 1.5×IQR"`), if drawn.
    pub whisker: Option<&'static str>,
}

impl SeriesDispersionEntry {
    /// Format the active uncertainty descriptor(s) for this series, or `None` when none are drawn.
    #[must_use]
    pub fn format_descriptor(&self) -> Option<String> {
        let mut parts = Vec::new();
        if let Some(y) = &self.y_error_bar {
            if self.x_error_bar.is_some() {
                parts.push(format!("Y {y}"));
            } else {
                parts.push(y.as_ref().to_owned());
            }
        }
        if let Some(x) = &self.x_error_bar {
            parts.push(format!("X {x}"));
        }
        if let Some(w) = self.whisker {
            parts.push(format!("whiskers: {w}"));
        }
        (!parts.is_empty()).then(|| parts.join(", "))
    }
}

fn series_display_name(graph: &GraphSpec, doc: &ProjectDocument, s_idx: usize) -> String {
    if let Some(series) = graph.series.get(s_idx) {
        if let Some(lbl) = series.legend_label.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            return lbl.to_owned();
        }
        if let Some(ds) = crate::resolve_data_sheet_or_upstream(doc, &series.source_sheet_id)
            && let Some(cols) = ds.archetype.data_set_columns()
            && let Some(col) = cols.get(series.data_set_index)
            && !col.title.trim().is_empty()
        {
            return col.title.trim().to_owned();
        }
    }
    format!("Series {}", s_idx + 1)
}

/// Collect active error-bar and whisker labels separately for each series (`FD24`).
#[must_use]
pub fn collect_series_dispersion_entries(graph: &GraphSpec, doc: &ProjectDocument) -> Vec<SeriesDispersionEntry> {
    let mut out = Vec::new();
    if !matches!(graph.kind, GraphKind::Xy | GraphKind::Column | GraphKind::Grouped) {
        return out;
    }
    for (s_idx, series) in graph.series.iter().enumerate() {
        if !series.show_raw_data {
            continue;
        }
        let ds = crate::resolve_data_sheet_or_upstream(doc, &series.source_sheet_id);
        let subcol_mode = ds.and_then(|d| match &d.archetype {
            TableArchetype::Xy(t) => Some(t.y_subcolumn_mode),
            TableArchetype::Column(t) => Some(t.subcolumn_mode),
            TableArchetype::Grouped(t) => Some(t.subcolumn_mode),
            _ => None,
        });
        let mut y_error_bar = None;
        let mut x_error_bar = None;
        let mut whisker = None;
        match &series.gdo {
            GraphicalDataObject::BoxAndWhisker { whiskers: method, .. } | GraphicalDataObject::Raincloud { whiskers: method, .. } => {
                let emits_whiskers = if subcol_mode.is_some_and(SubcolumnMode::is_pre_summarized) {
                    false
                } else {
                    match ds.map(|d| &d.archetype) {
                        Some(TableArchetype::Nested(nested)) => nested_series_emits_distribution(graph, nested, s_idx),
                        _ => true,
                    }
                };
                if emits_whiskers {
                    whisker = Some(whisker_method_label(*method));
                }
            }
            GraphicalDataObject::BarWithReplicates { .. }
            | GraphicalDataObject::AlignedDotPlot { .. }
            | GraphicalDataObject::ScatterAndLine { .. } => {
                let can_draw_y_err = series_can_draw_y_error_bars(graph, doc, s_idx)
                    && !matches!(series_small_n_omissions(graph, doc, s_idx), (omitted, 0) if !omitted.is_empty());
                if can_draw_y_err && let Some(eb) = series.y_error_bars {
                    y_error_bar = Some(Cow::Borrowed(error_bar_metric_label_for_summary(
                        eb.metric,
                        subcol_mode,
                        drawn_summary_measure(&series.gdo, ds.map(|d| &d.archetype), subcol_mode),
                    )));
                }
                let x_subcol_mode = ds.and_then(|d| match &d.archetype {
                    TableArchetype::Xy(t) => match t.x_mode {
                        XColumnMode::Numbers { subcolumn_mode, .. } => Some(subcolumn_mode),
                        _ => None,
                    },
                    _ => None,
                });
                let can_draw_x_err = series_can_draw_x_error_bars(graph, doc, s_idx)
                    && !matches!(series_x_small_n_omissions(graph, doc, s_idx), (omitted, 0) if !omitted.is_empty());
                if can_draw_x_err && let Some(eb) = series.x_error_bars {
                    x_error_bar = Some(Cow::Borrowed(error_bar_metric_label(eb.metric, x_subcol_mode)));
                }
            }
            GraphicalDataObject::FloatingBar { .. }
            | GraphicalDataObject::Violin { .. }
            | GraphicalDataObject::BeforeAfterLines { .. }
            | GraphicalDataObject::KaplanMeierStep { .. }
            | GraphicalDataObject::PartsOfWhole { .. } => {}
        }
        if y_error_bar.is_some() || x_error_bar.is_some() || whisker.is_some() {
            out.push(SeriesDispersionEntry {
                series_index: s_idx,
                series_label: series_display_name(graph, doc, s_idx),
                y_error_bar,
                x_error_bar,
                whisker,
            });
        }
    }
    out
}

/// Format per-series uncertainty labels when series in `graph` use different error-bar or whisker
/// measures (`FD24`). Returns `None` when zero or one measure is shared uniformly across series so
/// uniform captions remain compact and unchanged.
#[must_use]
pub fn format_per_series_dispersion_detail(graph: &GraphSpec, doc: &ProjectDocument) -> Option<String> {
    let entries = collect_series_dispersion_entries(graph, doc);
    if entries.len() < 2 {
        return None;
    }
    let descs: Vec<(&str, String)> = entries.iter().filter_map(|e| e.format_descriptor().map(|d| (e.series_label.as_str(), d))).collect();
    let (_, first) = descs.first()?;
    let mixed = descs.iter().any(|(_, d)| d != first);
    if !mixed {
        return None;
    }
    let parts: Vec<String> = descs.iter().map(|(label, desc)| format!("{label}: {desc}")).collect();
    Some(parts.join("; "))
}

/// Build the concise dispersion/whisker subtitle string for `graph` (`F4.5`, `FD24`),
/// or `None` if no active error bars or box-plot whiskers are drawn.
#[must_use]
pub fn dispersion_caption_for_graph(graph: &GraphSpec, doc: &ProjectDocument) -> Option<String> {
    let (error_bars, whiskers) = collect_graph_dispersion_cow_labels(graph, doc);
    dispersion_caption(graph, doc, &error_bars, &whiskers)
}

fn dispersion_caption(graph: &GraphSpec, doc: &ProjectDocument, error_bars: &[Cow<'static, str>], whiskers: &[&str]) -> Option<String> {
    let eb_refs: Vec<&str> = error_bars.iter().map(Cow::as_ref).collect();
    let note = small_n_omission_note(graph, doc, &eb_refs);
    if (!eb_refs.is_empty() || !whiskers.is_empty())
        && let Some(per_series) = format_per_series_dispersion_detail(graph, doc)
    {
        return Some(format!("Dispersion by series: {per_series}{note}"));
    }
    match (eb_refs.is_empty(), whiskers.is_empty()) {
        (true, true) => None,
        (false, true) => Some(format!("Error bars: {}{note}", eb_refs.join(", "))),
        (true, false) => Some(format!("Whiskers: {}", whiskers.join(", "))),
        (false, false) => Some(format!("Error bars: {}{note}; whiskers: {}", eb_refs.join(", "), whiskers.join(", "))),
    }
}

fn scene_has_emitted_error_bars(scene: &ChartScene) -> bool {
    scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::PushGroup { id } if id == "error-bars"))
}

struct DispersionSubtitleLayout {
    rich: RichText,
    font_size_pt: f64,
    measured_w: f64,
    baseline_y: f64,
}

fn dispersion_subtitle_layout(
    graph: &GraphSpec,
    doc: &ProjectDocument,
    style: &ResolvedFigureStyle,
    typography: &ExportTypography,
    scene: &ChartScene,
) -> Option<DispersionSubtitleLayout> {
    let (mut error_bars, whiskers) = collect_graph_dispersion_cow_labels(graph, doc);
    if !error_bars.is_empty() && graph.kind != GraphKind::Survival && !scene_has_emitted_error_bars(scene) {
        error_bars.clear();
    }
    let caption = dispersion_caption(graph, doc, &error_bars, &whiskers)?;

    let rich = RichText::plain(&caption);
    let base_font_pt = style.dense_pt.max(MIN_SUBTITLE_FONT_PT);
    let max_w = (scene.width_pt - 8.0).max(20.0);
    let mut font_size_pt = base_font_pt;
    let mut measured_w = measure_text_pt_with_typography(&rich, font_size_pt, typography, None).width_pt;
    if measured_w > max_w && measured_w.is_finite() && measured_w > 0.0 {
        font_size_pt = (font_size_pt * (max_w / measured_w)).clamp_or_lo(MIN_SUBTITLE_FONT_PT, base_font_pt);
        measured_w = measure_text_pt_with_typography(&rich, font_size_pt, typography, None).width_pt;
    }

    let baseline_y = if graph.title.trim().is_empty() {
        (scene.plot_rect_pt.y - 5.0).clamp_or_lo(font_size_pt + 2.0, 14.0)
    } else {
        let title_lines = split_rich_text_lines(&parse_markup(&graph.title)).len().max(1);
        let title_bottom = 18.0 + ((title_lines - 1) as f64) * (style.title_pt * 1.20) + style.title_pt * 0.25;
        (title_bottom + font_size_pt + 1.5).clamp_or_lo(font_size_pt + 2.0, (scene.height_pt - 4.0).max(font_size_pt + 2.0))
    };

    // The comparison badge stands in the top right corner, where an untitled figure has its subtitle.
    let badge_bottom = scene.primitives.iter().find_map(|p| match p {
        ScenePrimitive::Text(t) if t.rich.plain_text().starts_with("[Comparisons:") => {
            let badge_left = t.anchor_pt.x - measure_text_pt_with_typography(&t.rich, t.font_size_pt, typography, None).width_pt;
            (0.5 * (scene.width_pt + measured_w) + 4.0 > badge_left).then_some(t.anchor_pt.y + t.font_size_pt * 0.25)
        }
        _ => None,
    });
    let baseline_y = badge_bottom.map_or(baseline_y, |bottom| baseline_y.max(bottom + font_size_pt));

    Some(DispersionSubtitleLayout { rich, font_size_pt, measured_w, baseline_y })
}

/// Lower Y coordinate (in scene points) occupied by the F4.5 dispersion subtitle, or
/// `None` when no dispersion subtitle will be emitted for `scene`.
#[must_use]
pub fn dispersion_subtitle_bottom_y(
    graph: &GraphSpec,
    doc: &ProjectDocument,
    style: &ResolvedFigureStyle,
    typography: &ExportTypography,
    scene: &ChartScene,
) -> Option<f64> {
    let layout = dispersion_subtitle_layout(graph, doc, style, typography, scene)?;
    Some(layout.baseline_y + layout.font_size_pt * 0.25)
}

/// Emit a compact dispersion/whisker subtitle (`F4.5`).
///
/// Only labels error bars when error-bar geometry was actually emitted into `scene`
/// (avoiding dishonest labels when missing `N`, invalid dispersion, or small-*n* rules
/// omit error bars).
#[doc(hidden)]
pub fn emit_dispersion_subtitle(
    graph: &GraphSpec,
    doc: &ProjectDocument,
    style: &ResolvedFigureStyle,
    typography: &ExportTypography,
    scene: &mut ChartScene,
) {
    scene.warnings.extend(small_n_omission_notice(graph, doc));
    let Some(DispersionSubtitleLayout { rich, font_size_pt, measured_w, baseline_y }) =
        dispersion_subtitle_layout(graph, doc, style, typography, scene)
    else {
        return;
    };

    let half_w = 0.5 * measured_w;
    let min_x = (half_w + 2.0).min(scene.width_pt * 0.5);
    let max_x = (scene.width_pt - half_w - 2.0).max(scene.width_pt * 0.5);
    let anchor_x = (scene.width_pt * 0.5).clamp_or_lo(min_x, max_x);

    let positioned = PositionedText {
        rich,
        anchor_pt: PointPt::new(anchor_x, baseline_y),
        anchor: TextAnchor::Middle,
        font_size_pt,
        rotation_deg: 0.0,
        color: DISPERSION_SUBTITLE_COLOR,
    };
    scene.primitives.push(ScenePrimitive::Text(positioned));
}

#[cfg(test)]
mod tests {
    use super::*;
    use curvebook_doc::{
        ColumnDesignHint, ColumnTable, DataSheet, ErrorBarMetric, ErrorBarSpec, GraphKind, GraphSheet, GraphicalDataObject, ProjectDocument, SheetId,
        SubcolumnMode, SummaryMeasure, TableArchetype, XyTable,
    };
    use curvebook_palette::Rgba8;

    #[test]
    fn cb_1848_and_cb_1849_dispersion_labels_match_entered_limits_cv_and_geometric_summaries() {
        assert_eq!(error_bar_metric_label(ErrorBarMetric::ConfidenceInterval95, Some(SubcolumnMode::MeanLowHigh)), "entered limits");
        assert_eq!(error_bar_metric_label(ErrorBarMetric::Sd, Some(SubcolumnMode::UpperLowerLimits)), "entered limits");
        assert_eq!(error_bar_metric_label(ErrorBarMetric::ExplicitSubcolumns, Some(SubcolumnMode::MeanCvN)), "SD");

        let xy = XyTable::new(SubcolumnMode::MeanLowHigh, 1, 2).expect("xy");
        let ds_mlh = DataSheet::new(SheetId::new("xy-mlh"), "MLH", TableArchetype::Xy(xy)).expect("ds");
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds_mlh.clone()).expect("add ds");
        let mut gs_mlh = GraphSheet::new_uninitialized_for_data(SheetId::new("g-mlh"), &ds_mlh).expect("gs");
        gs_mlh.spec.kind = GraphKind::Xy;
        gs_mlh.spec.series[0].y_error_bars = Some(ErrorBarSpec { metric: ErrorBarMetric::ConfidenceInterval95, ..ErrorBarSpec::default() });
        assert_eq!(dispersion_caption_for_graph(&gs_mlh.spec, &doc).as_deref(), Some("Error bars: entered limits"));

        let col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 4).expect("col");
        let ds_geo = DataSheet::new(SheetId::new("col-geo"), "Geo", TableArchetype::Column(col)).expect("ds_geo");
        doc.add_data_sheet(ds_geo.clone()).expect("add ds_geo");
        let mut gs_geo = GraphSheet::new_uninitialized_for_data(SheetId::new("g-geo"), &ds_geo).expect("gs_geo");
        gs_geo.spec.kind = GraphKind::Column;
        gs_geo.spec.series[0].gdo = GraphicalDataObject::BarWithReplicates {
            summary: SummaryMeasure::GeometricMean,
            fill_color: Rgba8::rgb(0, 114, 178),
            border_color: Rgba8::BLACK,
            border_width_pt: 0.75,
            replicate_overlay: None,
        };
        gs_geo.spec.series[0].y_error_bars = Some(ErrorBarSpec { metric: ErrorBarMetric::Sd, ..ErrorBarSpec::default() });
        assert_eq!(dispersion_caption_for_graph(&gs_geo.spec, &doc).as_deref(), Some("Error bars: geometric SD"));
        gs_geo.spec.series[0].y_error_bars = Some(ErrorBarSpec { metric: ErrorBarMetric::Sem, ..ErrorBarSpec::default() });
        assert_eq!(dispersion_caption_for_graph(&gs_geo.spec, &doc).as_deref(), Some("Error bars: geometric SEM"));
    }

    #[test]
    fn caption_names_the_ordinary_sd_when_a_geometric_summary_cannot_be_drawn() {
        let gdo = GraphicalDataObject::BarWithReplicates {
            summary: SummaryMeasure::GeometricMean,
            fill_color: Rgba8::rgb(0, 114, 178),
            border_color: Rgba8::BLACK,
            border_width_pt: 0.75,
            replicate_overlay: None,
        };
        let caption = |archetype: TableArchetype, kind: GraphKind, metric: ErrorBarMetric| {
            let ds = DataSheet::new(SheetId::new("d"), "D", archetype).expect("ds");
            let mut doc = ProjectDocument::default();
            doc.add_data_sheet(ds.clone()).expect("add ds");
            let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g"), &ds).expect("gs");
            gs.spec.kind = kind;
            gs.spec.series[0].gdo = gdo.clone();
            gs.spec.series[0].y_error_bars = Some(ErrorBarSpec { metric, ..ErrorBarSpec::default() });
            dispersion_caption_for_graph(&gs.spec, &doc)
        };
        for mode in [SubcolumnMode::MeanSdN, SubcolumnMode::MeanSemN, SubcolumnMode::MeanCvN, SubcolumnMode::MeanSd] {
            let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 1).expect("col");
            col.subcolumn_mode = mode;
            col.data_sets[0].cells[0] = vec![curvebook_doc::Cell::number(5.0); mode.subcolumn_count()];
            let got = caption(TableArchetype::Column(col), GraphKind::Column, ErrorBarMetric::Sd);
            assert_eq!(got.as_deref(), Some("Error bars: SD"), "{mode:?}");
        }
        // XY rows are always summarized by their arithmetic mean.
        let xy = XyTable::new(SubcolumnMode::RawReplicates(3), 1, 2).expect("xy");
        let got = caption(TableArchetype::Xy(xy), GraphKind::Xy, ErrorBarMetric::Sem);
        assert_eq!(got.as_deref(), Some("Error bars: SEM"));
    }

    #[test]
    fn dispersion_subtitle_bottom_y_returns_none_without_emitted_error_bars() {
        let mut doc = ProjectDocument::default();
        let xy = curvebook_doc::XyTable::new(curvebook_doc::SubcolumnMode::RawReplicates(3), 1, 3).expect("xy");
        let ds = curvebook_doc::DataSheet::new("ds-sub", "Sub", curvebook_doc::TableArchetype::Xy(xy)).expect("ds");
        let mut g = GraphSpec::default_for_data_sheet(&ds);
        g.series[0].y_error_bars = Some(ErrorBarSpec { metric: ErrorBarMetric::Sd, ..ErrorBarSpec::default() });
        doc.add_data_sheet(ds).expect("add ds");
        let style = crate::resolve_figure_style(&doc, &g);
        let topo = ExportTypography::bundled_only();
        let mut scene = ChartScene::new("g", "G", 300.0, 200.0, None);
        assert_eq!(dispersion_subtitle_bottom_y(&g, &doc, &style, topo, &scene), None);
        scene.primitives.push(ScenePrimitive::PushGroup { id: String::from("error-bars") });
        let y = dispersion_subtitle_bottom_y(&g, &doc, &style, topo, &scene).expect("subtitle bottom y");
        assert!(y.is_finite() && y > 0.0);
    }

    #[test]
    fn untitled_dispersion_subtitle_moves_below_comparison_badge() {
        use curvebook_doc::{
            AnalysisKind, AnalysisSpec, BracketLabelMode, BracketStyle, Cell, FigureStyle, OneWayAnovaSpec, PairwiseBracketSpec,
            PairwiseComparisonRecord, ResultSheet, ResultStatus, SizePt,
        };

        let mut doc = ProjectDocument::new("BadgeOverlap").expect("doc");
        let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 5).expect("col");
        let names = ["Control", "Low", "High"];
        let vals = [[10.0, 11.0, 9.5, 10.5, 10.2], [18.0, 19.0, 17.5, 18.5, 18.2], [25.0, 26.0, 24.5, 25.5, 25.2]];
        for c in 0..3 {
            col.data_sets[c].title = names[c].to_owned();
            for r in 0..5 {
                col.data_sets[c].cells[r][0] = Cell::number(vals[c][r]);
            }
        }
        let ds_id = SheetId::new("d-badge");
        doc.add_data_sheet(DataSheet::new(ds_id.clone(), "Badge", TableArchetype::Column(col)).expect("ds")).expect("add ds");

        let rs_id = SheetId::new("r-badge");
        let mut rs =
            ResultSheet::new(AnalysisSpec::new(rs_id.clone(), ds_id.clone(), AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).expect("spec"))
                .expect("rs");
        rs.status = ResultStatus::UpToDate;
        for (a, b, sig) in [(0, 1, true), (1, 2, false), (0, 2, false)] {
            rs.pairwise_comparisons.push(PairwiseComparisonRecord {
                group_a: a,
                group_b: b,
                label_a: names[a].to_owned(),
                label_b: names[b].to_owned(),
                raw_p_or_q: if sig { 0.002 } else { 0.4 },
                significant: sig,
                is_fdr_q: false,
                estimate_diff: Some(8.0),
                ci_lower: None,
                ci_upper: None,
                ci_coverage: None,
                standard_error: None,
            });
        }
        doc.add_result_sheet(rs).expect("add rs");

        let ds = doc.data_sheet(&ds_id).expect("ds");
        let mut graph = GraphSheet::new_uninitialized_for_data("g-badge", ds).expect("graph");
        graph.spec.title = String::new();
        graph.spec.figure_style = FigureStyle::unified_v1();
        graph.spec.canvas_size_pt = SizePt::new(220.0, 180.0);
        graph.spec.series[0].y_error_bars = Some(ErrorBarSpec { metric: ErrorBarMetric::ConfidenceInterval95, ..ErrorBarSpec::default() });
        graph.spec.comparisons.push(PairwiseBracketSpec {
            result_sheet_id: rs_id,
            group_a: 0,
            group_b: 1,
            style: BracketStyle::Square,
            label_mode: BracketLabelMode::SummaryStars,
            hide_if_non_significant: true,
            stroke_width_pt: 0.0, // design-token-exempt: unit test fixture
            font_size_pt: 0.0,    // design-token-exempt: unit test fixture
            bracket_step_pt: None,
            cells: None,
        });

        let scene = crate::compile_graph(&graph, &doc).expect("compile");
        let topo = ExportTypography::bundled_only();

        let badge = scene
            .primitives
            .iter()
            .find_map(|p| match p {
                ScenePrimitive::Text(t) if t.rich.plain_text().starts_with("[Comparisons:") => Some(t),
                _ => None,
            })
            .expect("expected [Comparisons: ...] badge");
        let subtitle = scene
            .primitives
            .iter()
            .find_map(|p| match p {
                ScenePrimitive::Text(t) if t.rich.plain_text().starts_with("Error bars:") => Some(t),
                _ => None,
            })
            .expect("expected dispersion subtitle");

        let badge_m = measure_text_pt_with_typography(&badge.rich, badge.font_size_pt, topo, None);
        let sub_m = measure_text_pt_with_typography(&subtitle.rich, subtitle.font_size_pt, topo, None);
        let badge_left = badge.anchor_pt.x - badge_m.width_pt;
        let sub_right = subtitle.anchor_pt.x + 0.5 * sub_m.width_pt;
        let badge_bottom = badge.anchor_pt.y + badge.font_size_pt * 0.25;
        let sub_top = subtitle.anchor_pt.y - sub_m.ascent_pt;

        assert!(
            sub_right < badge_left || sub_top >= badge_bottom,
            "dispersion subtitle '{}' (x_right={sub_right:.2}, y_top={sub_top:.2}) must not overlap comparison badge '{}' (x_left={badge_left:.2}, y_bottom={badge_bottom:.2})",
            subtitle.rich.plain_text(),
            badge.rich.plain_text()
        );
    }
}
