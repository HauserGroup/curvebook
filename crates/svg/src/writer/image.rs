use std::fmt::Write;

use curvebook_chart::{RectPt, SceneRasterImage};
use png::{BitDepth, ColorType, Encoder as PngEncoder};

use super::format::format_scalar;
use super::{SvgError, SvgRenderCtx};

pub(super) fn write_raster_image_element<'a>(ctx: &mut SvgRenderCtx<'a>, raster: &'a SceneRasterImage) -> Result<(), SvgError> {
    let _ = SvgRenderCtx::validate_raster_buffer(raster)?;
    let b = raster.bounds_pt;
    if !b.x.is_finite() || !b.y.is_finite() || !b.width.is_finite() || !b.height.is_finite() || b.width <= 0.0 || b.height <= 0.0 {
        return Err(SvgError::InvalidScene { message: String::from("raster image bounds_pt must be finite and positive") });
    }
    if !raster.rotation_deg.is_finite() {
        return Err(SvgError::InvalidScene { message: String::from("raster image rotation_deg must be finite") });
    }
    let Some(vis_doc) = raster.crop.visible_rect(curvebook_doc::RectPt::from(b)) else {
        return Ok(());
    };
    let vis = RectPt::from(vis_doc);

    let asset_idx = ctx.register_image(raster)?;
    let img_id = ctx
        .image_assets
        .get(asset_idx)
        .map(|a| a.id.clone())
        .ok_or_else(|| SvgError::InvalidScene { message: String::from("missing registered SVG image asset") })?;

    let outer_clip_idx = match raster.clip {
        Some(rect) => Some(ctx.clips.register(rect, ctx.prec)?),
        None => None,
    };
    if let Some(idx) = outer_clip_idx {
        ctx.push_indent(0);
        let clip_id = ctx.clips.id(idx)?;
        let _ = write!(ctx.body, "<g clip-path=\"url(#{clip_id})\">");
        ctx.push_newline();
        ctx.inline_indent += 1;
    }

    let rotated = raster.rotation_deg.abs() > 1e-9;
    if rotated {
        let deg_s = format_scalar(raster.rotation_deg, ctx.prec)?;
        let cx_s = format_scalar(b.x + 0.5 * b.width, ctx.prec)?;
        let cy_s = format_scalar(b.y + 0.5 * b.height, ctx.prec)?;
        ctx.push_indent(0);
        let _ = write!(ctx.body, "<g transform=\"rotate({deg_s} {cx_s} {cy_s})\">");
        ctx.push_newline();
        ctx.inline_indent += 1;
    }

    let is_cropped = raster.crop.left_pt > 0.0 || raster.crop.right_pt > 0.0 || raster.crop.top_pt > 0.0 || raster.crop.bottom_pt > 0.0;
    let crop_clip_idx = if is_cropped { Some(ctx.clips.register(vis, ctx.prec)?) } else { None };

    let x_s = format_scalar(b.x, ctx.prec)?;
    let y_s = format_scalar(b.y, ctx.prec)?;
    let w_s = format_scalar(b.width, ctx.prec)?;
    let h_s = format_scalar(b.height, ctx.prec)?;
    ctx.has_images = true;
    ctx.push_indent(0);
    let _ = write!(ctx.body, "<use x=\"{x_s}\" y=\"{y_s}\" width=\"{w_s}\" height=\"{h_s}\"");
    if let Some(idx) = crop_clip_idx {
        let cid = ctx.clips.id(idx)?;
        let _ = write!(ctx.body, " clip-path=\"url(#{cid})\"");
    }
    let _ = write!(ctx.body, " xlink:href=\"#{img_id}\" href=\"#{img_id}\"/>");
    ctx.push_newline();

    if rotated {
        ctx.inline_indent -= 1;
        ctx.push_indent(0);
        ctx.body.push_str("</g>");
        ctx.push_newline();
    }
    if outer_clip_idx.is_some() {
        ctx.inline_indent -= 1;
        ctx.push_indent(0);
        ctx.body.push_str("</g>");
        ctx.push_newline();
    }
    Ok(())
}

pub(super) fn encode_rgba_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, SvgError> {
    let mut out = Vec::new();
    {
        let mut encoder = PngEncoder::new(&mut out, width, height);
        encoder.set_color(ColorType::Rgba);
        encoder.set_depth(BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(|err| SvgError::EncodingFailed { message: format!("PNG header encoding failed: {err}") })?;
        writer.write_image_data(rgba).map_err(|err| SvgError::EncodingFailed { message: format!("PNG scanline encoding failed: {err}") })?;
        writer.finish().map_err(|err| SvgError::EncodingFailed { message: format!("PNG stream finish failed: {err}") })?;
    }
    Ok(out)
}
