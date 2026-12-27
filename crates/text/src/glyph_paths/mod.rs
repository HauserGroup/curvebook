//! Clean-room glyph vector path outline generator and TrueType `glyf` contour decoder for
//! SVG, PDF, and CPU raster export backends.
//!
//! All emitted contours in [`PositionedGlyphOutline::commands`] are **closed filled outlines**
//! in Y-down PostScript point coordinates (`ascenders < origin_y_pt`, `descenders > origin_y_pt`)
//! oriented for the nonzero winding fill rule (positive area for outer contours, negative area
//! for inner holes).

mod stroke_geom;
mod stroke_tables;
mod ttf;

use stroke_geom::{CleanroomOutlineParams, cleanroom_vector_outline, cleanroom_vector_outline_with_y_shift};
pub use stroke_tables::has_cleanroom_vector_outline;
pub use ttf::outline_ttf_glyph;
#[cfg(test)]
use ttf::outline_ttf_glyph_by_gid;
pub(crate) use ttf::{materialize_unit_em_outline, outline_ttf_glyph_unit_em_by_gid};

use std::borrow::Cow;

use curvebook_palette::Rgba8;
use serde::{Deserialize, Serialize};

use crate::markup::{RichSpan, RichText, SpanSlope, SpanWeight, TextDirection};
use crate::metrics::{
    RICH_TEXT_LINE_HEIGHT_MULT, core14_advance_em, effective_span_scale, is_combining_mark, is_invisible_ignorable_char, is_shaping_join_control,
    measure_text_pt_with_typography_and_ctx, reorder_rich_text_bidi, rich_contains_rtl, script_baseline_offset_pt,
};
use crate::shaping::ot_shape::{ExportFaceTier, ExportSpanStyle, GidOutlineRequest, OtRunOptions, cluster_char, shape_sfnt_run_into};
use crate::shaping::{
    ExportFallbackEvent, ExportTypography, FontFallbackSource, FontFamilyKind, LoadedFontFace, TextLayoutContext, record_fallback_event,
    with_thread_layout_ctx,
};

/// Vector path command representing a glyph contour in PostScript points (`pt`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum GlyphOutlineCmd {
    MoveTo { x_pt: f64, y_pt: f64 },
    LineTo { x_pt: f64, y_pt: f64 },
    QuadTo { cx_pt: f64, cy_pt: f64, x_pt: f64, y_pt: f64 },
    CubicTo { c1x_pt: f64, c1y_pt: f64, c2x_pt: f64, c2y_pt: f64, x_pt: f64, y_pt: f64 },
    Close,
}

/// Positioned glyph outline emitted for downstream SVG, PDF, and CPU raster backends.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PositionedGlyphOutline {
    pub codepoint: char,
    pub origin_x_pt: f64,
    pub origin_y_pt: f64,
    pub advance_x_pt: f64,
    pub color: Option<Rgba8>,
    pub commands: Vec<GlyphOutlineCmd>,
    /// SFNT font face cache ID (`0` when outlined via cleanroom fallback or empty).
    #[serde(default)]
    pub font_cache_id: u64,
    /// SFNT glyph ID within `font_cache_id` (`0` when outlined via cleanroom fallback or empty).
    #[serde(default)]
    pub glyph_id: u16,
    /// Effective font size in points used to scale this glyph outline.
    #[serde(default)]
    pub font_size_pt: f64,
    /// Whether synthetic italic slant was applied to this glyph outline.
    #[serde(default)]
    pub synthetic_slant: bool,
    /// Whether an underline rectangle was appended to `commands`.
    #[serde(default)]
    pub underlined: bool,
}

/// Position [`RichText`] runs starting at `(origin_x_pt, origin_y_pt)` and emit closed filled glyph outlines.
///
/// Delegates to [`ExportTypography::global_default`]: queries compiled [`crate::EXPORT_FONTS`],
/// runtime `CURVEBOOK_FONTS_DIR` (uncovered chars only), host OS system fonts (uncovered chars
/// only), and built-in cleanroom vector strokes. Never uses `CurveBook Symbols`.
#[must_use]
pub fn outline_rich_text(rich: &RichText, origin_x_pt: f64, origin_y_pt: f64, font_size_pt: f64) -> Vec<PositionedGlyphOutline> {
    outline_rich_text_rotated(rich, origin_x_pt, origin_y_pt, font_size_pt, 0.0)
}

/// Position [`RichText`] runs starting at `(origin_x_pt, origin_y_pt)` using `typography`
/// and a caller-owned [`TextLayoutContext`], optionally recording fallback events.
#[must_use]
pub fn outline_rich_text_with_typography_and_ctx(
    rich: &RichText,
    origin_pt: (f64, f64),
    font_size_pt: f64,
    typography: &ExportTypography,
    fallbacks: Option<&mut Vec<ExportFallbackEvent>>,
    layout_ctx: &mut TextLayoutContext,
) -> Vec<PositionedGlyphOutline> {
    outline_rich_text_rotated_with_typography_and_ctx(rich, origin_pt, font_size_pt, 0.0, typography, fallbacks, layout_ctx)
}

/// Position [`RichText`] runs starting at `(origin_x_pt, origin_y_pt)` using `typography`,
/// optionally recording any fallback events into `fallbacks`.
#[must_use]
pub fn outline_rich_text_with_typography(
    rich: &RichText,
    origin_x_pt: f64,
    origin_y_pt: f64,
    font_size_pt: f64,
    typography: &ExportTypography,
    fallbacks: Option<&mut Vec<ExportFallbackEvent>>,
) -> Vec<PositionedGlyphOutline> {
    outline_rich_text_rotated_with_typography(rich, origin_x_pt, origin_y_pt, font_size_pt, 0.0, typography, fallbacks)
}

