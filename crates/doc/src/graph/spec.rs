//! Top-level [`GraphSpec`] schema, plot-family sub-specs, deserialization, and default builders.

use curvebook_palette::{MarkerStyle, PaletteId, Rgba8};

use super::annotations::{
    BracketLabelMode, CompactLetterDisplaySpec, GraphAnnotation, LegendSpec, PairwiseBracketSpec, PairwiseDisplayMode,
    deserialize_bounded_annotations,
};
use super::axis::{AspectMode, AxisSpec, CartesianOrientation, CategoricalTickSource, FramePreset, TickLabelFormat};
use super::caption::FigureCaptionSpec;
use super::series::{
    ColorChannelMapping, ErrorBarSpec, GraphicalDataObject, GroupedArrangement, MultivariateGraphEncoding, MultivariatePlotMode, PointStyleOverride,
    ReplicateOverlayStyle, SeriesOffsetSpec, SeriesSpec, SizeChannelMapping, SummaryMeasure, default_gdo_for_archetype, default_marker_shape,
};
use crate::archetypes::{TableArchetype, VariableRole};
use crate::ids::{HookSource, SheetId, SizePt, extract_template_hooks};
use crate::links::DataSheet;
use crate::{default_true, is_default};

/// Explicit X-axis choice for [`DiagnosticPlotKind::ResidualPlot`] (`VP4.4`, `F2.11`).
///
/// Saved/legacy graphs with `None` default to [`Self::FittedValue`] so existing figures remain unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum ResidualPlotXAxis {
    /// Plot residuals against model-fitted / predicted values (`Y_hat`).
    #[default]
    #[serde(alias = "fitted", alias = "fitted_value")]
    FittedValue,
    /// Plot residuals against the observed predictor (`X`).
    #[serde(alias = "predictor", alias = "x")]
    Predictor,
}

/// Explicit residual scale choice for [`DiagnosticPlotKind::ResidualPlot`] (`F2.11`).
///
/// Saved/legacy graphs with `None` default to [`Self::Raw`] so existing figures remain unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum ResidualPlotKind {
    /// Plot raw/unweighted residuals (`y - y_hat`).
    #[default]
    #[serde(alias = "raw")]
    Raw,
    /// Plot objective-weighted residuals (`sqrt(w) * (y - y_hat)`).
    #[serde(alias = "weighted")]
    Weighted,
}

/// Specialized diagnostic plot subtypes (`docs/implementation/graphing-and-layouts.md` §2.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum DiagnosticPlotKind {
    /// Color-mapped 2D matrix of correlation coefficients, expression values, or grouped means.
    #[serde(alias = "heatmap")]
    Heatmap,
    /// Differential effect (`log2` fold change or difference on *X*) vs `-log10(p)` or `-log10(q)` significance on *Y*.
    #[serde(alias = "volcano")]
    Volcano,
    /// Method-comparison difference (or ratio) vs average plot with bias and 95% limits of agreement (Bland & Altman 1986).
    #[serde(alias = "bland_altman")]
    BlandAltman,
    /// Sensitivity (`TPR`) vs `1 - Specificity` (`FPR`) receiver operating characteristic curve with diagonal chance line.
    #[serde(alias = "roc")]
    RocCurve,
    /// Horizontal confidence-interval effect-size / odds-ratio / hazard-ratio plot with null reference line.
    #[serde(alias = "forest")]
    ForestPlot,
    /// Regression residuals vs predicted *Y* or *X* diagnostic scatter plot.
    #[serde(alias = "residuals", alias = "residual_plot")]
    ResidualPlot,
    /// Theoretical normal quantiles vs observed/residual quantiles Q–Q plot with reference line.
    #[serde(alias = "qq", alias = "normal_qq")]
    NormalQqPlot,
    /// Absolute residuals `|r_i|` versus predicted values `Y_hat_i` homoscedasticity diagnostic plot.
    #[serde(alias = "homoscedasticity", alias = "homoscedasticity_plot")]
    HomoscedasticityPlot,
    /// Observed response `Y_i` versus model-predicted `Y_hat_i` calibration scatter plot with identity line.
    #[serde(alias = "actual_vs_predicted", alias = "actual_vs_predicted_plot")]
    ActualVsPredictedPlot,
    /// Regression residuals plotted sequentially against observation row order.
    #[serde(alias = "residual_vs_row", alias = "residual_vs_row_plot")]
    ResidualVsRowPlot,
    /// Tibshirani et al. (2001) Gap statistic `Gap(k) ± s_k` versus cluster count `k`.
    #[serde(alias = "gap_statistic", alias = "gap_statistic_plot")]
    GapStatisticPlot,
    /// Color-mapped symmetric parameter correlation matrix heatmap from GLM, Cox PH, or nonlinear regression.
    #[serde(alias = "parameter_correlation_heatmap", alias = "param_corr_heatmap")]
    ParameterCorrelationHeatmap,
    /// Theoretical lognormal quantiles vs observed positive-data quantiles Q–Q plot with reference line.
    #[serde(alias = "lognormal_qq", alias = "lognormal_qq_plot")]
    LognormalQqPlot,
    /// Standalone hierarchical clustering dendrogram tree with distance axis and optional cut-height line.
    #[serde(alias = "dendrogram", alias = "hierarchical_dendrogram")]
    Dendrogram,
    /// Principal Component Analysis biplot combining observation scores `(PC1, PC2)` and scaled variable loading vectors (Gabriel 1971).
    #[serde(alias = "pca_biplot", alias = "biplot")]
    PcaBiplot,
    /// Gardner–Altman (1986) / Ho et al. (2019) dual-axis estimation plot showing raw group data and
    /// mean/CI alongside a floating right-hand difference axis aligned at Group A's mean = 0.
    #[serde(alias = "estimation", alias = "estimation_plot", alias = "gardner_altman")]
    EstimationPlot,
}

/// Primary visual family of a [`GraphSpec`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum GraphKind {
    /// Continuous *X* vs *Y* scatter, connected line, spline, area, and fitted curve figure.
    #[serde(alias = "xy", alias = "xy_scatter", alias = "scatter", alias = "xy_line", alias = "line", alias = "xy_mean_error")]
    Xy,
    /// One-way categorical group comparison figure (bars, box-and-whiskers, violins, dot plots, before–after lines).
    #[serde(alias = "column", alias = "column_bar", alias = "bar", alias = "column_box", alias = "column_violin", alias = "box", alias = "violin")]
    Column,
    /// Two-way or three-way clustered/stacked/superimposed group figure.
    #[serde(alias = "grouped", alias = "grouped_bar", alias = "grouped_mean_error")]
    Grouped,
    /// Categorical count/proportion bar or stacked bar figure.
    #[serde(alias = "contingency", alias = "contingency_stacked", alias = "contingency_grouped")]
    Contingency,
    /// Pie, donut, or stacked fraction bar chart.
    #[serde(alias = "parts_of_whole", alias = "pie", alias = "donut")]
    PartsOfWhole,
    /// Kaplan–Meier staircase survival curve with censoring ticks, optional Greenwood CIs, and optional number-at-risk table.
    #[serde(alias = "survival", alias = "survival_kaplan_meier", alias = "kaplan_meier")]
    Survival,
    /// Five-channel multivariate bubble scatter or categorical × continuous summary figure.
    #[serde(alias = "multiple_variables", alias = "multivariate", alias = "bubble")]
    MultipleVariables,
    /// Frequency distribution histogram (contiguous bars, XY frequency polygon, cumulative curve, and optional Gaussian overlay).
    #[serde(alias = "histogram", alias = "hist", alias = "frequency_histogram")]
    Histogram,
    /// Specialized statistical or regression diagnostic plot ([`DiagnosticPlotKind`]).
    Diagnostic(DiagnosticPlotKind),
}

