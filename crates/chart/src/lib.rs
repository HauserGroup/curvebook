//! Scientific graph scene compiler for CurveBook: maps typed data tables, error-bar summaries
//! (SD, SEM, 95% CI, range, IQR), fitted regression curves, survival step functions, segmented axes
//! and pairwise significance brackets into device-independent figure geometry.
//!
//! Layer L2 domain crate. Governing spec: `docs/implementation/graphing-and-layouts.md`.
#![forbid(unsafe_code)]
#![doc(test(attr(forbid(unsafe_code))))]
#![deny(clippy::indexing_slicing)]

pub mod caption;
pub mod crop;
pub mod dirty_bounds;
pub mod figure_companion;
pub mod figure_description;
pub mod multivariate_layout;

pub use caption::{
    CaptionClause, FigureCaptionFacts, GroupSampleCount, NormalizationProvenance, multiplicity_method_label, omission_reason_label,
    render_clause_english,
};
pub use crop::{
    CROP_MARGIN_PRESETS_PT, DEFAULT_CROP_MARGIN_PT, MAX_CROP_MARGIN_PT, crop_scene_to_content, crop_scene_to_content_with_typography,
    scale_scene_uniformly_to_width_pt, scene_ink_bounds_pt, scene_ink_bounds_pt_with_typography,
};
pub use dirty_bounds::{DirtySceneRect, scene_dirty_bounds_pt};
pub use figure_companion::{FigureCompanion, caption_lost_required_fact};
pub use figure_description::{DisplayAccountingSummary, ExactPointValue, FigureDescription, SignedSeriesGap, extract_explicit_unit};
pub use multivariate_layout::{ResolvedLayoutPanelMetrics, resolve_layout_panel_metrics, resolve_volcano_fc_cutoffs, rotated_cropped_aabb_pt};

pub use curvebook_chart_core::{
    AnnotationPrimitiveSpan, BorderOrientation, ChartError, ChartScene, ChartWarning, ChartWarningSeverity, CompileOptions,
    DEFAULT_DENSE_SCATTER_RASTER_THRESHOLD, DEFAULT_FIGURE_TYPOGRAPHY, DEFAULT_RASTER_LAYER_DPI, DirectLabelMeta, DisplayLayerKind,
    DisplayOmissionReason, EXCLUDED_POINT_STROKE_COLOR, FigureTypography, FillPaint, FillRule, FitSummaryEntry, FitSummaryMetric,
    FitSummaryPlacement, FitSummarySpec, InsetCorner, LineCap, LineJoin, MarkerSizingMode, Path2D, PathCmd, PlacementCandidateScore,
    PlacementEvaluation, PlacementStrategy, PlottedPointMeta, PointPt, PositionedText, PreflightIssue, RasterContentHash, RasterLayer, RectPt,
    ResolvedFigureStyle, SceneInlayBounds, SceneInlayKind, ScenePrimitive, SceneRasterImage, SeriesDisplayAccounting, SourceCellId, StrokePaint,
    StrokePriority, TableBorderSegment, TextAnchor, TextHitKind, TextHitTarget, UNIFIED_V1_STYLE, apply_point_override, build_marker_path,
    build_marker_path_with_mode, coalesce_table_borders, detect_inlay_overlaps, emit_marker, emit_marker_with_mode, evaluate_fit_summary_placement,
    excluded_point_marker_style, extract_fit_summary_entries, fit_summary_column_widths, infer_nested_replicate_noun, infer_nested_unit_noun,
    legacy_figure_style_for_family, marker_effective_radius, measure_fit_summary_card, merge_and_dedupe_legend_entries, nested_graph_unit_summary,
    nested_graph_unit_summary_for_sheet, pluralize_nested_noun, preflight_check_scene, preflight_check_scene_for_raster, render_fit_summary_card,
    resolve_data_sheet, resolve_data_sheet_or_upstream, resolve_data_sheet_or_upstream_with_warnings, resolve_figure_style,
    resolve_layout_figure_style, select_point_override, shrink_auto_columns,
};
pub(crate) use curvebook_chart_core::{PointOverrideIndex, clamp_f64_safe, hatching, override_series_index_for_col, should_draw_excluded_points};
pub use curvebook_chart_core::{
    advisory, column_grouped, curve_geom, equation_box, figure_style, fit_summary, histogram, image_decode, markers, raster_layer, scales, scene,
    survival_cat, table_layout, xy,
};