/// Position [`RichText`] runs starting at `(origin_x_pt, origin_y_pt)` rotated by `angle_deg`
/// clockwise around `(origin_x_pt, origin_y_pt)` in Y-down PostScript points, applying BiDi
/// visual reordering automatically when RTL scripts are present.
#[must_use]
pub fn outline_rich_text_rotated(
    rich: &RichText,
    origin_x_pt: f64,
    origin_y_pt: f64,
    font_size_pt: f64,
    angle_deg: f64,
) -> Vec<PositionedGlyphOutline> {
    outline_rich_text_rotated_with_typography(rich, origin_x_pt, origin_y_pt, font_size_pt, angle_deg, ExportTypography::global_default(), None)
}

/// Position [`RichText`] runs rotated by `angle_deg` using `typography`, applying BiDi visual
/// reordering automatically and optionally recording fallback events into `fallbacks`.
#[must_use]
pub fn outline_rich_text_rotated_with_typography(
    rich: &RichText,
    origin_x_pt: f64,
    origin_y_pt: f64,
    font_size_pt: f64,
    angle_deg: f64,
    typography: &ExportTypography,
    fallbacks: Option<&mut Vec<ExportFallbackEvent>>,
) -> Vec<PositionedGlyphOutline> {
    with_thread_layout_ctx(|ctx| {
        outline_rich_text_rotated_with_typography_and_ctx(rich, (origin_x_pt, origin_y_pt), font_size_pt, angle_deg, typography, fallbacks, ctx)
    })
}

/// Position an already visually ordered [`RichText`] starting at `(origin_x_pt, origin_y_pt)`
/// rotated by `angle_deg` clockwise around `(origin_x_pt, origin_y_pt)` without re-running BiDi.
#[must_use]
pub fn outline_visual_rich_text_rotated(
    rich: &RichText,
    origin_x_pt: f64,
    origin_y_pt: f64,
    font_size_pt: f64,
    angle_deg: f64,
) -> Vec<PositionedGlyphOutline> {
    outline_visual_rich_text_rotated_with_typography(
        rich,
        origin_x_pt,
        origin_y_pt,
        font_size_pt,
        angle_deg,
        ExportTypography::global_default(),
        None,
    )
}

/// Position [`RichText`] runs rotated by `angle_deg` using `typography` and a caller-owned
/// [`TextLayoutContext`] scratch arena and outline cache (avoiding thread-local `RefCell` access).
#[must_use]
pub fn outline_rich_text_rotated_with_typography_and_ctx(
    rich: &RichText,
    origin_pt: (f64, f64),
    font_size_pt: f64,
    angle_deg: f64,
    typography: &ExportTypography,
    fallbacks: Option<&mut Vec<ExportFallbackEvent>>,
    layout_ctx: &mut TextLayoutContext,
) -> Vec<PositionedGlyphOutline> {
    let visual: Cow<'_, RichText> = if rich_contains_rtl(rich) { Cow::Owned(reorder_rich_text_bidi(rich)) } else { Cow::Borrowed(rich) };
    outline_visual_rich_text_rotated_with_typography_and_ctx(&visual, origin_pt, font_size_pt, angle_deg, typography, fallbacks, layout_ctx)
}

/// Position an already visually ordered [`RichText`] rotated by `angle_deg` using `typography`
/// and a caller-owned [`TextLayoutContext`] scratch arena and outline cache.
#[must_use]
pub fn outline_visual_rich_text_rotated_with_typography_and_ctx(
    rich: &RichText,
    origin_pt: (f64, f64),
    font_size_pt: f64,
    angle_deg: f64,
    typography: &ExportTypography,
    fallbacks: Option<&mut Vec<ExportFallbackEvent>>,
    layout_ctx: &mut TextLayoutContext,
) -> Vec<PositionedGlyphOutline> {
    let mut resolver = ExportTypographyResolver { typography, fallbacks, layout_ctx, use_ctx_outline_cache: true };
    outline_visual_rich_text_rotated_inner(rich, origin_pt.0, origin_pt.1, font_size_pt, angle_deg, &mut resolver)
}

/// Position an already visually ordered [`RichText`] rotated by `angle_deg` using `typography`
/// without re-running BiDi, optionally recording fallback events into `fallbacks`.
#[must_use]
pub fn outline_visual_rich_text_rotated_with_typography(
    rich: &RichText,
    origin_x_pt: f64,
    origin_y_pt: f64,
    font_size_pt: f64,
    angle_deg: f64,
    typography: &ExportTypography,
    fallbacks: Option<&mut Vec<ExportFallbackEvent>>,
) -> Vec<PositionedGlyphOutline> {
    with_thread_layout_ctx(|ctx| {
        let mut resolver = ExportTypographyResolver { typography, fallbacks, layout_ctx: ctx, use_ctx_outline_cache: false };
        outline_visual_rich_text_rotated_inner(rich, origin_x_pt, origin_y_pt, font_size_pt, angle_deg, &mut resolver)
    })
}