/// Visual representation for histogram bins on [`GraphKind::Histogram`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum HistogramDisplayStyle {
    /// Contiguous rectangular histogram bars spanning each bin `[edge_lo, edge_hi]` (default).
    #[default]
    #[serde(alias = "bars", alias = "bar", alias = "histogram_bars")]
    Bars,
    /// Continuous XY frequency polygon connecting `(bin_center, value)` vertices.
    #[serde(alias = "xy_curve", alias = "curve", alias = "polygon", alias = "frequency_polygon")]
    XyCurve,
    /// Unfilled stepped outline tracing bin edges (`step` / skyline histogram).
    #[serde(alias = "step_outline", alias = "step", alias = "outline")]
    StepOutline,
}

/// Horizontal *X*-axis tick alignment policy on [`GraphKind::Histogram`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum HistogramBinAlignment {
    /// Align major *X* tick positions with bin centers (default).
    #[default]
    #[serde(alias = "bin_centers", alias = "centers", alias = "center")]
    BinCenters,
    /// Align major *X* tick positions with bin boundary edges.
    #[serde(alias = "bin_edges", alias = "edges", alias = "edge")]
    BinEdges,
}

/// Multi-dataset layout when plotting two or more histograms on [`GraphKind::Histogram`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum HistogramMultiSeriesMode {
    /// Superimpose translucent series over shared bin edges (default).
    #[default]
    #[serde(alias = "overlay", alias = "superimposed")]
    Overlay,
    /// Partition each bin horizontally into side-by-side dodged bars per dataset.
    #[serde(alias = "side_by_side", alias = "dodged", alias = "grouped")]
    SideBySide,
}

fn default_histogram_bar_alpha() -> f32 {
    0.75
}

/// Configuration for [`GraphKind::Histogram`] display, alignment, cumulative curve, Gaussian overlay, and raw-table binning.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct HistogramSpec {
    /// Visual bin representation (bars, XY frequency polygon curve, or step outline).
    #[serde(default)]
    pub display_style: HistogramDisplayStyle,
    /// *X*-axis tick alignment (bin centers vs. bin boundary edges).
    #[serde(default)]
    pub bin_alignment: HistogramBinAlignment,
    /// When `true`, renders the cumulative distribution (cumulative counts, frequency, or percentages).
    #[serde(default)]
    pub cumulative: bool,
    /// When `true`, draws a smooth fitted Gaussian density or CDF overlay curve over each series.
    #[serde(default)]
    pub show_gaussian_overlay: bool,
    /// Multi-dataset layout policy (`Overlay` vs. `SideBySide`).
    #[serde(default)]
    pub multi_series_mode: HistogramMultiSeriesMode,
    /// Fill opacity in `[0.05, 1.0]` used for histogram bars (default `0.75`).
    #[serde(default = "default_histogram_bar_alpha")]
    pub bar_alpha: f32,
    /// Bin-width rule used when [`GraphKind::Histogram`] is bound directly to a raw [`DataSheet`].
    #[serde(default)]
    pub binning_rule: crate::analysis::FrequencyBinningRule,
    /// Output scale used when [`GraphKind::Histogram`] is bound directly to a raw [`DataSheet`].
    #[serde(default)]
    pub output_mode: crate::analysis::FrequencyOutputMode,
}

impl Default for HistogramSpec {
    fn default() -> Self {
        Self {
            display_style: HistogramDisplayStyle::Bars,
            bin_alignment: HistogramBinAlignment::BinCenters,
            cumulative: false,
            show_gaussian_overlay: false,
            multi_series_mode: HistogramMultiSeriesMode::Overlay,
            bar_alpha: default_histogram_bar_alpha(),
            binning_rule: crate::analysis::FrequencyBinningRule::default(),
            output_mode: crate::analysis::FrequencyOutputMode::default(),
        }
    }
}

/// Source for row labels rendered along the left edge of a heatmap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum HeatmapRowLabelMode {
    /// Display row titles from the source table or clustering labels (default).
    #[default]
    #[serde(alias = "row_titles", alias = "titles")]
    RowTitles,
    /// Display 1-based row indices (`"1"`, `"2"`, ...).
    #[serde(alias = "row_numbers", alias = "numbers")]
    RowNumbers,
    /// Omit row labels.
    #[serde(alias = "none")]
    None,
}

/// Source for column labels rendered along the bottom edge of a heatmap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum HeatmapColumnLabelMode {
    /// Display data-set / variable titles from the source table (default).
    #[default]
    #[serde(alias = "column_titles", alias = "titles")]
    ColumnTitles,
    /// Display spreadsheet column letters (`"A"`, `"B"`, ...).
    #[serde(alias = "column_letters", alias = "letters")]
    ColumnLetters,
    /// Omit column labels.
    #[serde(alias = "none")]
    None,
}

/// Rotation angle preset for heatmap column header labels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum HeatmapColumnLabelAngle {
    /// Horizontal (`0°`) labels below columns (default).
    #[default]
    #[serde(alias = "horizontal_0", alias = "horizontal", alias = "0")]
    Horizontal0,
    /// Angled (`45°`) diagonal labels below columns.
    #[serde(alias = "angled_45", alias = "angled", alias = "45")]
    Angled45,
    /// Vertical (`90°`) rotated labels below columns with dynamic margin reservation.
    #[serde(alias = "vertical_90", alias = "vertical", alias = "90")]
    Vertical90,
}

/// Row/column label display and rotation configuration for diagnostic heatmaps.
#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct HeatmapLabelSpec {
    /// Row label text mode along the vertical axis.
    #[serde(default)]
    pub row_labels: HeatmapRowLabelMode,
    /// Column label text mode along the horizontal axis.
    #[serde(default)]
    pub column_labels: HeatmapColumnLabelMode,
    /// Column label rotation preset.
    #[serde(default)]
    pub column_angle: HeatmapColumnLabelAngle,
    /// Whether to render centered numeric value annotations inside heatmap tiles.
    #[serde(default)]
    pub annotate_cells: bool,
    /// Gap inset in points between adjacent heatmap tiles (`0.0..=12.0`).
    #[serde(default)]
    pub cell_gap_pt: f64,
}

