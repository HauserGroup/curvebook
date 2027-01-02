//! Declarative graph preset catalog shared across `graph.create`, `graph.initialize`,
//! `graph.setKind`, and desktop `Change Graph Type` live preview and picker metadata (`R16.20`).
//!
//! Each [`GraphPreset`] defines one canonical source of truth for a preset's identifier,
//! legacy aliases, default [`GraphKind`], compatible [`TableKind`]s, optional
//! [`GroupedArrangement`], optional [`HistogramPresetDefaults`], series [`GraphicalDataObject`]
//! template, and Y error-bar support.

use curvebook_doc::{
    ConnectingLineStyle, DiagnosticPlotKind, ErrorBarMetric, ErrorBarSpec, GraphKind, GraphSpec, GraphicalDataObject, GroupedArrangement,
    HistogramDisplayStyle, LineConnectionKind, PartsOfWholeLayout, ReplicateLineMode, ReplicateOverlayStyle, SmallNErrorBars, SummaryMeasure,
    SurvivalDisplayMetric, TableKind, WhiskerMethod, default_marker_shape,
};
use curvebook_palette::{LineDashStyle, MarkerStyle, Rgba8};
use serde_json::{Map, Value, json};

use super::helpers::bad_input_ptr;
use crate::EngineError;

/// Default per-series [`GraphicalDataObject`] template owned by a [`GraphPreset`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GraphPresetGdo {
    /// Marker-only XY / bubble / diagnostic scatter points.
    ScatterPoints,
    /// XY markers joined by a solid point-to-point connecting line.
    ScatterLine,
    /// Summary bar with deterministic beeswarm replicate overlay.
    BarWithReplicates,
    /// Contiguous histogram bar style without replicate dots.
    HistogramBar,
    /// Matched-subject before-after connecting lines.
    BeforeAfterLines,
    /// Tukey 1.5*IQR box-and-whisker distribution plot.
    BoxAndWhisker { show_all_points: bool },
    /// Clipped kernel-density violin (full or half-violin with points).
    Violin { half_with_points: bool },
    /// Raincloud plot composing half-violin, compact quartile box/median, and raw points (`F4.1`).
    Raincloud,
    /// Aligned/beeswarm dot plot with summary crossbar.
    AlignedDotPlot,
    /// Kaplan-Meier survival step curve.
    KaplanMeierStep,
    /// Parts-of-whole donut or pie layout.
    PartsOfWhole { layout: PartsOfWholeLayout, show_center_total: bool },
}

/// Default Y error-bar behavior when applying a [`GraphPreset`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GraphPresetErrorBars {
    /// Attach Y error bars (default [`ErrorBarMetric::ConfidenceInterval95`], overridable or explicitly `"none"`).
    Supported,
    /// Clear Y error bars (stacked bars, distributions, histograms, survival, parts, diagnostics).
    None,
}

/// Default histogram display configuration owned by histogram [`GraphPreset`] entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HistogramPresetDefaults {
    pub display_style: HistogramDisplayStyle,
    pub cumulative: bool,
}

/// Single engine-owned declarative definition of a graph preset (`R16.20`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GraphPreset {
    /// Canonical catalog identifier (e.g. `"xy.scatter"`, `"grouped.stacked"`, `"hist.cumulative"`).
    pub id: &'static str,
    /// Case-insensitive backward-compatible aliases that resolve to this preset.
    pub aliases: &'static [&'static str],
    /// Default [`GraphKind`] when no contingency promotion applies.
    pub graph_kind: GraphKind,
    /// Source table archetypes compatible with this preset.
    pub compatible_tables: &'static [TableKind],
    /// Whether this preset resolves to [`GraphKind::Contingency`] when contingency is requested
    /// (or when `"grouped.stacked"` is applied to a [`TableKind::Contingency`] table).
    pub promotes_contingency: bool,
    /// Optional [`GroupedArrangement`] applied by this preset.
    pub grouped_arrangement: Option<GroupedArrangement>,
    /// Optional histogram display/cumulative defaults applied by this preset.
    pub histogram: Option<HistogramPresetDefaults>,
    /// Default per-series [`GraphicalDataObject`] template.
    pub gdo: GraphPresetGdo,
    /// Whether series Y error bars are supported or cleared by default.
    pub error_bars: GraphPresetErrorBars,
    /// Whether `summary_measure` (`Mean` / `Median` / `GeometricMean`) applies to this preset's GDO.
    pub supports_summary_measure: bool,
    /// Whether Kaplan-Meier survival display options apply to this preset.
    pub supports_survival_options: bool,
}

/// Optional per-application preset overrides validated and applied atomically by `graph.setKind`
/// and reused verbatim by desktop live preview (`R16.20`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GraphPresetOptions {
    /// Explicit grouped/contingency arrangement override (`Grouped` / `Contingency` only).
    pub grouped_arrangement: Option<GroupedArrangement>,
    /// Explicit histogram bin display style override (`Histogram` only).
    pub histogram_display_style: Option<HistogramDisplayStyle>,
    /// Explicit histogram cumulative curve flag (`Histogram` only).
    pub histogram_cumulative: Option<bool>,
    /// Explicit summary center measure override (bar / aligned-dot presets only).
    pub summary_measure: Option<SummaryMeasure>,
    /// Explicit Y error-bar override:
    /// - `None`: use preset default (`Some(ConfidenceInterval95)` when supported, `None` otherwise)
    /// - `Some(None)`: explicitly clear error bars (`"none"`)
    /// - `Some(Some(metric))`: attach error bars with `metric` (rejected when unsupported)
    pub error_bar_metric: Option<Option<ErrorBarMetric>>,
    /// Explicit Kaplan-Meier Y display metric (`Survival` only).
    pub survival_metric: Option<SurvivalDisplayMetric>,
    /// Explicit Kaplan-Meier staircase vs point-to-point flag (`Survival` only).
    pub survival_staircase: Option<bool>,
    /// Explicit Kaplan-Meier Greenwood CI / SEM display (`Survival` only).
    pub survival_error_display: Option<Option<ErrorBarMetric>>,
}

