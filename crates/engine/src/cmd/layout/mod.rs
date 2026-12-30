//! Multi-panel publication layout creation, panel composition, alignment, and canvas preset commands.

use curvebook_chart::preflight_check_scene;
use curvebook_doc::{
    CanvasResizeMode, DocError, ErrorCode, FigureCanvasPreset, JournalWidthPreset, LayoutItem, LayoutSheet, LayoutSpec, MAX_LAYOUT_ITEMS,
    PageOrientation, PanelBadgeStyle, PhysicalUnit,
};
use serde_json::{Value, json};

use super::analysis::{json_object_has_all_keys, merge_json_struct, parse_u64_json_value, strip_null_default_keys};
use super::export::compile_scene_for_sheet;
use super::graph::{
    parse_canvas_resize_mode, parse_figure_canvas_preset, parse_rgba8, safe_scale_ratio, scale_finite, scale_locked_rect_pt, scale_rect_pt,
};
use super::helpers::{bad_input, bad_input_ptr, next_unique_sheet_id, parse_sheet_id, require_layout_sheet, require_layout_sheet_mut};
use super::params::deserialize_strict;
use super::{CommandSpec, Ctx};
use crate::{CommandOutcome, EngineError};

/// Return all registered publication layout command specifications.
#[must_use]
pub fn specs() -> &'static [CommandSpec] {
    crate::cmd::command::LAYOUT_SPECS
}

// ---------------------------------------------------------------------------
// Schemas & Typed Parameter Structs
// ---------------------------------------------------------------------------

mod images;
mod panels;
mod params;
#[cfg(test)]
mod tests;

pub(crate) use images::{LayoutImageInsertArgs, exec_layout_insert_image, exec_layout_update_image, insert_image_on_layout, unique_layout_panel_id};
pub use images::{LayoutInsertImageParams, LayoutUpdateImageParams};
use panels::collect_layout_out_of_bounds_warnings;
pub(crate) use panels::{
    exec_layout_add_panel, exec_layout_align_origins, exec_layout_distribute, exec_layout_equalize_scaling, exec_layout_remove_panel,
    exec_layout_reorder_panel,
};
pub use params::{
    LayoutAddPanelParams, LayoutAlignOriginsParams, LayoutApplyCanvasPresetParams, LayoutCreateParams, LayoutDistributeParams,
    LayoutEqualizeScalingParams, LayoutRemovePanelParams, LayoutReorderPanelParams, LayoutSetSpecParams, LayoutSpecFieldsParams,
};

pub(crate) fn exec_layout_create(ctx: &mut Ctx<'_>, params: LayoutCreateParams) -> Result<CommandOutcome, EngineError> {
    let doc = &mut ctx.session.doc;

    let id = match params.sheet_id.as_deref() {
        Some(raw_id) => parse_sheet_id(raw_id)?,
        None => next_unique_sheet_id(doc, "layout")?,
    };
    let title = params.title.unwrap_or_else(|| String::from("Layout 1"));
    let mut spec = if let Some(ref preset_val) = params.fields.preset {
        LayoutSpec::from_preset(parse_journal_preset(preset_val)?)
    } else {
        LayoutSpec::default()
    };
    apply_layout_spec_fields(&mut spec, &params.fields)?;

    let layout = LayoutSheet::new(id.clone(), title.clone(), spec)?;
    validate_layout_spec_in_doc(doc, &id, &layout.spec)?;
    let page_pt = layout.spec.page_size_pt();
    doc.add_layout_sheet(layout)?;

    Ok(CommandOutcome::mutated(
        "layout.create",
        format!("created layout `{id}`"),
        json!({ "sheet_id": id.as_str(), "title": title, "width_pt": page_pt.width, "height_pt": page_pt.height }),
    ))
}

