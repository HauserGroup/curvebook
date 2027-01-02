use std::collections::{HashMap, HashSet};
use std::fmt::Write;

use curvebook_chart::{ChartScene, FillPaint, FillRule, LineCap, LineJoin, Path2D, PathCmd, PointPt, RectPt, ScenePrimitive, StrokePaint};
use curvebook_render::ResolvedRasterLayer;

use super::format::{format_scalar, format_style_scalar, is_formatted_zero, write_opacity, write_style_scalar};
use super::path::{CompactPathWriter, validate_path_finite, write_path_d_into};
use super::{ClipRegistry, MAX_SVG_PATH_COMMANDS, SvgError, SvgRenderCtx};

const MIN_MARKER_DEF_COMMANDS: usize = 3;
const MAX_MARKER_DEF_COMMANDS: usize = 24;
const MIN_MARKER_DEF_D_BYTES: usize = 48;
const MIN_MARKER_DEF_OCCURRENCES: usize = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct MarkerDefEntry {
    pub(super) id: String,
    pub(super) d: String,
}

#[derive(Default)]
pub(super) struct MarkerDefRegistry {
    id_prefix: String,
    pub(super) entries: Vec<MarkerDefEntry>,
    index: HashMap<String, usize>,
    promoted_candidates: HashSet<String>,
    scratch_d: String,
}

impl MarkerDefRegistry {
    pub(super) fn with_prefix(id_prefix: String) -> Self {
        Self { id_prefix, entries: Vec::new(), index: HashMap::new(), promoted_candidates: HashSet::new(), scratch_d: String::with_capacity(256) }
    }

    pub(super) fn is_promoted(&self, local_d: &str) -> bool {
        self.promoted_candidates.contains(local_d)
    }

    pub(super) fn lookup(&self, local_d: &str) -> Option<&str> {
        let &idx = self.index.get(local_d)?;
        self.entries.get(idx).map(|e| e.id.as_str())
    }

    pub(super) fn insert(&mut self, local_d: String) -> &str {
        let idx = self.entries.len();
        let id = if self.id_prefix.is_empty() { format!("m{idx}") } else { format!("{}-m{idx}", self.id_prefix) };
        self.entries.push(MarkerDefEntry { id, d: local_d.clone() });
        self.index.insert(local_d, idx);
        self.entries.get(idx).map_or("", |e| e.id.as_str())
    }
}

#[derive(Default)]
pub(super) enum PaintGroupState {
    #[default]
    Empty,
    Pending {
        attrs: String,
        item: EmittedPathItem,
        estimated_bytes: usize,
    },
    Open {
        attrs: String,
    },
}

impl PaintGroupState {
    pub(super) fn pending_bytes(&self) -> usize {
        match self {
            Self::Pending { estimated_bytes, .. } => *estimated_bytes,
            Self::Empty | Self::Open { .. } => 0,
        }
    }
}

pub(super) enum EmittedPathItem {
    MarkerUse { def_id: String, qx_str: String, qy_str: String },
    InlinePath { d: String },
}

impl EmittedPathItem {
    fn estimated_body_bytes(&self) -> usize {
        match self {
            Self::MarkerUse { def_id, qx_str, qy_str } => {
                "<use xlink:href=\"#\" href=\"#\" x=\"\" y=\"\"/>\n".len() + def_id.len().saturating_mul(2) + qx_str.len() + qy_str.len()
            }
            Self::InlinePath { d } => "<path d=\"\"/>\n".len() + d.len(),
        }
    }
}

