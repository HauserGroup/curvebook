//! Pure-Rust OpenType (`GSUB`/`GPOS`) text run shaping powered by `harfrust`.
//!
//! Caches a `harfrust::Font` (which internally caches parsed OpenType layout tables and charmaps)
//! per [`LoadedFontFace`], splits text into contiguous `(face, direction)` runs, and returns
//! glyph IDs with `GPOS` advances and offsets in `em` units.

use std::sync::Arc;

use harfrust::{ClusterLevel, Direction, Feature, Font as HarfFont, Script, ShapeOptions, ShapePlan, ShapePlanKey, ShaperFont, Tag};

use crate::glyph_paths::{GlyphOutlineCmd, has_cleanroom_vector_outline, materialize_unit_em_outline};
use crate::markup::{SpanSlope, SpanWeight, TextDirection, shape_bidi_runs};
use crate::metrics::{is_combining_mark, is_invisible_ignorable_char, is_shaping_join_control, is_wide_cjk};

use super::layout_ctx::{BoundedFifoCache, ShapePlanCacheKey, TextLayoutContext, with_thread_layout_ctx};
use super::{
    ExportFallbackEvent, ExportTypography, FontBytes, FontFallbackSource, FontFamilyKind, LoadedFontFace, MAX_OUTLINE_CACHE_ENTRIES, OutlineCacheKey,
    ShapeCharCtx, ShapedGlyphRun, SystemFontSet, face_matches_requested_candidate, is_curvebook_symbol_fallback_face, is_explicit_named_font_request,
    is_tabular_numeral_char, record_fallback_event, requested_font_candidates,
};

/// A single OpenType-shaped glyph returned by [`shape_sfnt_run`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct OtShapedGlyph {
    pub gid: u16,
    pub cluster: u32,
    pub x_advance_em: f64,
    pub y_advance_em: f64,
    pub x_offset_em: f64,
    pub y_offset_em: f64,
}

/// Shaping options for an OpenType SFNT run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct OtRunOptions {
    pub direction: TextDirection,
    pub tabular_nums: bool,
    pub kerning: bool,
}

/// Parameters for materializing a shaped glyph outline by `gid`.
#[derive(Clone, Copy)]
pub(crate) struct GidOutlineRequest {
    pub gid: u16,
    pub ch: char,
    pub slope: SpanSlope,
    pub origin_x_pt: f64,
    pub origin_y_pt: f64,
    pub font_size_pt: f64,
}

impl LoadedFontFace {
    /// Lazily build and cache the `harfrust::Font` for this SFNT face (zero-copy over `FontBytes`).
    pub(crate) fn harf_font(&self) -> Option<&HarfFont> {
        self.harf_font
            .get_or_init(|| {
                let index = self.face_index.unwrap_or(0);
                match &self.bytes {
                    FontBytes::Static(slice) => HarfFont::new(*slice, index),
                    FontBytes::Shared(arc) => {
                        let cloned = Arc::clone(arc);
                        let blob: Arc<dyn AsRef<[u8]> + Send + Sync> = cloned;
                        HarfFont::new(blob, index)
                    }
                }
            })
            .as_ref()
    }

    /// Materialize a glyph outline by `gid` using an explicit outline cache (or `UNIT_OUTLINE_CACHE` when `cache` is `None`).
    pub(crate) fn outline_gid_in_cache(
        &self,
        req: GidOutlineRequest,
        cache: Option<&mut BoundedFifoCache<OutlineCacheKey, Option<Arc<[GlyphOutlineCmd]>>, MAX_OUTLINE_CACHE_ENTRIES>>,
    ) -> Option<Vec<GlyphOutlineCmd>> {
        let unit_cmds = match cache {
            Some(c) => TextLayoutContext::cached_unit_em_outline_in(c, req.gid, self)?,
            None => SystemFontSet::cached_unit_em_outline(req.gid, self)?,
        };
        let visible = !req.ch.is_whitespace() && !req.ch.is_control() && !is_invisible_ignorable_char(req.ch);
        if visible && unit_cmds.is_empty() {
            return None;
        }
        let slant = req.slope == SpanSlope::Italic && !self.meta.is_italic;
        materialize_unit_em_outline(&unit_cmds, req.origin_x_pt, req.origin_y_pt, req.font_size_pt, slant)
    }

