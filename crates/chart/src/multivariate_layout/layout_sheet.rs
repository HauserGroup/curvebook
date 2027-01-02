//! Multi-panel publication `LayoutSheet` scene compilation, origin alignment, and budget guards.

use std::collections::BTreeMap;

use curvebook_doc::{FigureStyleProfile, LayoutItem, LayoutSheet, MAX_IMAGE_PIXELS, ProjectDocument, SheetId, SizePt};
use curvebook_palette::{LineDashStyle, Rgba8};
use curvebook_text::{ExportTypography, RichText, parse_markup};

use super::layout_vocab::{
    VisualVocabulary, apply_layout_visual_vocabulary, build_layout_visual_vocabulary, compute_grid_label_suppressions, suppression_key,
};
use super::panel_order::{PanelOrder, collect_live_graph_metas, resolve_panel_order};
pub use super::protrusions::ResolvedLayoutPanelMetrics;
use super::protrusions::{ProtrusionCompileCtx, collect_resolved_panel_metrics, compile_protrusion_grid_layout};
use super::shared_legend::{
    LegendSizeLimit, compute_freeform_shared_legend_rect, emit_shared_legend_primitives, prepare_layout_shared_legend,
    warn_if_shared_legend_overlaps_panels,
};
use crate::ResolvedFigureStyle;
use crate::scales::legend_merge::PreparedSharedLegend;
use crate::scales::parse_multiline_markup;
use crate::scene::{
    ChartError, ChartScene, ChartWarning, FillPaint, LayoutCompileOverrides, Path2D, PathCmd, PlottedPointMeta, PointPt, PositionedText, RectPt,
    ScenePrimitive, TextAnchor, check_layout_primitive_budget, with_layout_overrides,
};
use crate::survival_cat::{resolve_graph_text, solid_stroke};
use crate::xy::{EmbeddedTableDrawSpec, render_styled_embedded_table_with_typography};

// ============================================================================
// 3. Multi-Panel LayoutSheet Compilation (Gap G11)
// ============================================================================

pub use crate::scene::MAX_LAYOUT_PRIMITIVES;

pub(super) struct CompiledGraphEntry {
    pub scene: Option<ChartScene>,
    pub warning: Option<(&'static str, String)>,
}

pub(super) struct PlacedPanel {
    pub panel_idx: usize,
    pub row_idx: usize,
    pub col_idx: usize,
    pub bounds: RectPt,
    pub badge: Option<String>,
    pub badge_anchor_pt: Option<PointPt>,
    pub cache_idx: Option<usize>,
    pub scale: f64,
    pub tx: f64,
    pub ty: f64,
}

pub(super) enum LayoutPaintOrder<'a> {
    Panel(usize),
    Other(&'a LayoutItem, RectPt),
}

pub(super) fn check_out_of_bounds(scene: &mut ChartScene, item_id: &str, b: RectPt, page_w: f64, page_h: f64) {
    if b.x < -0.5 || b.y < -0.5 || b.x + b.width > page_w + 0.5 || b.y + b.height > page_h + 0.5 {
        scene.warnings.push(ChartWarning::new(
            "layout_item_out_of_bounds",
            format!(
                "layout item '{}' ({:.1},{:.1} {:.1}x{:.1} pt) extends outside page bounds ({:.1}x{:.1} pt)",
                item_id, b.x, b.y, b.width, b.height, page_w, page_h
            ),
        ));
    }
}

/// Compile a multi-panel [`LayoutSheet`] into a unified physical-page [`ChartScene`].
pub fn compile_layout_scene(layout: &LayoutSheet, doc: &ProjectDocument) -> Result<ChartScene, ChartError> {
    compile_layout_scene_with_typography(layout, doc, ExportTypography::bundled_only())
}

pub(super) struct LayoutGraphFetchCtx<'a> {
    pub doc: &'a ProjectDocument,
    pub visual_vocab: &'a VisualVocabulary,
    pub typography: &'a ExportTypography,
}

pub(super) fn compile_or_fetch_layout_graph<'a>(
    graph_sheet_id: &'a SheetId,
    suppression: crate::scene::AxisLabelSuppression,
    canvas_override: Option<SizePt>,
    fetch_ctx: &LayoutGraphFetchCtx<'_>,
    compiled_graphs: &mut Vec<CompiledGraphEntry>,
    graph_cache: &mut BTreeMap<(&'a SheetId, u8), usize>,
) -> usize {
    let cache_key = (graph_sheet_id, suppression_key(suppression));
    if canvas_override.is_none()
        && let Some(&existing) = graph_cache.get(&cache_key)
    {
        return existing;
    }
    let entry = match fetch_ctx.doc.graph_sheet(graph_sheet_id) {
        Some(gs) => {
            let mut effective = if fetch_ctx.visual_vocab.is_empty() && canvas_override.is_none() {
                std::borrow::Cow::Borrowed(gs)
            } else {
                let mut cloned = if fetch_ctx.visual_vocab.is_empty() {
                    gs.clone()
                } else {
                    apply_layout_visual_vocabulary(gs, fetch_ctx.doc, fetch_ctx.visual_vocab)
                };
                if let Some(sz) = canvas_override {
                    cloned.spec.canvas_size_pt = sz;
                }
                std::borrow::Cow::Owned(cloned)
            };
            let _ = &mut effective;
            match crate::compile_graph_internal(
                effective.as_ref(),
                fetch_ctx.doc,
                &crate::CompileOptions::default(),
                fetch_ctx.typography,
                suppression,
                true,
            ) {
                Ok(compiled) => CompiledGraphEntry { scene: Some(compiled), warning: None },
                Err(e) => CompiledGraphEntry { scene: None, warning: Some(("panel_compile_error", e.to_string())) },
            }
        }
        None => CompiledGraphEntry {
            scene: None,
            warning: Some(("missing_layout_graph", format!("referenced graph sheet '{graph_sheet_id}' not found"))),
        },
    };
    let idx = compiled_graphs.len();
    compiled_graphs.push(entry);
    if canvas_override.is_none() {
        graph_cache.insert(cache_key, idx);
    }
    idx
}

