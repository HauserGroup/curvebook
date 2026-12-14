//! Layout embedded-image insertion and update command handlers.

use curvebook_doc::{DocError, ErrorCode, LayoutItem, MAX_LAYOUT_ITEMS};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::super::Ctx;
use super::super::analysis::de_present_opt;
use super::super::helpers::{bad_input, parse_sheet_id, require_layout_sheet, require_layout_sheet_mut};
use crate::cmd::image::{CropInsetsPatchParams, ImageBorderParams};
use crate::{CommandOutcome, EngineError};

/// Return all registered publication layout command specifications.
use super::panels::centered_cascade_rect;
use super::validate_layout_spec_in_doc;

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LayoutInsertImageParams {
    /// Target LayoutSheet ID.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Optional explicit layout panel identifier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub panel_id: Option<String>,
    /// Regular local file path to a PNG, JPEG, or TIFF image (URLs rejected).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1))]
    pub path: Option<String>,
    /// Base64-encoded PNG, JPEG, or TIFF image payload.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1))]
    pub bytes_base64: Option<String>,
    /// Existing content-addressed image `asset_id` already stored in the project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1))]
    pub asset_id: Option<String>,
    /// Optional placement `[x, y, width, height]` or `RectPt` in points.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bounds_pt: Option<Value>,
    /// Clockwise rotation in degrees around the center of `bounds_pt`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = -3600.0, max = 3600.0))]
    pub rotation_deg: Option<f64>,
    /// Preserve intrinsic image aspect ratio when resizing one dimension (default `true`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lock_aspect_ratio: Option<bool>,
    /// Optional crop insets object.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<CropInsetsPatchParams>")]
    pub crop: Option<Value>,
    /// Optional image border specification.
    #[serde(default, deserialize_with = "de_present_opt", skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<ImageBorderParams>")]
    pub border: Option<Option<Value>>,
    /// Optional panel badge text rendered in top-left corner.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub badge_override: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LayoutUpdateImageParams {
    /// Target LayoutSheet ID.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Target EmbeddedImage `panel_id` (provide `panel_id` or `item_index`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub panel_id: Option<String>,
    /// Zero-based index of the EmbeddedImage item.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_index: Option<usize>,
    /// Updated placement `[x, y, width, height]` or `RectPt` in points.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bounds_pt: Option<Value>,
    /// Updated width in points (> 0); adjusts `height_pt` when aspect ratio is locked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 0.001))]
    pub width_pt: Option<f64>,
    /// Updated height in points (> 0); adjusts `width_pt` when aspect ratio is locked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 0.001))]
    pub height_pt: Option<f64>,
    /// Updated clockwise rotation in degrees.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = -3600.0, max = 3600.0))]
    pub rotation_deg: Option<f64>,
    /// Lock or unlock intrinsic aspect ratio during single-axis resize.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lock_aspect_ratio: Option<bool>,
    /// Optional crop insets object.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<CropInsetsPatchParams>")]
    pub crop: Option<Value>,
    /// Optional image border specification.
    #[serde(default, deserialize_with = "de_present_opt", skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<ImageBorderParams>")]
    pub border: Option<Option<Value>>,
    /// Updated corner badge label; pass null to clear.
    #[serde(default, deserialize_with = "de_present_opt", skip_serializing_if = "Option::is_none")]
    pub badge_override: Option<Option<String>>,
}

pub(crate) struct LayoutImageInsertArgs<'a> {
    pub command_id: &'static str,
    pub panel_id: Option<&'a str>,
    pub path: Option<&'a str>,
    pub bytes_base64: Option<&'a str>,
    pub asset_id: Option<&'a str>,
    pub bounds_pt: Option<&'a Value>,
    pub rotation_deg: Option<f64>,
    pub lock_aspect_ratio: Option<bool>,
    pub crop: Option<&'a Value>,
    pub border: Option<&'a Option<Value>>,
    pub badge_override: Option<&'a str>,
}