impl GraphPresetOptions {
    /// Append all explicitly-set preset options into a `graph.setKind` JSON parameter object.
    pub fn write_set_kind_params(&self, params: &mut Map<String, Value>) {
        if let Some(arr) = self.grouped_arrangement {
            params.insert(String::from("grouped_arrangement"), json!(arr));
        }
        if let Some(style) = self.histogram_display_style {
            params.insert(String::from("histogram_display_style"), json!(style));
        }
        if let Some(cum) = self.histogram_cumulative {
            params.insert(String::from("histogram_cumulative"), json!(cum));
        }
        if let Some(sum) = self.summary_measure {
            params.insert(String::from("summary_measure"), json!(sum));
        }
        if let Some(eb_opt) = self.error_bar_metric {
            let val = match eb_opt {
                Some(metric) => json!(metric),
                None => Value::String(String::from("none")),
            };
            params.insert(String::from("error_bar_metric"), val);
        }
        if let Some(metric) = self.survival_metric {
            params.insert(String::from("survival_metric"), json!(metric));
        }
        if let Some(staircase) = self.survival_staircase {
            params.insert(String::from("survival_staircase"), json!(staircase));
        }
        if let Some(err_opt) = self.survival_error_display {
            let val = match err_opt {
                Some(metric) => json!(metric),
                None => Value::String(String::from("none")),
            };
            params.insert(String::from("survival_error_display"), val);
        }
    }

    /// Return the JSON pointer of the first explicit series-level override, if any.
    #[must_use]
    pub const fn first_series_override_pointer(&self) -> Option<&'static str> {
        if self.summary_measure.is_some() {
            Some("/summary_measure")
        } else if self.error_bar_metric.is_some() {
            Some("/error_bar_metric")
        } else if self.survival_metric.is_some() {
            Some("/survival_metric")
        } else if self.survival_staircase.is_some() {
            Some("/survival_staircase")
        } else if self.survival_error_display.is_some() {
            Some("/survival_error_display")
        } else {
            None
        }
    }
}

/// Named compile-time [`GraphPreset`] constants backing both [`GRAPH_PRESETS`] and desktop UI cards.
pub mod presets {
    use curvebook_doc::{DiagnosticPlotKind, GraphKind, GroupedArrangement, HistogramDisplayStyle, PartsOfWholeLayout, TableKind};

    use super::{GraphPreset, GraphPresetErrorBars, GraphPresetGdo, HistogramPresetDefaults};

    const ALL_CONTINUOUS_TABLES: &[TableKind] = &[TableKind::Column, TableKind::Xy, TableKind::Grouped, TableKind::MultipleVariables];
    const DIAG_QUAD_TABLES: &[TableKind] = &[TableKind::Xy, TableKind::Column, TableKind::Grouped, TableKind::MultipleVariables];

    pub const XY_SCATTER: GraphPreset = GraphPreset {
        id: "xy.scatter",
        aliases: &[],
        graph_kind: GraphKind::Xy,
        compatible_tables: &[TableKind::Xy],
        promotes_contingency: false,
        grouped_arrangement: None,
        histogram: None,
        gdo: GraphPresetGdo::ScatterPoints,
        error_bars: GraphPresetErrorBars::Supported,
        supports_summary_measure: false,
        supports_survival_options: false,
    };

    pub const XY_SCATTER_LINE: GraphPreset = GraphPreset {
        id: "xy.scatter_line",
        aliases: &["xy_points_connecting"],
        graph_kind: GraphKind::Xy,
        compatible_tables: &[TableKind::Xy],
        promotes_contingency: false,
        grouped_arrangement: None,
        histogram: None,
        gdo: GraphPresetGdo::ScatterLine,
        error_bars: GraphPresetErrorBars::Supported,
        supports_summary_measure: false,
        supports_survival_options: false,
    };

    pub const COL_BAR_REPLICATES: GraphPreset = GraphPreset {
        id: "col.bar_replicates",
        aliases: &["col.scatter_bar"],
        graph_kind: GraphKind::Column,
        compatible_tables: &[TableKind::Column, TableKind::Nested],
        promotes_contingency: false,
        grouped_arrangement: None,
        histogram: None,
        gdo: GraphPresetGdo::BarWithReplicates,
        error_bars: GraphPresetErrorBars::Supported,
        supports_summary_measure: true,
        supports_survival_options: false,
    };

    pub const COL_BEFORE_AFTER: GraphPreset = GraphPreset {
        id: "col.before_after",
        aliases: &[],
        graph_kind: GraphKind::Column,
        compatible_tables: &[TableKind::Column],
        promotes_contingency: false,
        grouped_arrangement: None,
        histogram: None,
        gdo: GraphPresetGdo::BeforeAfterLines,
        error_bars: GraphPresetErrorBars::None,
        supports_summary_measure: false,
        supports_survival_options: false,
    };

    pub const COL_BOX_WHISKER: GraphPreset = GraphPreset {
        id: "col.box_whisker",
        aliases: &["col.box_tukey"],
        graph_kind: GraphKind::Column,
        compatible_tables: &[TableKind::Column, TableKind::Grouped],
        promotes_contingency: false,
        grouped_arrangement: None,
        histogram: None,
        gdo: GraphPresetGdo::BoxAndWhisker { show_all_points: true },
        error_bars: GraphPresetErrorBars::None,
        supports_summary_measure: false,
        supports_survival_options: false,
    };

    pub const COL_VIOLIN: GraphPreset = GraphPreset {
        id: "col.violin",
        aliases: &[],
        graph_kind: GraphKind::Column,
        compatible_tables: &[TableKind::Column, TableKind::Grouped],
        promotes_contingency: false,
        grouped_arrangement: None,
        histogram: None,
        gdo: GraphPresetGdo::Violin { half_with_points: false },
        error_bars: GraphPresetErrorBars::None,
        supports_summary_measure: false,
        supports_survival_options: false,
    };

