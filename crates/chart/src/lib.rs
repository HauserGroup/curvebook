//! Scientific graph scene compiler for CurveBook: maps typed data tables, error-bar summaries
//! (SD, SEM, 95% CI, range, IQR), fitted regression curves, survival step functions, segmented axes
//! and pairwise significance brackets into device-independent figure geometry.
//!
//! Layer L2 domain crate. Governing spec: `docs/implementation/graphing-and-layouts.md`.
#![forbid(unsafe_code)]
#![deny(clippy::indexing_slicing)]

pub mod column_grouped;
pub mod equation_box;
pub mod figure_style;
pub mod fit_summary;
pub mod histogram;
pub mod image_decode;
pub mod markers;
pub mod multivariate_layout;
pub mod scales;
pub mod scene;
pub mod survival_cat;
pub mod xy;

use curvebook_doc::{GraphKind, GraphSheet, GraphSpec, LayoutSheet, ProjectDocument};
use curvebook_math::SafeClamp;
use curvebook_palette::{MarkerStyle, Rgba8};
use curvebook_text::ExportTypography;
pub use figure_style::{ResolvedFigureStyle, UNIFIED_V1_STYLE, legacy_figure_style_for_family, resolve_figure_style, resolve_layout_figure_style};
pub use fit_summary::{
    DEFAULT_FIGURE_TYPOGRAPHY, FigureTypography, FitSummaryEntry, FitSummaryMetric, FitSummaryPlacement, FitSummarySpec, InsetCorner,
    PlacementCandidateScore, PlacementEvaluation, PlacementStrategy, evaluate_fit_summary_placement, extract_fit_summary_entries,
    measure_fit_summary_card, render_fit_summary_card,
};
pub use scene::{
    ChartError, ChartScene, ChartWarning, FillPaint, FillRule, LineCap, LineJoin, Path2D, PathCmd, PlottedPointMeta, PointPt, PositionedText,
    PreflightIssue, RectPt, ScenePrimitive, SceneRasterImage, SourceCellId, StrokePaint, TextAnchor, TextHitKind, TextHitTarget,
    preflight_check_scene,
};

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

/// High-level graph families corresponding to typed scientific data tables.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GraphFamily {
    XyScatterAndLine,
    ColumnBarBoxViolin,
    GroupedComparison,
    ContingencyBar,
    SurvivalKaplanMeier,
    PartsOfWhole,
    MultipleVariablesBubbleHeatmap,
    NestedSubcolumn,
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
    let size = graph.spec.canvas_size_pt;
    if !size.width.is_finite() || !size.height.is_finite() || size.width <= 0.0 || size.height <= 0.0 {
        return Err(ChartError::InvalidSpec { message: format!("invalid graph canvas dimensions ({}, {})", size.width, size.height) });
    }
    let mut scene = ChartScene::new(graph.id.as_str(), graph.title.clone(), size.width, size.height, graph.spec.paper_fill);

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

    if !graph.spec.title.trim().is_empty() {
        let style = resolve_figure_style(doc, &graph.spec);
        let info_id = xy::primary_info_sheet_id(doc, &graph.spec.primary_source_sheet_id);
        let positioned = PositionedText {
            rich: xy::expand_doc_text(&graph.spec.title, doc, info_id),
            anchor_pt: PointPt::new(scene.width_pt * 0.5, 18.0),
            anchor: TextAnchor::Middle,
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

    use super::{GraphFamily, compile_graph, compile_layout};

    #[test]
    fn eight_graph_families_defined() {
        assert_ne!(GraphFamily::XyScatterAndLine, GraphFamily::SurvivalKaplanMeier);
    }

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
}
