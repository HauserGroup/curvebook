//! Generated registry of graph kinds, diagnostic plots, axis scales, frame presets, palettes, and colormaps.

use std::fmt::Write as _;

use curvebook_doc::{AxisScale, DiagnosticPlotKind, FramePreset, GraphKind, LogitDomain};
use curvebook_palette::{ColormapId, PaletteId};
use curvebook_ui_egui::dialogs_canvas::GRAPH_TYPE_OPTIONS;

use super::super::markdown::escape_html as eh;
use super::{AzEntry, ExpectedCoverage, PageBuilder, RegistryPageSpec, code, kebab_id};

fn describe_diagnostic_plot(kind: DiagnosticPlotKind) -> (&'static str, &'static str, &'static str) {
    match kind {
        DiagnosticPlotKind::Heatmap => (
            "diagnostic-heatmap",
            "Diagnostic: Heatmap",
            "Color-mapped 2D matrix with configurable row/column label sources, 0°/45°/90° rotated column headers, cell annotations, and tile gaps.",
        ),
        DiagnosticPlotKind::Volcano => {
            ("diagnostic-volcano", "Diagnostic: Volcano Plot", "Effect fold-change or difference vs -log10(p) / -log10(q) significance.")
        }
        DiagnosticPlotKind::BlandAltman => {
            ("diagnostic-bland-altman", "Diagnostic: Bland–Altman Plot", "Difference/ratio vs average method-comparison plot with bias and 95% LoA.")
        }
        DiagnosticPlotKind::RocCurve => {
            ("diagnostic-roc-curve", "Diagnostic: ROC Curve", "Sensitivity vs 1 - Specificity receiver operating characteristic curve.")
        }
        DiagnosticPlotKind::ForestPlot => (
            "diagnostic-forest-plot",
            "Diagnostic: Forest Plot",
            "Horizontal effect-size, odds-ratio, or hazard-ratio plot from summary or study bounds with optional pooled summary diamond.",
        ),
        DiagnosticPlotKind::ResidualPlot => {
            ("diagnostic-residual-plot", "Diagnostic: Residual Plot", "Regression residuals vs predicted Y or X scatter diagnostic.")
        }
        DiagnosticPlotKind::NormalQqPlot => {
            ("diagnostic-normal-qq-plot", "Diagnostic: Normal Q–Q Plot", "Theoretical normal quantiles vs observed/residual quantiles.")
        }
        DiagnosticPlotKind::HomoscedasticityPlot => (
            "diagnostic-homoscedasticity-plot",
            "Diagnostic: Homoscedasticity Plot",
            "Absolute residuals versus predicted values for assessing variance homogeneity.",
        ),
        DiagnosticPlotKind::ActualVsPredictedPlot => (
            "diagnostic-actual-vs-predicted-plot",
            "Diagnostic: Actual vs Predicted Plot",
            "Observed response values plotted against model predictions with identity reference line.",
        ),
        DiagnosticPlotKind::ResidualVsRowPlot => {
            ("diagnostic-residual-vs-row-plot", "Diagnostic: Residual vs Row Plot", "Regression residuals plotted against observation row order.")
        }
        DiagnosticPlotKind::GapStatisticPlot => (
            "diagnostic-gap-statistic-plot",
            "Diagnostic: Gap Statistic Plot",
            "Gap statistic with Monte Carlo reference error bars across candidate cluster counts.",
        ),
        DiagnosticPlotKind::ParameterCorrelationHeatmap => (
            "diagnostic-parameter-correlation-heatmap",
            "Diagnostic: Parameter Correlation Heatmap",
            "Symmetric heatmap of fitted parameter correlations from regression models.",
        ),
        DiagnosticPlotKind::LognormalQqPlot => (
            "diagnostic-lognormal-qq-plot",
            "Diagnostic: Lognormal Q–Q Plot",
            "Theoretical lognormal quantiles versus observed positive-value quantiles.",
        ),
        DiagnosticPlotKind::Dendrogram => (
            "diagnostic-dendrogram",
            "Diagnostic: Hierarchical Dendrogram",
            "Standalone hierarchical clustering merge tree ordered by leaf cluster topology with optional cut-height line.",
        ),
        DiagnosticPlotKind::PcaBiplot => (
            "diagnostic-pca-biplot",
            "Diagnostic: PCA Biplot",
            "PC1 versus PC2 observation scores overlaid with scaled variable loading vectors and variance-explained axes.",
        ),
        DiagnosticPlotKind::EstimationPlot => (
            "diagnostic-estimation-plot",
            "Diagnostic: Estimation Plot (Gardner–Altman)",
            "Dual-axis two-group estimation graphic aligning Group A's mean to zero on a floating mean-difference axis with 95% confidence interval and optional paired slope lines.",
        ),
    }
}

