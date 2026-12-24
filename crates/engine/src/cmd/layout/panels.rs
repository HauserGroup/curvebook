//! Layout panel placement, origin alignment, scaling equalization, reordering, and removal handlers.

use curvebook_doc::{DocError, ErrorCode, LayoutItem, LayoutSpec, MAX_LAYOUT_ITEMS, RectPt};
use serde_json::{Value, json};

use super::super::Ctx;
use super::super::analysis::norm_alnum_lower;
use super::super::graph::parse_rect_pt;
use super::super::helpers::{bad_input, bad_input_ptr, parse_sheet_id, require_graph_sheet, require_layout_sheet, require_layout_sheet_mut};
use crate::{CommandOutcome, EngineError};

/// Return all registered publication layout command specifications.
use super::{
    LayoutAddPanelParams, LayoutAlignOriginsParams, LayoutDistributeParams, LayoutEqualizeScalingParams, LayoutRemovePanelParams,
    LayoutReorderPanelParams, mutate_layout_sheet, resolve_layout_panel_index, unique_layout_panel_id, validate_layout_spec_in_doc,
};

pub(crate) fn exec_layout_add_panel(ctx: &mut Ctx<'_>, params: LayoutAddPanelParams) -> Result<CommandOutcome, EngineError> {
    let id = parse_sheet_id(&params.sheet_id)?;
    let doc = &mut ctx.session.doc;

    let next_idx = {
        let layout = require_layout_sheet(doc, &id)?;
        layout.spec.items.len()
    };
    if next_idx >= MAX_LAYOUT_ITEMS {
        return Err(DocError::TooManyLayoutItems { count: next_idx + 1, max: MAX_LAYOUT_ITEMS }.into());
    }

    let inferred_kind = if params.graph_sheet_id.is_some() {
        "graph"
    } else if params.source_sheet_id.is_some() {
        "table"
    } else {
        "text"
    };
    let panel_kind = params.kind.as_deref().unwrap_or(inferred_kind);
    let panel_kind_norm = panel_kind.trim().to_ascii_lowercase();

    let reject_inapplicable = |cond: bool, ptr: &str, opt: &str, kind_label: &str| -> Result<(), EngineError> {
        if cond {
            return Err(bad_input_ptr(ptr, format!("`{opt}` is not supported for `{kind_label}` layout panels"))
                .with_remediation(format!("Remove `{opt}` when adding a `{kind_label}` panel.")));
        }
        Ok(())
    };

    let (item, bounds_pt) = match panel_kind_norm.as_str() {
        "graph" | "live_graph" => {
            reject_inapplicable(params.source_sheet_id.is_some(), "/source_sheet_id", "source_sheet_id", "graph")?;
            reject_inapplicable(params.tab_id.is_some(), "/tab_id", "tab_id", "graph")?;
            reject_inapplicable(params.markdown.is_some(), "/markdown", "markdown", "graph")?;
            reject_inapplicable(params.font_size_pt.is_some(), "/font_size_pt", "font_size_pt", "graph")?;
            let raw_graph = params.graph_sheet_id.as_deref().ok_or_else(|| {
                bad_input_ptr("/graph_sheet_id", "missing `graph_sheet_id` for `graph` panel")
                    .with_remediation("Provide a valid `graph_sheet_id` referencing an existing graph sheet.")
            })?;
            let graph_id = parse_sheet_id(raw_graph)?;
            let Some(gs) = doc.graph_sheet(&graph_id) else {
                return Err(EngineError::with_code(ErrorCode::NotFound, format!("graph sheet `{graph_id}` not found"))
                    .with_remediation("Verify `graph_sheet_id` exists in the current project.")
                    .with_details(json!({ "pointer": "/graph_sheet_id", "sheet_id": graph_id.as_str() })));
            };
            let nat_size = Some((gs.spec.canvas_size_pt.width, gs.spec.canvas_size_pt.height));
            let (bounds_pt, panel_id) = {
                let layout = require_layout_sheet(doc, &id)?;
                let bounds = resolve_panel_bounds(&layout.spec, &params, PanelPlaceKind::Graph, nat_size)?;
                let pid = unique_layout_panel_id(&layout.spec.items, params.panel_id.as_deref());
                (bounds, pid)
            };
            (
                LayoutItem::LiveGraph {
                    id: panel_id,
                    graph_sheet_id: graph_id,
                    bounds_pt,
                    scale_percent: params.scale_percent.unwrap_or(100.0),
                    badge_override: params.badge_override,
                },
                bounds_pt,
            )
        }
        "table" | "live_table" => {
            reject_inapplicable(params.graph_sheet_id.is_some(), "/graph_sheet_id", "graph_sheet_id", "table")?;
            reject_inapplicable(params.scale_percent.is_some(), "/scale_percent", "scale_percent", "table")?;
            reject_inapplicable(params.badge_override.is_some(), "/badge_override", "badge_override", "table")?;
            reject_inapplicable(params.keep_own_axis_labels.is_some(), "/keep_own_axis_labels", "keep_own_axis_labels", "table")?;
            reject_inapplicable(params.markdown.is_some(), "/markdown", "markdown", "table")?;
            reject_inapplicable(params.font_size_pt.is_some(), "/font_size_pt", "font_size_pt", "table")?;
            let raw_source = params.source_sheet_id.as_deref().ok_or_else(|| {
                bad_input_ptr("/source_sheet_id", "missing `source_sheet_id` for `table` panel")
                    .with_remediation("Provide a `source_sheet_id` referencing an existing sheet.")
            })?;
            let source_id = parse_sheet_id(raw_source)?;
            if doc.sheet_section(&source_id).is_none() {
                return Err(EngineError::with_code(ErrorCode::NotFound, format!("table source sheet `{source_id}` not found"))
                    .with_remediation("Verify `source_sheet_id` references an existing sheet in the project.")
                    .with_details(json!({ "pointer": "/source_sheet_id", "sheet_id": source_id.as_str() })));
            }
            let (bounds_pt, panel_id) = {
                let layout = require_layout_sheet(doc, &id)?;
                let bounds = resolve_panel_bounds(&layout.spec, &params, PanelPlaceKind::Table, None)?;
                let pid = unique_layout_panel_id(&layout.spec.items, params.panel_id.as_deref());
                (bounds, pid)
            };
            (
                LayoutItem::LiveTable {
                    id: panel_id,
                    source_sheet_id: source_id,
                    tab_id: params.tab_id,
                    bounds_pt,
                    selected_rows: None,
                    selected_cols: None,
                    style: curvebook_doc::EmbeddedTableStyle::default(),
                },
                bounds_pt,
            )
        }
        "text" | "callout" | "text_callout" => {
            reject_inapplicable(params.graph_sheet_id.is_some(), "/graph_sheet_id", "graph_sheet_id", "text")?;
            reject_inapplicable(params.source_sheet_id.is_some(), "/source_sheet_id", "source_sheet_id", "text")?;
            reject_inapplicable(params.tab_id.is_some(), "/tab_id", "tab_id", "text")?;
            reject_inapplicable(params.scale_percent.is_some(), "/scale_percent", "scale_percent", "text")?;
            reject_inapplicable(params.badge_override.is_some(), "/badge_override", "badge_override", "text")?;
            reject_inapplicable(params.keep_own_axis_labels.is_some(), "/keep_own_axis_labels", "keep_own_axis_labels", "text")?;
            let markdown = params.markdown.clone().ok_or_else(|| {
                bad_input_ptr("/markdown", "missing `markdown` for text callout panel").with_remediation("Supply `markdown` for a text panel.")
            })?;
            let (bounds_pt, panel_id) = {
                let layout = require_layout_sheet(doc, &id)?;
                let bounds = resolve_panel_bounds(&layout.spec, &params, PanelPlaceKind::Text, None)?;
                let pid = unique_layout_panel_id(&layout.spec.items, params.panel_id.as_deref());
                (bounds, pid)
            };
            (LayoutItem::TextCallout { id: panel_id, markdown, bounds_pt, font_size_pt: params.font_size_pt.unwrap_or(10.0) }, bounds_pt)
        }
        other => {
            return Err(bad_input(format!("unknown layout panel kind `{other}`"))
                .with_remediation("Use `graph`, `table`, or `text`.")
                .with_details(json!({ "pointer": "/kind", "kind": other })));
        }
    };

    let (added_panel_id, panel_count, oob_warnings) = mutate_layout_sheet(doc, &id, |_doc, candidate_spec| {
        let added_panel_id = item.id().to_owned();
        candidate_spec.add_item(item).map_err(DocError::from)?;
        if params.keep_own_axis_labels == Some(true) && !candidate_spec.keep_own_axis_label_panel_ids.contains(&added_panel_id) {
            candidate_spec.keep_own_axis_label_panel_ids.push(added_panel_id.clone());
        }
        Ok((added_panel_id, candidate_spec.items.len(), collect_layout_out_of_bounds_warnings(candidate_spec)))
    })?;

    Ok(CommandOutcome::mutated(
        "layout.addPanel",
        format!("added panel `{added_panel_id}` to layout `{id}`"),
        json!({
            "sheet_id": id.as_str(),
            "panel_id": added_panel_id,
            "panel_index": panel_count - 1,
            "panel_count": panel_count,
            "bounds_pt": bounds_pt,
        }),
    )
    .with_warnings(oob_warnings))
}

