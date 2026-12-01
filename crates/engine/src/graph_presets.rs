//! Canonical graph-preset catalog and application logic shared by engine commands
//! (`graph.create`, `graph.initialize`, `graph.setKind`) and desktop graph-type choosers.
//!
//! Each [`GraphPreset`] owns the graph kind, supported source table archetypes,
//! grouped arrangement, histogram defaults, and series GDO/error-bar defaults in one
//! place so desktop pickers supply only labels and thumbnails.

use curvebook_doc::{
    ConnectingLineStyle, DiagnosticPlotKind, ErrorBarMetric, ErrorBarSpec, GraphKind, GraphSpec, GraphicalDataObject, GroupedArrangement,
    HistogramDisplayStyle, LineConnectionKind, PartsOfWholeLayout, ReplicateLineMode, ReplicateOverlayStyle, SummaryMeasure, SurvivalDisplayMetric,
    TableKind, WhiskerMethod,
};
use curvebook_palette::{LineDashStyle, MarkerFillMode, MarkerShape, MarkerStyle, Rgba8};

/// Histogram display defaults associated with a histogram [`GraphPreset`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HistogramPresetDefaults {
    /// Display style (`Bars`, `XyCurve`, or `StepOutline`).
    pub display_style: HistogramDisplayStyle,
    /// Whether the histogram displays cumulative frequencies.
    pub cumulative: bool,
}

/// Series graphical-data-object template owned by a [`GraphPreset`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GraphPresetGdoKind {
    /// Points-only scatter markers (`xy.scatter`, `mv.bubble`).
    ScatterPoints,
    /// Scatter markers connected by point-to-point lines (`xy.scatter_line`).
    ScatterConnectingLine,
    /// Summary bar with deterministic beeswarm replicate overlay (`col.bar_replicates`, `grouped.*`).
    BarWithReplicates,
    /// Paired before-after connecting lines (`col.before_after`).
    BeforeAfterLines,
    /// Tukey 1.5 IQR box-and-whisker (`col.box_whisker`).
    BoxAndWhisker,
    /// Kernel-density violin or raincloud half-violin (`col.violin`, `col.raincloud`).
    Violin {
        /// Render half-violin paired with individual replicate points.
        half_violin_with_points: bool,
    },
    /// Aligned dot plot with summary crossbar (`col.aligned_dot`).
    AlignedDotPlot,
    /// Histogram frequency bars (`hist.*`).
    HistogramBars,
    /// Kaplan-Meier survival step curve (`survival.km`).
    KaplanMeierStep,
    /// Parts-of-whole donut or pie (`parts.donut`, `parts.pie`).
    PartsOfWhole {
        /// Parts-of-whole geometry layout.
        layout: PartsOfWholeLayout,
        /// Display total count in the donut center.
        show_center_total: bool,
    },
    /// Default scatter-and-line template used for diagnostic plot kinds (`diag.*`).
    DiagnosticDefault,
}

/// Single engine-owned definition of a graph preset.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GraphPreset {
    /// Canonical preset identifier (e.g. `"xy.scatter"`, `"grouped.superimposed"`).
    pub id: &'static str,
    /// Accepted case-insensitive aliases for headless/legacy callers.
    pub aliases: &'static [&'static str],
    /// Base [`GraphKind`] (grouped presets may resolve to [`GraphKind::Contingency`]).
    pub graph_kind: GraphKind,
    /// Source table archetypes recommended/supported for this preset.
    pub compatible_tables: &'static [TableKind],
    /// Optional grouped bar arrangement override.
    pub grouped_arrangement: Option<GroupedArrangement>,
    /// Optional histogram display/cumulative defaults.
    pub histogram: Option<HistogramPresetDefaults>,
    /// Whether resetting series for this preset attaches default Y error bars.
    pub default_error_bars: bool,
    /// Series GDO template for this preset.
    pub gdo_kind: GraphPresetGdoKind,
}