    pub const COL_RAINCLOUD: GraphPreset = GraphPreset {
        id: "col.raincloud",
        aliases: &[],
        graph_kind: GraphKind::Column,
        compatible_tables: &[TableKind::Column, TableKind::Grouped],
        promotes_contingency: false,
        grouped_arrangement: None,
        histogram: None,
        gdo: GraphPresetGdo::Raincloud,
        error_bars: GraphPresetErrorBars::None,
        supports_summary_measure: false,
        supports_survival_options: false,
    };

    pub const COL_ALIGNED_DOT: GraphPreset = GraphPreset {
        id: "col.aligned_dot",
        aliases: &[],
        graph_kind: GraphKind::Column,
        compatible_tables: &[TableKind::Column, TableKind::Nested],
        promotes_contingency: false,
        grouped_arrangement: None,
        histogram: None,
        gdo: GraphPresetGdo::AlignedDotPlot,
        error_bars: GraphPresetErrorBars::Supported,
        supports_summary_measure: true,
        supports_survival_options: false,
    };

    pub const HIST_BARS: GraphPreset = GraphPreset {
        id: "hist.bars",
        aliases: &["histogram", "hist.histogram"],
        graph_kind: GraphKind::Histogram,
        compatible_tables: ALL_CONTINUOUS_TABLES,
        promotes_contingency: false,
        grouped_arrangement: None,
        histogram: Some(HistogramPresetDefaults { display_style: HistogramDisplayStyle::Bars, cumulative: false }),
        gdo: GraphPresetGdo::HistogramBar,
        error_bars: GraphPresetErrorBars::None,
        supports_summary_measure: false,
        supports_survival_options: false,
    };

    pub const HIST_CURVE: GraphPreset = GraphPreset {
        id: "hist.curve",
        aliases: &["hist.xy_curve"],
        graph_kind: GraphKind::Histogram,
        compatible_tables: ALL_CONTINUOUS_TABLES,
        promotes_contingency: false,
        grouped_arrangement: None,
        histogram: Some(HistogramPresetDefaults { display_style: HistogramDisplayStyle::XyCurve, cumulative: false }),
        gdo: GraphPresetGdo::HistogramBar,
        error_bars: GraphPresetErrorBars::None,
        supports_summary_measure: false,
        supports_survival_options: false,
    };

    pub const HIST_STEP: GraphPreset = GraphPreset {
        id: "hist.step",
        aliases: &["hist.step_outline"],
        graph_kind: GraphKind::Histogram,
        compatible_tables: ALL_CONTINUOUS_TABLES,
        promotes_contingency: false,
        grouped_arrangement: None,
        histogram: Some(HistogramPresetDefaults { display_style: HistogramDisplayStyle::StepOutline, cumulative: false }),
        gdo: GraphPresetGdo::HistogramBar,
        error_bars: GraphPresetErrorBars::None,
        supports_summary_measure: false,
        supports_survival_options: false,
    };

    pub const HIST_CUMULATIVE: GraphPreset = GraphPreset {
        id: "hist.cumulative",
        aliases: &[],
        graph_kind: GraphKind::Histogram,
        compatible_tables: ALL_CONTINUOUS_TABLES,
        promotes_contingency: false,
        grouped_arrangement: None,
        histogram: Some(HistogramPresetDefaults { display_style: HistogramDisplayStyle::XyCurve, cumulative: true }),
        gdo: GraphPresetGdo::HistogramBar,
        error_bars: GraphPresetErrorBars::None,
        supports_summary_measure: false,
        supports_survival_options: false,
    };

    pub const GROUPED_ALIGNED_DOT: GraphPreset = GraphPreset {
        id: "grouped.aligned_dot",
        aliases: &[],
        graph_kind: GraphKind::Grouped,
        compatible_tables: &[TableKind::Grouped],
        promotes_contingency: false,
        grouped_arrangement: Some(GroupedArrangement::Interleaved),
        histogram: None,
        gdo: GraphPresetGdo::AlignedDotPlot,
        error_bars: GraphPresetErrorBars::Supported,
        supports_summary_measure: true,
        supports_survival_options: false,
    };

    pub const GROUPED_INTERLEAVED: GraphPreset = GraphPreset {
        id: "grouped.interleaved",
        aliases: &[],
        graph_kind: GraphKind::Grouped,
        compatible_tables: &[TableKind::Grouped, TableKind::Contingency],
        promotes_contingency: true,
        grouped_arrangement: Some(GroupedArrangement::Interleaved),
        histogram: None,
        gdo: GraphPresetGdo::BarWithReplicates,
        error_bars: GraphPresetErrorBars::Supported,
        supports_summary_measure: true,
        supports_survival_options: false,
    };

    pub const GROUPED_STACKED: GraphPreset = GraphPreset {
        id: "grouped.stacked",
        aliases: &[],
        graph_kind: GraphKind::Grouped,
        compatible_tables: &[TableKind::Grouped, TableKind::Contingency],
        promotes_contingency: true,
        grouped_arrangement: Some(GroupedArrangement::Stacked),
        histogram: None,
        gdo: GraphPresetGdo::BarWithReplicates,
        error_bars: GraphPresetErrorBars::None,
        supports_summary_measure: true,
        supports_survival_options: false,
    };

    pub const GROUPED_SUPERIMPOSED: GraphPreset = GraphPreset {
        id: "grouped.superimposed",
        aliases: &[],
        graph_kind: GraphKind::Grouped,
        compatible_tables: &[TableKind::Grouped],
        promotes_contingency: true,
        grouped_arrangement: Some(GroupedArrangement::Superimposed),
        histogram: None,
        gdo: GraphPresetGdo::BarWithReplicates,
        error_bars: GraphPresetErrorBars::Supported,
        supports_summary_measure: true,
        supports_survival_options: false,
    };