/// Display metric plotted by [`GraphicalDataObject::KaplanMeierStep`] curves and optional
/// survival schedule tables (`R39.24`, `SC-A6.3`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum SurvivalDisplayMetric {
    /// Descending survival percentage (`100%` down toward `0%`; default).
    #[default]
    #[serde(alias = "percent_survival", alias = "survival")]
    PercentSurvival,
    /// Ascending cumulative failure/event percentage (`0%` up toward `100%`, equal to `100 - %Survival`).
    #[serde(alias = "percent_cumulative_event", alias = "cumulative_event", alias = "event")]
    PercentCumulativeEvent,
    /// Descending survival proportion (`1.0` down toward `0.0`).
    #[serde(alias = "fraction_survival", alias = "fraction")]
    FractionSurvival,
    /// Ascending cumulative failure/event proportion (`0.0` up toward `1.0`, equal to `1 - S(t)`).
    #[serde(alias = "fraction_cumulative_event", alias = "cumulative_event_fraction")]
    FractionCumulativeEvent,
}

impl SurvivalDisplayMetric {
    /// `true` when displaying cumulative event / death probability `F(t) = 1 - S(t)`.
    #[must_use]
    pub const fn is_cumulative_event(self) -> bool {
        matches!(self, Self::PercentCumulativeEvent | Self::FractionCumulativeEvent)
    }

    /// `true` when formatted on the `[0, 100]` percent scale rather than `[0, 1]` fraction scale.
    #[must_use]
    pub const fn is_percent(self) -> bool {
        matches!(self, Self::PercentSurvival | Self::PercentCumulativeEvent)
    }

    /// Multiplicative display scale (`100.0` for percent, `1.0` for fraction).
    #[must_use]
    pub const fn scale_factor(self) -> f64 {
        if self.is_percent() { 100.0 } else { 1.0 }
    }

    /// Transform a survival probability `S(t)` in `[0, 1]` into this metric's orientation and scale.
    #[must_use]
    pub fn transform_probability(self, surv: f64) -> f64 {
        let base = if self.is_cumulative_event() { 1.0 - surv } else { surv };
        base * self.scale_factor()
    }

    /// Transform Greenwood SE (`SE(1 - S) == SE(S)`) into this metric's scale.
    #[must_use]
    pub fn transform_se(self, se: f64) -> f64 {
        se * self.scale_factor()
    }

    /// Transform pointwise survival confidence bounds `[lo, hi]` with monotonic inversion under
    /// cumulative event orientation (`[1 - hi, 1 - lo] * scale`).
    #[must_use]
    pub fn transform_ci(self, lo: f64, hi: f64) -> (f64, f64) {
        let s = self.scale_factor();
        if self.is_cumulative_event() { ((1.0 - hi) * s, (1.0 - lo) * s) } else { (lo * s, hi * s) }
    }

    /// Column header for the survival / cumulative-event value in a KM schedule table.
    #[must_use]
    pub const fn schedule_value_header(self) -> &'static str {
        match self {
            Self::FractionSurvival => "Survival",
            Self::PercentSurvival => "Survival (%)",
            Self::FractionCumulativeEvent => "Cumulative event",
            Self::PercentCumulativeEvent => "Cumulative event (%)",
        }
    }

    /// Column header for Greenwood SE in a KM schedule table.
    #[must_use]
    pub const fn schedule_se_header(self) -> &'static str {
        if self.is_percent() { "Greenwood SE (%)" } else { "Greenwood SE" }
    }

    /// Column header for the pointwise confidence interval in a KM schedule table.
    #[must_use]
    pub fn schedule_ci_header(self, confidence_percent: f64) -> String {
        if self.is_percent() { format!("{confidence_percent}% CI (%)") } else { format!("{confidence_percent}% CI") }
    }
}

/// Effect size metric displayed on the contrast axis of [`DiagnosticPlotKind::EstimationPlot`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum EstimationEffectSize {
    /// Raw arithmetic difference `mean(test) - mean(control)` (or two-group `A - B`; default).
    #[default]
    #[serde(alias = "mean_difference", alias = "mean_diff")]
    MeanDifference,
    /// Median difference `median(test) - median(control)` (or Hodges–Lehmann shift when linked).
    #[serde(alias = "median_difference", alias = "median_diff")]
    MedianDifference,
    /// Standardized small-sample bias-corrected Hedges' *g* (unpaired) or `g_z` (paired).
    #[serde(alias = "hedges_g", alias = "hedges")]
    HedgesG,
    /// Nonparametric ordinal dominance statistic Cliff's *delta* in `[-1, 1]` (unpaired only).
    #[serde(alias = "cliffs_delta", alias = "cliff_delta")]
    CliffsDelta,
}

/// Group-pairing layout for [`DiagnosticPlotKind::EstimationPlot`] (Cumming 2012; Ho et al. 2019).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum EstimationComparisonMode {
    /// Two groups use Gardner–Altman layout (or two-panel contrast for standardized effects);
    /// three or more groups use Cumming shared-control layout (default).
    #[default]
    #[serde(alias = "auto", alias = "two_group")]
    Auto,
    /// Column 0 acts as shared control; columns `1..k` are compared against column 0 (`col[j] - col[0]`).
    #[serde(alias = "shared_control")]
    SharedControl,
    /// Matched rows across columns with slope lines; contrasts compare each column against baseline column 0.
    #[serde(alias = "paired_repeated", alias = "paired", alias = "repeated_measures")]
    PairedRepeated,
    /// Adjacent two-group pairs: even columns (`2m`) are control and odd columns (`2m + 1`) are test.
    #[serde(alias = "adjacent_pairs", alias = "two_group_pairs")]
    AdjacentPairs,
}

/// Persisted configuration for [`DiagnosticPlotKind::EstimationPlot`] (Gardner–Altman and Cumming estimation plots).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct EstimationPlotSpec {
    /// Contrast effect size plotted on the floating or independent contrast axis.
    pub effect_size: EstimationEffectSize,
    /// Multi-group comparison topology (`Auto`, `SharedControl`, `PairedRepeated`, or `AdjacentPairs`).
    pub comparison_mode: EstimationComparisonMode,
    /// When `true` (default), renders each bootstrap effect's sampling distribution as a shaded half-violin.
    #[serde(default = "default_true")]
    pub show_bootstrap_curve: bool,
    /// When `true`, connects matched paired observations with slope lines.
    pub paired_lines: bool,
    /// Seeded bootstrap confidence-interval settings (`Bca`/`Percentile`, resample count, RNG seed).
    pub bootstrap: crate::analysis::BootstrapCiSpec,
}