    /// Unique monotonic cache ID for this loaded SFNT face (`#492` SVG glyph deduplication).
    pub(crate) const fn cache_id(&self) -> u64 {
        self.face_uid
    }

    /// True if `slope` requires synthetic italic slant for this face.
    pub(crate) const fn is_synthetic_slant(&self, slope: SpanSlope) -> bool {
        matches!(slope, SpanSlope::Italic) && !self.meta.is_italic
    }
}

/// Shape a contiguous UTF-8 `text` run against a single SFNT `face` using `harfrust`,
/// reusing `layout_ctx.harf_buf`, `layout_ctx.shape_plans`, and `layout_ctx.ot_glyph_scratch`
/// without allocating on steady-state calls (`CB-1295`).
///
/// Returns `false` if the face cannot be parsed by `harfrust`, shaping fails, the shaper's
/// buffer allocation/work budget was exhausted (`!buf.allocation_successful()`), or a glyph ID
/// exceeds `u16::MAX`.
pub(crate) fn shape_sfnt_run_into(face: &LoadedFontFace, text: &str, opts: OtRunOptions, layout_ctx: &mut TextLayoutContext) -> bool {
    let buf = &mut layout_ctx.harf_buf;
    let shape_plans = &mut layout_ctx.shape_plans;
    let out = &mut layout_ctx.ot_glyph_scratch;
    out.clear();
    if text.is_empty() {
        return true;
    }
    let Some(harf_font) = face.harf_font() else {
        return false;
    };
    let upem = f64::from(harf_font.units_per_em().max(1));

    buf.clear();
    buf.set_cluster_level(ClusterLevel::MonotoneCharacters);
    buf.push_str(text);
    if !buf.allocation_successful() {
        return false;
    }

    let dir = match opts.direction {
        TextDirection::Ltr => Direction::LeftToRight,
        TextDirection::Rtl => Direction::RightToLeft,
    };
    buf.set_direction(dir);
    buf.guess_segment_properties();
    buf.set_direction(dir);

    let kern_feat = Feature::new(Tag::new(b"kern"), u32::from(opts.kerning), ..);
    let tnum_feat = Feature::new(Tag::new(b"tnum"), 1, ..);
    let features: &[Feature] = if opts.tabular_nums { &[kern_feat, tnum_feat] } else { &[kern_feat] };

    let cached_plan = if dir != Direction::Invalid {
        let script = buf.script().filter(|s| *s != Script::UNKNOWN);
        let language = buf.language();
        let key = ShapePlanCacheKey {
            face_uid: face.face_uid,
            script,
            direction: dir,
            language: language.cloned(),
            tabular_nums: opts.tabular_nums,
            kerning: opts.kerning,
        };
        let plan_key = ShapePlanKey::new(harf_font, script, dir).language(language).features(features);
        let hit = shape_plans.get_ref(&key).is_some_and(|plan| plan_key.matches(plan));
        if hit {
            shape_plans.get_ref(&key)
        } else {
            let compiled = ShapePlan::new(harf_font, dir, script, language, features);
            shape_plans.insert_and_get(key, compiled)
        }
    } else {
        None
    };

    let shaper = ShaperFont::new(harf_font);
    if harfrust::shape(&shaper, buf, ShapeOptions::new().plan(cached_plan).features(features)).is_err() || !buf.allocation_successful() {
        return false;
    }

    let infos = buf.glyph_infos();
    let positions = buf.glyph_positions();
    out.reserve(infos.len());
    for (info, pos) in infos.iter().zip(positions.iter()) {
        let Ok(gid) = u16::try_from(info.glyph_id) else {
            out.clear();
            return false;
        };
        out.push(OtShapedGlyph {
            gid,
            cluster: info.cluster,
            x_advance_em: f64::from(pos.x_advance) / upem,
            y_advance_em: f64::from(pos.y_advance) / upem,
            x_offset_em: f64::from(pos.x_offset) / upem,
            y_offset_em: f64::from(pos.y_offset) / upem,
        });
    }
    true
}

/// Look up the source `char` at byte offset `cluster` in `text`.
#[must_use]
pub(crate) fn cluster_char(text: &str, cluster: u32) -> char {
    usize::try_from(cluster).ok().and_then(|byte_idx| text.get(byte_idx..)).and_then(|s| s.chars().next()).unwrap_or('\u{FFFD}')
}

