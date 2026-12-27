//! Resolved figure style tokens and frozen legacy per-family style table (`R24.4a`, `F2.1`–`F2.11`).
//!
//! Every graph-family compiler in `curvebook-chart` reads font sizes, stroke widths, marker
//! geometry, and spacing values from [`ResolvedFigureStyle`], resolved via the `F2.7` cascade:
//! built-in profile ([`UNIFIED_V1_STYLE`] or [`legacy_figure_style_for_family`]) ->
//! `ProjectDocument::figure_style` -> `GraphSpec::figure_style`.

use curvebook_doc::{DiagnosticPlotKind, FigureStyle, FigureStyleProfile, GraphKind, GraphSpec, ProjectDocument};
use curvebook_palette::{MarkerShape, MarkerStyle};

use crate::fit_summary::FigureTypography;

/// Fixed-capacity `Copy` marker-shape cycle resolved from `FigureMarkerRole::shape_cycle` (`F2.5`, `F6.1`).
///
/// When `len == 0`, inherits the canonical built-in `default_marker_shape` cycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResolvedMarkerShapeCycle {
    shapes: [MarkerShape; 16],
    len: u8,
}

impl ResolvedMarkerShapeCycle {
    /// Inherit the built-in `F2.5` default marker-shape cycle.
    pub const DEFAULT: Self = Self { shapes: [MarkerShape::Circle; 16], len: 0 };

    /// Build a custom cycle from a non-empty slice (clamped to at most 16 shapes).
    #[must_use]
    pub fn from_slice(slice: &[MarkerShape]) -> Self {
        let mut shapes = [MarkerShape::Circle; 16];
        let count = slice.len().min(16);
        for (dst, &src) in shapes.iter_mut().take(count).zip(slice.iter()) {
            *dst = src;
        }
        Self { shapes, len: count as u8 }
    }

    /// Returns `true` when an explicit custom shape cycle is configured.
    #[must_use]
    pub const fn is_custom(self) -> bool {
        self.len > 0
    }

    /// Resolve the cyclic [`MarkerShape`] at zero-based series index `index`.
    #[must_use]
    pub fn shape_at(self, index: usize) -> MarkerShape {
        let n = usize::from(self.len);
        if n == 0 {
            return curvebook_doc::default_marker_shape(index);
        }
        self.shapes.get(index % n).copied().unwrap_or(MarkerShape::Circle)
    }
}