    pub const SURVIVAL_KM: GraphPreset = GraphPreset {
        id: "survival.km",
        aliases: &[],
        graph_kind: GraphKind::Survival,
        compatible_tables: &[TableKind::Survival],
        promotes_contingency: false,
        grouped_arrangement: None,
        histogram: None,
        gdo: GraphPresetGdo::KaplanMeierStep,
        error_bars: GraphPresetErrorBars::None,
        supports_summary_measure: false,
        supports_survival_options: true,
    };

    pub const PARTS_DONUT: GraphPreset = GraphPreset {
        id: "parts.donut",
        aliases: &[],
        graph_kind: GraphKind::PartsOfWhole,
        compatible_tables: &[TableKind::PartsOfWhole],
        promotes_contingency: false,
        grouped_arrangement: None,
        histogram: None,
        gdo: GraphPresetGdo::PartsOfWhole { layout: PartsOfWholeLayout::Donut, show_center_total: true },
        error_bars: GraphPresetErrorBars::None,
        supports_summary_measure: false,
        supports_survival_options: false,
    };

    pub const PARTS_PIE: GraphPreset = GraphPreset {
        id: "parts.pie",
        aliases: &[],
        graph_kind: GraphKind::PartsOfWhole,
        compatible_tables: &[TableKind::PartsOfWhole],
        promotes_contingency: false,
        grouped_arrangement: None,
        histogram: None,
        gdo: GraphPresetGdo::PartsOfWhole { layout: PartsOfWholeLayout::Pie, show_center_total: false },
        error_bars: GraphPresetErrorBars::None,
        supports_summary_measure: false,
        supports_survival_options: false,
    };

    pub const PARTS_STACKED_BAR: GraphPreset = GraphPreset {
        id: "parts.stacked_bar",
        aliases: &["stacked_fraction_bar", "parts.stacked_fraction_bar"],
        graph_kind: GraphKind::PartsOfWhole,
        compatible_tables: &[TableKind::PartsOfWhole],
        promotes_contingency: false,
        grouped_arrangement: None,
        histogram: None,
        gdo: GraphPresetGdo::PartsOfWhole { layout: PartsOfWholeLayout::StackedFractionBar, show_center_total: false },
        error_bars: GraphPresetErrorBars::None,
        supports_summary_measure: false,
        supports_survival_options: false,
    };

    pub const MV_BUBBLE: GraphPreset = GraphPreset {
        id: "mv.bubble",
        aliases: &[],
        graph_kind: GraphKind::MultipleVariables,
        compatible_tables: &[TableKind::MultipleVariables],
        promotes_contingency: false,
        grouped_arrangement: None,
        histogram: None,
        gdo: GraphPresetGdo::ScatterPoints,
        error_bars: GraphPresetErrorBars::None,
        supports_summary_measure: false,
        supports_survival_options: false,
    };

    const fn diag_preset(
        id: &'static str,
        aliases: &'static [&'static str],
        diag: DiagnosticPlotKind,
        compatible_tables: &'static [TableKind],
    ) -> GraphPreset {
        GraphPreset {
            id,
            aliases,
            graph_kind: GraphKind::Diagnostic(diag),
            compatible_tables,
            promotes_contingency: false,
            grouped_arrangement: None,
            histogram: None,
            gdo: GraphPresetGdo::ScatterPoints,
            error_bars: GraphPresetErrorBars::None,
            supports_summary_measure: false,
            supports_survival_options: false,
        }
    }

    pub const DIAG_HEATMAP: GraphPreset =
        diag_preset("diag.heatmap", &["heatmap"], DiagnosticPlotKind::Heatmap, &[TableKind::Grouped, TableKind::MultipleVariables]);
    pub const DIAG_VOLCANO: GraphPreset =
        diag_preset("diag.volcano", &["volcano"], DiagnosticPlotKind::Volcano, &[TableKind::Xy, TableKind::MultipleVariables]);
    pub const DIAG_BLAND_ALTMAN: GraphPreset =
        diag_preset("diag.bland_altman", &["bland_altman"], DiagnosticPlotKind::BlandAltman, &[TableKind::Column, TableKind::Xy]);
    pub const DIAG_ROC: GraphPreset = diag_preset("diag.roc", &["roc"], DiagnosticPlotKind::RocCurve, &[TableKind::Column, TableKind::Xy]);
    pub const DIAG_FOREST: GraphPreset =
        diag_preset("diag.forest", &["forest"], DiagnosticPlotKind::ForestPlot, &[TableKind::Grouped, TableKind::MultipleVariables]);
    pub const DIAG_RESIDUAL: GraphPreset =
        diag_preset("diag.residual", &["diag.residuals", "diag.residual_plot"], DiagnosticPlotKind::ResidualPlot, DIAG_QUAD_TABLES);
    pub const DIAG_NORMAL_QQ: GraphPreset =
        diag_preset("diag.normal_qq", &["diag.qq", "diag.qq_plot"], DiagnosticPlotKind::NormalQqPlot, DIAG_QUAD_TABLES);
    pub const DIAG_LOGNORMAL_QQ: GraphPreset =
        diag_preset("diag.lognormal_qq", &["lognormal_qq"], DiagnosticPlotKind::LognormalQqPlot, DIAG_QUAD_TABLES);
    pub const DIAG_HOMOSCEDASTICITY: GraphPreset =
        diag_preset("diag.homoscedasticity", &["homoscedasticity"], DiagnosticPlotKind::HomoscedasticityPlot, DIAG_QUAD_TABLES);
    pub const DIAG_ACTUAL_VS_PREDICTED: GraphPreset =
        diag_preset("diag.actual_vs_predicted", &["actual_vs_predicted"], DiagnosticPlotKind::ActualVsPredictedPlot, DIAG_QUAD_TABLES);
    pub const DIAG_RESIDUAL_VS_ROW: GraphPreset =
        diag_preset("diag.residual_vs_row", &["residual_vs_row"], DiagnosticPlotKind::ResidualVsRowPlot, DIAG_QUAD_TABLES);
    pub const DIAG_GAP_STATISTIC: GraphPreset = diag_preset(
        "diag.gap_statistic",
        &["gap_statistic"],
        DiagnosticPlotKind::GapStatisticPlot,
        &[TableKind::MultipleVariables, TableKind::Grouped],
    );
    pub const DIAG_PARAM_CORR_HEATMAP: GraphPreset =
        diag_preset("diag.param_corr_heatmap", &["param_corr_heatmap"], DiagnosticPlotKind::ParameterCorrelationHeatmap, DIAG_QUAD_TABLES);
    pub const DIAG_DENDROGRAM: GraphPreset =
        diag_preset("diag.dendrogram", &["dendrogram"], DiagnosticPlotKind::Dendrogram, &[TableKind::MultipleVariables, TableKind::Grouped]);
    pub const DIAG_PCA_BIPLOT: GraphPreset =
        diag_preset("diag.pca_biplot", &["pca_biplot", "biplot"], DiagnosticPlotKind::PcaBiplot, &[TableKind::MultipleVariables]);
    pub const DIAG_ESTIMATION_PLOT: GraphPreset = diag_preset(
        "diag.estimation_plot",
        &["estimation_plot", "estimation", "gardner_altman"],
        DiagnosticPlotKind::EstimationPlot,
        &[TableKind::Column, TableKind::MultipleVariables],
    );
}