/// Resolve the first face index in `order` covering `ch`, keeping combining marks on
/// `prev_face_idx` when that face also covers the mark so `GPOS` attachment stays intact.
fn resolve_face_idx_in_order(faces: &[Arc<LoadedFontFace>], order: &[usize], ch: char, prev_face_idx: Option<usize>) -> Option<usize> {
    if is_combining_mark(ch)
        && let Some(prev_idx) = prev_face_idx
        && faces.get(prev_idx).and_then(|f| f.lookup_char(ch)).is_some()
    {
        return Some(prev_idx);
    }
    order.iter().find(|&&idx| faces.get(idx).and_then(|f| f.lookup_char(ch)).is_some()).copied()
}

fn is_run_breaking_char(ch: char) -> bool {
    ch == '\t' || ch.is_control() || (is_invisible_ignorable_char(ch) && !is_shaping_join_control(ch))
}

/// Split `segment` into contiguous `(byte_start, byte_end, Option<face_idx>)` sub-runs inside `out`.
fn itemize_sfnt_runs_into(faces: &[Arc<LoadedFontFace>], order: &[usize], segment: &str, out: &mut Vec<(usize, usize, Option<usize>)>) {
    out.clear();
    let mut prev_face: Option<usize> = None;

    for (byte_idx, ch) in segment.char_indices() {
        let char_end = byte_idx + ch.len_utf8();
        let face_idx = if is_shaping_join_control(ch) {
            prev_face
        } else if is_run_breaking_char(ch) {
            prev_face = None;
            None
        } else {
            let resolved = resolve_face_idx_in_order(faces, order, ch, prev_face);
            if !is_combining_mark(ch) {
                prev_face = resolved;
            }
            resolved
        };

        if let Some(last) = out.last_mut()
            && last.2 == face_idx
            && face_idx.is_some()
            && last.1 == byte_idx
        {
            last.1 = char_end;
        } else {
            out.push((byte_idx, char_end, face_idx));
        }
    }
}

/// Accumulator passed into [`shape_text_segment_into`] to avoid extra allocations or >7 args.
pub(super) struct SegmentShapeSink<'a> {
    pub pen_x: &'a mut f64,
    pub y_line: f64,
    pub collect_glyphs: bool,
    pub glyphs: &'a mut Vec<ShapedGlyphRun>,
    pub missing_count: &'a mut usize,
}

impl SystemFontSet {
    /// Shape a single logical line (applying BiDi run splitting when RTL characters are present)
    /// and append positioned glyphs into `sink` and visual text into `visual_text`.
    pub(super) fn shape_plain_line_into(
        &self,
        layout_ctx: &mut TextLayoutContext,
        ctx: &ShapeCharCtx<'_>,
        clean_line: &str,
        direction: TextDirection,
        visual_text: &mut String,
        sink: &mut SegmentShapeSink<'_>,
    ) {
        let needs_bidi = direction == TextDirection::Rtl || crate::markup::contains_rtl_script(clean_line);
        if !needs_bidi {
            if sink.collect_glyphs {
                visual_text.push_str(clean_line);
            }
            self.shape_directed_segment_into(layout_ctx, ctx, clean_line, TextDirection::Ltr, sink);
            return;
        }

        let bidi_runs = shape_bidi_runs(clean_line, direction);
        for bidi_run in bidi_runs {
            if sink.collect_glyphs {
                visual_text.push_str(&bidi_run.text);
            }
            if bidi_run.direction == TextDirection::Rtl
                && !self.faces.is_empty()
                && let Some(logical_slice) = clean_line.get(bidi_run.start_byte..bidi_run.end_byte)
            {
                self.shape_rtl_bidi_run_into(layout_ctx, ctx, logical_slice, &bidi_run.text, sink);
            } else {
                self.shape_directed_segment_into(layout_ctx, ctx, &bidi_run.text, TextDirection::Ltr, sink);
            }
        }
    }

    fn shape_rtl_bidi_run_into(
        &self,
        layout_ctx: &mut TextLayoutContext,
        ctx: &ShapeCharCtx<'_>,
        logical_slice: &str,
        visual_fallback: &str,
        sink: &mut SegmentShapeSink<'_>,
    ) {
        // Shape the whole RTL run with harfrust when a single SFNT face covers every non-control
        // character; otherwise fall back to visual-order shaping so mixed-font runs never invert.
        itemize_sfnt_runs_into(&self.faces, ctx.order, logical_slice, &mut layout_ctx.run_scratch);
        if layout_ctx.run_scratch.len() == 1
            && let Some(&(start, end, Some(face_idx))) = layout_ctx.run_scratch.first()
            && let Some(face) = self.faces.get(face_idx)
            && let Some(slice) = logical_slice.get(start..end)
            && self.try_emit_ot_run(layout_ctx, ctx, face, slice, TextDirection::Rtl, sink)
        {
            return;
        }
        self.shape_directed_segment_into(layout_ctx, ctx, visual_fallback, TextDirection::Ltr, sink);
    }

