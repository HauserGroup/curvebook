//! Core scientific graph scene compiler for CurveBook: maps typed data tables, error-bar
//! summaries (SD, SEM, 95% CI, range, IQR), fitted regression curves, survival step functions,
//! segmented axes, and pairwise significance brackets into device-independent figure geometry.
//!
//! Layer L2 domain crate. Governing spec: `docs/implementation/graphing-and-layouts.md`.
#![forbid(unsafe_code)]
#![doc(test(attr(forbid(unsafe_code))))]
#![deny(clippy::indexing_slicing)]

pub mod advisory;
#[doc(hidden)]
pub mod cartesian;
pub mod column_grouped;
pub mod curve_geom;
pub mod equation_box;
pub mod figure_style;
pub mod fit_summary;
#[doc(hidden)]
pub mod hatching;
pub mod histogram;
pub mod image_decode;
mod linked_cache;
mod mark_ink;
pub mod markers;
pub mod raster_layer;
pub mod scales;
pub mod scene;
pub mod survival_cat;
pub mod table_layout;
pub mod xy;

use curvebook_doc::{GraphKind, GraphSheet, GraphSpec, ProjectDocument};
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
#[doc(hidden)]
#[must_use]
pub fn should_draw_excluded_points(spec: &GraphSpec) -> bool {
    !matches!(spec.figure_style.profile, curvebook_doc::FigureStyleProfile::LegacyV1) && !spec.hide_excluded_points
}