impl Default for EstimationPlotSpec {
    fn default() -> Self {
        Self {
            effect_size: EstimationEffectSize::MeanDifference,
            comparison_mode: EstimationComparisonMode::Auto,
            show_bootstrap_curve: true,
            paired_lines: false,
            bootstrap: crate::analysis::BootstrapCiSpec::default(),
        }
    }
}

/// Automatic feature-labeling strategy for [`DiagnosticPlotKind::Volcano`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum VolcanoLabelMode {
    /// Do not render text labels on plotted points.
    #[serde(alias = "none")]
    None,
    /// Label up to `top_n_labels` significant hits ranked by `label_rank_by` plus any `pinned_labels` (default).
    #[default]
    #[serde(alias = "top_n", alias = "top")]
    TopN,
    /// Label only features explicitly listed in `pinned_labels`.
    #[serde(alias = "pinned_only", alias = "pinned")]
    PinnedOnly,
}

/// Ranking metric for selecting top significant hits on [`DiagnosticPlotKind::Volcano`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum VolcanoLabelRank {
    /// Combined score `-log10(p) * |effect|` favoring extreme fold-change and significance hits (default).
    #[default]
    #[serde(alias = "combined", alias = "score")]
    Combined,
    /// Highest statistical significance (`-log10(p)`).
    #[serde(alias = "significance", alias = "p_value")]
    Significance,
    /// Largest absolute effect magnitude (`|log2FC|` or `|Difference|`).
    #[serde(alias = "effect_size", alias = "fold_change", alias = "fc")]
    EffectSize,
}

/// Rendering mode for dense non-significant (NS) clouds on [`DiagnosticPlotKind::Volcano`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum VolcanoNsRenderMode {
    /// Vector with sub-pixel deduplication up to 2,500 NS points; 300-DPI `RasterImage` cloud above (default).
    #[default]
    #[serde(alias = "auto")]
    Auto,
    /// Always emit vector markers (with `0.5 pt` sub-pixel deduplication on dense clouds).
    #[serde(alias = "vector")]
    Vector,
    /// Always rasterize the NS cloud at 300 DPI while keeping axes, cutoffs, hits, and labels vector.
    #[serde(alias = "raster")]
    Raster,
}

/// Maximum number of auto-selected Top-N hit labels allowed on [`VolcanoSpec`].
pub const MAX_VOLCANO_AUTO_LABELS: u16 = 50;
/// Maximum number of explicit pinned feature labels allowed on [`VolcanoSpec`].
pub const MAX_VOLCANO_PINNED_LABELS: usize = 64;
/// Maximum UTF-8 byte length of a single pinned feature label on [`VolcanoSpec`].
pub const MAX_VOLCANO_PINNED_LABEL_BYTES: usize = 128;

const fn default_volcano_top_n_labels() -> u16 {
    12
}

const fn default_volcano_ns_alpha() -> f32 {
    0.45
}

/// Persisted configuration for [`DiagnosticPlotKind::Volcano`] at screening and omics scale.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct VolcanoSpec {
    /// Natural-unit significance cutoff (`alpha` or `q` in `(0, 1)`); `None` uses linked analysis threshold or `0.05`.
    pub p_threshold: Option<f64>,
    /// Lower (negative) effect-size cutoff (for example `-1.0`); `None` uses `-1.0` for `log2FC` or omits on raw difference.
    pub fc_lower: Option<f64>,
    /// Upper (positive) effect-size cutoff (for example `1.0`); `None` uses `+1.0` for `log2FC` or omits on raw difference.
    pub fc_upper: Option<f64>,
    /// Point-labeling mode (`None`, `TopN`, or `PinnedOnly`).
    pub label_mode: VolcanoLabelMode,
    /// Ranking metric used when `label_mode == VolcanoLabelMode::TopN`.
    pub label_rank_by: VolcanoLabelRank,
    /// Number of top significant hits automatically labeled (`0..=MAX_VOLCANO_AUTO_LABELS`; default `12`).
    #[serde(default = "default_volcano_top_n_labels")]
    pub top_n_labels: u16,
    /// Explicit feature names always labeled when present (`<= MAX_VOLCANO_PINNED_LABELS` entries).
    pub pinned_labels: Vec<String>,
    /// Optional color override for up-regulated hits (defaults to Okabe–Ito vermilion).
    pub up_color: Option<Rgba8>,
    /// Optional color override for down-regulated hits (defaults to Okabe–Ito blue).
    pub down_color: Option<Rgba8>,
    /// Optional color override for non-significant features (defaults to muted slate).
    pub ns_color: Option<Rgba8>,
    /// Opacity in `[0.05, 1.0]` applied to non-significant features (default `0.45`).
    #[serde(default = "default_volcano_ns_alpha")]
    pub ns_alpha: f32,
    /// When `true` (default), appends `(n)` hit counts to `Up`, `Down`, and `NS` legend/corner summaries.
    #[serde(default = "default_true")]
    pub show_hit_counts: bool,
    /// Rendering strategy for dense non-significant point clouds (`Auto`, `Vector`, or `Raster`).
    pub ns_render_mode: VolcanoNsRenderMode,
}

impl Default for VolcanoSpec {
    fn default() -> Self {
        Self {
            p_threshold: None,
            fc_lower: None,
            fc_upper: None,
            label_mode: VolcanoLabelMode::TopN,
            label_rank_by: VolcanoLabelRank::Combined,
            top_n_labels: default_volcano_top_n_labels(),
            pinned_labels: Vec::new(),
            up_color: None,
            down_color: None,
            ns_color: None,
            ns_alpha: default_volcano_ns_alpha(),
            show_hit_counts: true,
            ns_render_mode: VolcanoNsRenderMode::Auto,
        }
    }
}