/// Draw a callout in `bounds`, its solved cell or its own position; invalid `stored_pt` bounds are skipped with a warning.
fn emit_layout_text_callout(
    scene: &mut ChartScene,
    doc: &ProjectDocument,
    markdown: &str,
    stored_pt: curvebook_doc::RectPt,
    bounds: RectPt,
    font_size_pt: f64,
    extra_table_work: usize,
) -> Result<(), ChartError> {
    let expanded = resolve_graph_text(markdown, doc, None);
    let (align, explicit_size, body) = curvebook_text::parse_text_box_directives(&expanded);
    if !stored_pt.x.is_finite()
        || !stored_pt.y.is_finite()
        || !stored_pt.width.is_finite()
        || !stored_pt.height.is_finite()
        || stored_pt.width < 0.0
        || stored_pt.height < 0.0
    {
        scene.warnings.push(ChartWarning::new(
            "invalid_layout_text_callout_bounds",
            format!("skipped layout text callout with invalid bounds ({}, {}, {}, {})", stored_pt.x, stored_pt.y, stored_pt.width, stored_pt.height),
        ));
        return Ok(());
    }
    let has_clip = bounds.width > 0.0 && bounds.height > 0.0;
    let base_fs = if font_size_pt.is_finite() && font_size_pt > 0.0 { font_size_pt } else { 10.0 };
    let fs = explicit_size.unwrap_or(base_fs);
    let line_h = fs * 1.3;
    let rich_lines = parse_multiline_markup(body);
    check_layout_primitive_budget(
        scene.primitives.len().saturating_add(extra_table_work),
        rich_lines.len().saturating_add(if has_clip { 2 } else { 0 }),
        "layout text callout",
    )?;
    let (anchor_x, anchor) = match align {
        curvebook_text::TextBoxAlign::Left => (bounds.x, TextAnchor::Start),
        curvebook_text::TextBoxAlign::Center => (bounds.x + bounds.width * 0.5, TextAnchor::Middle),
        curvebook_text::TextBoxAlign::Right => (bounds.x + bounds.width, TextAnchor::End),
    };
    if has_clip {
        scene.primitives.push(ScenePrimitive::PushClip { rect: bounds });
    }
    for (line_idx, rich) in rich_lines.into_iter().enumerate() {
        scene.primitives.push(ScenePrimitive::Text(PositionedText {
            rich,
            anchor_pt: PointPt::new(anchor_x, bounds.y + fs + (line_idx as f64) * line_h),
            anchor,
            font_size_pt: fs,
            rotation_deg: 0.0,
            color: Rgba8::BLACK,
        }));
    }
    if has_clip {
        scene.primitives.push(ScenePrimitive::PopClip);
    }
    Ok(())
}

/// Compile a multi-panel [`LayoutSheet`] into a unified physical-page [`ChartScene`] using `typography`.
pub(crate) fn compile_layout_scene_with_typography(
    layout: &LayoutSheet,
    doc: &ProjectDocument,
    typography: &ExportTypography,
) -> Result<ChartScene, ChartError> {
    crate::scales::with_file_hook_sheet_name(Some(layout.title.as_str()), || compile_layout_scene_internal(layout, doc, typography, None))
}

/// Resolve the exact drawn plot-area metrics for every [`LayoutItem::LiveGraph`] panel in `layout`,
/// sharing the exact placement pipeline as [`compile_layout_scene`] (freeform + `align_plot_origins`,
/// `protrusion_grid`, and `shared_legend` suppression; `CB-1721`).
///
/// # Errors
/// Returns [`ChartError::InvalidSpec`] or [`ChartError::ResourceLimit`] when layout parameters are invalid.
pub fn resolve_layout_panel_metrics(layout: &LayoutSheet, doc: &ProjectDocument) -> Result<Vec<ResolvedLayoutPanelMetrics>, ChartError> {
    let mut metrics = Vec::new();
    let _ = crate::scene::with_hover_meta_mode(crate::scene::HoverMetaMode::Disabled, || {
        crate::scales::with_file_hook_sheet_name(Some(layout.title.as_str()), || {
            compile_layout_scene_internal(layout, doc, ExportTypography::bundled_only(), Some(&mut metrics))
        })
    })?;
    Ok(metrics)
}

fn compile_layout_scene_internal(
    layout: &LayoutSheet,
    doc: &ProjectDocument,
    typography: &ExportTypography,
    panel_metrics_out: Option<&mut Vec<ResolvedLayoutPanelMetrics>>,
) -> Result<ChartScene, ChartError> {
    layout.spec.validate_item_count().map_err(|err| ChartError::ResourceLimit { message: err.to_string() })?;
    if !matches!(layout.spec.style_profile, FigureStyleProfile::LegacyV1) && layout.spec.protrusion_grid.enabled {
        layout.spec.protrusion_grid.validate().map_err(|err| ChartError::InvalidSpec { message: err.to_string() })?;
    }

    let page_pt = layout.spec.page_size_pt();
    let mut scene = ChartScene::new(layout.id.as_str(), layout.title.clone(), page_pt.width, page_pt.height, layout.spec.background_fill);

    let is_legacy_layout = matches!(layout.spec.style_profile, FigureStyleProfile::LegacyV1);
    let live_graph_metas = collect_live_graph_metas(layout);
    let PanelOrder { reading_order, reading_rank_of, row_indices, col_indices, grid } = resolve_panel_order(layout, &live_graph_metas);
    let visual_vocab =
        if is_legacy_layout { VisualVocabulary::new() } else { build_layout_visual_vocabulary(doc, &live_graph_metas, &reading_order) };

    if let Some(grid) = &grid {
        return compile_protrusion_grid_layout(
            layout,
            doc,
            &ProtrusionCompileCtx {
                live_graph_metas: &live_graph_metas,
                reading_order: &reading_order,
                reading_rank_of: &reading_rank_of,
                grid,
                visual_vocab: &visual_vocab,
                typography,
            },
            panel_metrics_out,
        );
    }

    let suppressions = compute_grid_label_suppressions(layout, doc, &live_graph_metas, &row_indices, &col_indices, is_legacy_layout);
    let suppress_panel_legend = !is_legacy_layout && layout.spec.shared_legend.enabled;
    let layout_ov = LayoutCompileOverrides { suppress_panel_legend, use_suppressed_protrusions: false, plot_rect_override: None };

    let mut compiled_graphs: Vec<CompiledGraphEntry> = Vec::new();
    let mut graph_cache: BTreeMap<(&SheetId, u8), usize> = BTreeMap::new();
    let mut panels: Vec<PlacedPanel> = Vec::new();
    let mut paint_order: Vec<LayoutPaintOrder<'_>> = Vec::with_capacity(layout.spec.items.len());
    let mut panel_counter = 0_usize;

    with_layout_overrides(layout_ov, || {
        for item in &layout.spec.items {
            match item {
                LayoutItem::LiveGraph { graph_sheet_id, bounds_pt, scale_percent, badge_override, .. } => {
                    let bounds = RectPt::from(*bounds_pt);
                    let badge_index = reading_rank_of.get(panel_counter).copied().unwrap_or(panel_counter);
                    let badge = badge_override.clone().or_else(|| layout.spec.panel_badges.badge_for(badge_index));
                    let suppression = suppressions.get(panel_counter).copied().unwrap_or_default();
                    let fetch_ctx = LayoutGraphFetchCtx { doc, visual_vocab: &visual_vocab, typography };
                    let cache_idx =
                        compile_or_fetch_layout_graph(graph_sheet_id, suppression, None, &fetch_ctx, &mut compiled_graphs, &mut graph_cache);
                    if let Some(entry) = compiled_graphs.get(cache_idx)
                        && let Some((code, message)) = &entry.warning
                    {
                        scene.warnings.push(ChartWarning::new(*code, message.clone()));
                    }
                    let pct = if scale_percent.is_finite() && *scale_percent > 0.0 { *scale_percent / 100.0 } else { 1.0 };
                    let scale = compiled_graphs.get(cache_idx).and_then(|entry| entry.scene.as_ref()).map_or(1.0, |sub| {
                        let fit = (bounds.width / sub.width_pt.max(1.0)).min(bounds.height / sub.height_pt.max(1.0));
                        (fit * pct).max(0.05)
                    });
                    let eff_bounds = compiled_graphs.get(cache_idx).and_then(|entry| entry.scene.as_ref()).map_or_else(
                        || RectPt::new(bounds.x, bounds.y, bounds.width * pct.max(1.0), bounds.height * pct.max(1.0)),
                        |sub| RectPt::new(bounds.x, bounds.y, (sub.width_pt * scale).max(bounds.width), (sub.height_pt * scale).max(bounds.height)),
                    );
                    check_out_of_bounds(&mut scene, item.id(), eff_bounds, page_pt.width, page_pt.height);
                    let p_vec_idx = panels.len();
                    let row_idx = row_indices.get(panel_counter).copied().unwrap_or(0);
                    let col_idx = col_indices.get(panel_counter).copied().unwrap_or(0);
                    panels.push(PlacedPanel {
                        panel_idx: panel_counter,
                        row_idx,
                        col_idx,
                        bounds,
                        badge,
                        badge_anchor_pt: None,
                        cache_idx: Some(cache_idx),
                        scale,
                        tx: bounds.x,
                        ty: bounds.y,
                    });
                    paint_order.push(LayoutPaintOrder::Panel(p_vec_idx));
                    panel_counter += 1;
                }
                LayoutItem::EmbeddedImage { bounds_pt, rotation_deg, crop, .. } => {
                    let bounds = RectPt::from(*bounds_pt);
                    let vis = crop.visible_rect(*bounds_pt).map_or(bounds, RectPt::from);
                    let aabb = if rotation_deg.is_finite() { rotated_cropped_aabb_pt(bounds, vis, *rotation_deg) } else { bounds };
                    check_out_of_bounds(&mut scene, item.id(), aabb, page_pt.width, page_pt.height);
                    paint_order.push(LayoutPaintOrder::Other(item, bounds));
                }
                LayoutItem::LiveTable { bounds_pt, .. } | LayoutItem::TextCallout { bounds_pt, .. } => {
                    let bounds = RectPt::from(*bounds_pt);
                    check_out_of_bounds(&mut scene, item.id(), bounds, page_pt.width, page_pt.height);
                    paint_order.push(LayoutPaintOrder::Other(item, bounds));
                }
            }
        }
    });

    if layout.spec.align_plot_origins {
        let legacy_v1 = is_legacy_v1_layout(layout, doc);
        align_placed_panel_origins(&mut panels, &compiled_graphs, legacy_v1);
    }

    if let Some(metrics_out) = panel_metrics_out {
        *metrics_out = collect_resolved_panel_metrics(&live_graph_metas, &panels, &compiled_graphs);
        return Ok(scene);
    }

    let shared_legend_draw = if !is_legacy_layout && layout.spec.shared_legend.enabled {
        prepare_layout_shared_legend(
            layout,
            doc,
            &panels,
            &compiled_graphs,
            &reading_order,
            &LegendSizeLimit { width_pt: (page_pt.width - 16.0).max(80.0), height_pt: Some((page_pt.height - 8.0).max(16.0)) },
            typography,
        )
        .map(|(prep, lstyle)| {
            let rect = compute_freeform_shared_legend_rect(&layout.spec.shared_legend, &prep, &panels, page_pt.width, page_pt.height);
            warn_if_shared_legend_overlaps_panels(&mut scene, rect, &panels);
            (prep, lstyle, rect)
        })
    } else {
        None
    };

    emit_layout_contents(
        &mut scene,
        layout,
        doc,
        &mut EmitLayoutContentCtx { panels: &mut panels, compiled_graphs: &mut compiled_graphs, paint_order, shared_legend_draw, typography },
    )?;
    Ok(scene)
}

