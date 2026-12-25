//! Active error-bar dispersion metric and box-plot whisker labelling (`F4.5`).
//!
//! Ensures every `UnifiedV1` figure with active error bars or box-plot whiskers
//! states what those marks represent while keeping `LegacyV1` scenes untouched (`F2.11`).

use curvebook_doc::{
    ErrorBarMetric, FigureStyleProfile, GraphKind, GraphSpec, GraphicalDataObject, MultivariatePlotMode, ProjectDocument, SubcolumnMode,
    SummaryMeasure, TableArchetype, WhiskerMethod, XColumnMode,
};
use curvebook_math::SafeClamp;
use curvebook_palette::Rgba8;
use curvebook_text::{ExportTypography, RichText, measure_text_pt_with_typography, metrics::split_rich_text_lines, parse_markup};

use crate::figure_style::ResolvedFigureStyle;
use crate::scene::{ChartScene, PointPt, PositionedText, ScenePrimitive, TextAnchor};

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

fn nested_series_emits_distribution(graph: &GraphSpec, nested: &curvebook_doc::NestedTable, series_idx: usize) -> bool {
    nested.groups.iter().enumerate().any(|(g_idx, group)| {
        let owner_idx = graph.series.iter().position(|s| s.data_set_index == g_idx).unwrap_or(0);
        owner_idx == series_idx
            && crate::column_grouped::nested::nested_group_active_unit_count(group) >= crate::column_grouped::nested::NESTED_DISTRIBUTION_MIN_UNITS
    })
}

/// Collect deduplicated active error-bar and whisker labels for `graph` (`F4.5`).
#[must_use]
pub fn collect_graph_dispersion_labels(graph: &GraphSpec, doc: &ProjectDocument) -> (Vec<&'static str>, Vec<&'static str>) {
    let mut error_bars = Vec::new();
    let mut whiskers = Vec::new();

    match graph.kind {
        GraphKind::Xy | GraphKind::Column | GraphKind::Grouped | GraphKind::Survival => {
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
                        let emits_whiskers = match ds.map(|d| &d.archetype) {
                            Some(TableArchetype::Nested(nested)) => nested_series_emits_distribution(graph, nested, s_idx),
                            _ => true,
                        };
                        if emits_whiskers {
                            push_unique_str(&mut whiskers, whisker_method_label(*method));
                        }
                    }
                    GraphicalDataObject::KaplanMeierStep { show_greenwood_ci, error_display, .. } => {
                        if let Some(metric) = error_display {
                            push_unique_str(&mut error_bars, error_bar_metric_label(*metric, None));
                        } else if *show_greenwood_ci {
                            push_unique_str(&mut error_bars, "95% CI");
                        }
                    }
                    GraphicalDataObject::BarWithReplicates { .. }
                    | GraphicalDataObject::AlignedDotPlot { .. }
                    | GraphicalDataObject::ScatterAndLine { .. }
                    | GraphicalDataObject::FloatingBar { .. } => {
                        let can_draw_y_err = match ds.map(|d| &d.archetype) {
                            Some(TableArchetype::Xy(t)) => t.y_subcolumn_mode.subcolumn_count() > 1,
                            Some(TableArchetype::Grouped(t)) => t.subcolumn_mode.subcolumn_count() > 1,
                            Some(TableArchetype::Column(_) | TableArchetype::Nested(_)) | None => true,
                            _ => false,
                        };
                        if can_draw_y_err && let Some(eb) = series.y_error_bars {
                            push_unique_str(
                                &mut error_bars,
                                error_bar_metric_label_for_summary(
                                    eb.metric,
                                    subcol_mode,
                                    drawn_summary_measure(&series.gdo, ds.map(|d| &d.archetype), subcol_mode),
                                ),
                            );
                        }
                        let x_subcol_mode = ds.and_then(|d| match &d.archetype {
                            TableArchetype::Xy(t) => match t.x_mode {
                                XColumnMode::Numbers { subcolumn_mode, .. } => Some(subcolumn_mode),
                                _ => None,
                            },
                            _ => None,
                        });
                        let can_draw_x_err = matches!(
                            ds.map(|d| &d.archetype),
                            Some(TableArchetype::Xy(t)) if t.x_mode.subcolumn_count() > 1
                        );
                        if can_draw_x_err && let Some(eb) = series.x_error_bars {
                            push_unique_str(&mut error_bars, error_bar_metric_label(eb.metric, x_subcol_mode));
                        }
                    }
                    GraphicalDataObject::Violin { .. } | GraphicalDataObject::BeforeAfterLines { .. } | GraphicalDataObject::PartsOfWhole { .. } => {}
                }
            }
        }
        GraphKind::MultipleVariables => {
            if let Some(mv) = &graph.multivariate
                && let MultivariatePlotMode::CategoricalSummary { gdo, y_error_bars } = &mv.plot_mode
            {
                match gdo {
                    GraphicalDataObject::BoxAndWhisker { whiskers: method, .. } | GraphicalDataObject::Raincloud { whiskers: method, .. } => {
                        push_unique_str(&mut whiskers, whisker_method_label(*method));
                    }
                    GraphicalDataObject::BarWithReplicates { .. }
                    | GraphicalDataObject::AlignedDotPlot { .. }
                    | GraphicalDataObject::ScatterAndLine { .. }
                    | GraphicalDataObject::FloatingBar { .. } => {
                        if let Some(eb) = y_error_bars {
                            push_unique_str(&mut error_bars, error_bar_metric_label_for_summary(eb.metric, None, gdo_summary_measure(gdo)));
                        }
                    }
                    _ => {}
                }
            }
        }
        GraphKind::Histogram | GraphKind::Contingency | GraphKind::PartsOfWhole | GraphKind::Diagnostic(_) => {}
    }

    (error_bars, whiskers)
}