/// Resolution-independent figure specification compiled by `curvebook-chart`.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct GraphSpec {
    /// Visual graph family (`Xy`, `Column`, `Grouped`, `Contingency`, `PartsOfWhole`, `Survival`, `MultipleVariables`, or `Diagnostic`).
    pub kind: GraphKind,
    /// Primary upstream [`DataSheet`] (or analyzable [`crate::ResultSheet`]) bound to this figure.
    pub primary_source_sheet_id: SheetId,
    /// Default categorical color palette applied to series swatches and style cloning.
    pub palette: PaletteId,
    /// Figure canvas dimensions in typographic points (`width > 0`, `height > 0`).
    pub canvas_size_pt: SizePt,
    /// Solid canvas background fill color; `None` renders a transparent figure background.
    pub paper_fill: Option<Rgba8>,
    /// Main figure title above the plot frame (supports inline `{{info:...}}` and `{{result:...}}` hooks).
    pub title: String,
    /// When `true`, the graph's title was explicitly supplied or renamed by the user and must not
    /// be rewritten automatically when an upstream source sheet is renamed (`PR118-01`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub custom_title: bool,
    /// Axis spine arrangement preset (`OpenL`, `OffsetRangeTufte`, `PlainBoxed`, `DualYSecondaryRight`, or `OriginCrossing`).
    pub frame_preset: FramePreset,
    /// Horizontal *X* axis specification (`1..=3` segments).
    pub x_axis: AxisSpec,
    /// Primary left vertical *Y* axis specification (`1..=3` segments).
    pub y_axis: AxisSpec,
    /// Optional secondary right vertical *Y2* axis specification (used when [`FramePreset::DualYSecondaryRight`] or `bind_to_right_y2` is active); `None` when single-*Y*.
    pub y2_axis: Option<AxisSpec>,
    /// Horizontal cluster layout for `Grouped` and `Contingency` series.
    pub grouped_arrangement: GroupedArrangement,
    /// When `true` on [`GraphKind::Survival`] figures, renders an aligned number-at-risk table beneath the time axis.
    pub survival_number_at_risk: bool,
    /// Ordered plotted data series (`Xy`, `Column`, `Grouped`, `Contingency`, `PartsOfWhole`, `Survival`).
    pub series: Vec<SeriesSpec>,
    /// Five-channel or categorical-summary encoding when `kind == GraphKind::MultipleVariables`; `None` for non-multivariate graphs.
    pub multivariate: Option<MultivariateGraphEncoding>,
    /// Live pairwise comparison brackets bound to upstream statistical [`crate::ResultSheet`]s.
    pub comparisons: Vec<PairwiseBracketSpec>,
    /// Optional Piepho (2004) Compact Letter Display overlay bound to an all-pairwise [`crate::ResultSheet`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compact_letter_display: Option<CompactLetterDisplaySpec>,
    /// Controls whether pairwise significance renders as brackets, CLD letters, or both.
    #[serde(default, skip_serializing_if = "is_default")]
    pub pairwise_display_mode: PairwiseDisplayMode,
    /// Free-placed text boxes, lines/arrows, geometric shapes, embedded result tables, and model equations.
    pub annotations: Vec<GraphAnnotation>,
    /// Per-observation style overrides (`graph.formatSelectedPoints`).
    #[serde(default)]
    pub point_overrides: Vec<PointStyleOverride>,
    /// Legend visibility, position, and border configuration.
    pub legend: LegendSpec,
    /// Horizontal vs vertical bar/plot orientation (`Column` and `Grouped` plots).
    #[serde(default)]
    pub orientation: CartesianOrientation,
    /// When `true`, renders a fixed-effect pooled summary diamond on [`DiagnosticPlotKind::ForestPlot`].
    #[serde(default)]
    pub forest_show_pooled_diamond: bool,
    /// When `true`, retains `(Intercept)` / `Intercept` rows on covariate-regression forest plots.
    #[serde(default)]
    pub forest_include_intercept: bool,
    /// Explicit scale override for [`DiagnosticPlotKind::ForestPlot`] (`Some(true)` = ratio with null line 1, `Some(false)` = difference with null line 0, `None` = auto).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forest_ratio_scale: Option<bool>,
    /// When `true` and `forest_ratio_scale` is unset, an estimate column that names a ratio (`Hazard ratio`)
    /// turns the ratio scale on. Set on new forest plots; absent in older files, which keep their look.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub forest_ratio_from_title: bool,
    /// Explicit X-axis choice for [`DiagnosticPlotKind::ResidualPlot`] (`None` preserves legacy `FittedValue`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub residual_x_axis: Option<ResidualPlotXAxis>,
    /// Explicit residual scale choice for [`DiagnosticPlotKind::ResidualPlot`] (`None` preserves legacy `Raw`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub residual_y_kind: Option<ResidualPlotKind>,
    /// When `true`, dims non-significant contrast-family rows on [`DiagnosticPlotKind::ForestPlot`]
    /// without altering the underlying family or multiplicity adjustment (`R38.38`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub forest_significant_only: bool,
    /// Optional `MultipleComparisons` tab ID to plot when a result publishes multiple contrast
    /// families (for example, factorial ANOVA). `None` selects the first family tab.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forest_family_tab_id: Option<String>,
    /// Row/column header display and rotation settings on [`DiagnosticPlotKind::Heatmap`].
    #[serde(default)]
    pub heatmap_labels: HeatmapLabelSpec,
    /// Display, alignment, cumulative, Gaussian overlay, and raw-table binning configuration on [`GraphKind::Histogram`].
    #[serde(default)]
    pub histogram: HistogramSpec,
    /// Configuration for [`DiagnosticPlotKind::EstimationPlot`] (effect size, comparison mode, bootstrap curve, and paired lines).
    #[serde(default, skip_serializing_if = "is_default")]
    pub estimation: EstimationPlotSpec,
    /// Configuration for [`DiagnosticPlotKind::Volcano`] (natural cutoffs, non-overlapping hit labels, colors, and omics-scale NS rendering).
    #[serde(default, skip_serializing_if = "is_default")]
    pub volcano: VolcanoSpec,
    /// Figure-style profile and graph-level role overrides (`F2.1`, `F2.7`, `F2.11`, `R24.4a`).
    #[serde(default)]
    pub figure_style: crate::figure_style::FigureStyle,
    /// When `true`, suppresses rendering excluded numeric observations as open grey marks under `UnifiedV1` (`F4.3`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hide_excluded_points: bool,
    /// Per-graph dismissed advisory `ChartWarning` codes (`F5.10`, `FD11`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dismissed_advisories: Vec<String>,
    /// Optional rule describing how attached comparison brackets were selected (for example
    /// `"significant only"` or `"author-picked pairs"`), surfaced in subset disclosures (`R38.13`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comparison_selection_rule: Option<String>,
    /// Plot-box aspect ratio constraint (`Auto`, `DataAspect`, or `Fixed(ratio)`).
    #[serde(default, skip_serializing_if = "is_default")]
    pub aspect_mode: AspectMode,
    /// Point-count threshold above which dense scatter/marker layers are marked for selective
    /// rasterization during vector export (`PDF`/`SVG`), keeping axes, ticks, text, and fitted
    /// curves pure vector (`None` uses the automatic default threshold of `5,000` points under
    /// `UnifiedV1` and stays off under `LegacyV1`; `Some(0)` explicitly disables it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rasterize_dense_scatter_threshold: Option<usize>,
    /// Optional typed, source-bound live figure caption with preserved author prose, overridden
    /// facts, and review state (`R38.9`). `None` regenerates automatic factual clauses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption: Option<FigureCaptionSpec>,
}