/// Complete engine graph preset catalog (canonical UI + headless presets).
pub const GRAPH_PRESETS: &[GraphPreset] = &[
    presets::XY_SCATTER,
    presets::XY_SCATTER_LINE,
    presets::COL_BAR_REPLICATES,
    presets::COL_BEFORE_AFTER,
    presets::COL_BOX_WHISKER,
    presets::COL_VIOLIN,
    presets::COL_RAINCLOUD,
    presets::COL_ALIGNED_DOT,
    presets::HIST_BARS,
    presets::HIST_CURVE,
    presets::HIST_STEP,
    presets::HIST_CUMULATIVE,
    presets::GROUPED_ALIGNED_DOT,
    presets::GROUPED_INTERLEAVED,
    presets::GROUPED_STACKED,
    presets::GROUPED_SUPERIMPOSED,
    presets::SURVIVAL_KM,
    presets::PARTS_DONUT,
    presets::PARTS_PIE,
    presets::PARTS_STACKED_BAR,
    presets::MV_BUBBLE,
    presets::DIAG_HEATMAP,
    presets::DIAG_VOLCANO,
    presets::DIAG_BLAND_ALTMAN,
    presets::DIAG_ROC,
    presets::DIAG_FOREST,
    presets::DIAG_RESIDUAL,
    presets::DIAG_NORMAL_QQ,
    presets::DIAG_LOGNORMAL_QQ,
    presets::DIAG_HOMOSCEDASTICITY,
    presets::DIAG_ACTUAL_VS_PREDICTED,
    presets::DIAG_RESIDUAL_VS_ROW,
    presets::DIAG_GAP_STATISTIC,
    presets::DIAG_PARAM_CORR_HEATMAP,
    presets::DIAG_DENDROGRAM,
    presets::DIAG_PCA_BIPLOT,
    presets::DIAG_ESTIMATION_PLOT,
];

impl GraphPreset {
    /// Resolve the effective [`GraphKind`] for this preset given an optional requested `kind`
    /// and optional upstream source [`TableKind`].
    #[must_use]
    pub fn resolve_kind(&self, requested_kind: Option<GraphKind>, source_table_kind: Option<TableKind>) -> GraphKind {
        if self.promotes_contingency
            && (requested_kind == Some(GraphKind::Contingency)
                || (self.id == "grouped.stacked" && requested_kind.is_none() && source_table_kind == Some(TableKind::Contingency)))
        {
            return GraphKind::Contingency;
        }
        self.graph_kind
    }

    /// Return whether Y error bars are supported for this preset after resolving `resolved_kind`
    /// and `effective_arrangement`.
    #[must_use]
    pub fn supports_error_bars_for(&self, resolved_kind: GraphKind, effective_arrangement: Option<GroupedArrangement>) -> bool {
        if self.error_bars == GraphPresetErrorBars::None {
            return false;
        }
        if resolved_kind == GraphKind::Contingency {
            return false;
        }
        effective_arrangement != Some(GroupedArrangement::Stacked)
    }