pub(crate) fn exec_layout_align_origins(ctx: &mut Ctx<'_>, params: LayoutAlignOriginsParams) -> Result<CommandOutcome, EngineError> {
    let id = parse_sheet_id(&params.sheet_id)?;
    let align = params.align.unwrap_or(true);
    let normalize_bounds = params.normalize_bounds.unwrap_or(true);

    let (aligned_rects, oob_warnings) = mutate_layout_sheet(&mut ctx.session.doc, &id, |_doc, candidate_spec| {
        candidate_spec.align_plot_origins = align;
        if align && normalize_bounds {
            align_live_graph_bounds(&mut candidate_spec.items);
        }
        let aligned_rects: Vec<Value> = candidate_spec
            .items
            .iter()
            .enumerate()
            .filter_map(|(idx, item)| match item {
                LayoutItem::LiveGraph { graph_sheet_id, bounds_pt, .. } => Some(json!({
                    "panel_index": idx,
                    "graph_sheet_id": graph_sheet_id.as_str(),
                    "x": bounds_pt.x,
                    "y": bounds_pt.y,
                    "width": bounds_pt.width,
                    "height": bounds_pt.height,
                })),
                LayoutItem::LiveTable { .. } | LayoutItem::TextCallout { .. } | LayoutItem::EmbeddedImage { .. } => None,
            })
            .collect();
        Ok((aligned_rects, collect_layout_out_of_bounds_warnings(candidate_spec)))
    })?;

    Ok(CommandOutcome::mutated(
        "layout.alignOrigins",
        format!("aligned plot origins on layout `{id}`"),
        json!({
            "sheet_id": id.as_str(),
            "align_plot_origins": align,
            "aligned_panels": aligned_rects.len(),
            "panels": aligned_rects,
        }),
    )
    .with_warnings(oob_warnings))
}

#[derive(Debug, Clone, Copy)]
enum EqualizeScaleMode {
    MatchSmallest,
    MatchLargest,
    ExplicitPercent(f64),
}

fn parse_equalize_scale_mode(mode: Option<&str>, percent: Option<f64>) -> Result<EqualizeScaleMode, EngineError> {
    let norm = mode.map(norm_alnum_lower);
    match norm.as_deref() {
        None => {
            if let Some(p) = percent {
                validate_scale_percent_range(p)?;
                Ok(EqualizeScaleMode::ExplicitPercent(p))
            } else {
                Ok(EqualizeScaleMode::MatchSmallest)
            }
        }
        Some("matchsmallest" | "smallest") => Ok(EqualizeScaleMode::MatchSmallest),
        Some("matchlargest" | "largest") => Ok(EqualizeScaleMode::MatchLargest),
        Some("explicitpercent" | "explicit") => {
            let p = percent.ok_or_else(|| bad_input_ptr("/percent", "`explicit_percent` mode requires `percent` in [5.0, 500.0]"))?;
            validate_scale_percent_range(p)?;
            Ok(EqualizeScaleMode::ExplicitPercent(p))
        }
        Some(other) => Err(bad_input_ptr("/mode", format!("invalid `equalizeScaling` mode `{other}`"))),
    }
}

fn validate_scale_percent_range(p: f64) -> Result<(), EngineError> {
    if !p.is_finite() || !(5.0..=500.0).contains(&p) {
        return Err(bad_input_ptr("/percent", "`percent` must be finite and in [5.0, 500.0]"));
    }
    Ok(())
}

pub(super) fn collect_layout_out_of_bounds_warnings(spec: &LayoutSpec) -> Vec<String> {
    let page = spec.page_size_pt();
    let mut warnings = Vec::new();
    for item in &spec.items {
        let b = layout_item_bounds_ref(item);
        if b.x < -0.5 || b.y < -0.5 || b.x + b.width > page.width + 0.5 || b.y + b.height > page.height + 0.5 {
            warnings.push(format!(
                "layout_item_out_of_bounds: layout item '{}' ({:.1},{:.1} {:.1}x{:.1} pt) extends outside page bounds ({:.1}x{:.1} pt)",
                item.id(),
                b.x,
                b.y,
                b.width,
                b.height,
                page.width,
                page.height
            ));
        }
    }
    warnings
}