    /// Shape a visually left-to-right segment (plain LTR line or visually ordered rich span)
    /// using `harfrust` for contiguous SFNT runs and cleanroom fallback for uncovered characters.
    pub(super) fn shape_directed_segment_into(
        &self,
        layout_ctx: &mut TextLayoutContext,
        ctx: &ShapeCharCtx<'_>,
        segment: &str,
        direction: TextDirection,
        sink: &mut SegmentShapeSink<'_>,
    ) {
        if self.faces.is_empty() {
            for ch in segment.chars() {
                self.emit_fallback_char(ctx, ch, sink);
            }
            return;
        }

        itemize_sfnt_runs_into(&self.faces, ctx.order, segment, &mut layout_ctx.run_scratch);
        let run_count = layout_ctx.run_scratch.len();
        for run_idx in 0..run_count {
            let Some(&(start, end, face_opt)) = layout_ctx.run_scratch.get(run_idx) else {
                break;
            };
            let Some(slice) = segment.get(start..end) else {
                continue;
            };
            if let Some(face_idx) = face_opt
                && let Some(face) = self.faces.get(face_idx)
                && self.try_emit_ot_run(layout_ctx, ctx, face, slice, direction, sink)
            {
                continue;
            }
            for ch in slice.chars() {
                self.emit_fallback_char(ctx, ch, sink);
            }
        }
    }

    fn try_emit_ot_run(
        &self,
        layout_ctx: &mut TextLayoutContext,
        ctx: &ShapeCharCtx<'_>,
        face: &LoadedFontFace,
        slice: &str,
        direction: TextDirection,
        sink: &mut SegmentShapeSink<'_>,
    ) -> bool {
        let is_mono = ctx.style.family == FontFamilyKind::UiMono;
        let use_tabular = ctx.style.tabular_nums || ctx.style.family == FontFamilyKind::GridTabular;
        let opts = OtRunOptions { direction, tabular_nums: use_tabular, kerning: !is_mono };
        if !shape_sfnt_run_into(face, slice, opts, layout_ctx) {
            return false;
        }

        for idx in 0..layout_ctx.ot_glyph_scratch.len() {
            let Some(&ot) = layout_ctx.ot_glyph_scratch.get(idx) else {
                break;
            };
            let ch = cluster_char(slice, ot.cluster);
            let adv_em = if is_combining_mark(ch) || is_shaping_join_control(ch) {
                0.0
            } else if is_mono {
                if is_wide_cjk(ch) { ot.x_advance_em.max(ctx.em.mono_cell_em) } else { ctx.em.mono_cell_em }
            } else if use_tabular && is_tabular_numeral_char(ch) {
                ctx.em.tabular_digit_em
            } else {
                ot.x_advance_em
            };

            let x_px = *sink.pen_x + ot.x_offset_em * ctx.glyph_px;
            let y_px = sink.y_line - ot.y_offset_em * ctx.glyph_px;
            let advance_px = adv_em * ctx.glyph_px;
            let glyph_id = if is_shaping_join_control(ch) { None } else { (ot.gid != 0).then_some(ot.gid) };
            let (used_vector_fallback, missing_glyph) = if glyph_id.is_some() || ch.is_whitespace() || is_shaping_join_control(ch) {
                (false, false)
            } else if has_cleanroom_vector_outline(ch) {
                (true, false)
            } else {
                (false, true)
            };
            if missing_glyph {
                *sink.missing_count += 1;
            }
            *sink.pen_x += advance_px;
            if sink.collect_glyphs {
                sink.glyphs.push(ShapedGlyphRun { ch, x_px, y_px, advance_px, glyph_id, used_vector_fallback, missing_glyph });
            }
        }
        true
    }