pub(super) struct EmitLayoutContentCtx<'a> {
    pub panels: &'a mut [PlacedPanel],
    pub compiled_graphs: &'a mut [CompiledGraphEntry],
    pub paint_order: Vec<LayoutPaintOrder<'a>>,
    pub shared_legend_draw: Option<(PreparedSharedLegend, ResolvedFigureStyle, RectPt)>,
    pub typography: &'a ExportTypography,
}

pub(super) fn emit_layout_contents(
    scene: &mut ChartScene,
    layout: &LayoutSheet,
    doc: &ProjectDocument,
    ctx: &mut EmitLayoutContentCtx<'_>,
) -> Result<(), ChartError> {
    let is_legacy_layout = matches!(layout.spec.style_profile, FigureStyleProfile::LegacyV1);
    let mut remaining_uses = vec![0_usize; ctx.compiled_graphs.len()];
    for panel in ctx.panels.iter() {
        if let Some(idx) = panel.cache_idx
            && let Some(slot) = remaining_uses.get_mut(idx)
        {
            *slot += 1;
        }
    }

    let mut extra_table_work: usize = 0;
    let mut layout_image_pixels: u64 = 0;
    let mut image_cache = crate::image_decode::DecodedImageCache::default();
    let paint_order = std::mem::take(&mut ctx.paint_order);
    for entry in paint_order {
        match entry {
            LayoutPaintOrder::Panel(p_idx) => {
                let Some(panel) = ctx.panels.get(p_idx) else { continue };
                let is_last_use = panel.cache_idx.is_some_and(|idx| {
                    if let Some(slot) = remaining_uses.get_mut(idx) {
                        *slot = slot.saturating_sub(1);
                        *slot == 0
                    } else {
                        false
                    }
                });
                let sub = panel.cache_idx.and_then(|idx| ctx.compiled_graphs.get_mut(idx)).and_then(|entry| entry.scene.as_mut());
                emit_placed_panel(scene, doc, panel, sub, is_last_use, &mut layout_image_pixels)?;
            }
            LayoutPaintOrder::Other(LayoutItem::LiveTable { source_sheet_id, tab_id, selected_rows, selected_cols, style, .. }, bounds) => {
                render_styled_embedded_table_with_typography(
                    scene,
                    doc,
                    &EmbeddedTableDrawSpec {
                        sheet_id: source_sheet_id,
                        tab_id: tab_id.as_deref(),
                        bounds,
                        selected_rows: selected_rows.as_deref(),
                        selected_cols: selected_cols.as_deref(),
                        style,
                        missing_warning_code: "missing_layout_table",
                    },
                    Some(&mut extra_table_work),
                    ctx.typography,
                )?;
            }
            LayoutPaintOrder::Other(LayoutItem::TextCallout { markdown, bounds_pt, font_size_pt, .. }, bounds) => {
                emit_layout_text_callout(scene, doc, markdown, *bounds_pt, bounds, *font_size_pt, extra_table_work)?;
            }
            LayoutPaintOrder::Other(LayoutItem::EmbeddedImage { asset_id, rotation_deg, crop, border, badge_override, .. }, bounds) => {
                check_layout_primitive_budget(scene.primitives.len().saturating_add(extra_table_work), 3, "layout embedded image")?;
                crate::image_decode::emit_embedded_image_primitive_cached(
                    scene,
                    doc,
                    &crate::image_decode::EmbeddedImageDrawSpec {
                        asset_id,
                        bounds_pt: curvebook_doc::RectPt::from(bounds),
                        rotation_deg: *rotation_deg,
                        crop: *crop,
                        border: *border,
                        clip: None,
                        badge_override: badge_override.as_deref(),
                    },
                    Some(&mut layout_image_pixels),
                    Some(&mut image_cache),
                );
            }
            LayoutPaintOrder::Other(LayoutItem::LiveGraph { .. }, _) => {}
        }
    }

    if !is_legacy_layout && (!layout.spec.col_labels.is_empty() || !layout.spec.row_labels.is_empty()) {
        emit_grid_edge_labels(scene, layout, doc, ctx.panels, ctx.compiled_graphs, scene.width_pt, extra_table_work)?;
    }

    if let Some((prep, lstyle, rect)) = ctx.shared_legend_draw.take() {
        emit_shared_legend_primitives(scene, layout, &prep, &lstyle, rect, extra_table_work)?;
    }

    Ok(())
}