/// Measure each LiveGraph panel's actual drawn plot rectangle and background width from a compiled layout scene (`CB-1721`).
///
/// NOTE(@integrator): replace with `curvebook_chart::resolve_layout_panel_metrics` once `fix/wave2-io-chart` merges.
fn measure_drawn_panel_rects(
    layout_id: &curvebook_doc::SheetId,
    title: &str,
    spec: &LayoutSpec,
    doc: &curvebook_doc::ProjectDocument,
) -> Result<std::collections::HashMap<usize, (Option<curvebook_chart::RectPt>, Option<f64>)>, EngineError> {
    let temp = curvebook_doc::LayoutSheet::new(layout_id.clone(), title.to_owned(), spec.clone())?;
    let scene = curvebook_chart::compile_layout(&temp, doc)
        .map_err(|err| EngineError::with_code(ErrorCode::InternalError, format!("failed compiling layout `{layout_id}`: {err}")))?;
    let mut axes_bbox: std::collections::HashMap<usize, (f64, f64, f64, f64)> = std::collections::HashMap::new();
    let mut clip_or_bg: std::collections::HashMap<usize, (Option<curvebook_chart::RectPt>, Option<f64>)> = std::collections::HashMap::new();
    let mut active_panel: Option<(usize, usize)> = None;
    let mut axes_group_depth: Option<usize> = None;
    let mut group_depth: usize = 0;
    let mut saw_outer_clip = false;
    for prim in &scene.primitives {
        match prim {
            curvebook_chart::ScenePrimitive::PushGroup { id } => {
                group_depth += 1;
                if active_panel.is_none()
                    && let Some(num) = id.strip_prefix("panel-").and_then(|s| s.parse::<usize>().ok())
                    && num >= 1
                {
                    active_panel = Some((num - 1, group_depth));
                    saw_outer_clip = false;
                } else if active_panel.is_some() && axes_group_depth.is_none() && id == "axes" {
                    axes_group_depth = Some(group_depth);
                }
            }
            curvebook_chart::ScenePrimitive::PopGroup => {
                if axes_group_depth == Some(group_depth) {
                    axes_group_depth = None;
                }
                if let Some((_, depth)) = active_panel
                    && group_depth == depth
                {
                    active_panel = None;
                }
                group_depth = group_depth.saturating_sub(1);
            }
            curvebook_chart::ScenePrimitive::PushClip { .. } if active_panel.is_some() && !saw_outer_clip => {
                saw_outer_clip = true;
            }
            curvebook_chart::ScenePrimitive::Path { path, clip, fill, stroke, .. } => {
                let Some((pidx, _)) = active_panel else { continue };
                if axes_group_depth.is_some() {
                    let b = axes_bbox.entry(pidx).or_insert((f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY));
                    for cmd in &path.commands {
                        match cmd {
                            curvebook_chart::PathCmd::MoveTo(p) | curvebook_chart::PathCmd::LineTo(p) => {
                                b.0 = b.0.min(p.x);
                                b.1 = b.1.min(p.y);
                                b.2 = b.2.max(p.x);
                                b.3 = b.3.max(p.y);
                            }
                            _ => {}
                        }
                    }
                    continue;
                }
                let entry = clip_or_bg.entry(pidx).or_insert((None, None));
                if let Some(c) = clip
                    && c.width > 0.0
                    && c.height > 0.0
                {
                    entry.0 = Some(match entry.0 {
                        Some(prev) => {
                            let x0 = prev.x.min(c.x);
                            let y0 = prev.y.min(c.y);
                            let x1 = prev.right().max(c.right());
                            let y1 = prev.bottom().max(c.bottom());
                            curvebook_chart::RectPt::new(x0, y0, x1 - x0, y1 - y0)
                        }
                        None => *c,
                    });
                } else if entry.1.is_none() && saw_outer_clip && fill.is_some() && stroke.is_none() {
                    let mut min_x = f64::INFINITY;
                    let mut max_x = f64::NEG_INFINITY;
                    for cmd in &path.commands {
                        match cmd {
                            curvebook_chart::PathCmd::MoveTo(p) | curvebook_chart::PathCmd::LineTo(p) => {
                                min_x = min_x.min(p.x);
                                max_x = max_x.max(p.x);
                            }
                            _ => {}
                        }
                    }
                    if min_x.is_finite() && max_x.is_finite() && max_x > min_x {
                        entry.1 = Some(max_x - min_x);
                    }
                }
            }
            _ => {}
        }
    }
    for (pidx, (x0, y0, x1, y1)) in axes_bbox {
        if x0.is_finite() && y0.is_finite() && x1 > x0 && y1 > y0 {
            let entry = clip_or_bg.entry(pidx).or_insert((None, None));
            entry.0 = Some(curvebook_chart::RectPt::new(x0, y0, x1 - x0, y1 - y0));
        }
    }
    Ok(clip_or_bg)
}