    fn emit_fallback_char(&self, ctx: &ShapeCharCtx<'_>, ch: char, sink: &mut SegmentShapeSink<'_>) {
        let run = self.shape_single_char(ctx, ch, *sink.pen_x, sink.y_line);
        if run.missing_glyph {
            *sink.missing_count += 1;
        }
        *sink.pen_x += run.advance_px;
        if sink.collect_glyphs {
            sink.glyphs.push(run);
        }
    }
}

/// Span typography attributes passed to [`ExportTypography`] shaping and measurement helpers.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ExportSpanStyle<'a> {
    pub requested_family: Option<&'a str>,
    pub family: FontFamilyKind,
    pub weight: SpanWeight,
    pub slope: SpanSlope,
}

/// Source tier for an SFNT face resolved by [`ExportTypography`] for a contiguous run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExportFaceTier {
    Primary,
    PrimaryNamed(usize),
    NamedRuntimeDir(usize),
    NamedHost(usize),
    PrimarySubstituted,
    RuntimeDir(usize),
    Host(usize),
}

impl ExportTypography {
    /// Resolve the best SFNT face tier covering `ch` (excluding `CurveBook Symbols`), trying any
    /// explicitly requested span font family before falling back to the primary export face
    /// (`CB-1780`) and keeping combining marks on `prev_tier` when that face covers them.
    pub(crate) fn resolve_export_face_tier(&self, style: ExportSpanStyle<'_>, ch: char, prev_tier: Option<ExportFaceTier>) -> Option<ExportFaceTier> {
        let ExportSpanStyle { requested_family, family, weight, slope } = style;
        if is_combining_mark(ch)
            && let Some(tier) = prev_tier
            && self.export_face_for_tier(weight, slope, tier).and_then(|f| f.lookup_char(ch)).is_some()
        {
            return Some(tier);
        }
        if let Some(req) = is_explicit_named_font_request(requested_family) {
            for cand in requested_font_candidates(req) {
                if let Some(primary) = self.primary_loaded_face_ref(weight, slope)
                    && face_matches_requested_candidate(primary, cand)
                    && primary.lookup_char(ch).is_some()
                {
                    return Some(ExportFaceTier::Primary);
                }
                if let Some(idx) = self.resolve_primary_named_face_idx(cand, weight, slope, ch) {
                    return Some(ExportFaceTier::PrimaryNamed(idx));
                }
                if let Some(idx) = self.runtime_dir_fonts().resolve_export_face_idx_matching(cand, family, weight, slope, ch) {
                    return Some(ExportFaceTier::NamedRuntimeDir(idx));
                }
                if let Some(idx) = self.host_fonts().resolve_export_face_idx_matching(cand, family, weight, slope, ch) {
                    return Some(ExportFaceTier::NamedHost(idx));
                }
            }
            if self.lookup_primary_char(weight, slope, ch).is_some() {
                return Some(ExportFaceTier::PrimarySubstituted);
            }
        } else if self.lookup_primary_char(weight, slope, ch).is_some() {
            return Some(ExportFaceTier::Primary);
        }
        if let Some(idx) = self.runtime_dir_fonts().resolve_export_face_idx(family, weight, slope, ch) {
            return Some(ExportFaceTier::RuntimeDir(idx));
        }
        if let Some(idx) = self.host_fonts().resolve_export_face_idx(family, weight, slope, ch) {
            return Some(ExportFaceTier::Host(idx));
        }
        None
    }

    pub(crate) fn export_face_for_tier(&self, weight: SpanWeight, slope: SpanSlope, tier: ExportFaceTier) -> Option<&LoadedFontFace> {
        match tier {
            ExportFaceTier::Primary | ExportFaceTier::PrimarySubstituted => self.primary_loaded_face_ref(weight, slope),
            ExportFaceTier::PrimaryNamed(idx) => self.primary_face_by_idx(idx),
            ExportFaceTier::NamedRuntimeDir(idx) | ExportFaceTier::RuntimeDir(idx) => self.runtime_dir_fonts().face_ref(idx),
            ExportFaceTier::NamedHost(idx) | ExportFaceTier::Host(idx) => self.host_fonts().face_ref(idx),
        }
    }

    /// Measure the horizontal advance width (in `em`) of a single line slice within a rich span
    /// using OpenType shaping for contiguous SFNT runs and cleanroom fallback for uncovered chars.
    pub(crate) fn measure_span_line_em(
        &self,
        style: ExportSpanStyle<'_>,
        line_slice: &str,
        fallbacks: &mut Option<&mut Vec<ExportFallbackEvent>>,
    ) -> f64 {
        with_thread_layout_ctx(|ctx| self.measure_span_line_em_with_ctx(style, line_slice, fallbacks, ctx))
    }