/// Concrete, fully resolved figure style in PostScript points consumed by `curvebook-chart`
/// compilers (`F2.1`, `F2.7`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedFigureStyle {
    /// Active style profile (`UnifiedV1` or `LegacyV1`).
    pub profile: FigureStyleProfile,

    // --- §2.1 Type roles ---
    /// Graph title font size (`12.0 pt`).
    pub title_pt: f64,
    /// Axis title and colour-bar title font size (`10.0 pt` in `UnifiedV1`).
    pub axis_title_pt: f64,
    /// Axis tick and category label font size (`8.5 pt` in `UnifiedV1`).
    pub tick_pt: f64,
    /// Legend entry font size (`8.5 pt` in `UnifiedV1`).
    pub legend_pt: f64,
    /// Annotations: brackets, CLD, equations, fit-summary, AUC badge, thresholds (`8.5 pt` in `UnifiedV1`).
    pub annotation_pt: f64,
    /// Dense text: heatmap cells, number-at-risk, point labels, embedded tables (`7.5 pt` in `UnifiedV1`).
    pub dense_pt: f64,
    /// Layout panel badge letter font size (`12.0 pt` in `UnifiedV1`; `11.5 pt` in `LegacyV1`).
    pub badge_pt: f64,

    // --- Folded FigureTypography roles ---
    /// Fit-summary card body font size (`8.5 pt` in `UnifiedV1`; `8.0 pt` in `LegacyV1`).
    pub fit_summary_pt: f64,
    /// Minimum readable font size when gently scaling a fit-summary card (`7.0 pt`).
    pub fit_summary_min_pt: f64,
    /// Publication preflight floor checked by [`crate::preflight_check_scene`] (`5.0 pt`).
    pub preflight_floor_pt: f64,

    // --- Legacy per-family typography sub-roles (collapsed into canonical roles in UnifiedV1) ---
    /// Axis threshold label font size (`8.0 pt` in `LegacyV1`; `annotation_pt` in `UnifiedV1`).
    pub threshold_label_pt: f64,
    /// Colour-bar title font size (`8.0 pt` in `LegacyV1`; `axis_title_pt` in `UnifiedV1`).
    pub colorbar_title_pt: f64,
    /// Colour-bar tick label font size (`7.5 pt` in `LegacyV1`; `dense_pt` in `UnifiedV1`).
    pub colorbar_tick_pt: f64,
    /// Parts-of-whole donut center total font size (`9.5 pt` in `LegacyV1`; `annotation_pt` in `UnifiedV1`).
    pub donut_center_pt: f64,
    /// ROC AUC badge font size (`9.0 pt` in `LegacyV1`; `annotation_pt` in `UnifiedV1`).
    pub roc_auc_pt: f64,
    /// Forest plot study label font size (`8.0 pt` in `LegacyV1`; `tick_pt` in `UnifiedV1`).
    pub forest_label_pt: f64,
    /// PCA biplot loading vector label font size (`8.2 pt` in `LegacyV1`; `annotation_pt` in `UnifiedV1`).
    pub pca_loading_label_pt: f64,
    /// PCA biplot observation label font size (`7.0 pt` in `LegacyV1`; `dense_pt` in `UnifiedV1`).
    pub pca_obs_label_pt: f64,
    /// Heatmap row/column header font size (`7.0 pt` in `LegacyV1`; `dense_pt` in `UnifiedV1`).
    pub heatmap_header_pt: f64,
    /// Survival number-at-risk table font size (`8.0 pt` in `LegacyV1`; `dense_pt` in `UnifiedV1`).
    pub survival_nar_pt: f64,

    // --- §2.2 Stroke roles ---
    /// Axis spines and tick marks stroke width (`1.0 pt`).
    pub axis_pt: f64,
    /// Axis tick mark length (`4.0 pt`).
    pub tick_length_pt: f64,
    /// Error bar stem and cap stroke width (`1.0 pt`).
    pub error_bar_pt: f64,
    /// Error bar cap width (`4.0 pt`).
    pub error_cap_width_pt: f64,
    /// Error bar line dash style (`Solid`).
    pub error_bar_dash: curvebook_palette::LineDashStyle,
    /// Connecting lines, survival steps, before-after lines, bar/box outlines (`1.0 pt` in `UnifiedV1`).
    pub data_line_pt: f64,
    /// Fitted curves and distribution overlays (`1.5 pt` in `UnifiedV1`).
    pub fit_curve_pt: f64,
    /// `true` when `fit_curve_pt` came from an explicit `stroke_roles.fit_curve_pt` override
    /// (so an explicit `1.5 pt` is honored verbatim instead of using the `1.75 pt` XY emphasis default).
    pub fit_curve_pt_explicit: bool,
    /// Identity lines, thresholds, zero lines, cut heights, quartile rules (`0.75 pt` in `UnifiedV1`).
    pub reference_pt: f64,
    /// Gridlines when enabled (`0.5 pt`).
    pub grid_pt: f64,
    /// Arrow annotations and PCA loading vectors (`1.0 pt` in `UnifiedV1`; `1.25`/`1.35 pt` in `LegacyV1`).
    pub arrow_pt: f64,
    /// Plain leader lines tying displaced labels to points (`0.5 pt` in `UnifiedV1`; `0.65 pt` in `LegacyV1`).
    pub leader_pt: f64,
    /// Annotation/legend/box border stroke (`0.8 pt` in `LegacyV1`; `0.75 pt` in `UnifiedV1`).
    pub border_pt: f64,
    /// Secondary histogram/step outline stroke (`1.6 pt` in `LegacyV1`; `data_line_pt` in `UnifiedV1`).
    pub step_outline_pt: f64,

    // --- §2.3 Markers and spacing ---
    /// Default marker diameter (`5.0 pt`).
    pub marker_diameter_pt: f64,
    /// Default marker outline width (`1.0 pt`).
    pub marker_outline_pt: f64,
    /// Resolved series marker-shape cycle (`DEFAULT` inherits built-in `F2.5` order).
    pub marker_shape_cycle: ResolvedMarkerShapeCycle,
    /// Extra-small spacing step (`2.0 pt`).
    pub spacing_xs_pt: f64,
    /// Small spacing step (`4.0 pt`).
    pub spacing_sm_pt: f64,
    /// Medium spacing step (`6.0 pt`).
    pub spacing_md_pt: f64,
    /// Large spacing step (`8.0 pt`).
    pub spacing_lg_pt: f64,
    /// Extra-large spacing step (`12.0 pt`).
    pub spacing_xl_pt: f64,
}