/// Pass 1: scan `scene.primitives[start_idx..]` (skipping selective `raster_layers` spans) and
/// identify repeated translation-invariant marker paths worth promoting into `<defs>`.
///
/// Non-finite or invalid primitives are skipped here so Pass 2 preserves exact incremental budget
/// and error-reporting order.
pub(super) fn scan_reusable_marker_defs(ctx: &mut SvgRenderCtx<'_>, scene: &ChartScene, start_idx: usize, resolved_layers: &[ResolvedRasterLayer]) {
    let mut counts: HashMap<String, usize> = HashMap::new();
    let mut scratch_d = String::with_capacity(256);
    let mut idx = start_idx;
    let mut layer_cursor = 0_usize;

    while let Some(prim) = scene.primitives.get(idx) {
        while let Some(layer) = resolved_layers.get(layer_cursor)
            && layer.primitive_start < idx
        {
            layer_cursor += 1;
        }
        if let Some(layer) = resolved_layers.get(layer_cursor)
            && idx == layer.primitive_start
        {
            idx = layer.primitive_end;
            layer_cursor += 1;
            continue;
        }
        if let ScenePrimitive::Path { path, fill, stroke, .. } = prim
            && is_visible_path_for_scan(path, *fill, stroke.as_ref())
            && format_local_marker_path_into(&mut ctx.path_writer, path, ctx.prec, &mut scratch_d).is_some()
            && scratch_d.len() >= MIN_MARKER_DEF_D_BYTES
        {
            if let Some(count) = counts.get_mut(scratch_d.as_str()) {
                *count = count.saturating_add(1);
                if *count == MIN_MARKER_DEF_OCCURRENCES {
                    ctx.marker_defs.promoted_candidates.insert(scratch_d.clone());
                }
            } else {
                counts.insert(scratch_d.clone(), 1);
            }
        }
        idx += 1;
    }
}

fn is_visible_path_for_scan(path: &Path2D, fill: Option<FillPaint>, stroke: Option<&StrokePaint>) -> bool {
    if path.commands.len() < MIN_MARKER_DEF_COMMANDS || path.commands.len() > MAX_MARKER_DEF_COMMANDS {
        return false;
    }
    if let Some(st) = stroke
        && (!st.width_pt.is_finite() || st.width_pt < 0.0)
    {
        return false;
    }
    let has_fill = fill.is_some_and(|f| f.color.a > 0);
    let has_stroke = stroke.is_some_and(|s| s.color.a > 0 && s.width_pt > 0.0);
    has_fill || has_stroke
}

/// Translate all path coordinates by exact `(-origin.x, -origin.y)` relative to the leading
/// `MoveTo(origin)` and write the canonical local-origin SVG path `d` into `dst`, returning the
/// formatted `(x, y)` placement strings for `<use x="..." y="..."/>`.
///
/// Translating by exact `origin` (rather than quantized `qx, qy`) collapses all translations of an
/// identical marker shape into a single `<defs>` entry regardless of sub-precision placement phase,
/// keeping reconstructed coordinates within `1.0 * 10^-prec` (`0.5 * 10^-prec` each for `origin`
/// and local vertex rounding).
fn format_local_marker_path_into(writer: &mut CompactPathWriter, path: &Path2D, prec: usize, dst: &mut String) -> Option<(String, String)> {
    if path.commands.len() < MIN_MARKER_DEF_COMMANDS || path.commands.len() > MAX_MARKER_DEF_COMMANDS {
        return None;
    }
    let &PathCmd::MoveTo(origin) = path.commands.first()? else {
        return None;
    };
    if !origin.x.is_finite() || !origin.y.is_finite() {
        return None;
    }
    let qx_str = format_scalar(origin.x, prec).ok()?;
    let qy_str = format_scalar(origin.y, prec).ok()?;

    let translate = |pt: PointPt| -> Option<PointPt> {
        if !pt.x.is_finite() || !pt.y.is_finite() {
            return None;
        }
        let dx = pt.x - origin.x;
        let dy = pt.y - origin.y;
        if !dx.is_finite() || !dy.is_finite() {
            return None;
        }
        Some(PointPt::new(dx, dy))
    };

    dst.clear();
    writer.reset();
    writer.move_to(dst, PointPt::new(0.0, 0.0), prec).ok()?;
    for cmd in path.commands.get(1..)? {
        match *cmd {
            PathCmd::MoveTo(pt) => writer.move_to(dst, translate(pt)?, prec).ok()?,
            PathCmd::LineTo(pt) => writer.line_to(dst, translate(pt)?, prec).ok()?,
            PathCmd::QuadTo { control, to } => writer.quad_to(dst, translate(control)?, translate(to)?, prec).ok()?,
            PathCmd::CubicTo { c1, c2, to } => writer.cubic_to(dst, translate(c1)?, translate(c2)?, translate(to)?, prec).ok()?,
            PathCmd::Close => writer.close(dst),
        }
    }
    writer.finish(dst);
    Some((qx_str, qy_str))
}

