//! `Change Graph Type` thumbnail gallery UI metadata and dialog state machine (`R16.20`).
//!
//! Preset definitions (graph kind, compatible source tables, grouped arrangement, histogram style,
//! and series GDO / error-bar defaults) live once in [`curvebook_engine::cmd::graph_presets`];
//! this module supplies only thumbnail glyphs, display labels/subtitles, and modal state.

use curvebook_doc::{
    ColumnDesignHint, DataSheet, DiagnosticPlotKind, ErrorBarMetric, ErrorBarSpec, GraphKind, GraphSheet, GraphSpec, GraphicalDataObject,
    GroupedArrangement, HistogramDisplayStyle, PartsOfWholeLayout, ProjectDocument, SeriesSpec, SheetId, SmallNErrorBars, SummaryMeasure,
    SurvivalDisplayMetric, TableArchetype, TableKind,
};
use curvebook_engine::cmd::graph_presets::{GraphPreset, GraphPresetOptions, apply_graph_preset, find_graph_preset, presets as engine_presets};
use curvebook_tools::ToolCommandIntent;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::edit_params::default_true_flag;

pub use curvebook_ui_kit::ThumbnailGlyphKind;

// ============================================================================
// Change Graph Type Gallery Metadata & Dialog State
// ============================================================================

/// UI metadata entry in the `Change Graph Type` schematic thumbnail chooser, backed by a single
/// engine [`GraphPreset`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GraphTypeOption {
    pub id: &'static str,
    pub label: &'static str,
    pub subtitle: &'static str,
    pub graph_kind: GraphKind,
    pub thumbnail: ThumbnailGlyphKind,
    pub compatible_tables: &'static [TableKind],
}

const fn ui_option(preset: &'static GraphPreset, label: &'static str, subtitle: &'static str, thumbnail: ThumbnailGlyphKind) -> GraphTypeOption {
    GraphTypeOption { id: preset.id, label, subtitle, graph_kind: preset.graph_kind, thumbnail, compatible_tables: preset.compatible_tables }
}

pub const GRAPH_TYPE_OPTIONS: &[GraphTypeOption] = &[
    ui_option(
        &engine_presets::XY_SCATTER,
        "XY Scatter (Points Only)",
        "Individual replicate markers or Mean +/- SD error bars",
        ThumbnailGlyphKind::Scatter,
    ),
    ui_option(
        &engine_presets::XY_SCATTER_LINE,
        "XY Points + Connecting Lines",
        "Point-to-point or spline curve connecting series points",
        ThumbnailGlyphKind::ScatterLine,
    ),
    ui_option(
        &engine_presets::COL_BAR_REPLICATES,
        "Bar with Individual Points",
        "Mean/Median bar + deterministic beeswarm replicate overlay",
        ThumbnailGlyphKind::BarReplicates,
    ),
    ui_option(
        &engine_presets::COL_BEFORE_AFTER,
        "Before-After Paired Lines",
        "Connect matched subjects across paired conditions",
        ThumbnailGlyphKind::BeforeAfter,
    ),
    ui_option(
        &engine_presets::COL_BOX_WHISKER,
        "Box and Whiskers (Tukey / Min-Max)",
        "Median, IQR box, Tukey whiskers, and outlier points",
        ThumbnailGlyphKind::BoxWhisker,
    ),
    ui_option(&engine_presets::COL_VIOLIN, "Violin Plot", "Kernel density contour clipped to observed data range", ThumbnailGlyphKind::Violin),
    ui_option(
        &engine_presets::COL_RAINCLOUD,
        "Raincloud Plot (Half-Violin + Points)",
        "Half-violin kernel density with aligned individual replicate points",
        ThumbnailGlyphKind::Raincloud,
    ),
    ui_option(
        &engine_presets::COL_ALIGNED_DOT,
        "Scatter Dot Plot + Crossbar",
        "Beeswarm or aligned points with Mean/Median summary line",
        ThumbnailGlyphKind::AlignedDot,
    ),
    ui_option(
        &engine_presets::HIST_BARS,
        "Histogram (Frequency Bars)",
        "Contiguous frequency bars with optional Gaussian density overlay",
        ThumbnailGlyphKind::Histogram,
    ),
    ui_option(
        &engine_presets::HIST_CUMULATIVE,
        "Cumulative Frequency Curve",
        "Empirical cumulative distribution curve across uniform bins",
        ThumbnailGlyphKind::CumulativeFrequency,
    ),
    ui_option(
        &engine_presets::GROUPED_ALIGNED_DOT,
        "Grouped Dot Plot + Crossbar",
        "Individual points across Row Factor levels with Mean/Median line and error bars",
        ThumbnailGlyphKind::GroupedAlignedDot,
    ),
    ui_option(
        &engine_presets::GROUPED_INTERLEAVED,
        "Grouped Interleaved Bars",
        "Clustered bars across Row Factor levels with error bars",
        ThumbnailGlyphKind::GroupedInterleaved,
    ),
    ui_option(
        &engine_presets::GROUPED_STACKED,
        "Grouped / Contingency Stacked",
        "Stacked component bars across categorical rows",
        ThumbnailGlyphKind::StackedBar,
    ),
    ui_option(
        &engine_presets::GROUPED_SUPERIMPOSED,
        "Grouped Superimposed",
        "Overlaid series across Row Factor levels for direct comparison",
        ThumbnailGlyphKind::GroupedSuperimposed,
    ),
    ui_option(
        &engine_presets::SURVIVAL_KM,
        "Kaplan-Meier Survival Curve",
        "Step survival function with censoring ticks & Greenwood CIs",
        ThumbnailGlyphKind::KaplanMeier,
    ),
    ui_option(
        &engine_presets::PARTS_DONUT,
        "Donut / Pie Parts of Whole",
        "Proportional pie, donut with center total, or stacked bar",
        ThumbnailGlyphKind::Donut,
    ),
    ui_option(
        &engine_presets::MV_BUBBLE,
        "Bubble Plot (5-Channel Multivariate)",
        "Map X, Y, Color (categorical/continuous), Size, and Label",
        ThumbnailGlyphKind::BubbleScatter,
    ),
    ui_option(
        &engine_presets::DIAG_HEATMAP,
        "Heatmap (2D Matrix)",
        "Perceptual Viridis / Cividis / Diverging tile grid",
        ThumbnailGlyphKind::Heatmap,
    ),
    ui_option(
        &engine_presets::DIAG_VOLCANO,
        "Volcano Plot",
        "Log2 fold change vs -log10(q) with dual threshold cutoffs",
        ThumbnailGlyphKind::Volcano,
    ),
    ui_option(
        &engine_presets::DIAG_BLAND_ALTMAN,
        "Bland-Altman Method Comparison",
        "Mean vs Difference with bias and +/- 1.96 SD limits",
        ThumbnailGlyphKind::BlandAltman,
    ),
    ui_option(
        &engine_presets::DIAG_ROC,
        "ROC Curve Diagnostic",
        "Sensitivity vs 1-Specificity with diagonal identity line",
        ThumbnailGlyphKind::RocCurve,
    ),
    ui_option(
        &engine_presets::DIAG_FOREST,
        "Forest Plot (Effects & 95% CIs)",
        "Horizontal point-estimate and confidence-interval whiskers",
        ThumbnailGlyphKind::ForestPlot,
    ),
    ui_option(
        &engine_presets::DIAG_RESIDUAL,
        "Residual Diagnostic Plot",
        "Fitted/predicted vs residual scatter diagnostic",
        ThumbnailGlyphKind::ResidualPlot,
    ),
    ui_option(
        &engine_presets::DIAG_NORMAL_QQ,
        "Normal Q-Q Plot",
        "Theoretical normal quantiles vs standardized residuals",
        ThumbnailGlyphKind::NormalQqPlot,
    ),
    ui_option(
        &engine_presets::DIAG_LOGNORMAL_QQ,
        "Lognormal Q-Q Plot",
        "Theoretical lognormal quantiles vs observed positive quantiles",
        ThumbnailGlyphKind::LognormalQqPlot,
    ),
    ui_option(
        &engine_presets::DIAG_DENDROGRAM,
        "Hierarchical Dendrogram",
        "Standalone hierarchical clustering merge tree with optional cut-height line",
        ThumbnailGlyphKind::Dendrogram,
    ),
    ui_option(
        &engine_presets::DIAG_PCA_BIPLOT,
        "PCA Biplot (Scores + Loadings)",
        "PC1 vs PC2 observation scores overlaid with scaled variable loading vectors",
        ThumbnailGlyphKind::PcaBiplot,
    ),
    ui_option(
        &engine_presets::DIAG_ESTIMATION_PLOT,
        "Estimation Plot (Gardner-Altman)",
        "Two-group raw data alongside aligned floating mean-difference axis & CI",
        ThumbnailGlyphKind::EstimationPlot,
    ),
];

