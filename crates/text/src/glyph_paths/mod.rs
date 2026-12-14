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
use ttf::outline_ttf_glyph_cached_by_gid;
pub(crate) use ttf::{materialize_unit_em_outline, outline_ttf_glyph_unit_em_by_gid};

use std::borrow::Cow;

use curvebook_palette::Rgba8;
use serde::{Deserialize, Serialize};

use crate::markup::{RichSpan, RichText, SpanSlope, SpanWeight};
use crate::metrics::{
    TrueTypeFont, char_advance_em_with_font, core14_advance_em, effective_span_scale, is_combining_mark, reorder_rich_text_bidi, rich_contains_rtl,
    script_baseline_offset_pt, symbol_override_advance_em,
};
use crate::shaping::{ExportFallbackEvent, ExportTypography, FontFallbackSource, FontFamilyKind, SystemFontSet, record_fallback_event};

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

/// Position [`RichText`] runs starting at `(origin_x_pt, origin_y_pt)` using caller-supplied
/// [`SystemFontSet`] faces for SFNT outlining and script fallback.
#[must_use]
pub fn outline_rich_text_with_fonts(
    rich: &RichText,
    origin_x_pt: f64,
    origin_y_pt: f64,
    font_size_pt: f64,
    fonts: &SystemFontSet,
) -> Vec<PositionedGlyphOutline> {
    outline_rich_text_rotated_with_fonts(rich, origin_x_pt, origin_y_pt, font_size_pt, 0.0, fonts)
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
    let visual: Cow<'_, RichText> = if rich_contains_rtl(rich) { Cow::Owned(reorder_rich_text_bidi(rich)) } else { Cow::Borrowed(rich) };
    outline_visual_rich_text_rotated_with_typography(&visual, origin_x_pt, origin_y_pt, font_size_pt, angle_deg, typography, fallbacks)
}

/// Position [`RichText`] runs rotated by `angle_deg` using `fonts` for SFNT glyph outlining
/// and non-Latin script fallback, applying BiDi visual reordering automatically.
#[must_use]
pub fn outline_rich_text_rotated_with_fonts(
    rich: &RichText,
    origin_x_pt: f64,
    origin_y_pt: f64,
    font_size_pt: f64,
    angle_deg: f64,
    fonts: &SystemFontSet,
) -> Vec<PositionedGlyphOutline> {
    let visual: Cow<'_, RichText> = if rich_contains_rtl(rich) { Cow::Owned(reorder_rich_text_bidi(rich)) } else { Cow::Borrowed(rich) };
    outline_visual_rich_text_rotated_with_fonts(&visual, origin_x_pt, origin_y_pt, font_size_pt, angle_deg, fonts)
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
    let mut resolver = ExportTypographyResolver { typography, fallbacks };
    outline_visual_rich_text_rotated_inner(rich, origin_x_pt, origin_y_pt, font_size_pt, angle_deg, &mut resolver)
}

/// Position an already visually ordered [`RichText`] rotated by `angle_deg` using `fonts`
/// without re-running BiDi.
#[must_use]
pub fn outline_visual_rich_text_rotated_with_fonts(
    rich: &RichText,
    origin_x_pt: f64,
    origin_y_pt: f64,
    font_size_pt: f64,
    angle_deg: f64,
    fonts: &SystemFontSet,
) -> Vec<PositionedGlyphOutline> {
    outline_visual_rich_text_rotated_with_fonts_and_ttf(rich, origin_x_pt, origin_y_pt, font_size_pt, angle_deg, fonts, None)
}

