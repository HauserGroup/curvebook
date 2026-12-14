//! Layout panel placement, origin alignment, scaling equalization, reordering, and removal handlers.

use curvebook_doc::{DocError, ErrorCode, LayoutItem, LayoutSpec, MAX_LAYOUT_ITEMS, RectPt};
use serde_json::{Value, json};

use super::super::Ctx;
use super::super::graph::parse_rect_pt;
use super::super::helpers::{bad_input, bad_input_ptr, parse_sheet_id, require_graph_sheet, require_layout_sheet, require_layout_sheet_mut};
use crate::{CommandOutcome, EngineError};

/// Return all registered publication layout command specifications.
use super::{
    LayoutAddPanelParams, LayoutAlignOriginsParams, LayoutEqualizeScalingParams, LayoutRemovePanelParams, LayoutReorderPanelParams,
    unique_layout_panel_id, validate_layout_spec_in_doc,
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

    let (item, bounds_pt) = match panel_kind_norm.as_str() {
        "graph" | "live_graph" => {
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

    let mut candidate_spec = require_layout_sheet(doc, &id)?.spec.clone();
    let added_panel_id = item.id().to_owned();
    candidate_spec.add_item(item).map_err(DocError::from)?;
    if params.keep_own_axis_labels == Some(true) && !candidate_spec.keep_own_axis_label_panel_ids.contains(&added_panel_id) {
        candidate_spec.keep_own_axis_label_panel_ids.push(added_panel_id);
    }
    validate_layout_spec_in_doc(doc, &id, &candidate_spec)?;
    let oob_warnings = collect_layout_out_of_bounds_warnings(&candidate_spec);
    let layout_mut = require_layout_sheet_mut(doc, &id)?;
    layout_mut.spec = candidate_spec;
    let panel_count = layout_mut.spec.items.len();

    Ok(CommandOutcome::mutated(
        "layout.addPanel",
        format!("added panel to layout `{id}`"),
        json!({ "sheet_id": id.as_str(), "panel_index": panel_count - 1, "panel_count": panel_count, "bounds_pt": bounds_pt }),
    )
    .with_warnings(oob_warnings))
}

pub(crate) fn exec_layout_align_origins(ctx: &mut Ctx<'_>, params: LayoutAlignOriginsParams) -> Result<CommandOutcome, EngineError> {
    let id = parse_sheet_id(&params.sheet_id)?;
    let align = params.align.unwrap_or(true);
    let normalize_bounds = params.normalize_bounds.unwrap_or(true);

    let layout = require_layout_sheet_mut(&mut ctx.session.doc, &id)?;
    layout.spec.align_plot_origins = align;
    if align && normalize_bounds {
        align_live_graph_bounds(&mut layout.spec.items);
    }

    let aligned_rects: Vec<Value> = layout
        .spec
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

    Ok(CommandOutcome::mutated(
        "layout.alignOrigins",
        format!("aligned plot origins on layout `{id}`"),
        json!({
            "sheet_id": id.as_str(),
            "align_plot_origins": align,
            "aligned_panels": aligned_rects.len(),
            "panels": aligned_rects,
        }),
    ))
}

#[derive(Debug, Clone, Copy)]
enum EqualizeScaleMode {
    MatchSmallest,
    MatchLargest,
    ExplicitPercent(f64),
}

fn parse_equalize_scale_mode(mode: Option<&str>, percent: Option<f64>) -> Result<EqualizeScaleMode, EngineError> {
    let norm = mode.map(|m| m.trim().chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect::<String>());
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
        let b = match item {
            LayoutItem::LiveGraph { bounds_pt, .. }
            | LayoutItem::LiveTable { bounds_pt, .. }
            | LayoutItem::TextCallout { bounds_pt, .. }
            | LayoutItem::EmbeddedImage { bounds_pt, .. } => *bounds_pt,
        };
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

fn layout_item_id(item: &LayoutItem) -> &str {
    item.id()
}

pub(crate) fn exec_layout_equalize_scaling(ctx: &mut Ctx<'_>, params: LayoutEqualizeScalingParams) -> Result<CommandOutcome, EngineError> {
    let id = parse_sheet_id(&params.sheet_id)?;
    let mode = parse_equalize_scale_mode(params.mode.as_deref(), params.percent)?;
    let doc = &ctx.session.doc;
    let mut candidate_spec = require_layout_sheet(doc, &id)?.spec.clone();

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
            let Some(idx) = candidate_spec.items.iter().position(|it| layout_item_id(it) == pid) else {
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

    struct PanelMetric {
        idx: usize,
        sub_w: f64,
        sub_h: f64,
        plot_w: f64,
        plot_h: f64,
        cur_plot_w: f64,
    }
    let mut metrics: Vec<PanelMetric> = Vec::with_capacity(target_indices.len());
    for &idx in &target_indices {
        let Some(LayoutItem::LiveGraph { graph_sheet_id, bounds_pt, scale_percent, .. }) = candidate_spec.items.get(idx) else {
            continue;
        };
        let gs = require_graph_sheet(doc, graph_sheet_id)?;
        let sub = curvebook_chart::compile_graph(gs, doc)
            .map_err(|err| EngineError::with_code(ErrorCode::InternalError, format!("failed compiling panel graph `{graph_sheet_id}`: {err}")))?;
        let sub_w = sub.width_pt.max(1.0);
        let sub_h = sub.height_pt.max(1.0);
        let plot_w = sub.plot_rect_pt.width.max(1.0);
        let plot_h = sub.plot_rect_pt.height.max(1.0);
        let fit = (bounds_pt.width / sub_w).min(bounds_pt.height / sub_h);
        let pct_frac = if scale_percent.is_finite() && *scale_percent > 0.0 { *scale_percent / 100.0 } else { 1.0 };
        let cur_scale = (fit * pct_frac).max(0.05);
        metrics.push(PanelMetric { idx, sub_w, sub_h, plot_w, plot_h, cur_plot_w: plot_w * cur_scale });
    }

    let target_plot_w = match mode {
        EqualizeScaleMode::MatchSmallest => metrics.iter().map(|m| m.cur_plot_w).fold(f64::INFINITY, f64::min),
        EqualizeScaleMode::MatchLargest => metrics.iter().map(|m| m.cur_plot_w).fold(0.0_f64, f64::max),
        EqualizeScaleMode::ExplicitPercent(p) => metrics.first().map_or(1.0, |m| m.plot_w) * (p / 100.0).max(0.05),
    };

    let mut summary_panels = Vec::with_capacity(metrics.len());
    for m in metrics {
        let desired_scale = match mode {
            EqualizeScaleMode::MatchSmallest | EqualizeScaleMode::MatchLargest => (target_plot_w / m.plot_w).max(0.05),
            EqualizeScaleMode::ExplicitPercent(p) => (p / 100.0).max(0.05),
        };
        if let Some(LayoutItem::LiveGraph { id: panel_id, graph_sheet_id, bounds_pt, scale_percent, .. }) = candidate_spec.items.get_mut(m.idx) {
            let needed_w = m.sub_w * desired_scale;
            let needed_h = m.sub_h * desired_scale;
            if bounds_pt.width + 1e-6 < needed_w {
                bounds_pt.width = needed_w;
            }
            if bounds_pt.height + 1e-6 < needed_h {
                bounds_pt.height = needed_h;
            }
            let new_fit = (bounds_pt.width / m.sub_w).min(bounds_pt.height / m.sub_h);
            let next_pct = ((desired_scale / new_fit.max(1e-6)) * 100.0).max(0.01);
            *scale_percent = next_pct;
            summary_panels.push(json!({
                "panel_index": m.idx,
                "panel_id": panel_id,
                "graph_sheet_id": graph_sheet_id.as_str(),
                "scale_percent": next_pct,
                "effective_scale": desired_scale,
                "rendered_plot_width_pt": m.plot_w * desired_scale,
                "rendered_plot_height_pt": m.plot_h * desired_scale,
            }));
        }
    }

    validate_layout_spec_in_doc(doc, &id, &candidate_spec)?;
    let oob_warnings = collect_layout_out_of_bounds_warnings(&candidate_spec);
    require_layout_sheet_mut(&mut ctx.session.doc, &id)?.spec = candidate_spec;

    Ok(CommandOutcome::mutated(
        "layout.equalizeScaling",
        format!("equalized scaling across {} panel(s) on layout `{id}`", summary_panels.len()),
        json!({
            "sheet_id": id.as_str(),
            "target_plot_width_pt": target_plot_w,
            "panels": summary_panels,
        }),
    )
    .with_warnings(oob_warnings))
}

pub(crate) fn exec_layout_reorder_panel(ctx: &mut Ctx<'_>, params: LayoutReorderPanelParams) -> Result<CommandOutcome, EngineError> {
    let id = parse_sheet_id(&params.sheet_id)?;
    let doc = &ctx.session.doc;
    let mut candidate_spec = require_layout_sheet(doc, &id)?.spec.clone();
    let len = candidate_spec.items.len();
    if len == 0 {
        return Err(EngineError::with_code(ErrorCode::Conflict, format!("layout `{id}` has no panels to reorder")));
    }

    let idx_from_opt = if let Some(idx) = params.panel_index {
        if idx >= len {
            return Err(bad_input_ptr("/panel_index", format!("`panel_index` {idx} out of bounds ({len} panels)")));
        }
        Some(idx)
    } else {
        None
    };
    let idx_from_id = if let Some(ref pid) = params.panel_id {
        let pos = candidate_spec.items.iter().position(|it| layout_item_id(it) == pid).ok_or_else(|| {
            EngineError::with_code(ErrorCode::NotFound, format!("panel `{pid}` not found on layout `{id}`"))
                .with_details(json!({ "pointer": "/panel_id" }))
        })?;
        Some(pos)
    } else {
        None
    };

    let old_idx = match (idx_from_opt, idx_from_id) {
        (Some(a), Some(b)) if a != b => {
            return Err(bad_input("`panel_index` and `panel_id` refer to different panels"));
        }
        (Some(a), _) | (None, Some(a)) => a,
        (None, None) => {
            return Err(bad_input("provide either `panel_index` or `panel_id`"));
        }
    };

    let norm_action: String = params.action.trim().chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect();
    let (canonical_action, new_idx) = match norm_action.as_str() {
        "bringtofront" | "front" | "top" => ("bring_to_front", len - 1),
        "bringforward" | "forward" | "up" => ("bring_forward", (old_idx + 1).min(len - 1)),
        "sendbackward" | "backward" | "down" => ("send_backward", old_idx.saturating_sub(1)),
        "sendtoback" | "back" | "bottom" => ("send_to_back", 0),
        _ => {
            return Err(bad_input_ptr(
                "/action",
                format!("unknown reorder action `{}`; expected `bring_to_front`, `bring_forward`, `send_backward`, or `send_to_back`", params.action),
            ));
        }
    };

    let moved_item = candidate_spec.items.get(old_idx).ok_or_else(|| bad_input(format!("panel index {old_idx} out of bounds")))?;
    let moved_id = layout_item_id(moved_item).to_owned();
    let mutated = old_idx != new_idx;
    if mutated {
        let item = candidate_spec.items.remove(old_idx);
        candidate_spec.items.insert(new_idx, item);
        validate_layout_spec_in_doc(doc, &id, &candidate_spec)?;
        require_layout_sheet_mut(&mut ctx.session.doc, &id)?.spec = candidate_spec;
    }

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
    let doc = &ctx.session.doc;
    let mut candidate_spec = require_layout_sheet(doc, &id)?.spec.clone();
    let len = candidate_spec.items.len();
    if len == 0 {
        return Err(EngineError::with_code(ErrorCode::Conflict, format!("layout `{id}` has no panels to remove")));
    }

    let idx_from_opt = if let Some(idx) = params.panel_index {
        if idx >= len {
            return Err(bad_input_ptr("/panel_index", format!("`panel_index` {idx} out of bounds ({len} panels)")));
        }
        Some(idx)
    } else {
        None
    };
    let idx_from_id = if let Some(ref pid) = params.panel_id {
        let pos = candidate_spec.items.iter().position(|it| layout_item_id(it) == pid).ok_or_else(|| {
            EngineError::with_code(ErrorCode::NotFound, format!("panel `{pid}` not found on layout `{id}`"))
                .with_details(json!({ "pointer": "/panel_id" }))
        })?;
        Some(pos)
    } else {
        None
    };

    let target_idx = match (idx_from_opt, idx_from_id) {
        (Some(a), Some(b)) if a != b => {
            return Err(bad_input("`panel_index` and `panel_id` refer to different panels"));
        }
        (Some(a), _) | (None, Some(a)) => a,
        (None, None) => {
            return Err(bad_input("provide either `panel_index` or `panel_id`"));
        }
    };

    let removed_item = candidate_spec.items.remove(target_idx);
    let removed_id = layout_item_id(&removed_item).to_owned();
    let remaining = candidate_spec.items.len();
    validate_layout_spec_in_doc(doc, &id, &candidate_spec)?;
    require_layout_sheet_mut(&mut ctx.session.doc, &id)?.spec = candidate_spec;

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
    let gutter = params.gutter_pt.unwrap_or(12.0);

    // Freeform text callouts without explicit row/col go near page center with a sensible natural size & cascade.
    if kind == PanelPlaceKind::Text && params.row.is_none() && params.col.is_none() {
        let text_count = spec.items.iter().filter(|it| matches!(it, LayoutItem::TextCallout { .. })).count();
        return Ok(centered_cascade_rect(page, margin, 140.0, 32.0, text_count, 12.0));
    }

    let (rows_u8, cols_u8) = spec.grid_template.unwrap_or((2, 2));
    let rows = usize::from(rows_u8.max(1));
    let cols = usize::from(cols_u8.max(1));
    let usable_w = (page.width - 2.0 * margin - gutter * ((cols - 1) as f64)).max(40.0);
    let usable_h = (page.height - 2.0 * margin - gutter * ((rows - 1) as f64)).max(40.0);
    let cell_w = usable_w / (cols as f64);
    let cell_h = usable_h / (rows as f64);
    let cell_rect =
        |r: usize, c: usize| RectPt::new(margin + (c as f64) * (cell_w + gutter), margin + (r as f64) * (cell_h + gutter), cell_w, cell_h);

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