fn outline_visual_rich_text_rotated_inner(
    rich: &RichText,
    origin_x_pt: f64,
    origin_y_pt: f64,
    font_size_pt: f64,
    angle_deg: f64,
    resolver: &mut ExportTypographyResolver<'_, '_, '_>,
) -> Vec<PositionedGlyphOutline> {
    let base_size = if font_size_pt.is_finite() && font_size_pt > 0.0 { font_size_pt } else { 0.0 };
    if base_size == 0.0 || !origin_x_pt.is_finite() || !origin_y_pt.is_finite() {
        return Vec::new();
    }
    let angle = if angle_deg.is_finite() { angle_deg } else { 0.0 };
    let rad = angle.to_radians();
    let (sin_a, cos_a) = rad.sin_cos();
    let rotate_active = angle.abs() > 1e-12;

    let mut out = Vec::new();
    let mut pen_x = origin_x_pt;
    let mut line_y = origin_y_pt;
    let line_step = if rich.spans.iter().any(|s| s.text.contains('\n')) {
        let measured_lh = measure_text_pt_with_typography_and_ctx(rich, base_size, resolver.typography, None, resolver.layout_ctx).line_height_pt;
        if measured_lh > 0.0 { measured_lh } else { base_size * RICH_TEXT_LINE_HEIGHT_MULT }
    } else {
        base_size * RICH_TEXT_LINE_HEIGHT_MULT
    };
    let mut last_base: Option<BaseGlyphPlacement> = None;

    let rot = OutlineRotation { origin_x_pt, origin_y_pt, cos_a, sin_a, active: rotate_active };
    for span in &rich.spans {
        let span_scale = effective_span_scale(span);
        let glyph_size = base_size * span_scale;
        let y_offset = script_baseline_offset_pt(span.script, base_size);
        let family = span.font_family.as_deref().map_or(FontFamilyKind::UiSans, FontFamilyKind::from_family_name);

        for (seg_idx, line_seg) in span.text.split('\n').enumerate() {
            if seg_idx > 0 {
                let (gx, gy) = rotate_point(pen_x, line_y + y_offset, origin_x_pt, origin_y_pt, cos_a, sin_a, rotate_active);
                out.push(PositionedGlyphOutline {
                    codepoint: '\n',
                    origin_x_pt: gx,
                    origin_y_pt: gy,
                    advance_x_pt: 0.0,
                    color: span.color,
                    commands: Vec::new(),
                    font_cache_id: 0,
                    glyph_id: 0,
                    font_size_pt: glyph_size,
                    synthetic_slant: false,
                    underlined: false,
                });
                pen_x = origin_x_pt;
                line_y += line_step;
                last_base = None;
            }
            let glyph_origin_y = line_y + y_offset;
            let stripped;
            // Preserve ZWNJ/ZWJ (`is_shaping_join_control`) through OpenType shaping so Persian/Arabic
            // letter joining matches the screen path (`CB-1794`).
            let strip_before_shape = |ch: char| ch == '\r' || (is_invisible_ignorable_char(ch) && !is_shaping_join_control(ch));
            let clean_seg = if line_seg.chars().any(strip_before_shape) {
                let (gx, gy) = rotate_point(pen_x, glyph_origin_y, origin_x_pt, origin_y_pt, cos_a, sin_a, rotate_active);
                for ch in line_seg.chars().filter(|&ch| strip_before_shape(ch)) {
                    out.push(PositionedGlyphOutline {
                        codepoint: ch,
                        origin_x_pt: gx,
                        origin_y_pt: gy,
                        advance_x_pt: 0.0,
                        color: span.color,
                        commands: Vec::new(),
                        font_cache_id: 0,
                        glyph_id: 0,
                        font_size_pt: glyph_size,
                        synthetic_slant: false,
                        underlined: false,
                    });
                }
                stripped = line_seg.chars().filter(|&ch| !strip_before_shape(ch)).collect::<String>();
                stripped.as_str()
            } else {
                line_seg
            };

            let span_style = ExportSpanStyle { requested_family: span.font_family.as_deref(), family, weight: span.weight, slope: span.slope };
            resolver.typography.itemize_export_runs_into(span_style, clean_seg, &mut resolver.layout_ctx.export_run_scratch);
            let run_count = resolver.layout_ctx.export_run_scratch.len();
            for run_idx in 0..run_count {
                let Some(&(start, end, tier_opt)) = resolver.layout_ctx.export_run_scratch.get(run_idx) else {
                    break;
                };
                let Some(slice) = clean_seg.get(start..end) else {
                    continue;
                };
                if let Some(tier) = tier_opt
                    && let Some(face) = resolver.typography.export_face_for_tier(span.weight, span.slope, tier)
                    && resolver.shape_export_run(face, slice)
                {
                    let mut state = OtOutlineEmitState {
                        span,
                        family,
                        glyph_size,
                        glyph_origin_y,
                        rot,
                        pen_x: &mut pen_x,
                        last_base: &mut last_base,
                        out: &mut out,
                    };
                    resolver.emit_ot_run_outlines(tier, face, slice, &mut state);
                    continue;
                }
                for ch in slice.chars() {
                    let placement = GlyphPlacement { pen_x, origin_y: glyph_origin_y, size_pt: glyph_size, family };
                    let adv = resolver.emit_fallback_char_outline(ch, placement, span, rot, &mut last_base, &mut out);
                    pen_x += adv;
                }
            }
        }
    }
    out
}

#[derive(Clone, Copy)]
struct OutlineRotation {
    origin_x_pt: f64,
    origin_y_pt: f64,
    cos_a: f64,
    sin_a: f64,
    active: bool,
}

struct OtOutlineEmitState<'a> {
    span: &'a RichSpan,
    family: FontFamilyKind,
    glyph_size: f64,
    glyph_origin_y: f64,
    rot: OutlineRotation,
    pen_x: &'a mut f64,
    last_base: &'a mut Option<BaseGlyphPlacement>,
    out: &'a mut Vec<PositionedGlyphOutline>,
}

#[derive(Clone, Copy)]
struct GlyphPlacement {
    pen_x: f64,
    origin_y: f64,
    size_pt: f64,
    family: FontFamilyKind,
}

