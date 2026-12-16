//! Multi-panel publication `LayoutSheet` scene compilation, origin alignment, and budget guards.

use std::collections::{BTreeMap, HashMap};

use curvebook_doc::{
    AxisSlot, FigureStyleProfile, GraphSheet, LayoutItem, LayoutSheet, MAX_IMAGE_PIXELS, ProjectDocument, SeriesSpec, SheetId, TableArchetype,
    default_marker_shape,
};
use curvebook_palette::{LineDashStyle, MarkerShape, PaletteId, Rgba8};
use curvebook_text::{ExportTypography, parse_markup};

use crate::scales::parse_multiline_markup;
use crate::scene::{
    AxisLabelSuppression, ChartError, ChartScene, ChartWarning, FillPaint, Path2D, PathCmd, PlottedPointMeta, PointPt, PositionedText, RectPt,
    ScenePrimitive, TextAnchor,
};
use crate::survival_cat::{resolve_graph_text, solid_stroke};
use crate::xy::{EmbeddedTableDrawSpec, render_styled_embedded_table_with_typography};

// ============================================================================
// 3. Multi-Panel LayoutSheet Compilation (Gap G11)
// ============================================================================

/// Hard ceiling on total emitted scene primitives within a compiled multi-panel layout.
pub const MAX_LAYOUT_PRIMITIVES: usize = 500_000;

/// Vertical tolerance in typographic points for grouping side-by-side panels into one reading-order row band (`F6.5`).
const ROW_BAND_TOL_PT: f64 = 4.0;
/// Horizontal tolerance in typographic points for grouping stacked panels into one grid column band (`F6.3`, `F6.6`).
const COL_BAND_TOL_PT: f64 = 16.0;

struct CompiledGraphEntry {
    scene: Option<ChartScene>,
    warning: Option<(&'static str, String)>,
}

struct PlacedPanel {
    panel_idx: usize,
    row_idx: usize,
    col_idx: usize,
    bounds: RectPt,
    badge: Option<String>,
    cache_idx: Option<usize>,
    scale: f64,
    tx: f64,
    ty: f64,
}

struct LiveGraphMeta<'a> {
    item_id: &'a str,
    graph_sheet_id: &'a SheetId,
    bounds: RectPt,
}

fn suppression_key(s: AxisLabelSuppression) -> u8 {
    u8::from(s.suppress_x_title)
        | (u8::from(s.suppress_x_tick_labels) << 1)
        | (u8::from(s.suppress_y_title) << 2)
        | (u8::from(s.suppress_y_tick_labels) << 3)
}

/// Compute reading order (row-banded top-to-bottom, left-to-right; exact ties by stored index)
/// and per-panel row-band indices (`F6.5`). Legacy layouts preserve stored order (`F2.11`).
fn compute_reading_order_and_rows(bounds: &[RectPt], is_legacy: bool) -> (Vec<usize>, Vec<usize>) {
    let n = bounds.len();
    if n == 0 {
        return (Vec::new(), Vec::new());
    }
    let mut by_top: Vec<usize> = (0..n).collect();
    by_top.sort_by(|&a, &b| {
        let ra = bounds.get(a).copied().unwrap_or(RectPt::new(0.0, 0.0, 0.0, 0.0));
        let rb = bounds.get(b).copied().unwrap_or(RectPt::new(0.0, 0.0, 0.0, 0.0));
        ra.y.total_cmp(&rb.y).then_with(|| ra.x.total_cmp(&rb.x)).then_with(|| a.cmp(&b))
    });

    let mut bands: Vec<Vec<usize>> = Vec::new();
    let mut band_top = 0.0_f64;
    let mut band_bottom = 0.0_f64;
    for idx in by_top {
        let r = bounds.get(idx).copied().unwrap_or(RectPt::new(0.0, 0.0, 0.0, 0.0));
        if bands.is_empty() {
            band_top = r.y;
            band_bottom = r.bottom();
            bands.push(vec![idx]);
        } else if (r.y - band_top).abs() <= ROW_BAND_TOL_PT || r.y < band_bottom - 1e-6 {
            if let Some(last) = bands.last_mut() {
                last.push(idx);
            }
            band_bottom = band_bottom.max(r.bottom());
        } else {
            band_top = r.y;
            band_bottom = r.bottom();
            bands.push(vec![idx]);
        }
    }

    let mut row_indices = vec![0usize; n];
    let mut reading_order = Vec::with_capacity(n);
    for (row_idx, mut band) in bands.into_iter().enumerate() {
        band.sort_by(|&a, &b| {
            let ra = bounds.get(a).copied().unwrap_or(RectPt::new(0.0, 0.0, 0.0, 0.0));
            let rb = bounds.get(b).copied().unwrap_or(RectPt::new(0.0, 0.0, 0.0, 0.0));
            ra.x.total_cmp(&rb.x).then_with(|| ra.y.total_cmp(&rb.y)).then_with(|| a.cmp(&b))
        });
        for idx in band {
            if let Some(slot) = row_indices.get_mut(idx) {
                *slot = row_idx;
            }
            reading_order.push(idx);
        }
    }

    if is_legacy {
        return ((0..n).collect(), row_indices);
    }
    (reading_order, row_indices)
}

