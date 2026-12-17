//! Scientific graph scene compiler for CurveBook: maps typed data tables, error-bar summaries
//! (SD, SEM, 95% CI, range, IQR), fitted regression curves, survival step functions, segmented axes
//! and pairwise significance brackets into device-independent figure geometry.
//!
//! Layer L2 domain crate. Governing spec: `docs/implementation/graphing-and-layouts.md`.
#![forbid(unsafe_code)]
#![doc(test(attr(forbid(unsafe_code))))]
#![deny(clippy::indexing_slicing)]

pub mod advisory;
pub(crate) mod cartesian;
pub mod column_grouped;
pub mod curve_geom;
pub mod equation_box;
pub mod figure_style;
pub mod fit_summary;
pub(crate) mod hatching;
pub mod histogram;
pub mod image_decode;
pub mod markers;
pub mod multivariate_layout;
pub mod raster_layer;
pub mod scales;
pub mod scene;
pub mod survival_cat;
pub mod table_layout;
pub mod xy;

use curvebook_doc::{GraphKind, GraphSheet, GraphSpec, LayoutSheet, ProjectDocument};
use curvebook_math::SafeClamp;
use curvebook_palette::{MarkerFillMode, MarkerShape, MarkerStyle, Rgba8};
use curvebook_text::ExportTypography;

/// Neutral grey stroke colour for excluded numeric observations (`docs/figure-design.md` `F4.3`).
pub const EXCLUDED_POINT_STROKE_COLOR: Rgba8 = Rgba8::rgb(130, 136, 146);

/// Canonical open grey marker style for excluded numeric observations (`docs/figure-design.md` `F4.3`).
#[must_use]
pub fn excluded_point_marker_style(size_pt: f64) -> MarkerStyle {
    MarkerStyle {
        shape: MarkerShape::Circle,
        fill_mode: MarkerFillMode::Open,
        size_pt: if size_pt.is_finite() && size_pt > 0.0 { size_pt } else { 5.0 },
        fill_color: Rgba8::TRANSPARENT,
        stroke_color: EXCLUDED_POINT_STROKE_COLOR,
        stroke_width_pt: 1.0,
    }
}

/// Returns `true` when excluded numeric observations should be drawn as open grey marks (`F4.3`, `F2.11`).
#[must_use]
pub(crate) fn should_draw_excluded_points(spec: &GraphSpec) -> bool {
    !matches!(spec.figure_style.profile, curvebook_doc::FigureStyleProfile::LegacyV1) && !spec.hide_excluded_points
}
pub use column_grouped::{infer_nested_replicate_noun, infer_nested_unit_noun, nested_graph_unit_summary, pluralize_nested_noun};
pub use figure_style::{ResolvedFigureStyle, UNIFIED_V1_STYLE, legacy_figure_style_for_family, resolve_figure_style, resolve_layout_figure_style};
pub use fit_summary::{
    DEFAULT_FIGURE_TYPOGRAPHY, FigureTypography, FitSummaryEntry, FitSummaryMetric, FitSummaryPlacement, FitSummarySpec, InsetCorner,
    PlacementCandidateScore, PlacementEvaluation, PlacementStrategy, evaluate_fit_summary_placement, extract_fit_summary_entries,
    fit_summary_column_widths, measure_fit_summary_card, render_fit_summary_card,
};
pub use markers::{MarkerSizingMode, build_marker_path, build_marker_path_with_mode, emit_marker, emit_marker_with_mode, marker_effective_radius};
pub use raster_layer::{DEFAULT_DENSE_SCATTER_RASTER_THRESHOLD, DEFAULT_RASTER_LAYER_DPI, RasterLayer};
pub use scales::merge_and_dedupe_legend_entries;
pub use scene::{
    AnnotationPrimitiveSpan, ChartError, ChartScene, ChartWarning, ChartWarningSeverity, DirectLabelMeta, FillPaint, FillRule, LineCap, LineJoin,
    Path2D, PathCmd, PlottedPointMeta, PointPt, PositionedText, PreflightIssue, RasterContentHash, RectPt, ScenePrimitive, SceneRasterImage,
    SourceCellId, StrokePaint, TextAnchor, TextHitKind, TextHitTarget, preflight_check_scene, preflight_check_scene_for_raster,
};
pub use table_layout::{BorderOrientation, StrokePriority, TableBorderSegment, coalesce_table_borders, shrink_auto_columns};