fn combining_mark_cleanroom_placement(ch: char, placement: GlyphPlacement, last_base: Option<&mut BaseGlyphPlacement>) -> (f64, f64, f64, f64, f64) {
    if let Some(base) = last_base {
        let y_shift = if is_below_combining_mark(ch) {
            let k = base.below_stack;
            base.below_stack = base.below_stack.saturating_add(1);
            -f64::from(k) * 0.14
        } else {
            let k = base.above_stack;
            base.above_stack = base.above_stack.saturating_add(1);
            (if base.tall_top { 0.20 } else { 0.0 }) + f64::from(k) * 0.16
        };
        (base.pen_x, base.origin_y, base.glyph_size, base.adv_em, y_shift)
    } else {
        (placement.pen_x, placement.origin_y, placement.size_pt, 0.36, 0.0)
    }
}

struct ResolvedGlyph {
    commands: Vec<GlyphOutlineCmd>,
    advance_em: f64,
    font_cache_id: u64,
    glyph_id: u16,
    synthetic_slant: bool,
}

struct ResolvedCombiningMark {
    commands: Vec<GlyphOutlineCmd>,
    anchor_x: f64,
    anchor_y: f64,
    font_cache_id: u64,
    glyph_id: u16,
    synthetic_slant: bool,
}

struct ExportTypographyResolver<'a, 'b, 'c> {
    typography: &'a ExportTypography,
    fallbacks: Option<&'b mut Vec<ExportFallbackEvent>>,
    layout_ctx: &'c mut TextLayoutContext,
    use_ctx_outline_cache: bool,
}