    pub(crate) fn measure_span_line_em_with_ctx(
        &self,
        style: ExportSpanStyle<'_>,
        line_slice: &str,
        fallbacks: &mut Option<&mut Vec<ExportFallbackEvent>>,
        layout_ctx: &mut TextLayoutContext,
    ) -> f64 {
        let stripped;
        let strip_char = |ch: char| ch == '\r' || (is_invisible_ignorable_char(ch) && !is_shaping_join_control(ch));
        let clean_slice = if line_slice.chars().any(strip_char) {
            stripped = line_slice.chars().filter(|&ch| !strip_char(ch)).collect::<String>();
            stripped.as_str()
        } else {
            line_slice
        };
        let mut total_em = 0.0_f64;
        self.itemize_export_runs_into(style, clean_slice, &mut layout_ctx.export_run_scratch);
        let run_count = layout_ctx.export_run_scratch.len();
        for run_idx in 0..run_count {
            let Some(&(start, end, tier_opt)) = layout_ctx.export_run_scratch.get(run_idx) else {
                break;
            };
            let Some(slice) = clean_slice.get(start..end) else {
                continue;
            };
            if let Some(tier) = tier_opt
                && let Some(face) = self.export_face_for_tier(style.weight, style.slope, tier)
                && shape_sfnt_run_into(face, slice, OtRunOptions { direction: TextDirection::Ltr, tabular_nums: false, kerning: true }, layout_ctx)
            {
                self.record_tier_fallback_for_slice(tier, face, style.requested_family, slice, fallbacks);
                for &ot in &layout_ctx.ot_glyph_scratch {
                    let ch = cluster_char(slice, ot.cluster);
                    if !is_combining_mark(ch) && !is_shaping_join_control(ch) {
                        total_em += ot.x_advance_em;
                    }
                }
                continue;
            }
            for ch in slice.chars() {
                total_em += self.measure_single_fallback_char_em(style, ch, fallbacks);
            }
        }
        total_em
    }

    pub(crate) fn itemize_export_runs_into(&self, style: ExportSpanStyle<'_>, text: &str, out: &mut Vec<(usize, usize, Option<ExportFaceTier>)>) {
        out.clear();
        let mut prev_tier: Option<ExportFaceTier> = None;
        for (byte_idx, ch) in text.char_indices() {
            let char_end = byte_idx + ch.len_utf8();
            let tier = if is_shaping_join_control(ch) {
                prev_tier
            } else if ch == '\n' || ch == '\r' || ch == '\t' || is_invisible_ignorable_char(ch) {
                prev_tier = None;
                None
            } else {
                let resolved = self.resolve_export_face_tier(style, ch, prev_tier);
                if !is_combining_mark(ch) {
                    prev_tier = resolved;
                }
                resolved
            };
            if let Some(last) = out.last_mut()
                && last.2 == tier
                && tier.is_some()
                && last.1 == byte_idx
            {
                last.1 = char_end;
            } else {
                out.push((byte_idx, char_end, tier));
            }
        }
    }

    fn tier_fallback_source(&self, tier: ExportFaceTier, face: &LoadedFontFace, requested_family: Option<&str>) -> Option<FontFallbackSource> {
        match tier {
            ExportFaceTier::Primary | ExportFaceTier::PrimaryNamed(_) | ExportFaceTier::NamedRuntimeDir(_) | ExportFaceTier::NamedHost(_) => None,
            ExportFaceTier::PrimarySubstituted => {
                let req = requested_family.map_or("", str::trim);
                Some(FontFallbackSource::HostSystemFont { face_name: format!("{} (requested font '{req}' not found)", face.name) })
            }
            ExportFaceTier::RuntimeDir(_) => Some(if self.has_primary_face() {
                FontFallbackSource::RuntimeFontsDir { face_name: face.name.clone() }
            } else {
                FontFallbackSource::MissingExportFont
            }),
            ExportFaceTier::Host(_) => Some(if self.has_primary_face() {
                FontFallbackSource::HostSystemFont { face_name: face.name.clone() }
            } else {
                FontFallbackSource::MissingExportFont
            }),
        }
    }