/// Canonical `UnifiedV1` publication figure style (`docs/figure-design.md` §2.1–§2.3).
pub const UNIFIED_V1_STYLE: ResolvedFigureStyle = ResolvedFigureStyle {
    profile: FigureStyleProfile::UnifiedV1,
    title_pt: 12.0,
    axis_title_pt: 10.0,
    tick_pt: 8.5,
    legend_pt: 8.5,
    annotation_pt: 8.5,
    dense_pt: 7.5,
    badge_pt: 12.0,
    fit_summary_pt: 8.5,
    fit_summary_min_pt: 7.0,
    preflight_floor_pt: 5.0,
    threshold_label_pt: 8.5,
    colorbar_title_pt: 10.0,
    colorbar_tick_pt: 7.5,
    donut_center_pt: 8.5,
    roc_auc_pt: 8.5,
    forest_label_pt: 8.5,
    pca_loading_label_pt: 8.5,
    pca_obs_label_pt: 7.5,
    heatmap_header_pt: 7.5,
    survival_nar_pt: 7.5,
    axis_pt: 1.0,
    tick_length_pt: 4.0,
    error_bar_pt: 1.0,
    error_cap_width_pt: 4.0,
    error_bar_dash: curvebook_palette::LineDashStyle::Solid,
    data_line_pt: 1.0,
    fit_curve_pt: 1.5,
    fit_curve_pt_explicit: false,
    reference_pt: 0.75,
    grid_pt: 0.5,
    arrow_pt: 1.0,
    leader_pt: 0.5,
    border_pt: 0.75,
    step_outline_pt: 1.0,
    marker_diameter_pt: 5.0,
    marker_outline_pt: 1.0,
    marker_shape_cycle: ResolvedMarkerShapeCycle::DEFAULT,
    spacing_xs_pt: 2.0,
    spacing_sm_pt: 4.0,
    spacing_md_pt: 6.0,
    spacing_lg_pt: 8.0,
    spacing_xl_pt: 12.0,
};

/// Base `LegacyV1` style shared across pre-refactor schema-v11 graph families (`F2.11`).
const LEGACY_V1_BASE: ResolvedFigureStyle = ResolvedFigureStyle {
    profile: FigureStyleProfile::LegacyV1,
    title_pt: 12.0,
    axis_title_pt: 10.0,
    tick_pt: 8.5,
    legend_pt: 8.5,
    annotation_pt: 8.5,
    dense_pt: 7.5,
    badge_pt: 11.5,
    fit_summary_pt: 8.0,
    fit_summary_min_pt: 7.0,
    preflight_floor_pt: 5.0,
    threshold_label_pt: 8.0,
    colorbar_title_pt: 8.0,
    colorbar_tick_pt: 7.5,
    donut_center_pt: 9.5,
    roc_auc_pt: 9.0,
    forest_label_pt: 8.0,
    pca_loading_label_pt: 8.2,
    pca_obs_label_pt: 7.0,
    heatmap_header_pt: 7.0,
    survival_nar_pt: 8.0,
    axis_pt: 1.0,
    tick_length_pt: 4.0,
    error_bar_pt: 1.0,
    error_cap_width_pt: 4.0,
    error_bar_dash: curvebook_palette::LineDashStyle::Solid,
    data_line_pt: 1.0,
    fit_curve_pt: 1.5,
    fit_curve_pt_explicit: false,
    reference_pt: 0.75,
    grid_pt: 0.5,
    arrow_pt: 1.25,
    leader_pt: 0.65,
    border_pt: 0.8,
    step_outline_pt: 1.6,
    marker_diameter_pt: 5.0,
    marker_outline_pt: 1.0,
    marker_shape_cycle: ResolvedMarkerShapeCycle::DEFAULT,
    spacing_xs_pt: 2.0,
    spacing_sm_pt: 4.0,
    spacing_md_pt: 6.0,
    spacing_lg_pt: 8.0,
    spacing_xl_pt: 12.0,
};