impl ExportTypographyResolver<'_, '_, '_> {
    fn shape_export_run(&mut self, face: &LoadedFontFace, slice: &str) -> bool {
        let opts = OtRunOptions { direction: TextDirection::Ltr, tabular_nums: false, kerning: true };
        shape_sfnt_run_into(face, slice, opts, self.layout_ctx)
    }

    fn outline_face_gid(&mut self, face: &LoadedFontFace, req: GidOutlineRequest) -> Option<Vec<GlyphOutlineCmd>> {
        let cache = self.use_ctx_outline_cache.then_some(&mut self.layout_ctx.outline_cache);
        face.outline_gid_in_cache(req, cache)
    }

    fn emit_ot_run_outlines(&mut self, tier: ExportFaceTier, face: &LoadedFontFace, slice: &str, state: &mut OtOutlineEmitState<'_>) {
        let rot = state.rot;
        let ot_len = self.layout_ctx.ot_glyph_scratch.len();
        for ot_idx in 0..ot_len {
            let Some(&ot) = self.layout_ctx.ot_glyph_scratch.get(ot_idx) else {
                break;
            };
            let ch = cluster_char(slice, ot.cluster);
            let glyph_x = *state.pen_x + ot.x_offset_em * state.glyph_size;
            let glyph_y = state.glyph_origin_y - ot.y_offset_em * state.glyph_size;

            if is_shaping_join_control(ch) {
                let (rot_x, rot_y) =
                    rotate_point(*state.pen_x, state.glyph_origin_y, rot.origin_x_pt, rot.origin_y_pt, rot.cos_a, rot.sin_a, rot.active);
                state.out.push(PositionedGlyphOutline {
                    codepoint: ch,
                    origin_x_pt: rot_x,
                    origin_y_pt: rot_y,
                    advance_x_pt: 0.0,
                    color: state.span.color,
                    commands: Vec::new(),
                    font_cache_id: 0,
                    glyph_id: 0,
                    font_size_pt: state.glyph_size,
                    synthetic_slant: false,
                    underlined: false,
                });
                continue;
            }

            if ch.is_whitespace() {
                *state.last_base = None;
                let advance = state.glyph_size * ot.x_advance_em;
                let mut commands = Vec::new();
                let underlined = state.span.underline && advance > 0.0;
                append_underline_if_needed(state.span, *state.pen_x, state.glyph_origin_y, state.glyph_size, advance, &mut commands);
                if rot.active && !commands.is_empty() {
                    rotate_commands(&mut commands, rot.origin_x_pt, rot.origin_y_pt, rot.cos_a, rot.sin_a);
                }
                let (rot_x, rot_y) =
                    rotate_point(*state.pen_x, state.glyph_origin_y, rot.origin_x_pt, rot.origin_y_pt, rot.cos_a, rot.sin_a, rot.active);
                state.out.push(PositionedGlyphOutline {
                    codepoint: ch,
                    origin_x_pt: rot_x,
                    origin_y_pt: rot_y,
                    advance_x_pt: advance,
                    color: state.span.color,
                    commands,
                    font_cache_id: 0,
                    glyph_id: 0,
                    font_size_pt: state.glyph_size,
                    synthetic_slant: false,
                    underlined,
                });
                *state.pen_x += advance;
                continue;
            }

            let outlined = if ot.gid != 0 {
                self.outline_face_gid(
                    face,
                    GidOutlineRequest {
                        gid: ot.gid,
                        ch,
                        slope: state.span.slope,
                        origin_x_pt: glyph_x,
                        origin_y_pt: glyph_y,
                        font_size_pt: state.glyph_size,
                    },
                )
            } else {
                None
            };
            if let Some(mut commands) = outlined {
                self.typography.record_tier_fallback_char(tier, face, state.span.font_family.as_deref(), ch, &mut self.fallbacks);
                let is_mark = is_combining_mark(ch);
                let advance = if is_mark { 0.0 } else { state.glyph_size * ot.x_advance_em };
                if !is_mark {
                    *state.last_base = Some(BaseGlyphPlacement {
                        pen_x: *state.pen_x,
                        origin_y: state.glyph_origin_y,
                        glyph_size: state.glyph_size,
                        adv_em: ot.x_advance_em.max(0.22),
                        tall_top: is_tall_base(ch),
                        above_stack: 0,
                        below_stack: 0,
                    });
                }
                let underlined = state.span.underline && advance > 0.0;
                append_underline_if_needed(state.span, *state.pen_x, state.glyph_origin_y, state.glyph_size, advance, &mut commands);
                if rot.active && !commands.is_empty() {
                    rotate_commands(&mut commands, rot.origin_x_pt, rot.origin_y_pt, rot.cos_a, rot.sin_a);
                }
                let (rot_x, rot_y) = rotate_point(glyph_x, glyph_y, rot.origin_x_pt, rot.origin_y_pt, rot.cos_a, rot.sin_a, rot.active);
                state.out.push(PositionedGlyphOutline {
                    codepoint: ch,
                    origin_x_pt: rot_x,
                    origin_y_pt: rot_y,
                    advance_x_pt: advance,
                    color: state.span.color,
                    commands,
                    font_cache_id: face.cache_id(),
                    glyph_id: ot.gid,
                    font_size_pt: state.glyph_size,
                    synthetic_slant: face.is_synthetic_slant(state.span.slope),
                    underlined,
                });
                *state.pen_x += advance;
            } else {
                let placement =
                    GlyphPlacement { pen_x: *state.pen_x, origin_y: state.glyph_origin_y, size_pt: state.glyph_size, family: state.family };
                let adv = self.emit_fallback_char_outline(ch, placement, state.span, rot, state.last_base, state.out);
                *state.pen_x += adv;
            }
        }
    }

    fn emit_fallback_char_outline(
        &mut self,
        ch: char,
        placement: GlyphPlacement,
        span: &RichSpan,
        rot: OutlineRotation,
        last_base: &mut Option<BaseGlyphPlacement>,
        out: &mut Vec<PositionedGlyphOutline>,
    ) -> f64 {
        if is_shaping_join_control(ch) {
            let (rot_x, rot_y) =
                rotate_point(placement.pen_x, placement.origin_y, rot.origin_x_pt, rot.origin_y_pt, rot.cos_a, rot.sin_a, rot.active);
            out.push(PositionedGlyphOutline {
                codepoint: ch,
                origin_x_pt: rot_x,
                origin_y_pt: rot_y,
                advance_x_pt: 0.0,
                color: span.color,
                commands: Vec::new(),
                font_cache_id: 0,
                glyph_id: 0,
                font_size_pt: placement.size_pt,
                synthetic_slant: false,
                underlined: false,
            });
            return 0.0;
        }
        if is_combining_mark(ch) {
            let mut resolved = self.resolve_combining_mark(ch, placement, span, last_base.as_mut());
            if rot.active && !resolved.commands.is_empty() {
                rotate_commands(&mut resolved.commands, rot.origin_x_pt, rot.origin_y_pt, rot.cos_a, rot.sin_a);
            }
            let (rot_x, rot_y) =
                rotate_point(resolved.anchor_x, resolved.anchor_y, rot.origin_x_pt, rot.origin_y_pt, rot.cos_a, rot.sin_a, rot.active);
            out.push(PositionedGlyphOutline {
                codepoint: ch,
                origin_x_pt: rot_x,
                origin_y_pt: rot_y,
                advance_x_pt: 0.0,
                color: span.color,
                commands: resolved.commands,
                font_cache_id: resolved.font_cache_id,
                glyph_id: resolved.glyph_id,
                font_size_pt: placement.size_pt,
                synthetic_slant: resolved.synthetic_slant,
                underlined: false,
            });
            return 0.0;
        }

        let mut resolved = if ch.is_whitespace() {
            *last_base = None;
            let adv_em = self.resolve_whitespace_advance_em(ch, span.font_family.as_deref(), span.weight, span.slope, placement.family);
            ResolvedGlyph { commands: Vec::new(), advance_em: adv_em, font_cache_id: 0, glyph_id: 0, synthetic_slant: false }
        } else {
            let res = self.build_glyph_commands(ch, placement, span.font_family.as_deref(), span.weight, span.slope);
            *last_base = Some(BaseGlyphPlacement {
                pen_x: placement.pen_x,
                origin_y: placement.origin_y,
                glyph_size: placement.size_pt,
                adv_em: res.advance_em.max(0.22),
                tall_top: is_tall_base(ch),
                above_stack: 0,
                below_stack: 0,
            });
            res
        };
        let advance = placement.size_pt * resolved.advance_em;
        let underlined = span.underline && advance > 0.0;
        append_underline_if_needed(span, placement.pen_x, placement.origin_y, placement.size_pt, advance, &mut resolved.commands);
        if rot.active && !resolved.commands.is_empty() {
            rotate_commands(&mut resolved.commands, rot.origin_x_pt, rot.origin_y_pt, rot.cos_a, rot.sin_a);
        }
        let (rot_x, rot_y) = rotate_point(placement.pen_x, placement.origin_y, rot.origin_x_pt, rot.origin_y_pt, rot.cos_a, rot.sin_a, rot.active);
        out.push(PositionedGlyphOutline {
            codepoint: ch,
            origin_x_pt: rot_x,
            origin_y_pt: rot_y,
            advance_x_pt: advance,
            color: span.color,
            commands: resolved.commands,
            font_cache_id: resolved.font_cache_id,
            glyph_id: resolved.glyph_id,
            font_size_pt: placement.size_pt,
            synthetic_slant: resolved.synthetic_slant,
            underlined,
        });
        advance
    }

    fn resolve_combining_mark(
        &mut self,
        ch: char,
        placement: GlyphPlacement,
        span: &RichSpan,
        last_base: Option<&mut BaseGlyphPlacement>,
    ) -> ResolvedCombiningMark {
        let (cr_x, cr_y, cr_size, cr_adv, y_shift) = combining_mark_cleanroom_placement(ch, placement, last_base);
        if let Some(outlined) =
            self.typography.outline_primary_char(span.weight, span.slope, ch, placement.pen_x, placement.origin_y, placement.size_pt)
            && !outlined.commands.is_empty()
        {
            if let Some(req) = span.font_family.as_deref()
                && !self.typography.primary_face_satisfies_family(Some(req), span.weight, span.slope)
                && let Some(events) = self.fallbacks.as_deref_mut()
            {
                let fallback_name = self.typography.primary_face_name(span.weight, span.slope).unwrap_or("default export font");
                record_fallback_event(
                    events,
                    FontFallbackSource::HostSystemFont { face_name: format!("{fallback_name} (requested font '{}' not found)", req.trim()) },
                    ch,
                );
            }
            return ResolvedCombiningMark {
                commands: outlined.commands,
                anchor_x: placement.pen_x,
                anchor_y: placement.origin_y,
                font_cache_id: outlined.font_cache_id,
                glyph_id: outlined.glyph_id,
                synthetic_slant: outlined.synthetic_slant,
            };
        }
        if !self.typography.has_primary_face()
            && let Some(events) = self.fallbacks.as_deref_mut()
        {
            record_fallback_event(events, FontFallbackSource::MissingExportFont, ch);
        }
        let req = crate::shaping::CharOutlineRequest {
            family: placement.family,
            weight: span.weight,
            slope: span.slope,
            ch,
            origin_x_pt: placement.pen_x,
            origin_y_pt: placement.origin_y,
            font_size_pt: placement.size_pt,
        };
        if let Some((outlined, face_name)) = self.typography.runtime_dir_fonts().outline_char_with_face_name(req) {
            if let Some(events) = self.fallbacks.as_deref_mut() {
                record_fallback_event(events, FontFallbackSource::RuntimeFontsDir { face_name }, ch);
            }
            return ResolvedCombiningMark {
                commands: outlined.commands,
                anchor_x: placement.pen_x,
                anchor_y: placement.origin_y,
                font_cache_id: outlined.font_cache_id,
                glyph_id: outlined.glyph_id,
                synthetic_slant: outlined.synthetic_slant,
            };
        }
        if let Some((outlined, face_name)) = self.typography.host_fonts().outline_char_with_face_name(req) {
            if let Some(events) = self.fallbacks.as_deref_mut() {
                record_fallback_event(events, FontFallbackSource::HostSystemFont { face_name }, ch);
            }
            return ResolvedCombiningMark {
                commands: outlined.commands,
                anchor_x: placement.pen_x,
                anchor_y: placement.origin_y,
                font_cache_id: outlined.font_cache_id,
                glyph_id: outlined.glyph_id,
                synthetic_slant: outlined.synthetic_slant,
            };
        }
        if let Some(events) = self.fallbacks.as_deref_mut() {
            record_fallback_event(events, FontFallbackSource::CleanroomStrokeOutline, ch);
        }
        let cmds = cleanroom_vector_outline_with_y_shift(
            ch,
            CleanroomOutlineParams {
                pen_x: cr_x,
                origin_y: cr_y,
                glyph_size: cr_size,
                adv_em: cr_adv,
                weight: span.weight,
                slope: span.slope,
                y_shift,
            },
        );
        ResolvedCombiningMark { commands: cmds, anchor_x: cr_x, anchor_y: cr_y, font_cache_id: 0, glyph_id: 0, synthetic_slant: false }
    }

    fn resolve_whitespace_advance_em(
        &self,
        ch: char,
        requested_family: Option<&str>,
        weight: SpanWeight,
        slope: SpanSlope,
        family: FontFamilyKind,
    ) -> f64 {
        if ch == '\t' {
            return 4.0 * self.resolve_whitespace_advance_em(' ', requested_family, weight, slope, family);
        }
        self.typography.resolve_advance_em_for_family(requested_family, family, weight, slope, ch).0
    }

    fn build_glyph_commands(
        &mut self,
        ch: char,
        placement: GlyphPlacement,
        requested_family: Option<&str>,
        weight: SpanWeight,
        slope: SpanSlope,
    ) -> ResolvedGlyph {
        if let Some(outlined) = self.typography.outline_primary_char(weight, slope, ch, placement.pen_x, placement.origin_y, placement.size_pt) {
            if let Some(req) = requested_family
                && !self.typography.primary_face_satisfies_family(Some(req), weight, slope)
                && let Some(events) = self.fallbacks.as_deref_mut()
            {
                let fallback_name = self.typography.primary_face_name(weight, slope).unwrap_or("default export font");
                record_fallback_event(
                    events,
                    FontFallbackSource::HostSystemFont { face_name: format!("{fallback_name} (requested font '{}' not found)", req.trim()) },
                    ch,
                );
            }
            return ResolvedGlyph {
                commands: outlined.commands,
                advance_em: outlined.advance_em,
                font_cache_id: outlined.font_cache_id,
                glyph_id: outlined.glyph_id,
                synthetic_slant: outlined.synthetic_slant,
            };
        }
        if !self.typography.has_primary_face()
            && let Some(events) = self.fallbacks.as_deref_mut()
        {
            record_fallback_event(events, FontFallbackSource::MissingExportFont, ch);
        }
        let req = crate::shaping::CharOutlineRequest {
            family: placement.family,
            weight,
            slope,
            ch,
            origin_x_pt: placement.pen_x,
            origin_y_pt: placement.origin_y,
            font_size_pt: placement.size_pt,
        };
        if let Some((outlined, face_name)) = self.typography.runtime_dir_fonts().outline_char_with_face_name(req) {
            if let Some(events) = self.fallbacks.as_deref_mut() {
                record_fallback_event(events, FontFallbackSource::RuntimeFontsDir { face_name }, ch);
            }
            return ResolvedGlyph {
                commands: outlined.commands,
                advance_em: outlined.advance_em,
                font_cache_id: outlined.font_cache_id,
                glyph_id: outlined.glyph_id,
                synthetic_slant: outlined.synthetic_slant,
            };
        }
        if let Some((outlined, face_name)) = self.typography.host_fonts().outline_char_with_face_name(req) {
            if let Some(events) = self.fallbacks.as_deref_mut() {
                record_fallback_event(events, FontFallbackSource::HostSystemFont { face_name }, ch);
            }
            return ResolvedGlyph {
                commands: outlined.commands,
                advance_em: outlined.advance_em,
                font_cache_id: outlined.font_cache_id,
                glyph_id: outlined.glyph_id,
                synthetic_slant: outlined.synthetic_slant,
            };
        }
        if let Some(events) = self.fallbacks.as_deref_mut() {
            record_fallback_event(events, FontFallbackSource::CleanroomStrokeOutline, ch);
        }
        let adv_em = core14_advance_em(ch, weight, slope);
        let cmds = cleanroom_vector_outline(
            ch,
            CleanroomOutlineParams {
                pen_x: placement.pen_x,
                origin_y: placement.origin_y,
                glyph_size: placement.size_pt,
                adv_em,
                weight,
                slope,
                y_shift: 0.0,
            },
        );
        ResolvedGlyph { commands: cmds, advance_em: adv_em, font_cache_id: 0, glyph_id: 0, synthetic_slant: false }
    }
}