pub use curvebook_doc::{
    CountingUnit, MembershipDiff, MembershipIdentityState, MembershipMismatch, MembershipResultState, ResolvedMembership, table_is_summary_only,
};
use curvebook_doc::{GraphSheet, LayoutSheet, ProjectDocument};
use curvebook_text::ExportTypography;

/// Resolve recorded and analyzed membership independently for every linked fit referenced by
/// `graph` (each series' `regression_overlay` plus `primary_source_sheet_id` when it points to a
/// [`curvebook_doc::ResultSheet`]), deduplicated by `ResultSheet` ID without collapsing distinct
/// fits on the same table selection into one aggregate count.
#[must_use]
pub fn resolve_graph_fit_memberships(graph: &GraphSheet, doc: &ProjectDocument) -> Vec<ResolvedMembership> {
    let mut out = Vec::new();
    let mut seen = Vec::new();
    for series in &graph.spec.series {
        if let Some(ov) = &series.regression_overlay
            && !seen.contains(&ov.result_sheet_id)
            && let Some(res) = doc.result_sheet(&ov.result_sheet_id)
        {
            seen.push(ov.result_sheet_id.clone());
            out.push(ResolvedMembership::resolve_for_result(res, doc));
        }
    }
    let primary = &graph.spec.primary_source_sheet_id;
    if !seen.contains(primary)
        && let Some(res) = doc.result_sheet(primary)
    {
        out.push(ResolvedMembership::resolve_for_result(res, doc));
    }
    out
}

/// Compile a single [`GraphSheet`] within `doc` into a resolution-independent [`ChartScene`]
/// using backward-compatible default [`CompileOptions`].
///
/// # Errors
/// Returns [`ChartError::InvalidSpec`] when required canvas dimensions or parameters are invalid.
pub fn compile_graph(graph: &GraphSheet, doc: &ProjectDocument) -> Result<ChartScene, ChartError> {
    compile_graph_with_typography(graph, doc, &CompileOptions::default(), ExportTypography::bundled_only())
}

/// Compile a single [`GraphSheet`] within `doc` into a resolution-independent [`ChartScene`]
/// with explicit [`CompileOptions`] (e.g., `R20.5` readable fit-summary layout).
///
/// # Errors
/// Returns [`ChartError::InvalidSpec`] when required canvas dimensions or parameters are invalid.
pub fn compile_graph_with_options(graph: &GraphSheet, doc: &ProjectDocument, options: &CompileOptions) -> Result<ChartScene, ChartError> {
    compile_graph_with_typography(graph, doc, options, ExportTypography::bundled_only())
}

/// Compile a single [`GraphSheet`] within `doc` into a resolution-independent [`ChartScene`]
/// with explicit [`CompileOptions`] and [`ExportTypography`] (`R32.1`).
///
/// # Errors
/// Returns [`ChartError::InvalidSpec`] when required canvas dimensions or parameters are invalid.
pub fn compile_graph_with_typography(
    graph: &GraphSheet,
    doc: &ProjectDocument,
    options: &CompileOptions,
    typography: &ExportTypography,
) -> Result<ChartScene, ChartError> {
    compile_graph_internal(graph, doc, options, typography, scene::AxisLabelSuppression::default(), true)
}

/// Compile a single [`GraphSheet`] for headless export (SVG/PDF/PNG/preview), omitting
/// per-point hover string allocations while preserving exact geometry and fit-summary placement (`CB-1157`).
///
/// # Errors
/// Returns [`ChartError::InvalidSpec`] when required canvas dimensions or parameters are invalid.
pub fn compile_graph_for_export(
    graph: &GraphSheet,
    doc: &ProjectDocument,
    options: &CompileOptions,
    typography: &ExportTypography,
) -> Result<ChartScene, ChartError> {
    let mode = if options.fit_summary.enabled { scene::HoverMetaMode::GeometryOnly } else { scene::HoverMetaMode::Disabled };
    scene::with_hover_meta_mode(mode, || compile_graph_internal(graph, doc, options, typography, scene::AxisLabelSuppression::default(), true))
}