/// Frozen pre-refactor `LegacyV1` style values captured family by family before literal removal (`F2.11`).
#[must_use]
pub const fn legacy_figure_style_for_family(kind: GraphKind) -> ResolvedFigureStyle {
    match kind {
        GraphKind::Xy => ResolvedFigureStyle { data_line_pt: 1.5, ..LEGACY_V1_BASE },
        GraphKind::Column | GraphKind::Grouped => LEGACY_V1_BASE,
        GraphKind::Contingency => LEGACY_V1_BASE,
        GraphKind::PartsOfWhole => ResolvedFigureStyle { tick_pt: 8.0, axis_pt: 0.9, data_line_pt: 0.9, ..LEGACY_V1_BASE },
        GraphKind::Survival => ResolvedFigureStyle { data_line_pt: 1.8, ..LEGACY_V1_BASE },
        GraphKind::Histogram => ResolvedFigureStyle { data_line_pt: 0.9, fit_curve_pt: 1.8, step_outline_pt: 1.6, ..LEGACY_V1_BASE },
        GraphKind::MultipleVariables => LEGACY_V1_BASE,
        GraphKind::Diagnostic(DiagnosticPlotKind::PcaBiplot) => ResolvedFigureStyle { arrow_pt: 1.35, legend_pt: 7.5, ..LEGACY_V1_BASE },
        GraphKind::Diagnostic(DiagnosticPlotKind::Dendrogram | DiagnosticPlotKind::GapStatisticPlot) => LEGACY_V1_BASE,
        GraphKind::Diagnostic(DiagnosticPlotKind::RocCurve) => LEGACY_V1_BASE,
        GraphKind::Diagnostic(DiagnosticPlotKind::ForestPlot) => LEGACY_V1_BASE,
        GraphKind::Diagnostic(DiagnosticPlotKind::Heatmap | DiagnosticPlotKind::ParameterCorrelationHeatmap) => LEGACY_V1_BASE,
        GraphKind::Diagnostic(DiagnosticPlotKind::Volcano | DiagnosticPlotKind::BlandAltman) => LEGACY_V1_BASE,
        GraphKind::Diagnostic(
            DiagnosticPlotKind::ResidualPlot
            | DiagnosticPlotKind::NormalQqPlot
            | DiagnosticPlotKind::HomoscedasticityPlot
            | DiagnosticPlotKind::ActualVsPredictedPlot
            | DiagnosticPlotKind::ResidualVsRowPlot
            | DiagnosticPlotKind::LognormalQqPlot
            | DiagnosticPlotKind::EstimationPlot,
        ) => LEGACY_V1_BASE,
    }
}

/// Resolve the layout-level figure style for a [`ProjectDocument`].
#[must_use]
pub fn resolve_layout_figure_style(doc: &ProjectDocument) -> ResolvedFigureStyle {
    let mut resolved = match doc.figure_style.as_ref().map(|s| s.profile) {
        Some(FigureStyleProfile::UnifiedV1) => UNIFIED_V1_STYLE,
        Some(FigureStyleProfile::LegacyV1) | None => LEGACY_V1_BASE,
    };
    if let Some(proj) = &doc.figure_style {
        resolved.apply_overrides(proj);
    }
    resolved
}