    /// Build the default [`GraphicalDataObject`] for the series in zero-based palette slot `slot`, which
    /// also picks its marker shape (`F2.5`), using `color` and `options`.
    #[must_use]
    pub fn build_gdo(&self, slot: usize, color: Rgba8, options: &GraphPresetOptions) -> GraphicalDataObject {
        let marker = MarkerStyle { shape: default_marker_shape(slot), fill_color: color, stroke_color: color, ..MarkerStyle::default() };
        let summary = options.summary_measure.unwrap_or(SummaryMeasure::Mean);
        match self.gdo {
            GraphPresetGdo::ScatterPoints => GraphicalDataObject::ScatterAndLine {
                marker: Some(marker),
                line: None,
                area_fill: None,
                replicate_lines: ReplicateLineMode::SummaryCenter,
            },
            GraphPresetGdo::ScatterLine => GraphicalDataObject::ScatterAndLine {
                marker: Some(marker),
                line: Some(ConnectingLineStyle {
                    kind: LineConnectionKind::PointToPoint,
                    dash_style: LineDashStyle::Solid,
                    stroke_width_pt: 1.5,
                    color,
                }),
                area_fill: None,
                replicate_lines: ReplicateLineMode::SummaryCenter,
            },
            GraphPresetGdo::BarWithReplicates => GraphicalDataObject::BarWithReplicates {
                summary,
                fill_color: color.with_alpha(210),
                border_color: Rgba8::BLACK,
                border_width_pt: 1.0,
                replicate_overlay: Some(ReplicateOverlayStyle::DeterministicBeeswarm),
            },
            GraphPresetGdo::HistogramBar => GraphicalDataObject::BarWithReplicates {
                summary: SummaryMeasure::Mean,
                fill_color: color.with_alpha(190),
                border_color: Rgba8::BLACK,
                border_width_pt: 0.9,
                replicate_overlay: None,
            },
            GraphPresetGdo::BeforeAfterLines => {
                GraphicalDataObject::BeforeAfterLines { marker: Some(marker), line_color: color, stroke_width_pt: 1.2 }
            }
            GraphPresetGdo::BoxAndWhisker { show_all_points } => GraphicalDataObject::BoxAndWhisker {
                whiskers: WhiskerMethod::Tukey1_5Iqr,
                fill_color: color.with_alpha(190),
                stroke_color: Rgba8::BLACK,
                show_outliers: true,
                show_all_points,
            },
            GraphPresetGdo::Violin { half_with_points } => GraphicalDataObject::Violin {
                fill_color: color.with_alpha(190),
                stroke_color: Rgba8::BLACK,
                clip_to_observed_range: true,
                show_median_and_quartiles: true,
                half_violin_with_points: half_with_points,
            },
            GraphPresetGdo::Raincloud => GraphicalDataObject::Raincloud {
                fill_color: color.with_alpha(190),
                stroke_color: Rgba8::BLACK,
                whiskers: WhiskerMethod::Tukey1_5Iqr,
                clip_to_observed_range: true,
                point_style: ReplicateOverlayStyle::DeterministicBeeswarm,
                marker: Some(MarkerStyle { size_pt: 3.2, stroke_width_pt: 0.0, ..marker }),
            },
            GraphPresetGdo::AlignedDotPlot => GraphicalDataObject::AlignedDotPlot { summary, marker, show_crossbar: true },
            GraphPresetGdo::KaplanMeierStep => {
                let error_display = options.survival_error_display.flatten();
                GraphicalDataObject::KaplanMeierStep {
                    line_color: color,
                    stroke_width_pt: 1.5,
                    show_censored_ticks: true,
                    show_greenwood_ci: matches!(error_display, Some(ErrorBarMetric::ConfidenceInterval95)),
                    ci_dashed: true,
                    display_metric: options.survival_metric.unwrap_or_default(),
                    staircase: options.survival_staircase.unwrap_or(true),
                    error_display,
                }
            }
            GraphPresetGdo::PartsOfWhole { layout, show_center_total } => GraphicalDataObject::PartsOfWhole { layout, show_center_total },
        }
    }
}

/// Look up a [`GraphPreset`] by canonical ID or case-insensitive alias.
#[must_use]
pub fn find_graph_preset(option_id: &str) -> Option<&'static GraphPreset> {
    let needle = option_id.trim();
    if needle.is_empty() {
        return None;
    }
    GRAPH_PRESETS
        .iter()
        .find(|preset| preset.id.eq_ignore_ascii_case(needle) || preset.aliases.iter().any(|alias| alias.eq_ignore_ascii_case(needle)))
}

/// Return the canonical default [`GraphPreset`] for any [`GraphKind`] (used when `graph.create`,
/// `graph.initialize`, or `graph.setKind` is invoked with `kind` and no explicit `option_id`).
///
/// Agrees with [`GraphSpec::default_for_data_sheet`] for the table each kind belongs to; use
/// [`default_preset_for_source`] when the table and the arrangement are known.
#[must_use]
pub const fn default_preset_for_kind(kind: GraphKind) -> &'static GraphPreset {
    match kind {
        GraphKind::Xy => &presets::XY_SCATTER,
        GraphKind::Column => &presets::COL_ALIGNED_DOT,
        GraphKind::Grouped => &presets::GROUPED_ALIGNED_DOT,
        GraphKind::Contingency => &presets::GROUPED_INTERLEAVED,
        GraphKind::PartsOfWhole => &presets::PARTS_DONUT,
        GraphKind::Survival => &presets::SURVIVAL_KM,
        GraphKind::MultipleVariables => &presets::MV_BUBBLE,
        GraphKind::Histogram => &presets::HIST_BARS,
        GraphKind::Diagnostic(diag) => match diag {
            DiagnosticPlotKind::Heatmap => &presets::DIAG_HEATMAP,
            DiagnosticPlotKind::Volcano => &presets::DIAG_VOLCANO,
            DiagnosticPlotKind::BlandAltman => &presets::DIAG_BLAND_ALTMAN,
            DiagnosticPlotKind::RocCurve => &presets::DIAG_ROC,
            DiagnosticPlotKind::ForestPlot => &presets::DIAG_FOREST,
            DiagnosticPlotKind::ResidualPlot => &presets::DIAG_RESIDUAL,
            DiagnosticPlotKind::NormalQqPlot => &presets::DIAG_NORMAL_QQ,
            DiagnosticPlotKind::LognormalQqPlot => &presets::DIAG_LOGNORMAL_QQ,
            DiagnosticPlotKind::HomoscedasticityPlot => &presets::DIAG_HOMOSCEDASTICITY,
            DiagnosticPlotKind::ActualVsPredictedPlot => &presets::DIAG_ACTUAL_VS_PREDICTED,
            DiagnosticPlotKind::ResidualVsRowPlot => &presets::DIAG_RESIDUAL_VS_ROW,
            DiagnosticPlotKind::GapStatisticPlot => &presets::DIAG_GAP_STATISTIC,
            DiagnosticPlotKind::ParameterCorrelationHeatmap => &presets::DIAG_PARAM_CORR_HEATMAP,
            DiagnosticPlotKind::Dendrogram => &presets::DIAG_DENDROGRAM,
            DiagnosticPlotKind::PcaBiplot => &presets::DIAG_PCA_BIPLOT,
            DiagnosticPlotKind::EstimationPlot => &presets::DIAG_ESTIMATION_PLOT,
        },
    }
}