#[derive(Clone, Copy)]
struct BaseGlyphPlacement {
    pen_x: f64,
    origin_y: f64,
    glyph_size: f64,
    adv_em: f64,
    tall_top: bool,
    above_stack: u8,
    below_stack: u8,
}

const fn is_tall_base(ch: char) -> bool {
    matches!(ch, 'A'..='Z' | '0'..='9' | 'b' | 'd' | 'f' | 'h' | 'i' | 'j' | 'k' | 'l' | 't')
        || matches!(ch as u32, 0x00C0..=0x00D6 | 0x00D8..=0x00DF | 0x0130 | 0x0132 | 0x013F | 0x0141 | 0x0152 | 0x017F)
        || (matches!(ch as u32, 0x0100..=0x017E) && (ch as u32).is_multiple_of(2))
}

pub(super) const fn is_below_combining_mark(ch: char) -> bool {
    matches!(
        ch as u32,
        0x0316..=0x0333 | 0x0339..=0x033C | 0x0345 | 0x0347..=0x0349 | 0x034D | 0x034E | 0x0353..=0x0356 | 0x0359 | 0x035A | 0x035C | 0x0362
    )
}

fn append_underline_if_needed(span: &RichSpan, pen_x: f64, glyph_origin_y: f64, glyph_size: f64, advance: f64, commands: &mut Vec<GlyphOutlineCmd>) {
    if span.underline && advance > 0.0 {
        let uy0 = glyph_origin_y + glyph_size * 0.12;
        let uy1 = glyph_origin_y + glyph_size * 0.18;
        commands.push(GlyphOutlineCmd::MoveTo { x_pt: pen_x, y_pt: uy0 });
        commands.push(GlyphOutlineCmd::LineTo { x_pt: pen_x + advance, y_pt: uy0 });
        commands.push(GlyphOutlineCmd::LineTo { x_pt: pen_x + advance, y_pt: uy1 });
        commands.push(GlyphOutlineCmd::LineTo { x_pt: pen_x, y_pt: uy1 });
        commands.push(GlyphOutlineCmd::Close);
    }
}