/// Smallest type size for the names of grid rows and columns.
const MIN_GRID_LABEL_PT: f64 = 6.0;

fn emit_grid_edge_labels(
    scene: &mut ChartScene,
    layout: &LayoutSheet,
    doc: &ProjectDocument,
    panels: &[PlacedPanel],
    compiled_graphs: &[CompiledGraphEntry],
    page_width_pt: f64,
    extra_table_work: usize,
) -> Result<(), ChartError> {
    let layout_style = crate::resolve_layout_figure_style(doc);
    let label_pt = layout_style.axis_title_pt;
    let total_labels = layout.spec.col_labels.len().saturating_add(layout.spec.row_labels.len());
    check_layout_primitive_budget(scene.primitives.len().saturating_add(extra_table_work), total_labels, "layout grid labels")?;

    let legacy_v1 = is_legacy_v1_layout(layout, doc);
    // Smaller type for a label that is longer than the panels it names, so that it stays off its neighbour.
    let fitted_pt = |rich: &RichText, avail_pt: f64| -> f64 {
        let width = curvebook_text::measure_text_pt(rich, label_pt).width_pt;
        if legacy_v1 || width <= avail_pt || width <= 0.0 { label_pt } else { (label_pt * avail_pt / width).max(MIN_GRID_LABEL_PT.min(label_pt)) }
    };
    let sub_of = |p: &PlacedPanel| -> Option<&ChartScene> { p.cache_idx.and_then(|idx| compiled_graphs.get(idx)).and_then(|e| e.scene.as_ref()) };

    for (col_idx, raw_label) in layout.spec.col_labels.iter().enumerate() {
        let trimmed = raw_label.trim();
        if trimmed.is_empty() {
            continue;
        }
        let col_panels: Vec<&PlacedPanel> = panels.iter().filter(|p| p.col_idx == col_idx).collect();
        let Some(top_panel) = col_panels.iter().copied().min_by(|a, b| a.bounds.y.total_cmp(&b.bounds.y)) else {
            continue;
        };
        let center_x = sub_of(top_panel).map_or(top_panel.bounds.x + 0.5 * top_panel.bounds.width, |sub| {
            top_panel.tx + top_panel.scale * (sub.plot_rect_pt.x + 0.5 * sub.plot_rect_pt.width)
        });
        let anchor_y = (top_panel.bounds.y - 4.0).max(label_pt + 2.0);
        let rich = parse_markup(&resolve_graph_text(trimmed, doc, None));
        scene.primitives.push(ScenePrimitive::Text(PositionedText {
            font_size_pt: fitted_pt(&rich, top_panel.bounds.width),
            rich,
            anchor_pt: PointPt::new(center_x, anchor_y),
            anchor: TextAnchor::Middle,
            rotation_deg: 0.0,
            color: Rgba8::BLACK,
        }));
    }

    for (row_idx, raw_label) in layout.spec.row_labels.iter().enumerate() {
        let trimmed = raw_label.trim();
        if trimmed.is_empty() {
            continue;
        }
        let row_panels: Vec<&PlacedPanel> = panels.iter().filter(|p| p.row_idx == row_idx).collect();
        let Some(right_panel) = row_panels.iter().copied().max_by(|a, b| a.bounds.right().total_cmp(&b.bounds.right())) else {
            continue;
        };
        let center_y = sub_of(right_panel).map_or(right_panel.bounds.y + 0.5 * right_panel.bounds.height, |sub| {
            right_panel.ty + right_panel.scale * (sub.plot_rect_pt.y + 0.5 * sub.plot_rect_pt.height)
        });
        let anchor_x = (right_panel.bounds.right() + 8.0).min(page_width_pt - 4.0);
        let rich = parse_markup(&resolve_graph_text(trimmed, doc, None));
        scene.primitives.push(ScenePrimitive::Text(PositionedText {
            font_size_pt: fitted_pt(&rich, right_panel.bounds.height),
            rich,
            anchor_pt: PointPt::new(anchor_x, center_y),
            anchor: TextAnchor::Middle,
            rotation_deg: 90.0,
            color: Rgba8::BLACK,
        }));
    }
    Ok(())
}

/// Returns `true` only when the document or all live-graph panels in `layout` explicitly use
/// `FigureStyleProfile::LegacyV1` (so `UnifiedV1` graphs with `doc.figure_style == None` get modern
/// row alignment while `LegacyV1` golden fixtures stay bit-identical).
fn is_legacy_v1_layout(layout: &LayoutSheet, doc: &ProjectDocument) -> bool {
    if let Some(proj_style) = &doc.figure_style {
        return matches!(proj_style.profile, curvebook_doc::FigureStyleProfile::LegacyV1);
    }
    let mut saw_graph = false;
    for item in &layout.spec.items {
        if let LayoutItem::LiveGraph { graph_sheet_id, .. } = item
            && let Some(gs) = doc.graph_sheet(graph_sheet_id)
        {
            saw_graph = true;
            if !matches!(gs.spec.figure_style.profile, curvebook_doc::FigureStyleProfile::LegacyV1) {
                return false;
            }
        }
    }
    saw_graph
}

