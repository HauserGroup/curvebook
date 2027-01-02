//! Graph figure style, canvas preset, preflight check, and embedded image command handlers.

use curvebook_chart::preflight_check_scene;
use curvebook_doc::{ErrorCode, GraphAnnotation, GraphSpec, GraphStyleSnapshot, ProjectDocument};
use serde_json::{Value, json};

use super::super::helpers::{
    mutate_graph_sheet, parse_canvas_resize_mode, parse_figure_canvas_preset, resize_graph_spec, validate_graph_spec_in_doc,
};
use super::super::params::{
    ApplyCanvasPresetParams, GraphApplyStyleFromParams, GraphApplyStyleParams, GraphInsertImageParams, GraphUpdateImageParams, PreflightCheckParams,
};
use crate::cmd::Ctx;
use crate::cmd::export::compile_scene_for_sheet;
use crate::cmd::helpers::{bad_input_ptr, parse_sheet_id, require_graph_sheet, require_graph_sheet_mut};
use crate::{CommandOutcome, EngineError};

pub(crate) fn exec_graph_apply_style_from(ctx: &mut Ctx<'_>, params: GraphApplyStyleFromParams) -> Result<CommandOutcome, EngineError> {
    let any_legacy_flag_set = params.clone_palette.is_some() || params.clone_frame_and_axes.is_some() || params.clone_error_bars_and_legend.is_some();
    let groups = curvebook_doc::StyleCopyGroups {
        palette: params.clone_palette.unwrap_or(true),
        frame_and_axes: params.clone_frame_and_axes.unwrap_or(true),
        error_bars_and_legend: params.clone_error_bars_and_legend.unwrap_or(true),
        marks_and_annotations: params.clone_marks_and_annotations.unwrap_or(!any_legacy_flag_set),
    };
    let donor_id = parse_sheet_id(&params.donor_sheet_id)?;
    let external_donor = match params.donor_path.as_deref() {
        Some(donor_path) => Some(ctx.session.path_policy.open_donor_document_via_policy(donor_path)?),
        None => None,
    };
    let (donor_spec, external_warnings) = match external_donor.as_ref() {
        Some((ext_doc, warnings)) => (require_graph_sheet(ext_doc, &donor_id)?.spec.clone(), warnings.clone()),
        None => (require_graph_sheet(ctx.session.document(), &donor_id)?.spec.clone(), Vec::new()),
    };

    let has_batch = params.target_sheet_ids.is_some();
    let mut raw_targets = Vec::new();
    if let Some(ref single) = params.sheet_id {
        raw_targets.push(parse_sheet_id(single)?);
    }
    if let Some(ref list) = params.target_sheet_ids {
        for raw_id in list {
            raw_targets.push(parse_sheet_id(raw_id)?);
        }
    }
    if raw_targets.is_empty() {
        return Err(
            EngineError::with_code(ErrorCode::BadInput, "provide `sheet_id` or `target_sheet_ids`").with_details(json!({ "pointer": "/sheet_id" }))
        );
    }

    let mut deduped: Vec<curvebook_doc::SheetId> = Vec::with_capacity(raw_targets.len());
    for tid in raw_targets {
        if !deduped.contains(&tid) {
            deduped.push(tid);
        }
    }

    let reset_target_overrides = params.reset_target_overrides.unwrap_or(false);
    let mut skipped_ids: Vec<String> = Vec::new();
    let mut validated_updates: Vec<(curvebook_doc::SheetId, GraphSpec)> = Vec::new();
    let mut total_preserved_overrides: usize = 0;
    let mut total_reset_overrides: usize = 0;
    for tid in deduped {
        if has_batch && external_donor.is_none() && tid == donor_id {
            skipped_ids.push(tid.as_str().to_owned());
            continue;
        }
        let mut updated = require_graph_sheet(ctx.session.document(), &tid)?.spec.clone();
        let outcome = updated.apply_style_from_with_reset(&donor_spec, groups, reset_target_overrides);
        total_preserved_overrides = total_preserved_overrides.saturating_add(outcome.preserved_override_count);
        total_reset_overrides = total_reset_overrides.saturating_add(outcome.reset_override_count);
        validate_graph_spec_in_doc(ctx.session.document(), &tid, &updated)?;
        validated_updates.push((tid, updated));
    }

    let first_target = validated_updates.first().map(|(id, spec)| (id.as_str().to_owned(), spec.primary_source_sheet_id.as_str().to_owned()));
    let mut applied_ids: Vec<String> = Vec::with_capacity(validated_updates.len());
    for (tid, updated) in validated_updates {
        let target = require_graph_sheet_mut(&mut ctx.session.doc, &tid)?;
        target.spec = updated;
        target.initialized = true;
        applied_ids.push(tid.as_str().to_owned());
    }

    let (primary_target_id, primary_source_sheet_id) =
        first_target.unwrap_or_else(|| (donor_id.as_str().to_owned(), donor_spec.primary_source_sheet_id.as_str().to_owned()));
    let mutated = !applied_ids.is_empty();
    let base_msg = if let [only_id] = applied_ids.as_slice() {
        format!("applied style from `{donor_id}` to `{only_id}`")
    } else {
        format!("applied style from `{donor_id}` to {} graph(s)", applied_ids.len())
    };
    let msg = if total_reset_overrides > 0 {
        format!("{base_msg} (reset {total_reset_overrides} target override(s))")
    } else if total_preserved_overrides > 0 {
        format!("{base_msg} (kept {total_preserved_overrides} target override(s))")
    } else {
        base_msg
    };
    let mut payload = json!({
        "sheet_id": primary_target_id,
        "applied_sheet_ids": applied_ids,
        "skipped_sheet_ids": skipped_ids,
        "donor_sheet_id": donor_id.as_str(),
        "primary_source_sheet_id": primary_source_sheet_id,
        "clone_palette": groups.palette,
        "clone_frame_and_axes": groups.frame_and_axes,
        "clone_error_bars_and_legend": groups.error_bars_and_legend,
        "clone_marks_and_annotations": groups.marks_and_annotations,
        "reset_target_overrides": reset_target_overrides,
        "preserved_override_count": total_preserved_overrides,
        "reset_override_count": total_reset_overrides,
    });
    if let Some(ref dp) = params.donor_path
        && let Some(obj) = payload.as_object_mut()
    {
        obj.insert(String::from("donor_path"), json!(dp));
    }
    Ok(CommandOutcome { command_id: String::from("graph.applyStyleFrom"), mutated, message: msg, payload, warnings: external_warnings })
}