fn rotate_point(x: f64, y: f64, cx: f64, cy: f64, cos_a: f64, sin_a: f64, active: bool) -> (f64, f64) {
    if !active {
        return (x, y);
    }
    let dx = x - cx;
    let dy = y - cy;
    (cx + dx * cos_a - dy * sin_a, cy + dx * sin_a + dy * cos_a)
}

fn rotate_commands(cmds: &mut [GlyphOutlineCmd], cx: f64, cy: f64, cos_a: f64, sin_a: f64) {
    for cmd in cmds {
        match cmd {
            GlyphOutlineCmd::MoveTo { x_pt, y_pt } | GlyphOutlineCmd::LineTo { x_pt, y_pt } => {
                (*x_pt, *y_pt) = rotate_point(*x_pt, *y_pt, cx, cy, cos_a, sin_a, true);
            }
            GlyphOutlineCmd::QuadTo { cx_pt, cy_pt, x_pt, y_pt } => {
                (*cx_pt, *cy_pt) = rotate_point(*cx_pt, *cy_pt, cx, cy, cos_a, sin_a, true);
                (*x_pt, *y_pt) = rotate_point(*x_pt, *y_pt, cx, cy, cos_a, sin_a, true);
            }
            GlyphOutlineCmd::CubicTo { c1x_pt, c1y_pt, c2x_pt, c2y_pt, x_pt, y_pt } => {
                (*c1x_pt, *c1y_pt) = rotate_point(*c1x_pt, *c1y_pt, cx, cy, cos_a, sin_a, true);
                (*c2x_pt, *c2y_pt) = rotate_point(*c2x_pt, *c2y_pt, cx, cy, cos_a, sin_a, true);
                (*x_pt, *y_pt) = rotate_point(*x_pt, *y_pt, cx, cy, cos_a, sin_a, true);
            }
            GlyphOutlineCmd::Close => {}
        }
    }
}

#[cfg(test)]
mod cache_tests {
    use super::{GlyphOutlineCmd, outline_ttf_glyph, outline_ttf_glyph_by_gid, outline_visual_rich_text_rotated_with_typography};
    use crate::markup::RichText;
    use crate::metrics::{TrueTypeFont, build_minimal_truetype_font};
    use crate::shaping::{ExportTypography, SystemFontSet, unit_outline_cache_contains};