    /// Record a fallback event for a single character resolved to `tier` (`CB-1322`), skipping
    /// whitespace, combining marks, and invisible ignorable codepoints and reporting
    /// [`FontFallbackSource::MissingExportFont`] when no primary export face is present.
    pub(crate) fn record_tier_fallback_char(
        &self,
        tier: ExportFaceTier,
        face: &LoadedFontFace,
        requested_family: Option<&str>,
        ch: char,
        fallbacks: &mut Option<&mut Vec<ExportFallbackEvent>>,
    ) {
        if ch.is_whitespace() || is_combining_mark(ch) || is_invisible_ignorable_char(ch) {
            return;
        }
        let Some(events) = fallbacks.as_deref_mut() else {
            return;
        };
        if let Some(source) = self.tier_fallback_source(tier, face, requested_family) {
            record_fallback_event(events, source, ch);
        }
    }

    fn record_tier_fallback_for_slice(
        &self,
        tier: ExportFaceTier,
        face: &LoadedFontFace,
        requested_family: Option<&str>,
        slice: &str,
        fallbacks: &mut Option<&mut Vec<ExportFallbackEvent>>,
    ) {
        let Some(events) = fallbacks.as_deref_mut() else {
            return;
        };
        let Some(source) = self.tier_fallback_source(tier, face, requested_family) else {
            return;
        };
        for ch in slice.chars() {
            if !ch.is_whitespace() && !is_combining_mark(ch) && !is_invisible_ignorable_char(ch) {
                record_fallback_event(events, source.clone(), ch);
            }
        }
    }

    fn measure_single_fallback_char_em(&self, style: ExportSpanStyle<'_>, ch: char, fallbacks: &mut Option<&mut Vec<ExportFallbackEvent>>) -> f64 {
        if matches!(ch, '\n' | '\r') || is_invisible_ignorable_char(ch) || is_combining_mark(ch) {
            return 0.0;
        }
        if ch == '\t' {
            return 4.0 * self.measure_single_fallback_char_em(style, ' ', fallbacks);
        }
        let (adv, source) = self.resolve_advance_em_for_family(style.requested_family, style.family, style.weight, style.slope, ch);
        if let Some(source) = source
            && !ch.is_whitespace()
            && let Some(events) = fallbacks.as_deref_mut()
        {
            let source = if self.has_primary_face() { source } else { FontFallbackSource::MissingExportFont };
            record_fallback_event(events, source, ch);
        }
        adv
    }
}

impl SystemFontSet {
    pub(crate) fn face_ref(&self, idx: usize) -> Option<&LoadedFontFace> {
        self.faces.get(idx).map(Arc::as_ref)
    }

    pub(crate) fn resolve_export_face_idx(&self, family: FontFamilyKind, weight: SpanWeight, slope: SpanSlope, ch: char) -> Option<usize> {
        let order = self.face_order(family, weight, slope);
        for &idx in order {
            let face = self.faces.get(idx)?;
            if is_curvebook_symbol_fallback_face(&face.name, &face.meta.family_name) {
                continue;
            }
            if face.lookup_char(ch).is_some() {
                return Some(idx);
            }
        }
        None
    }

    pub(crate) fn resolve_export_face_idx_matching(
        &self,
        candidate: &str,
        family: FontFamilyKind,
        weight: SpanWeight,
        slope: SpanSlope,
        ch: char,
    ) -> Option<usize> {
        let order = self.face_order(family, weight, slope);
        for &idx in order {
            let face = self.faces.get(idx)?;
            if is_curvebook_symbol_fallback_face(&face.name, &face.meta.family_name) {
                continue;
            }
            if face_matches_requested_candidate(face, candidate) && face.lookup_char(ch).is_some() {
                return Some(idx);
            }
        }
        None
    }

    pub(crate) fn advance_em_matching_family(
        &self,
        candidate: &str,
        family: FontFamilyKind,
        weight: SpanWeight,
        slope: SpanSlope,
        ch: char,
    ) -> Option<(f64, String)> {
        let order = self.face_order(family, weight, slope);
        for &idx in order {
            let face = self.faces.get(idx)?;
            if is_curvebook_symbol_fallback_face(&face.name, &face.meta.family_name) {
                continue;
            }
            if face_matches_requested_candidate(face, candidate)
                && let Some((_, adv)) = face.lookup_char(ch)
            {
                return Some((adv, face.name.clone()));
            }
        }
        None
    }
}

#[cfg(test)]
#[path = "ot_shape_tests.rs"]
mod tests;