/// Clip attribute prefix shared by [`format_paint_attrs`] and [`emit_item_into_body`].
const CLIP_PATH_ATTR: &str = " clip-path=";

/// Emit a visible `ScenePrimitive::Path`, using `<defs>` marker reuse and anonymous paint-style
/// `<g>` grouping when consecutive visible paths share the exact same canonical paint & clip.
pub(super) fn write_grouped_path_element(
    ctx: &mut SvgRenderCtx<'_>,
    path: &Path2D,
    fill: Option<FillPaint>,
    stroke: Option<&StrokePaint>,
    clip: Option<RectPt>,
) -> Result<(), SvgError> {
    ctx.total_path_commands = ctx
        .total_path_commands
        .checked_add(path.commands.len())
        .ok_or_else(|| SvgError::ResourceLimit { message: format!("SVG path command count overflows maximum {MAX_SVG_PATH_COMMANDS}") })?;
    if ctx.total_path_commands > MAX_SVG_PATH_COMMANDS {
        return Err(SvgError::ResourceLimit {
            message: format!("SVG cumulative path command count {} exceeds maximum {MAX_SVG_PATH_COMMANDS}", ctx.total_path_commands),
        });
    }
    ctx.check_output_budget(path.commands.len().saturating_mul(2))?;
    if let Some(st) = stroke
        && (!st.width_pt.is_finite() || st.width_pt < 0.0)
    {
        return Err(SvgError::InvalidScene { message: String::from("stroke width must be finite and non-negative") });
    }
    let active_fill = fill.filter(|f| f.color.a > 0);
    let active_stroke = stroke.filter(|s| s.color.a > 0 && s.width_pt > 0.0);
    if active_fill.is_none() && active_stroke.is_none() {
        validate_path_finite(path)?;
        if let Some(rect) = clip {
            ClipRegistry::validate_rect(rect)?;
        }
        return Ok(());
    }
    let clip_idx = match clip {
        Some(rect) => Some(ctx.clips.register(rect, ctx.prec)?),
        None => None,
    };

    let mut attrs_buf = std::mem::take(&mut ctx.paint_attrs_scratch);
    attrs_buf.clear();
    let attrs_res = format_paint_attrs(ctx, active_fill, active_stroke, clip_idx, &mut attrs_buf);
    if let Err(err) = attrs_res {
        ctx.paint_attrs_scratch = attrs_buf;
        return Err(err);
    }

    let item = build_path_item(ctx, path);
    let item = match item {
        Ok(it) => it,
        Err(err) => {
            ctx.paint_attrs_scratch = attrs_buf;
            return Err(err);
        }
    };

    let write_res = push_grouped_item(ctx, &attrs_buf, item);
    ctx.paint_attrs_scratch = attrs_buf;
    write_res
}

fn build_path_item(ctx: &mut SvgRenderCtx<'_>, path: &Path2D) -> Result<EmittedPathItem, SvgError> {
    if !ctx.marker_defs.promoted_candidates.is_empty() {
        let mut scratch_d = std::mem::take(&mut ctx.marker_defs.scratch_d);
        let candidate = format_local_marker_path_into(&mut ctx.path_writer, path, ctx.prec, &mut scratch_d);
        if let Some((qx_str, qy_str)) = candidate
            && ctx.marker_defs.is_promoted(scratch_d.as_str())
        {
            let def_id = if let Some(existing) = ctx.marker_defs.lookup(scratch_d.as_str()) {
                existing.to_owned()
            } else {
                let def_bytes = scratch_d.len().saturating_add(ctx.id_prefix.len()).saturating_add(36);
                ctx.check_output_budget(def_bytes)?;
                ctx.defs_estimated_bytes = ctx.defs_estimated_bytes.saturating_add(def_bytes);
                let id = ctx.marker_defs.insert(scratch_d.clone()).to_owned();
                ctx.used_group_ids.insert(id.clone());
                id
            };
            ctx.marker_defs.scratch_d = scratch_d;
            return Ok(EmittedPathItem::MarkerUse { def_id, qx_str, qy_str });
        }
        ctx.marker_defs.scratch_d = scratch_d;
    }

    let used_bytes = ctx.body.len().saturating_add(ctx.defs_estimated_bytes).saturating_add(ctx.paint_group.pending_bytes());
    let remaining_budget = ctx.max_output_bytes.saturating_sub(used_bytes);
    let mut d = String::with_capacity(path.commands.len().saturating_mul(16).min(remaining_budget.max(32)));
    write_path_d_into(&mut d, &mut ctx.path_writer, path, ctx.prec, remaining_budget)?;
    Ok(EmittedPathItem::InlinePath { d })
}

