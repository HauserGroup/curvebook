//! Multi-panel publication `LayoutSheet` scene compilation, origin alignment, and budget guards.

use std::collections::BTreeMap;

use curvebook_doc::{LayoutItem, LayoutSheet, MAX_IMAGE_PIXELS, ProjectDocument, SheetId};
use curvebook_palette::{LineDashStyle, Rgba8};
use curvebook_text::{ExportTypography, parse_markup};

use crate::scales::parse_multiline_markup;
use crate::scene::{
    ChartError, ChartScene, ChartWarning, FillPaint, Path2D, PathCmd, PlottedPointMeta, PointPt, PositionedText, RectPt, ScenePrimitive, TextAnchor,
};
use crate::survival_cat::{resolve_graph_text, solid_stroke};
use crate::xy::{EmbeddedTableDrawSpec, render_styled_embedded_table_with_typography};

// ============================================================================
// 3. Multi-Panel LayoutSheet Compilation (Gap G11)
// ============================================================================

/// Hard ceiling on total emitted scene primitives within a compiled multi-panel layout.
pub const MAX_LAYOUT_PRIMITIVES: usize = 500_000;

struct CompiledGraphEntry {
    scene: Option<ChartScene>,
    warning: Option<(&'static str, String)>,
}

struct PlacedPanel {
    panel_idx: usize,
    bounds: RectPt,
    badge: Option<String>,
    cache_idx: Option<usize>,
    scale: f64,
    tx: f64,
    ty: f64,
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

/// Compile a multi-panel [`LayoutSheet`] into a unified physical-page [`ChartScene`] using `typography`.
pub(crate) fn compile_layout_scene_with_typography(
    layout: &LayoutSheet,
    doc: &ProjectDocument,
    typography: &ExportTypography,
) -> Result<ChartScene, ChartError> {
    layout.spec.validate_item_count().map_err(|err| ChartError::ResourceLimit { message: err.to_string() })?;

    let page_pt = layout.spec.page_size_pt();
    let mut scene = ChartScene::new(layout.id.as_str(), layout.title.clone(), page_pt.width, page_pt.height, layout.spec.background_fill);

    let mut compiled_graphs: Vec<CompiledGraphEntry> = Vec::new();
    let mut graph_cache: BTreeMap<&SheetId, usize> = BTreeMap::new();
    let mut panels: Vec<PlacedPanel> = Vec::new();
    let mut paint_order: Vec<LayoutPaintOrder<'_>> = Vec::with_capacity(layout.spec.items.len());
    let mut panel_counter = 0_usize;

    for item in &layout.spec.items {
        let item_bounds = match item {
            LayoutItem::LiveGraph { bounds_pt, .. }
            | LayoutItem::LiveTable { bounds_pt, .. }
            | LayoutItem::TextCallout { bounds_pt, .. }
            | LayoutItem::EmbeddedImage { bounds_pt, .. } => *bounds_pt,
        };
        if item_bounds.x < -0.5
            || item_bounds.y < -0.5
            || item_bounds.x + item_bounds.width > page_pt.width + 0.5
            || item_bounds.y + item_bounds.height > page_pt.height + 0.5
        {
            scene.warnings.push(ChartWarning::new(
                "layout_item_out_of_bounds",
                format!(
                    "layout item '{}' ({:.1},{:.1} {:.1}x{:.1} pt) extends outside page bounds ({:.1}x{:.1} pt)",
                    item.id(),
                    item_bounds.x,
                    item_bounds.y,
                    item_bounds.width,
                    item_bounds.height,
                    page_pt.width,
                    page_pt.height
                ),
            ));
        }
        match item {
            LayoutItem::LiveGraph { graph_sheet_id, bounds_pt, scale_percent, badge_override, .. } => {
                let bounds = RectPt::from(*bounds_pt);
                let badge = badge_override.clone().or_else(|| layout.spec.panel_badges.badge_for(panel_counter));
                let cache_idx = if let Some(&existing) = graph_cache.get(graph_sheet_id) {
                    existing
                } else {
                    let entry = match doc.graph_sheet(graph_sheet_id) {
                        Some(gs) => match crate::compile_graph_with_typography(gs, doc, &crate::CompileOptions::default(), typography) {
                            Ok(compiled) => CompiledGraphEntry { scene: Some(compiled), warning: None },
                            Err(e) => CompiledGraphEntry { scene: None, warning: Some(("panel_compile_error", e.to_string())) },
                        },
                        None => CompiledGraphEntry {
                            scene: None,
                            warning: Some(("missing_layout_graph", format!("referenced graph sheet '{graph_sheet_id}' not found"))),
                        },
                    };
                    let idx = compiled_graphs.len();
                    compiled_graphs.push(entry);
                    graph_cache.insert(graph_sheet_id, idx);
                    idx
                };
                if let Some(entry) = compiled_graphs.get(cache_idx)
                    && let Some((code, message)) = &entry.warning
                {
                    scene.warnings.push(ChartWarning::new(*code, message.clone()));
                }
                let scale = compiled_graphs.get(cache_idx).and_then(|entry| entry.scene.as_ref()).map_or(1.0, |sub| {
                    let pct = if scale_percent.is_finite() && *scale_percent > 0.0 { *scale_percent / 100.0 } else { 1.0 };
                    let fit = (bounds.width / sub.width_pt.max(1.0)).min(bounds.height / sub.height_pt.max(1.0));
                    (fit * pct).max(0.05)
                });
                let p_vec_idx = panels.len();
                panels.push(PlacedPanel { panel_idx: panel_counter, bounds, badge, cache_idx: Some(cache_idx), scale, tx: bounds.x, ty: bounds.y });
                paint_order.push(LayoutPaintOrder::Panel(p_vec_idx));
                panel_counter += 1;
            }
            LayoutItem::LiveTable { .. } | LayoutItem::TextCallout { .. } | LayoutItem::EmbeddedImage { .. } => {
                paint_order.push(LayoutPaintOrder::Other(item));
            }
        }
    }

    if layout.spec.align_plot_origins {
        let legacy_v1 = is_legacy_v1_layout(layout, doc);
        align_placed_panel_origins(&mut panels, &compiled_graphs, legacy_v1);
    }

    let mut extra_table_work: usize = 0;
    let mut layout_image_pixels: u64 = 0;
    let mut image_cache = crate::image_decode::DecodedImageCache::default();
    for entry in paint_order {
        match entry {
            LayoutPaintOrder::Panel(p_idx) => {
                let Some(panel) = panels.get(p_idx) else { continue };
                let sub = panel.cache_idx.and_then(|idx| compiled_graphs.get(idx)).and_then(|entry| entry.scene.as_ref());
                emit_placed_panel(&mut scene, doc, panel, sub, &mut layout_image_pixels)?;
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
                let expanded = resolve_graph_text(markdown, doc, None);
                let (align, explicit_size, body) = curvebook_text::parse_text_box_directives(&expanded);
                let bounds = RectPt::from(*bounds_pt);
                let base_fs = if font_size_pt.is_finite() && *font_size_pt > 0.0 { *font_size_pt } else { 10.0 };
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

    Ok(scene)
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
    sub_scene: Option<&ChartScene>,
    image_pixels: &mut u64,
) -> Result<(), ChartError> {
    let badge_prims = usize::from(panel.badge.is_some());
    let content_prims = sub_scene.map_or(1, |sub| usize::from(sub.background.is_some()).saturating_add(sub.primitives.len()));
    let added_prims = 2_usize.saturating_add(content_prims).saturating_add(badge_prims);
    check_layout_primitive_budget(scene.primitives.len(), added_prims, "layout panel")?;

    if let Some(sub) = sub_scene {
        let next_points = scene.plotted_points.len().saturating_add(sub.plotted_points.len());
        if next_points > MAX_LAYOUT_PRIMITIVES {
            return Err(ChartError::ResourceLimit {
                message: format!("layout plotted point metadata count {next_points} exceeds layout budget {MAX_LAYOUT_PRIMITIVES}"),
            });
        }
    }

    let bounds = panel.bounds;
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
        for prim in &sub.primitives {
            if let ScenePrimitive::RasterImage(img) = prim {
                let declared_px = u64::from(img.pixel_size.0).saturating_mul(u64::from(img.pixel_size.1));
                let buf_px = (img.rgba.len() / 4) as u64;
                let px = declared_px.max(buf_px);
                let next = image_pixels.saturating_add(px);
                if next > MAX_IMAGE_PIXELS {
                    scene.warnings.push(ChartWarning::new(
                        "embedded_image_budget_exceeded",
                        format!("panel {} embedded image `{}` exceeds cumulative pixel budget {MAX_IMAGE_PIXELS}", panel.panel_idx + 1, img.asset_id),
                    ));
                    continue;
                }
                *image_pixels = next;
            }
            scene.primitives.push(transform_primitive(prim, panel.tx, panel.ty, panel.scale));
        }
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
    Ok(())
}

fn transform_point(p: PointPt, tx: f64, ty: f64, s: f64) -> PointPt {
    PointPt::new(tx + p.x * s, ty + p.y * s)
}

fn transform_rect(r: RectPt, tx: f64, ty: f64, s: f64) -> RectPt {
    RectPt::new(tx + r.x * s, ty + r.y * s, r.width * s, r.height * s)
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
    }
}