pub(super) fn validate_layout_spec_in_doc(
    doc: &curvebook_doc::ProjectDocument,
    layout_id: &curvebook_doc::SheetId,
    spec: &LayoutSpec,
) -> Result<(), EngineError> {
    spec.validate_item_count().map_err(DocError::from)?;
    spec.validate()?;
    if spec.width < 0.01 || spec.height < 0.01 {
        return Err(bad_input("layout `width` and `height` must be finite and >= 0.01"));
    }
    let mut seen_item_ids = std::collections::HashSet::with_capacity(spec.items.len());
    for (idx, item) in spec.items.iter().enumerate() {
        let item_id = item.id();
        if !seen_item_ids.insert(item_id) {
            return Err(bad_input(format!("duplicate layout item id `{item_id}` at item[{idx}]"))
                .with_remediation("Assign a unique `panel_id` to each layout item."));
        }
        match item {
            LayoutItem::LiveGraph { graph_sheet_id, scale_percent, .. } => {
                if *scale_percent < 0.01 {
                    return Err(bad_input(format!("layout item[{idx}] `scale_percent` must be >= 0.01 (got {scale_percent})")));
                }
                if graph_sheet_id == layout_id {
                    return Err(EngineError::with_code(
                        ErrorCode::CycleDetected,
                        format!("self-referential layout item[{idx}] graph `{graph_sheet_id}` on `{layout_id}`"),
                    ));
                }
                let _ = crate::cmd::helpers::require_graph_sheet(doc, graph_sheet_id)?;
            }
            LayoutItem::LiveTable { source_sheet_id, .. } => {
                if source_sheet_id == layout_id {
                    return Err(EngineError::with_code(
                        ErrorCode::CycleDetected,
                        format!("self-referential layout item[{idx}] source `{source_sheet_id}` on `{layout_id}`"),
                    ));
                }
                match doc.sheet_section(source_sheet_id) {
                    Some(curvebook_doc::SheetSection::Data | curvebook_doc::SheetSection::Info | curvebook_doc::SheetSection::Analyses) => {}
                    Some(_) => {
                        return Err(bad_input(format!("layout item[{idx}] source `{source_sheet_id}` must reference a data, info, or result sheet")));
                    }
                    None => return Err(DocError::SheetNotFound { sheet_id: source_sheet_id.clone() }.into()),
                }
            }
            LayoutItem::TextCallout { font_size_pt, .. } => {
                if *font_size_pt < 0.5 {
                    return Err(bad_input(format!("layout item[{idx}] `font_size_pt` must be >= 0.5 (got {font_size_pt})")));
                }
            }
            LayoutItem::EmbeddedImage { asset_id, .. } => {
                if doc.image_asset(asset_id).is_none() {
                    return Err(EngineError::with_code(
                        ErrorCode::NotFound,
                        format!("layout item[{idx}] image asset `{asset_id}` not found in project"),
                    ));
                }
            }
        }
    }
    crate::dag::validate_inline_hook_refs(doc, layout_id, &spec.inline_hooks())?;
    crate::dag::validate_layout_spec_acyclic(doc, layout_id, spec)
}

pub(super) fn mutate_layout_sheet<T>(
    doc: &mut curvebook_doc::ProjectDocument,
    id: &curvebook_doc::SheetId,
    mutate: impl FnOnce(&curvebook_doc::ProjectDocument, &mut LayoutSpec) -> Result<T, EngineError>,
) -> Result<T, EngineError> {
    let mut candidate_spec = require_layout_sheet(doc, id)?.spec.clone();
    let out = mutate(doc, &mut candidate_spec)?;
    validate_layout_spec_in_doc(doc, id, &candidate_spec)?;
    require_layout_sheet_mut(doc, id)?.spec = candidate_spec;
    Ok(out)
}