pub use column_grouped::{
    infer_nested_replicate_noun, infer_nested_unit_noun, nested_graph_unit_summary, nested_graph_unit_summary_for_sheet, pluralize_nested_noun,
};
pub use figure_style::{
    ResolvedFigureStyle, ResolvedMarkerShapeCycle, UNIFIED_V1_STYLE, legacy_figure_style_for_family, resolve_figure_style,
    resolve_layout_figure_style,
};
pub use fit_summary::{
    DEFAULT_FIGURE_TYPOGRAPHY, FigureTypography, FitSummaryEntry, FitSummaryMetric, FitSummaryPlacement, FitSummarySpec, InsetCorner,
    PlacementCandidateScore, PlacementEvaluation, PlacementStrategy, evaluate_fit_summary_placement, extract_fit_summary_entries,
    fit_summary_column_widths, measure_fit_summary_card, render_fit_summary_card,
};
pub use markers::{MarkerSizingMode, build_marker_path, build_marker_path_with_mode, emit_marker, emit_marker_with_mode, marker_effective_radius};
pub use raster_layer::{DEFAULT_DENSE_SCATTER_RASTER_THRESHOLD, DEFAULT_RASTER_LAYER_DPI, RasterLayer};
pub use scales::merge_and_dedupe_legend_entries;
pub use scene::{
    AnnotationPrimitiveSpan, ChartError, ChartScene, ChartWarning, ChartWarningSeverity, DirectLabelMeta, DisplayLayerKind, DisplayOmissionReason,
    FillPaint, FillRule, LineCap, LineJoin, Path2D, PathCmd, PlottedPointMeta, PointPt, PositionedText, PreflightIssue, RasterContentHash, RectPt,
    SceneInlayBounds, SceneInlayKind, ScenePrimitive, SceneRasterImage, SeriesDisplayAccounting, SourceCellId, StrokePaint, TextAnchor, TextHitKind,
    TextHitTarget, detect_inlay_overlaps, preflight_check_scene, preflight_check_scene_for_raster,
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
#[doc(hidden)]
#[must_use]
pub fn override_series_index_for_col(spec: &GraphSpec, sheet_id: &curvebook_doc::SheetId, col: usize) -> Option<usize> {
    if spec.series.is_empty() { Some(col) } else { spec.series.iter().position(|s| s.source_sheet_id == *sheet_id && s.data_set_index == col) }
}

/// Pre-indexed `O(1)` lookup table for [`curvebook_doc::PointStyleOverride`] and series bindings,
/// eliminating `O(N * M)` scans on high-density scatter plots (such as 50k-feature Volcano plots).
#[doc(hidden)]
pub struct PointOverrideIndex<'a> {
    empty: bool,
    overrides: std::collections::HashMap<(usize, usize, Option<usize>), &'a curvebook_doc::PointStyleOverride>,
    series_by_col: std::collections::HashMap<(&'a curvebook_doc::SheetId, usize), usize>,
    has_series: bool,
}

impl<'a> PointOverrideIndex<'a> {
    /// Build an index from `spec` (`O(1)` zero-allocation fast path when `point_overrides` is empty).
    #[must_use]
    pub fn new(spec: &'a GraphSpec) -> Self {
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
    pub const fn is_empty(&self) -> bool {
        self.empty
    }

    /// Return `true` when any override exists for `(sheet_id, col, point_index, subcol)`.
    #[inline]
    #[must_use]
    pub fn has_override_for_col(&self, sheet_id: &curvebook_doc::SheetId, col: usize, point_index: usize, subcol: Option<usize>) -> bool {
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
    pub fn is_point_hidden(&self, series_index: usize, point_index: usize, subcol: Option<usize>) -> bool {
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
    pub fn resolve_marker_for_cell(&self, series_index: usize, point_index: usize, subcol: Option<usize>, base: MarkerStyle) -> Option<MarkerStyle> {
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
    pub fn resolve_marker_for_col(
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
#[doc(hidden)]
#[must_use]
pub fn clamp_f64_safe(value: f64, min: f64, max: f64) -> f64 {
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
    doc.data_sheet(id).or_else(|| doc.result_sheet(id).filter(|res| res.is_computed_readable()).and_then(|res| res.analyzable_data.as_ref()))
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
            curvebook_doc::ResultStatus::UpToDate | curvebook_doc::ResultStatus::FrozenStale => {}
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

/// Explicit opt-in compilation options for `compile_graph_with_options` (`R20.5`).
///
/// [`CompileOptions::default()`] keeps `fit_summary.enabled == false` so existing saved figures
/// and SVG/PDF/PNG export goldens remain bit-identical.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct CompileOptions {
    /// Optional readable fit-summary card placement and decoupled figure typography.
    pub fit_summary: FitSummarySpec,
}

fn resolve_linked_graph_for_compile<'a, F>(
    graph: &'a GraphSheet,
    doc: &ProjectDocument,
    options: &CompileOptions,
    typography: &ExportTypography,
    on_multivariate: &F,
) -> std::borrow::Cow<'a, GraphSheet>
where
    F: Fn(&GraphSheet, &ProjectDocument, &mut ChartScene, &ExportTypography) -> Result<(), ChartError>,
{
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
    // AND reuse across repeated linked-graph exports via the fingerprint-keyed thread-local cache (CB-1702).
    let mut member_domains: std::collections::HashMap<&curvebook_doc::SheetId, Option<linked_cache::DomainPair>> = std::collections::HashMap::new();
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
                let fp = linked_cache::linked_member_fingerprint(member_graph, doc, options);
                if let Some(cached) = linked_cache::lookup_linked_domain(fp) {
                    return cached;
                }
                let computed = scene::with_hover_meta_mode(scene::HoverMetaMode::Disabled, || {
                    compile_graph_internal_with_dispatch(
                        member_graph,
                        doc,
                        options,
                        typography,
                        scene::AxisLabelSuppression::default(),
                        false,
                        on_multivariate,
                    )
                })
                .ok()
                .map(|scene| (scene.resolved_x_domain, scene.resolved_y_domain));
                linked_cache::store_linked_domain(fp, computed);
                computed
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

/// Core graph compilation entry point with caller-supplied multivariate/diagnostic dispatch.
///
/// # Errors
/// Returns [`ChartError`] when canvas dimensions, specifications, or scene budgets are invalid.
#[doc(hidden)]
pub fn compile_graph_internal_with_dispatch<F>(
    graph: &GraphSheet,
    doc: &ProjectDocument,
    options: &CompileOptions,
    typography: &ExportTypography,
    suppression: scene::AxisLabelSuppression,
    apply_axis_links: bool,
    on_multivariate: &F,
) -> Result<ChartScene, ChartError>
where
    F: Fn(&GraphSheet, &ProjectDocument, &mut ChartScene, &ExportTypography) -> Result<(), ChartError>,
{
    let resolved_graph = if apply_axis_links {
        resolve_linked_graph_for_compile(graph, doc, options, typography, on_multivariate)
    } else {
        std::borrow::Cow::Borrowed(graph)
    };
    let graph = resolved_graph.as_ref();
    let size = graph.spec.canvas_size_pt;
    if !size.width.is_finite() || !size.height.is_finite() || size.width <= 0.0 || size.height <= 0.0 {
        return Err(ChartError::InvalidSpec { message: format!("invalid graph canvas dimensions ({}, {})", size.width, size.height) });
    }
    let mut scene = ChartScene::new(graph.id.as_str(), graph.title.clone(), size.width, size.height, graph.spec.paper_fill);

    scene::with_axis_label_suppression(suppression, || -> Result<(), ChartError> {
        scales::with_file_hook_sheet_name(Some(graph.title.as_str()), || -> Result<(), ChartError> {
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
                    on_multivariate(graph, doc, &mut scene, typography)?;
                }
            }
            Ok(())
        })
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
    advisory::append_display_omission_warnings(&mut scene);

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
    mark_ink::apply_mark_ink(&mut scene);

    Ok(scene)
}

#[cfg(test)]
fn reject_multivariate(
    _graph: &GraphSheet,
    _doc: &ProjectDocument,
    _scene: &mut ChartScene,
    _typography: &ExportTypography,
) -> Result<(), ChartError> {
    Err(ChartError::InvalidSpec { message: String::from("multivariate/diagnostic graph kind requires curvebook-chart") })
}

#[cfg(test)]
pub(crate) fn compile_graph(graph: &GraphSheet, doc: &ProjectDocument) -> Result<ChartScene, ChartError> {
    compile_graph_internal(graph, doc, &CompileOptions::default(), ExportTypography::bundled_only(), scene::AxisLabelSuppression::default(), true)
}

#[cfg(test)]
pub(crate) fn compile_graph_internal(
    graph: &GraphSheet,
    doc: &ProjectDocument,
    options: &CompileOptions,
    typography: &ExportTypography,
    suppression: scene::AxisLabelSuppression,
    apply_axis_links: bool,
) -> Result<ChartScene, ChartError> {
    compile_graph_internal_with_dispatch(graph, doc, options, typography, suppression, apply_axis_links, &reject_multivariate)
}

#[cfg(test)]
pub(crate) fn compile_graph_for_export(
    graph: &GraphSheet,
    doc: &ProjectDocument,
    options: &CompileOptions,
    typography: &ExportTypography,
) -> Result<ChartScene, ChartError> {
    let mode = if options.fit_summary.enabled { scene::HoverMetaMode::GeometryOnly } else { scene::HoverMetaMode::Disabled };
    scene::with_hover_meta_mode(mode, || compile_graph_internal(graph, doc, options, typography, scene::AxisLabelSuppression::default(), true))
}