pub(crate) fn exec_layout_equalize_scaling(ctx: &mut Ctx<'_>, params: LayoutEqualizeScalingParams) -> Result<CommandOutcome, EngineError> {
    let id = parse_sheet_id(&params.sheet_id)?;
    let mode = parse_equalize_scale_mode(params.mode.as_deref(), params.percent)?;
    let doc = &ctx.session.doc;
    let layout_sheet = require_layout_sheet(doc, &id)?;
    let layout_title = layout_sheet.title.clone();
    let mut candidate_spec = layout_sheet.spec.clone();

    let mut target_indices: Vec<usize> = Vec::new();
    let filter_by_id_or_idx = params.panel_ids.is_some() || params.panel_indices.is_some();
    if let Some(ref indices) = params.panel_indices {
        for &idx in indices {
            let Some(item) = candidate_spec.items.get(idx) else {
                return Err(bad_input(format!("`panel_index` {idx} out of bounds")));
            };
            if !matches!(item, LayoutItem::LiveGraph { .. }) {
                return Err(bad_input(format!("panel `{idx}` is not a live graph panel")));
            }
            if !target_indices.contains(&idx) {
                target_indices.push(idx);
            }
        }
    }
    if let Some(ref ids) = params.panel_ids {
        for pid in ids {
            let Some(idx) = candidate_spec.items.iter().position(|it| it.id() == pid) else {
                return Err(EngineError::with_code(ErrorCode::NotFound, format!("panel `{pid}` not found on layout `{id}`")));
            };
            if !matches!(candidate_spec.items.get(idx), Some(LayoutItem::LiveGraph { .. })) {
                return Err(bad_input(format!("panel `{pid}` is not a live graph panel")));
            }
            if !target_indices.contains(&idx) {
                target_indices.push(idx);
            }
        }
    }
    if !filter_by_id_or_idx {
        for (idx, item) in candidate_spec.items.iter().enumerate() {
            if matches!(item, LayoutItem::LiveGraph { .. }) {
                target_indices.push(idx);
            }
        }
    }
    if target_indices.is_empty() {
        return Err(EngineError::with_code(ErrorCode::Conflict, format!("layout `{id}` has no target live graph panels to equalize")));
    }

    // Map item index -> 0-based LiveGraph panel index (`panel-1`, `panel-2`, ...) for scene measurement.
    let mut item_to_live_panel: std::collections::HashMap<usize, usize> = std::collections::HashMap::new();
    let mut live_counter = 0usize;
    for (idx, item) in candidate_spec.items.iter().enumerate() {
        if matches!(item, LayoutItem::LiveGraph { .. }) {
            item_to_live_panel.insert(idx, live_counter);
            live_counter += 1;
        }
    }

    let initial_drawn = measure_drawn_panel_rects(&id, &layout_title, &candidate_spec, doc)?;

    struct PanelMetric {
        idx: usize,
        live_idx: usize,
        sub_w: f64,
        sub_h: f64,
        plot_x: f64,
        plot_y: f64,
        plot_w: f64,
        plot_h: f64,
        cur_plot_w: f64,
    }
    let mut all_live_metrics: Vec<PanelMetric> = Vec::with_capacity(live_counter);
    for (idx, item) in candidate_spec.items.iter().enumerate() {
        let LayoutItem::LiveGraph { graph_sheet_id, bounds_pt, scale_percent, .. } = item else {
            continue;
        };
        let live_idx = item_to_live_panel.get(&idx).copied().unwrap_or(0);
        let gs = require_graph_sheet(doc, graph_sheet_id)?;
        let sub = curvebook_chart::compile_graph(gs, doc)
            .map_err(|err| EngineError::with_code(ErrorCode::InternalError, format!("failed compiling panel graph `{graph_sheet_id}`: {err}")))?;
        let sub_w = sub.width_pt.max(1.0);
        let sub_h = sub.height_pt.max(1.0);
        let plot_x = sub.plot_rect_pt.x.max(0.0);
        let plot_y = sub.plot_rect_pt.y.max(0.0);
        let plot_w = sub.plot_rect_pt.width.max(1.0);
        let plot_h = sub.plot_rect_pt.height.max(1.0);
        let fit = (bounds_pt.width / sub_w).min(bounds_pt.height / sub_h);
        let pct_frac = if scale_percent.is_finite() && *scale_percent > 0.0 { *scale_percent / 100.0 } else { 1.0 };
        let fallback_scale = (fit * pct_frac).max(0.05);
        let cur_plot_w = initial_drawn
            .get(&live_idx)
            .and_then(|(clip, bg_w)| clip.map(|r| r.width).or_else(|| bg_w.map(|w| plot_w * (w / sub_w))))
            .unwrap_or(plot_w * fallback_scale);
        all_live_metrics.push(PanelMetric { idx, live_idx, sub_w, sub_h, plot_x, plot_y, plot_w, plot_h, cur_plot_w });
    }

    let target_metrics: Vec<&PanelMetric> = all_live_metrics.iter().filter(|m| target_indices.contains(&m.idx)).collect();
    let requested_target_plot_w = match mode {
        EqualizeScaleMode::MatchSmallest => target_metrics.iter().map(|m| m.cur_plot_w).fold(f64::INFINITY, f64::min),
        EqualizeScaleMode::MatchLargest => target_metrics.iter().map(|m| m.cur_plot_w).fold(0.0_f64, f64::max),
        EqualizeScaleMode::ExplicitPercent(p) => target_metrics.first().map_or(1.0, |m| m.plot_w) * (p / 100.0).max(0.05),
    };

    let is_legacy_layout = matches!(candidate_spec.style_profile, curvebook_doc::FigureStyleProfile::LegacyV1);
    let uses_protrusion_grid = !is_legacy_layout && candidate_spec.protrusion_grid.enabled;

    let mut desired_scales: std::collections::HashMap<usize, f64> = std::collections::HashMap::with_capacity(all_live_metrics.len());
    for m in &all_live_metrics {
        let s = if target_indices.contains(&m.idx) {
            match mode {
                EqualizeScaleMode::MatchSmallest | EqualizeScaleMode::MatchLargest => (requested_target_plot_w / m.plot_w).max(0.05),
                EqualizeScaleMode::ExplicitPercent(p) => (p / 100.0).max(0.05),
            }
        } else {
            (m.cur_plot_w / m.plot_w).max(0.05)
        };
        desired_scales.insert(m.idx, s);
    }

    if uses_protrusion_grid {
        for m in &all_live_metrics {
            if !target_indices.contains(&m.idx) {
                continue;
            }
            let desired_scale = desired_scales.get(&m.idx).copied().unwrap_or(1.0);
            if let Some(LayoutItem::LiveGraph { scale_percent, .. }) = candidate_spec.items.get_mut(m.idx) {
                *scale_percent = (desired_scale * 100.0).max(0.01);
            }
        }
    } else {
        // Step 1: ensure each target panel's outer box can hold its scaled graph.
        for m in &all_live_metrics {
            if !target_indices.contains(&m.idx) {
                continue;
            }
            let desired_scale = desired_scales.get(&m.idx).copied().unwrap_or(1.0);
            if let Some(LayoutItem::LiveGraph { bounds_pt, .. }) = candidate_spec.items.get_mut(m.idx) {
                let needed_w = m.sub_w * desired_scale;
                let needed_h = m.sub_h * desired_scale;
                if bounds_pt.width + 1e-6 < needed_w {
                    bounds_pt.width = needed_w;
                }
                if bounds_pt.height + 1e-6 < needed_h {
                    bounds_pt.height = needed_h;
                }
            }
        }
        // Step 2 (CB-1721): when `align_plot_origins` is enabled, widen column siblings' bounds so
        // `align_placed_panel_origins` never shrinks a smaller-margin panel's scale below `desired_scale`.
        if candidate_spec.align_plot_origins {
            let panel_rects: Vec<(usize, RectPt)> = all_live_metrics
                .iter()
                .filter_map(|m| match candidate_spec.items.get(m.idx) {
                    Some(LayoutItem::LiveGraph { bounds_pt, .. }) => Some((m.idx, *bounds_pt)),
                    _ => None,
                })
                .collect();
            for m in &all_live_metrics {
                if !target_indices.contains(&m.idx) {
                    continue;
                }
                let Some(&(_, b_i)) = panel_rects.iter().find(|(idx, _)| *idx == m.idx) else { continue };
                let desired_scale = desired_scales.get(&m.idx).copied().unwrap_or(1.0);
                let col_peers: Vec<&PanelMetric> = all_live_metrics
                    .iter()
                    .filter(|p| panel_rects.iter().any(|(idx, b)| *idx == p.idx && (b.x - b_i.x).abs() <= 16.0))
                    .collect();
                if col_peers.len() >= 2 {
                    let max_origin_x = col_peers
                        .iter()
                        .filter_map(|p| {
                            let bp = panel_rects.iter().find(|(idx, _)| *idx == p.idx)?.1;
                            let sp = desired_scales.get(&p.idx).copied().unwrap_or(1.0);
                            Some(bp.x + sp * p.plot_x)
                        })
                        .fold(b_i.x + desired_scale * m.plot_x, f64::max);
                    let needed_right = max_origin_x + desired_scale * (m.sub_w - m.plot_x).max(1.0);
                    let needed_w = needed_right - b_i.x;
                    if let Some(LayoutItem::LiveGraph { bounds_pt, .. }) = candidate_spec.items.get_mut(m.idx)
                        && bounds_pt.width + 1e-6 < needed_w
                    {
                        bounds_pt.width = needed_w;
                    }
                }
                if is_legacy_layout {
                    let row_peers: Vec<&PanelMetric> = all_live_metrics
                        .iter()
                        .filter(|p| panel_rects.iter().any(|(idx, b)| *idx == p.idx && (b.y - b_i.y).abs() <= 16.0))
                        .collect();
                    if row_peers.len() >= 2 {
                        let max_origin_y = row_peers
                            .iter()
                            .filter_map(|p| {
                                let bp = panel_rects.iter().find(|(idx, _)| *idx == p.idx)?.1;
                                let sp = desired_scales.get(&p.idx).copied().unwrap_or(1.0);
                                Some(bp.y + sp * p.plot_y)
                            })
                            .fold(b_i.y + desired_scale * m.plot_y, f64::max);
                        let needed_bottom = max_origin_y + desired_scale * (m.sub_h - m.plot_y).max(1.0);
                        let needed_h = needed_bottom - b_i.y;
                        if let Some(LayoutItem::LiveGraph { bounds_pt, .. }) = candidate_spec.items.get_mut(m.idx)
                            && bounds_pt.height + 1e-6 < needed_h
                        {
                            bounds_pt.height = needed_h;
                        }
                    }
                }
            }
        }
        // Step 3: compute `scale_percent` relative to final `bounds_pt` fit.
        for m in &all_live_metrics {
            if !target_indices.contains(&m.idx) {
                continue;
            }
            let desired_scale = desired_scales.get(&m.idx).copied().unwrap_or(1.0);
            if let Some(LayoutItem::LiveGraph { bounds_pt, scale_percent, .. }) = candidate_spec.items.get_mut(m.idx) {
                let new_fit = (bounds_pt.width / m.sub_w).min(bounds_pt.height / m.sub_h);
                *scale_percent = ((desired_scale / new_fit.max(1e-6)) * 100.0).max(0.01);
            }
        }
    }

    validate_layout_spec_in_doc(doc, &id, &candidate_spec)?;
    // Measure actual drawn plot sizes after mutation so reported values match what renders (`CB-1721`).
    let final_drawn = measure_drawn_panel_rects(&id, &layout_title, &candidate_spec, doc)?;
    let mut summary_panels = Vec::with_capacity(target_indices.len());
    let mut actual_plot_widths = Vec::with_capacity(target_indices.len());
    for m in &all_live_metrics {
        if !target_indices.contains(&m.idx) {
            continue;
        }
        let Some(LayoutItem::LiveGraph { id: panel_id, graph_sheet_id, scale_percent, .. }) = candidate_spec.items.get(m.idx) else {
            continue;
        };
        let desired_scale = desired_scales.get(&m.idx).copied().unwrap_or(1.0);
        let (drawn_w, drawn_h, drawn_scale) = match final_drawn.get(&m.live_idx) {
            Some((Some(clip), _)) => (clip.width, clip.height, clip.width / m.plot_w),
            Some((None, Some(bg_w))) => {
                let s = bg_w / m.sub_w;
                (m.plot_w * s, m.plot_h * s, s)
            }
            _ => (m.plot_w * desired_scale, m.plot_h * desired_scale, desired_scale),
        };
        actual_plot_widths.push(drawn_w);
        summary_panels.push(json!({
            "panel_index": m.idx,
            "panel_id": panel_id,
            "graph_sheet_id": graph_sheet_id.as_str(),
            "scale_percent": *scale_percent,
            "effective_scale": drawn_scale,
            "rendered_plot_width_pt": drawn_w,
            "rendered_plot_height_pt": drawn_h,
        }));
    }
    let reported_target_plot_w = actual_plot_widths.first().copied().unwrap_or(requested_target_plot_w);

    let oob_warnings = collect_layout_out_of_bounds_warnings(&candidate_spec);
    require_layout_sheet_mut(&mut ctx.session.doc, &id)?.spec = candidate_spec;

    Ok(CommandOutcome::mutated(
        "layout.equalizeScaling",
        format!("equalized scaling across {} panel(s) on layout `{id}`", summary_panels.len()),
        json!({
            "sheet_id": id.as_str(),
            "target_plot_width_pt": reported_target_plot_w,
            "panels": summary_panels,
        }),
    )
    .with_warnings(oob_warnings))
}