/// Compile a [`LayoutSheet`] for headless export, omitting per-point hover string allocations (`CB-1157`).
///
/// # Errors
/// Returns [`ChartError::InvalidSpec`] or [`ChartError::ResourceLimit`] when layout parameters are invalid.
pub fn compile_layout_for_export(layout: &LayoutSheet, doc: &ProjectDocument, typography: &ExportTypography) -> Result<ChartScene, ChartError> {
    scene::with_hover_meta_mode(scene::HoverMetaMode::Disabled, || compile_layout_with_typography(layout, doc, typography))
}

pub(crate) fn compile_graph_internal(
    graph: &GraphSheet,
    doc: &ProjectDocument,
    options: &CompileOptions,
    typography: &ExportTypography,
    suppression: scene::AxisLabelSuppression,
    apply_axis_links: bool,
) -> Result<ChartScene, ChartError> {
    curvebook_chart_core::compile_graph_internal_with_dispatch(
        graph,
        doc,
        options,
        typography,
        suppression,
        apply_axis_links,
        &multivariate_layout::compile_multivariate_or_diagnostic_graph_with_typography,
    )
}

/// Compile a multi-panel [`LayoutSheet`] within `doc` into a physical-page [`ChartScene`].
///
/// # Errors
/// Returns [`ChartError::InvalidSpec`] when page dimensions are zero or non-finite.
pub fn compile_layout(layout: &LayoutSheet, doc: &ProjectDocument) -> Result<ChartScene, ChartError> {
    compile_layout_with_typography(layout, doc, ExportTypography::bundled_only())
}

