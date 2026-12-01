//! `Change Graph Type` thumbnail gallery catalog and dialog state machine.
//!
//! Preset definitions (graph kind, supported source tables, grouped arrangement,
//! histogram settings, and series defaults) live in [`curvebook_engine::graph_presets`];
//! this module supplies only desktop labels, subtitles, thumbnails, and dialog state.

use curvebook_doc::{
    ColumnDesignHint, DataSheet, ErrorBarMetric, GraphKind, GraphSheet, GraphSpec, GraphicalDataObject, ProjectDocument, SheetId, SummaryMeasure,
    SurvivalDisplayMetric, TableArchetype, TableKind,
};
use curvebook_engine::graph_presets::{GraphPresetOptions, apply_graph_preset, find_graph_preset, preset_by_id};
use curvebook_tools::ToolCommandIntent;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::edit_params::default_true_flag;

// ============================================================================
// Change Graph Type Gallery, Format Graph, Format Axes, Brackets, Bubble, Clone Style, Layout
// ============================================================================

/// Thumbnail glyph kind rendered in the first-visit `Change Graph Type` chooser.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ThumbnailGlyphKind {
    Scatter,
    ScatterLine,
    BarReplicates,
    BeforeAfter,
    BoxWhisker,
    Violin,
    AlignedDot,
    GroupedInterleaved,
    StackedBar,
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
    Dendrogram,
    PcaBiplot,
    EstimationPlot,
}

/// Entry in the `Change Graph Type` schematic thumbnail chooser.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GraphTypeOption {
    pub id: &'static str,
    pub label: &'static str,
    pub subtitle: &'static str,
    pub graph_kind: GraphKind,
    pub thumbnail: ThumbnailGlyphKind,
    pub compatible_tables: &'static [TableKind],
}

const fn option_from_preset(preset_id: &'static str, label: &'static str, subtitle: &'static str, thumbnail: ThumbnailGlyphKind) -> GraphTypeOption {
    match preset_by_id(preset_id) {
        Some(p) => GraphTypeOption { id: p.id, label, subtitle, graph_kind: p.graph_kind, thumbnail, compatible_tables: p.compatible_tables },
        None => GraphTypeOption { id: preset_id, label, subtitle, graph_kind: GraphKind::Xy, thumbnail, compatible_tables: &[] },
    }
}