pub(crate) fn exec_layout_reorder_panel(ctx: &mut Ctx<'_>, params: LayoutReorderPanelParams) -> Result<CommandOutcome, EngineError> {
    let id = parse_sheet_id(&params.sheet_id)?;
    let (moved_id, old_idx, new_idx, canonical_action, len, mutated) = mutate_layout_sheet(&mut ctx.session.doc, &id, |_doc, candidate_spec| {
        let len = candidate_spec.items.len();
        if len == 0 {
            return Err(EngineError::with_code(ErrorCode::Conflict, format!("layout `{id}` has no panels to reorder")));
        }
        let old_idx = resolve_layout_panel_index(&candidate_spec.items, &id, params.panel_index, params.panel_id.as_deref(), "panel_index")?;
        let norm_action = norm_alnum_lower(&params.action);
        let (canonical_action, new_idx) = match norm_action.as_str() {
            "bringtofront" | "front" | "top" => ("bring_to_front", len - 1),
            "bringforward" | "forward" | "up" => ("bring_forward", (old_idx + 1).min(len - 1)),
            "sendbackward" | "backward" | "down" => ("send_backward", old_idx.saturating_sub(1)),
            "sendtoback" | "back" | "bottom" => ("send_to_back", 0),
            _ => {
                return Err(bad_input_ptr(
                    "/action",
                    format!(
                        "unknown reorder action `{}`; expected `bring_to_front`, `bring_forward`, `send_backward`, or `send_to_back`",
                        params.action
                    ),
                ));
            }
        };
        let moved_item = candidate_spec.items.get(old_idx).ok_or_else(|| bad_input(format!("panel index {old_idx} out of bounds")))?;
        let moved_id = moved_item.id().to_owned();
        let mutated = old_idx != new_idx;
        if mutated {
            let item = candidate_spec.items.remove(old_idx);
            candidate_spec.items.insert(new_idx, item);
        }
        Ok((moved_id, old_idx, new_idx, canonical_action, len, mutated))
    })?;

    Ok(CommandOutcome {
        command_id: String::from("layout.reorderPanel"),
        mutated,
        message: format!("reordered panel `{moved_id}` on layout `{id}` ({canonical_action}: {old_idx} -> {new_idx})"),
        payload: json!({
            "sheet_id": id.as_str(),
            "panel_id": moved_id,
            "old_index": old_idx,
            "new_index": new_idx,
            "action": canonical_action,
            "panel_count": len,
        }),
        warnings: Vec::new(),
    })
}