/// Build the concise dispersion/whisker subtitle string for `graph` (`F4.5`),
/// or `None` if no active error bars or box-plot whiskers are drawn.
#[must_use]
pub fn dispersion_caption_for_graph(graph: &GraphSpec, doc: &ProjectDocument) -> Option<String> {
    let (error_bars, whiskers) = collect_graph_dispersion_labels(graph, doc);
    match (error_bars.is_empty(), whiskers.is_empty()) {
        (true, true) => None,
        (false, true) => Some(format!("Error bars: {}", error_bars.join(", "))),
        (true, false) => Some(format!("Whiskers: {}", whiskers.join(", "))),
        (false, false) => Some(format!("Error bars: {}; whiskers: {}", error_bars.join(", "), whiskers.join(", "))),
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
    if matches!(graph.figure_style.profile, FigureStyleProfile::LegacyV1) {
        return None;
    }
    let (mut error_bars, whiskers) = collect_graph_dispersion_labels(graph, doc);
    if !error_bars.is_empty() && graph.kind != GraphKind::Survival && !scene_has_emitted_error_bars(scene) {
        error_bars.clear();
    }
    let caption = match (error_bars.is_empty(), whiskers.is_empty()) {
        (true, true) => return None,
        (false, true) => format!("Error bars: {}", error_bars.join(", ")),
        (true, false) => format!("Whiskers: {}", whiskers.join(", ")),
        (false, false) => format!("Error bars: {}; whiskers: {}", error_bars.join(", "), whiskers.join(", ")),
    };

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

    Some(DispersionSubtitleLayout { rich, font_size_pt, measured_w, baseline_y })
}

/// Lower Y coordinate (in scene points) occupied by the `UnifiedV1` F4.5 dispersion subtitle, or
/// `None` when `LegacyV1` or no dispersion subtitle will be emitted for `scene`.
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

/// Emit a compact dispersion/whisker subtitle on `UnifiedV1` figures (`F4.5`),
/// leaving `LegacyV1` figures bit-identical (`F2.11`).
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
}