use serde::{Deserialize, Serialize};

/// Select the effective [`curvebook_doc::PointStyleOverride`] from `overrides`,
/// matching `(series_index, point_index)` and optional replicate subcolumn `subcol`.
///
/// Prefers exact `subcol` matches over wildcard (`None`) overrides so editing or hiding
/// one replicate never leaks onto sibling replicates in the same row.
#[must_use]
pub fn select_point_override(
    overrides: &[curvebook_doc::PointStyleOverride],
    series_index: usize,
    point_index: usize,
    subcol: Option<usize>,
    override_subcol: impl Fn(&curvebook_doc::PointStyleOverride) -> Option<usize>,
) -> Option<&curvebook_doc::PointStyleOverride> {
    if let Some(target_sub) = subcol
        && let Some(exact) =
            overrides.iter().rfind(|ov| ov.series_index == series_index && ov.point_index == point_index && override_subcol(ov) == Some(target_sub))
    {
        return Some(exact);
    }
    overrides.iter().rfind(|ov| ov.series_index == series_index && ov.point_index == point_index && override_subcol(ov).is_none())
}

/// Apply a [`curvebook_doc::PointStyleOverride`] onto `base`.
///
/// Returns `None` when the point override hides the point (`hidden == true`).
#[must_use]
pub fn apply_point_override(ov: &curvebook_doc::PointStyleOverride, mut base: MarkerStyle) -> Option<MarkerStyle> {
    if ov.hidden {
        return None;
    }
    if let Some(color) = ov.color {
        base.fill_color = color;
        base.stroke_color = color;
    }
    if let Some(fill_color) = ov.fill_color {
        base.fill_color = fill_color;
    }
    if let Some(symbol) = ov.symbol {
        base.shape = symbol;
    }
    if let Some(size_pt) = ov.size_pt
        && size_pt.is_finite()
        && size_pt > 0.0
    {
        base.size_pt = size_pt;
    }
    if let Some(border_width_pt) = ov.border_width_pt
        && border_width_pt.is_finite()
        && border_width_pt >= 0.0
    {
        base.stroke_width_pt = border_width_pt;
    }
    if let Some(fill_mode) = ov.fill_mode {
        base.fill_mode = fill_mode;
    }
    Some(base)
}

/// Resolve the canonical `PointStyleOverride::series_index` for `(sheet_id, col)` on `spec`.
///
/// When `spec.series` is non-empty, returns the zero-based slot index of the matching entry in
/// `spec.series` (`None` when no slot binds `(sheet_id, col)`). Falls back to `Some(col)` ONLY
/// when `spec.series.is_empty()` (e.g., `MultipleVariables` or unseeded `Diagnostic` plots).
#[must_use]
pub(crate) fn override_series_index_for_col(spec: &GraphSpec, sheet_id: &curvebook_doc::SheetId, col: usize) -> Option<usize> {
    if spec.series.is_empty() { Some(col) } else { spec.series.iter().position(|s| s.source_sheet_id == *sheet_id && s.data_set_index == col) }
}

/// Pre-indexed `O(1)` lookup table for [`curvebook_doc::PointStyleOverride`] and series bindings,
/// eliminating `O(N * M)` scans on high-density scatter plots (such as 50k-feature Volcano plots).
pub(crate) struct PointOverrideIndex<'a> {
    empty: bool,
    overrides: std::collections::HashMap<(usize, usize, Option<usize>), &'a curvebook_doc::PointStyleOverride>,
    series_by_col: std::collections::HashMap<(&'a curvebook_doc::SheetId, usize), usize>,
    has_series: bool,
}

impl<'a> PointOverrideIndex<'a> {
    /// Build an index from `spec` (`O(1)` zero-allocation fast path when `point_overrides` is empty).
    #[must_use]
    pub(crate) fn new(spec: &'a GraphSpec) -> Self {
        if spec.point_overrides.is_empty() {
            return Self {
                empty: true,
                overrides: std::collections::HashMap::new(),
                series_by_col: std::collections::HashMap::new(),
                has_series: !spec.series.is_empty(),
            };
        }
        let mut overrides = std::collections::HashMap::with_capacity(spec.point_overrides.len());
        for ov in &spec.point_overrides {
            overrides.insert((ov.series_index, ov.point_index, ov.subcol), ov);
        }
        let mut series_by_col = std::collections::HashMap::with_capacity(spec.series.len());
        for (idx, s) in spec.series.iter().enumerate() {
            series_by_col.entry((&s.source_sheet_id, s.data_set_index)).or_insert(idx);
        }
        Self { empty: false, overrides, series_by_col, has_series: !spec.series.is_empty() }
    }