fn describe_graph_kind(kind: GraphKind) -> (&'static str, &'static str, &'static str) {
    match kind {
        GraphKind::Xy => (
            "xy",
            "XY Scatter / Line / Fitted Curve",
            "Continuous X vs Y scatter, connected lines, splines, area fills, spaghetti replicate trajectories, composite XY bars with series nudging, and decoupled subset-fit overlays.",
        ),
        GraphKind::Column => (
            "column",
            "Column Bar / Box / Violin / Dot",
            "One-way vertical or horizontal categorical comparisons with bar, box, violin, raincloud, beeswarm, or paired before-after lines.",
        ),
        GraphKind::Grouped => (
            "grouped",
            "Grouped Multi-Factor Figure",
            "Clustered, separated, stacked, or superimposed multi-factor vertical or horizontal (population pyramid) bar and point figures.",
        ),
        GraphKind::Contingency => {
            ("contingency", "Contingency Bar / Stacked Proportions", "Categorical count or percentage bars from contingency tables.")
        }
        GraphKind::PartsOfWhole => {
            ("parts-of-whole", "Parts of Whole (Pie / Donut / Stacked Bar)", "Pie, donut, or 100% stacked fraction bar chart.")
        }
        GraphKind::Survival => (
            "survival",
            "Kaplan–Meier Survival Curve",
            "Kaplan–Meier staircase or direct trajectories (survival % / cumulative event % / fraction) with censoring ticks, Greenwood SEM/95% CI bands, and risk tables.",
        ),
        GraphKind::MultipleVariables => (
            "multiple-variables",
            "Multiple Variables Bubble / Matrix",
            "Multivariate bubble scatter or categorical summary mapping continuous/categorical axes, colour, size, hulls, and confidence ellipses.",
        ),
        GraphKind::Histogram => (
            "histogram",
            "Histogram & Frequency Distribution",
            "Contiguous frequency bars, XY frequency polygons, stepped outlines, cumulative distribution curves, and optional fitted Gaussian density/CDF overlays.",
        ),
        GraphKind::Diagnostic(diag) => describe_diagnostic_plot(diag),
    }
}

pub(super) fn describe_frame_preset(preset: FramePreset) -> (&'static str, &'static str) {
    match preset {
        FramePreset::OpenL => ("open-l", "Open L-shaped bottom X and left Y spines."),
        FramePreset::OffsetRangeTufte => ("offset-range-tufte", "Offset spines trimmed to the plotted data range."),
        FramePreset::PlainBoxed => ("plain-boxed", "Enclosed four-sided frame around the plot area."),
        FramePreset::DualYSecondaryRight => ("dual-y-secondary-right", "Left primary Y axis paired with an independent right Y2 axis."),
        FramePreset::OriginCrossing => ("origin-crossing", "Axes intersecting directly at data coordinate (0, 0)."),
    }
}

