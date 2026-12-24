//! Proportional UI, tabular-numeral grid, and multi-script text shaping (`R10.9`).
//!
//! Provides the `L2` [`TextMeasurer`] boundary shared by desktop and headless text
//! pipelines alongside [`SystemFontSet`], a zero-bundled-font runtime measurer supporting
//! `CURVEBOOK_FONTS_DIR` overrides, host SFNT/TTF/TTC discovery, and cleanroom Core-14 /
//! vector-outline fallbacks (`--no-default-features` safe).

mod export_typography;
mod host_fonts;
mod layout_ctx;
pub(crate) mod ot_shape;

pub use export_typography::{ExportFallbackEvent, ExportTypography, FontFallbackSource, MAX_FALLBACK_SAMPLE_CHARS, record_fallback_event};
pub(crate) use export_typography::{
    face_matches_requested_candidate, is_curvebook_symbol_fallback_face, is_explicit_named_font_request, requested_font_candidates,
};
use host_fonts::{cached_host_system_faces, load_faces_from_dir};
pub use layout_ctx::TextLayoutContext;
pub(crate) use layout_ctx::{BoundedFifoCache, with_thread_layout_ctx};
use ot_shape::SegmentShapeSink;

use curvebook_math::SafeClamp;
use std::borrow::Cow;
use std::cell::RefCell;
use std::sync::{Arc, OnceLock};

use read_fonts::{CollectionRef, FontData, FontRead, FontRef, TTCHeader};
use serde::{Deserialize, Serialize};

use crate::BUNDLED_FONTS;
use crate::glyph_paths::{GlyphOutlineCmd, has_cleanroom_vector_outline, materialize_unit_em_outline, outline_ttf_glyph_unit_em_by_gid};
use crate::markup::{RichText, SpanSlope, SpanWeight, TextDirection, parse_markup};
use crate::metrics::{
    RICH_TEXT_LINE_HEIGHT_MULT, SfntFaceMeta, TrueTypeFaceHeader, TrueTypeFont, core14_advance_em, effective_span_scale,
    font_ref_has_vector_outlines, infer_base_direction, infer_text_direction, inspect_sfnt_face_meta, is_combining_mark, is_invisible_ignorable_char,
    is_wide_cjk, next_font_cache_id, reorder_rich_text_bidi_with_direction, rich_contains_rtl, script_baseline_offset_pt, split_rich_text_lines,
};

const BASE_UI_DPI: f64 = 96.0;
const MAX_LOGICAL_SIZE_PX: f64 = 10_000.0;
const MAX_NON_ASCII_CHAR_CACHE_ENTRIES: usize = 512;
pub(super) const MAX_OUTLINE_CACHE_ENTRIES: usize = 2_048;

/// Semantic UI and scientific typography family categories (`R10.9`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum FontFamilyKind {
    /// Mixed-case proportional sans-serif for menus, buttons, tabs, labels, and dialogs.
    #[default]
    UiSans,
    /// Fixed-width monospace for formulas, code, logs, and shortcut badges.
    UiMono,
    /// Proportional text with uniform tabular numeral/punctuation advances (`0`–`9`, `.`, `,`, `-`, `+`, `E`, `e`).
    GridTabular,
    /// Proportional serif for mathematical notation and publication captions.
    ScientificSerif,
}

impl FontFamilyKind {
    const ALL: [Self; 4] = [Self::UiSans, Self::UiMono, Self::GridTabular, Self::ScientificSerif];

    /// Classify a font family or face name string into a canonical [`FontFamilyKind`].
    #[must_use]
    pub fn from_family_name(name: &str) -> Self {
        let lower = name.to_ascii_lowercase();
        if lower.contains("mono") || lower.contains("courier") || lower.contains("consola") || lower.contains("menlo") || lower.contains("monaco") {
            Self::UiMono
        } else if lower.contains("sans") {
            Self::UiSans
        } else if lower.contains("serif")
            || lower.contains("times")
            || lower.contains("new york")
            || lower.contains("newyork")
            || lower.contains("georgia")
            || lower.contains("cambria")
        {
            Self::ScientificSerif
        } else if lower.contains("tabular") || lower.contains("grid") {
            Self::GridTabular
        } else {
            Self::UiSans
        }
    }

    const fn index(self) -> usize {
        match self {
            Self::UiSans => 0,
            Self::UiMono => 1,
            Self::GridTabular => 2,
            Self::ScientificSerif => 3,
        }
    }
}

/// Style descriptor for proportional UI and grid text measurement and line shaping.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UiTextStyle {
    pub family: FontFamilyKind,
    pub size_px: f32,
    pub weight: SpanWeight,
    pub slope: SpanSlope,
    pub tabular_nums: bool,
    pub rich: bool,
}

impl UiTextStyle {
    /// Construct a regular upright style for `family` at logical `size_px`.
    #[must_use]
    pub const fn new(family: FontFamilyKind, size_px: f32) -> Self {
        Self {
            family,
            size_px,
            weight: SpanWeight::Regular,
            slope: SpanSlope::Upright,
            tabular_nums: matches!(family, FontFamilyKind::GridTabular),
            rich: false,
        }
    }

    /// Construct a proportional sans-serif UI style at logical `size_px`.
    #[must_use]
    pub const fn ui_sans(size_px: f32) -> Self {
        Self::new(FontFamilyKind::UiSans, size_px)
    }

    /// Construct a fixed-width monospace UI style at logical `size_px`.
    #[must_use]
    pub const fn ui_mono(size_px: f32) -> Self {
        Self::new(FontFamilyKind::UiMono, size_px)
    }

    /// Construct a tabular-numeral grid style at logical `size_px`.
    #[must_use]
    pub const fn grid_tabular(size_px: f32) -> Self {
        Self::new(FontFamilyKind::GridTabular, size_px)
    }

    /// Construct a serif style at logical `size_px`.
    #[must_use]
    pub const fn scientific_serif(size_px: f32) -> Self {
        Self::new(FontFamilyKind::ScientificSerif, size_px)
    }

    /// Return a copy with `weight` set.
    #[must_use]
    pub const fn with_weight(mut self, weight: SpanWeight) -> Self {
        self.weight = weight;
        self
    }