/// First-visit `Change Graph Type` chooser state (`docs/implementation/graphing-and-layouts.md` §2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangeGraphTypeState {
    pub graph_sheet_id: Option<SheetId>,
    pub source_table_kind: Option<TableKind>,
    pub column_design_hint: Option<ColumnDesignHint>,
    pub selected_option_id: String,
    pub summary_measure: SummaryMeasure,
    pub error_bar_metric: ErrorBarMetric,
    /// Whether Y error bars are currently enabled on this graph (`CB-1917`: false when source graph has `y_error_bars: None`).
    #[serde(default = "default_true_flag")]
    pub error_bar_enabled: bool,
    #[serde(default)]
    pub survival_metric: SurvivalDisplayMetric,
    #[serde(default = "default_true_flag")]
    pub survival_staircase: bool,
    #[serde(default)]
    pub survival_error_display: Option<ErrorBarMetric>,
    #[serde(default)]
    pub was_initialized: bool,
    #[serde(default)]
    pub initial_option_id: Option<String>,
    #[serde(default)]
    pub initial_summary_measure: Option<SummaryMeasure>,
    #[serde(default)]
    pub initial_error_bar_enabled: Option<bool>,
    #[serde(default)]
    pub initial_error_bar_metric: Option<ErrorBarMetric>,
    #[serde(default)]
    pub initial_survival_metric: Option<SurvivalDisplayMetric>,
    #[serde(default)]
    pub initial_survival_staircase: Option<bool>,
    #[serde(default)]
    pub initial_survival_error_display: Option<Option<ErrorBarMetric>>,
    #[serde(default)]
    pub initial_grouped_arrangement: Option<GroupedArrangement>,
    #[serde(default)]
    pub initial_graph_kind: Option<GraphKind>,
    #[serde(default)]
    pub initial_histogram_display_style: Option<HistogramDisplayStyle>,
    /// The graph opened with no error bar or with the 95% CI the app put there, so an untouched
    /// choice is not passed on as the user's.
    #[serde(default = "default_true_flag")]
    pub initial_error_bar_is_default: bool,
    /// The user picked the error bar in this dialog, even if it is the one already shown.
    #[serde(default)]
    pub error_bar_chosen: bool,
}

