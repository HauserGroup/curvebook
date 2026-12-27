//! Minimal standalone SVG 1.1 emitter for `ChartScene` inside the L2 `figure_gallery` example.

use std::collections::HashMap;
use std::fmt::Write as _;

use curvebook_chart::{
    ChartScene, FillRule, LineCap, LineJoin, Path2D, PathCmd, PositionedText, RectPt, ScenePrimitive, SceneRasterImage, TextAnchor,
};
use curvebook_palette::{LineDashStyle, Rgba8};
use curvebook_text::{ExportTypography, SpanSlope, SpanWeight, effective_span_scale, metrics::split_rich_text_lines, script_baseline_offset_pt};
use image::ImageEncoder;
use image::codecs::png::PngEncoder;

pub(crate) fn scene_to_svg(scene: &ChartScene) -> Result<String, String> {
    let w = fmt_num(scene.width_pt);
    let h = fmt_num(scene.height_pt);
    let mut clips: Vec<(String, RectPt)> = Vec::new();
    let mut clip_map: HashMap<String, String> = HashMap::new();
    let mut images: Vec<(String, String)> = Vec::new();
    let mut body = String::with_capacity(scene.primitives.len().saturating_mul(96));
    let mut clip_depth = 0_usize;

    for prim in &scene.primitives {
        match prim {
            ScenePrimitive::Path { path, fill, stroke, clip } => {
                if path.is_empty() {
                    continue;
                }
                let clip_attr = match clip {
                    Some(rect) => format!(" clip-path=\"url(#{})\"", register_clip(&mut clips, &mut clip_map, *rect)),
                    None => String::new(),
                };
                write_path_svg(&mut body, path, *fill, *stroke, &clip_attr, clip_depth);
            }
            ScenePrimitive::Text(text) => write_text_svg(&mut body, text, clip_depth),
            ScenePrimitive::RasterImage(raster) => {
                write_image_svg(&mut body, raster, &mut clips, &mut clip_map, &mut images, clip_depth)?;
            }
            ScenePrimitive::PushClip { rect } => {
                let id = register_clip(&mut clips, &mut clip_map, *rect);
                push_indent(&mut body, clip_depth + 1);
                let _ = writeln!(body, "<g clip-path=\"url(#{id})\">");
                clip_depth += 1;
            }
            ScenePrimitive::PopClip => {
                if clip_depth > 0 {
                    clip_depth -= 1;
                    push_indent(&mut body, clip_depth + 1);
                    body.push_str("</g>\n");
                }
            }
            ScenePrimitive::PushGroup { .. } | ScenePrimitive::PopGroup => {}
        }
    }
    while clip_depth > 0 {
        clip_depth -= 1;
        push_indent(&mut body, clip_depth + 1);
        body.push_str("</g>\n");
    }

    let mut out = String::with_capacity(body.len() + 512);
    let _ = writeln!(
        out,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" version=\"1.1\" width=\"{w}pt\" height=\"{h}pt\" viewBox=\"0 0 {w} {h}\">"
    );
    if !clips.is_empty() || !images.is_empty() {
        out.push_str("  <defs>\n");
        for (id, r) in &clips {
            let _ = writeln!(
                out,
                "    <clipPath id=\"{id}\"><rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"/></clipPath>",
                fmt_num(r.x),
                fmt_num(r.y),
                fmt_num(r.width),
                fmt_num(r.height)
            );
        }
        for (id, uri) in &images {
            let _ = writeln!(out, "    <symbol id=\"{id}\" viewBox=\"0 0 1 1\" preserveAspectRatio=\"none\">");
            let _ = writeln!(out, "      <image width=\"1\" height=\"1\" preserveAspectRatio=\"none\" xlink:href=\"{uri}\" href=\"{uri}\"/>");
            out.push_str("    </symbol>\n");
        }
        out.push_str("  </defs>\n");
    }
    out.push_str(&body);
    out.push_str("</svg>\n");
    Ok(out)
}

fn push_indent(out: &mut String, depth: usize) {
    for _ in 0..depth {
        out.push_str("  ");
    }
}

fn fmt_num(v: f64) -> String {
    if !v.is_finite() {
        return String::from("0");
    }
    let clean = if v.abs() < 5e-4 { 0.0 } else { v };
    let s = format!("{clean:.3}");
    let trimmed = s.trim_end_matches('0').trim_end_matches('.');
    if trimmed.is_empty() || trimmed == "-0" { String::from("0") } else { trimmed.to_owned() }
}

fn fmt_hex_rgb(c: Rgba8) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b)
}