/// Return `true` only when `archetype` is a `MultipleVariables` study-level meta-analysis table
/// whose numeric columns explicitly encode `(Estimate, Lower, Upper)` confidence bounds rather
/// than heterogeneous regression covariates (`GAP-02-04`).
fn is_meta_analysis_forest_table(archetype: &TableArchetype) -> bool {
    let TableArchetype::MultipleVariables(mv) = archetype else {
        return false;
    };
    let num_titles: Vec<String> = mv
        .variables
        .iter()
        .filter(|v| v.role != VariableRole::Label && v.role != VariableRole::Categorical)
        .map(|v| v.title.trim().to_ascii_lowercase())
        .collect();
    let (Some(lo_title), Some(hi_title)) = (num_titles.get(1), num_titles.get(2)) else {
        return false;
    };
    let has_lower = |s: &str| s.contains("lower") || s.contains("lcl") || s == "lo" || s.ends_with("_lo") || s.ends_with(" lo");
    let has_upper = |s: &str| s.contains("upper") || s.contains("ucl") || s == "hi" || s.ends_with("_hi") || s.ends_with(" hi");
    has_lower(lo_title) && has_upper(hi_title)
}

impl GraphSpec {
    /// Return `true` when `slot` on this graph is a continuous axis eligible for an [`crate::AxisLinkGroup`] (`F5.3`).
    #[must_use]
    pub fn axis_is_linkable(&self, slot: crate::project::AxisSlot) -> bool {
        use crate::project::AxisSlot;
        match self.kind {
            GraphKind::Xy | GraphKind::Survival | GraphKind::Histogram => true,
            GraphKind::Column | GraphKind::Grouped | GraphKind::Contingency => matches!(slot, AxisSlot::Y),
            GraphKind::PartsOfWhole => false,
            GraphKind::MultipleVariables => match slot {
                AxisSlot::Y => true,
                AxisSlot::X => !matches!(self.multivariate.as_ref().map(|m| &m.plot_mode), Some(MultivariatePlotMode::CategoricalSummary { .. })),
            },
            GraphKind::Diagnostic(diag) => match diag {
                DiagnosticPlotKind::Heatmap | DiagnosticPlotKind::ParameterCorrelationHeatmap | DiagnosticPlotKind::Dendrogram => false,
                DiagnosticPlotKind::ForestPlot => matches!(slot, AxisSlot::X),
                DiagnosticPlotKind::EstimationPlot => matches!(slot, AxisSlot::Y),
                DiagnosticPlotKind::Volcano
                | DiagnosticPlotKind::BlandAltman
                | DiagnosticPlotKind::RocCurve
                | DiagnosticPlotKind::ResidualPlot
                | DiagnosticPlotKind::NormalQqPlot
                | DiagnosticPlotKind::HomoscedasticityPlot
                | DiagnosticPlotKind::ActualVsPredictedPlot
                | DiagnosticPlotKind::ResidualVsRowPlot
                | DiagnosticPlotKind::GapStatisticPlot
                | DiagnosticPlotKind::LognormalQqPlot
                | DiagnosticPlotKind::PcaBiplot => true,
            },
        }
    }

    /// Borrow the [`AxisSpec`] corresponding to `slot`.
    #[must_use]
    pub const fn axis_for_slot(&self, slot: crate::project::AxisSlot) -> &AxisSpec {
        match slot {
            crate::project::AxisSlot::X => &self.x_axis,
            crate::project::AxisSlot::Y => &self.y_axis,
        }
    }

    /// Mutably borrow the [`AxisSpec`] corresponding to `slot`.
    pub fn axis_for_slot_mut(&mut self, slot: crate::project::AxisSlot) -> &mut AxisSpec {
        match slot {
            crate::project::AxisSlot::X => &mut self.x_axis,
            crate::project::AxisSlot::Y => &mut self.y_axis,
        }
    }

    /// Turn a Column or Grouped graph, moving the category axis and the value axis with their titles,
    /// scales and limits to the other side of the plot. Tick-label angles belong to the side and stay.
    ///
    /// Graphs turned by v0.3.0 kept their axes in place. Their category labels are still on the axis
    /// they return to, so turning such a graph back leaves the axes alone.
    pub fn turn_to_orientation(&mut self, orientation: CartesianOrientation) {
        if self.orientation == orientation {
            return;
        }
        self.orientation = orientation;
        if !matches!(self.kind, GraphKind::Column | GraphKind::Grouped) {
            return;
        }
        let is_category = |axis: &AxisSpec| matches!(axis.tick_format, TickLabelFormat::Categorical(_));
        let (new_category_axis, other_axis) =
            if orientation == CartesianOrientation::Horizontal { (&self.y_axis, &self.x_axis) } else { (&self.x_axis, &self.y_axis) };
        if is_category(new_category_axis) && !is_category(other_axis) {
            return;
        }
        std::mem::swap(&mut self.x_axis, &mut self.y_axis);
        std::mem::swap(&mut self.x_axis.tick_angle_deg, &mut self.y_axis.tick_angle_deg);
    }