/// Position an already visually ordered [`RichText`] rotated by `angle_deg`, preferring
/// `preferred_ttf` first (when supplied), then `fonts` primary tiers, `fonts` host faces,
/// and cleanroom vector strokes as the last resort without re-running BiDi.
#[must_use]
pub fn outline_visual_rich_text_rotated_with_fonts_and_ttf(
    rich: &RichText,
    origin_x_pt: f64,
    origin_y_pt: f64,
    font_size_pt: f64,
    angle_deg: f64,
    fonts: &SystemFontSet,
    preferred_ttf: Option<&TrueTypeFont<'_>>,
) -> Vec<PositionedGlyphOutline> {
    let mut resolver = LegacyFontsResolver { fonts, preferred_ttf };
    outline_visual_rich_text_rotated_inner(rich, origin_x_pt, origin_y_pt, font_size_pt, angle_deg, &mut resolver)
}

trait GlyphOutlineResolver {
    fn resolve_combining_mark(
        &mut self,
        ch: char,
        placement: GlyphPlacement,
        span: &RichSpan,
        last_base: Option<&mut BaseGlyphPlacement>,
    ) -> (Vec<GlyphOutlineCmd>, f64, f64);

    fn resolve_whitespace_advance_em(&self, ch: char, weight: SpanWeight, slope: SpanSlope, family: FontFamilyKind) -> f64;

    fn build_glyph_commands(&mut self, ch: char, placement: GlyphPlacement, weight: SpanWeight, slope: SpanSlope) -> (Vec<GlyphOutlineCmd>, f64);
}