fn register_clip(clips: &mut Vec<(String, RectPt)>, map: &mut HashMap<String, String>, rect: RectPt) -> String {
    let key = format!("{}|{}|{}|{}", fmt_num(rect.x), fmt_num(rect.y), fmt_num(rect.width), fmt_num(rect.height));
    if let Some(existing) = map.get(&key) {
        return existing.clone();
    }
    let id = format!("clip-{}", clips.len());
    clips.push((id.clone(), rect));
    map.insert(key, id.clone());
    id
}

fn write_path_svg(
    out: &mut String,
    path: &Path2D,
    fill: Option<curvebook_chart::FillPaint>,
    stroke: Option<curvebook_chart::StrokePaint>,
    clip_attr: &str,
    depth: usize,
) {
    let mut d = String::new();
    for cmd in &path.commands {
        if !d.is_empty() {
            d.push(' ');
        }
        match *cmd {
            PathCmd::MoveTo(p) => {
                let _ = write!(d, "M {} {}", fmt_num(p.x), fmt_num(p.y));
            }
            PathCmd::LineTo(p) => {
                let _ = write!(d, "L {} {}", fmt_num(p.x), fmt_num(p.y));
            }
            PathCmd::QuadTo { control, to } => {
                let _ = write!(d, "Q {} {} {} {}", fmt_num(control.x), fmt_num(control.y), fmt_num(to.x), fmt_num(to.y));
            }
            PathCmd::CubicTo { c1, c2, to } => {
                let _ = write!(d, "C {} {} {} {} {} {}", fmt_num(c1.x), fmt_num(c1.y), fmt_num(c2.x), fmt_num(c2.y), fmt_num(to.x), fmt_num(to.y));
            }
            PathCmd::Close => d.push('Z'),
        }
    }
    push_indent(out, depth + 1);
    let _ = write!(out, "<path d=\"{d}\"{clip_attr}");
    match fill.filter(|f| f.color.a > 0) {
        Some(f) => {
            let _ = write!(out, " fill=\"{}\"", fmt_hex_rgb(f.color));
            if f.color.a < 255 {
                let _ = write!(out, " fill-opacity=\"{}\"", fmt_num(f64::from(f.color.a) / 255.0));
            }
            if f.fill_rule == FillRule::EvenOdd {
                out.push_str(" fill-rule=\"evenodd\"");
            }
        }
        None => out.push_str(" fill=\"none\""),
    }
    if let Some(st) = stroke.filter(|s| s.color.a > 0 && s.width_pt > 0.0) {
        let _ = write!(out, " stroke=\"{}\" stroke-width=\"{}\"", fmt_hex_rgb(st.color), fmt_num(st.width_pt));
        if st.color.a < 255 {
            let _ = write!(out, " stroke-opacity=\"{}\"", fmt_num(f64::from(st.color.a) / 255.0));
        }
        match st.cap {
            LineCap::Butt => {}
            LineCap::Round => out.push_str(" stroke-linecap=\"round\""),
            LineCap::Square => out.push_str(" stroke-linecap=\"square\""),
        }
        match st.join {
            LineJoin::Miter => {}
            LineJoin::Round => out.push_str(" stroke-linejoin=\"round\""),
            LineJoin::Bevel => out.push_str(" stroke-linejoin=\"bevel\""),
        }
        match st.dash {
            LineDashStyle::Solid => {}
            LineDashStyle::Dashed => out.push_str(" stroke-dasharray=\"4 2.5\""),
            LineDashStyle::Dotted => out.push_str(" stroke-dasharray=\"1.2 1.8\""),
            LineDashStyle::DashDot => out.push_str(" stroke-dasharray=\"5 2 1.2 2\""),
            LineDashStyle::DashDotDot => out.push_str(" stroke-dasharray=\"5 2 1.2 2 1.2 2\""),
            LineDashStyle::LongDash => out.push_str(" stroke-dasharray=\"8 3\""),
        }
    }
    out.push_str("/>\n");
}