impl GraphPreset {
    /// Resolve the effective [`GraphKind`], switching grouped presets to
    /// [`GraphKind::Contingency`] when explicitly requested or when applying
    /// `grouped.stacked` to a Contingency source table.
    #[must_use]
    pub fn resolve_kind(&self, requested_kind: Option<GraphKind>, source_table_kind: Option<TableKind>) -> GraphKind {
        if self.graph_kind == GraphKind::Grouped
            && (requested_kind == Some(GraphKind::Contingency) || (self.id == "grouped.stacked" && source_table_kind == Some(TableKind::Contingency)))
        {
            return GraphKind::Contingency;
        }
        self.graph_kind
    }

    /// Whether `option_id` matches this preset's canonical `id` or any alias (ASCII case-insensitive).
    #[must_use]
    pub fn matches_id(&self, option_id: &str) -> bool {
        self.id.eq_ignore_ascii_case(option_id) || self.aliases.iter().any(|alias| alias.eq_ignore_ascii_case(option_id))
    }
}

/// Optional series/survival customization parameters applied atomically alongside a preset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GraphPresetOptions {
    /// Summary statistic for bar and aligned-dot presets.
    pub summary_measure: SummaryMeasure,
    /// Dispersion metric attached when `default_error_bars` is true.
    pub error_bar_metric: ErrorBarMetric,
    /// Survival Y-axis metric for Kaplan-Meier presets.
    pub survival_metric: SurvivalDisplayMetric,
    /// Whether Kaplan-Meier curves render as staircases (`true`) or point-to-point (`false`).
    pub survival_staircase: bool,
    /// Optional uncertainty band/error display for Kaplan-Meier curves.
    pub survival_error_display: Option<ErrorBarMetric>,
}

impl Default for GraphPresetOptions {
    fn default() -> Self {
        Self {
            summary_measure: SummaryMeasure::Mean,
            error_bar_metric: ErrorBarMetric::Sd,
            survival_metric: SurvivalDisplayMetric::PercentSurvival,
            survival_staircase: true,
            survival_error_display: None,
        }
    }
}