impl Default for ChangeGraphTypeState {
    fn default() -> Self {
        Self {
            graph_sheet_id: None,
            source_table_kind: None,
            column_design_hint: None,
            selected_option_id: String::from("xy.scatter"),
            summary_measure: SummaryMeasure::Mean,
            error_bar_metric: ErrorBarMetric::ConfidenceInterval95,
            error_bar_enabled: true,
            survival_metric: SurvivalDisplayMetric::PercentSurvival,
            survival_staircase: true,
            survival_error_display: None,
            was_initialized: false,
            initial_option_id: None,
            initial_summary_measure: None,
            initial_error_bar_enabled: None,
            initial_error_bar_metric: None,
            initial_survival_metric: None,
            initial_survival_staircase: None,
            initial_survival_error_display: None,
            initial_grouped_arrangement: None,
            initial_graph_kind: None,
            initial_histogram_display_style: None,
            initial_error_bar_is_default: true,
            error_bar_chosen: false,
        }
    }
}

/// Resolve the canonical `GRAPH_TYPE_OPTIONS` preset ID currently represented by `gs` (`CB-399`).
#[must_use]
pub fn active_graph_type_option_id(gs: &GraphSheet) -> &'static str {
    let first_gdo = gs.spec.series.first().map(|s| &s.gdo);
    match gs.spec.kind {
        GraphKind::Xy => match first_gdo {
            Some(GraphicalDataObject::ScatterAndLine { line: Some(_), .. }) => "xy.scatter_line",
            _ => "xy.scatter",
        },
        GraphKind::Column => match first_gdo {
            Some(GraphicalDataObject::BeforeAfterLines { .. }) => "col.before_after",
            Some(GraphicalDataObject::BoxAndWhisker { .. }) => "col.box_whisker",
            Some(GraphicalDataObject::Violin { half_violin_with_points: true, .. }) | Some(GraphicalDataObject::Raincloud { .. }) => "col.raincloud",
            Some(GraphicalDataObject::Violin { half_violin_with_points: false, .. }) => "col.violin",
            Some(GraphicalDataObject::AlignedDotPlot { .. }) => "col.aligned_dot",
            _ => "col.bar_replicates",
        },
        GraphKind::Histogram => {
            if gs.spec.histogram.cumulative {
                "hist.cumulative"
            } else {
                match gs.spec.histogram.display_style {
                    HistogramDisplayStyle::XyCurve => "hist.curve",
                    HistogramDisplayStyle::StepOutline => "hist.step",
                    HistogramDisplayStyle::Bars => "hist.bars",
                }
            }
        }
        GraphKind::Grouped if matches!(first_gdo, Some(GraphicalDataObject::AlignedDotPlot { .. })) => "grouped.aligned_dot",
        GraphKind::Grouped => match gs.spec.grouped_arrangement {
            GroupedArrangement::Stacked => "grouped.stacked",
            GroupedArrangement::Superimposed => "grouped.superimposed",
            _ => "grouped.interleaved",
        },
        GraphKind::Contingency => match gs.spec.grouped_arrangement {
            GroupedArrangement::Stacked => "grouped.stacked",
            _ => "grouped.interleaved",
        },
        GraphKind::Survival => "survival.km",
        GraphKind::PartsOfWhole => match first_gdo {
            Some(GraphicalDataObject::PartsOfWhole { layout: PartsOfWholeLayout::Pie, .. }) => "parts.pie",
            Some(GraphicalDataObject::PartsOfWhole { layout: PartsOfWholeLayout::StackedFractionBar, .. }) => "parts.stacked_bar",
            _ => "parts.donut",
        },
        GraphKind::MultipleVariables => "mv.bubble",
        GraphKind::Diagnostic(diag) => match diag {
            DiagnosticPlotKind::Heatmap => "diag.heatmap",
            DiagnosticPlotKind::ParameterCorrelationHeatmap => "diag.param_corr_heatmap",
            DiagnosticPlotKind::Volcano => "diag.volcano",
            DiagnosticPlotKind::BlandAltman => "diag.bland_altman",
            DiagnosticPlotKind::RocCurve => "diag.roc",
            DiagnosticPlotKind::ForestPlot => "diag.forest",
            DiagnosticPlotKind::ResidualPlot => "diag.residual",
            DiagnosticPlotKind::HomoscedasticityPlot => "diag.homoscedasticity",
            DiagnosticPlotKind::ActualVsPredictedPlot => "diag.actual_vs_predicted",
            DiagnosticPlotKind::ResidualVsRowPlot => "diag.residual_vs_row",
            DiagnosticPlotKind::NormalQqPlot => "diag.normal_qq",
            DiagnosticPlotKind::LognormalQqPlot => "diag.lognormal_qq",
            DiagnosticPlotKind::Dendrogram => "diag.dendrogram",
            DiagnosticPlotKind::GapStatisticPlot => "diag.gap_statistic",
            DiagnosticPlotKind::PcaBiplot => "diag.pca_biplot",
            DiagnosticPlotKind::EstimationPlot => "diag.estimation_plot",
        },
    }
}

impl ChangeGraphTypeState {
    fn effective_source_table_kind(&self, doc: Option<&ProjectDocument>) -> Option<TableKind> {
        self.source_table_kind.or_else(|| {
            let d = doc?;
            let gid = self.graph_sheet_id.as_ref()?;
            let gs = d.graph_sheet(gid)?;
            d.resolve_source_data_sheet(&gs.spec.primary_source_sheet_id).map(DataSheet::kind)
        })
    }