/// Group panels into left-to-right column bands by `bounds.x` within [`COL_BAND_TOL_PT`].
fn compute_column_bands(bounds: &[RectPt]) -> Vec<usize> {
    let n = bounds.len();
    if n == 0 {
        return Vec::new();
    }
    let mut by_left: Vec<usize> = (0..n).collect();
    by_left.sort_by(|&a, &b| {
        let ra = bounds.get(a).copied().unwrap_or(RectPt::new(0.0, 0.0, 0.0, 0.0));
        let rb = bounds.get(b).copied().unwrap_or(RectPt::new(0.0, 0.0, 0.0, 0.0));
        ra.x.total_cmp(&rb.x).then_with(|| a.cmp(&b))
    });

    let mut col_indices = vec![0usize; n];
    let mut col_idx = 0usize;
    let mut anchor_x: Option<f64> = None;
    for idx in by_left {
        let x = bounds.get(idx).map_or(0.0, |r| r.x);
        match anchor_x {
            None => {
                anchor_x = Some(x);
            }
            Some(ax) if (x - ax).abs() <= COL_BAND_TOL_PT => {}
            Some(_) => {
                col_idx += 1;
                anchor_x = Some(x);
            }
        }
        if let Some(slot) = col_indices.get_mut(idx) {
            *slot = col_idx;
        }
    }
    col_indices
}

/// Resolve a series's trimmed, case-sensitive label (`legend_label` if set, else dataset column title; `F6.4`).
fn resolve_series_trimmed_label(doc: &ProjectDocument, series: &SeriesSpec) -> Option<String> {
    if let Some(custom) = series.legend_label.as_deref() {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_owned());
        }
    }
    let ds = crate::resolve_data_sheet_or_upstream(doc, &series.source_sheet_id)?;
    let raw_title = match &ds.archetype {
        TableArchetype::Xy(t) => t.data_sets.get(series.data_set_index).map(|c| c.title.as_str()),
        TableArchetype::Column(t) => t.data_sets.get(series.data_set_index).map(|c| c.title.as_str()),
        TableArchetype::Grouped(t) => t.data_sets.get(series.data_set_index).map(|c| c.title.as_str()),
        TableArchetype::Contingency(t) => t.data_sets.get(series.data_set_index).map(|c| c.title.as_str()),
        TableArchetype::Survival(t) => t.cohorts.get(series.data_set_index).map(|c| c.title.as_str()),
        TableArchetype::PartsOfWhole(t) => t.data_sets.get(series.data_set_index).map(|c| c.title.as_str()),
        TableArchetype::MultipleVariables(t) => t.variables.get(series.data_set_index).map(|v| v.title.as_str()),
        TableArchetype::Nested(t) => t.groups.get(series.data_set_index).map(|g| g.title.as_str()),
    }?;
    let trimmed = raw_title.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