    /// Return a copy with `slope` set.
    #[must_use]
    pub const fn with_slope(mut self, slope: SpanSlope) -> Self {
        self.slope = slope;
        self
    }

    /// Return a copy with `tabular_nums` set.
    #[must_use]
    pub const fn with_tabular_nums(mut self, tabular_nums: bool) -> Self {
        self.tabular_nums = tabular_nums;
        self
    }

    /// Return a copy with `rich` markup parsing enabled or disabled.
    #[must_use]
    pub const fn with_rich(mut self, rich: bool) -> Self {
        self.rich = rich;
        self
    }
}

impl Default for UiTextStyle {
    fn default() -> Self {
        Self::ui_sans(13.0)
    }
}

/// Measured typographic bounds in physical pixels (`px`).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct MeasuredTextMetrics {
    pub width_px: f64,
    pub ascent_px: f64,
    pub descent_px: f64,
    pub line_height_px: f64,
}

impl MeasuredTextMetrics {
    /// Total typographic box height (`ascent_px + descent_px`).
    #[must_use]
    pub const fn height_px(self) -> f64 {
        self.ascent_px + self.descent_px
    }
}

/// A single visually positioned glyph emitted by [`TextMeasurer::shape_line`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ShapedGlyphRun {
    pub ch: char,
    pub x_px: f64,
    pub y_px: f64,
    pub advance_px: f64,
    pub glyph_id: Option<u16>,
    pub used_vector_fallback: bool,
    pub missing_glyph: bool,
}

/// Complete visually ordered line and glyph-coverage telemetry produced by [`TextMeasurer::shape_line`].
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ShapedTextLine {
    pub visual_text: String,
    pub direction: TextDirection,
    pub metrics: MeasuredTextMetrics,
    pub glyphs: Vec<ShapedGlyphRun>,
    pub missing_glyph_count: usize,
}

/// Host-abstracted proportional/tabular text measurement and shaping trait (`L2`).
pub trait TextMeasurer {
    /// Measure bounding metrics in physical pixels at `dpi` (`96` = `1.0x`, `144` = `1.5x`, `192` = `2.0x`, `288` = `3.0x`).
    fn measure(&self, style: &UiTextStyle, text: &str, dpi: u16) -> MeasuredTextMetrics;

    /// Shape `text` into visually ordered glyphs with coverage tracking (`glyph_id`, `used_vector_fallback`, `missing_glyph`).
    fn shape_line(&self, style: &UiTextStyle, text: &str, dpi: u16) -> ShapedTextLine;
}

impl<T: TextMeasurer + ?Sized> TextMeasurer for &T {
    fn measure(&self, style: &UiTextStyle, text: &str, dpi: u16) -> MeasuredTextMetrics {
        (*self).measure(style, text, dpi)
    }

    fn shape_line(&self, style: &UiTextStyle, text: &str, dpi: u16) -> ShapedTextLine {
        (*self).shape_line(style, text, dpi)
    }
}

impl<T: TextMeasurer + ?Sized> TextMeasurer for Box<T> {
    fn measure(&self, style: &UiTextStyle, text: &str, dpi: u16) -> MeasuredTextMetrics {
        (**self).measure(style, text, dpi)
    }

    fn shape_line(&self, style: &UiTextStyle, text: &str, dpi: u16) -> ShapedTextLine {
        (**self).shape_line(style, text, dpi)
    }
}

impl<T: TextMeasurer + ?Sized> TextMeasurer for Arc<T> {
    fn measure(&self, style: &UiTextStyle, text: &str, dpi: u16) -> MeasuredTextMetrics {
        (**self).measure(style, text, dpi)
    }

    fn shape_line(&self, style: &UiTextStyle, text: &str, dpi: u16) -> ShapedTextLine {
        (**self).shape_line(style, text, dpi)
    }
}