/// Compile a multi-panel [`LayoutSheet`] within `doc` into a physical-page [`ChartScene`]
/// using `typography` (`R32.1`).
///
/// # Errors
/// Returns [`ChartError::InvalidSpec`] when page dimensions are zero or non-finite.
pub fn compile_layout_with_typography(layout: &LayoutSheet, doc: &ProjectDocument, typography: &ExportTypography) -> Result<ChartScene, ChartError> {
    let size = layout.spec.page_size_pt();
    if !size.width.is_finite() || !size.height.is_finite() || size.width <= 0.0 || size.height <= 0.0 {
        return Err(ChartError::InvalidSpec { message: format!("invalid layout page dimensions ({}, {})", size.width, size.height) });
    }
    multivariate_layout::compile_layout_scene_with_typography(layout, doc, typography)
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{DataSheet, GraphSheet, LayoutSheet, LayoutSpec, ProjectDocument, SheetId, SubcolumnMode, TableArchetype, XyTable};

    use super::{compile_graph, compile_layout};

    #[test]
    fn compile_graph_and_layout_smoke() {
        let mut doc = ProjectDocument::default();
        let archetype = TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 2, 12).expect("xy table"));
        let data = DataSheet::new(SheetId::new("data-1"), "Dose Response", archetype).expect("valid datasheet");
        let graph = GraphSheet::new_uninitialized_for_data(SheetId::new("graph-1"), &data).expect("valid graph");
        let layout = LayoutSheet::new(SheetId::new("layout-1"), "Figure 1", LayoutSpec::default()).expect("valid layout");
        doc.add_data_sheet(data).expect("add data");
        doc.add_graph_sheet(graph.clone()).expect("add graph");
        doc.add_layout_sheet(layout.clone()).expect("add layout");

        let g_scene = compile_graph(&graph, &doc).expect("compile graph");
        assert!(!g_scene.primitives.is_empty());

        let l_scene = compile_layout(&layout, &doc).expect("compile layout");
        assert!(l_scene.width_pt > 0.0);
    }

    #[test]
    fn text_hit_targets_populate_for_graph_and_axis_titles() {
        use super::TextHitKind;
        let mut doc = ProjectDocument::default();
        let archetype = TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 2, 6).expect("xy table"));
        let data = DataSheet::new(SheetId::new("data-1"), "Dose Response", archetype).expect("valid datasheet");
        let mut graph = GraphSheet::new_uninitialized_for_data(SheetId::new("graph-1"), &data).expect("valid graph");
        graph.spec.title = String::from("<b>IC<sub>50</sub></b> Assay");
        graph.spec.x_axis.title = String::from("Concentration (μM)");
        graph.spec.y_axis.title = String::from("Response (%)");
        graph.spec.y2_axis = Some(curvebook_doc::AxisSpec::linear("Secondary (%)"));
        doc.add_data_sheet(data).expect("add data");
        doc.add_graph_sheet(graph.clone()).expect("add graph");

        let scene = compile_graph(&graph, &doc).expect("compile graph");
        for kind in [TextHitKind::GraphTitle, TextHitKind::XAxisTitle, TextHitKind::YAxisTitle, TextHitKind::Y2AxisTitle] {
            let target = scene.text_hit_targets.iter().find(|t| t.kind == kind).expect("expected text hit target");
            assert!(target.bounds_pt.width > 0.0 && target.bounds_pt.height > 0.0);
            let hit = scene.hit_test_text_target(target.bounds_pt.center(), 0.0).expect("hit at center");
            assert_eq!(hit.kind, kind);
        }
    }

    #[test]
    fn graph_title_honors_explicit_align_directive_and_defaults_centered() {
        use super::{ScenePrimitive, TextAnchor};

        let mut doc = ProjectDocument::default();
        let archetype = TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 2, 6).expect("xy table"));
        let data = DataSheet::new(SheetId::new("data-1"), "Assay", archetype).expect("valid datasheet");
        let mut graph = GraphSheet::new_uninitialized_for_data(SheetId::new("graph-1"), &data).expect("valid graph");
        doc.add_data_sheet(data).expect("add data");

        let find_title = |scene: &super::ChartScene| {
            scene.primitives.iter().rev().find_map(|p| match p {
                ScenePrimitive::Text(t) if t.rich.plain_text() == "Dose Curve" => Some(t.clone()),
                _ => None,
            })
        };

        graph.spec.title = String::from("Dose Curve");
        let centered = compile_graph(&graph, &doc).expect("compile centered");
        let t_center = find_title(&centered).expect("centered title");
        assert_eq!(t_center.anchor, TextAnchor::Middle);
        assert!((t_center.anchor_pt.x - centered.width_pt * 0.5).abs() < 1e-6);

        graph.spec.title = String::from("<align=\"left\">Dose Curve</align>");
        let left = compile_graph(&graph, &doc).expect("compile left");
        let t_left = find_title(&left).expect("left title");
        assert_eq!(t_left.anchor, TextAnchor::Start);
        assert!((t_left.anchor_pt.x - left.plot_rect_pt.x).abs() < 1e-6);

        graph.spec.title = String::from("<align=\"right\">Dose Curve</align>");
        let right = compile_graph(&graph, &doc).expect("compile right");
        let t_right = find_title(&right).expect("right title");
        assert_eq!(t_right.anchor, TextAnchor::End);
        assert!((t_right.anchor_pt.x - right.plot_rect_pt.right()).abs() < 1e-6);
    }

    #[test]
    fn compile_layout_for_export_rejects_invalid_page_dimensions() {
        let doc = ProjectDocument::default();
        let typo = curvebook_text::ExportTypography::bundled_only();
        for (w, h) in [(0.0, 100.0), (100.0, -5.0), (f64::NAN, 100.0), (100.0, f64::INFINITY)] {
            let mut layout = LayoutSheet::new(SheetId::new("l-bad"), "Bad", LayoutSpec::default()).expect("layout");
            layout.spec.width = w;
            layout.spec.height = h;
            let err = super::compile_layout_for_export(&layout, &doc, typo).expect_err("invalid page size must fail");
            assert!(matches!(err, super::ChartError::InvalidSpec { .. }), "expected InvalidSpec for ({w}, {h}), got {err:?}");
        }
    }
}