/// Resolve the complete [`ResolvedFigureStyle`] for `graph` inside `doc` following the `F2.7`
/// cascade: built-in profile -> `doc.figure_style` -> `graph.figure_style`.
#[must_use]
pub fn resolve_figure_style(doc: &ProjectDocument, graph: &GraphSpec) -> ResolvedFigureStyle {
    let mut resolved = match graph.figure_style.profile {
        FigureStyleProfile::UnifiedV1 => UNIFIED_V1_STYLE,
        FigureStyleProfile::LegacyV1 => legacy_figure_style_for_family(graph.kind),
    };
    if let Some(proj) = &doc.figure_style {
        resolved.apply_overrides(proj);
    }
    resolved.apply_overrides(&graph.figure_style);
    resolved
}

impl ResolvedFigureStyle {
    /// Apply explicit non-`None` overrides from `layer` onto `self`.
    pub fn apply_overrides(&mut self, layer: &FigureStyle) {
        let tr = &layer.type_roles;
        if let Some(v) = tr.title_pt {
            self.title_pt = v;
        }
        if let Some(v) = tr.axis_title_pt {
            self.axis_title_pt = v;
            self.colorbar_title_pt = v;
        }
        if let Some(v) = tr.tick_pt {
            self.tick_pt = v;
            self.forest_label_pt = v;
        }
        if let Some(v) = tr.legend_pt {
            self.legend_pt = v;
        }
        if let Some(v) = tr.annotation_pt {
            self.annotation_pt = v;
            self.fit_summary_pt = v;
            self.threshold_label_pt = v;
            self.donut_center_pt = v;
            self.roc_auc_pt = v;
            self.pca_loading_label_pt = v;
        }
        if let Some(v) = tr.dense_pt {
            self.dense_pt = v;
            self.colorbar_tick_pt = v;
            self.pca_obs_label_pt = v;
            self.heatmap_header_pt = v;
            self.survival_nar_pt = v;
        }
        if let Some(v) = tr.badge_pt {
            self.badge_pt = v;
        }

        let sr = &layer.stroke_roles;
        if let Some(v) = sr.axis_pt {
            self.axis_pt = v;
        }
        if let Some(v) = sr.tick_length_pt {
            self.tick_length_pt = v;
        }
        if let Some(v) = sr.error_bar_pt {
            self.error_bar_pt = v;
        }
        if let Some(v) = sr.error_cap_width_pt {
            self.error_cap_width_pt = v;
        }
        if let Some(v) = sr.error_bar_dash {
            self.error_bar_dash = v;
        }
        if let Some(v) = sr.data_line_pt {
            self.data_line_pt = v;
            self.step_outline_pt = v;
        }
        if let Some(v) = sr.fit_curve_pt {
            self.fit_curve_pt = v;
            self.fit_curve_pt_explicit = true;
        }
        if let Some(v) = sr.reference_pt {
            self.reference_pt = v;
            self.border_pt = v;
        }
        if let Some(v) = sr.grid_pt {
            self.grid_pt = v;
        }
        if let Some(v) = sr.arrow_pt {
            self.arrow_pt = v;
        }
        if let Some(v) = sr.leader_pt {
            self.leader_pt = v;
        }

        let mr = &layer.marker_role;
        if let Some(v) = mr.diameter_pt {
            self.marker_diameter_pt = v;
        }
        if let Some(v) = mr.outline_pt {
            self.marker_outline_pt = v;
        }
        if let Some(cycle) = &mr.shape_cycle
            && !cycle.is_empty()
        {
            self.marker_shape_cycle = ResolvedMarkerShapeCycle::from_slice(cycle);
        }

        let sp = &layer.spacing;
        if let Some(v) = sp.xs_pt {
            self.spacing_xs_pt = v;
        }
        if let Some(v) = sp.sm_pt {
            self.spacing_sm_pt = v;
        }
        if let Some(v) = sp.md_pt {
            self.spacing_md_pt = v;
        }
        if let Some(v) = sp.lg_pt {
            self.spacing_lg_pt = v;
        }
        if let Some(v) = sp.xl_pt {
            self.spacing_xl_pt = v;
        }
    }