    fn assert_cmds_close(actual: &[GlyphOutlineCmd], expected: &[GlyphOutlineCmd]) {
        assert_eq!(actual.len(), expected.len());
        for (a, b) in actual.iter().zip(expected.iter()) {
            match (*a, *b) {
                (GlyphOutlineCmd::MoveTo { x_pt: ax, y_pt: ay }, GlyphOutlineCmd::MoveTo { x_pt: bx, y_pt: by })
                | (GlyphOutlineCmd::LineTo { x_pt: ax, y_pt: ay }, GlyphOutlineCmd::LineTo { x_pt: bx, y_pt: by }) => {
                    assert!((ax - bx).abs() <= 1e-11 && (ay - by).abs() <= 1e-11);
                }
                (
                    GlyphOutlineCmd::QuadTo { cx_pt: acx, cy_pt: acy, x_pt: ax, y_pt: ay },
                    GlyphOutlineCmd::QuadTo { cx_pt: bcx, cy_pt: bcy, x_pt: bx, y_pt: by },
                ) => {
                    assert!((acx - bcx).abs() <= 1e-11 && (acy - bcy).abs() <= 1e-11 && (ax - bx).abs() <= 1e-11 && (ay - by).abs() <= 1e-11);
                }
                (
                    GlyphOutlineCmd::CubicTo { c1x_pt: ac1x, c1y_pt: ac1y, c2x_pt: ac2x, c2y_pt: ac2y, x_pt: ax, y_pt: ay },
                    GlyphOutlineCmd::CubicTo { c1x_pt: bc1x, c1y_pt: bc1y, c2x_pt: bc2x, c2y_pt: bc2y, x_pt: bx, y_pt: by },
                ) => {
                    assert!(
                        (ac1x - bc1x).abs() <= 1e-11
                            && (ac1y - bc1y).abs() <= 1e-11
                            && (ac2x - bc2x).abs() <= 1e-11
                            && (ac2y - bc2y).abs() <= 1e-11
                            && (ax - bx).abs() <= 1e-11
                            && (ay - by).abs() <= 1e-11
                    );
                }
                (GlyphOutlineCmd::Close, GlyphOutlineCmd::Close) => {}
                other => panic!("outline command mismatch: {other:?}"),
            }
        }
    }

    #[test]
    fn preferred_ttf_populates_unit_outline_cache_and_rejects_invalid_inputs_before_lookup() {
        let bytes = build_minimal_truetype_font();
        let ttf1 = TrueTypeFont::parse_checked(&bytes).expect("parse ttf1");
        let ttf2 = TrueTypeFont::parse_checked(&bytes).expect("parse ttf2");
        assert_ne!(ttf1.cache_id(), 0);
        assert_ne!(ttf1.cache_id(), ttf2.cache_id(), "each parsed TrueTypeFont must receive a unique monotonic cache_id");

        let gid_a = ttf1.glyph_id('A').expect("gid for A");
        assert!(!unit_outline_cache_contains(ttf1.cache_id(), gid_a));

        // Non-finite origin and non-positive font size must return None without polluting UNIT_OUTLINE_CACHE.
        assert!(outline_ttf_glyph(&ttf1, 'A', f64::NAN, 0.0, 12.0, false).is_none());
        assert!(outline_ttf_glyph(&ttf1, 'A', 0.0, f64::INFINITY, 12.0, false).is_none());
        assert!(outline_ttf_glyph(&ttf1, 'A', 0.0, 0.0, 0.0, false).is_none());
        assert!(outline_ttf_glyph(&ttf1, 'A', 0.0, 0.0, -4.0, false).is_none());
        assert!(!unit_outline_cache_contains(ttf1.cache_id(), gid_a), "invalid inputs must not populate UNIT_OUTLINE_CACHE");

        // Outlining via ExportTypography populates UNIT_OUTLINE_CACHE and matches direct uncached outlining.
        let typo = ExportTypography::with_custom_ttf(&bytes).expect("build custom typography").without_fallbacks();
        let outlined = outline_visual_rich_text_rotated_with_typography(&RichText::plain("AA"), 10.0, 20.0, 14.0, 0.0, &typo, None);
        assert_eq!(outlined.len(), 2);

        let direct = outline_ttf_glyph_by_gid(&ttf1, gid_a, 10.0, 20.0, 14.0, false).expect("direct outline");
        assert_cmds_close(&outlined[0].commands, &direct);

        let cached_italic = outline_ttf_glyph(&ttf1, 'A', 5.0, 30.0, 18.0, true).expect("cached italic outline");
        assert!(unit_outline_cache_contains(ttf1.cache_id(), gid_a), "outline_ttf_glyph must populate UNIT_OUTLINE_CACHE");
        let direct_italic = outline_ttf_glyph_by_gid(&ttf1, gid_a, 5.0, 30.0, 18.0, true).expect("direct italic outline");
        assert_cmds_close(&cached_italic, &direct_italic);

        // SystemFontSet::parsed_face shares face_uid with SystemFontSet::outline_char in UNIT_OUTLINE_CACHE.
        let fonts = SystemFontSet::from_sfnt_bytes(&[("Minimal", &bytes)]);
        let (face_cache_id, face_gid) = {
            let parsed = fonts.parsed_face(0).expect("parsed face");
            (parsed.cache_id(), parsed.glyph_id('B').expect("gid for B"))
        };
        assert!(!unit_outline_cache_contains(face_cache_id, face_gid));
        let fallback_typo = ExportTypography::from_export_faces(&[]).with_fallbacks(fonts, SystemFontSet::cleanroom_only());
        let _ = outline_visual_rich_text_rotated_with_typography(&RichText::plain("B"), 0.0, 0.0, 12.0, 0.0, &fallback_typo, None);
        assert!(unit_outline_cache_contains(face_cache_id, face_gid), "SystemFontSet face_uid must match parsed_face cache_id");
    }
}