pub(crate) fn exec_graph_apply_style(ctx: &mut Ctx<'_>, params: GraphApplyStyleParams) -> Result<CommandOutcome, EngineError> {
    let sheet_id = parse_sheet_id(&params.sheet_id)?;
    let snapshot: GraphStyleSnapshot = crate::cmd::params::deserialize_strict(&params.style, "/style")?;
    snapshot.validate()?;

    let mut updated = require_graph_sheet(ctx.session.document(), &sheet_id)?.spec.clone();
    updated.apply_style(&snapshot);
    validate_graph_spec_in_doc(ctx.session.document(), &sheet_id, &updated)?;
    let primary_source_sheet_id = updated.primary_source_sheet_id.as_str().to_owned();

    let target = require_graph_sheet_mut(&mut ctx.session.doc, &sheet_id)?;
    target.spec = updated;
    target.initialized = true;

    Ok(CommandOutcome::mutated(
        "graph.applyStyle",
        format!("applied style snapshot to graph `{sheet_id}`"),
        json!({
            "sheet_id": sheet_id.as_str(),
            "primary_source_sheet_id": primary_source_sheet_id,
            "palette": snapshot.palette,
            "frame_preset": snapshot.frame_preset,
        }),
    ))
}

pub(crate) fn exec_graph_apply_canvas_preset(ctx: &mut Ctx<'_>, params: ApplyCanvasPresetParams) -> Result<CommandOutcome, EngineError> {
    let id = parse_sheet_id(&params.sheet_id)?;
    let preset = parse_figure_canvas_preset(&params.preset)?;
    let mode = parse_canvas_resize_mode(params.resize_mode.as_deref())?;

    mutate_graph_sheet(&mut ctx.session.doc, &id, true, false, |_, updated_spec| resize_graph_spec(updated_spec, preset.dimensions_pt(), mode))?;

    let scene = compile_scene_for_sheet(ctx.session.document(), &id)?;
    let issues = preflight_check_scene(&scene);
    Ok(CommandOutcome::mutated(
        "graph.applyCanvasPreset",
        format!("applied canvas preset `{preset:?}` to `{id}`"),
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

pub(crate) fn exec_graph_preflight_check(ctx: &mut Ctx<'_>, params: PreflightCheckParams) -> Result<CommandOutcome, EngineError> {
    let id = parse_sheet_id(&params.sheet_id)?;
    let doc = ctx.session.document();
    let scene = compile_scene_for_sheet(doc, &id)?;
    let mut issues = preflight_check_scene(&scene);
    let caption_review = if let Some(gs) = doc.graph_sheet(&id) {
        let (cap_issues, cap_summary) = crate::cmd::graph::caption_preflight_issues(doc, gs);
        issues.extend(cap_issues);
        cap_summary
    } else {
        json!({ "mode": "layout", "overridden_count": 0, "pending_review_count": 0, "missing_source_count": 0 })
    };
    let passed = issues.iter().all(|i| i.severity != "warn" && i.severity != "error");
    Ok(CommandOutcome::read_only(
        "graph.preflightCheck",
        format!("preflight checked `{id}` ({} issues)", issues.len()),
        json!({
            "sheet_id": id.as_str(),
            "width_pt": scene.width_pt,
            "height_pt": scene.height_pt,
            "passed": passed,
            "issue_count": issues.len(),
            "issues": issues,
            "caption_review": caption_review,
        }),
    ))
}

pub(crate) struct GraphImageInsertArgs<'a> {
    pub command_id: &'static str,
    pub path: Option<&'a str>,
    pub bytes_base64: Option<&'a str>,
    pub asset_id: Option<&'a str>,
    pub bounds_pt: Option<&'a Value>,
    pub rotation_deg: Option<f64>,
    pub lock_aspect_ratio: Option<bool>,
    pub crop: Option<&'a Value>,
    pub border: Option<&'a Option<Value>>,
}

pub(crate) fn insert_image_on_graph(
    doc: &mut ProjectDocument,
    policy: &crate::ExternalPathPolicy,
    graph_id: &curvebook_doc::SheetId,
    args: GraphImageInsertArgs<'_>,
) -> Result<CommandOutcome, EngineError> {
    let canvas_size = require_graph_sheet(doc, graph_id)?.spec.canvas_size_pt;
    let resolved = crate::cmd::image::resolve_image_source(doc, policy, args.path, args.bytes_base64, args.asset_id)?;
    let bounds_pt = crate::cmd::image::parse_image_insert_bounds(args.bounds_pt, resolved.pixel_size, canvas_size.width, canvas_size.height)?;
    let rotation_deg = crate::cmd::image::parse_rotation_deg(args.rotation_deg, 0.0)?;
    let lock_aspect_ratio = args.lock_aspect_ratio.unwrap_or(true);
    let crop = crate::cmd::image::apply_crop_patch(args.crop, bounds_pt, curvebook_doc::CropInsetsPt::default())?;
    let border = crate::cmd::image::apply_border_patch(args.border, None)?;

    let ann_idx = mutate_graph_sheet(doc, graph_id, true, true, |_, spec| {
        spec.annotations.push(GraphAnnotation::EmbeddedImage {
            asset_id: resolved.asset_id.clone(),
            bounds_pt,
            rotation_deg,
            lock_aspect_ratio,
            crop,
            border,
        });
        Ok(spec.annotations.len() - 1)
    })?;

    Ok(CommandOutcome::mutated(
        args.command_id,
        format!("embedded {} image `{}` onto graph `{graph_id}`", resolved.media_type.mime_type(), resolved.asset_id),
        json!({
            "sheet_id": graph_id.as_str(),
            "annotation_index": ann_idx,
            "asset_id": resolved.asset_id,
            "media_type": resolved.media_type.mime_type(),
            "pixel_size": [resolved.pixel_size.0, resolved.pixel_size.1],
            "bounds_pt": bounds_pt,
        }),
    ))
}

pub(crate) fn exec_graph_insert_image(ctx: &mut Ctx<'_>, params: GraphInsertImageParams) -> Result<CommandOutcome, EngineError> {
    let graph_id = parse_sheet_id(&params.sheet_id)?;
    insert_image_on_graph(
        &mut ctx.session.doc,
        &ctx.session.path_policy,
        &graph_id,
        GraphImageInsertArgs {
            command_id: "graph.insertImage",
            path: params.path.as_deref(),
            bytes_base64: params.bytes_base64.as_deref(),
            asset_id: params.asset_id.as_deref(),
            bounds_pt: params.bounds_pt.as_ref(),
            rotation_deg: params.rotation_deg,
            lock_aspect_ratio: params.lock_aspect_ratio,
            crop: params.crop.as_ref(),
            border: params.border.as_ref(),
        },
    )
}

pub(crate) fn exec_graph_update_image(ctx: &mut Ctx<'_>, params: GraphUpdateImageParams) -> Result<CommandOutcome, EngineError> {
    let graph_id = parse_sheet_id(&params.sheet_id)?;
    let updated_summary = mutate_graph_sheet(&mut ctx.session.doc, &graph_id, false, true, |doc, spec| {
        let ann_len = spec.annotations.len();
        let Some(ann) = spec.annotations.get_mut(params.annotation_index) else {
            return Err(EngineError::with_code(
                ErrorCode::NotFound,
                format!("annotation_index {} out of bounds ({ann_len} annotations) on `{graph_id}`", params.annotation_index),
            )
            .with_details(json!({ "pointer": "/annotation_index" })));
        };
        let GraphAnnotation::EmbeddedImage { asset_id, bounds_pt, rotation_deg, lock_aspect_ratio, crop, border } = ann else {
            return Err(bad_input_ptr(
                "/annotation_index",
                format!("annotation {} on `{graph_id}` is not an embedded image", params.annotation_index),
            ));
        };
        let asset_id_str = asset_id.clone();
        let intrinsic_px = doc.image_asset(&asset_id_str).map(|a| a.pixel_size);
        apply_opt!(params.lock_aspect_ratio => *lock_aspect_ratio);
        let old_bounds = *bounds_pt;
        crate::cmd::image::apply_image_bounds_update(
            bounds_pt,
            params.bounds_pt.as_ref(),
            params.width_pt,
            params.height_pt,
            *lock_aspect_ratio,
            intrinsic_px,
        )?;
        *rotation_deg = crate::cmd::image::parse_rotation_deg(params.rotation_deg, *rotation_deg)?;
        let scaled_crop = crate::cmd::image::scale_crop_for_bounds_change(*crop, old_bounds, *bounds_pt);
        *crop = crate::cmd::image::apply_crop_patch(params.crop.as_ref(), *bounds_pt, scaled_crop)?;
        *border = crate::cmd::image::apply_border_patch(params.border.as_ref(), *border)?;
        Ok(json!({
            "sheet_id": graph_id.as_str(),
            "annotation_index": params.annotation_index,
            "asset_id": asset_id_str,
            "bounds_pt": *bounds_pt,
            "rotation_deg": *rotation_deg,
            "lock_aspect_ratio": *lock_aspect_ratio,
            "crop": *crop,
            "border": *border,
        }))
    })?;
    Ok(CommandOutcome::mutated("graph.updateImage", format!("updated embedded image on graph `{graph_id}`"), updated_summary))
}