pub(crate) fn unique_layout_panel_id(items: &[LayoutItem], requested: Option<&str>) -> String {
    if let Some(id) = requested.map(str::trim).filter(|s| !s.is_empty()) {
        return id.to_owned();
    }
    let mut seq = items.len().saturating_add(1);
    loop {
        let candidate = format!("panel-{seq}");
        if items.iter().all(|it| it.id() != candidate) {
            return candidate;
        }
        seq += 1;
    }
}

pub(crate) fn insert_image_on_layout(
    doc: &mut curvebook_doc::ProjectDocument,
    policy: &crate::ExternalPathPolicy,
    layout_id: &curvebook_doc::SheetId,
    args: LayoutImageInsertArgs<'_>,
) -> Result<CommandOutcome, EngineError> {
    let (page_pt, existing_image_count) = {
        let layout = require_layout_sheet(doc, layout_id)?;
        if layout.spec.items.len() >= MAX_LAYOUT_ITEMS {
            return Err(DocError::TooManyLayoutItems { count: layout.spec.items.len() + 1, max: MAX_LAYOUT_ITEMS }.into());
        }
        let img_count = layout.spec.items.iter().filter(|it| matches!(it, LayoutItem::EmbeddedImage { .. })).count();
        (layout.spec.page_size_pt(), img_count)
    };
    let resolved = crate::cmd::image::resolve_image_source(doc, policy, args.path, args.bytes_base64, args.asset_id)?;
    let raw_bounds_pt = crate::cmd::image::parse_image_insert_bounds(args.bounds_pt, resolved.pixel_size, page_pt.width, page_pt.height)?;
    let bounds_pt = if args.bounds_pt.is_some() {
        raw_bounds_pt
    } else {
        centered_cascade_rect(page_pt, 18.0, raw_bounds_pt.width, raw_bounds_pt.height, existing_image_count, 14.0)
    };
    let rotation_deg = crate::cmd::image::parse_rotation_deg(args.rotation_deg, 0.0)?;
    let lock_aspect_ratio = args.lock_aspect_ratio.unwrap_or(true);
    let crop = crate::cmd::image::apply_crop_patch(args.crop, bounds_pt, curvebook_doc::CropInsetsPt::default())?;
    let border = crate::cmd::image::apply_border_patch(args.border, None)?;

    let mut candidate_spec = require_layout_sheet(doc, layout_id)?.spec.clone();
    let panel_id = unique_layout_panel_id(&candidate_spec.items, args.panel_id);
    candidate_spec
        .add_item(LayoutItem::EmbeddedImage {
            id: panel_id.clone(),
            asset_id: resolved.asset_id.clone(),
            bounds_pt,
            rotation_deg,
            lock_aspect_ratio,
            crop,
            border,
            badge_override: args.badge_override.map(str::to_owned),
        })
        .map_err(DocError::from)?;
    validate_layout_spec_in_doc(doc, layout_id, &candidate_spec)?;
    let item_index = candidate_spec.items.len() - 1;
    require_layout_sheet_mut(doc, layout_id)?.spec = candidate_spec;

    Ok(CommandOutcome::mutated(
        args.command_id,
        format!("embedded {} image `{}` onto layout `{layout_id}`", resolved.media_type.mime_type(), resolved.asset_id),
        json!({
            "sheet_id": layout_id.as_str(),
            "panel_id": panel_id,
            "item_index": item_index,
            "asset_id": resolved.asset_id,
            "media_type": resolved.media_type.mime_type(),
            "pixel_size": [resolved.pixel_size.0, resolved.pixel_size.1],
            "bounds_pt": bounds_pt,
        }),
    ))
}

pub(crate) fn exec_layout_insert_image(ctx: &mut Ctx<'_>, params: LayoutInsertImageParams) -> Result<CommandOutcome, EngineError> {
    let layout_id = parse_sheet_id(&params.sheet_id)?;
    insert_image_on_layout(
        &mut ctx.session.doc,
        &ctx.session.path_policy,
        &layout_id,
        LayoutImageInsertArgs {
            command_id: "layout.insertImage",
            panel_id: params.panel_id.as_deref(),
            path: params.path.as_deref(),
            bytes_base64: params.bytes_base64.as_deref(),
            asset_id: params.asset_id.as_deref(),
            bounds_pt: params.bounds_pt.as_ref(),
            rotation_deg: params.rotation_deg,
            lock_aspect_ratio: params.lock_aspect_ratio,
            crop: params.crop.as_ref(),
            border: params.border.as_ref(),
            badge_override: params.badge_override.as_deref(),
        },
    )
}