/// Default [`GraphPreset`] for `kind` on the table `source`: paired columns are joined by lines unless a
/// summary or an error bar is asked for, and a stacked arrangement needs bars.
#[must_use]
pub fn default_preset_for_source(
    kind: GraphKind,
    source: Option<&curvebook_doc::DataSheet>,
    options: &GraphPresetOptions,
    arrangement: Option<GroupedArrangement>,
) -> &'static GraphPreset {
    let paired = matches!(
        source.map(|s| &s.archetype),
        Some(curvebook_doc::TableArchetype::Column(t)) if t.design_hint == curvebook_doc::ColumnDesignHint::PairedRepeatedMeasures
    );
    match kind {
        GraphKind::Column if paired && options.summary_measure.is_none() && !matches!(options.error_bar_metric, Some(Some(_))) => {
            &presets::COL_BEFORE_AFTER
        }
        GraphKind::Grouped if options.grouped_arrangement.or(arrangement) == Some(GroupedArrangement::Stacked) => &presets::GROUPED_STACKED,
        _ => default_preset_for_kind(kind),
    }
}

/// Validate that all explicitly provided [`GraphPresetOptions`] are compatible with `preset` and
/// `resolved_kind` before mutating a [`GraphSpec`] (`R16.20`).
///
/// # Errors
/// Returns [`EngineError`] with [`curvebook_doc::ErrorCode::BadInput`] and a JSON pointer to the
/// incompatible option field when an option does not apply to `preset`/`resolved_kind`.
pub fn validate_graph_preset_options(preset: &GraphPreset, resolved_kind: GraphKind, options: &GraphPresetOptions) -> Result<(), EngineError> {
    validate_graph_preset_options_with_current_arrangement(preset, resolved_kind, options, None)
}

pub(crate) fn validate_graph_preset_options_with_current_arrangement(
    preset: &GraphPreset,
    resolved_kind: GraphKind,
    options: &GraphPresetOptions,
    current_arrangement_fallback: Option<GroupedArrangement>,
) -> Result<(), EngineError> {
    if options.grouped_arrangement.is_some() && !matches!(resolved_kind, GraphKind::Grouped | GraphKind::Contingency) {
        return Err(bad_input_ptr(
            "/grouped_arrangement",
            format!("`grouped_arrangement` is only supported for grouped or contingency graphs (preset `{}` resolved to `{resolved_kind:?}`)", preset.id),
        )
        .with_remediation("Remove `grouped_arrangement` or switch to a grouped/contingency preset (`grouped.aligned_dot`, `grouped.interleaved`, `grouped.stacked`, `grouped.superimposed`)."));
    }
    if options.grouped_arrangement == Some(GroupedArrangement::Stacked) && preset.gdo == GraphPresetGdo::AlignedDotPlot {
        return Err(bad_input_ptr("/grouped_arrangement", format!("graph preset `{}` draws points, which cannot be stacked", preset.id))
            .with_remediation("Use `option_id: \"grouped.stacked\"` for stacked bars, or choose another `grouped_arrangement`."));
    }
    if options.histogram_display_style.is_some() && resolved_kind != GraphKind::Histogram {
        return Err(bad_input_ptr(
            "/histogram_display_style",
            format!("`histogram_display_style` is only supported for histogram graphs (preset `{}` resolved to `{resolved_kind:?}`)", preset.id),
        )
        .with_remediation(
            "Remove `histogram_display_style` or switch to a histogram preset (`hist.bars`, `hist.curve`, `hist.step`, `hist.cumulative`).",
        ));
    }
    if options.histogram_cumulative.is_some() && resolved_kind != GraphKind::Histogram {
        return Err(bad_input_ptr(
            "/histogram_cumulative",
            format!("`histogram_cumulative` is only supported for histogram graphs (preset `{}` resolved to `{resolved_kind:?}`)", preset.id),
        )
        .with_remediation("Remove `histogram_cumulative` or switch to a histogram preset (`hist.bars`, `hist.cumulative`)."));
    }
    if options.summary_measure.is_some() && !preset.supports_summary_measure {
        return Err(bad_input_ptr(
            "/summary_measure",
            format!("`summary_measure` is not supported for graph preset `{}` (`{resolved_kind:?}`)", preset.id),
        )
        .with_remediation("Remove `summary_measure` or select a summary bar/dot preset (`col.bar_replicates`, `col.aligned_dot`, `grouped.aligned_dot`, `grouped.interleaved`, `grouped.stacked`, `grouped.superimposed`)."));
    }
    let effective_arrangement = options.grouped_arrangement.or(current_arrangement_fallback).or(preset.grouped_arrangement);
    if matches!(options.error_bar_metric, Some(Some(_))) && !preset.supports_error_bars_for(resolved_kind, effective_arrangement) {
        return Err(bad_input_ptr(
            "/error_bar_metric",
            format!("`error_bar_metric` is not supported for graph preset `{}` (`{resolved_kind:?}`)", preset.id),
        )
        .with_remediation(
            "Omit `error_bar_metric` (or pass `\"none\"`) for stacked, contingency, histogram, survival, distribution, or diagnostic presets.",
        ));
    }
    if options.survival_metric.is_some() && !preset.supports_survival_options {
        return Err(bad_input_ptr(
            "/survival_metric",
            format!("`survival_metric` is only supported for survival graphs (preset `{}` resolved to `{resolved_kind:?}`)", preset.id),
        )
        .with_remediation("Remove `survival_metric` or select `survival.km`."));
    }
    if options.survival_staircase.is_some() && !preset.supports_survival_options {
        return Err(bad_input_ptr(
            "/survival_staircase",
            format!("`survival_staircase` is only supported for survival graphs (preset `{}` resolved to `{resolved_kind:?}`)", preset.id),
        )
        .with_remediation("Remove `survival_staircase` or select `survival.km`."));
    }
    if let Some(err_opt) = options.survival_error_display {
        if !preset.supports_survival_options {
            return Err(bad_input_ptr(
                "/survival_error_display",
                format!("`survival_error_display` is only supported for survival graphs (preset `{}` resolved to `{resolved_kind:?}`)", preset.id),
            )
            .with_remediation("Remove `survival_error_display` or select `survival.km`."));
        }
        if let Some(metric) = err_opt
            && !matches!(metric, ErrorBarMetric::Sem | ErrorBarMetric::ConfidenceInterval95)
        {
            return Err(bad_input_ptr(
                "/survival_error_display",
                format!("unsupported `survival_error_display` metric `{metric:?}` for Kaplan-Meier survival curves"),
            )
            .with_remediation("Use `Sem`, `ConfidenceInterval95`, or `none` for `survival_error_display`."));
        }
    }
    Ok(())
}