/// Canonical registry of all engine-supported graph presets.
pub const GRAPH_PRESETS: &[GraphPreset] = &[
    GraphPreset {
        id: "xy.scatter",
        aliases: &[],
        graph_kind: GraphKind::Xy,
        compatible_tables: &[TableKind::Xy],
        grouped_arrangement: None,
        histogram: None,
        default_error_bars: true,
        gdo_kind: GraphPresetGdoKind::ScatterPoints,
    },
    GraphPreset {
        id: "xy.scatter_line",
        aliases: &["xy_points_connecting"],
        graph_kind: GraphKind::Xy,
        compatible_tables: &[TableKind::Xy],
        grouped_arrangement: None,
        histogram: None,
        default_error_bars: true,
        gdo_kind: GraphPresetGdoKind::ScatterConnectingLine,
    },
    GraphPreset {
        id: "col.bar_replicates",
        aliases: &["col.scatter_bar"],
        graph_kind: GraphKind::Column,
        compatible_tables: &[TableKind::Column, TableKind::Nested],
        grouped_arrangement: None,
        histogram: None,
        default_error_bars: true,
        gdo_kind: GraphPresetGdoKind::BarWithReplicates,
    },
    GraphPreset {
        id: "col.before_after",
        aliases: &[],
        graph_kind: GraphKind::Column,
        compatible_tables: &[TableKind::Column],
        grouped_arrangement: None,
        histogram: None,
        default_error_bars: false,
        gdo_kind: GraphPresetGdoKind::BeforeAfterLines,
    },
    GraphPreset {
        id: "col.box_whisker",
        aliases: &["col.box_tukey"],
        graph_kind: GraphKind::Column,
        compatible_tables: &[TableKind::Column, TableKind::Grouped],
        grouped_arrangement: None,
        histogram: None,
        default_error_bars: false,
        gdo_kind: GraphPresetGdoKind::BoxAndWhisker,
    },
    GraphPreset {
        id: "col.violin",
        aliases: &[],
        graph_kind: GraphKind::Column,
        compatible_tables: &[TableKind::Column, TableKind::Grouped],
        grouped_arrangement: None,
        histogram: None,
        default_error_bars: false,
        gdo_kind: GraphPresetGdoKind::Violin { half_violin_with_points: false },
    },
    GraphPreset {
        id: "col.raincloud",
        aliases: &[],
        graph_kind: GraphKind::Column,
        compatible_tables: &[TableKind::Column, TableKind::Grouped],
        grouped_arrangement: None,
        histogram: None,
        default_error_bars: false,
        gdo_kind: GraphPresetGdoKind::Violin { half_violin_with_points: true },
    },
    GraphPreset {
        id: "col.aligned_dot",
        aliases: &[],
        graph_kind: GraphKind::Column,
        compatible_tables: &[TableKind::Column, TableKind::Nested],
        grouped_arrangement: None,
        histogram: None,
        default_error_bars: false,
        gdo_kind: GraphPresetGdoKind::AlignedDotPlot,
    },
    GraphPreset {
        id: "hist.bars",
        aliases: &["histogram", "hist.histogram"],
        graph_kind: GraphKind::Histogram,
        compatible_tables: &[TableKind::Column, TableKind::Xy, TableKind::Grouped, TableKind::MultipleVariables],
        grouped_arrangement: None,
        histogram: Some(HistogramPresetDefaults { display_style: HistogramDisplayStyle::Bars, cumulative: false }),
        default_error_bars: false,
        gdo_kind: GraphPresetGdoKind::HistogramBars,
    },
    GraphPreset {
        id: "hist.curve",
        aliases: &["hist.xy_curve"],
        graph_kind: GraphKind::Histogram,
        compatible_tables: &[TableKind::Column, TableKind::Xy, TableKind::Grouped, TableKind::MultipleVariables],
        grouped_arrangement: None,
        histogram: Some(HistogramPresetDefaults { display_style: HistogramDisplayStyle::XyCurve, cumulative: false }),
        default_error_bars: false,
        gdo_kind: GraphPresetGdoKind::HistogramBars,
    },
    GraphPreset {
        id: "hist.step",
        aliases: &["hist.step_outline"],
        graph_kind: GraphKind::Histogram,
        compatible_tables: &[TableKind::Column, TableKind::Xy, TableKind::Grouped, TableKind::MultipleVariables],
        grouped_arrangement: None,
        histogram: Some(HistogramPresetDefaults { display_style: HistogramDisplayStyle::StepOutline, cumulative: false }),
        default_error_bars: false,
        gdo_kind: GraphPresetGdoKind::HistogramBars,
    },
    GraphPreset {
        id: "hist.cumulative",
        aliases: &[],
        graph_kind: GraphKind::Histogram,
        compatible_tables: &[TableKind::Column, TableKind::Xy, TableKind::Grouped, TableKind::MultipleVariables],
        grouped_arrangement: None,
        histogram: Some(HistogramPresetDefaults { display_style: HistogramDisplayStyle::XyCurve, cumulative: true }),
        default_error_bars: false,
        gdo_kind: GraphPresetGdoKind::HistogramBars,
    },
    GraphPreset {
        id: "grouped.interleaved",
        aliases: &[],
        graph_kind: GraphKind::Grouped,
        compatible_tables: &[TableKind::Grouped, TableKind::Contingency],
        grouped_arrangement: Some(GroupedArrangement::Interleaved),
        histogram: None,
        default_error_bars: true,
        gdo_kind: GraphPresetGdoKind::BarWithReplicates,
    },
    GraphPreset {
        id: "grouped.stacked",
        aliases: &[],
        graph_kind: GraphKind::Grouped,
        compatible_tables: &[TableKind::Grouped, TableKind::Contingency],
        grouped_arrangement: Some(GroupedArrangement::Stacked),
        histogram: None,
        default_error_bars: false,
        gdo_kind: GraphPresetGdoKind::BarWithReplicates,
    },
    GraphPreset {
        id: "grouped.superimposed",
        aliases: &[],
        graph_kind: GraphKind::Grouped,
        compatible_tables: &[TableKind::Grouped],
        grouped_arrangement: Some(GroupedArrangement::Superimposed),
        histogram: None,
        default_error_bars: true,
        gdo_kind: GraphPresetGdoKind::BarWithReplicates,
    },
    GraphPreset {
        id: "survival.km",
        aliases: &[],
        graph_kind: GraphKind::Survival,
        compatible_tables: &[TableKind::Survival],
        grouped_arrangement: None,
        histogram: None,
        default_error_bars: false,
        gdo_kind: GraphPresetGdoKind::KaplanMeierStep,
    },
    GraphPreset {
        id: "parts.donut",
        aliases: &[],
        graph_kind: GraphKind::PartsOfWhole,
        compatible_tables: &[TableKind::PartsOfWhole],
        grouped_arrangement: None,
        histogram: None,
        default_error_bars: false,
        gdo_kind: GraphPresetGdoKind::PartsOfWhole { layout: PartsOfWholeLayout::Donut, show_center_total: true },
    },
    GraphPreset {
        id: "parts.pie",
        aliases: &[],
        graph_kind: GraphKind::PartsOfWhole,
        compatible_tables: &[TableKind::PartsOfWhole],
        grouped_arrangement: None,
        histogram: None,
        default_error_bars: false,
        gdo_kind: GraphPresetGdoKind::PartsOfWhole { layout: PartsOfWholeLayout::Pie, show_center_total: false },
    },
    GraphPreset {
        id: "mv.bubble",
        aliases: &[],
        graph_kind: GraphKind::MultipleVariables,
        compatible_tables: &[TableKind::MultipleVariables],
        grouped_arrangement: None,
        histogram: None,
        default_error_bars: true,
        gdo_kind: GraphPresetGdoKind::ScatterPoints,
    },
    GraphPreset {
        id: "diag.heatmap",
        aliases: &["heatmap"],
        graph_kind: GraphKind::Diagnostic(DiagnosticPlotKind::Heatmap),
        compatible_tables: &[TableKind::Grouped, TableKind::MultipleVariables],
        grouped_arrangement: None,
        histogram: None,
        default_error_bars: false,
        gdo_kind: GraphPresetGdoKind::DiagnosticDefault,
    },
    GraphPreset {
        id: "diag.volcano",
        aliases: &["volcano"],
        graph_kind: GraphKind::Diagnostic(DiagnosticPlotKind::Volcano),
        compatible_tables: &[TableKind::Xy, TableKind::MultipleVariables],
        grouped_arrangement: None,
        histogram: None,
        default_error_bars: false,
        gdo_kind: GraphPresetGdoKind::DiagnosticDefault,
    },
    GraphPreset {
        id: "diag.bland_altman",
        aliases: &["bland_altman"],
        graph_kind: GraphKind::Diagnostic(DiagnosticPlotKind::BlandAltman),
        compatible_tables: &[TableKind::Column, TableKind::Xy],
        grouped_arrangement: None,
        histogram: None,
        default_error_bars: false,
        gdo_kind: GraphPresetGdoKind::DiagnosticDefault,
    },
    GraphPreset {
        id: "diag.roc",
        aliases: &["roc"],
        graph_kind: GraphKind::Diagnostic(DiagnosticPlotKind::RocCurve),
        compatible_tables: &[TableKind::Column, TableKind::Xy],
        grouped_arrangement: None,
        histogram: None,
        default_error_bars: false,
        gdo_kind: GraphPresetGdoKind::DiagnosticDefault,
    },
    GraphPreset {
        id: "diag.forest",
        aliases: &["forest"],
        graph_kind: GraphKind::Diagnostic(DiagnosticPlotKind::ForestPlot),
        compatible_tables: &[TableKind::Grouped, TableKind::MultipleVariables],
        grouped_arrangement: None,
        histogram: None,
        default_error_bars: false,
        gdo_kind: GraphPresetGdoKind::DiagnosticDefault,
    },
    GraphPreset {
        id: "diag.residual",
        aliases: &["diag.residuals", "diag.residual_plot"],
        graph_kind: GraphKind::Diagnostic(DiagnosticPlotKind::ResidualPlot),
        compatible_tables: &[TableKind::Xy, TableKind::Column, TableKind::Grouped, TableKind::MultipleVariables],
        grouped_arrangement: None,
        histogram: None,
        default_error_bars: false,
        gdo_kind: GraphPresetGdoKind::DiagnosticDefault,
    },
    GraphPreset {
        id: "diag.normal_qq",
        aliases: &["diag.qq", "diag.qq_plot"],
        graph_kind: GraphKind::Diagnostic(DiagnosticPlotKind::NormalQqPlot),
        compatible_tables: &[TableKind::Xy, TableKind::Column, TableKind::Grouped, TableKind::MultipleVariables],
        grouped_arrangement: None,
        histogram: None,
        default_error_bars: false,
        gdo_kind: GraphPresetGdoKind::DiagnosticDefault,
    },
    GraphPreset {
        id: "diag.lognormal_qq",
        aliases: &["lognormal_qq"],
        graph_kind: GraphKind::Diagnostic(DiagnosticPlotKind::LognormalQqPlot),
        compatible_tables: &[TableKind::Xy, TableKind::Column, TableKind::Grouped, TableKind::MultipleVariables],
        grouped_arrangement: None,
        histogram: None,
        default_error_bars: false,
        gdo_kind: GraphPresetGdoKind::DiagnosticDefault,
    },
    GraphPreset {
        id: "diag.dendrogram",
        aliases: &["dendrogram"],
        graph_kind: GraphKind::Diagnostic(DiagnosticPlotKind::Dendrogram),
        compatible_tables: &[TableKind::MultipleVariables, TableKind::Grouped],
        grouped_arrangement: None,
        histogram: None,
        default_error_bars: false,
        gdo_kind: GraphPresetGdoKind::DiagnosticDefault,
    },
    GraphPreset {
        id: "diag.pca_biplot",
        aliases: &["pca_biplot", "biplot"],
        graph_kind: GraphKind::Diagnostic(DiagnosticPlotKind::PcaBiplot),
        compatible_tables: &[TableKind::MultipleVariables],
        grouped_arrangement: None,
        histogram: None,
        default_error_bars: false,
        gdo_kind: GraphPresetGdoKind::DiagnosticDefault,
    },
    GraphPreset {
        id: "diag.estimation_plot",
        aliases: &["estimation_plot", "estimation", "gardner_altman"],
        graph_kind: GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot),
        compatible_tables: &[TableKind::Column, TableKind::MultipleVariables],
        grouped_arrangement: None,
        histogram: None,
        default_error_bars: false,
        gdo_kind: GraphPresetGdoKind::DiagnosticDefault,
    },
    GraphPreset {
        id: "diag.homoscedasticity",
        aliases: &["homoscedasticity"],
        graph_kind: GraphKind::Diagnostic(DiagnosticPlotKind::HomoscedasticityPlot),
        compatible_tables: &[TableKind::Xy, TableKind::Column, TableKind::Grouped, TableKind::MultipleVariables],
        grouped_arrangement: None,
        histogram: None,
        default_error_bars: false,
        gdo_kind: GraphPresetGdoKind::DiagnosticDefault,
    },
    GraphPreset {
        id: "diag.actual_vs_predicted",
        aliases: &["actual_vs_predicted"],
        graph_kind: GraphKind::Diagnostic(DiagnosticPlotKind::ActualVsPredictedPlot),
        compatible_tables: &[TableKind::Xy, TableKind::Column, TableKind::Grouped, TableKind::MultipleVariables],
        grouped_arrangement: None,
        histogram: None,
        default_error_bars: false,
        gdo_kind: GraphPresetGdoKind::DiagnosticDefault,
    },
    GraphPreset {
        id: "diag.residual_vs_row",
        aliases: &["residual_vs_row"],
        graph_kind: GraphKind::Diagnostic(DiagnosticPlotKind::ResidualVsRowPlot),
        compatible_tables: &[TableKind::Xy, TableKind::Column, TableKind::Grouped, TableKind::MultipleVariables],
        grouped_arrangement: None,
        histogram: None,
        default_error_bars: false,
        gdo_kind: GraphPresetGdoKind::DiagnosticDefault,
    },
    GraphPreset {
        id: "diag.gap_statistic",
        aliases: &["gap_statistic"],
        graph_kind: GraphKind::Diagnostic(DiagnosticPlotKind::GapStatisticPlot),
        compatible_tables: &[TableKind::MultipleVariables, TableKind::Grouped],
        grouped_arrangement: None,
        histogram: None,
        default_error_bars: false,
        gdo_kind: GraphPresetGdoKind::DiagnosticDefault,
    },
    GraphPreset {
        id: "diag.param_corr_heatmap",
        aliases: &["param_corr_heatmap"],
        graph_kind: GraphKind::Diagnostic(DiagnosticPlotKind::ParameterCorrelationHeatmap),
        compatible_tables: &[TableKind::MultipleVariables, TableKind::Grouped, TableKind::Xy],
        grouped_arrangement: None,
        histogram: None,
        default_error_bars: false,
        gdo_kind: GraphPresetGdoKind::DiagnosticDefault,
    },
];