    /// Effective Y error-bar choice (`None` when the graph had no error bars and the user did not
    /// pick a metric; `Some(metric)` when enabled or explicitly mutated from its initial value).
    #[must_use]
    pub fn effective_error_bar_metric(&self) -> Option<ErrorBarMetric> {
        if self.error_bar_enabled || self.initial_error_bar_metric.is_some_and(|init| init != self.error_bar_metric) {
            Some(self.error_bar_metric)
        } else {
            None
        }
    }

    /// True when no option has changed relative to the snapshot captured in [`Self::open_for_graph`].
    #[must_use]
    pub fn is_unchanged(&self) -> bool {
        let Some(ref init_opt) = self.initial_option_id else {
            return false;
        };
        *init_opt == self.selected_option_id
            && self.initial_summary_measure == Some(self.summary_measure)
            && self.initial_effective_error_bar() == self.effective_error_bar_metric()
            && !self.asks_for_shown_default_interval()
            && self.initial_survival_metric == Some(self.survival_metric)
            && self.initial_survival_staircase == Some(self.survival_staircase)
            && self.initial_survival_error_display == Some(self.survival_error_display)
    }

    /// The user clicked the 95% CI that the app had already put on the graph.
    fn asks_for_shown_default_interval(&self) -> bool {
        self.error_bar_chosen && self.initial_error_bar_is_default && self.effective_error_bar_metric() == Some(ErrorBarMetric::ConfidenceInterval95)
    }

    /// Select the card `option_id`, turning error bars on when the graph type before it had none to show.
    pub fn select_option(&mut self, option_id: &str) {
        let supports_eb = |id: &str| find_graph_preset(id).is_some_and(|p| p.supports_error_bars_for(p.graph_kind, p.grouped_arrangement));
        if !supports_eb(&self.selected_option_id) && supports_eb(option_id) {
            self.error_bar_enabled = true;
        }
        self.selected_option_id = option_id.to_owned();
    }

    /// Record the error bar the user picked; `None` removes it.
    pub fn choose_error_bar(&mut self, metric: Option<ErrorBarMetric>) {
        match metric {
            Some(metric) => {
                self.error_bar_enabled = true;
                self.error_bar_metric = metric;
            }
            None => {
                self.error_bar_enabled = false;
                self.initial_error_bar_metric = Some(self.error_bar_metric);
            }
        }
        self.error_bar_chosen = true;
    }

    fn initial_effective_error_bar(&self) -> Option<ErrorBarMetric> {
        self.initial_error_bar_enabled.unwrap_or(true).then(|| self.initial_error_bar_metric.unwrap_or(ErrorBarMetric::ConfidenceInterval95))
    }

    fn keeps_graph_type(&self) -> bool {
        self.initial_option_id.as_deref() == Some(self.selected_option_id.as_str())
    }

    fn resolved_kind_for(&self, preset: &GraphPreset, doc: Option<&ProjectDocument>) -> GraphKind {
        let requested = self.initial_graph_kind.filter(|_| self.keeps_graph_type());
        preset.resolve_kind(requested, self.effective_source_table_kind(doc))
    }

    /// Series fields to change when the graph type stays, so that everything else on the series is
    /// left alone. `None` when another type was picked or nothing was changed.
    fn in_place_series_patch(&self) -> Option<Map<String, Value>> {
        let preset = find_graph_preset(&self.selected_option_id)?;
        if !self.keeps_graph_type() || self.is_unchanged() {
            return None;
        }
        let mut patch = Map::new();
        if preset.supports_summary_measure && self.initial_summary_measure != Some(self.summary_measure) {
            patch.insert(String::from("summary_measure"), json!(self.summary_measure));
        }
        let arrangement = self.initial_grouped_arrangement.or(preset.grouped_arrangement);
        let picked_bars = self.error_bar_chosen || self.initial_effective_error_bar() != self.effective_error_bar_metric();
        if picked_bars && preset.supports_error_bars_for(self.resolved_kind_for(preset, None), arrangement) {
            let bars = self.effective_error_bar_metric().map_or(Value::Null, |metric| json!({ "metric": metric }));
            patch.insert(String::from("y_error_bars"), bars);
        }
        if preset.supports_survival_options {
            patch.insert(String::from("display_metric"), json!(self.survival_metric));
            patch.insert(String::from("staircase"), json!(self.survival_staircase));
            patch.insert(String::from("error_display"), json!(self.survival_error_display));
            let shows_ci = self.survival_error_display == Some(ErrorBarMetric::ConfidenceInterval95);
            patch.insert(String::from("show_greenwood_ci"), json!(shows_ci));
        }
        (!patch.is_empty()).then_some(patch)
    }