/// Apply `preset`, `resolved_kind`, and `options` onto `spec` using the single canonical engine rule set.
///
/// Reused by `graph.create`, `graph.initialize`, `graph.setKind`, and desktop `Change Graph Type`
/// live preview (`R16.20`).
pub fn apply_graph_preset(
    spec: &mut GraphSpec,
    preset: &GraphPreset,
    resolved_kind: GraphKind,
    options: &GraphPresetOptions,
    reset_series_style: bool,
) {
    apply_graph_preset_inner(spec, preset, resolved_kind, options, reset_series_style, true);
}

/// Apply a legacy kind-only `graph.setKind` (without an explicit `option_id`), preserving existing
/// `grouped_arrangement` and `histogram` mode settings unless explicitly supplied in `options`.
pub fn apply_graph_kind_only(
    spec: &mut GraphSpec,
    preset: &GraphPreset,
    resolved_kind: GraphKind,
    options: &GraphPresetOptions,
    reset_series_style: bool,
) {
    apply_graph_preset_inner(spec, preset, resolved_kind, options, reset_series_style, false);
}

fn apply_graph_preset_inner(
    spec: &mut GraphSpec,
    preset: &GraphPreset,
    resolved_kind: GraphKind,
    options: &GraphPresetOptions,
    reset_series_style: bool,
    apply_preset_defaults: bool,
) {
    let was_histogram = spec.kind == GraphKind::Histogram;
    let prev_cumulative = spec.histogram.cumulative;
    let forest = GraphKind::Diagnostic(DiagnosticPlotKind::ForestPlot);
    if resolved_kind == forest && spec.kind != forest {
        spec.forest_ratio_from_title = true;
    }
    spec.kind = resolved_kind;

    let effective_arrangement =
        if apply_preset_defaults { options.grouped_arrangement.or(preset.grouped_arrangement) } else { options.grouped_arrangement };
    if matches!(resolved_kind, GraphKind::Grouped | GraphKind::Contingency)
        && let Some(arr) = effective_arrangement
    {
        spec.grouped_arrangement = arr;
    }

    if resolved_kind == GraphKind::Histogram {
        let style = if apply_preset_defaults {
            options.histogram_display_style.or_else(|| preset.histogram.map(|h| h.display_style))
        } else {
            options.histogram_display_style
        };
        if let Some(style) = style {
            spec.histogram.display_style = style;
        }
        let cum = if apply_preset_defaults {
            options.histogram_cumulative.or_else(|| preset.histogram.map(|h| h.cumulative))
        } else {
            options.histogram_cumulative
        };
        if let Some(cum) = cum {
            let cum_changed = !was_histogram || prev_cumulative != cum;
            spec.histogram.cumulative = cum;
            if cum_changed || reset_series_style {
                spec.histogram.output_mode = spec.histogram.output_mode.with_cumulative(cum);
                let cur_y = spec.y_axis.title.trim();
                if cur_y.is_empty() || cur_y == "Y" || super::graph::is_default_frequency_y_title(cur_y) {
                    spec.y_axis.title = spec.histogram.output_mode.label().to_owned();
                }
            }
        }
    }

    if !reset_series_style {
        return;
    }

    let arr_for_eb =
        if matches!(resolved_kind, GraphKind::Grouped | GraphKind::Contingency) { Some(spec.grouped_arrangement) } else { effective_arrangement };
    let supports_eb = preset.supports_error_bars_for(resolved_kind, arr_for_eb);
    let resolved_y_error_bars = match options.error_bar_metric {
        Some(None) => None,
        Some(Some(metric)) if supports_eb => Some(ErrorBarSpec { metric, small_n: SmallNErrorBars::Show, ..ErrorBarSpec::default() }),
        Some(Some(_)) => None,
        None if supports_eb => Some(ErrorBarSpec::default()),
        None => None,
    };

    for (idx, series) in spec.series.iter_mut().enumerate() {
        let color = spec.palette.color_at(idx);
        series.gdo = preset.build_gdo(idx, color, options);
        series.y_error_bars = resolved_y_error_bars;
        series.palette_slot = Some(idx);
        series.style_overrides = curvebook_doc::SeriesStyleOverrideFlags::default();
    }
}

/// Build the default [`GraphicalDataObject`] for a standalone [`GraphKind`], palette slot, and palette color.
#[must_use]
pub fn default_gdo_for_kind(kind: GraphKind, slot: usize, color: Rgba8) -> GraphicalDataObject {
    default_preset_for_kind(kind).build_gdo(slot, color, &GraphPresetOptions::default())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn catalog_ids_and_aliases_are_unique_and_exhaustive_for_graph_kinds() {
        let mut seen = BTreeSet::new();
        for preset in GRAPH_PRESETS {
            assert!(seen.insert(preset.id.to_ascii_lowercase()), "duplicate preset id `{}`", preset.id);
            assert_eq!(find_graph_preset(preset.id), Some(preset));
            for alias in preset.aliases {
                assert!(seen.insert(alias.to_ascii_lowercase()), "duplicate preset alias `{alias}`");
                assert_eq!(find_graph_preset(alias), Some(preset));
            }
            assert!(!preset.compatible_tables.is_empty(), "preset `{}` must list compatible tables", preset.id);
        }
        assert!(find_graph_preset("parts.waffle").is_none());
        assert!(find_graph_preset("   ").is_none());
    }
}