    /// Return `true` when the graph specification has no per-point style overrides.
    #[inline]
    #[must_use]
    pub(crate) const fn is_empty(&self) -> bool {
        self.empty
    }

    /// Return `true` when any override exists for `(sheet_id, col, point_index, subcol)`.
    #[inline]
    #[must_use]
    pub(crate) fn has_override_for_col(&self, sheet_id: &curvebook_doc::SheetId, col: usize, point_index: usize, subcol: Option<usize>) -> bool {
        if self.empty {
            return false;
        }
        let Some(series_index) = self.series_index_for_col(sheet_id, col) else {
            return false;
        };
        if let Some(sc) = subcol
            && self.overrides.contains_key(&(series_index, point_index, Some(sc)))
        {
            return true;
        }
        self.overrides.contains_key(&(series_index, point_index, None))
    }

    #[inline]
    fn series_index_for_col(&self, sheet_id: &curvebook_doc::SheetId, col: usize) -> Option<usize> {
        if !self.has_series { Some(col) } else { self.series_by_col.get(&(sheet_id, col)).copied() }
    }

    /// Return `true` when the resolved override for `(series_index, point_index, subcol)` hides the point.
    #[inline]
    #[must_use]
    pub(crate) fn is_point_hidden(&self, series_index: usize, point_index: usize, subcol: Option<usize>) -> bool {
        if self.empty {
            return false;
        }
        if let Some(sc) = subcol
            && let Some(ov) = self.overrides.get(&(series_index, point_index, Some(sc)))
        {
            return ov.hidden;
        }
        self.overrides.get(&(series_index, point_index, None)).is_some_and(|ov| ov.hidden)
    }

    /// Resolve the effective marker style for `(series_index, point_index, subcol)` in `O(1)` time,
    /// returning `None` if hidden.
    #[inline]
    #[must_use]
    pub(crate) fn resolve_marker_for_cell(
        &self,
        series_index: usize,
        point_index: usize,
        subcol: Option<usize>,
        base: MarkerStyle,
    ) -> Option<MarkerStyle> {
        if self.empty {
            return Some(base);
        }
        if let Some(sc) = subcol
            && let Some(ov) = self.overrides.get(&(series_index, point_index, Some(sc)))
        {
            return apply_point_override(ov, base);
        }
        if let Some(ov) = self.overrides.get(&(series_index, point_index, None)) {
            return apply_point_override(ov, base);
        }
        Some(base)
    }

    /// Resolve the effective marker style in `O(1)` time, returning `None` if hidden.
    #[inline]
    #[must_use]
    pub(crate) fn resolve_marker_for_col(
        &self,
        sheet_id: &curvebook_doc::SheetId,
        col: usize,
        point_index: usize,
        subcol: Option<usize>,
        base: MarkerStyle,
    ) -> Option<MarkerStyle> {
        if self.empty {
            return Some(base);
        }
        let Some(series_index) = self.series_index_for_col(sheet_id, col) else {
            return Some(base);
        };
        self.resolve_marker_for_cell(series_index, point_index, subcol, base)
    }
}

/// Clamp `value` into `[min, max]` without panicking if `min > max` or any argument is `NaN`.
#[must_use]
pub(crate) fn clamp_f64_safe(value: f64, min: f64, max: f64) -> f64 {
    if min.is_nan() && max.is_nan() {
        return if value.is_nan() { 0.0 } else { value };
    }
    if min.is_nan() {
        return if value.is_nan() { max } else { value.min(max) };
    }
    if max.is_nan() {
        return if value.is_nan() { min } else { value.max(min) };
    }
    let (lo, hi) = if min <= max { (min, max) } else { (max, min) };
    if value.is_nan() { lo } else { value.clamp_or_lo(lo, hi) }
}