pub(crate) fn exec_layout_update_image(ctx: &mut Ctx<'_>, params: LayoutUpdateImageParams) -> Result<CommandOutcome, EngineError> {
    let layout_id = parse_sheet_id(&params.sheet_id)?;
    let doc = &ctx.session.doc;
    let mut candidate_spec = require_layout_sheet(doc, &layout_id)?.spec.clone();
    let len = candidate_spec.items.len();

    let idx_from_num = match params.item_index {
        Some(idx) if idx >= len => {
            return Err(EngineError::with_code(ErrorCode::NotFound, format!("item_index {idx} out of bounds ({len} items) on `{layout_id}`"))
                .with_details(json!({ "pointer": "/item_index" })));
        }
        opt => opt,
    };
    let idx_from_id = match params.panel_id.as_deref() {
        Some(pid) => {
            let pos = candidate_spec.items.iter().position(|it| it.id() == pid).ok_or_else(|| {
                EngineError::with_code(ErrorCode::NotFound, format!("panel `{pid}` not found on layout `{layout_id}`"))
                    .with_details(json!({ "pointer": "/panel_id" }))
            })?;
            Some(pos)
        }
        None => None,
    };
    let target_idx = match (idx_from_num, idx_from_id) {
        (Some(a), Some(b)) if a != b => {
            return Err(bad_input("`item_index` and `panel_id` refer to different layout items"));
        }
        (Some(a), _) | (None, Some(a)) => a,
        (None, None) => {
            return Err(bad_input("provide either `panel_id` or `item_index`"));
        }
    };

    let item =
        candidate_spec.items.get_mut(target_idx).ok_or_else(|| bad_input(format!("layout item `{target_idx}` out of bounds on `{layout_id}`")))?;
    let LayoutItem::EmbeddedImage { id: item_id, asset_id, bounds_pt, rotation_deg, lock_aspect_ratio, crop, border, badge_override } = item else {
        return Err(bad_input(format!("layout item `{target_idx}` on `{layout_id}` is not an embedded image")));
    };
    let panel_id_str = item_id.clone();
    let asset_id_str = asset_id.clone();
    let intrinsic_px = doc.image_asset(&asset_id_str).map(|a| a.pixel_size);
    if let Some(lock) = params.lock_aspect_ratio {
        *lock_aspect_ratio = lock;
    }
    crate::cmd::image::apply_image_bounds_update(
        bounds_pt,
        params.bounds_pt.as_ref(),
        params.width_pt,
        params.height_pt,
        *lock_aspect_ratio,
        intrinsic_px,
    )?;
    *rotation_deg = crate::cmd::image::parse_rotation_deg(params.rotation_deg, *rotation_deg)?;
    *crop = crate::cmd::image::apply_crop_patch(params.crop.as_ref(), *bounds_pt, *crop)?;
    *border = crate::cmd::image::apply_border_patch(params.border.as_ref(), *border)?;
    if let Some(next_badge) = params.badge_override {
        *badge_override = next_badge;
    }
    let summary = json!({
        "sheet_id": layout_id.as_str(),
        "panel_id": panel_id_str,
        "item_index": target_idx,
        "asset_id": asset_id_str,
        "bounds_pt": *bounds_pt,
        "rotation_deg": *rotation_deg,
        "lock_aspect_ratio": *lock_aspect_ratio,
        "crop": *crop,
        "border": *border,
        "badge_override": *badge_override,
    });
    validate_layout_spec_in_doc(doc, &layout_id, &candidate_spec)?;
    require_layout_sheet_mut(&mut ctx.session.doc, &layout_id)?.spec = candidate_spec;
    Ok(CommandOutcome::mutated("layout.updateImage", format!("updated embedded image on layout `{layout_id}`"), summary))
}