pub(super) fn resolve_layout_panel_index(
    items: &[LayoutItem],
    layout_id: &curvebook_doc::SheetId,
    index_opt: Option<usize>,
    panel_id_opt: Option<&str>,
    index_field: &str,
) -> Result<usize, EngineError> {
    let len = items.len();
    let idx_from_num = match index_opt {
        Some(idx) if idx >= len => {
            return Err(bad_input_ptr(&format!("/{index_field}"), format!("`{index_field}` {idx} out of bounds ({len} panels)")));
        }
        opt => opt,
    };
    let idx_from_id = match panel_id_opt {
        Some(pid) => {
            let pos = items.iter().position(|it| it.id() == pid).ok_or_else(|| {
                EngineError::with_code(ErrorCode::NotFound, format!("panel `{pid}` not found on layout `{layout_id}`"))
                    .with_details(json!({ "pointer": "/panel_id" }))
            })?;
            Some(pos)
        }
        None => None,
    };
    match (idx_from_num, idx_from_id) {
        (Some(a), Some(b)) if a != b => Err(bad_input(format!("`{index_field}` and `panel_id` refer to different panels"))),
        (Some(a), _) | (None, Some(a)) => Ok(a),
        (None, None) => Err(bad_input(format!("provide either `{index_field}` or `panel_id`"))),
    }
}

pub(crate) fn exec_layout_set_spec(ctx: &mut Ctx<'_>, params: LayoutSetSpecParams) -> Result<CommandOutcome, EngineError> {
    let id = parse_sheet_id(&params.sheet_id)?;
    let doc = &mut ctx.session.doc;
    if let Some(ref title) = params.title {
        curvebook_doc::validate_title(title)?;
    }

    let (page_pt, items_len, oob_warnings) = mutate_layout_sheet(doc, &id, |_doc, spec| {
        if let Some(ref spec_val) = params.spec {
            if params.fields.has_any() {
                return Err(bad_input_ptr("/spec", "cannot combine `spec` with shorthand layout spec fields in `layout.setSpec`")
                    .with_remediation("Supply either `spec` or top-level shorthand fields (`preset`, `width`, `height`, `unit`, `orientation`, `grid_template`, `align_plot_origins`, `panel_badges`, `background_fill`), not both."));
            }
            if let Some(items_arr) = spec_val.get("items").and_then(Value::as_array)
                && items_arr.len() > MAX_LAYOUT_ITEMS
            {
                return Err(DocError::TooManyLayoutItems { count: items_arr.len(), max: MAX_LAYOUT_ITEMS }.into());
            }
            const FULL_LAYOUT_SPEC_KEYS: &[&str] =
                &["width", "height", "unit", "orientation", "grid_template", "align_plot_origins", "panel_badges", "background_fill", "items"];
            const FULL_PROTRUSION_GRID_KEYS: &[&str] =
                &["enabled", "col_gap_pt", "row_gap_pt", "page_margins_pt", "default_tell_width", "default_tell_height", "tight_fit"];
            const FULL_SHARED_LEGEND_KEYS: &[&str] = &["enabled", "merge", "unique", "position", "bordered", "tell_size"];
            const LAYOUT_NULL_RESET_KEYS: &[&str] = &[
                "row_gutter_pt",
                "col_gutter_pt",
                "style_profile",
                "share_linked_grid_labels",
                "row_labels",
                "col_labels",
                "keep_own_axis_label_panel_ids",
                "protrusion_grid",
                "shared_legend",
            ];

            let old_unit = spec.unit;
            let patch_obj = spec_val.as_object();
            let has_width = patch_obj.is_some_and(|o| o.contains_key("width"));
            let has_height = patch_obj.is_some_and(|o| o.contains_key("height"));
            let has_orientation = patch_obj.is_some_and(|o| o.contains_key("orientation"));
            let has_unit = patch_obj.is_some_and(|o| o.contains_key("unit"));

            let merged = if json_object_has_all_keys(spec_val, FULL_LAYOUT_SPEC_KEYS) {
                spec_val.clone()
            } else {
                let mut m = merge_json_struct(spec, spec_val)?;
                if let Some(m_obj) = m.as_object_mut() {
                    if let Some(pg_patch) = spec_val.get("protrusion_grid") {
                        if json_object_has_all_keys(pg_patch, FULL_PROTRUSION_GRID_KEYS) {
                            m_obj.insert(String::from("protrusion_grid"), pg_patch.clone());
                        } else if let Some(merged_pg) = m_obj.get_mut("protrusion_grid") {
                            strip_null_default_keys(merged_pg, &["placements"]);
                        }
                    }
                    if let Some(sl_patch) = spec_val.get("shared_legend")
                        && json_object_has_all_keys(sl_patch, FULL_SHARED_LEGEND_KEYS)
                    {
                        m_obj.insert(String::from("shared_legend"), sl_patch.clone());
                    }
                }
                strip_null_default_keys(&mut m, LAYOUT_NULL_RESET_KEYS);
                m
            };
            *spec = deserialize_strict::<LayoutSpec>(&merged, "/spec").map_err(|mut err| {
                let mut mapped = bad_input(format!("invalid layout `spec`: {err}"))
                    .with_remediation("Supply fields matching LayoutSpec or use shorthand fields without `spec`.");
                mapped.details = err.details.take().or_else(|| Some(json!({ "pointer": "/spec" })));
                mapped
            })?;
            // CB-1726: when only `unit` changes in a partial `spec` overlay, convert stored dimensions so physical size stays constant.
            if has_unit && !has_width && !has_height && spec.unit != old_unit {
                spec.width = spec.unit.from_points(old_unit.to_points(spec.width));
                spec.height = spec.unit.from_points(old_unit.to_points(spec.height));
            }
            // CB-1725: mirror top-level orientation/dimension rules for partial `spec` overlays.
            if has_orientation && !has_width && !has_height {
                let should_swap = match spec.orientation {
                    PageOrientation::Portrait => spec.width > spec.height,
                    PageOrientation::Landscape => spec.height > spec.width,
                };
                if should_swap {
                    std::mem::swap(&mut spec.width, &mut spec.height);
                }
            } else if (has_width || has_height) && !has_orientation {
                spec.orientation = if spec.width >= spec.height { PageOrientation::Landscape } else { PageOrientation::Portrait };
            }
            let has_items = patch_obj.is_some_and(|o| o.contains_key("items"));
            if has_items {
                // CB-1730: prune dangling per-panel settings whenever `items` are replaced.
                let valid_ids: std::collections::HashSet<&str> = spec.items.iter().map(LayoutItem::id).collect();
                spec.keep_own_axis_label_panel_ids.retain(|pid| valid_ids.contains(pid.as_str()));
                spec.protrusion_grid.placements.retain(|p| valid_ids.contains(p.item_id.as_str()));
            }
        } else {
            apply_layout_spec_fields(spec, &params.fields)?;
        }
        Ok((spec.page_size_pt(), spec.items.len(), collect_layout_out_of_bounds_warnings(spec)))
    })?;
    if let Some(title) = params.title {
        require_layout_sheet_mut(doc, &id)?.title = title;
    }

    Ok(CommandOutcome::mutated(
        "layout.setSpec",
        format!("updated layout spec on `{id}`"),
        json!({ "sheet_id": id.as_str(), "items_count": items_len, "width_pt": page_pt.width, "height_pt": page_pt.height }),
    )
    .with_warnings(oob_warnings))
}