fn write_text_svg(out: &mut String, text: &PositionedText, depth: usize) {
    let lines = split_rich_text_lines(&text.rich);
    let line_step = text.font_size_pt * curvebook_text::RICH_TEXT_LINE_HEIGHT_MULT;
    let anchor_str = match text.anchor {
        TextAnchor::Start => "start",
        TextAnchor::Middle => "middle",
        TextAnchor::End => "end",
    };
    let transform_attr = if text.rotation_deg.abs() > 1e-6 {
        format!(" transform=\"rotate({} {} {})\"", fmt_num(text.rotation_deg), fmt_num(text.anchor_pt.x), fmt_num(text.anchor_pt.y))
    } else {
        String::new()
    };
    let _ = ExportTypography::bundled_only();
    for (idx, line) in lines.iter().enumerate() {
        let y = text.anchor_pt.y + (idx as f64) * line_step;
        push_indent(out, depth + 1);
        let _ = write!(
            out,
            "<text x=\"{}\" y=\"{}\" font-family=\"Liberation Sans, Arial, Helvetica, sans-serif\" font-size=\"{}\" text-anchor=\"{anchor_str}\" fill=\"{}\"{transform_attr}>",
            fmt_num(text.anchor_pt.x),
            fmt_num(y),
            fmt_num(text.font_size_pt),
            fmt_hex_rgb(text.color)
        );
        for span in &line.spans {
            let escaped = escape_xml(&span.text);
            let scale = effective_span_scale(span);
            let dy = script_baseline_offset_pt(span.script, text.font_size_pt);
            let has_attrs = (scale - 1.0).abs() > 1e-4
                || dy.abs() > 1e-4
                || span.weight == SpanWeight::Bold
                || span.slope == SpanSlope::Italic
                || span.color.is_some();
            if has_attrs {
                out.push_str("<tspan");
                if (scale - 1.0).abs() > 1e-4 {
                    let _ = write!(out, " font-size=\"{}\"", fmt_num(text.font_size_pt * scale));
                }
                if dy.abs() > 1e-4 {
                    let _ = write!(out, " baseline-shift=\"{}\"", fmt_num(-dy));
                }
                if span.weight == SpanWeight::Bold {
                    out.push_str(" font-weight=\"700\"");
                }
                if span.slope == SpanSlope::Italic {
                    out.push_str(" font-style=\"italic\"");
                }
                if let Some(col) = span.color {
                    let _ = write!(out, " fill=\"{}\"", fmt_hex_rgb(col));
                }
                let _ = write!(out, ">{escaped}</tspan>");
            } else {
                out.push_str(&escaped);
            }
        }
        out.push_str("</text>\n");
    }
}

fn write_image_svg(
    out: &mut String,
    raster: &SceneRasterImage,
    clips: &mut Vec<(String, RectPt)>,
    clip_map: &mut HashMap<String, String>,
    images: &mut Vec<(String, String)>,
    depth: usize,
) -> Result<(), String> {
    let (w, h) = raster.pixel_size;
    let mut png_bytes = Vec::new();
    PngEncoder::new(&mut png_bytes)
        .write_image(&raster.rgba, w, h, image::ExtendedColorType::Rgba8)
        .map_err(|e| format!("PNG encode failed for `{}`: {e}", raster.asset_id))?;
    let uri = format!("data:image/png;base64,{}", encode_base64(&png_bytes));
    let id = format!("img-{}", images.len());
    images.push((id.clone(), uri));

    let b = raster.bounds_pt;
    let clip_attr = match raster.clip {
        Some(c) => format!(" clip-path=\"url(#{})\"", register_clip(clips, clip_map, c)),
        None => String::new(),
    };
    push_indent(out, depth + 1);
    let _ = writeln!(
        out,
        "<use x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"{clip_attr} xlink:href=\"#{id}\" href=\"#{id}\"/>",
        fmt_num(b.x),
        fmt_num(b.y),
        fmt_num(b.width),
        fmt_num(b.height)
    );
    Ok(())
}

pub(crate) fn escape_xml(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3).saturating_mul(4));
    for chunk in input.chunks(3) {
        let b0 = u32::from(chunk.first().copied().unwrap_or(0));
        let b1 = u32::from(chunk.get(1).copied().unwrap_or(0));
        let b2 = u32::from(chunk.get(2).copied().unwrap_or(0));
        let triple = (b0 << 16) | (b1 << 8) | b2;
        let idx0 = ((triple >> 18) & 0x3f) as usize;
        let idx1 = ((triple >> 12) & 0x3f) as usize;
        let idx2 = ((triple >> 6) & 0x3f) as usize;
        let idx3 = (triple & 0x3f) as usize;
        out.push(char::from(TABLE.get(idx0).copied().unwrap_or(b'=')));
        out.push(char::from(TABLE.get(idx1).copied().unwrap_or(b'=')));
        out.push(if chunk.len() > 1 { char::from(TABLE.get(idx2).copied().unwrap_or(b'=')) } else { '=' });
        out.push(if chunk.len() > 2 { char::from(TABLE.get(idx3).copied().unwrap_or(b'=')) } else { '=' });
    }
    out
}