pub const GRAPH_TYPE_OPTIONS: &[GraphTypeOption] = &[
    option_from_preset(
        "xy.scatter",
        "XY Scatter (Points Only)",
        "Individual replicate markers or Mean +/- SD error bars",
        ThumbnailGlyphKind::Scatter,
    ),
    option_from_preset(
        "xy.scatter_line",
        "XY Points + Connecting Lines",
        "Point-to-point or spline curve connecting series points",
        ThumbnailGlyphKind::ScatterLine,
    ),
    option_from_preset(
        "col.bar_replicates",
        "Bar with Individual Points",
        "Mean/Median bar + deterministic beeswarm replicate overlay",
        ThumbnailGlyphKind::BarReplicates,
    ),
    option_from_preset(
        "col.before_after",
        "Before-After Paired Lines",
        "Connect matched subjects across paired conditions",
        ThumbnailGlyphKind::BeforeAfter,
    ),
    option_from_preset(
        "col.box_whisker",
        "Box and Whiskers (Tukey / Min-Max)",
        "Median, IQR box, Tukey whiskers, and outlier points",
        ThumbnailGlyphKind::BoxWhisker,
    ),
    option_from_preset("col.violin", "Violin Plot", "Kernel density contour clipped to observed data range", ThumbnailGlyphKind::Violin),
    option_from_preset(
        "col.raincloud",
        "Raincloud Plot (Half-Violin + Points)",
        "Half-violin kernel density with aligned individual replicate points",
        ThumbnailGlyphKind::Violin,
    ),
    option_from_preset(
        "col.aligned_dot",
        "Scatter Dot Plot + Crossbar",
        "Beeswarm or aligned points with Mean/Median summary line",
        ThumbnailGlyphKind::AlignedDot,
    ),
    option_from_preset(
        "hist.bars",
        "Histogram (Frequency Bars)",
        "Contiguous frequency bars with optional Gaussian density overlay",
        ThumbnailGlyphKind::Histogram,
    ),
    option_from_preset(
        "hist.cumulative",
        "Cumulative Frequency Curve",
        "Empirical cumulative distribution curve across uniform bins",
        ThumbnailGlyphKind::ScatterLine,
    ),
    option_from_preset(
        "grouped.interleaved",
        "Grouped Interleaved Bars",
        "Clustered bars across Row Factor levels with error bars",
        ThumbnailGlyphKind::GroupedInterleaved,
    ),
    option_from_preset(
        "grouped.stacked",
        "Grouped / Contingency Stacked",
        "Stacked component bars across categorical rows",
        ThumbnailGlyphKind::StackedBar,
    ),
    option_from_preset(
        "grouped.superimposed",
        "Grouped Superimposed",
        "Overlaid series across Row Factor levels for direct comparison",
        ThumbnailGlyphKind::GroupedInterleaved,
    ),
    option_from_preset(
        "survival.km",
        "Kaplan-Meier Survival Curve",
        "Step survival function with censoring ticks & Greenwood CIs",
        ThumbnailGlyphKind::KaplanMeier,
    ),
    option_from_preset(
        "parts.donut",
        "Donut / Pie Parts of Whole",
        "Proportional pie, donut with center total, or stacked bar",
        ThumbnailGlyphKind::Donut,
    ),
    option_from_preset(
        "mv.bubble",
        "Bubble Plot (5-Channel Multivariate)",
        "Map X, Y, Color (categorical/continuous), Size, and Label",
        ThumbnailGlyphKind::BubbleScatter,
    ),
    option_from_preset("diag.heatmap", "Heatmap (2D Matrix)", "Perceptual Viridis / Cividis / Diverging tile grid", ThumbnailGlyphKind::Heatmap),
    option_from_preset("diag.volcano", "Volcano Plot", "Log2 fold change vs -log10(q) with dual threshold cutoffs", ThumbnailGlyphKind::Volcano),
    option_from_preset(
        "diag.bland_altman",
        "Bland-Altman Method Comparison",
        "Mean vs Difference with bias and +/- 1.96 SD limits",
        ThumbnailGlyphKind::BlandAltman,
    ),
    option_from_preset("diag.roc", "ROC Curve Diagnostic", "Sensitivity vs 1-Specificity with diagonal identity line", ThumbnailGlyphKind::RocCurve),
    option_from_preset(
        "diag.forest",
        "Forest Plot (Effects & 95% CIs)",
        "Horizontal point-estimate and confidence-interval whiskers",
        ThumbnailGlyphKind::ForestPlot,
    ),
    option_from_preset(
        "diag.residual",
        "Residual Diagnostic Plot",
        "Fitted/predicted vs residual scatter diagnostic",
        ThumbnailGlyphKind::ResidualPlot,
    ),
    option_from_preset(
        "diag.normal_qq",
        "Normal Q-Q Plot",
        "Theoretical normal quantiles vs standardized residuals",
        ThumbnailGlyphKind::NormalQqPlot,
    ),
    option_from_preset(
        "diag.lognormal_qq",
        "Lognormal Q-Q Plot",
        "Theoretical lognormal quantiles vs observed positive quantiles",
        ThumbnailGlyphKind::LognormalQqPlot,
    ),
    option_from_preset(
        "diag.dendrogram",
        "Hierarchical Dendrogram",
        "Standalone hierarchical clustering merge tree with optional cut-height line",
        ThumbnailGlyphKind::Dendrogram,
    ),
    option_from_preset(
        "diag.pca_biplot",
        "PCA Biplot (Scores + Loadings)",
        "PC1 vs PC2 observation scores overlaid with scaled variable loading vectors",
        ThumbnailGlyphKind::PcaBiplot,
    ),
    option_from_preset(
        "diag.estimation_plot",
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
    #[serde(default)]
    pub survival_metric: SurvivalDisplayMetric,
    #[serde(default = "default_true_flag")]
    pub survival_staircase: bool,
    #[serde(default)]
    pub survival_error_display: Option<ErrorBarMetric>,
}

impl Default for ChangeGraphTypeState {
    fn default() -> Self {
        Self {
            graph_sheet_id: None,
            source_table_kind: None,
            column_design_hint: None,
            selected_option_id: String::from("xy.scatter"),
            summary_measure: SummaryMeasure::Mean,
            error_bar_metric: ErrorBarMetric::Sd,
            survival_metric: SurvivalDisplayMetric::PercentSurvival,
            survival_staircase: true,
            survival_error_display: None,
        }
    }
}

impl ChangeGraphTypeState {
    fn preset_options(&self) -> GraphPresetOptions {
        GraphPresetOptions {
            summary_measure: self.summary_measure,
            error_bar_metric: self.error_bar_metric,
            survival_metric: self.survival_metric,
            survival_staircase: self.survival_staircase,
            survival_error_display: self.survival_error_display,
        }
    }

    fn effective_source_table_kind(&self, doc: Option<&ProjectDocument>) -> Option<TableKind> {
        self.source_table_kind.or_else(|| {
            let doc = doc?;
            let gid = self.graph_sheet_id.as_ref()?;
            let gs = doc.graph_sheet(gid)?;
            doc.data_sheet(&gs.spec.primary_source_sheet_id).map(DataSheet::kind)
        })
    }

    /// Synchronize chooser state when opening or first visiting `graph`.
    pub fn open_for_graph(&mut self, graph: &GraphSheet, doc: &ProjectDocument) {
        self.graph_sheet_id = Some(graph.id.clone());
        let src = doc.data_sheet(&graph.spec.primary_source_sheet_id);
        self.source_table_kind = src.map(DataSheet::kind);
        self.column_design_hint = src.and_then(|ds| match &ds.archetype {
            TableArchetype::Column(c) => Some(c.design_hint),
            _ => None,
        });

        if graph.spec.kind == GraphKind::Histogram {
            self.selected_option_id = String::from(if graph.spec.histogram.cumulative { "hist.cumulative" } else { "hist.bars" });
        } else if let Some(first) = self.recommended_options().first() {
            self.selected_option_id = String::from(first.id);
        }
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

    /// Apply the selected preset onto `spec` via the shared engine preset path (used for live preview).
    pub fn apply_to_spec(&self, spec: &mut GraphSpec) -> bool {
        let Some(preset) = find_graph_preset(&self.selected_option_id) else {
            return false;
        };
        let _ = apply_graph_preset(spec, preset, None, self.source_table_kind, self.preset_options(), true);
        true
    }

    fn build_commit_intent(&self, doc: Option<&ProjectDocument>) -> Option<ToolCommandIntent> {
        let id = self.graph_sheet_id.as_ref()?;
        let preset = find_graph_preset(&self.selected_option_id)?;
        let kind = preset.resolve_kind(None, self.effective_source_table_kind(doc));
        let mut obj = serde_json::Map::new();
        obj.insert(String::from("sheet_id"), json!(id.as_str()));
        obj.insert(String::from("option_id"), json!(preset.id));
        obj.insert(String::from("kind"), json!(kind));
        obj.insert(String::from("reset_series_style"), json!(true));
        obj.insert(String::from("summary_measure"), json!(self.summary_measure));
        obj.insert(String::from("error_bar_metric"), json!(self.error_bar_metric));
        if preset.graph_kind == GraphKind::Survival {
            obj.insert(String::from("survival_metric"), json!(self.survival_metric));
            obj.insert(String::from("survival_staircase"), json!(self.survival_staircase));
            obj.insert(String::from("survival_error_display"), json!(self.survival_error_display));
        }
        Some(ToolCommandIntent::new("graph.setKind", Value::Object(obj)))
    }

    /// Emit a single atomic `graph.setKind` command intent carrying the selected preset and options.
    #[must_use]
    pub fn commit_intent(&self) -> Option<ToolCommandIntent> {
        self.build_commit_intent(None)
    }

    /// Emit the single atomic `graph.setKind` command intent for `doc` cleanly via `Caller::Ui`.
    #[must_use]
    pub fn commit_intents(&self, doc: &ProjectDocument) -> Vec<ToolCommandIntent> {
        self.build_commit_intent(Some(doc)).into_iter().collect()
    }
}
