//! Schematic graph-type thumbnail glyph identifiers shared by `ui-kit` icon registries and
//! `ui-egui`'s `Change Graph Type` chooser.

use serde::{Deserialize, Serialize};

/// Thumbnail glyph kind rendered in the first-visit `Change Graph Type` chooser and inline gallery.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ThumbnailGlyphKind {
    Scatter,
    ScatterLine,
    BarReplicates,
    BeforeAfter,
    BoxWhisker,
    Violin,
    Raincloud,
    AlignedDot,
    GroupedAlignedDot,
    GroupedInterleaved,
    StackedBar,
    GroupedSuperimposed,
    KaplanMeier,
    Donut,
    BubbleScatter,
    Heatmap,
    Volcano,
    BlandAltman,
    RocCurve,
    ForestPlot,
    ResidualPlot,
    NormalQqPlot,
    LognormalQqPlot,
    Histogram,
    CumulativeFrequency,
    Dendrogram,
    PcaBiplot,
    EstimationPlot,
}