/// Compile-time lookup of a canonical [`GraphPreset`] by exact `id`.
#[must_use]
pub const fn preset_by_id(id: &str) -> Option<&'static GraphPreset> {
    const fn bytes_eq(a: &[u8], b: &[u8]) -> bool {
        if a.len() != b.len() {
            return false;
        }
        let mut a = a;
        let mut b = b;
        while let ([x, a_rest @ ..], [y, b_rest @ ..]) = (a, b) {
            if *x != *y {
                return false;
            }
            a = a_rest;
            b = b_rest;
        }
        true
    }
    let mut slice = GRAPH_PRESETS;
    while let [head, rest @ ..] = slice {
        if bytes_eq(head.id.as_bytes(), id.as_bytes()) {
            return Some(head);
        }
        slice = rest;
    }
    None
}

/// Look up a [`GraphPreset`] by canonical `id` or alias (ASCII case-insensitive).
#[must_use]
pub fn find_graph_preset(option_id: &str) -> Option<&'static GraphPreset> {
    let trimmed = option_id.trim();
    if trimmed.is_empty() {
        return None;
    }
    GRAPH_PRESETS.iter().find(|preset| preset.matches_id(trimmed))
}

fn default_marker(color: Rgba8) -> MarkerStyle {
    MarkerStyle {
        shape: MarkerShape::Circle,
        fill_mode: MarkerFillMode::Filled,
        size_pt: 5.0,
        fill_color: color,
        stroke_color: color,
        stroke_width_pt: 1.0,
    }
}