    /// Resolve an error-bar stroke width following the `F2.7` cascade:
    /// an explicit `Some(pt)` series-level override wins; otherwise inherit `self.error_bar_pt`.
    #[must_use]
    pub fn resolve_error_bar_stroke_pt(&self, stored_pt: Option<f64>) -> f64 {
        stored_pt.unwrap_or(self.error_bar_pt)
    }

    /// Resolve an error-bar cap width following the `F2.7` cascade:
    /// an explicit `Some(pt)` series-level override wins; otherwise inherit `self.error_cap_width_pt`.
    #[must_use]
    pub fn resolve_error_cap_width_pt(&self, stored_pt: Option<f64>) -> f64 {
        stored_pt.unwrap_or(self.error_cap_width_pt)
    }

    /// Resolve an error-bar dash style following the `F2.7` cascade:
    /// an explicit `Some(dash)` series-level override wins; otherwise inherit `self.error_bar_dash`.
    #[must_use]
    pub fn resolve_error_bar_dash(&self, stored: Option<curvebook_palette::LineDashStyle>) -> curvebook_palette::LineDashStyle {
        stored.unwrap_or(self.error_bar_dash)
    }

    /// Resolve a series marker style following the `F2.7` cascade:
    /// explicit per-series overrides (flagged in `overrides` or differing from built-in defaults)
    /// win; otherwise inherit from `self`.
    #[must_use]
    pub fn resolve_marker_style(
        &self,
        mut marker: MarkerStyle,
        series_idx: Option<usize>,
        overrides: curvebook_doc::SeriesStyleOverrideFlags,
    ) -> MarkerStyle {
        const DEFAULT_DIAMETER_PT: f64 = 5.0;
        const DEFAULT_OUTLINE_PT: f64 = 1.0;
        if !overrides.marker_size_pt && (marker.size_pt - DEFAULT_DIAMETER_PT).abs() <= 1e-9 {
            marker.size_pt = self.marker_diameter_pt;
        }
        if !overrides.marker_stroke_width_pt && (marker.stroke_width_pt - DEFAULT_OUTLINE_PT).abs() <= 1e-9 {
            marker.stroke_width_pt = self.marker_outline_pt;
        }
        if !overrides.marker_shape
            && let Some(idx) = series_idx
            && self.marker_shape_cycle.is_custom()
            && marker.shape == curvebook_doc::default_marker_shape(idx)
        {
            marker.shape = self.marker_shape_cycle.shape_at(idx);
        }
        marker
    }

    /// Resolve a connecting-line stroke width following the `F2.7` cascade against `default_pt`.
    #[must_use]
    pub fn resolve_data_line_pt(&self, stored_pt: f64, default_pt: f64, explicit: bool) -> f64 {
        if !stored_pt.is_finite() || stored_pt <= 0.0 {
            return self.data_line_pt;
        }
        if explicit || (stored_pt - default_pt).abs() > 1e-9 { stored_pt } else { self.data_line_pt }
    }

    /// Resolve the XY fitted-curve stroke width: preserves the `1.75 pt` XY fitted-curve emphasis
    /// when `fit_curve_pt` is un-overridden at the `1.5 pt` default, and honors any explicit
    /// `stroke_roles.fit_curve_pt` override (including an explicit `1.5 pt`).
    #[must_use]
    pub fn resolve_xy_fit_curve_pt(&self) -> f64 {
        if self.fit_curve_pt_explicit {
            self.fit_curve_pt
        } else if (self.fit_curve_pt - 1.5).abs() <= 1e-9 {
            1.75
        } else {
            self.fit_curve_pt
        }
    }