    /// Synthesize the canonical default [`GraphSpec`] for a newly created [`DataSheet`], honoring
    /// `TableArchetype` and `ColumnDesignHint` (`docs/implementation/data-tables-and-transforms.md` §2.2 &
    /// `docs/implementation/graphing-and-layouts.md` §2).
    #[must_use]
    pub fn default_for_data_sheet(sheet: &DataSheet) -> Self {
        let palette = PaletteId::default();
        let kind = match &sheet.archetype {
            TableArchetype::Xy(_) => GraphKind::Xy,
            TableArchetype::Column(_) | TableArchetype::Nested(_) => GraphKind::Column,
            TableArchetype::Grouped(_) => GraphKind::Grouped,
            TableArchetype::Contingency(_) => GraphKind::Contingency,
            TableArchetype::PartsOfWhole(_) => GraphKind::PartsOfWhole,
            TableArchetype::Survival(_) => GraphKind::Survival,
            TableArchetype::MultipleVariables(_) => GraphKind::MultipleVariables,
        };

        let cols = sheet.archetype.column_count();
        let mut series = Vec::with_capacity(cols);
        for idx in 0..cols {
            let color = palette.color_at(idx);
            let shape = default_marker_shape(idx);
            let marker = MarkerStyle { shape, fill_color: color, stroke_color: color, ..MarkerStyle::default() };
            let gdo = default_gdo_for_archetype(&sheet.archetype, color, marker);
            let y_error_bars = match &sheet.archetype {
                TableArchetype::Xy(_) | TableArchetype::Column(_) | TableArchetype::Grouped(_) | TableArchetype::Nested(_) => {
                    Some(ErrorBarSpec::default())
                }
                _ => None,
            };
            series.push(SeriesSpec {
                source_sheet_id: sheet.id.clone(),
                data_set_index: idx,
                legend_label: None,
                bind_to_right_y2: false,
                gdo,
                y_error_bars,
                x_error_bars: None,
                regression_overlay: None,
                offset: SeriesOffsetSpec::default(),
                bar_width_override_pt: None,
                show_raw_data: true,
                direct_label_offset_pt: None,
                palette_slot: Some(idx),
                fill_pattern: curvebook_palette::FillPattern::Solid,
                style_overrides: super::series::SeriesStyleOverrideFlags::default(),
                violin_show_all_points: false,
            });
        }

        let x_axis = match &sheet.archetype {
            TableArchetype::Column(_) | TableArchetype::Nested(_) => {
                let mut ax = AxisSpec::linear("");
                ax.tick_format = TickLabelFormat::Categorical(CategoricalTickSource::ColumnTitles);
                ax
            }
            TableArchetype::Grouped(g) => {
                let mut ax = AxisSpec::linear(g.row_factor_title.clone());
                ax.tick_format = TickLabelFormat::Categorical(CategoricalTickSource::RowTitles);
                ax
            }
            TableArchetype::Xy(xy) => AxisSpec::linear(xy.x_title.clone()),
            TableArchetype::Survival(s) => AxisSpec::linear(s.time_title.clone()),
            _ => AxisSpec::linear("X"),
        };

        let multivariate = match &sheet.archetype {
            TableArchetype::MultipleVariables(mv) if mv.variables.len() >= 2 => {
                let first_cat = mv.variables.iter().position(|v| v.role == VariableRole::Categorical);
                let first_cont = mv
                    .variables
                    .iter()
                    .position(|v| v.role == VariableRole::Continuous)
                    .or_else(|| mv.variables.iter().position(|v| v.role == VariableRole::Calculated));
                let cont_count = mv.variables.iter().filter(|v| matches!(v.role, VariableRole::Continuous | VariableRole::Calculated)).count();
                let (plot_mode, x_column, y_column) = match (first_cat, first_cont) {
                    (Some(cat_col), Some(cont_col)) if cont_count <= 1 => (
                        MultivariatePlotMode::CategoricalSummary {
                            gdo: GraphicalDataObject::BarWithReplicates {
                                summary: SummaryMeasure::Mean,
                                fill_color: palette.color_at(0),
                                border_color: Rgba8::BLACK,
                                border_width_pt: 0.75,
                                replicate_overlay: Some(ReplicateOverlayStyle::DeterministicBeeswarm),
                            },
                            y_error_bars: Some(ErrorBarSpec::default()),
                        },
                        cat_col,
                        cont_col,
                    ),
                    (Some(cat_col), Some(cont_col)) => (MultivariatePlotMode::default(), cat_col, cont_col),
                    _ => (MultivariatePlotMode::default(), 0, 1),
                };
                Some(MultivariateGraphEncoding {
                    plot_mode,
                    x_column,
                    y_column,
                    color: ColorChannelMapping::Constant(palette.color_at(0)),
                    size: SizeChannelMapping::Constant { radius_pt: 5.0 },
                    label_column: None,
                    x_level_order_override: None,
                    show_convex_hulls: false,
                    show_confidence_ellipses: false,
                })
            }
            _ => None,
        };

        Self {
            kind,
            primary_source_sheet_id: sheet.id.clone(),
            palette,
            canvas_size_pt: SizePt::new(252.0, 180.0),
            paper_fill: Some(Rgba8::WHITE),
            title: String::new(),
            frame_preset: FramePreset::OpenL,
            x_axis,
            y_axis: AxisSpec::linear("Y"),
            y2_axis: None,
            grouped_arrangement: GroupedArrangement::Interleaved,
            survival_number_at_risk: matches!(sheet.archetype, TableArchetype::Survival(_)),
            series,
            multivariate,
            comparisons: Vec::new(),
            compact_letter_display: None,
            pairwise_display_mode: PairwiseDisplayMode::default(),
            annotations: Vec::new(),
            point_overrides: Vec::new(),
            legend: LegendSpec::default(),
            orientation: CartesianOrientation::Vertical,
            forest_show_pooled_diamond: is_meta_analysis_forest_table(&sheet.archetype),
            forest_include_intercept: false,
            forest_ratio_scale: None,
            forest_ratio_from_title: false,
            residual_x_axis: None,
            residual_y_kind: None,
            forest_significant_only: false,
            forest_family_tab_id: None,
            heatmap_labels: HeatmapLabelSpec::default(),
            histogram: HistogramSpec::default(),
            estimation: EstimationPlotSpec::default(),
            volcano: VolcanoSpec::default(),
            figure_style: crate::figure_style::FigureStyle::unified_v1(),
            hide_excluded_points: false,
            custom_title: false,
            dismissed_advisories: Vec::new(),
            comparison_selection_rule: None,
            aspect_mode: AspectMode::Auto,
            rasterize_dense_scatter_threshold: None,
            caption: None,
        }
    }

    /// Look up the effective per-point override for `(series_index, point_index)`, if present.
    #[must_use]
    pub fn point_override(&self, series_index: usize, point_index: usize) -> Option<&PointStyleOverride> {
        self.point_override_with_subcol(series_index, point_index, None)
    }

    /// Look up the effective per-point override for `(series_index, point_index)` and optional replicate `subcol`.
    ///
    /// When `subcol` is `Some(sc)`, an exact replicate match (`ov.subcol == Some(sc)`) takes precedence
    /// over a whole-point override (`ov.subcol.is_none()`).
    #[must_use]
    pub fn point_override_with_subcol(&self, series_index: usize, point_index: usize, subcol: Option<usize>) -> Option<&PointStyleOverride> {
        if let Some(sc) = subcol
            && let Some(exact) =
                self.point_overrides.iter().rfind(|ov| ov.series_index == series_index && ov.point_index == point_index && ov.subcol == Some(sc))
        {
            return Some(exact);
        }
        self.point_overrides.iter().rfind(|ov| ov.series_index == series_index && ov.point_index == point_index && ov.subcol.is_none())
    }
}