    fn preset_options(&self, preset: &GraphPreset, resolved_kind: GraphKind, include_series_overrides: bool) -> GraphPresetOptions {
        let supports_eb = preset.supports_error_bars_for(resolved_kind, preset.grouped_arrangement);
        let error_bar_metric = match self.effective_error_bar_metric() {
            Some(ErrorBarMetric::ConfidenceInterval95) if self.initial_error_bar_is_default && !self.error_bar_chosen => None,
            metric => Some(metric),
        };
        // Confirming the type a graph already has must not rearrange it or overwrite its histogram style.
        let kept_arrangement = self.initial_grouped_arrangement.filter(|_| self.keeps_graph_type() && preset.grouped_arrangement.is_some());
        let kept_hist_style = self.initial_histogram_display_style.filter(|_| self.keeps_graph_type() && preset.histogram.is_some());
        GraphPresetOptions {
            grouped_arrangement: kept_arrangement.or(preset.grouped_arrangement),
            histogram_display_style: kept_hist_style.or_else(|| preset.histogram.map(|h| h.display_style)),
            histogram_cumulative: preset.histogram.map(|h| h.cumulative),
            summary_measure: (include_series_overrides && preset.supports_summary_measure).then_some(self.summary_measure),
            error_bar_metric: if include_series_overrides && supports_eb { error_bar_metric } else { None },
            survival_metric: (include_series_overrides && preset.supports_survival_options).then_some(self.survival_metric),
            survival_staircase: (include_series_overrides && preset.supports_survival_options).then_some(self.survival_staircase),
            survival_error_display: (include_series_overrides && preset.supports_survival_options).then_some(self.survival_error_display),
        }
    }

    /// Synchronize chooser state when opening or first visiting `graph`.
    pub fn open_for_graph(&mut self, graph: &GraphSheet, doc: &ProjectDocument) {
        self.graph_sheet_id = Some(graph.id.clone());
        let src = doc.resolve_source_data_sheet(&graph.spec.primary_source_sheet_id);
        self.source_table_kind = src.map(DataSheet::kind);
        self.column_design_hint = src.and_then(|ds| match &ds.archetype {
            TableArchetype::Column(c) => Some(c.design_hint),
            _ => None,
        });

        self.selected_option_id = String::from(active_graph_type_option_id(graph));
        self.summary_measure = graph
            .spec
            .series
            .iter()
            .find_map(|s| match s.gdo {
                GraphicalDataObject::BarWithReplicates { summary, .. } | GraphicalDataObject::AlignedDotPlot { summary, .. } => Some(summary),
                GraphicalDataObject::FloatingBar { summary, .. } => summary,
                _ => None,
            })
            .unwrap_or(SummaryMeasure::Mean);
        let shown_eb = graph.spec.series.iter().find_map(|s| s.y_error_bars);
        self.initial_error_bar_is_default =
            shown_eb.is_none_or(|eb| eb.metric == ErrorBarMetric::ConfidenceInterval95 && eb.small_n != SmallNErrorBars::Show);
        self.error_bar_chosen = false;
        self.initial_grouped_arrangement = Some(graph.spec.grouped_arrangement);
        self.initial_graph_kind = Some(graph.spec.kind);
        self.initial_histogram_display_style = (graph.spec.kind == GraphKind::Histogram).then_some(graph.spec.histogram.display_style);
        let existing_eb = shown_eb.map(|eb| eb.metric);
        self.error_bar_enabled = existing_eb.is_some();
        self.error_bar_metric = existing_eb.unwrap_or(ErrorBarMetric::ConfidenceInterval95);
        if let Some((metric, staircase, err_disp)) = graph.spec.series.iter().find_map(|s| match s.gdo {
            GraphicalDataObject::KaplanMeierStep { display_metric, staircase, error_display, show_greenwood_ci, .. } => {
                let effective_err = error_display.or_else(|| show_greenwood_ci.then_some(ErrorBarMetric::ConfidenceInterval95));
                Some((display_metric, staircase, effective_err))
            }
            _ => None,
        }) {
            self.survival_metric = metric;
            self.survival_staircase = staircase;
            self.survival_error_display = err_disp;
        } else {
            self.survival_metric = SurvivalDisplayMetric::PercentSurvival;
            self.survival_staircase = true;
            self.survival_error_display = None;
        }
        self.was_initialized = graph.initialized;
        self.initial_option_id = Some(self.selected_option_id.clone());
        self.initial_summary_measure = Some(self.summary_measure);
        self.initial_error_bar_enabled = Some(self.error_bar_enabled);
        self.initial_error_bar_metric = Some(self.error_bar_metric);
        self.initial_survival_metric = Some(self.survival_metric);
        self.initial_survival_staircase = Some(self.survival_staircase);
        self.initial_survival_error_display = Some(self.survival_error_display);
    }