/// Align inner `plot_rect_pt` origins across panels sharing a layout column (X) or layout row (Y).
fn align_placed_panel_origins(panels: &mut [PlacedPanel], compiled_graphs: &[CompiledGraphEntry], legacy_v1: bool) {
    let sub_scene_of = |panel: &PlacedPanel| -> Option<&ChartScene> {
        panel.cache_idx.and_then(|idx| compiled_graphs.get(idx)).and_then(|entry| entry.scene.as_ref())
    };
    let mut col_targets: Vec<Option<f64>> = vec![None; panels.len()];
    let mut col_scales: Vec<Option<f64>> = vec![None; panels.len()];
    for i in 0..panels.len() {
        let Some(panel_i) = panels.get(i) else { continue };
        let Some(sub_i) = sub_scene_of(panel_i) else { continue };
        let bx_i = panel_i.bounds.x;
        let peers: Vec<usize> =
            panels.iter().enumerate().filter_map(|(j, p)| (sub_scene_of(p).is_some() && (p.bounds.x - bx_i).abs() <= 16.0).then_some(j)).collect();
        if peers.len() >= 2 {
            let max_origin_x = peers
                .iter()
                .filter_map(|&j| panels.get(j).and_then(|p| sub_scene_of(p).map(|s| p.bounds.x + p.scale * s.plot_rect_pt.x)))
                .fold(bx_i + panel_i.scale * sub_i.plot_rect_pt.x, f64::max);
            if let Some(slot) = col_targets.get_mut(i) {
                *slot = Some(max_origin_x);
            }
            let avail_right = (panel_i.bounds.right() - max_origin_x).max(8.0);
            let span_right = (sub_i.width_pt - sub_i.plot_rect_pt.x).max(1.0);
            if let Some(scale_slot) = col_scales.get_mut(i) {
                *scale_slot = Some(panel_i.scale.min(avail_right / span_right).max(0.05));
            }
        }
    }
    for (panel, new_scale) in panels.iter_mut().zip(col_scales) {
        if let Some(s) = new_scale {
            panel.scale = s;
        }
    }

    let mut row_targets: Vec<Option<f64>> = vec![None; panels.len()];
    let mut row_scales: Vec<Option<f64>> = vec![None; panels.len()];
    for i in 0..panels.len() {
        let Some(panel_i) = panels.get(i) else { continue };
        let Some(sub_i) = sub_scene_of(panel_i) else { continue };
        let by_i = panel_i.bounds.y;
        let peers: Vec<usize> =
            panels.iter().enumerate().filter_map(|(j, p)| (sub_scene_of(p).is_some() && (p.bounds.y - by_i).abs() <= 16.0).then_some(j)).collect();
        if peers.len() >= 2 {
            if legacy_v1 {
                let max_origin_y = peers
                    .iter()
                    .filter_map(|&j| panels.get(j).and_then(|p| sub_scene_of(p).map(|s| p.bounds.y + p.scale * s.plot_rect_pt.y)))
                    .fold(by_i + panel_i.scale * sub_i.plot_rect_pt.y, f64::max);
                if let Some(slot) = row_targets.get_mut(i) {
                    *slot = Some(max_origin_y);
                }
                let avail_bot = (panel_i.bounds.bottom() - max_origin_y).max(8.0);
                let span_bot = (sub_i.height_pt - sub_i.plot_rect_pt.y).max(1.0);
                if let Some(scale_slot) = row_scales.get_mut(i) {
                    *scale_slot = Some(panel_i.scale.min(avail_bot / span_bot).max(0.05));
                }
            } else {
                // Align Cartesian plot baselines (`plot_rect_pt.bottom()`, i.e. the X-axis origin)
                // across panels sharing a layout row using available vertical slack without
                // shrinking sibling panel scales or dropping titles far below their A/B badges.
                let min_origin_bottom = peers
                    .iter()
                    .filter_map(|&j| panels.get(j).and_then(|p| sub_scene_of(p).map(|s| p.bounds.y + p.scale * s.plot_rect_pt.bottom())))
                    .fold(by_i + panel_i.scale * sub_i.plot_rect_pt.bottom(), f64::min);
                if let Some(slot) = row_targets.get_mut(i) {
                    *slot = Some(min_origin_bottom);
                }
            }
        }
    }
    for (panel, new_scale) in panels.iter_mut().zip(row_scales) {
        if let Some(s) = new_scale {
            panel.scale = s;
        }
    }

    for (i, panel) in panels.iter_mut().enumerate() {
        let Some(sub) = sub_scene_of(panel) else { continue };
        if let Some(target_x) = col_targets.get(i).copied().flatten() {
            panel.tx = target_x - panel.scale * sub.plot_rect_pt.x;
        }
        if let Some(target_y) = row_targets.get(i).copied().flatten() {
            panel.ty = if legacy_v1 {
                target_y - panel.scale * sub.plot_rect_pt.y
            } else {
                let max_ty = (panel.bounds.bottom() - panel.scale * sub.height_pt).max(panel.bounds.y);
                crate::clamp_f64_safe(target_y - panel.scale * sub.plot_rect_pt.bottom(), panel.bounds.y, max_ty)
            };
        }
    }
}

fn emit_placed_panel(
    scene: &mut ChartScene,
    doc: &ProjectDocument,
    panel: &PlacedPanel,
    sub_scene: Option<&mut ChartScene>,
    is_last_use: bool,
    image_pixels: &mut u64,
) -> Result<(), ChartError> {
    let badge_prims = usize::from(panel.badge.is_some());
    let content_prims = sub_scene.as_deref().map_or(1, |sub| usize::from(sub.background.is_some()).saturating_add(sub.primitives.len()));
    let added_prims = 4_usize.saturating_add(content_prims).saturating_add(badge_prims);
    check_layout_primitive_budget(scene.primitives.len(), added_prims, "layout panel")?;

    if let Some(sub) = sub_scene.as_deref() {
        let next_points = scene.plotted_points.len().saturating_add(sub.plotted_points.len());
        if next_points > MAX_LAYOUT_PRIMITIVES {
            return Err(ChartError::ResourceLimit {
                message: format!("layout plotted point metadata count {next_points} exceeds layout budget {MAX_LAYOUT_PRIMITIVES}"),
            });
        }
    }

    let bounds = panel.bounds;
    let panel_group_id = format!("panel-{}", panel.panel_idx + 1);
    scene.push_group(panel_group_id);
    scene.primitives.push(ScenePrimitive::PushClip { rect: bounds });

    if let Some(sub) = sub_scene {
        if let Some(bg) = sub.background {
            scene.primitives.push(ScenePrimitive::Path {
                path: Path2D::rect(RectPt::new(panel.tx, panel.ty, sub.width_pt * panel.scale, sub.height_pt * panel.scale)),
                fill: Some(FillPaint::solid(bg)),
                stroke: None,
                clip: None,
            });
        }
        if is_last_use {
            // Move primitives, raster buffers, hover metadata, and warnings in place (`CB-1163`).
            // Keep `sub.plot_rect_pt`, `width_pt`, `height_pt` intact for `emit_grid_edge_labels`.
            let prim_base = scene.primitives.len();
            let sub_prims = std::mem::take(&mut sub.primitives);
            scene.primitives.reserve(sub_prims.len());
            let mut skipped_any = false;
            for mut prim in sub_prims {
                if let ScenePrimitive::RasterImage(ref img) = prim {
                    let declared_px = u64::from(img.pixel_size.0).saturating_mul(u64::from(img.pixel_size.1));
                    let buf_px = (img.rgba.len() / 4) as u64;
                    let px = declared_px.max(buf_px);
                    let next = image_pixels.saturating_add(px);
                    if next > MAX_IMAGE_PIXELS {
                        scene.warnings.push(ChartWarning::new(
                            "embedded_image_budget_exceeded",
                            format!(
                                "panel {} embedded image `{}` exceeds cumulative pixel budget {MAX_IMAGE_PIXELS}",
                                panel.panel_idx + 1,
                                img.asset_id
                            ),
                        ));
                        skipped_any = true;
                        continue;
                    }
                    *image_pixels = next;
                }
                transform_primitive_in_place(&mut prim, panel.tx, panel.ty, panel.scale);
                scene.primitives.push(prim);
            }
            if !skipped_any {
                append_transformed_raster_layers(scene, &sub.raster_layers, panel.panel_idx, prim_base, (panel.tx, panel.ty, panel.scale), bounds);
            }
            let panel_plot_rect = transform_rect(sub.plot_rect_pt, panel.tx, panel.ty, panel.scale);
            scene.merge_panel_inlays(panel.panel_idx, panel_plot_rect, sub, (!skipped_any).then_some(prim_base), (panel.tx, panel.ty, panel.scale));
            let sub_points = std::mem::take(&mut sub.plotted_points);
            scene.plotted_points.reserve(sub_points.len());
            for mut p in sub_points {
                p.center_pt = transform_point(p.center_pt, panel.tx, panel.ty, panel.scale);
                p.radius_pt = (p.radius_pt * panel.scale).max(2.0);
                scene.plotted_points.push(p);
            }
            for w in std::mem::take(&mut sub.warnings) {
                scene.warnings.push(ChartWarning { message: format!("panel {}: {}", panel.panel_idx + 1, w.message), ..w });
            }
            scene.custom_bracket_labels.extend(std::mem::take(&mut sub.custom_bracket_labels));
        } else {
            let prim_base = scene.primitives.len();
            scene.primitives.reserve(sub.primitives.len());
            let mut skipped_any = false;
            for prim in &sub.primitives {
                if let ScenePrimitive::RasterImage(img) = prim {
                    let declared_px = u64::from(img.pixel_size.0).saturating_mul(u64::from(img.pixel_size.1));
                    let buf_px = (img.rgba.len() / 4) as u64;
                    let px = declared_px.max(buf_px);
                    let next = image_pixels.saturating_add(px);
                    if next > MAX_IMAGE_PIXELS {
                        scene.warnings.push(ChartWarning::new(
                            "embedded_image_budget_exceeded",
                            format!(
                                "panel {} embedded image `{}` exceeds cumulative pixel budget {MAX_IMAGE_PIXELS}",
                                panel.panel_idx + 1,
                                img.asset_id
                            ),
                        ));
                        skipped_any = true;
                        continue;
                    }
                    *image_pixels = next;
                }
                scene.primitives.push(transform_primitive(prim, panel.tx, panel.ty, panel.scale));
            }
            if !skipped_any {
                append_transformed_raster_layers(scene, &sub.raster_layers, panel.panel_idx, prim_base, (panel.tx, panel.ty, panel.scale), bounds);
            }
            let panel_plot_rect = transform_rect(sub.plot_rect_pt, panel.tx, panel.ty, panel.scale);
            scene.merge_panel_inlays(panel.panel_idx, panel_plot_rect, sub, (!skipped_any).then_some(prim_base), (panel.tx, panel.ty, panel.scale));
            scene.plotted_points.reserve(sub.plotted_points.len());
            for p in &sub.plotted_points {
                scene.plotted_points.push(PlottedPointMeta {
                    center_pt: transform_point(p.center_pt, panel.tx, panel.ty, panel.scale),
                    radius_pt: (p.radius_pt * panel.scale).max(2.0),
                    source_cell: p.source_cell.clone(),
                    series_label: p.series_label.clone(),
                    value_summary: p.value_summary.clone(),
                });
            }
            for w in &sub.warnings {
                scene.warnings.push(ChartWarning { message: format!("panel {}: {}", panel.panel_idx + 1, w.message), ..w.clone() });
            }
            scene.custom_bracket_labels.extend(sub.custom_bracket_labels.iter().cloned());
        }
    } else {
        scene.primitives.push(ScenePrimitive::Path {
            path: Path2D::rect(bounds),
            fill: None,
            stroke: Some(solid_stroke(Rgba8::rgb(180, 180, 180), 0.75, LineDashStyle::Solid)),
            clip: None,
        });
    }

    scene.primitives.push(ScenePrimitive::PopClip);

    if let Some(label) = &panel.badge {
        let layout_style = crate::resolve_layout_figure_style(doc);
        let anchor_pt = panel.badge_anchor_pt.unwrap_or_else(|| PointPt::new(bounds.x + 4.0, bounds.y + 12.0));
        scene.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: parse_markup(&format!("<b>{label}</b>")),
            anchor_pt,
            anchor: TextAnchor::Start,
            font_size_pt: layout_style.badge_pt,
            rotation_deg: 0.0,
            color: Rgba8::BLACK,
        }));
    }
    scene.pop_group();
    Ok(())
}