pub(crate) fn exec_layout_remove_panel(ctx: &mut Ctx<'_>, params: LayoutRemovePanelParams) -> Result<CommandOutcome, EngineError> {
    let id = parse_sheet_id(&params.sheet_id)?;
    let (removed_id, target_idx, remaining) = mutate_layout_sheet(&mut ctx.session.doc, &id, |_doc, candidate_spec| {
        if candidate_spec.items.is_empty() {
            return Err(EngineError::with_code(ErrorCode::Conflict, format!("layout `{id}` has no panels to remove")));
        }
        let target_idx = resolve_layout_panel_index(&candidate_spec.items, &id, params.panel_index, params.panel_id.as_deref(), "panel_index")?;
        let removed_item = candidate_spec.items.remove(target_idx);
        let removed_id = removed_item.id().to_owned();
        candidate_spec.keep_own_axis_label_panel_ids.retain(|pid| pid != &removed_id);
        candidate_spec.protrusion_grid.placements.retain(|p| p.item_id != removed_id);
        let remaining = candidate_spec.items.len();
        Ok((removed_id, target_idx, remaining))
    })?;

    Ok(CommandOutcome::mutated(
        "layout.removePanel",
        format!("removed panel `{removed_id}` from layout `{id}`"),
        json!({
            "sheet_id": id.as_str(),
            "panel_id": removed_id,
            "removed_index": target_idx,
            "panel_count": remaining,
        }),
    ))
}

// ---------------------------------------------------------------------------
// Geometry, Resize, and Field Parsers
// ---------------------------------------------------------------------------

fn align_live_graph_bounds(items: &mut [LayoutItem]) {
    let mut rects: Vec<(usize, RectPt)> = items
        .iter()
        .enumerate()
        .filter_map(|(idx, it)| match it {
            LayoutItem::LiveGraph { bounds_pt, .. } => Some((idx, *bounds_pt)),
            LayoutItem::LiveTable { .. } | LayoutItem::TextCallout { .. } | LayoutItem::EmbeddedImage { .. } => None,
        })
        .collect();
    if rects.len() < 2 {
        return;
    }
    align_axis_bands(&mut rects, true);
    align_axis_bands(&mut rects, false);
    for (item_idx, new_rect) in rects {
        if let Some(LayoutItem::LiveGraph { bounds_pt, .. }) = items.get_mut(item_idx) {
            *bounds_pt = new_rect;
        }
    }
}