/// Resolve a [`curvebook_doc::DataSheet`] directly from `doc.data_sheets` or from an
/// [`curvebook_doc::ResultStatus::UpToDate`] [`curvebook_doc::ResultSheet`]'s
/// [`curvebook_doc::ResultSheet::analyzable_data`].
///
/// Returns `None` for [`curvebook_doc::ResultStatus::Dirty`] or
/// [`curvebook_doc::ResultStatus::Failed`] result sheets so stale derived tables are never
/// silently rendered (`GAP-01-03` / `R19.5`).
#[must_use]
pub fn resolve_data_sheet<'a>(doc: &'a ProjectDocument, id: &curvebook_doc::SheetId) -> Option<&'a curvebook_doc::DataSheet> {
    doc.data_sheet(id).or_else(|| doc.result_sheet(id).filter(|res| res.is_computed_up_to_date()).and_then(|res| res.analyzable_data.as_ref()))
}

/// Resolve a [`curvebook_doc::DataSheet`] for `id`, checking top-level `data_sheets` first, then
/// an [`curvebook_doc::ResultStatus::UpToDate`] non-imported
/// [`curvebook_doc::ResultSheet::analyzable_data`], and walking upstream `analysis.source_sheet_id`
/// links iteratively with cycle protection only when `analyzable_data` is `None`.
///
/// When `warnings` is `Some`, appends deduplicated `"failed_result_sheet"` or
/// `"pending_analysis_result"` warnings if resolution stops at a `Failed` or `Dirty` result sheet.
/// Returns `None` if `id` (or any intermediate result sheet along the chain) is
/// [`curvebook_doc::ResultStatus::Dirty`], [`curvebook_doc::ResultStatus::Failed`],
/// or an imported snapshot (`res.provenance.is_imported()` or `Imported`/`ImportedStale`),
/// or if a dependency cycle is encountered (`GAP-01-03` / `R19.5`).
#[must_use]
pub fn resolve_data_sheet_or_upstream_with_warnings<'a>(
    doc: &'a ProjectDocument,
    id: &curvebook_doc::SheetId,
    mut warnings: Option<&mut Vec<ChartWarning>>,
) -> Option<&'a curvebook_doc::DataSheet> {
    let mut visited = std::collections::HashSet::new();
    let mut cursor = id;
    while visited.insert(cursor) {
        if let Some(ds) = doc.data_sheet(cursor) {
            return Some(ds);
        }
        let res = doc.result_sheet(cursor)?;
        if res.provenance.is_imported() {
            return None;
        }
        match &res.status {
            curvebook_doc::ResultStatus::UpToDate => {}
            curvebook_doc::ResultStatus::Failed { .. } => {
                if let Some(warn_list) = warnings.as_deref_mut() {
                    let msg = format!("result sheet '{}' failed; omitted stale analysis results", res.id);
                    if !warn_list.iter().any(|w| w.code == "failed_result_sheet" && w.message == msg) {
                        warn_list.push(ChartWarning::new("failed_result_sheet", msg));
                    }
                }
                return None;
            }
            curvebook_doc::ResultStatus::Dirty => {
                if let Some(warn_list) = warnings.as_deref_mut() {
                    let msg = format!("result sheet '{}' is pending recalculation; omitted stale analysis results", res.id);
                    if !warn_list.iter().any(|w| w.code == "pending_analysis_result" && w.message == msg) {
                        warn_list.push(ChartWarning::new("pending_analysis_result", msg));
                    }
                }
                return None;
            }
            curvebook_doc::ResultStatus::Imported | curvebook_doc::ResultStatus::ImportedStale => return None,
        }
        if let Some(analyzable) = res.analyzable_data.as_ref() {
            return Some(analyzable);
        }
        let next = res.analysis.source_sheet_id.as_ref()?;
        cursor = next;
    }
    None
}

/// Resolve a [`curvebook_doc::DataSheet`] for `id`, checking top-level `data_sheets` first, then
/// an [`curvebook_doc::ResultStatus::UpToDate`] [`curvebook_doc::ResultSheet::analyzable_data`],
/// and walking upstream `analysis.source_sheet_id` links iteratively with cycle protection only
/// when `analyzable_data` is `None`.
///
/// Returns `None` if `id` (or any intermediate result sheet along the chain) is
/// [`curvebook_doc::ResultStatus::Dirty`], [`curvebook_doc::ResultStatus::Failed`],
/// or an imported snapshot, or if a dependency cycle is encountered (`GAP-01-03` / `R19.5`).
#[must_use]
pub fn resolve_data_sheet_or_upstream<'a>(doc: &'a ProjectDocument, id: &curvebook_doc::SheetId) -> Option<&'a curvebook_doc::DataSheet> {
    resolve_data_sheet_or_upstream_with_warnings(doc, id, None)
}