pub(super) fn describe_axis_scale(scale: AxisScale) -> (&'static str, &'static str, &'static str) {
    match scale {
        AxisScale::Linear => ("linear", "Linear", "Identity g(u) = u over finite reals."),
        AxisScale::Log10 => ("log10", "Log10", "Base-10 logarithm over u > 0."),
        AxisScale::Log2 => ("log2", "Log2", "Base-2 logarithm over u > 0."),
        AxisScale::Ln => ("ln", "Ln", "Natural logarithm over u > 0."),
        AxisScale::Logit(LogitDomain::Percent) => ("logit-percent", "Logit", "Logit ln(p / (1 - p)) over u in (0, 100)."),
        AxisScale::Logit(LogitDomain::Proportion) => ("logit-proportion", "Logit", "Logit ln(p / (1 - p)) over u in (0, 1)."),
        AxisScale::Probit => ("probit", "Probit", "Normal probability quantile transform over u in (0, 100)."),
        AxisScale::Reciprocal => ("reciprocal", "Reciprocal", "Reciprocal 1 / u over nonzero finite u."),
        AxisScale::Symlog10 { .. } => ("symlog10", "Symlog10", "Bi-symmetric base-10 log sgn(u) log10(1 + |u| / linthresh) over finite reals."),
        AxisScale::Asinh { .. } => ("asinh", "Asinh", "Inverse hyperbolic sine asinh(u / scale) over finite reals."),
    }
}

const ALL_AXIS_SCALE_SAMPLES: [AxisScale; 10] = [
    AxisScale::Linear,
    AxisScale::Log10,
    AxisScale::Log2,
    AxisScale::Ln,
    AxisScale::Logit(LogitDomain::Percent),
    AxisScale::Logit(LogitDomain::Proportion),
    AxisScale::Probit,
    AxisScale::Reciprocal,
    AxisScale::Symlog10 { linthresh: 1.0 },
    AxisScale::Asinh { scale: 1.0 },
];

/// Exhaustive prose labels for every [`AxisScale`] family, used by `verify/coverage.rs`.
#[must_use]
pub(crate) fn axis_scale_doc_labels() -> &'static [&'static str] {
    &["Linear", "Log10", "Log2", "Ln", "Logit", "Probit", "Reciprocal", "Symlog10", "Asinh"]
}

const ALL_FRAME_PRESETS: [FramePreset; 5] =
    [FramePreset::OpenL, FramePreset::OffsetRangeTufte, FramePreset::PlainBoxed, FramePreset::DualYSecondaryRight, FramePreset::OriginCrossing];

const ALL_DIAGNOSTIC_PLOTS: [DiagnosticPlotKind; 16] = [
    DiagnosticPlotKind::Heatmap,
    DiagnosticPlotKind::Volcano,
    DiagnosticPlotKind::BlandAltman,
    DiagnosticPlotKind::RocCurve,
    DiagnosticPlotKind::ForestPlot,
    DiagnosticPlotKind::ResidualPlot,
    DiagnosticPlotKind::NormalQqPlot,
    DiagnosticPlotKind::HomoscedasticityPlot,
    DiagnosticPlotKind::ActualVsPredictedPlot,
    DiagnosticPlotKind::ResidualVsRowPlot,
    DiagnosticPlotKind::GapStatisticPlot,
    DiagnosticPlotKind::ParameterCorrelationHeatmap,
    DiagnosticPlotKind::LognormalQqPlot,
    DiagnosticPlotKind::Dendrogram,
    DiagnosticPlotKind::PcaBiplot,
    DiagnosticPlotKind::EstimationPlot,
];

const PRIMARY_GRAPH_KINDS: [GraphKind; 8] = [
    GraphKind::Xy,
    GraphKind::Column,
    GraphKind::Grouped,
    GraphKind::Contingency,
    GraphKind::PartsOfWhole,
    GraphKind::Survival,
    GraphKind::MultipleVariables,
    GraphKind::Histogram,
];

