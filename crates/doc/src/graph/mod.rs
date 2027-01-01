//! Declarative `GraphSpec` and `GraphSheet` schemas: graphical data objects (GDOs), nonlinear and
//! discontinuous 1–3 segment axes, dashed/solid error bars, five-channel `MultipleVariables`
//! bubble/categorical encodings, live pairwise significance brackets, and style cloning
//! (`docs/implementation/graphing-and-layouts.md` §1–§5).

mod annotations;
mod axis;
mod caption;
pub(crate) use caption::figure_caption_spec_schema;
mod series;
mod sheet;
mod spec;
mod style;
#[cfg(test)]
mod tests;
mod validation;

pub use annotations::{
    AnnotationShapeKind, BracketLabelMode, BracketStyle, CldOrdering, CompactLetterDisplaySpec, ComparedCell, EmbeddedTableStyle,
    EquationDisplayMode, GraphAnnotation, LegendMode, LegendSpec, MAX_GRAPH_ANNOTATIONS, PairwiseBracketSpec, PairwiseDisplayMode,
};
pub(crate) use axis::axis_segment_schema;
pub use axis::{
    AdditionalTick, AspectMode, AxisScale, AxisSegment, AxisSpec, AxisThreshold, BreakOrnament, CartesianOrientation, CategoricalTickSource,
    FramePreset, GraphAxisScale, LogitDomain, TickDirection, TickLabelFormat,
};
pub use caption::{
    CaptionAxisSlot, CaptionBindingTarget, CaptionSpan, CaptionSpanKind, CaptionSpanReviewState, FigureCaptionSpec, MAX_CAPTION_SPANS,
};
pub use curvebook_palette::FillPattern;
pub use series::{
    AreaFillSpec, ColorChannelMapping, ColorScale, ConnectingLineStyle, ErrorBarDirection, ErrorBarMetric, ErrorBarSpec, GraphicalDataObject,
    GroupedArrangement, LineConnectionKind, MultivariateGraphEncoding, MultivariatePlotMode, PartsOfWholeLayout, PointStyleOverride,
    RegressionOverlaySpec, ReplicateLineMode, ReplicateOverlayStyle, SMALL_N_ERROR_BAR_LIMIT, SeriesOffsetSpec, SeriesSpec, SeriesStyleOverrideFlags,
    SizeChannelMapping, SmallNErrorBars, SummaryMeasure, WhiskerMethod, default_marker_shape,
};
pub use sheet::GraphSheet;
pub(crate) use sheet::RawGraphSheet;
pub use spec::{
    DiagnosticPlotKind, EstimationComparisonMode, EstimationEffectSize, EstimationPlotSpec, GraphKind, GraphSpec, HeatmapColumnLabelAngle,
    HeatmapColumnLabelMode, HeatmapLabelSpec, HeatmapRowLabelMode, HistogramBinAlignment, HistogramDisplayStyle, HistogramMultiSeriesMode,
    HistogramSpec, MAX_VOLCANO_AUTO_LABELS, MAX_VOLCANO_PINNED_LABEL_BYTES, MAX_VOLCANO_PINNED_LABELS, ResidualPlotKind, ResidualPlotXAxis,
    SurvivalDisplayMetric, VolcanoLabelMode, VolcanoLabelRank, VolcanoNsRenderMode, VolcanoSpec,
};
pub use style::{ApplyStyleOutcome, StyleCopyGroups};
pub(crate) use style::{apply_figure_style_roles, donor_y_error_bars, is_pure_numeric_tick_format};