/// Explicit opt-in compilation options for [`compile_graph_with_options`] (`R20.5`).
///
/// [`CompileOptions::default()`] keeps `fit_summary.enabled == false` so existing saved figures
/// and SVG/PDF/PNG export goldens remain bit-identical.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct CompileOptions {
    /// Optional readable fit-summary card placement and decoupled figure typography.
    pub fit_summary: FitSummarySpec,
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
    scene::with_hover_meta_mode(scene::HoverMetaMode::Disabled, || multivariate_layout::compile_layout_scene_with_typography(layout, doc, typography))
}

fn resolve_linked_graph_for_compile<'a>(
    graph: &'a GraphSheet,
    doc: &ProjectDocument,
    options: &CompileOptions,
    typography: &ExportTypography,
) -> std::borrow::Cow<'a, GraphSheet> {
    use curvebook_doc::AxisSlot;
    if doc.axis_link_groups.is_empty() {
        return std::borrow::Cow::Borrowed(graph);
    }
    let x_group = doc.axis_link_group_for_graph(&graph.id, AxisSlot::X);
    let y_group = doc.axis_link_group_for_graph(&graph.id, AxisSlot::Y);
    if x_group.is_none() && y_group.is_none() {
        return std::borrow::Cow::Borrowed(graph);
    }

    let mut effective = graph.clone();
    // Unlinked member domains are slot-independent: compile each member at most once per call
    // and reuse the `(x, y)` domains for both the X and Y link groups.
    let mut member_domains: std::collections::HashMap<&curvebook_doc::SheetId, Option<DomainPair>> = std::collections::HashMap::new();
    type DomainPair = (Option<(f64, f64)>, Option<(f64, f64)>);
    for (slot, group_opt) in [(AxisSlot::X, x_group), (AxisSlot::Y, y_group)] {
        let Some(group) = group_opt else { continue };
        if !effective.spec.axis_is_linkable(slot) {
            continue;
        }
        if let Some((lo, hi)) = group.manual_limits {
            if lo.is_finite() && hi.is_finite() && lo < hi {
                let axis = effective.spec.axis_for_slot_mut(slot);
                if axis.segments.len() == 1
                    && let Some(seg) = axis.segments.first_mut()
                {
                    seg.min = Some(lo);
                    seg.max = Some(hi);
                }
            }
            continue;
        }
        if group.members.len() < 2 {
            continue;
        }
        let mut union_lo = f64::INFINITY;
        let mut union_hi = f64::NEG_INFINITY;
        for member_id in &group.members {
            let pair = *member_domains.entry(member_id).or_insert_with(|| {
                let member_graph = doc.graph_sheet(member_id)?;
                scene::with_hover_meta_mode(scene::HoverMetaMode::Disabled, || {
                    compile_graph_internal(member_graph, doc, options, typography, scene::AxisLabelSuppression::default(), false)
                })
                .ok()
                .map(|scene| (scene.resolved_x_domain, scene.resolved_y_domain))
            });
            let Some((x_domain, y_domain)) = pair else { continue };
            let domain = match slot {
                AxisSlot::X => x_domain,
                AxisSlot::Y => y_domain,
            };
            if let Some((lo, hi)) = domain
                && lo.is_finite()
                && hi.is_finite()
                && lo < hi
            {
                union_lo = union_lo.min(lo);
                union_hi = union_hi.max(hi);
            }
        }
        if union_lo.is_finite() && union_hi.is_finite() && union_lo < union_hi {
            let axis = effective.spec.axis_for_slot_mut(slot);
            if axis.segments.len() == 1 {
                if let Some(seg) = axis.segments.first_mut() {
                    if seg.min.is_none() {
                        seg.min = Some(union_lo);
                    }
                    if seg.max.is_none() {
                        seg.max = Some(union_hi);
                    }
                }
            } else {
                if let Some(first) = axis.segments.first_mut()
                    && first.min.is_none()
                {
                    first.min = Some(union_lo);
                }
                if let Some(last) = axis.segments.last_mut()
                    && last.max.is_none()
                {
                    last.max = Some(union_hi);
                }
            }
        }
    }
    std::borrow::Cow::Owned(effective)
}