    /// Options tailored to the active `TableArchetype` and `ColumnDesignHint` (`PairedRepeatedMeasures`
    /// prioritizes `Before-After Paired Lines` first).
    #[must_use]
    pub fn recommended_options(&self) -> Vec<&'static GraphTypeOption> {
        let mut out: Vec<&'static GraphTypeOption> = match self.source_table_kind {
            Some(kind) => GRAPH_TYPE_OPTIONS.iter().filter(|opt| opt.compatible_tables.contains(&kind)).collect(),
            None => GRAPH_TYPE_OPTIONS.iter().collect(),
        };
        if self.selected_option_id.starts_with("hist.") {
            out.sort_by_key(|opt| usize::from(opt.graph_kind != GraphKind::Histogram));
        } else if self.column_design_hint == Some(ColumnDesignHint::PairedRepeatedMeasures) {
            out.sort_by_key(|opt| usize::from(opt.id != "col.before_after"));
        }
        out
    }

    /// Apply the selected preset onto `spec` via the single canonical engine preset path (used for live preview).
    pub fn apply_to_spec(&self, spec: &mut GraphSpec) -> bool {
        let Some(preset) = find_graph_preset(&self.selected_option_id) else {
            return false;
        };
        let kind = self.resolved_kind_for(preset, None);
        if let Some(patch) = self.in_place_series_patch() {
            for series in &mut spec.series {
                self.patch_series_in_place(series, &patch);
            }
            return true;
        }
        let reset_series = !self.keeps_graph_type();
        let options = self.preset_options(preset, kind, reset_series);
        apply_graph_preset(spec, preset, kind, &options, reset_series);
        true
    }

    /// Preview of what `graph.setSeries` does with `patch`.
    fn patch_series_in_place(&self, series: &mut SeriesSpec, patch: &Map<String, Value>) {
        match &mut series.gdo {
            GraphicalDataObject::BarWithReplicates { summary, .. } | GraphicalDataObject::AlignedDotPlot { summary, .. }
                if patch.contains_key("summary_measure") =>
            {
                *summary = self.summary_measure;
            }
            GraphicalDataObject::KaplanMeierStep { display_metric, staircase, error_display, show_greenwood_ci, .. } => {
                *display_metric = self.survival_metric;
                *staircase = self.survival_staircase;
                *error_display = self.survival_error_display;
                *show_greenwood_ci = self.survival_error_display == Some(ErrorBarMetric::ConfidenceInterval95);
            }
            _ => {}
        }
        if patch.contains_key("y_error_bars") {
            series.y_error_bars = self.effective_error_bar_metric().map(|metric| ErrorBarSpec {
                metric,
                small_n: SmallNErrorBars::Show,
                ..series.y_error_bars.unwrap_or_default()
            });
        }
    }

    /// Emit one atomic command: `graph.setSeries` when the type stays and only its summary, error bar
    /// or survival options changed, otherwise `graph.setKind` applying preset kind, arrangement, histogram
    /// style, summary measure, error bar metric, and survival options in a single engine operation.
    #[must_use]
    pub fn commit_intent_for_doc(&self, doc: Option<&ProjectDocument>) -> Option<ToolCommandIntent> {
        let id = self.graph_sheet_id.as_ref()?;
        let preset = find_graph_preset(&self.selected_option_id)?;
        let kind = self.resolved_kind_for(preset, doc);
        if let Some(mut params) = self.in_place_series_patch() {
            params.insert(String::from("sheet_id"), Value::String(id.as_str().to_owned()));
            params.insert(String::from("all_series"), Value::Bool(true));
            return Some(ToolCommandIntent::new("graph.setSeries", Value::Object(params)));
        }
        let reset_series = !self.keeps_graph_type();
        let options = self.preset_options(preset, kind, reset_series);
        let mut params = Map::new();
        params.insert(String::from("sheet_id"), Value::String(id.as_str().to_owned()));
        params.insert(String::from("option_id"), Value::String(preset.id.to_owned()));
        params.insert(String::from("kind"), json!(kind));
        params.insert(String::from("reset_series_style"), Value::Bool(reset_series));
        options.write_set_kind_params(&mut params);
        Some(ToolCommandIntent::new("graph.setKind", Value::Object(params)))
    }

    /// Emit one atomic `graph.setKind` command intent using this dialog's cached source metadata.
    #[must_use]
    pub fn commit_intent(&self) -> Option<ToolCommandIntent> {
        self.commit_intent_for_doc(None)
    }

    /// Emit the single atomic `graph.setKind` command intent resolved against `doc` (no follow-up
    /// `graph.setSpec` or `graph.setSeries` calls).
    #[must_use]
    pub fn commit_intents(&self, doc: &ProjectDocument) -> Vec<ToolCommandIntent> {
        self.commit_intent_for_doc(Some(doc)).into_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use curvebook_doc::{AnalysisKind, AnalysisSpec, ColumnTable, ResultSheet, TransformAnalysisSpec};
    use curvebook_engine::Session;

    #[test]
    fn open_for_graph_preserves_active_preset_and_resolves_result_sheet_source() {
        let mut doc = ProjectDocument::new("Graph Type Test").expect("doc");
        let ds_id = SheetId::try_new("data-col").expect("id");
        let ds =
            DataSheet::new(ds_id.clone(), "Col", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 4).expect("col")))
                .expect("ds");
        let spec = AnalysisSpec::new(
            "res-1",
            ds_id.clone(),
            AnalysisKind::Transform(TransformAnalysisSpec::Transpose { swap_row_and_column_titles: false }),
        )
        .expect("spec");
        let mut rs = ResultSheet::new(spec).expect("rs");
        let rs_id = rs.id.clone();
        rs.analyzable_data = Some(ds.clone());
        doc.data_sheets.push(ds);
        doc.result_sheets.push(rs);

        let mut gs = GraphSheet::new_uninitialized_for_data("graph-1", doc.data_sheet(&ds_id).expect("ds")).expect("gs");
        gs.spec.primary_source_sheet_id = rs_id;
        gs.spec.series[0].gdo = GraphicalDataObject::BoxAndWhisker {
            whiskers: curvebook_doc::WhiskerMethod::Tukey1_5Iqr,
            fill_color: curvebook_palette::Rgba8::WHITE,
            stroke_color: curvebook_palette::Rgba8::BLACK,
            show_all_points: false,
            show_outliers: true,
        };

        let mut state = ChangeGraphTypeState::default();
        state.open_for_graph(&gs, &doc);
        assert_eq!(state.selected_option_id, "col.box_whisker");
        assert_eq!(state.source_table_kind, Some(TableKind::Column));
    }

    #[test]
    fn open_for_graph_syncs_summary_and_error_bars_and_follows_chained_results() {
        let mut doc = ProjectDocument::new("Chained").expect("doc");
        let ds_id = SheetId::try_new("d-col").expect("id");
        let ds =
            DataSheet::new(ds_id.clone(), "Col", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 4).expect("col")))
                .expect("ds");
        doc.data_sheets.push(ds.clone());

        let rs1_spec =
            AnalysisSpec::new("r-1", ds_id.clone(), AnalysisKind::Transform(TransformAnalysisSpec::Transpose { swap_row_and_column_titles: false }))
                .expect("spec1");
        let mut rs1 = ResultSheet::new(rs1_spec).expect("rs1");
        rs1.status = curvebook_doc::ResultStatus::UpToDate;
        let rs1_id = rs1.id.clone();
        doc.result_sheets.push(rs1);

        let rs2_spec =
            AnalysisSpec::new("r-2", rs1_id, AnalysisKind::Transform(TransformAnalysisSpec::Transpose { swap_row_and_column_titles: false }))
                .expect("spec2");
        let mut rs2 = ResultSheet::new(rs2_spec).expect("rs2");
        rs2.status = curvebook_doc::ResultStatus::UpToDate;
        let rs2_id = rs2.id.clone();
        doc.result_sheets.push(rs2);

        let mut gs = GraphSheet::new_uninitialized_for_data("g-chain", &ds).expect("gs");
        gs.spec.primary_source_sheet_id = rs2_id;
        gs.spec.series[0].gdo = GraphicalDataObject::BarWithReplicates {
            summary: SummaryMeasure::Median,
            fill_color: curvebook_palette::Rgba8::WHITE,
            border_color: curvebook_palette::Rgba8::BLACK,
            border_width_pt: 1.0,
            replicate_overlay: None,
        };
        gs.spec.series[0].y_error_bars =
            Some(curvebook_doc::ErrorBarSpec { metric: ErrorBarMetric::InterquartileRange, ..curvebook_doc::ErrorBarSpec::default() });

        let mut state = ChangeGraphTypeState::default();
        state.open_for_graph(&gs, &doc);
        assert_eq!(state.source_table_kind, Some(TableKind::Column));
        assert_eq!(state.summary_measure, SummaryMeasure::Median);
        assert_eq!(state.error_bar_metric, ErrorBarMetric::InterquartileRange);

        // Reopening on a graph without bar summary/error bars resets both to defaults.
        let mut fresh = GraphSheet::new_uninitialized_for_data("g-xy", &ds).expect("fresh");
        fresh.spec.series[0].gdo = GraphicalDataObject::BoxAndWhisker {
            whiskers: curvebook_doc::WhiskerMethod::Tukey1_5Iqr,
            fill_color: curvebook_palette::Rgba8::WHITE,
            stroke_color: curvebook_palette::Rgba8::BLACK,
            show_all_points: false,
            show_outliers: true,
        };
        for s in &mut fresh.spec.series {
            s.y_error_bars = None;
        }
        state.open_for_graph(&fresh, &doc);
        assert_eq!(state.summary_measure, SummaryMeasure::Mean);
        assert_eq!(state.error_bar_metric, ErrorBarMetric::ConfidenceInterval95);
        assert!(!state.error_bar_enabled);
        assert_eq!(state.effective_error_bar_metric(), None);
        assert_eq!(ChangeGraphTypeState::default().error_bar_metric, ErrorBarMetric::ConfidenceInterval95);
    }

    #[test]
    fn cb_1917_preserves_pie_histogram_style_and_no_error_bars() {
        let mut doc = ProjectDocument::new("CB-1917").expect("doc");
        let ds_id = SheetId::try_new("d-xy").expect("id");
        let ds = DataSheet::new(
            ds_id.clone(),
            "XY",
            TableArchetype::Xy(curvebook_doc::XyTable::new(curvebook_doc::SubcolumnMode::RawReplicates(1), 1, 3).expect("xy")),
        )
        .expect("ds");
        doc.data_sheets.push(ds.clone());

        // 1. Pie chart stays pie when confirmed unchanged.
        let mut pie = GraphSheet::new_uninitialized_for_data("g-pie", &ds).expect("pie");
        pie.initialized = true;
        pie.spec.kind = GraphKind::PartsOfWhole;
        pie.spec.series[0].gdo = GraphicalDataObject::PartsOfWhole { layout: PartsOfWholeLayout::Pie, show_center_total: false };
        let mut st = ChangeGraphTypeState::default();
        st.open_for_graph(&pie, &doc);
        assert_eq!(st.selected_option_id, "parts.pie");
        let intent = st.commit_intent_for_doc(Some(&doc)).expect("intent");
        assert_eq!(intent.params["option_id"], "parts.pie");
        assert_eq!(intent.params["reset_series_style"], false);

        // 2. Step-outline histogram stays hist.step.
        let mut hist = GraphSheet::new_uninitialized_for_data("g-hist", &ds).expect("hist");
        hist.initialized = true;
        hist.spec.kind = GraphKind::Histogram;
        hist.spec.histogram.cumulative = false;
        hist.spec.histogram.display_style = HistogramDisplayStyle::StepOutline;
        st.open_for_graph(&hist, &doc);
        assert_eq!(st.selected_option_id, "hist.step");

        // 3. Changing graph type on a graph without error bars keeps error_bar_metric = "none".
        let mut xy = GraphSheet::new_uninitialized_for_data("g-xy", &ds).expect("xy");
        xy.initialized = true;
        for s in &mut xy.spec.series {
            s.y_error_bars = None;
        }
        st.open_for_graph(&xy, &doc);
        assert!(!st.error_bar_enabled);
        st.selected_option_id = String::from("xy.scatter_line");
        let intent2 = st.commit_intent_for_doc(Some(&doc)).expect("intent2");
        assert_eq!(intent2.params["error_bar_metric"], "none");
        let mut preview = xy.spec.clone();
        assert!(st.apply_to_spec(&mut preview));
        assert!(preview.series.iter().all(|s| s.y_error_bars.is_none()));
    }

    fn grouped_session(change: impl FnOnce(&mut GraphSheet)) -> (Session, SheetId) {
        let table = curvebook_doc::GroupedTable::new(curvebook_doc::SubcolumnMode::RawReplicates(5), 2, 2).expect("grouped");
        let ds = DataSheet::new("d", "Grouped", TableArchetype::Grouped(table)).expect("ds");
        let mut gs = GraphSheet::new_uninitialized_for_data("g", &ds).expect("gs");
        change(&mut gs);
        let id = gs.id.clone();
        let mut doc = ProjectDocument::new("Grouped").expect("doc");
        doc.data_sheets.push(ds);
        doc.graph_sheets.push(gs);
        (Session::from_document(doc), id)
    }

    /// Confirm the dialog after `edit`, and return the saved graph once the preview is known to match it.
    fn confirm(session: &mut Session, id: &SheetId, edit: impl FnOnce(&mut ChangeGraphTypeState)) -> GraphSpec {
        let mut state = ChangeGraphTypeState::default();
        state.open_for_graph(session.document().graph_sheet(id).expect("graph"), session.document());
        edit(&mut state);
        let mut preview = session.document().graph_sheet(id).expect("graph").spec.clone();
        assert!(state.apply_to_spec(&mut preview));
        let intents = state.commit_intents(session.document());
        assert_eq!(intents.len(), 1);
        session.execute(&intents[0].command_id, intents[0].params.clone()).expect("commit");
        let graph = session.document().graph_sheet(id).expect("graph");
        assert!(graph.initialized);
        assert_eq!(graph.spec, preview, "preview and saved graph differ");
        preview
    }

    #[test]
    fn confirming_a_grouped_dot_plot_unchanged_leaves_it_alone() {
        for initialized in [false, true] {
            for arrangement in [GroupedArrangement::Interleaved, GroupedArrangement::Superimposed, GroupedArrangement::Stacked] {
                let (mut session, id) = grouped_session(|gs| {
                    gs.initialized = initialized;
                    gs.spec.grouped_arrangement = arrangement;
                });
                let before = session.document().graph_sheet(&id).expect("graph").clone();
                assert_eq!(active_graph_type_option_id(&before), "grouped.aligned_dot");
                assert_eq!(confirm(&mut session, &id, |_| {}), before.spec);
            }
        }
    }

    #[test]
    fn editing_only_the_error_bar_or_summary_keeps_the_rest_of_the_series() {
        let (mut session, id) = grouped_session(|gs| {
            gs.spec.series[1].set_custom_color(curvebook_palette::Rgba8::rgb(170, 51, 0));
            gs.spec.series[1].y_error_bars = Some(ErrorBarSpec { stroke_width_pt: Some(2.5), ..ErrorBarSpec::default() });
        });
        let mut want = session.document().graph_sheet(&id).expect("graph").spec.clone();

        for series in &mut want.series {
            let bars = series.y_error_bars.as_mut().expect("bars");
            (bars.metric, bars.small_n) = (ErrorBarMetric::Sem, SmallNErrorBars::Show);
        }
        assert_eq!(confirm(&mut session, &id, |state| state.choose_error_bar(Some(ErrorBarMetric::Sem))), want);

        for series in &mut want.series {
            let GraphicalDataObject::AlignedDotPlot { summary, .. } = &mut series.gdo else { panic!("expected dots, got {:?}", series.gdo) };
            *summary = SummaryMeasure::Median;
        }
        assert_eq!(confirm(&mut session, &id, |state| state.summary_measure = SummaryMeasure::Median), want);

        want.series.iter_mut().for_each(|s| s.y_error_bars = None);
        assert_eq!(confirm(&mut session, &id, |state| state.choose_error_bar(None)), want);
    }

    #[test]
    fn only_an_error_bar_picked_in_the_dialog_counts_as_chosen() {
        let small_n = |spec: &GraphSpec| spec.series.iter().map(|s| s.y_error_bars.map(|eb| eb.small_n)).collect::<Vec<_>>();
        let (mut session, id) = grouped_session(|gs| gs.initialized = true);

        let bars = confirm(&mut session, &id, |state| state.select_option("grouped.interleaved"));
        assert!(bars.series.iter().all(|s| matches!(s.gdo, GraphicalDataObject::BarWithReplicates { .. })));
        assert_eq!(small_n(&bars), [Some(SmallNErrorBars::Omit); 2]);
        let dots = confirm(&mut session, &id, |state| state.select_option("grouped.aligned_dot"));
        assert!(dots.series.iter().all(|s| matches!(s.gdo, GraphicalDataObject::AlignedDotPlot { .. })));
        assert_eq!(small_n(&dots), [Some(SmallNErrorBars::Omit); 2]);

        let ci = Some(ErrorBarMetric::ConfidenceInterval95);
        let picked = confirm(&mut session, &id, |state| state.choose_error_bar(ci));
        assert_eq!(small_n(&picked), [Some(SmallNErrorBars::Show); 2]);
        let kept = confirm(&mut session, &id, |state| state.select_option("grouped.superimposed"));
        assert_eq!(small_n(&kept), [Some(SmallNErrorBars::Show); 2], "the choice survives a change of type");
    }
}