pub(crate) fn exec_layout_apply_canvas_preset(ctx: &mut Ctx<'_>, params: LayoutApplyCanvasPresetParams) -> Result<CommandOutcome, EngineError> {
    let id = parse_sheet_id(&params.sheet_id)?;
    let preset = parse_figure_canvas_preset(&params.preset)?;
    let mode = parse_canvas_resize_mode(params.resize_mode.as_deref())?;

    let doc = &mut ctx.session.doc;
    mutate_layout_sheet(doc, &id, |_doc, updated_spec| resize_layout_spec(updated_spec, preset, mode))?;

    let scene = compile_scene_for_sheet(doc, &id)?;
    let issues = preflight_check_scene(&scene);
    Ok(CommandOutcome::mutated(
        "layout.applyCanvasPreset",
        format!("applied canvas preset `{preset:?}` to layout `{id}`"),
        json!({
            "sheet_id": id.as_str(),
            "preset": format!("{preset:?}"),
            "resize_mode": format!("{mode:?}"),
            "width_pt": scene.width_pt,
            "height_pt": scene.height_pt,
            "issues": issues,
        }),
    ))
}

fn resize_layout_spec(spec: &mut LayoutSpec, preset: FigureCanvasPreset, mode: CanvasResizeMode) -> Result<(), EngineError> {
    let old_pt = spec.page_size_pt();
    let (new_w, new_h, unit) = preset.dimensions();
    let new_pt = preset.dimensions_pt();
    let sx = safe_scale_ratio(old_pt.width, new_pt.width)?;
    let sy = safe_scale_ratio(old_pt.height, new_pt.height)?;
    let scale_1d = sx.min(sy);

    spec.width = new_w;
    spec.height = new_h;
    spec.unit = unit;
    spec.orientation = if new_w >= new_h { PageOrientation::Landscape } else { PageOrientation::Portrait };

    for item in &mut spec.items {
        match item {
            LayoutItem::LiveGraph { bounds_pt, .. } | LayoutItem::LiveTable { bounds_pt, .. } => {
                *bounds_pt = scale_rect_pt(*bounds_pt, sx, sy)?;
            }
            LayoutItem::TextCallout { bounds_pt, font_size_pt, .. } => {
                *bounds_pt = scale_rect_pt(*bounds_pt, sx, sy)?;
                if mode == CanvasResizeMode::ProportionalScale {
                    *font_size_pt = scale_finite(*font_size_pt, scale_1d, "layout.text_callout.font_size_pt")?.max(0.5);
                }
            }
            LayoutItem::EmbeddedImage { bounds_pt, lock_aspect_ratio, crop, border, .. } => {
                let (cx, cy) = if *lock_aspect_ratio {
                    let (scaled, u) = scale_locked_rect_pt(*bounds_pt, sx, sy)?;
                    *bounds_pt = scaled;
                    (u, u)
                } else {
                    *bounds_pt = scale_rect_pt(*bounds_pt, sx, sy)?;
                    (sx, sy)
                };
                crop.left_pt = scale_finite(crop.left_pt, cx, "layout.image.crop.left_pt")?;
                crop.right_pt = scale_finite(crop.right_pt, cx, "layout.image.crop.right_pt")?;
                crop.top_pt = scale_finite(crop.top_pt, cy, "layout.image.crop.top_pt")?;
                crop.bottom_pt = scale_finite(crop.bottom_pt, cy, "layout.image.crop.bottom_pt")?;
                if mode == CanvasResizeMode::ProportionalScale
                    && let Some(b) = border
                {
                    b.width_pt = scale_finite(b.width_pt, scale_1d, "layout.image.border.width_pt")?;
                }
            }
        }
    }
    if let Some((x, y)) = spec.shared_legend.explicit_position_pt {
        spec.shared_legend.explicit_position_pt = Some((
            scale_finite(x, sx, "layout.shared_legend.explicit_position_pt.x")?,
            scale_finite(y, sy, "layout.shared_legend.explicit_position_pt.y")?,
        ));
    }
    if mode == CanvasResizeMode::ProportionalScale {
        if let Some(gap) = spec.protrusion_grid.col_gap_pt {
            spec.protrusion_grid.col_gap_pt = Some(scale_finite(gap, sx, "layout.protrusion_grid.col_gap_pt")?);
        }
        if let Some(gap) = spec.protrusion_grid.row_gap_pt {
            spec.protrusion_grid.row_gap_pt = Some(scale_finite(gap, sy, "layout.protrusion_grid.row_gap_pt")?);
        }
        spec.protrusion_grid.page_margins_pt.left =
            scale_finite(spec.protrusion_grid.page_margins_pt.left, sx, "layout.protrusion_grid.page_margins_pt.left")?;
        spec.protrusion_grid.page_margins_pt.right =
            scale_finite(spec.protrusion_grid.page_margins_pt.right, sx, "layout.protrusion_grid.page_margins_pt.right")?;
        spec.protrusion_grid.page_margins_pt.top =
            scale_finite(spec.protrusion_grid.page_margins_pt.top, sy, "layout.protrusion_grid.page_margins_pt.top")?;
        spec.protrusion_grid.page_margins_pt.bottom =
            scale_finite(spec.protrusion_grid.page_margins_pt.bottom, sy, "layout.protrusion_grid.page_margins_pt.bottom")?;
    }
    Ok(())
}