/// Build the layout-level `label -> (colour, marker)` visual vocabulary in panel reading order (`F6.4`).
fn build_layout_visual_vocabulary(
    doc: &ProjectDocument,
    metas: &[LiveGraphMeta<'_>],
    reading_order: &[usize],
) -> HashMap<String, (Rgba8, MarkerShape)> {
    let mut vocab: HashMap<String, (Rgba8, MarkerShape)> = HashMap::new();
    let palette = reading_order
        .iter()
        .filter_map(|&idx| metas.get(idx).and_then(|m| doc.graph_sheet(m.graph_sheet_id)).map(|g| g.spec.palette))
        .next()
        .unwrap_or_else(PaletteId::default);
    let mut next_slot = 0usize;
    for &idx in reading_order {
        let Some(meta) = metas.get(idx) else { continue };
        let Some(gs) = doc.graph_sheet(meta.graph_sheet_id) else { continue };
        for series in &gs.spec.series {
            let Some(label) = resolve_series_trimmed_label(doc, series) else { continue };
            if let std::collections::hash_map::Entry::Vacant(e) = vocab.entry(label) {
                e.insert((palette.color_at(next_slot), default_marker_shape(next_slot)));
                next_slot = next_slot.saturating_add(1);
            }
        }
    }
    vocab
}

/// Apply layout-level `label -> (colour, marker)` bindings onto a cloned `GraphSheet` without
/// mutating `doc`, preserving any explicit per-series colour or marker overrides (`F6.4`, `F2.7`).
fn apply_layout_visual_vocabulary(gs: &GraphSheet, doc: &ProjectDocument, vocab: &HashMap<String, (Rgba8, MarkerShape)>) -> GraphSheet {
    let mut effective = gs.clone();
    let graph_palette = effective.spec.palette;
    for (s_idx, series) in effective.spec.series.iter_mut().enumerate() {
        let Some(label) = resolve_series_trimmed_label(doc, series) else { continue };
        let Some(&(vocab_color, vocab_shape)) = vocab.get(&label) else { continue };
        let is_default_color = series
            .palette_slot
            .is_some_and(|slot| (slot == s_idx || slot == series.data_set_index) && series.gdo.matches_palette_swatch(graph_palette.color_at(slot)))
            || (series.palette_slot.is_none()
                && (series.gdo.matches_palette_swatch(graph_palette.color_at(s_idx))
                    || series.gdo.matches_palette_swatch(graph_palette.color_at(series.data_set_index))));
        if is_default_color {
            series.gdo.recolor(vocab_color);
        }
        let is_default_marker = series
            .gdo
            .marker_style()
            .is_none_or(|m| m.shape == default_marker_shape(s_idx) || m.shape == default_marker_shape(series.data_set_index));
        if is_default_marker {
            series.gdo.set_marker_shape(vocab_shape);
        }
    }
    effective
}

/// Compute per-panel axis label suppression flags for linked layout grids (`F6.6`).
fn compute_grid_label_suppressions(
    layout: &LayoutSheet,
    doc: &ProjectDocument,
    metas: &[LiveGraphMeta<'_>],
    row_indices: &[usize],
    col_indices: &[usize],
    is_legacy: bool,
) -> Vec<AxisLabelSuppression> {
    let n = metas.len();
    let mut out = vec![AxisLabelSuppression::default(); n];
    if is_legacy || !layout.spec.share_linked_grid_labels || n < 2 {
        return out;
    }
    for i in 0..n {
        let Some(meta_i) = metas.get(i) else { continue };
        if layout.spec.panel_keeps_own_axis_labels(meta_i.item_id) {
            continue;
        }
        let row_i = row_indices.get(i).copied().unwrap_or(0);
        let col_i = col_indices.get(i).copied().unwrap_or(0);
        let mut sup = AxisLabelSuppression::default();
        for j in 0..n {
            if i == j {
                continue;
            }
            let Some(meta_j) = metas.get(j) else { continue };
            let row_j = row_indices.get(j).copied().unwrap_or(0);
            let col_j = col_indices.get(j).copied().unwrap_or(0);
            // Linked Y axis with a panel to the left in the same row -> drop inner Y title & tick labels.
            if row_j == row_i && col_j < col_i && doc.graphs_share_axis_link(meta_j.graph_sheet_id, meta_i.graph_sheet_id, AxisSlot::Y) {
                sup.suppress_y_title = true;
                sup.suppress_y_tick_labels = true;
            }
            // Linked X axis with a panel below in the same column -> drop inner X title & tick labels.
            if col_j == col_i && row_j > row_i && doc.graphs_share_axis_link(meta_j.graph_sheet_id, meta_i.graph_sheet_id, AxisSlot::X) {
                sup.suppress_x_title = true;
                sup.suppress_x_tick_labels = true;
            }
        }
        if let Some(slot) = out.get_mut(i) {
            *slot = sup;
        }
    }
    out
}

pub(crate) fn check_layout_primitive_budget(current: usize, added: usize, context: &str) -> Result<(), ChartError> {
    let next = current.saturating_add(added);
    if next > MAX_LAYOUT_PRIMITIVES {
        return Err(ChartError::ResourceLimit { message: format!("{context} primitive count {next} exceeds layout budget {MAX_LAYOUT_PRIMITIVES}") });
    }
    Ok(())
}

enum LayoutPaintOrder<'a> {
    Panel(usize),
    Other(&'a LayoutItem),
}

/// Compile a multi-panel [`LayoutSheet`] into a unified physical-page [`ChartScene`].
pub fn compile_layout_scene(layout: &LayoutSheet, doc: &ProjectDocument) -> Result<ChartScene, ChartError> {
    compile_layout_scene_with_typography(layout, doc, ExportTypography::bundled_only())
}

fn compile_or_fetch_layout_graph<'a>(
    graph_sheet_id: &'a SheetId,
    suppression: crate::scene::AxisLabelSuppression,
    doc: &ProjectDocument,
    visual_vocab: &HashMap<String, (Rgba8, MarkerShape)>,
    typography: &ExportTypography,
    compiled_graphs: &mut Vec<CompiledGraphEntry>,
    graph_cache: &mut BTreeMap<(&'a SheetId, u8), usize>,
) -> usize {
    let cache_key = (graph_sheet_id, suppression_key(suppression));
    if let Some(&existing) = graph_cache.get(&cache_key) {
        return existing;
    }
    let entry = match doc.graph_sheet(graph_sheet_id) {
        Some(gs) => {
            let effective = if visual_vocab.is_empty() {
                std::borrow::Cow::Borrowed(gs)
            } else {
                std::borrow::Cow::Owned(apply_layout_visual_vocabulary(gs, doc, visual_vocab))
            };
            match crate::compile_graph_internal(effective.as_ref(), doc, &crate::CompileOptions::default(), typography, suppression, true) {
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
    graph_cache.insert(cache_key, idx);
    idx
}

fn emit_layout_text_callout(
    scene: &mut ChartScene,
    doc: &ProjectDocument,
    markdown: &str,
    bounds_pt: curvebook_doc::RectPt,
    font_size_pt: f64,
    extra_table_work: usize,
) -> Result<(), ChartError> {
    let expanded = resolve_graph_text(markdown, doc, None);
    let (align, explicit_size, body) = curvebook_text::parse_text_box_directives(&expanded);
    let bounds = RectPt::from(bounds_pt);
    let base_fs = if font_size_pt.is_finite() && font_size_pt > 0.0 { font_size_pt } else { 10.0 };
    let fs = explicit_size.unwrap_or(base_fs);
    let line_h = fs * 1.3;
    let rich_lines = parse_multiline_markup(body);
    check_layout_primitive_budget(
        scene.primitives.len().saturating_add(extra_table_work),
        rich_lines.len().saturating_add(2),
        "layout text callout",
    )?;
    let (anchor_x, anchor) = match align {
        curvebook_text::TextBoxAlign::Left => (bounds.x, TextAnchor::Start),
        curvebook_text::TextBoxAlign::Center => (bounds.x + bounds.width * 0.5, TextAnchor::Middle),
        curvebook_text::TextBoxAlign::Right => (bounds.x + bounds.width, TextAnchor::End),
    };
    scene.primitives.push(ScenePrimitive::PushClip { rect: bounds });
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
    scene.primitives.push(ScenePrimitive::PopClip);
    Ok(())
}

/// Compile a multi-panel [`LayoutSheet`] into a unified physical-page [`ChartScene`] using `typography`.
pub(crate) fn compile_layout_scene_with_typography(
    layout: &LayoutSheet,
    doc: &ProjectDocument,
    typography: &ExportTypography,
) -> Result<ChartScene, ChartError> {
    layout.spec.validate_item_count().map_err(|err| ChartError::ResourceLimit { message: err.to_string() })?;

    let page_pt = layout.spec.page_size_pt();
    let mut scene = ChartScene::new(layout.id.as_str(), layout.title.clone(), page_pt.width, page_pt.height, layout.spec.background_fill);

    let is_legacy_layout = matches!(layout.spec.style_profile, FigureStyleProfile::LegacyV1);
    let live_graph_metas: Vec<LiveGraphMeta<'_>> = layout
        .spec
        .items
        .iter()
        .filter_map(|item| match item {
            LayoutItem::LiveGraph { id, graph_sheet_id, bounds_pt, .. } => {
                Some(LiveGraphMeta { item_id: id.as_str(), graph_sheet_id, bounds: RectPt::from(*bounds_pt) })
            }
            _ => None,
        })
        .collect();
    let panel_bounds: Vec<RectPt> = live_graph_metas.iter().map(|m| m.bounds).collect();
    let (reading_order, row_indices) = compute_reading_order_and_rows(&panel_bounds, is_legacy_layout);
    let col_indices = compute_column_bands(&panel_bounds);
    let mut reading_rank_of = vec![0usize; live_graph_metas.len()];
    for (rank, &stored_idx) in reading_order.iter().enumerate() {
        if let Some(slot) = reading_rank_of.get_mut(stored_idx) {
            *slot = rank;
        }
    }
    let visual_vocab = if is_legacy_layout { HashMap::new() } else { build_layout_visual_vocabulary(doc, &live_graph_metas, &reading_order) };
    let suppressions = compute_grid_label_suppressions(layout, doc, &live_graph_metas, &row_indices, &col_indices, is_legacy_layout);

    let mut compiled_graphs: Vec<CompiledGraphEntry> = Vec::new();
    let mut graph_cache: BTreeMap<(&SheetId, u8), usize> = BTreeMap::new();
    let mut panels: Vec<PlacedPanel> = Vec::new();
    let mut paint_order: Vec<LayoutPaintOrder<'_>> = Vec::with_capacity(layout.spec.items.len());
    let mut panel_counter = 0_usize;

    let check_out_of_bounds = |scene: &mut ChartScene, item_id: &str, b: RectPt| {
        if b.x < -0.5 || b.y < -0.5 || b.x + b.width > page_pt.width + 0.5 || b.y + b.height > page_pt.height + 0.5 {
            scene.warnings.push(ChartWarning::new(
                "layout_item_out_of_bounds",
                format!(
                    "layout item '{}' ({:.1},{:.1} {:.1}x{:.1} pt) extends outside page bounds ({:.1}x{:.1} pt)",
                    item_id, b.x, b.y, b.width, b.height, page_pt.width, page_pt.height
                ),
            ));
        }
    };

    for item in &layout.spec.items {
        match item {
            LayoutItem::LiveGraph { graph_sheet_id, bounds_pt, scale_percent, badge_override, .. } => {
                let bounds = RectPt::from(*bounds_pt);
                let badge_index = reading_rank_of.get(panel_counter).copied().unwrap_or(panel_counter);
                let badge = badge_override.clone().or_else(|| layout.spec.panel_badges.badge_for(badge_index));
                let suppression = suppressions.get(panel_counter).copied().unwrap_or_default();
                let cache_idx = compile_or_fetch_layout_graph(
                    graph_sheet_id,
                    suppression,
                    doc,
                    &visual_vocab,
                    typography,
                    &mut compiled_graphs,
                    &mut graph_cache,
                );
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
                check_out_of_bounds(&mut scene, item.id(), eff_bounds);
                let p_vec_idx = panels.len();
                let row_idx = row_indices.get(panel_counter).copied().unwrap_or(0);
                let col_idx = col_indices.get(panel_counter).copied().unwrap_or(0);
                panels.push(PlacedPanel {
                    panel_idx: panel_counter,
                    row_idx,
                    col_idx,
                    bounds,
                    badge,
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
                check_out_of_bounds(&mut scene, item.id(), aabb);
                paint_order.push(LayoutPaintOrder::Other(item));
            }
            LayoutItem::LiveTable { bounds_pt, .. } | LayoutItem::TextCallout { bounds_pt, .. } => {
                check_out_of_bounds(&mut scene, item.id(), RectPt::from(*bounds_pt));
                paint_order.push(LayoutPaintOrder::Other(item));
            }
        }
    }

    if layout.spec.align_plot_origins {
        let legacy_v1 = is_legacy_v1_layout(layout, doc);
        align_placed_panel_origins(&mut panels, &compiled_graphs, legacy_v1);
    }

    let mut remaining_uses = vec![0_usize; compiled_graphs.len()];
    for panel in &panels {
        if let Some(idx) = panel.cache_idx
            && let Some(slot) = remaining_uses.get_mut(idx)
        {
            *slot += 1;
        }
    }

    let mut extra_table_work: usize = 0;
    let mut layout_image_pixels: u64 = 0;
    let mut image_cache = crate::image_decode::DecodedImageCache::default();
    for entry in paint_order {
        match entry {
            LayoutPaintOrder::Panel(p_idx) => {
                let Some(panel) = panels.get(p_idx) else { continue };
                let is_last_use = panel.cache_idx.is_some_and(|idx| {
                    if let Some(slot) = remaining_uses.get_mut(idx) {
                        *slot = slot.saturating_sub(1);
                        *slot == 0
                    } else {
                        false
                    }
                });
                let sub = panel.cache_idx.and_then(|idx| compiled_graphs.get_mut(idx)).and_then(|entry| entry.scene.as_mut());
                emit_placed_panel(&mut scene, doc, panel, sub, is_last_use, &mut layout_image_pixels)?;
            }
            LayoutPaintOrder::Other(LayoutItem::LiveTable { source_sheet_id, tab_id, bounds_pt, selected_rows, selected_cols, style, .. }) => {
                render_styled_embedded_table_with_typography(
                    &mut scene,
                    doc,
                    &EmbeddedTableDrawSpec {
                        sheet_id: source_sheet_id,
                        tab_id: tab_id.as_deref(),
                        bounds: RectPt::from(*bounds_pt),
                        selected_rows: selected_rows.as_deref(),
                        selected_cols: selected_cols.as_deref(),
                        style,
                        missing_warning_code: "missing_layout_table",
                    },
                    Some(&mut extra_table_work),
                    typography,
                )?;
            }
            LayoutPaintOrder::Other(LayoutItem::TextCallout { markdown, bounds_pt, font_size_pt, .. }) => {
                emit_layout_text_callout(&mut scene, doc, markdown, *bounds_pt, *font_size_pt, extra_table_work)?;
            }
            LayoutPaintOrder::Other(LayoutItem::EmbeddedImage { asset_id, bounds_pt, rotation_deg, crop, border, badge_override, .. }) => {
                check_layout_primitive_budget(scene.primitives.len().saturating_add(extra_table_work), 3, "layout embedded image")?;
                crate::image_decode::emit_embedded_image_primitive_cached(
                    &mut scene,
                    doc,
                    &crate::image_decode::EmbeddedImageDrawSpec {
                        asset_id,
                        bounds_pt: *bounds_pt,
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
            LayoutPaintOrder::Other(LayoutItem::LiveGraph { .. }) => {}
        }
    }

    if !is_legacy_layout && (!layout.spec.col_labels.is_empty() || !layout.spec.row_labels.is_empty()) {
        emit_grid_edge_labels(&mut scene, layout, doc, &panels, &compiled_graphs, page_pt.width, extra_table_work)?;
    }

    Ok(scene)
}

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
        let expanded = resolve_graph_text(trimmed, doc, None);
        scene.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: parse_markup(&expanded),
            anchor_pt: PointPt::new(center_x, anchor_y),
            anchor: TextAnchor::Middle,
            font_size_pt: label_pt,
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
        let expanded = resolve_graph_text(trimmed, doc, None);
        scene.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: parse_markup(&expanded),
            anchor_pt: PointPt::new(anchor_x, center_y),
            anchor: TextAnchor::Middle,
            font_size_pt: label_pt,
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
            if let Some(panel_mut) = panels.get_mut(i) {
                panel_mut.scale = panel_mut.scale.min(avail_right / span_right).max(0.05);
            }
        }
    }

    let mut row_targets: Vec<Option<f64>> = vec![None; panels.len()];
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
                if let Some(panel_mut) = panels.get_mut(i) {
                    panel_mut.scale = panel_mut.scale.min(avail_bot / span_bot).max(0.05);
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
            let sub_prims = std::mem::take(&mut sub.primitives);
            scene.primitives.reserve(sub_prims.len());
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
                        continue;
                    }
                    *image_pixels = next;
                }
                transform_primitive_in_place(&mut prim, panel.tx, panel.ty, panel.scale);
                scene.primitives.push(prim);
            }
            let sub_points = std::mem::take(&mut sub.plotted_points);
            scene.plotted_points.reserve(sub_points.len());
            for mut p in sub_points {
                p.center_pt = transform_point(p.center_pt, panel.tx, panel.ty, panel.scale);
                p.radius_pt = (p.radius_pt * panel.scale).max(2.0);
                scene.plotted_points.push(p);
            }
            for w in std::mem::take(&mut sub.warnings) {
                scene.warnings.push(ChartWarning::new(w.code, format!("panel {}: {}", panel.panel_idx + 1, w.message)));
            }
            scene.custom_bracket_labels.extend(std::mem::take(&mut sub.custom_bracket_labels));
        } else {
            scene.primitives.reserve(sub.primitives.len());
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
                        continue;
                    }
                    *image_pixels = next;
                }
                scene.primitives.push(transform_primitive(prim, panel.tx, panel.ty, panel.scale));
            }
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
                scene.warnings.push(ChartWarning::new(w.code.clone(), format!("panel {}: {}", panel.panel_idx + 1, w.message)));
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
        scene.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: parse_markup(&format!("<b>{label}</b>")),
            anchor_pt: PointPt::new(bounds.x + 4.0, bounds.y + 12.0),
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
        }),
        ScenePrimitive::PushClip { rect } => ScenePrimitive::PushClip { rect: transform_rect(*rect, tx, ty, s) },
        ScenePrimitive::PopClip => ScenePrimitive::PopClip,
        ScenePrimitive::PushGroup { id } => ScenePrimitive::PushGroup { id: id.clone() },
        ScenePrimitive::PopGroup => ScenePrimitive::PopGroup,
    }
}

/// Compute the axis-aligned bounding box in points of a cropped rectangle `vis`
/// rotated by `rotation_deg` degrees clockwise around the center of `bounds`.
fn rotated_cropped_aabb_pt(bounds: RectPt, vis: RectPt, rotation_deg: f64) -> RectPt {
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
            color: ColorChannelMapping::continuous(
                2,
                ColorRamp::Named { id: ColormapId::Viridis, reversed: false },
                None,
            ),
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
            bracket_step_pt: 16.0,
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
}