fn push_grouped_item(ctx: &mut SvgRenderCtx<'_>, attrs: &str, item: EmittedPathItem) -> Result<(), SvgError> {
    let matches_current = match &ctx.paint_group {
        PaintGroupState::Empty => false,
        PaintGroupState::Pending { attrs: cur, .. } | PaintGroupState::Open { attrs: cur } => cur == attrs,
    };

    if matches_current {
        match std::mem::take(&mut ctx.paint_group) {
            PaintGroupState::Pending { attrs: group_attrs, item: first_item, .. } => {
                let open_bytes = group_attrs
                    .len()
                    .saturating_add(first_item.estimated_body_bytes())
                    .saturating_add(item.estimated_body_bytes())
                    .saturating_add(16);
                ctx.check_output_budget(open_bytes)?;
                ctx.push_indent(0);
                ctx.body.push_str("<g");
                ctx.body.push_str(&group_attrs);
                ctx.body.push('>');
                ctx.push_newline();
                ctx.inline_indent += 1;
                emit_item_into_body(ctx, &first_item, None);
                emit_item_into_body(ctx, &item, None);
                ctx.paint_group = PaintGroupState::Open { attrs: group_attrs };
                ctx.check_output_budget(0)?;
                return Ok(());
            }
            PaintGroupState::Open { attrs: group_attrs } => {
                ctx.check_output_budget(item.estimated_body_bytes())?;
                emit_item_into_body(ctx, &item, None);
                ctx.paint_group = PaintGroupState::Open { attrs: group_attrs };
                ctx.check_output_budget(0)?;
                return Ok(());
            }
            PaintGroupState::Empty => {}
        }
    }

    flush_paint_group(ctx)?;
    let est = item.estimated_body_bytes().saturating_add(attrs.len());
    ctx.check_output_budget(est)?;
    ctx.paint_group = PaintGroupState::Pending { attrs: attrs.to_owned(), item, estimated_bytes: est };
    Ok(())
}

/// Flush any buffered singleton path or close any open anonymous paint-style `<g>` wrapper.
pub(super) fn flush_paint_group(ctx: &mut SvgRenderCtx<'_>) -> Result<(), SvgError> {
    match std::mem::take(&mut ctx.paint_group) {
        PaintGroupState::Empty => Ok(()),
        PaintGroupState::Pending { attrs, item, .. } => {
            ctx.check_output_budget(item.estimated_body_bytes().saturating_add(attrs.len()))?;
            emit_item_into_body(ctx, &item, Some(&attrs));
            ctx.check_output_budget(0)?;
            Ok(())
        }
        PaintGroupState::Open { .. } => {
            ctx.inline_indent = ctx.inline_indent.saturating_sub(1);
            ctx.push_indent(0);
            ctx.body.push_str("</g>");
            ctx.push_newline();
            ctx.check_output_budget(0)?;
            Ok(())
        }
    }
}