fn align_axis_bands(rects: &mut [(usize, RectPt)], vertical_col: bool) {
    let mut done = vec![false; rects.len()];
    for i in 0..rects.len() {
        if done.get(i).copied().unwrap_or(true) {
            continue;
        }
        let Some(&(_, ref_r)) = rects.get(i) else {
            continue;
        };
        let span = if vertical_col { ref_r.width } else { ref_r.height }.max(40.0) * 0.35;
        let ref_coord = if vertical_col { ref_r.x } else { ref_r.y };
        let mut target = ref_coord;
        let mut group = vec![i];
        for (j, (_, rj)) in rects.iter().enumerate().skip(i + 1) {
            let coord_j = if vertical_col { rj.x } else { rj.y };
            if !done.get(j).copied().unwrap_or(true) && (coord_j - ref_coord).abs() <= span {
                target = target.max(coord_j);
                group.push(j);
            }
        }
        for idx in group {
            if let Some(d) = done.get_mut(idx) {
                *d = true;
            }
            if let Some((_, rect)) = rects.get_mut(idx) {
                if vertical_col {
                    rect.x = target;
                } else {
                    rect.y = target;
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PanelPlaceKind {
    Graph,
    Table,
    Text,
}

fn layout_item_bounds_ref(item: &LayoutItem) -> RectPt {
    match item {
        LayoutItem::LiveGraph { bounds_pt, .. }
        | LayoutItem::LiveTable { bounds_pt, .. }
        | LayoutItem::TextCallout { bounds_pt, .. }
        | LayoutItem::EmbeddedImage { bounds_pt, .. } => *bounds_pt,
    }
}

fn layout_item_bounds_mut(item: &mut LayoutItem) -> &mut RectPt {
    match item {
        LayoutItem::LiveGraph { bounds_pt, .. }
        | LayoutItem::LiveTable { bounds_pt, .. }
        | LayoutItem::TextCallout { bounds_pt, .. }
        | LayoutItem::EmbeddedImage { bounds_pt, .. } => bounds_pt,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DistributeAxis {
    Horizontal,
    Vertical,
}

impl DistributeAxis {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Horizontal => "horizontal",
            Self::Vertical => "vertical",
        }
    }

    const fn across(self) -> Self {
        match self {
            Self::Horizontal => Self::Vertical,
            Self::Vertical => Self::Horizontal,
        }
    }

    const fn start(self, b: RectPt) -> f64 {
        match self {
            Self::Horizontal => b.x,
            Self::Vertical => b.y,
        }
    }

    const fn extent(self, b: RectPt) -> f64 {
        match self {
            Self::Horizontal => b.width,
            Self::Vertical => b.height,
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum DistributeMode {
    EvenSpan,
    FixedGap(f64),
}

impl DistributeMode {
    const fn as_str(self) -> &'static str {
        match self {
            Self::EvenSpan => "even_span",
            Self::FixedGap(_) => "fixed_gap",
        }
    }
}

fn parse_distribute_axis(raw: &str) -> Result<DistributeAxis, EngineError> {
    match norm_alnum_lower(raw).as_str() {
        "horizontal" | "h" | "x" => Ok(DistributeAxis::Horizontal),
        "vertical" | "v" | "y" => Ok(DistributeAxis::Vertical),
        other => Err(bad_input_ptr("/axis", format!("invalid `distribute` axis `{other}`")).with_remediation("Use `horizontal` or `vertical`.")),
    }
}

fn validate_distribute_gap_pt(gap_pt: f64) -> Result<(), EngineError> {
    if !gap_pt.is_finite() || !(0.0..=10_000.0).contains(&gap_pt) {
        return Err(bad_input_ptr("/gap_pt", "`gap_pt` must be finite and in [0.0, 10000.0]"));
    }
    Ok(())
}

fn parse_distribute_mode(mode: Option<&str>, gap_pt: Option<f64>) -> Result<DistributeMode, EngineError> {
    match mode.map(norm_alnum_lower).as_deref() {
        None => {
            if let Some(gap) = gap_pt {
                validate_distribute_gap_pt(gap)?;
                Ok(DistributeMode::FixedGap(gap))
            } else {
                Ok(DistributeMode::EvenSpan)
            }
        }
        Some("evenspan" | "even") => Ok(DistributeMode::EvenSpan),
        Some("fixedgap" | "fixed") => {
            let gap = gap_pt.ok_or_else(|| bad_input_ptr("/gap_pt", "`fixed_gap` mode requires `gap_pt` >= 0.0"))?;
            validate_distribute_gap_pt(gap)?;
            Ok(DistributeMode::FixedGap(gap))
        }
        Some(other) => {
            Err(bad_input_ptr("/mode", format!("invalid `distribute` mode `{other}`")).with_remediation("Use `even_span` or `fixed_gap`."))
        }
    }
}

pub(crate) fn exec_layout_distribute(ctx: &mut Ctx<'_>, params: LayoutDistributeParams) -> Result<CommandOutcome, EngineError> {
    let id = parse_sheet_id(&params.sheet_id)?;
    let axis = parse_distribute_axis(&params.axis)?;
    let mode = parse_distribute_mode(params.mode.as_deref(), params.gap_pt)?;

    let doc = &ctx.session.doc;
    let mut candidate_spec = require_layout_sheet(doc, &id)?.spec.clone();

    let mut target_indices: Vec<usize> = Vec::new();
    if let Some(ref indices) = params.panel_indices {
        for &idx in indices {
            if idx >= candidate_spec.items.len() {
                return Err(bad_input_ptr("/panel_indices", format!("`panel_index` {idx} out of bounds")));
            }
            if !target_indices.contains(&idx) {
                target_indices.push(idx);
            }
        }
    } else {
        target_indices.extend(0..candidate_spec.items.len());
    }

    let bounds_of = |idx: usize| candidate_spec.items.get(idx).map_or(RectPt::new(0.0, 0.0, 0.0, 0.0), layout_item_bounds_ref);
    // Without an explicit selection, a grid is distributed row by row (or column by column).
    let mut bands = if params.panel_indices.is_some() { vec![target_indices.clone()] } else { distribute_bands(&target_indices, axis, bounds_of) };
    for band in &mut bands {
        band.sort_by(|&a, &b| axis.start(bounds_of(a)).total_cmp(&axis.start(bounds_of(b))).then_with(|| a.cmp(&b)));
    }

    let count = target_indices.len();
    let min_panels = match mode {
        DistributeMode::EvenSpan => 3,
        DistributeMode::FixedGap(_) => 2,
    };
    let mut plans: Vec<(Vec<usize>, f64)> = Vec::new();
    for band in bands.iter().filter(|b| b.len() >= min_panels) {
        let gap = match mode {
            DistributeMode::FixedGap(gap) => gap,
            DistributeMode::EvenSpan => even_span_gap(band, axis, bounds_of),
        };
        if gap < -1e-6 {
            return Err(bad_input_ptr(
                "/axis",
                format!(
                    "the panels are {:.1} pt too wide in total to be spread along the {} axis without overlapping",
                    -gap * (band.len() - 1) as f64,
                    axis.as_str()
                ),
            )
            .with_remediation("Make the panels smaller, move the outer ones apart, or set a `fixed_gap`."));
        }
        plans.push((band.clone(), gap));
    }
    let Some(gap_pt) = plans.first().map(|(_, gap)| *gap) else {
        let gap_pt = match target_indices.as_slice() {
            [a, b] => {
                let (first, second) = if axis.start(bounds_of(*a)) <= axis.start(bounds_of(*b)) { (*a, *b) } else { (*b, *a) };
                axis.start(bounds_of(second)) - axis.start(bounds_of(first)) - axis.extent(bounds_of(first))
            }
            _ => 0.0,
        };
        return Ok(CommandOutcome::read_only(
            "layout.distribute",
            format!("no gaps changed on layout `{id}`: `{}` needs at least {min_panels} panels side by side", mode.as_str()),
            json!({
                "sheet_id": id.as_str(),
                "axis": axis.as_str(),
                "mode": mode.as_str(),
                "moved_panels": 0,
                "panel_count": count,
                "gap_pt": gap_pt,
                "panels": [],
            }),
        ));
    };

    let mut moved_panels: usize = 0;
    let mut panel_summaries = Vec::with_capacity(count);
    for (band, gap) in &plans {
        let mut cursor: Option<f64> = None;
        for (order_pos, &idx) in band.iter().enumerate() {
            let Some(item) = candidate_spec.items.get_mut(idx) else {
                continue;
            };
            let bounds = layout_item_bounds_mut(item);
            let is_anchored_last_even = matches!(mode, DistributeMode::EvenSpan) && order_pos + 1 == band.len();
            if let Some(start) = cursor
                && !is_anchored_last_even
                && (start - axis.start(*bounds)).abs() > 1e-6
            {
                match axis {
                    DistributeAxis::Horizontal => bounds.x = start,
                    DistributeAxis::Vertical => bounds.y = start,
                }
                moved_panels = moved_panels.saturating_add(1);
            }
            cursor = Some(axis.start(*bounds) + axis.extent(*bounds) + gap);
            let b_after = *bounds;
            panel_summaries.push(json!({
                "panel_index": idx,
                "panel_id": item.id(),
                "x": b_after.x,
                "y": b_after.y,
                "width": b_after.width,
                "height": b_after.height,
            }));
        }
    }

    let payload = json!({
        "sheet_id": id.as_str(),
        "axis": axis.as_str(),
        "mode": mode.as_str(),
        "moved_panels": moved_panels,
        "panel_count": count,
        "gap_pt": gap_pt,
        "panels": panel_summaries,
    });
    if moved_panels == 0 {
        return Ok(CommandOutcome::read_only(
            "layout.distribute",
            format!("panels on layout `{id}` are already distributed ({gap_pt:.2} pt gap)"),
            payload,
        ));
    }

    validate_layout_spec_in_doc(doc, &id, &candidate_spec)?;
    let oob_warnings = collect_layout_out_of_bounds_warnings(&candidate_spec);
    require_layout_sheet_mut(&mut ctx.session.doc, &id)?.spec = candidate_spec;

    let distributed: usize = plans.iter().map(|(band, _)| band.len()).sum();
    Ok(CommandOutcome::mutated(
        "layout.distribute",
        format!("distributed {distributed} panel(s) along {} axis on layout `{id}` ({gap_pt:.2} pt gap)", axis.as_str()),
        payload,
    )
    .with_warnings(oob_warnings))
}

/// Gap that spreads `band` evenly between its first and last panel; negative when they do not fit.
fn even_span_gap(band: &[usize], axis: DistributeAxis, bounds_of: impl Fn(usize) -> RectPt) -> f64 {
    let (Some(&first), Some(&last)) = (band.first(), band.last()) else {
        return 0.0;
    };
    let span = axis.start(bounds_of(last)) + axis.extent(bounds_of(last)) - axis.start(bounds_of(first));
    let occupied: f64 = band.iter().map(|&idx| axis.extent(bounds_of(idx))).sum();
    (span - occupied) / band.len().saturating_sub(1).max(1) as f64
}

/// Group panels that sit side by side along `axis`: rows for a horizontal axis, columns for a vertical one.
///
/// Two panels share a band when they overlap across the axis by at least half of the smaller one.
/// When no two panels do, as in a staircase, all of them form one band.
fn distribute_bands(indices: &[usize], axis: DistributeAxis, bounds_of: impl Fn(usize) -> RectPt) -> Vec<Vec<usize>> {
    let cross = axis.across();
    let mut order = indices.to_vec();
    order.sort_by(|&a, &b| cross.start(bounds_of(a)).total_cmp(&cross.start(bounds_of(b))).then_with(|| a.cmp(&b)));
    let mut bands: Vec<(RectPt, Vec<usize>)> = Vec::new();
    for idx in order {
        let b = bounds_of(idx);
        let shares_band = |lead: &RectPt| {
            let overlap = (cross.start(*lead) + cross.extent(*lead)).min(cross.start(b) + cross.extent(b)) - cross.start(*lead).max(cross.start(b));
            overlap > 0.0 && overlap >= 0.5 * cross.extent(*lead).min(cross.extent(b))
        };
        match bands.iter_mut().find(|(lead, _)| shares_band(lead)) {
            Some((_, members)) => members.push(idx),
            None => bands.push((b, vec![idx])),
        }
    }
    if bands.iter().all(|(_, members)| members.len() < 2) {
        return vec![indices.to_vec()];
    }
    bands.into_iter().map(|(_, members)| members).collect()
}

/// Fit a natural `(nat_w, nat_h)` rectangle into `cell` preserving native size if it fits or
/// scaling proportionally to fit inside `cell`, centered within `cell`.
fn fit_natural_size_in_cell(cell: RectPt, nat_w: f64, nat_h: f64) -> RectPt {
    let nw = if nat_w.is_finite() && nat_w > 0.0 { nat_w.max(16.0) } else { cell.width.max(16.0) };
    let nh = if nat_h.is_finite() && nat_h > 0.0 { nat_h.max(16.0) } else { cell.height.max(16.0) };
    let scale = (cell.width / nw).min(cell.height / nh).min(1.0);
    let w = (nw * scale).max(16.0).min(cell.width.max(16.0));
    let h = (nh * scale).max(16.0).min(cell.height.max(16.0));
    let x = cell.x + (cell.width - w).max(0.0) * 0.5;
    let y = cell.y + (cell.height - h).max(0.0) * 0.5;
    RectPt::new(x, y, w, h)
}

/// Place a box of size `(w, h)` near the center of `page` with a small cascade offset,
/// clamped inside `[margin, page - margin]` so newly added items never land off-page.
pub(super) fn centered_cascade_rect(page: curvebook_doc::SizePt, margin: f64, w: f64, h: f64, cascade_index: usize, step_pt: f64) -> RectPt {
    let max_w = (page.width - 2.0 * margin).max(16.0);
    let max_h = (page.height - 2.0 * margin).max(16.0);
    let clamped_w = w.max(16.0).min(max_w);
    let clamped_h = h.max(16.0).min(max_h);
    let offset = ((cascade_index % 6) as f64) * step_pt;
    let base_x = (page.width - clamped_w) * 0.5 + offset;
    let base_y = (page.height - clamped_h) * 0.5 + offset;
    let min_x = margin.min((page.width - clamped_w).max(0.0));
    let max_x = (page.width - margin - clamped_w).max(min_x);
    let min_y = margin.min((page.height - clamped_h).max(0.0));
    let max_y = (page.height - margin - clamped_h).max(min_y);
    let x = base_x.max(min_x).min(max_x);
    let y = base_y.max(min_y).min(max_y);
    RectPt::new(x, y, clamped_w, clamped_h)
}

fn resolve_panel_bounds(
    spec: &LayoutSpec,
    params: &LayoutAddPanelParams,
    kind: PanelPlaceKind,
    natural_size_pt: Option<(f64, f64)>,
) -> Result<RectPt, EngineError> {
    if let Some(ref b) = params.bounds_pt {
        return parse_rect_pt(Some(b), RectPt::new(18.0, 18.0, 200.0, 160.0));
    }
    let page = spec.page_size_pt();
    let margin = params.margin_pt.unwrap_or(18.0);
    if !margin.is_finite() || margin < 0.0 {
        return Err(bad_input_ptr("/margin_pt", "`margin_pt` must be a finite non-negative number"));
    }
    if let Some(g) = params.gutter_pt
        && (!g.is_finite() || g < 0.0)
    {
        return Err(bad_input_ptr("/gutter_pt", "`gutter_pt` must be a finite non-negative number"));
    }
    let row_gutter = params.row_gutter_pt.or(params.gutter_pt).unwrap_or(spec.row_gutter_pt);
    if !row_gutter.is_finite() || row_gutter < 0.0 {
        return Err(bad_input_ptr("/row_gutter_pt", "`row_gutter_pt` must be a finite non-negative number"));
    }
    let col_gutter = params.col_gutter_pt.or(params.gutter_pt).unwrap_or(spec.col_gutter_pt);
    if !col_gutter.is_finite() || col_gutter < 0.0 {
        return Err(bad_input_ptr("/col_gutter_pt", "`col_gutter_pt` must be a finite non-negative number"));
    }

    // Freeform text callouts without explicit row/col go near page center with a sensible natural size & cascade.
    if kind == PanelPlaceKind::Text && params.row.is_none() && params.col.is_none() {
        let text_count = spec.items.iter().filter(|it| matches!(it, LayoutItem::TextCallout { .. })).count();
        return Ok(centered_cascade_rect(page, margin, 140.0, 32.0, text_count, 12.0));
    }

    let (rows_u8, cols_u8) = spec.grid_template.unwrap_or((2, 2));
    let rows = usize::from(rows_u8.max(1));
    let cols = usize::from(cols_u8.max(1));
    let usable_w = (page.width - 2.0 * margin - col_gutter * ((cols - 1) as f64)).max(40.0);
    let usable_h = (page.height - 2.0 * margin - row_gutter * ((rows - 1) as f64)).max(40.0);
    let cell_w = usable_w / (cols as f64);
    let cell_h = usable_h / (rows as f64);
    let cell_rect =
        |r: usize, c: usize| RectPt::new(margin + (c as f64) * (cell_w + col_gutter), margin + (r as f64) * (cell_h + row_gutter), cell_w, cell_h);

    let fit_in_cell = |cell: RectPt| match natural_size_pt {
        Some((nw, nh)) => fit_natural_size_in_cell(cell, nw, nh),
        None => cell,
    };

    if params.row.is_some() || params.col.is_some() {
        let panel_count = spec.items.iter().filter(|it| matches!(it, LayoutItem::LiveGraph { .. } | LayoutItem::LiveTable { .. })).count();
        let col = params.col.unwrap_or(panel_count % cols);
        let row = params.row.unwrap_or(panel_count / cols);
        return Ok(fit_in_cell(cell_rect(row, col)));
    }

    // Find first unoccupied grid slot inside `rows x cols`.
    let slot_occupied = |cell: RectPt| {
        spec.items.iter().any(|it| {
            if !matches!(it, LayoutItem::LiveGraph { .. } | LayoutItem::LiveTable { .. }) {
                return false;
            }
            let b = layout_item_bounds_ref(it);
            let cx = b.x + b.width * 0.5;
            let cy = b.y + b.height * 0.5;
            cx >= cell.x && cx <= cell.x + cell.width && cy >= cell.y && cy <= cell.y + cell.height
        })
    };

    for r in 0..rows {
        for c in 0..cols {
            let cell = cell_rect(r, c);
            if !slot_occupied(cell) {
                return Ok(fit_in_cell(cell));
            }
        }
    }

    // Overflow beyond `rows * cols`: place near page center with a slight cascade offset instead of off-page.
    let panel_count = spec.items.iter().filter(|it| matches!(it, LayoutItem::LiveGraph { .. } | LayoutItem::LiveTable { .. })).count();
    let overflow_idx = panel_count.saturating_sub(rows * cols);
    let fitted = fit_in_cell(RectPt::new(margin, margin, cell_w, cell_h));
    Ok(centered_cascade_rect(page, margin, fitted.width, fitted.height, overflow_idx, 14.0))
}