    /// Project this resolved style into [`FigureTypography`] (backwards-compatible adapter for `R20.5` fit summary).
    #[must_use]
    pub const fn typography(&self) -> FigureTypography {
        FigureTypography {
            title_pt: self.title_pt,
            axis_title_pt: self.axis_title_pt,
            tick_label_pt: self.tick_pt,
            legend_pt: self.legend_pt,
            fit_summary_pt: self.fit_summary_pt,
            fit_summary_min_pt: self.fit_summary_min_pt,
            preflight_floor_pt: self.preflight_floor_pt,
        }
    }
}

impl From<ResolvedFigureStyle> for FigureTypography {
    fn from(style: ResolvedFigureStyle) -> Self {
        style.typography()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use curvebook_doc::figure_style_defaults;

    #[test]
    fn doc_defaults_match_chart_resolved_style_for_all_families() {
        let all_kinds = [
            GraphKind::Xy,
            GraphKind::Column,
            GraphKind::Grouped,
            GraphKind::Contingency,
            GraphKind::PartsOfWhole,
            GraphKind::Survival,
            GraphKind::Histogram,
            GraphKind::MultipleVariables,
            GraphKind::Diagnostic(DiagnosticPlotKind::PcaBiplot),
            GraphKind::Diagnostic(DiagnosticPlotKind::Dendrogram),
            GraphKind::Diagnostic(DiagnosticPlotKind::GapStatisticPlot),
            GraphKind::Diagnostic(DiagnosticPlotKind::RocCurve),
            GraphKind::Diagnostic(DiagnosticPlotKind::ForestPlot),
            GraphKind::Diagnostic(DiagnosticPlotKind::Heatmap),
            GraphKind::Diagnostic(DiagnosticPlotKind::ParameterCorrelationHeatmap),
            GraphKind::Diagnostic(DiagnosticPlotKind::Volcano),
            GraphKind::Diagnostic(DiagnosticPlotKind::BlandAltman),
            GraphKind::Diagnostic(DiagnosticPlotKind::ResidualPlot),
            GraphKind::Diagnostic(DiagnosticPlotKind::NormalQqPlot),
            GraphKind::Diagnostic(DiagnosticPlotKind::HomoscedasticityPlot),
            GraphKind::Diagnostic(DiagnosticPlotKind::ActualVsPredictedPlot),
            GraphKind::Diagnostic(DiagnosticPlotKind::ResidualVsRowPlot),
            GraphKind::Diagnostic(DiagnosticPlotKind::LognormalQqPlot),
            GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot),
        ];

        for kind in all_kinds {
            for (profile, chart) in
                [(FigureStyleProfile::UnifiedV1, UNIFIED_V1_STYLE), (FigureStyleProfile::LegacyV1, legacy_figure_style_for_family(kind))]
            {
                let doc = figure_style_defaults(profile, kind);
                assert_eq!(doc.title_pt, chart.title_pt);
                assert_eq!(doc.axis_title_pt, chart.axis_title_pt);
                assert_eq!(doc.tick_pt, chart.tick_pt);
                assert_eq!(doc.legend_pt, chart.legend_pt);
                assert_eq!(doc.annotation_pt, chart.annotation_pt);
                assert_eq!(doc.dense_pt, chart.dense_pt);
                assert_eq!(doc.badge_pt, chart.badge_pt);
                assert_eq!(doc.axis_pt, chart.axis_pt);
                assert_eq!(doc.tick_length_pt, chart.tick_length_pt);
                assert_eq!(doc.error_bar_pt, chart.error_bar_pt);
                assert_eq!(doc.error_cap_width_pt, chart.error_cap_width_pt);
                assert_eq!(doc.data_line_pt, chart.data_line_pt);
                assert_eq!(doc.fit_curve_pt, chart.fit_curve_pt);
                assert_eq!(doc.reference_pt, chart.reference_pt);
                assert_eq!(doc.grid_pt, chart.grid_pt);
                assert_eq!(doc.arrow_pt, chart.arrow_pt);
                assert_eq!(doc.leader_pt, chart.leader_pt);
                assert_eq!(doc.marker_diameter_pt, chart.marker_diameter_pt);
                assert_eq!(doc.marker_outline_pt, chart.marker_outline_pt);
                assert_eq!(doc.spacing_xs_pt, chart.spacing_xs_pt);
                assert_eq!(doc.spacing_sm_pt, chart.spacing_sm_pt);
                assert_eq!(doc.spacing_md_pt, chart.spacing_md_pt);
                assert_eq!(doc.spacing_lg_pt, chart.spacing_lg_pt);
                assert_eq!(doc.spacing_xl_pt, chart.spacing_xl_pt);
            }
        }
    }