pub(super) fn build_graphs_page(az: &mut Vec<AzEntry>, expected: &mut ExpectedCoverage) -> RegistryPageSpec {
    let mut p = PageBuilder::new(
        "registry/graphs.html",
        "Graphs, scales and palettes registry",
        "Registry of CurveBook graph kinds, style presets, axis scales, qualitative palettes, and colormaps.",
        20_480,
        az,
    );
    let kinds: Vec<(&str, &str, &str)> =
        PRIMARY_GRAPH_KINDS.into_iter().chain(ALL_DIAGNOSTIC_PLOTS.into_iter().map(GraphKind::Diagnostic)).map(describe_graph_kind).collect();
    let _ = writeln!(
        p.body,
        "<p class=\"lead\">Registry of <strong>{}</strong> primary and diagnostic graph kinds, <strong>{}</strong> graph preset options, axis scales, frame presets, qualitative colour palettes, and continuous colormaps.</p>\n<p>See <a href=\"defaults.html#graph-figure-defaults\">Defaults and rationales registry</a> for all compiled figure, error-bar, and page-layout defaults.</p>",
        kinds.len(),
        GRAPH_TYPE_OPTIONS.len()
    );
    p.heading(2, "graph-kinds", "Graph Kinds & Diagnostic Plots");
    p.table(&["Slug", "Graph Kind", "Description"], |p| {
        for (slug, label, desc) in kinds {
            let anchor = p.record(&mut expected.graph_kinds, format!("graph-{slug}"), label, "Graph Kind");
            p.tr(Some(&anchor), &[&code(slug), &eh(label), &eh(desc)]);
        }
    });
    p.heading(2, "graph-type-options", "Graph Type Chooser Options (GRAPH_TYPE_OPTIONS)");
    p.table(&["Option ID", "Label", "Compatible Tables", "Summary"], |p| {
        for opt in GRAPH_TYPE_OPTIONS {
            let anchor = p.record(&mut expected.graph_options, format!("graph-option-{}", kebab_id(opt.id)), opt.label, "Graph Style Option");
            let tables: Vec<&str> = opt.compatible_tables.iter().map(|t| t.label()).collect();
            p.tr(Some(&anchor), &[&code(opt.id), &eh(opt.label), &eh(&tables.join(", ")), &eh(opt.subtitle)]);
        }
    });
    let default_frame = FramePreset::default();
    p.heading(2, "frame-presets", "Axis Frame Presets (FramePreset)");
    p.table(&["Preset", "Geometry"], |p| {
        for f in ALL_FRAME_PRESETS {
            let (id, desc) = describe_frame_preset(f);
            let cell = if f == default_frame { format!("{} <span class=\"badge\">default</span>", code(id)) } else { code(id) };
            p.tr(Some(&format!("frame-{id}")), &[&cell, &eh(desc)]);
        }
    });
    let default_scale = AxisScale::default();
    p.heading(2, "axis-scales", "Axis Scale Bijections (AxisScale)");
    p.table(&["Scale", "Domain &amp; Transform"], |p| {
        for s in ALL_AXIS_SCALE_SAMPLES {
            let (id, _label, desc) = describe_axis_scale(s);
            let cell = if s == default_scale { format!("{} <span class=\"badge\">default</span>", code(id)) } else { code(id) };
            p.tr(Some(&format!("scale-{id}")), &[&cell, &eh(desc)]);
        }
    });
    let default_palette = PaletteId::default();
    p.heading(2, "palettes", "Qualitative Colour Palettes (PaletteId)");
    p.table(&["Palette", "Swatches (Hex)"], |p| {
        for pal in PaletteId::ALL {
            let hexes: Vec<String> = pal.swatches().iter().map(|c| format!("#{:02X}{:02X}{:02X}", c.r, c.g, c.b)).collect();
            let label = if pal == default_palette { format!("{} <span class=\"badge\">default</span>", eh(pal.label())) } else { eh(pal.label()) };
            p.tr(Some(&format!("palette-{}", kebab_id(pal.label()))), &[&label, &code(&hexes.join(" "))]);
        }
    });
    p.heading(2, "colormaps", "Continuous Perceptual Colormaps (ColormapId)");
    p.table(&["Colormap", "Control Stops"], |p| {
        for cm in ColormapId::ALL {
            p.tr(Some(&format!("colormap-{}", kebab_id(cm.label()))), &[&eh(cm.label()), &format!("{} uniform Oklab stops", cm.stops().len())]);
        }
    });
    p.heading(2, "graph-layout-features", "Graphing, Annotation & Page Layout Capabilities");
    p.body.push_str("<p>See <a href=\"../graphs.html\">Graphs &amp; Page Layouts</a> for full engine command and workflow guidance across the features below:</p>\n<ul>\n");
    for (title, detail) in [
        (
            "Composite XY, series nudging &amp; spaghetti trajectories",
            "Mix <code>ScatterAndLine</code> and <code>BarWithReplicates</code> series on <code>Xy</code> graphs, shift series via <code>SeriesOffsetSpec</code> (<code>x_data</code>, <code>x_pt</code>, <code>y_pt</code>), trace longitudinal <code>IndividualReplicateTrajectories</code>, or set <code>show_raw_data: false</code> for decoupled subset-fit curve overlays.",
        ),
        (
            "Horizontal orientation &amp; population pyramids",
            "Set <code>CartesianOrientation::Horizontal</code> on <code>Column</code> and <code>Grouped</code> plots paired with <code>TickLabelFormat::AbsoluteDecimal</code> (<code>|x|</code>) for symmetric diverging pyramids.",
        ),
        (
            "Kaplan–Meier modes &amp; Greenwood intervals",
            "Select <code>SurvivalDisplayMetric</code> (<code>PercentSurvival</code>, <code>PercentCumulativeEvent</code>, <code>FractionSurvival</code>), toggle staircase vs. direct segments, and choose Greenwood <code>Sem</code> or <code>ConfidenceInterval95</code> error displays.",
        ),
        (
            "Forest study bounds &amp; vertical-label heatmaps",
            "Plot Forest study confidence intervals with optional pooled summary diamonds (<code>forest_show_pooled_diamond</code>), and configure <code>HeatmapLabelSpec</code> row/column label sources, <code>Horizontal0</code> / <code>Angled45</code> / <code>Vertical90</code> column rotation, cell annotations, and <code>cell_gap_pt</code>.",
        ),
        (
            "Batch per-dataset creation &amp; selective style cloning",
            "Create one graph sheet per dataset in one undo step (<code>one_per_data_set</code> on <code>graph.create</code>), and selectively clone palette, frame/axes, or error-bar/legend settings via <code>graph.applyStyleFrom</code>.",
        ),
        (
            "Live rectangular tables, TeX equations &amp; embedded raster images",
            "Place transposable row/column slices via <code>EmbeddedResultTable</code> and <code>LiveTable</code> (<code>selected_rows</code>, <code>selected_cols</code>, <code>EmbeddedTableStyle</code>), live <code>ModelEquation</code> TeX boxes, and content-addressed <code>EmbeddedImage</code> assets (<code>graph.insertImage</code>, <code>layout.insertImage</code>, <code>edit.pasteImage</code>).",
        ),
        (
            "Page Layout scale equalization, Z-order &amp; inset layers",
            "Equalize inner plot scaling across panels with <code>layout.equalizeScaling</code> (<code>MatchSmallest</code>, <code>MatchLargest</code>, <code>ExplicitPercent</code>), adjust panel depth with <code>layout.reorderPanel</code>, and layer transparent axis-free inset graphs.",
        ),
    ] {
        let _ = writeln!(p.body, "  <li><strong>{title}:</strong> {detail}</li>");
    }
    p.body.push_str("</ul>\n");
    p.finish()
}