fn apply_layout_spec_fields(spec: &mut LayoutSpec, fields: &LayoutSpecFieldsParams) -> Result<(), EngineError> {
    if let Some(ref preset_val) = fields.preset {
        let fresh = LayoutSpec::from_preset(parse_journal_preset(preset_val)?);
        spec.width = fresh.width;
        spec.height = fresh.height;
        spec.unit = fresh.unit;
        spec.orientation = fresh.orientation;
    }
    if let Some(ref unit_val) = fields.unit {
        let next_unit = parse_physical_unit(unit_val)?;
        // CB-1726: when `unit` changes without explicit `width`/`height`, convert stored dimensions to preserve physical size.
        if fields.width.is_none() && fields.height.is_none() && next_unit != spec.unit {
            let old_unit = spec.unit;
            spec.width = next_unit.from_points(old_unit.to_points(spec.width));
            spec.height = next_unit.from_points(old_unit.to_points(spec.height));
        }
        spec.unit = next_unit;
    }
    if let Some(w) = fields.width {
        spec.width = w;
    }
    if let Some(h) = fields.height {
        spec.height = h;
    }
    if let Some(ref ori) = fields.orientation {
        let parsed = parse_page_orientation(ori)?;
        spec.orientation = parsed;
        if fields.width.is_none() && fields.height.is_none() {
            let should_swap = match parsed {
                PageOrientation::Portrait => spec.width > spec.height,
                PageOrientation::Landscape => spec.height > spec.width,
            };
            if should_swap {
                std::mem::swap(&mut spec.width, &mut spec.height);
            }
        }
    } else if fields.width.is_some() || fields.height.is_some() {
        spec.orientation = if spec.width >= spec.height { PageOrientation::Landscape } else { PageOrientation::Portrait };
    }
    match &fields.grid_template {
        None => {}
        Some(None) => spec.grid_template = None,
        Some(Some(grid_val)) => spec.grid_template = Some(parse_grid_template(grid_val)?),
    }
    if let Some(rg) = fields.row_gutter_pt {
        if !rg.is_finite() || rg < 0.0 {
            return Err(bad_input_ptr("/row_gutter_pt", "`row_gutter_pt` must be a finite non-negative number"));
        }
        spec.row_gutter_pt = rg;
    }
    if let Some(cg) = fields.col_gutter_pt {
        if !cg.is_finite() || cg < 0.0 {
            return Err(bad_input_ptr("/col_gutter_pt", "`col_gutter_pt` must be a finite non-negative number"));
        }
        spec.col_gutter_pt = cg;
    }
    if let Some(align) = fields.align_plot_origins {
        spec.align_plot_origins = align;
    }
    if let Some(ref badges) = fields.panel_badges {
        spec.panel_badges = parse_panel_badge_style(badges)?;
    }
    match &fields.background_fill {
        None => {}
        Some(None) => spec.background_fill = None,
        Some(Some(bg)) => spec.background_fill = Some(parse_rgba8(bg)?),
    }
    if let Some(share) = fields.share_linked_grid_labels {
        spec.share_linked_grid_labels = share;
    }
    if let Some(ref rows) = fields.row_labels {
        spec.row_labels = rows.clone();
    }
    if let Some(ref cols) = fields.col_labels {
        spec.col_labels = cols.clone();
    }
    if let Some(ref opt_outs) = fields.keep_own_axis_label_panel_ids {
        spec.keep_own_axis_label_panel_ids = opt_outs.clone();
    }
    Ok(())
}