    #[test]
    fn explicit_default_valued_overrides_beat_graph_style_roles() {
        let mut style = UNIFIED_V1_STYLE;
        let mut overrides = FigureStyle::default();
        overrides.marker_role.diameter_pt = Some(7.0);
        overrides.marker_role.outline_pt = Some(2.0);
        overrides.marker_role.shape_cycle = Some(vec![MarkerShape::Diamond]);
        overrides.stroke_roles.error_bar_pt = Some(2.5);
        overrides.stroke_roles.error_cap_width_pt = Some(8.0);
        overrides.stroke_roles.error_bar_dash = Some(curvebook_palette::LineDashStyle::Dashed);
        overrides.stroke_roles.fit_curve_pt = Some(1.5);
        style.apply_overrides(&overrides);

        let default_marker = MarkerStyle::default();
        let inherited = style.resolve_marker_style(default_marker, Some(0), curvebook_doc::SeriesStyleOverrideFlags::default());
        assert_eq!(inherited.size_pt, 7.0);
        assert_eq!(inherited.stroke_width_pt, 2.0);
        assert_eq!(inherited.shape, MarkerShape::Diamond);

        let explicit_flags = curvebook_doc::SeriesStyleOverrideFlags {
            marker_shape: true,
            marker_size_pt: true,
            marker_stroke_width_pt: true,
            line_stroke_width_pt: true,
        };
        let explicit = style.resolve_marker_style(default_marker, Some(0), explicit_flags);
        assert_eq!(explicit.size_pt, 5.0);
        assert_eq!(explicit.stroke_width_pt, 1.0);
        assert_eq!(explicit.shape, MarkerShape::Circle);

        assert_eq!(style.resolve_error_bar_stroke_pt(None), 2.5);
        assert_eq!(style.resolve_error_bar_stroke_pt(Some(1.0)), 1.0);
        assert_eq!(style.resolve_error_cap_width_pt(None), 8.0);
        assert_eq!(style.resolve_error_cap_width_pt(Some(4.0)), 4.0);
        assert_eq!(style.resolve_error_bar_dash(None), curvebook_palette::LineDashStyle::Dashed);
        assert_eq!(style.resolve_error_bar_dash(Some(curvebook_palette::LineDashStyle::Solid)), curvebook_palette::LineDashStyle::Solid);

        assert_eq!(UNIFIED_V1_STYLE.resolve_xy_fit_curve_pt(), 1.75);
        assert_eq!(style.resolve_xy_fit_curve_pt(), 1.5);

        // CB-1706 / CB-1813: un-overridden sentinel (1.5 pt) resolves to the figure style width
        // (1.0 pt for UnifiedV1), while an explicit override (even at 1.5 pt) wins.
        assert_eq!(UNIFIED_V1_STYLE.resolve_data_line_pt(1.5, 1.5, false), UNIFIED_V1_STYLE.data_line_pt);
        assert_eq!(UNIFIED_V1_STYLE.resolve_data_line_pt(1.5, 1.5, true), 1.5);
        assert_eq!(UNIFIED_V1_STYLE.resolve_data_line_pt(3.0, 1.5, true), 3.0);
        assert_eq!(UNIFIED_V1_STYLE.resolve_data_line_pt(f64::NAN, 1.5, true), UNIFIED_V1_STYLE.data_line_pt);
    }
}