#[derive(Debug, Clone)]
pub(super) enum FontBytes {
    Static(&'static [u8]),
    Shared(Arc<Vec<u8>>),
}

impl FontBytes {
    fn as_slice(&self) -> &[u8] {
        match self {
            Self::Static(bytes) => bytes,
            Self::Shared(arc) => arc.as_slice(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum FontSourceTier {
    HostScriptFallback,
    HostPrimary,
    Bundled,
    EnvOverride,
}

type AsciiGlyphLut = [Option<(u16, f64)>; 128];

pub(super) struct LoadedFontFace {
    pub(super) face_uid: u64,
    pub(super) name: String,
    pub(super) bytes: FontBytes,
    pub(super) sfnt_offset: usize,
    pub(super) face_index: Option<u32>,
    pub(super) header: TrueTypeFaceHeader,
    pub(super) ascii_lut: OnceLock<Box<AsciiGlyphLut>>,
    pub(super) harf_font: OnceLock<Option<harfrust::Font>>,
    pub(super) source_tier: FontSourceTier,
    pub(super) family_kind: FontFamilyKind,
    pub(super) meta: SfntFaceMeta,
    pub(super) ascent_em: f64,
    pub(super) descent_em: f64,
    pub(super) line_gap_em: f64,
    pub(super) tabular_digit_em: f64,
    pub(super) mono_cell_em: f64,
    pub(super) is_script_fallback: bool,
}

impl std::fmt::Debug for LoadedFontFace {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoadedFontFace")
            .field("name", &self.name)
            .field("sfnt_offset", &self.sfnt_offset)
            .field("face_index", &self.face_index)
            .field("source_tier", &self.source_tier)
            .field("family_kind", &self.family_kind)
            .field("meta", &self.meta)
            .finish_non_exhaustive()
    }
}

impl LoadedFontFace {
    fn parsed(&self) -> Option<TrueTypeFont<'_>> {
        let slice = self.bytes.as_slice();
        let font_ref = match self.face_index {
            Some(index) => FontRef::from_index(slice, index).ok()?,
            None => FontRef::new(slice).ok()?,
        };
        Some(TrueTypeFont::from_font_ref_with_header(font_ref, self.header, self.face_uid))
    }

    pub(super) fn lookup_char(&self, ch: char) -> Option<(u16, f64)> {
        let code = ch as u32;
        if let Some(idx) = usize::try_from(code).ok().filter(|&i| i < 128) {
            let lut = self.ascii_lut.get_or_init(|| self.parsed().map_or_else(|| Box::new([None; 128]), |ttf| ttf.build_ascii_lut()));
            return lut.get(idx).copied().flatten();
        }
        let key = (self.face_uid, ch);
        if let Some(cached) = NON_ASCII_CHAR_CACHE.with(|cell| cell.borrow().get(key)) {
            return cached;
        }
        let resolved = self.parsed().and_then(|ttf| {
            let gid = ttf.glyph_id(ch)?;
            let adv_em = ttf.advance_em_for_gid(gid)?;
            Some((gid, adv_em))
        });
        NON_ASCII_CHAR_CACHE.with(|cell| {
            cell.borrow_mut().insert(key, resolved);
        });
        resolved
    }

    pub(super) fn outline_char(&self, ch: char, slope: SpanSlope, origin_x_pt: f64, origin_y_pt: f64, font_size_pt: f64) -> Option<OutlinedSfntChar> {
        let (gid, face_adv_em) = self.lookup_char(ch)?;
        let unit_cmds = SystemFontSet::cached_unit_em_outline(gid, self)?;
        let visible = !ch.is_whitespace() && !ch.is_control() && !is_invisible_ignorable_char(ch);
        if visible && unit_cmds.is_empty() {
            return None;
        }
        let slant = slope == SpanSlope::Italic && !self.meta.is_italic;
        let cmds = materialize_unit_em_outline(&unit_cmds, origin_x_pt, origin_y_pt, font_size_pt, slant)?;
        let adv_em = if is_combining_mark(ch) || is_invisible_ignorable_char(ch) || ch.is_control() { 0.0 } else { face_adv_em };
        Some(OutlinedSfntChar { commands: cmds, advance_em: adv_em, font_cache_id: self.face_uid, glyph_id: gid, synthetic_slant: slant })
    }
}

pub(super) type OutlineCacheKey = (u64, u16);

type NonAsciiCharCache = BoundedFifoCache<(u64, char), Option<(u16, f64)>, MAX_NON_ASCII_CHAR_CACHE_ENTRIES>;
type OutlineCache = BoundedFifoCache<OutlineCacheKey, Option<Arc<[GlyphOutlineCmd]>>, MAX_OUTLINE_CACHE_ENTRIES>;

thread_local! {
    static NON_ASCII_CHAR_CACHE: RefCell<NonAsciiCharCache> = RefCell::new(NonAsciiCharCache::default());
    static UNIT_OUTLINE_CACHE: RefCell<OutlineCache> = RefCell::new(OutlineCache::default());
}

pub(crate) fn cached_unit_em_outline_for_ttf(ttf: &TrueTypeFont<'_>, gid: u16) -> Option<Arc<[GlyphOutlineCmd]>> {
    let font_uid = ttf.cache_id();
    if font_uid != 0 {
        let key = (font_uid, gid);
        if let Some(hit) = UNIT_OUTLINE_CACHE.with(|cell| cell.borrow().get(key)) {
            return hit;
        }
        let unit = outline_ttf_glyph_unit_em_by_gid(ttf, gid);
        UNIT_OUTLINE_CACHE.with(|cell| {
            cell.borrow_mut().insert(key, unit.clone());
        });
        return unit;
    }
    outline_ttf_glyph_unit_em_by_gid(ttf, gid)
}

#[cfg(test)]
pub(crate) fn unit_outline_cache_contains(font_uid: u64, gid: u16) -> bool {
    UNIT_OUTLINE_CACHE.with(|cell| cell.borrow().contains_key(&(font_uid, gid)))
}

/// System/environment SFNT font collection implementing [`TextMeasurer`] without bundled font binaries.
///
/// Discovers fonts in priority order:
/// 1. Runtime `CURVEBOOK_FONTS_DIR` override (`fonts/manifest.txt`, `manifest.txt`, or font files)
/// 2. Optional compile-time `BUNDLED_FONTS` when the `bundled-fonts` feature is enabled
/// 3. Host OS SFNT/TTF/TTC fonts
/// 4. Deterministic cleanroom Core-14 metrics and `glyph_paths` vector outlines
#[derive(Debug, Clone)]
pub struct SystemFontSet {
    faces: Vec<Arc<LoadedFontFace>>,
    orders: [Vec<usize>; 16],
}

impl Default for SystemFontSet {
    fn default() -> Self {
        Self::from_env_and_system()
    }
}

impl SystemFontSet {
    /// Construct a [`SystemFontSet`] using runtime `CURVEBOOK_FONTS_DIR`, optional `BUNDLED_FONTS`,
    /// and host OS system fonts.
    #[must_use]
    pub fn new() -> Self {
        Self::from_env_and_system()
    }

    /// Return a cached process-wide [`SystemFontSet`] constructed via [`Self::from_env_and_system`].
    #[must_use]
    pub fn global() -> &'static Self {
        static GLOBAL: OnceLock<SystemFontSet> = OnceLock::new();
        GLOBAL.get_or_init(Self::from_env_and_system)
    }

    /// Construct a [`SystemFontSet`] from `CURVEBOOK_FONTS_DIR` (if set), optional `BUNDLED_FONTS`,
    /// and cached host OS system fonts.
    #[must_use]
    pub fn from_env_and_system() -> Self {
        let mut faces = Vec::new();
        if let Some(env_dir) = std::env::var_os("CURVEBOOK_FONTS_DIR").filter(|v| !v.is_empty()) {
            load_faces_from_dir(std::path::Path::new(&env_dir), FontSourceTier::EnvOverride, &mut faces);
        }
        append_bundled_faces(&mut faces);
        faces.extend(cached_host_system_faces().iter().cloned());
        Self::from_loaded(faces)
    }

    /// Construct a [`SystemFontSet`] loading SFNT/TTF/TTC faces solely from `dir` (without host OS fallback).
    #[must_use]
    pub fn from_fonts_dir(dir: &std::path::Path) -> Self {
        let mut faces = Vec::new();
        load_faces_from_dir(dir, FontSourceTier::EnvOverride, &mut faces);
        Self::from_loaded(faces)
    }

    /// Construct a [`SystemFontSet`] from caller-supplied in-memory SFNT/TTF/TTC buffers.
    #[must_use]
    pub fn from_sfnt_bytes(entries: &[(&str, &[u8])]) -> Self {
        let mut faces = Vec::new();
        for &(name, bytes) in entries {
            let shared = FontBytes::Shared(Arc::new(bytes.to_vec()));
            append_faces_from_bytes(name, &shared, FontSourceTier::EnvOverride, false, &mut faces);
        }
        Self::from_loaded(faces)
    }

    /// Construct a [`SystemFontSet`] from caller-supplied in-memory SFNT/TTF/TTC buffers
    /// tagged at the host OS primary tier (below `CURVEBOOK_FONTS_DIR` and bundled faces,
    /// ahead of the built-in single-stroke vector outlines).
    #[must_use]
    pub fn from_host_sfnt_bytes(entries: &[(&str, &[u8])]) -> Self {
        let mut faces = Vec::new();
        for &(name, bytes) in entries {
            let shared = FontBytes::Shared(Arc::new(bytes.to_vec()));
            append_faces_from_bytes(name, &shared, FontSourceTier::HostPrimary, false, &mut faces);
        }
        Self::from_loaded(faces)
    }

    /// Construct a [`SystemFontSet`] with zero SFNT faces (deterministic Core-14 + vector outlines only).
    #[must_use]
    pub const fn cleanroom_only() -> Self {
        const EMPTY: [Vec<usize>; 16] = [const { Vec::new() }; 16];
        Self { faces: Vec::new(), orders: EMPTY }
    }

    /// Construct a [`SystemFontSet`] containing only fonts from runtime `CURVEBOOK_FONTS_DIR` (if set).
    #[must_use]
    pub(crate) fn from_runtime_env_dir() -> Self {
        let mut faces = Vec::new();
        if let Some(env_dir) = std::env::var_os("CURVEBOOK_FONTS_DIR").filter(|v| !v.is_empty()) {
            load_faces_from_dir(std::path::Path::new(&env_dir), FontSourceTier::EnvOverride, &mut faces);
        }
        Self::from_loaded(faces)
    }

    /// Construct a [`SystemFontSet`] containing only cached host OS system fonts.
    #[must_use]
    pub(crate) fn from_host_system() -> Self {
        Self::from_loaded(cached_host_system_faces().clone())
    }

    fn from_loaded(faces: Vec<Arc<LoadedFontFace>>) -> Self {
        let orders = build_face_order_table(&faces);
        Self { faces, orders }
    }

    /// Total number of loaded SFNT font faces.
    #[must_use]
    pub fn face_count(&self) -> usize {
        self.faces.len()
    }

    /// Returns `true` when at least one valid SFNT font face is loaded.
    #[must_use]
    pub fn has_sfnt_faces(&self) -> bool {
        !self.faces.is_empty()
    }

    /// Names or paths of loaded SFNT font faces in registration order.
    #[must_use]
    pub fn face_names(&self) -> Vec<&str> {
        self.faces.iter().map(|f| f.name.as_str()).collect()
    }

    /// Return the raw SFNT buffer and sub-font byte offset for `face_idx`.
    #[must_use]
    pub fn face_bytes(&self, face_idx: usize) -> Option<(&[u8], usize)> {
        let face = self.faces.get(face_idx)?;
        Some((face.bytes.as_slice(), face.sfnt_offset))
    }

    /// Parse face `face_idx` as a zero-copy [`TrueTypeFont`] reader.
    #[must_use]
    pub fn parsed_face(&self, face_idx: usize) -> Option<TrueTypeFont<'_>> {
        self.faces.get(face_idx)?.parsed()
    }