fn parse_grid_template(val: &Value) -> Result<(u8, u8), EngineError> {
    let [rows_v, cols_v] = val
        .as_array()
        .map(Vec::as_slice)
        .filter(|a| a.len() == 2)
        .ok_or_else(|| bad_input_ptr("/grid_template", "`grid_template` must be `[rows, cols]`"))?
    else {
        return Err(bad_input_ptr("/grid_template", "`grid_template` must be `[rows, cols]`"));
    };
    let rows = parse_u8_count(rows_v, "`grid_template[0]`", "/grid_template/0")?;
    let cols = parse_u8_count(cols_v, "`grid_template[1]`", "/grid_template/1")?;
    if rows == 0 {
        return Err(bad_input_ptr("/grid_template/0", "`grid_template[0]` must be at least 1"));
    }
    if cols == 0 {
        return Err(bad_input_ptr("/grid_template/1", "`grid_template[1]` must be at least 1"));
    }
    Ok((rows, cols))
}

fn parse_u8_count(val: &Value, label: &str, pointer: &str) -> Result<u8, EngineError> {
    parse_u64_json_value(val, label).ok().and_then(|u| u8::try_from(u).ok()).ok_or_else(|| bad_input_ptr(pointer, format!("{label} must be u8")))
}

fn parse_journal_preset(val: &Value) -> Result<JournalWidthPreset, EngineError> {
    if let Ok(p) = serde_json::from_value::<JournalWidthPreset>(val.clone()) {
        return Ok(p);
    }
    if let Some(norm) = val.as_str().map(|s| s.trim().to_ascii_lowercase()) {
        if let Some(preset) = JournalWidthPreset::from_canonical_name(&norm) {
            return Ok(preset);
        }
        match norm.as_str() {
            "single_column" | "single" => return Ok(JournalWidthPreset::SingleColumn85Mm),
            "column_1_5" | "one_and_half" => return Ok(JournalWidthPreset::OneAndHalfColumn120Mm),
            "double_column" | "double" => return Ok(JournalWidthPreset::DoubleColumn174Mm),
            "us_letter" => return Ok(JournalWidthPreset::LetterPortrait),
            "full_page" => return Ok(JournalWidthPreset::A4Portrait),
            _ => {}
        }
    }
    Err(bad_input_ptr("/preset", format!("invalid layout `preset`: {val}")))
}