pub(crate) fn compile_graph_internal(
    graph: &GraphSheet,
    doc: &ProjectDocument,
    options: &CompileOptions,
    typography: &ExportTypography,
    suppression: scene::AxisLabelSuppression,
    apply_axis_links: bool,
) -> Result<ChartScene, ChartError> {
    let resolved_graph =
        if apply_axis_links { resolve_linked_graph_for_compile(graph, doc, options, typography) } else { std::borrow::Cow::Borrowed(graph) };
    let graph = resolved_graph.as_ref();
    let size = graph.spec.canvas_size_pt;
    if !size.width.is_finite() || !size.height.is_finite() || size.width <= 0.0 || size.height <= 0.0 {
        return Err(ChartError::InvalidSpec { message: format!("invalid graph canvas dimensions ({}, {})", size.width, size.height) });
    }
    let mut scene = ChartScene::new(graph.id.as_str(), graph.title.clone(), size.width, size.height, graph.spec.paper_fill);

    scene::with_axis_label_suppression(suppression, || -> Result<(), ChartError> {
        match graph.spec.kind {
            GraphKind::Xy => xy::compile_xy_graph_with_options_and_typography(graph, doc, options, &mut scene, typography)?,
            GraphKind::Column | GraphKind::Grouped => {
                column_grouped::compile_column_or_grouped_graph_with_typography(graph, doc, &mut scene, typography)?
            }
            GraphKind::Survival | GraphKind::Contingency | GraphKind::PartsOfWhole => {
                survival_cat::compile_survival_or_categorical_graph_with_typography(graph, doc, &mut scene, typography)?;
            }
            GraphKind::Histogram => histogram::compile_histogram_graph_with_typography(graph, doc, &mut scene, typography)?,
            GraphKind::MultipleVariables | GraphKind::Diagnostic(_) => {
                multivariate_layout::compile_multivariate_or_diagnostic_graph_with_typography(graph, doc, &mut scene, typography)?;
            }
        }
        Ok(())
    })?;

    if let Some(res) = doc.result_sheet(&graph.spec.primary_source_sheet_id)
        && matches!(res.status, curvebook_doc::ResultStatus::Dirty)
    {
        let primary_token = format!("'{}'", graph.spec.primary_source_sheet_id);
        scene.warnings.retain(|w| !(w.code == "missing_source_sheet" && w.message.contains(&primary_token)));
        if !scene.warnings.iter().any(|w| w.code.starts_with("pending_") && w.message.contains(&primary_token)) {
            scene.warnings.push(ChartWarning::new(
                "pending_source_result",
                format!("source result sheet '{}' is pending recalculation; derived data omitted", graph.spec.primary_source_sheet_id),
            ));
        }
    }

    advisory::append_advisory_warnings(graph, doc, &mut scene);

    let style = resolve_figure_style(doc, &graph.spec);
    if !graph.spec.title.trim().is_empty() {
        let info_id = xy::primary_info_sheet_id(doc, &graph.spec.primary_source_sheet_id);
        let (anchor_x, anchor) = match curvebook_text::parse_explicit_text_align(&graph.spec.title) {
            Some(curvebook_text::TextBoxAlign::Left) => (scene.plot_rect_pt.x, TextAnchor::Start),
            Some(curvebook_text::TextBoxAlign::Right) => (scene.plot_rect_pt.right(), TextAnchor::End),
            Some(curvebook_text::TextBoxAlign::Center) | None => (scene.width_pt * 0.5, TextAnchor::Middle),
        };
        let positioned = PositionedText {
            rich: xy::expand_doc_text(&graph.spec.title, doc, info_id),
            anchor_pt: PointPt::new(anchor_x, 18.0),
            anchor,
            font_size_pt: style.title_pt,
            rotation_deg: 0.0,
            color: Rgba8::BLACK,
        };
        if let Some(bounds_pt) = scene::text_primitive_bounds_pt(&positioned, typography) {
            scene.text_hit_targets.push(TextHitTarget {
                kind: TextHitKind::GraphTitle,
                bounds_pt,
                font_size_pt: positioned.font_size_pt,
                rotation_deg: positioned.rotation_deg,
            });
        }
        scene.primitives.push(ScenePrimitive::Text(positioned));
    }
    scales::dispersion::emit_dispersion_subtitle(&graph.spec, doc, &style, typography, &mut scene);

    Ok(scene)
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
}