/// Build the default [`GraphicalDataObject`] for a preset GDO template and series color.
#[must_use]
pub fn build_preset_gdo(gdo_kind: GraphPresetGdoKind, color: Rgba8, options: GraphPresetOptions) -> GraphicalDataObject {
    let marker = default_marker(color);
    match gdo_kind {
        GraphPresetGdoKind::ScatterPoints => GraphicalDataObject::ScatterAndLine {
            marker: Some(marker),
            line: None,
            area_fill: None,
            replicate_lines: ReplicateLineMode::SummaryCenter,
        },
        GraphPresetGdoKind::ScatterConnectingLine | GraphPresetGdoKind::DiagnosticDefault => GraphicalDataObject::ScatterAndLine {
            marker: Some(marker),
            line: Some(ConnectingLineStyle { kind: LineConnectionKind::PointToPoint, dash_style: LineDashStyle::Solid, stroke_width_pt: 1.5, color }),
            area_fill: None,
            replicate_lines: ReplicateLineMode::SummaryCenter,
        },
        GraphPresetGdoKind::BarWithReplicates => GraphicalDataObject::BarWithReplicates {
            summary: options.summary_measure,
            fill_color: color.with_alpha(210),
            border_color: color,
            border_width_pt: 1.0,
            replicate_overlay: Some(ReplicateOverlayStyle::DeterministicBeeswarm),
        },
        GraphPresetGdoKind::BeforeAfterLines => {
            GraphicalDataObject::BeforeAfterLines { marker: Some(marker), line_color: color, stroke_width_pt: 1.2 }
        }
        GraphPresetGdoKind::BoxAndWhisker => GraphicalDataObject::BoxAndWhisker {
            whiskers: WhiskerMethod::Tukey1_5Iqr,
            fill_color: color.with_alpha(190),
            stroke_color: color,
            show_outliers: true,
            show_all_points: false,
        },
        GraphPresetGdoKind::Violin { half_violin_with_points } => GraphicalDataObject::Violin {
            fill_color: color.with_alpha(190),
            stroke_color: color,
            clip_to_observed_range: true,
            show_median_and_quartiles: true,
            half_violin_with_points,
        },
        GraphPresetGdoKind::AlignedDotPlot => GraphicalDataObject::AlignedDotPlot { summary: options.summary_measure, marker, show_crossbar: true },
        GraphPresetGdoKind::HistogramBars => GraphicalDataObject::BarWithReplicates {
            summary: options.summary_measure,
            fill_color: color.with_alpha(190),
            border_color: color,
            border_width_pt: 0.9,
            replicate_overlay: None,
        },
        GraphPresetGdoKind::KaplanMeierStep => GraphicalDataObject::KaplanMeierStep {
            line_color: color,
            stroke_width_pt: 1.5,
            show_censored_ticks: true,
            show_greenwood_ci: options.survival_error_display.is_some(),
            ci_dashed: true,
            display_metric: options.survival_metric,
            staircase: options.survival_staircase,
            error_display: options.survival_error_display,
        },
        GraphPresetGdoKind::PartsOfWhole { layout, show_center_total } => GraphicalDataObject::PartsOfWhole { layout, show_center_total },
    }
}