impl<'de> serde::Deserialize<'de> for GraphSpec {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(serde::Deserialize)]
        struct RawGraphSpec {
            kind: GraphKind,
            primary_source_sheet_id: SheetId,
            palette: PaletteId,
            canvas_size_pt: SizePt,
            paper_fill: Option<Rgba8>,
            title: String,
            #[serde(default)]
            custom_title: bool,
            frame_preset: FramePreset,
            x_axis: AxisSpec,
            y_axis: AxisSpec,
            y2_axis: Option<AxisSpec>,
            #[serde(default)]
            grouped_arrangement: GroupedArrangement,
            #[serde(default)]
            survival_number_at_risk: bool,
            series: Vec<SeriesSpec>,
            #[serde(default)]
            multivariate: Option<MultivariateGraphEncoding>,
            #[serde(default)]
            comparisons: Vec<PairwiseBracketSpec>,
            #[serde(default)]
            compact_letter_display: Option<CompactLetterDisplaySpec>,
            #[serde(default)]
            pairwise_display_mode: PairwiseDisplayMode,
            #[serde(default, deserialize_with = "deserialize_bounded_annotations")]
            annotations: Vec<GraphAnnotation>,
            #[serde(default)]
            point_overrides: Vec<PointStyleOverride>,
            legend: LegendSpec,
            #[serde(default)]
            orientation: CartesianOrientation,
            #[serde(default)]
            forest_show_pooled_diamond: bool,
            #[serde(default)]
            forest_include_intercept: bool,
            #[serde(default)]
            forest_ratio_scale: Option<bool>,
            #[serde(default)]
            forest_ratio_from_title: bool,
            #[serde(default)]
            residual_x_axis: Option<ResidualPlotXAxis>,
            #[serde(default)]
            residual_y_kind: Option<ResidualPlotKind>,
            #[serde(default)]
            forest_significant_only: bool,
            #[serde(default)]
            forest_family_tab_id: Option<String>,
            #[serde(default)]
            heatmap_labels: HeatmapLabelSpec,
            #[serde(default)]
            histogram: HistogramSpec,
            /// Legacy read-only fallback; `estimation.paired_lines` is the single source of truth.
            #[serde(default)]
            estimation_paired_lines: Option<bool>,
            #[serde(default)]
            estimation: EstimationPlotSpec,
            #[serde(default)]
            volcano: VolcanoSpec,
            #[serde(default)]
            figure_style: crate::figure_style::FigureStyle,
            #[serde(default)]
            hide_excluded_points: bool,
            #[serde(default)]
            dismissed_advisories: Vec<String>,
            #[serde(default)]
            comparison_selection_rule: Option<String>,
            #[serde(default)]
            aspect_mode: AspectMode,
            #[serde(default)]
            rasterize_dense_scatter_threshold: Option<usize>,
            #[serde(default)]
            caption: Option<FigureCaptionSpec>,
        }

        let mut raw = RawGraphSpec::deserialize(deserializer)?;
        if raw.estimation_paired_lines == Some(true) {
            raw.estimation.paired_lines = true;
        }
        let spec = Self {
            kind: raw.kind,
            primary_source_sheet_id: raw.primary_source_sheet_id,
            palette: raw.palette,
            canvas_size_pt: raw.canvas_size_pt,
            paper_fill: raw.paper_fill,
            title: raw.title,
            custom_title: raw.custom_title,
            frame_preset: raw.frame_preset,
            x_axis: raw.x_axis,
            y_axis: raw.y_axis,
            y2_axis: raw.y2_axis,
            grouped_arrangement: raw.grouped_arrangement,
            survival_number_at_risk: raw.survival_number_at_risk,
            series: raw.series,
            multivariate: raw.multivariate,
            comparisons: raw.comparisons,
            compact_letter_display: raw.compact_letter_display,
            pairwise_display_mode: raw.pairwise_display_mode,
            annotations: raw.annotations,
            point_overrides: raw.point_overrides,
            legend: raw.legend,
            orientation: raw.orientation,
            forest_show_pooled_diamond: raw.forest_show_pooled_diamond,
            forest_include_intercept: raw.forest_include_intercept,
            forest_ratio_scale: raw.forest_ratio_scale,
            forest_ratio_from_title: raw.forest_ratio_from_title,
            residual_x_axis: raw.residual_x_axis,
            residual_y_kind: raw.residual_y_kind,
            forest_significant_only: raw.forest_significant_only,
            forest_family_tab_id: raw.forest_family_tab_id,
            heatmap_labels: raw.heatmap_labels,
            histogram: raw.histogram,
            estimation: raw.estimation,
            volcano: raw.volcano,
            figure_style: raw.figure_style,
            hide_excluded_points: raw.hide_excluded_points,
            dismissed_advisories: raw.dismissed_advisories,
            comparison_selection_rule: raw.comparison_selection_rule,
            aspect_mode: raw.aspect_mode,
            rasterize_dense_scatter_threshold: raw.rasterize_dense_scatter_threshold,
            caption: raw.caption,
        };
        spec.validate_geometry_and_bounds().map_err(serde::de::Error::custom)?;
        Ok(spec)
    }
}

impl GraphSpec {
    /// Visit every hookable text field on this [`GraphSpec`].
    pub fn visit_text_fields(&self, mut f: impl FnMut(&str)) {
        f(&self.title);
        for axis in [&self.x_axis, &self.y_axis].into_iter().chain(self.y2_axis.as_ref()) {
            f(&axis.title);
            for tick in &axis.additional_ticks {
                if let Some(label) = &tick.label {
                    f(label);
                }
            }
            for thr in &axis.thresholds {
                if let Some(label) = &thr.label {
                    f(label);
                }
            }
        }
        for series in &self.series {
            if let Some(label) = &series.legend_label {
                f(label);
            }
        }
        for cmp in &self.comparisons {
            if let BracketLabelMode::Custom(label) = &cmp.label_mode {
                f(label);
            }
        }
        for ann in &self.annotations {
            if let GraphAnnotation::TextBox { markdown, .. } = ann {
                f(markdown);
            }
        }
    }

    /// Visit every hookable text field on this [`GraphSpec`] mutably.
    pub fn visit_text_fields_mut(&mut self, mut f: impl FnMut(&mut String)) {
        f(&mut self.title);
        for axis in [&mut self.x_axis, &mut self.y_axis].into_iter().chain(self.y2_axis.as_mut()) {
            f(&mut axis.title);
            for tick in &mut axis.additional_ticks {
                if let Some(ref mut label) = tick.label {
                    f(label);
                }
            }
            for thr in &mut axis.thresholds {
                if let Some(ref mut label) = thr.label {
                    f(label);
                }
            }
        }
        for series in &mut self.series {
            if let Some(ref mut label) = series.legend_label {
                f(label);
            }
        }
        for cmp in &mut self.comparisons {
            if let BracketLabelMode::Custom(ref mut label) = cmp.label_mode {
                f(label);
            }
        }
        for ann in &mut self.annotations {
            if let GraphAnnotation::TextBox { markdown, .. } = ann {
                f(markdown);
            }
        }
    }

    /// Collect all inline template hooks (`{{info:...}}`, `{{result:...}}`) referenced in titles and text annotations.
    #[must_use]
    pub fn inline_hooks(&self) -> Vec<HookSource> {
        let mut hooks = Vec::new();
        self.visit_text_fields(|text| hooks.extend(extract_template_hooks(text)));
        hooks
    }

    /// Update any multivariate `x_level_order_override` or categorical colour `level_order_override`
    /// bound to `(source_sheet_id, col_idx)` when categorical levels are recoded.
    pub fn recode_variable_levels(&mut self, source_sheet_id: &SheetId, col_idx: usize, mappings: &[(String, String)]) {
        if self.primary_source_sheet_id != *source_sheet_id || mappings.is_empty() {
            return;
        }
        let Some(enc) = &mut self.multivariate else {
            return;
        };
        if enc.x_column == col_idx
            && let Some(ov) = &mut enc.x_level_order_override
        {
            ov.recode_levels(mappings);
        }
        if let ColorChannelMapping::Categorical { column, level_order_override: Some(ov), .. } = &mut enc.color
            && *column == col_idx
        {
            ov.recode_levels(mappings);
        }
    }
}