    /// Resolve the preferred loaded face index and non-zero SFNT glyph ID for `ch` under `style`.
    #[must_use]
    pub fn resolve_face_for_char(&self, style: &UiTextStyle, ch: char) -> Option<(usize, u16)> {
        let order = self.face_order(style.family, style.weight, style.slope);
        for &idx in order {
            if let Some((gid, _)) = self.faces.get(idx).and_then(|f| f.lookup_char(ch)) {
                return Some((idx, gid));
            }
        }
        None
    }

    /// Measure `text` in physical pixels using a caller-owned [`TextLayoutContext`] scratch arena.
    #[must_use]
    pub fn measure_with_ctx(&self, ctx: &mut TextLayoutContext, style: &UiTextStyle, text: &str, dpi: u16) -> MeasuredTextMetrics {
        self.shape_internal(ctx, style, text, dpi, None, false).metrics
    }

    /// Shape `text` into visually ordered glyphs using a caller-owned [`TextLayoutContext`] scratch arena.
    #[must_use]
    pub fn shape_line_with_ctx(&self, ctx: &mut TextLayoutContext, style: &UiTextStyle, text: &str, dpi: u16) -> ShapedTextLine {
        self.shape_internal(ctx, style, text, dpi, None, true)
    }

    /// Shape `text` with an explicit [`TextDirection`] override using a caller-owned [`TextLayoutContext`].
    #[must_use]
    pub fn shape_line_with_direction_and_ctx(
        &self,
        ctx: &mut TextLayoutContext,
        style: &UiTextStyle,
        text: &str,
        dpi: u16,
        direction: Option<TextDirection>,
    ) -> ShapedTextLine {
        self.shape_internal(ctx, style, text, dpi, direction, true)
    }

    /// Shape `text` using an explicit [`TextDirection`] override (`None` infers direction from strong characters).
    #[must_use]
    pub fn shape_line_with_direction(&self, style: &UiTextStyle, text: &str, dpi: u16, direction: Option<TextDirection>) -> ShapedTextLine {
        with_thread_layout_ctx(|ctx| self.shape_internal(ctx, style, text, dpi, direction, true))
    }

    fn cached_unit_em_outline(gid: u16, face: &LoadedFontFace) -> Option<Arc<[GlyphOutlineCmd]>> {
        if face.face_uid != 0 {
            let key = (face.face_uid, gid);
            if let Some(hit) = UNIT_OUTLINE_CACHE.with(|cell| cell.borrow().get(key)) {
                return hit;
            }
            let unit = face.parsed().and_then(|ttf| outline_ttf_glyph_unit_em_by_gid(&ttf, gid));
            UNIT_OUTLINE_CACHE.with(|cell| {
                cell.borrow_mut().insert(key, unit.clone());
            });
            return unit;
        }
        face.parsed().and_then(|ttf| outline_ttf_glyph_unit_em_by_gid(&ttf, gid))
    }