fn transform_point(p: PointPt, tx: f64, ty: f64, s: f64) -> PointPt {
    PointPt::new(tx + p.x * s, ty + p.y * s)
}

fn transform_rect(r: RectPt, tx: f64, ty: f64, s: f64) -> RectPt {
    RectPt::new(tx + r.x * s, ty + r.y * s, r.width * s, r.height * s)
}

fn append_transformed_raster_layers(
    scene: &mut ChartScene,
    layers: &[crate::raster_layer::RasterLayer],
    panel_idx: usize,
    prim_base: usize,
    transform: (f64, f64, f64),
    panel_bounds: RectPt,
) {
    let (tx, ty, scale) = transform;
    for layer in layers {
        let start = prim_base.saturating_add(layer.primitive_start);
        let end = prim_base.saturating_add(layer.primitive_end);
        let bounds_pt = transform_rect(layer.bounds_pt, tx, ty, scale);
        let clip = Some(layer.clip.map_or(panel_bounds, |c| crate::markers::intersect_rects(transform_rect(c, tx, ty, scale), panel_bounds)));
        scene.push_raster_layer(format!("p{}-{}", panel_idx + 1, layer.id), start, end, bounds_pt, clip, layer.dpi);
    }
}

fn transform_primitive_in_place(prim: &mut ScenePrimitive, tx: f64, ty: f64, s: f64) {
    match prim {
        ScenePrimitive::Path { path, stroke, clip, .. } => {
            for cmd in &mut path.commands {
                match cmd {
                    PathCmd::MoveTo(p) | PathCmd::LineTo(p) => *p = transform_point(*p, tx, ty, s),
                    PathCmd::QuadTo { control, to } => {
                        *control = transform_point(*control, tx, ty, s);
                        *to = transform_point(*to, tx, ty, s);
                    }
                    PathCmd::CubicTo { c1, c2, to } => {
                        *c1 = transform_point(*c1, tx, ty, s);
                        *c2 = transform_point(*c2, tx, ty, s);
                        *to = transform_point(*to, tx, ty, s);
                    }
                    PathCmd::Close => {}
                }
            }
            if let Some(st) = stroke {
                st.width_pt = (st.width_pt * s).max(0.25);
            }
            if let Some(c) = clip {
                *c = transform_rect(*c, tx, ty, s);
            }
        }
        ScenePrimitive::Text(t) => {
            t.anchor_pt = transform_point(t.anchor_pt, tx, ty, s);
            t.font_size_pt = (t.font_size_pt * s).max(4.0);
        }
        ScenePrimitive::RasterImage(img) => {
            img.bounds_pt = transform_rect(img.bounds_pt, tx, ty, s);
            img.crop.left_pt *= s;
            img.crop.right_pt *= s;
            img.crop.top_pt *= s;
            img.crop.bottom_pt *= s;
            if let Some(c) = &mut img.clip {
                *c = transform_rect(*c, tx, ty, s);
            }
        }
        ScenePrimitive::PushClip { rect } => {
            *rect = transform_rect(*rect, tx, ty, s);
        }
        ScenePrimitive::PopClip | ScenePrimitive::PushGroup { .. } | ScenePrimitive::PopGroup => {}
    }
}