fn parse_physical_unit(val: &Value) -> Result<PhysicalUnit, EngineError> {
    if let Ok(u) = serde_json::from_value::<PhysicalUnit>(val.clone()) {
        return Ok(u);
    }
    match val.as_str().map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("mm" | "millimeters") => Ok(PhysicalUnit::Millimeters),
        Some("cm" | "centimeters") => Ok(PhysicalUnit::Centimeters),
        Some("in" | "inch" | "inches") => Ok(PhysicalUnit::Inches),
        Some("pt" | "points") => Ok(PhysicalUnit::Points),
        _ => Err(bad_input_ptr("/unit", format!("invalid physical `unit`: {val}"))),
    }
}

fn parse_page_orientation(val: &Value) -> Result<PageOrientation, EngineError> {
    if let Ok(o) = serde_json::from_value::<PageOrientation>(val.clone()) {
        return Ok(o);
    }
    match val.as_str().map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("portrait") => Ok(PageOrientation::Portrait),
        Some("landscape") => Ok(PageOrientation::Landscape),
        _ => Err(bad_input_ptr("/orientation", format!("invalid `orientation`: {val}"))),
    }
}

fn parse_panel_badge_style(val: &Value) -> Result<PanelBadgeStyle, EngineError> {
    if let Ok(b) = serde_json::from_value::<PanelBadgeStyle>(val.clone()) {
        return Ok(b);
    }
    match val.as_str().map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("none") => Ok(PanelBadgeStyle::None),
        Some("uppercase" | "abc") => Ok(PanelBadgeStyle::UpperCaseLetters),
        Some("lowercase" | "abc_lower") => Ok(PanelBadgeStyle::LowerCaseLetters),
        _ => Err(bad_input_ptr("/panel_badges", format!("invalid `panel_badges`: {val}"))),
    }
}