    pub(crate) fn outline_char_with_face_name(&self, req: CharOutlineRequest) -> Option<(OutlinedSfntChar, String)> {
        let CharOutlineRequest { family, weight, slope, ch, origin_x_pt, origin_y_pt, font_size_pt } = req;
        let order = self.face_order(family, weight, slope);
        for &idx in order {
            let face = self.faces.get(idx)?;
            if is_curvebook_symbol_fallback_face(&face.name, &face.meta.family_name) {
                continue;
            }
            if let Some(outlined) = face.outline_char(ch, slope, origin_x_pt, origin_y_pt, font_size_pt) {
                return Some((outlined, face.name.clone()));
            }
        }
        None
    }

    pub(crate) fn advance_em_with_face_name(&self, family: FontFamilyKind, weight: SpanWeight, slope: SpanSlope, ch: char) -> Option<(f64, String)> {
        let order = self.face_order(family, weight, slope);
        for &idx in order {
            let face = self.faces.get(idx)?;
            if is_curvebook_symbol_fallback_face(&face.name, &face.meta.family_name) {
                continue;
            }
            if let Some((_, adv)) = face.lookup_char(ch) {
                return Some((adv, face.name.clone()));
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

    fn face_order(&self, family: FontFamilyKind, weight: SpanWeight, slope: SpanSlope) -> &[usize] {
        let slot = style_slot_index(family, weight, slope);
        self.orders.get(slot).map_or(&[], Vec::as_slice)
    }

    fn primary_metrics_em(&self, family: FontFamilyKind, weight: SpanWeight, slope: SpanSlope) -> LineEmMetrics {
        if let Some(&first_idx) = self.face_order(family, weight, slope).first()
            && let Some(face) = self.faces.get(first_idx)
        {
            return LineEmMetrics {
                ascent_em: face.ascent_em,
                descent_em: face.descent_em,
                line_gap_em: face.line_gap_em,
                tabular_digit_em: face.tabular_digit_em,
                mono_cell_em: face.mono_cell_em,
            };
        }
        LineEmMetrics::cleanroom_default()
    }

    fn shape_internal(
        &self,
        layout_ctx: &mut TextLayoutContext,
        style: &UiTextStyle,
        text: &str,
        dpi: u16,
        dir_override: Option<TextDirection>,
        collect_glyphs: bool,
    ) -> ShapedTextLine {
        let eff_px = effective_size_px(style.size_px, dpi);
        let fallback_dir = dir_override.unwrap_or_else(|| infer_text_direction(text));
        if eff_px <= 0.0 {
            return ShapedTextLine { direction: fallback_dir, ..Default::default() };
        }

        let em = self.primary_metrics_em(style.family, style.weight, style.slope);
        let base_ascent = em.ascent_em * eff_px;
        let base_descent = em.descent_em * eff_px;
        let base_line_height = ((em.ascent_em + em.descent_em + em.line_gap_em).max(RICH_TEXT_LINE_HEIGHT_MULT)) * eff_px;

        if text.is_empty() {
            return ShapedTextLine {
                visual_text: String::new(),
                direction: fallback_dir,
                metrics: MeasuredTextMetrics { width_px: 0.0, ascent_px: base_ascent, descent_px: base_descent, line_height_px: base_line_height },
                glyphs: Vec::new(),
                missing_glyph_count: 0,
            };
        }

        let params = ShapeRunParams { eff_px, em, collect_glyphs };
        if style.rich {
            self.shape_rich_text(layout_ctx, style, text, params, dir_override)
        } else {
            self.shape_plain_text(layout_ctx, style, text, params, fallback_dir)
        }
    }

    fn shape_plain_text(
        &self,
        layout_ctx: &mut TextLayoutContext,
        style: &UiTextStyle,
        text: &str,
        params: ShapeRunParams,
        direction: TextDirection,
    ) -> ShapedTextLine {
        let ShapeRunParams { eff_px, em, collect_glyphs } = params;
        let base_ascent = em.ascent_em * eff_px;
        let base_descent = em.descent_em * eff_px;
        let line_height = ((em.ascent_em + em.descent_em + em.line_gap_em).max(RICH_TEXT_LINE_HEIGHT_MULT)) * eff_px;

        let mut visual_text = if collect_glyphs { String::with_capacity(text.len()) } else { String::new() };
        let mut glyphs = if collect_glyphs { Vec::with_capacity(text.len()) } else { Vec::new() };
        let mut max_width = 0.0_f64;
        let mut prev_pen_x = 0.0_f64;
        let mut missing_count = 0usize;
        let mut line_count = 0usize;
        let order = self.face_order(style.family, style.weight, style.slope);

        for (line_idx, raw_line) in text.split('\n').enumerate() {
            line_count = line_idx + 1;
            let cleaned_owned;
            let clean_line = if raw_line.contains('\r') {
                cleaned_owned = raw_line.replace('\r', "");
                cleaned_owned.as_str()
            } else {
                raw_line
            };
            if line_idx > 0 && collect_glyphs {
                visual_text.push('\n');
                let prev_y = ((line_idx - 1) as f64) * line_height;
                glyphs.push(ShapedGlyphRun {
                    ch: '\n',
                    x_px: prev_pen_x,
                    y_px: prev_y,
                    advance_px: 0.0,
                    glyph_id: None,
                    used_vector_fallback: false,
                    missing_glyph: false,
                });
            }
            let y_line = (line_idx as f64) * line_height;
            let mut pen_x = 0.0_f64;
            let shape_ctx = ShapeCharCtx { style, weight: style.weight, slope: style.slope, glyph_px: eff_px, em, order };
            let mut sink = SegmentShapeSink { pen_x: &mut pen_x, y_line, collect_glyphs, glyphs: &mut glyphs, missing_count: &mut missing_count };
            self.shape_plain_line_into(layout_ctx, &shape_ctx, clean_line, direction, &mut visual_text, &mut sink);
            prev_pen_x = pen_x;
            max_width = max_width.max(pen_x);
        }

        let extra_lines = line_count.saturating_sub(1) as f64;
        ShapedTextLine {
            visual_text,
            direction,
            metrics: MeasuredTextMetrics {
                width_px: max_width,
                ascent_px: base_ascent,
                descent_px: base_descent + extra_lines * line_height,
                line_height_px: line_height,
            },
            glyphs,
            missing_glyph_count: missing_count,
        }
    }

    fn shape_rich_text(
        &self,
        layout_ctx: &mut TextLayoutContext,
        style: &UiTextStyle,
        text: &str,
        params: ShapeRunParams,
        dir_override: Option<TextDirection>,
    ) -> ShapedTextLine {
        let ShapeRunParams { eff_px, em, collect_glyphs } = params;
        let parsed = apply_style_to_rich(parse_markup(text), style);
        let direction = dir_override.unwrap_or_else(|| infer_base_direction(&parsed));
        let lines = split_rich_text_lines(&parsed);
        let base_ascent = em.ascent_em * eff_px;
        let base_descent = em.descent_em * eff_px;
        let base_line_height = ((em.ascent_em + em.descent_em + em.line_gap_em).max(RICH_TEXT_LINE_HEIGHT_MULT)) * eff_px;

        if lines.is_empty() {
            return ShapedTextLine {
                visual_text: String::new(),
                direction,
                metrics: MeasuredTextMetrics { width_px: 0.0, ascent_px: base_ascent, descent_px: base_descent, line_height_px: base_line_height },
                glyphs: Vec::new(),
                missing_glyph_count: 0,
            };
        }

        let (max_ascent, max_descent) = compute_rich_vertical_bounds(&lines, eff_px, em, base_ascent, base_descent);
        let line_height = base_line_height.max(max_ascent + max_descent);

        let mut visual_text = if collect_glyphs { String::with_capacity(text.len()) } else { String::new() };
        let mut glyphs = if collect_glyphs { Vec::with_capacity(text.len()) } else { Vec::new() };
        let mut max_width = 0.0_f64;
        let mut prev_pen_x = 0.0_f64;
        let mut missing_count = 0usize;

        for (line_idx, raw_line) in lines.iter().enumerate() {
            if line_idx > 0 && collect_glyphs {
                visual_text.push('\n');
                let prev_y = ((line_idx - 1) as f64) * line_height;
                glyphs.push(ShapedGlyphRun {
                    ch: '\n',
                    x_px: prev_pen_x,
                    y_px: prev_y,
                    advance_px: 0.0,
                    glyph_id: None,
                    used_vector_fallback: false,
                    missing_glyph: false,
                });
            }
            let visual_line = reorder_rich_line(raw_line, direction);
            let mut pen_x = 0.0_f64;
            let y_line = (line_idx as f64) * line_height;
            for span in &visual_line.spans {
                let glyph_px = eff_px * effective_span_scale(span);
                let y_span = y_line + script_baseline_offset_pt(span.script, eff_px);
                let order = self.face_order(style.family, span.weight, span.slope);
                let shape_ctx = ShapeCharCtx { style, weight: span.weight, slope: span.slope, glyph_px, em, order };
                if collect_glyphs {
                    visual_text.push_str(&span.text);
                }
                let mut sink =
                    SegmentShapeSink { pen_x: &mut pen_x, y_line: y_span, collect_glyphs, glyphs: &mut glyphs, missing_count: &mut missing_count };
                self.shape_directed_segment_into(layout_ctx, &shape_ctx, &span.text, TextDirection::Ltr, &mut sink);
            }
            prev_pen_x = pen_x;
            max_width = max_width.max(pen_x);
        }

        let extra_lines = lines.len().saturating_sub(1) as f64;
        ShapedTextLine {
            visual_text,
            direction,
            metrics: MeasuredTextMetrics {
                width_px: max_width,
                ascent_px: max_ascent,
                descent_px: max_descent + extra_lines * line_height,
                line_height_px: line_height,
            },
            glyphs,
            missing_glyph_count: missing_count,
        }
    }

    pub(super) fn shape_single_char(&self, ctx: &ShapeCharCtx<'_>, ch: char, x_px: f64, y_px: f64) -> ShapedGlyphRun {
        let ShapeCharCtx { style, weight, slope, glyph_px, em, order } = *ctx;
        if ch == '\t' {
            let space_run = self.shape_single_char(ctx, ' ', x_px, y_px);
            return ShapedGlyphRun {
                ch: '\t',
                x_px,
                y_px,
                advance_px: 4.0 * space_run.advance_px,
                glyph_id: None,
                used_vector_fallback: false,
                missing_glyph: false,
            };
        }
        if ch.is_control() || is_invisible_ignorable_char(ch) {
            return ShapedGlyphRun { ch, x_px, y_px, advance_px: 0.0, glyph_id: None, used_vector_fallback: false, missing_glyph: false };
        }

        let mut matched_gid = None;
        let mut sfnt_adv_em = None;
        for &idx in order {
            if let Some((gid, adv_em)) = self.faces.get(idx).and_then(|f| f.lookup_char(ch)) {
                matched_gid = Some(gid);
                sfnt_adv_em = Some(adv_em);
                break;
            }
        }

        let adv_em = compute_styled_advance_em(style, weight, slope, ch, sfnt_adv_em, em);
        let (used_vector_fallback, missing_glyph) = if matched_gid.is_some() || ch.is_whitespace() {
            (false, false)
        } else if has_cleanroom_vector_outline(ch) {
            (true, false)
        } else {
            (false, true)
        };

        ShapedGlyphRun { ch, x_px, y_px, advance_px: adv_em * glyph_px, glyph_id: matched_gid, used_vector_fallback, missing_glyph }
    }
}

impl TextMeasurer for SystemFontSet {
    fn measure(&self, style: &UiTextStyle, text: &str, dpi: u16) -> MeasuredTextMetrics {
        with_thread_layout_ctx(|ctx| self.shape_internal(ctx, style, text, dpi, None, false).metrics)
    }

    fn shape_line(&self, style: &UiTextStyle, text: &str, dpi: u16) -> ShapedTextLine {
        with_thread_layout_ctx(|ctx| self.shape_internal(ctx, style, text, dpi, None, true))
    }
}

/// Outlined SFNT glyph commands paired with advance width and font/glyph identity for deduplication.
pub(crate) struct OutlinedSfntChar {
    pub commands: Vec<GlyphOutlineCmd>,
    pub advance_em: f64,
    pub font_cache_id: u64,
    pub glyph_id: u16,
    pub synthetic_slant: bool,
}

/// Parameters for outlining a single character with [`SystemFontSet`].
#[derive(Clone, Copy)]
pub(crate) struct CharOutlineRequest {
    pub family: FontFamilyKind,
    pub weight: SpanWeight,
    pub slope: SpanSlope,
    pub ch: char,
    pub origin_x_pt: f64,
    pub origin_y_pt: f64,
    pub font_size_pt: f64,
}

#[derive(Clone, Copy)]
struct ShapeRunParams {
    eff_px: f64,
    em: LineEmMetrics,
    collect_glyphs: bool,
}

#[derive(Clone, Copy)]
pub(super) struct ShapeCharCtx<'a> {
    pub(super) style: &'a UiTextStyle,
    pub(super) weight: SpanWeight,
    pub(super) slope: SpanSlope,
    pub(super) glyph_px: f64,
    pub(super) em: LineEmMetrics,
    pub(super) order: &'a [usize],
}

#[derive(Debug, Clone, Copy)]
pub(super) struct LineEmMetrics {
    pub(super) ascent_em: f64,
    pub(super) descent_em: f64,
    pub(super) line_gap_em: f64,
    pub(super) tabular_digit_em: f64,
    pub(super) mono_cell_em: f64,
}

impl LineEmMetrics {
    const fn cleanroom_default() -> Self {
        Self { ascent_em: 0.80, descent_em: 0.20, line_gap_em: 0.20, tabular_digit_em: 0.556, mono_cell_em: 0.600 }
    }
}

const fn style_slot_index(family: FontFamilyKind, weight: SpanWeight, slope: SpanSlope) -> usize {
    let w = match weight {
        SpanWeight::Regular => 0,
        SpanWeight::Bold => 1,
    };
    let s = match slope {
        SpanSlope::Upright => 0,
        SpanSlope::Italic => 1,
    };
    family.index() * 4 + w * 2 + s
}

fn build_face_order_table(faces: &[Arc<LoadedFontFace>]) -> [Vec<usize>; 16] {
    let mut table = [const { Vec::new() }; 16];
    for family in FontFamilyKind::ALL {
        for weight in [SpanWeight::Regular, SpanWeight::Bold] {
            for slope in [SpanSlope::Upright, SpanSlope::Italic] {
                let mut scored: Vec<(i32, usize)> =
                    faces.iter().enumerate().map(|(idx, face)| (score_face(face, family, weight, slope), idx)).collect();
                scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
                let slot = style_slot_index(family, weight, slope);
                if let Some(target) = table.get_mut(slot) {
                    *target = scored.into_iter().map(|(_, idx)| idx).collect();
                }
            }
        }
    }
    table
}

fn effective_size_px(size_px: f32, dpi: u16) -> f64 {
    let raw = f64::from(size_px);
    if !raw.is_finite() || raw <= 0.0 {
        return 0.0;
    }
    let clamped_px = raw.min(MAX_LOGICAL_SIZE_PX);
    let eff_dpi = if dpi == 0 { BASE_UI_DPI } else { f64::from(dpi) };
    clamped_px * (eff_dpi / BASE_UI_DPI)
}

fn compute_styled_advance_em(
    style: &UiTextStyle,
    weight: SpanWeight,
    slope: SpanSlope,
    ch: char,
    sfnt_adv_em: Option<f64>,
    em: LineEmMetrics,
) -> f64 {
    if is_combining_mark(ch) {
        return 0.0;
    }
    let natural = sfnt_adv_em.unwrap_or_else(|| core14_advance_em(ch, weight, slope));
    if style.family == FontFamilyKind::UiMono {
        return if is_wide_cjk(ch) { natural.max(em.mono_cell_em) } else { em.mono_cell_em };
    }
    let use_tabular = style.tabular_nums || style.family == FontFamilyKind::GridTabular;
    if use_tabular && is_tabular_numeral_char(ch) {
        return em.tabular_digit_em;
    }
    natural
}

pub(super) const fn is_tabular_numeral_char(ch: char) -> bool {
    matches!(ch, '0'..='9' | '.' | ',' | '-' | '+' | 'E' | 'e' | '\u{2212}')
}

fn apply_style_to_rich(mut rich: RichText, style: &UiTextStyle) -> RichText {
    if style.weight == SpanWeight::Bold || style.slope == SpanSlope::Italic {
        for span in &mut rich.spans {
            if style.weight == SpanWeight::Bold {
                span.weight = SpanWeight::Bold;
            }
            if style.slope == SpanSlope::Italic {
                span.slope = SpanSlope::Italic;
            }
        }
    }
    rich
}

fn reorder_rich_line<'a>(line: &'a RichText, direction: TextDirection) -> Cow<'a, RichText> {
    if direction == TextDirection::Rtl || rich_contains_rtl(line) {
        Cow::Owned(reorder_rich_text_bidi_with_direction(line, direction))
    } else {
        Cow::Borrowed(line)
    }
}

fn compute_rich_vertical_bounds(lines: &[RichText], eff_px: f64, em: LineEmMetrics, base_ascent: f64, base_descent: f64) -> (f64, f64) {
    let mut max_ascent = base_ascent;
    let mut max_descent = base_descent;
    for line in lines {
        for span in &line.spans {
            if span.text.is_empty() {
                continue;
            }
            let glyph_px = eff_px * effective_span_scale(span);
            let y_offset = script_baseline_offset_pt(span.script, eff_px);
            max_ascent = max_ascent.max(-y_offset + em.ascent_em * glyph_px);
            max_descent = max_descent.max(y_offset + em.descent_em * glyph_px);
        }
    }
    (max_ascent, max_descent)
}

fn score_face(face: &LoadedFontFace, family: FontFamilyKind, weight: SpanWeight, slope: SpanSlope) -> i32 {
    let mut score = match face.source_tier {
        FontSourceTier::EnvOverride => 1000,
        FontSourceTier::Bundled => 500,
        FontSourceTier::HostPrimary => 100,
        FontSourceTier::HostScriptFallback => 0,
    };

    score += match (family, face.family_kind) {
        (FontFamilyKind::UiMono, FontFamilyKind::UiMono) => 60,
        (FontFamilyKind::ScientificSerif, FontFamilyKind::ScientificSerif) => 60,
        (FontFamilyKind::GridTabular, FontFamilyKind::GridTabular) => 65,
        (FontFamilyKind::GridTabular, FontFamilyKind::UiSans) => 60,
        (FontFamilyKind::UiSans, FontFamilyKind::UiSans | FontFamilyKind::GridTabular) => 60,
        (FontFamilyKind::UiMono, _) if face.meta.is_fixed_pitch => 50,
        (FontFamilyKind::ScientificSerif, _) if face.meta.is_serif => 50,
        (FontFamilyKind::UiSans | FontFamilyKind::GridTabular, _) if !face.meta.is_fixed_pitch && !face.meta.is_serif => 40,
        _ => 0,
    };

    if face.meta.is_bold == (weight == SpanWeight::Bold) {
        score += 20;
    }
    if face.meta.is_italic == (slope == SpanSlope::Italic) {
        score += 20;
    }
    if !face.meta.is_variable {
        score += 5;
    }
    if !face.is_script_fallback {
        score += 10;
    }
    score
}

fn classify_face_family(name: &str, meta: &SfntFaceMeta) -> FontFamilyKind {
    if meta.is_fixed_pitch {
        return FontFamilyKind::UiMono;
    }
    let combined = format!("{name} {}", meta.family_name);
    match FontFamilyKind::from_family_name(&combined) {
        FontFamilyKind::UiSans if meta.is_serif => FontFamilyKind::ScientificSerif,
        other => other,
    }
}

fn compute_tabular_digit_em(ttf: &TrueTypeFont<'_>) -> f64 {
    let mut max_w = 0.0_f64;
    let mut any = false;
    for d in '0'..='9' {
        if let Some(adv) = ttf.advance_em(d)
            && adv.is_finite()
            && adv > 0.0
        {
            max_w = max_w.max(adv);
            any = true;
        }
    }
    if any { max_w.clamp_or_lo(0.42, 0.80) } else { 0.556 }
}

fn compute_mono_cell_em(ttf: &TrueTypeFont<'_>) -> f64 {
    ttf.advance_em('0').or_else(|| ttf.advance_em('M')).or_else(|| ttf.advance_em(' ')).filter(|w| w.is_finite() && *w > 0.0).unwrap_or(0.600)
}

pub(super) fn build_loaded_face(
    name: &str,
    bytes: &FontBytes,
    sfnt_offset: usize,
    face_index: Option<u32>,
    font_ref: FontRef<'_>,
    source_tier: FontSourceTier,
    is_script_fallback: bool,
) -> Option<Arc<LoadedFontFace>> {
    if !font_ref_has_vector_outlines(&font_ref) {
        return None;
    }
    let ttf = TrueTypeFont::from_font_ref(font_ref).ok()?;
    let upem = f64::from(ttf.units_per_em().max(1));
    let ascent_em = (f64::from(ttf.ascent()) / upem).clamp_or_lo(0.5, 1.25);
    let descent_em = (-f64::from(ttf.descent()) / upem).clamp_or_lo(0.1, 0.65);
    let line_gap_em = (f64::from(ttf.line_gap()) / upem).clamp_or_lo(0.0, 0.50);
    let meta = inspect_sfnt_face_meta(ttf.font_ref(), name);
    let family_kind = classify_face_family(name, &meta);
    let tabular_digit_em = compute_tabular_digit_em(&ttf);
    let mono_cell_em = compute_mono_cell_em(&ttf);
    let face_name = if sfnt_offset == 0 { name.to_owned() } else { format!("{name}@{sfnt_offset}") };
    let header = ttf.header();
    Some(Arc::new(LoadedFontFace {
        face_uid: next_font_cache_id(),
        name: face_name,
        bytes: bytes.clone(),
        sfnt_offset,
        face_index,
        header,
        ascii_lut: OnceLock::new(),
        harf_font: OnceLock::new(),
        source_tier,
        family_kind,
        meta,
        ascent_em,
        descent_em,
        line_gap_em,
        tabular_digit_em,
        mono_cell_em,
        is_script_fallback,
    }))
}

pub(super) fn append_faces_from_bytes(
    name: &str,
    bytes: &FontBytes,
    source_tier: FontSourceTier,
    is_script_fallback: bool,
    out: &mut Vec<Arc<LoadedFontFace>>,
) {
    let slice = bytes.as_slice();
    if let (Ok(collection), Ok(ttc)) = (CollectionRef::new(slice), TTCHeader::read(FontData::new(slice))) {
        for (idx, off_be) in ttc.table_directory_offsets().iter().enumerate().take(64) {
            let Some(sfnt_offset) = usize::try_from(off_be.get()).ok() else {
                break;
            };
            let Some(idx_u32) = u32::try_from(idx).ok() else {
                break;
            };
            let Ok(font_ref) = collection.get(idx_u32) else {
                continue;
            };
            if let Some(face) = build_loaded_face(name, bytes, sfnt_offset, Some(idx_u32), font_ref, source_tier, is_script_fallback) {
                out.push(face);
            }
        }
        return;
    }
    if let Ok(font_ref) = FontRef::new(slice)
        && let Some(face) = build_loaded_face(name, bytes, 0, None, font_ref, source_tier, is_script_fallback)
    {
        out.push(face);
    }
}

fn append_bundled_faces(out: &mut Vec<Arc<LoadedFontFace>>) {
    if !cfg!(feature = "bundled-fonts") {
        return;
    }
    for &(name, bytes) in BUNDLED_FONTS {
        if !name.is_empty() && !bytes.is_empty() {
            append_faces_from_bytes(name, &FontBytes::Static(bytes), FontSourceTier::Bundled, false, out);
        }
    }
}