fn transform_primitive(prim: &ScenePrimitive, tx: f64, ty: f64, s: f64) -> ScenePrimitive {
    match prim {
        ScenePrimitive::Path { path, fill, stroke, clip } => {
            let cmds = path
                .commands
                .iter()
                .map(|c| match *c {
                    PathCmd::MoveTo(p) => PathCmd::MoveTo(transform_point(p, tx, ty, s)),
                    PathCmd::LineTo(p) => PathCmd::LineTo(transform_point(p, tx, ty, s)),
                    PathCmd::QuadTo { control, to } => {
                        PathCmd::QuadTo { control: transform_point(control, tx, ty, s), to: transform_point(to, tx, ty, s) }
                    }
                    PathCmd::CubicTo { c1, c2, to } => PathCmd::CubicTo {
                        c1: transform_point(c1, tx, ty, s),
                        c2: transform_point(c2, tx, ty, s),
                        to: transform_point(to, tx, ty, s),
                    },
                    PathCmd::Close => PathCmd::Close,
                })
                .collect();
            let mut scaled_stroke = *stroke;
            if let Some(st) = &mut scaled_stroke {
                st.width_pt = (st.width_pt * s).max(0.25);
            }
            ScenePrimitive::Path {
                path: Path2D { commands: cmds },
                fill: *fill,
                stroke: scaled_stroke,
                clip: clip.map(|c| transform_rect(c, tx, ty, s)),
            }
        }
        ScenePrimitive::Text(t) => ScenePrimitive::Text(PositionedText {
            rich: t.rich.clone(),
            anchor_pt: transform_point(t.anchor_pt, tx, ty, s),
            anchor: t.anchor,
            font_size_pt: (t.font_size_pt * s).max(4.0),
            rotation_deg: t.rotation_deg,
            color: t.color,
        }),
        ScenePrimitive::RasterImage(img) => ScenePrimitive::RasterImage(crate::scene::SceneRasterImage {
            asset_id: img.asset_id.clone(),
            media_type: img.media_type,
            pixel_size: img.pixel_size,
            rgba: img.rgba.clone(),
            bounds_pt: transform_rect(img.bounds_pt, tx, ty, s),
            crop: curvebook_doc::CropInsetsPt {
                left_pt: img.crop.left_pt * s,
                right_pt: img.crop.right_pt * s,
                top_pt: img.crop.top_pt * s,
                bottom_pt: img.crop.bottom_pt * s,
            },
            rotation_deg: img.rotation_deg,
            clip: img.clip.map(|c| transform_rect(c, tx, ty, s)),
            content_hash: img.content_hash.clone(),
        }),
        ScenePrimitive::PushClip { rect } => ScenePrimitive::PushClip { rect: transform_rect(*rect, tx, ty, s) },
        ScenePrimitive::PopClip => ScenePrimitive::PopClip,
        ScenePrimitive::PushGroup { id } => ScenePrimitive::PushGroup { id: id.clone() },
        ScenePrimitive::PopGroup => ScenePrimitive::PopGroup,
    }
}