fn emit_item_into_body(ctx: &mut SvgRenderCtx<'_>, item: &EmittedPathItem, inline_attrs: Option<&str>) {
    ctx.push_indent(0);
    match item {
        EmittedPathItem::MarkerUse { def_id, qx_str, qy_str } => {
            // `x`/`y` on `<use>` translate the element's own coordinate system, so a page-space
            // `clip-path` on it would move along with the marker and hide it. The clip therefore
            // goes on a wrapping `<g>` (`CB-2119`); `format_paint_attrs` always writes it last.
            let attrs = inline_attrs.unwrap_or_default();
            let (paint, clip) = attrs.find(CLIP_PATH_ATTR).map_or((attrs, ""), |at| attrs.split_at(at));
            if !clip.is_empty() {
                let _ = write!(ctx.body, "<g{clip}>");
            }
            let _ = write!(ctx.body, "<use xlink:href=\"#{def_id}\" href=\"#{def_id}\" x=\"{qx_str}\" y=\"{qy_str}\"{paint}/>");
            if !clip.is_empty() {
                ctx.body.push_str("</g>");
            }
        }
        EmittedPathItem::InlinePath { d } => {
            ctx.body.push_str("<path d=\"");
            ctx.body.push_str(d);
            ctx.body.push('"');
            if let Some(attrs) = inline_attrs {
                ctx.body.push_str(attrs);
            }
            ctx.body.push_str("/>");
        }
    }
    ctx.push_newline();
}

/// Format canonical fill, stroke, and optional clip-path attributes.
///
/// Opacity invariance: `fill-opacity` and `stroke-opacity` are always emitted separately and
/// group `opacity="..."` is never emitted so overlapping translucent markers composite identically
/// to ungrouped paths.
fn format_paint_attrs(
    ctx: &SvgRenderCtx<'_>,
    active_fill: Option<FillPaint>,
    active_stroke: Option<&StrokePaint>,
    clip_idx: Option<usize>,
    dst: &mut String,
) -> Result<(), SvgError> {
    if let Some(f) = active_fill {
        let fill_hex = f.color.to_hex_rgb();
        let _ = write!(dst, " fill=\"{fill_hex}\"");
        if f.color.a < u8::MAX {
            dst.push_str(" fill-opacity=\"");
            write_opacity(dst, f.color.a, ctx.opacity_prec)?;
            dst.push('"');
        }
        if f.fill_rule == FillRule::EvenOdd {
            dst.push_str(" fill-rule=\"evenodd\"");
        }
    } else {
        dst.push_str(" fill=\"none\"");
    }

    if let Some(st) = active_stroke {
        if !st.width_pt.is_finite() || st.width_pt < 0.0 {
            return Err(SvgError::InvalidScene { message: String::from("stroke width must be finite and non-negative") });
        }
        let stroke_hex = st.color.to_hex_rgb();
        let _ = write!(dst, " stroke=\"{stroke_hex}\"");
        if st.color.a < u8::MAX {
            dst.push_str(" stroke-opacity=\"");
            write_opacity(dst, st.color.a, ctx.opacity_prec)?;
            dst.push('"');
        }
        dst.push_str(" stroke-width=\"");
        write_style_scalar(dst, st.width_pt, ctx.prec, ctx.style_prec)?;
        dst.push('"');

        let dash_mults = st.dash.dash_multipliers();
        if !dash_mults.is_empty() {
            let mut tokens = Vec::with_capacity(dash_mults.len());
            for &mult in dash_mults {
                tokens.push(format_style_scalar(mult * st.width_pt, ctx.prec, ctx.style_prec)?);
            }
            if !tokens.iter().all(|tok| is_formatted_zero(tok)) {
                dst.push_str(" stroke-dasharray=\"");
                for (idx, len_str) in tokens.iter().enumerate() {
                    if idx > 0 {
                        dst.push(',');
                    }
                    dst.push_str(len_str);
                }
                dst.push('"');
            }
        }

        let cap = match st.cap {
            LineCap::Butt => "butt",
            LineCap::Round => "round",
            LineCap::Square => "square",
        };
        let join = match st.join {
            LineJoin::Miter => "miter",
            LineJoin::Round => "round",
            LineJoin::Bevel => "bevel",
        };
        let _ = write!(dst, " stroke-linecap=\"{cap}\" stroke-linejoin=\"{join}\"");
    } else {
        dst.push_str(" stroke=\"none\"");
    }

    if let Some(idx) = clip_idx {
        let id = ctx.clips.id(idx)?;
        let _ = write!(dst, "{CLIP_PATH_ATTR}\"url(#{id})\"");
    }
    Ok(())
}