fn outline_visual_rich_text_rotated_inner<R: GlyphOutlineResolver>(
    rich: &RichText,
    origin_x_pt: f64,
    origin_y_pt: f64,
    font_size_pt: f64,
    angle_deg: f64,
    resolver: &mut R,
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
    let line_step = base_size * 1.20;
    let mut last_base: Option<BaseGlyphPlacement> = None;

    for span in &rich.spans {
        let span_scale = effective_span_scale(span);
        let glyph_size = base_size * span_scale;
        let y_offset = script_baseline_offset_pt(span.script, base_size);
        let family = font_family_for_span(span);

        for ch in span.text.chars() {
            if ch == '\n' {
                let (gx, gy) = rotate_point(pen_x, line_y + y_offset, origin_x_pt, origin_y_pt, cos_a, sin_a, rotate_active);
                out.push(PositionedGlyphOutline {
                    codepoint: ch,
                    origin_x_pt: gx,
                    origin_y_pt: gy,
                    advance_x_pt: 0.0,
                    color: span.color,
                    commands: Vec::new(),
                });
                pen_x = origin_x_pt;
                line_y += line_step;
                last_base = None;
                continue;
            }
            if ch == '\r' || crate::metrics::is_invisible_ignorable_char(ch) {
                let (gx, gy) = rotate_point(pen_x, line_y + y_offset, origin_x_pt, origin_y_pt, cos_a, sin_a, rotate_active);
                out.push(PositionedGlyphOutline {
                    codepoint: ch,
                    origin_x_pt: gx,
                    origin_y_pt: gy,
                    advance_x_pt: 0.0,
                    color: span.color,
                    commands: Vec::new(),
                });
                continue;
            }

            let glyph_origin_y = line_y + y_offset;
            let placement = GlyphPlacement { pen_x, origin_y: glyph_origin_y, size_pt: glyph_size, family };
            if is_combining_mark(ch) {
                let (mut commands, anchor_x, anchor_y) = resolver.resolve_combining_mark(ch, placement, span, last_base.as_mut());
                if rotate_active && !commands.is_empty() {
                    rotate_commands(&mut commands, origin_x_pt, origin_y_pt, cos_a, sin_a);
                }
                let (rot_x, rot_y) = rotate_point(anchor_x, anchor_y, origin_x_pt, origin_y_pt, cos_a, sin_a, rotate_active);
                out.push(PositionedGlyphOutline {
                    codepoint: ch,
                    origin_x_pt: rot_x,
                    origin_y_pt: rot_y,
                    advance_x_pt: 0.0,
                    color: span.color,
                    commands,
                });
                continue;
            }

            let (mut commands, adv_em) = if ch.is_whitespace() {
                last_base = None;
                let adv_em = resolver.resolve_whitespace_advance_em(ch, span.weight, span.slope, family);
                (Vec::new(), adv_em)
            } else {
                let (cmds, adv_em) = resolver.build_glyph_commands(ch, placement, span.weight, span.slope);
                last_base = Some(BaseGlyphPlacement {
                    pen_x,
                    origin_y: glyph_origin_y,
                    glyph_size,
                    adv_em: adv_em.max(0.22),
                    tall_top: is_tall_base(ch),
                    above_stack: 0,
                    below_stack: 0,
                });
                (cmds, adv_em)
            };
            let advance = glyph_size * adv_em;
            if span.underline && advance > 0.0 {
                let uy0 = glyph_origin_y + glyph_size * 0.12;
                let uy1 = glyph_origin_y + glyph_size * 0.18;
                commands.push(GlyphOutlineCmd::MoveTo { x_pt: pen_x, y_pt: uy0 });
                commands.push(GlyphOutlineCmd::LineTo { x_pt: pen_x + advance, y_pt: uy0 });
                commands.push(GlyphOutlineCmd::LineTo { x_pt: pen_x + advance, y_pt: uy1 });
                commands.push(GlyphOutlineCmd::LineTo { x_pt: pen_x, y_pt: uy1 });
                commands.push(GlyphOutlineCmd::Close);
            }

            if rotate_active && !commands.is_empty() {
                rotate_commands(&mut commands, origin_x_pt, origin_y_pt, cos_a, sin_a);
            }
            let (rot_x, rot_y) = rotate_point(pen_x, glyph_origin_y, origin_x_pt, origin_y_pt, cos_a, sin_a, rotate_active);

            out.push(PositionedGlyphOutline {
                codepoint: ch,
                origin_x_pt: rot_x,
                origin_y_pt: rot_y,
                advance_x_pt: advance,
                color: span.color,
                commands,
            });
            pen_x += advance;
        }
    }
    out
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

struct ExportTypographyResolver<'a, 'b> {
    typography: &'a ExportTypography,
    fallbacks: Option<&'b mut Vec<ExportFallbackEvent>>,
}

impl GlyphOutlineResolver for ExportTypographyResolver<'_, '_> {
    fn resolve_combining_mark(
        &mut self,
        ch: char,
        placement: GlyphPlacement,
        span: &RichSpan,
        last_base: Option<&mut BaseGlyphPlacement>,
    ) -> (Vec<GlyphOutlineCmd>, f64, f64) {
        let (cr_x, cr_y, cr_size, cr_adv, y_shift) = combining_mark_cleanroom_placement(ch, placement, last_base);
        if let Some((cmds, _)) =
            self.typography.outline_primary_char(span.weight, span.slope, ch, placement.pen_x, placement.origin_y, placement.size_pt)
            && !cmds.is_empty()
        {
            return (cmds, placement.pen_x, placement.origin_y);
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
        if let Some((cmds, _, face_name)) = self.typography.runtime_dir_fonts().outline_char_with_face_name(req) {
            if let Some(events) = self.fallbacks.as_deref_mut() {
                record_fallback_event(events, FontFallbackSource::RuntimeFontsDir { face_name }, ch);
            }
            return (cmds, placement.pen_x, placement.origin_y);
        }
        if let Some((cmds, _, face_name)) = self.typography.host_fonts().outline_char_with_face_name(req) {
            if let Some(events) = self.fallbacks.as_deref_mut() {
                record_fallback_event(events, FontFallbackSource::HostSystemFont { face_name }, ch);
            }
            return (cmds, placement.pen_x, placement.origin_y);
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
        (cmds, cr_x, cr_y)
    }

    fn resolve_whitespace_advance_em(&self, ch: char, weight: SpanWeight, slope: SpanSlope, family: FontFamilyKind) -> f64 {
        if ch == '\t' {
            return 4.0 * self.resolve_whitespace_advance_em(' ', weight, slope, family);
        }
        self.typography.resolve_advance_em(family, weight, slope, ch).0
    }

    fn build_glyph_commands(&mut self, ch: char, placement: GlyphPlacement, weight: SpanWeight, slope: SpanSlope) -> (Vec<GlyphOutlineCmd>, f64) {
        if let Some((cmds, face_adv_em)) =
            self.typography.outline_primary_char(weight, slope, ch, placement.pen_x, placement.origin_y, placement.size_pt)
        {
            let adv_em = symbol_override_advance_em(ch).unwrap_or(face_adv_em);
            return (cmds, adv_em);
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
        if let Some((cmds, face_adv_em, face_name)) = self.typography.runtime_dir_fonts().outline_char_with_face_name(req) {
            if let Some(events) = self.fallbacks.as_deref_mut() {
                record_fallback_event(events, FontFallbackSource::RuntimeFontsDir { face_name }, ch);
            }
            let adv_em = symbol_override_advance_em(ch).unwrap_or(face_adv_em);
            return (cmds, adv_em);
        }
        if let Some((cmds, face_adv_em, face_name)) = self.typography.host_fonts().outline_char_with_face_name(req) {
            if let Some(events) = self.fallbacks.as_deref_mut() {
                record_fallback_event(events, FontFallbackSource::HostSystemFont { face_name }, ch);
            }
            let adv_em = symbol_override_advance_em(ch).unwrap_or(face_adv_em);
            return (cmds, adv_em);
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
        (cmds, adv_em)
    }
}

struct LegacyFontsResolver<'a, 'b> {
    fonts: &'a SystemFontSet,
    preferred_ttf: Option<&'a TrueTypeFont<'b>>,
}

impl GlyphOutlineResolver for LegacyFontsResolver<'_, '_> {
    fn resolve_combining_mark(
        &mut self,
        ch: char,
        placement: GlyphPlacement,
        span: &RichSpan,
        last_base: Option<&mut BaseGlyphPlacement>,
    ) -> (Vec<GlyphOutlineCmd>, f64, f64) {
        let (cr_x, cr_y, cr_size, cr_adv, y_shift) = combining_mark_cleanroom_placement(ch, placement, last_base);
        if let Some(ttf) = self.preferred_ttf
            && let Some(gid) = ttf.glyph_id(ch)
            && let Some(cmds) =
                outline_ttf_glyph_cached_by_gid(ttf, gid, placement.pen_x, placement.origin_y, placement.size_pt, span.slope == SpanSlope::Italic)
            && !cmds.is_empty()
        {
            return (cmds, placement.pen_x, placement.origin_y);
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
        if let Some((cmds, _)) = self.fonts.outline_char(req, true) {
            return (cmds, placement.pen_x, placement.origin_y);
        }
        if let Some((cmds, _)) = self.fonts.outline_char(req, false) {
            return (cmds, placement.pen_x, placement.origin_y);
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
        (cmds, cr_x, cr_y)
    }

    fn resolve_whitespace_advance_em(&self, ch: char, weight: SpanWeight, slope: SpanSlope, family: FontFamilyKind) -> f64 {
        if ch == '\t' {
            return 4.0 * self.resolve_whitespace_advance_em(' ', weight, slope, family);
        }
        if let Some(ttf) = self.preferred_ttf
            && let Some(adv) = ttf.advance_em(ch)
        {
            return adv;
        }
        if let Some(adv) = self.fonts.advance_em(family, weight, slope, ch) {
            return adv;
        }
        core14_advance_em(ch, weight, slope)
    }

    fn build_glyph_commands(&mut self, ch: char, placement: GlyphPlacement, weight: SpanWeight, slope: SpanSlope) -> (Vec<GlyphOutlineCmd>, f64) {
        if let Some(ttf) = self.preferred_ttf
            && let Some(gid) = ttf.glyph_id(ch)
            && let Some(cmds) =
                outline_ttf_glyph_cached_by_gid(ttf, gid, placement.pen_x, placement.origin_y, placement.size_pt, slope == SpanSlope::Italic)
            && (!cmds.is_empty() || ch.is_control())
        {
            let adv_em = ttf.advance_em_for_gid(gid).unwrap_or_else(|| core14_advance_em(ch, weight, slope));
            return (cmds, adv_em);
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
        if let Some((cmds, adv_em)) = self.fonts.outline_char(req, true) {
            return (cmds, adv_em);
        }
        if let Some((cmds, adv_em)) = self.fonts.outline_char(req, false) {
            return (cmds, adv_em);
        }
        let adv_em = char_advance_em_with_font(ch, weight, slope, self.preferred_ttf);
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
        (cmds, adv_em)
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

fn font_family_for_span(span: &RichSpan) -> FontFamilyKind {
    let Some(raw) = span.font_family.as_deref() else {
        return FontFamilyKind::UiSans;
    };
    let lower = raw.to_ascii_lowercase();
    if lower.contains("mono") || lower.contains("courier") || lower.contains("consola") || lower.contains("menlo") || lower.contains("monaco") {
        FontFamilyKind::UiMono
    } else if lower.contains("sans") {
        FontFamilyKind::UiSans
    } else if lower.contains("serif") || lower.contains("times") || lower.contains("georgia") || lower.contains("cambria") {
        FontFamilyKind::ScientificSerif
    } else {
        FontFamilyKind::UiSans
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
    use super::{GlyphOutlineCmd, outline_ttf_glyph, outline_ttf_glyph_by_gid, outline_visual_rich_text_rotated_with_fonts_and_ttf};
    use crate::markup::RichText;
    use crate::metrics::{TrueTypeFont, build_minimal_truetype_font};
    use crate::shaping::{SystemFontSet, unit_outline_cache_contains};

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

        // Outlining via preferred_ttf populates UNIT_OUTLINE_CACHE and matches direct uncached outlining.
        let cleanroom = SystemFontSet::cleanroom_only();
        let outlined = outline_visual_rich_text_rotated_with_fonts_and_ttf(&RichText::plain("AA"), 10.0, 20.0, 14.0, 0.0, &cleanroom, Some(&ttf1));
        assert_eq!(outlined.len(), 2);
        assert!(unit_outline_cache_contains(ttf1.cache_id(), gid_a), "preferred_ttf outline must populate UNIT_OUTLINE_CACHE");

        let direct = outline_ttf_glyph_by_gid(&ttf1, gid_a, 10.0, 20.0, 14.0, false).expect("direct outline");
        assert_cmds_close(&outlined[0].commands, &direct);

        let cached_italic = outline_ttf_glyph(&ttf1, 'A', 5.0, 30.0, 18.0, true).expect("cached italic outline");
        let direct_italic = outline_ttf_glyph_by_gid(&ttf1, gid_a, 5.0, 30.0, 18.0, true).expect("direct italic outline");
        assert_cmds_close(&cached_italic, &direct_italic);

        // SystemFontSet::parsed_face shares face_uid with SystemFontSet::outline_char in UNIT_OUTLINE_CACHE.
        let fonts = SystemFontSet::from_sfnt_bytes(&[("Minimal", &bytes)]);
        let parsed = fonts.parsed_face(0).expect("parsed face");
        let face_gid = parsed.glyph_id('B').expect("gid for B");
        assert!(!unit_outline_cache_contains(parsed.cache_id(), face_gid));
        let _ = outline_visual_rich_text_rotated_with_fonts_and_ttf(&RichText::plain("B"), 0.0, 0.0, 12.0, 0.0, &fonts, None);
        assert!(unit_outline_cache_contains(parsed.cache_id(), face_gid), "SystemFontSet face_uid must match parsed_face cache_id");
    }
}