/// Compute the axis-aligned bounding box in points of a cropped rectangle `vis`
/// rotated by `rotation_deg` degrees clockwise around the center of `bounds`.
#[must_use]
pub fn rotated_cropped_aabb_pt(bounds: RectPt, vis: RectPt, rotation_deg: f64) -> RectPt {
    let cx = bounds.x + 0.5 * bounds.width;
    let cy = bounds.y + 0.5 * bounds.height;
    let (sin_t, cos_t) = rotation_deg.to_radians().sin_cos();
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for vx in [vis.x, vis.right()] {
        for vy in [vis.y, vis.bottom()] {
            let dx = vx - cx;
            let dy = vy - cy;
            let wx = cx + dx * cos_t - dy * sin_t;
            let wy = cy + dx * sin_t + dy * cos_t;
            min_x = min_x.min(wx);
            max_x = max_x.max(wx);
            min_y = min_y.min(wy);
            max_y = max_y.max(wy);
        }
    }
    RectPt::new(min_x, min_y, (max_x - min_x).max(0.0), (max_y - min_y).max(0.0))
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{
        BracketLabelMode, BracketStyle, Cell, ColorChannelMapping, ColumnDesignHint, ColumnTable, CropInsetsPt, DataSheet, FigureStyle, GraphSheet,
        LayoutItem, LayoutSheet, LayoutSpec, MultipleVariablesTable, MultivariateGraphEncoding, MultivariatePlotMode, PairwiseBracketSpec,
        PhysicalUnit, ProjectDocument, RectPt as DocRectPt, SheetId, SizeChannelMapping, SizePt, TableArchetype, VariableRole,
    };
    use curvebook_palette::{ColorRamp, ColormapId};
    use curvebook_text::{ExportTypography, measure_text_pt_with_typography};

    use crate::{ScenePrimitive, TextAnchor, compile_graph, compile_layout};

    #[test]
    fn layout_out_of_bounds_accounts_for_rotated_image_and_scaled_live_graph() {
        let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).expect("col");
        col.data_sets[0].cells[0][0] = Cell::number(1.0);
        col.data_sets[0].cells[1][0] = Cell::number(2.0);
        let ds = DataSheet::new(SheetId::new("d-oob"), "D", TableArchetype::Column(col)).expect("ds");
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds.clone()).expect("add ds");
        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-oob"), &ds).expect("gs");
        gs.spec.canvas_size_pt = SizePt { width: 200.0, height: 200.0 };
        doc.add_graph_sheet(gs).expect("add gs");

        let mut lspec = LayoutSpec { width: 200.0, height: 200.0, unit: PhysicalUnit::Points, ..LayoutSpec::default() };
        lspec.items.push(LayoutItem::EmbeddedImage {
            id: "rot-img".into(),
            asset_id: "missing-ok".into(),
            bounds_pt: DocRectPt { x: 110.0, y: 50.0, width: 80.0, height: 80.0 },
            rotation_deg: 45.0,
            crop: CropInsetsPt::default(),
            lock_aspect_ratio: true,
            border: None,
            badge_override: None,
        });
        lspec.items.push(LayoutItem::LiveGraph {
            id: "scaled-g".into(),
            graph_sheet_id: SheetId::new("g-oob"),
            bounds_pt: DocRectPt { x: 20.0, y: 20.0, width: 120.0, height: 120.0 },
            scale_percent: 180.0,
            badge_override: None,
        });
        let layout = LayoutSheet::new(SheetId::new("l-oob"), "OOB", lspec).expect("layout");
        let scene = compile_layout(&layout, &doc).expect("compile layout");
        let oob_msgs: Vec<&str> = scene.warnings.iter().filter(|w| w.code == "layout_item_out_of_bounds").map(|w| w.message.as_str()).collect();
        assert!(oob_msgs.iter().any(|m| m.contains("rot-img")), "expected rotated image OOB warning, got {oob_msgs:?}");
        assert!(oob_msgs.iter().any(|m| m.contains("scaled-g")), "expected scaled live graph OOB warning, got {oob_msgs:?}");
    }

    #[test]
    fn multivariate_bubble_colorbar_and_legacy_labels_stay_within_canvas() {
        let mut mv = MultipleVariablesTable::new(5, 3).expect("mv");
        mv.variables[0].title = "X".into();
        mv.variables[1].title = "Y".into();
        mv.variables[2].title = "Color".into();
        mv.variables[3].title = "BubbleSize".into();
        mv.variables[4].title = "Label".into();
        mv.variables[4].role = VariableRole::Label;
        for i in 0..3 {
            mv.variables[0].cells[i] = Cell::number((i + 1) as f64 * 10.0);
            mv.variables[1].cells[i] = Cell::number((i + 1) as f64 * 5.0);
            mv.variables[2].cells[i] = Cell::number((i + 1) as f64);
            mv.variables[3].cells[i] = Cell::number((i + 1) as f64 * 20.0);
            mv.variables[4].cells[i] = Cell::text(format!("LongPointLabel_{i}"));
        }
        let ds = DataSheet::new(SheetId::new("mv-clip"), "MvClip", TableArchetype::MultipleVariables(mv)).expect("ds");
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds.clone()).expect("add ds");
        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-mv-clip"), &ds).expect("gs");
        gs.spec.canvas_size_pt = SizePt { width: 240.0, height: 180.0 };
        gs.spec.figure_style = FigureStyle::legacy_v1();
        gs.spec.multivariate = Some(MultivariateGraphEncoding {
            plot_mode: MultivariatePlotMode::BubbleScatter,
            x_column: 0,
            y_column: 1,
            color: ColorChannelMapping::continuous(2, ColorRamp::Named { id: ColormapId::Viridis, reversed: false }, None),
            size: SizeChannelMapping::Variable { column: 3, min_radius_pt: 3.0, max_radius_pt: 12.0 },
            label_column: Some(4),
            x_level_order_override: None,
            show_convex_hulls: false,
            show_confidence_ellipses: false,
        });
        let scene = compile_graph(&gs, &doc).expect("compile");
        let typo = ExportTypography::default();
        for p in &scene.primitives {
            if let ScenePrimitive::Text(t) = p
                && t.rich.plain_text().starts_with("LongPointLabel_")
            {
                let w = measure_text_pt_with_typography(&t.rich, t.font_size_pt, &typo, None).width_pt;
                let (x0, x1) = match t.anchor {
                    TextAnchor::Start => (t.anchor_pt.x, t.anchor_pt.x + w),
                    TextAnchor::End => (t.anchor_pt.x - w, t.anchor_pt.x),
                    TextAnchor::Middle => (t.anchor_pt.x - 0.5 * w, t.anchor_pt.x + 0.5 * w),
                };
                assert!(x0 >= -0.5 && x1 <= scene.width_pt + 0.5, "mv point label clipped: [{x0}, {x1}]");
            }
        }
    }

    #[test]
    fn pairwise_bracket_label_clamps_horizontally_within_canvas() {
        let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 4, 3).expect("col");
        for (c, name) in ["A", "B", "C", "D"].into_iter().enumerate() {
            col.data_sets[c].title = name.into();
            for r in 0..3 {
                col.data_sets[c].cells[r][0] = Cell::number((c + 1) as f64 + r as f64);
            }
        }
        let ds = DataSheet::new(SheetId::new("col-br"), "ColBr", TableArchetype::Column(col)).expect("ds");
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds.clone()).expect("add ds");
        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-br"), &ds).expect("gs");
        gs.spec.canvas_size_pt = SizePt { width: 180.0, height: 180.0 };
        gs.spec.comparisons.push(PairwiseBracketSpec {
            result_sheet_id: SheetId::new("manual"),
            group_a: 2,
            group_b: 3,
            style: BracketStyle::FlatLine,
            label_mode: BracketLabelMode::Custom("p = 0.0001 (Tukey HSD)".into()),
            hide_if_non_significant: false,
            stroke_width_pt: 1.0,
            font_size_pt: 8.5,
            bracket_step_pt: Some(16.0),
            cells: None,
        });
        let scene = compile_graph(&gs, &doc).expect("compile");
        let typo = ExportTypography::default();
        let mut checked = false;
        for p in &scene.primitives {
            if let ScenePrimitive::Text(t) = p
                && t.rich.plain_text().contains("Tukey HSD")
            {
                checked = true;
                let w = measure_text_pt_with_typography(&t.rich, t.font_size_pt, &typo, None).width_pt;
                assert!(t.anchor_pt.x - 0.5 * w >= -0.5, "bracket label clipped left");
                assert!(t.anchor_pt.x + 0.5 * w <= scene.width_pt + 0.5, "bracket label clipped right");
            }
        }
        assert!(checked, "expected pairwise bracket label to be emitted");
    }

    #[test]
    fn align_placed_panel_origins_uses_read_only_pass_and_text_callout_guards_bounds() {
        // two stacked panels in the same column where panel 0 clamps scale must still align to the exact same origin_x.
        let mut s0 = crate::ChartScene::new("p0", "P0", 200.0, 120.0, None);
        s0.plot_rect_pt = crate::RectPt::new(80.0, 20.0, 100.0, 80.0);
        let mut s1 = crate::ChartScene::new("p1", "P1", 200.0, 120.0, None);
        s1.plot_rect_pt = crate::RectPt::new(30.0, 20.0, 150.0, 80.0);
        let compiled =
            vec![super::CompiledGraphEntry { scene: Some(s0), warning: None }, super::CompiledGraphEntry { scene: Some(s1), warning: None }];
        let mut panels = vec![
            super::PlacedPanel {
                panel_idx: 0,
                row_idx: 0,
                col_idx: 0,
                bounds: crate::RectPt::new(10.0, 10.0, 160.0, 100.0),
                badge: None,
                badge_anchor_pt: None,
                scale: 1.0,
                tx: 10.0,
                ty: 10.0,
                cache_idx: Some(0),
            },
            super::PlacedPanel {
                panel_idx: 1,
                row_idx: 1,
                col_idx: 0,
                bounds: crate::RectPt::new(10.0, 120.0, 160.0, 100.0),
                badge: None,
                badge_anchor_pt: None,
                scale: 1.0,
                tx: 10.0,
                ty: 120.0,
                cache_idx: Some(1),
            },
        ];
        super::align_placed_panel_origins(&mut panels, &compiled, false);
        let origin_x0 = panels[0].tx + panels[0].scale * 80.0;
        let origin_x1 = panels[1].tx + panels[1].scale * 30.0;
        assert!((origin_x0 - origin_x1).abs() < 1e-9, "column siblings diverged: {origin_x0} vs {origin_x1}");

        // zero-sized TextCallout omits zero-area PushClip; non-finite/negative bounds warn and emit zero NaN clips.
        let doc = ProjectDocument::default();
        let mut layout = LayoutSheet::new(SheetId::new("l-co"), "Callouts", LayoutSpec::default()).expect("layout");
        layout.spec.items.push(LayoutItem::TextCallout {
            id: String::from("co-zero"),
            markdown: String::from("VisibleZero"),
            bounds_pt: DocRectPt::new(20.0, 20.0, 0.0, 0.0),
            font_size_pt: 10.0,
        });
        layout.spec.items.push(LayoutItem::TextCallout {
            id: String::from("co-bad"),
            markdown: String::from("BadBounds"),
            bounds_pt: DocRectPt { x: f64::NAN, y: 20.0, width: 40.0, height: 20.0 },
            font_size_pt: 10.0,
        });
        let sc = super::compile_layout_scene(&layout, &doc).expect("compile");
        assert!(sc.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text() == "VisibleZero")));
        assert!(
            !sc.primitives
                .iter()
                .any(|p| matches!(p, ScenePrimitive::PushClip { rect } if rect.width <= 0.0 || rect.height <= 0.0 || !rect.x.is_finite()))
        );
        assert!(sc.warnings.iter().any(|w| w.code == "invalid_layout_text_callout_bounds"));
    }
}