/// Build the default [`GraphicalDataObject`] for a bare [`GraphKind`] (when no `option_id` is supplied).
#[must_use]
pub fn default_gdo_for_kind(kind: GraphKind, color: Rgba8, options: GraphPresetOptions) -> GraphicalDataObject {
    match kind {
        GraphKind::Xy | GraphKind::MultipleVariables | GraphKind::Diagnostic(_) => {
            build_preset_gdo(GraphPresetGdoKind::ScatterConnectingLine, color, options)
        }
        GraphKind::Column | GraphKind::Grouped | GraphKind::Contingency | GraphKind::Histogram => GraphicalDataObject::BarWithReplicates {
            summary: options.summary_measure,
            fill_color: color,
            border_color: Rgba8::BLACK,
            border_width_pt: 0.75,
            replicate_overlay: None,
        },
        GraphKind::Survival => build_preset_gdo(GraphPresetGdoKind::KaplanMeierStep, color, options),
        GraphKind::PartsOfWhole => {
            build_preset_gdo(GraphPresetGdoKind::PartsOfWhole { layout: PartsOfWholeLayout::Donut, show_center_total: true }, color, options)
        }
    }
}

/// Apply a resolved [`GraphPreset`] onto `spec`, updating `kind`, `grouped_arrangement`,
/// `histogram`, and (when `reset_series` is true) every series' GDO and default error bars.
///
/// Returns the resolved [`GraphKind`].
pub fn apply_graph_preset(
    spec: &mut GraphSpec,
    preset: &GraphPreset,
    requested_kind: Option<GraphKind>,
    source_table_kind: Option<TableKind>,
    options: GraphPresetOptions,
    reset_series: bool,
) -> GraphKind {
    let kind = preset.resolve_kind(requested_kind, source_table_kind);
    spec.kind = kind;
    if let Some(arr) = preset.grouped_arrangement {
        spec.grouped_arrangement = arr;
    }
    if let Some(hist) = preset.histogram {
        spec.histogram.display_style = hist.display_style;
        spec.histogram.cumulative = hist.cumulative;
    }
    if reset_series {
        for (idx, series) in spec.series.iter_mut().enumerate() {
            let color = spec.palette.color_at(idx);
            series.gdo = build_preset_gdo(preset.gdo_kind, color, options);
            series.y_error_bars = preset.default_error_bars.then_some(ErrorBarSpec { metric: options.error_bar_metric, ..ErrorBarSpec::default() });
        }
    }
    kind
}

/// Apply a bare [`GraphKind`] (without a preset `option_id`) onto `spec`.
pub fn apply_graph_kind_defaults(spec: &mut GraphSpec, kind: GraphKind, options: GraphPresetOptions, reset_series: bool) {
    spec.kind = kind;
    if reset_series {
        for (idx, series) in spec.series.iter_mut().enumerate() {
            let color = spec.palette.color_at(idx);
            series.gdo = default_gdo_for_kind(kind, color, options);
        }
    }
}
