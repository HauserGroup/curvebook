//! Proportional UI, tabular-numeral grid, and multi-script text shaping (`R10.9`).
//!
//! Provides the `L2` [`TextMeasurer`] boundary shared by desktop and headless text
//! pipelines alongside [`SystemFontSet`], a zero-bundled-font runtime measurer supporting
//! `CURVEBOOK_FONTS_DIR` overrides, host SFNT/TTF/TTC discovery, and cleanroom Core-14 /
//! vector-outline fallbacks (`--no-default-features` safe).

use curvebook_math::SafeClamp;
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::hash_map::Entry;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, OnceLock};

use read_fonts::{CollectionRef, FontData, FontRead, FontRef, TTCHeader};
use serde::{Deserialize, Serialize};

use crate::glyph_paths::{GlyphOutlineCmd, has_cleanroom_vector_outline, materialize_unit_em_outline, outline_ttf_glyph_unit_em_by_gid};
use crate::markup::{RichText, SpanSlope, SpanWeight, TextDirection, contains_rtl_script, parse_markup, reorder_visual_bidi};
use crate::metrics::{
    SfntFaceMeta, TrueTypeFaceHeader, TrueTypeFont, bundled_style_slot, core14_advance_em, effective_span_scale, infer_base_direction,
    infer_text_direction, inspect_sfnt_face_meta, is_combining_mark, is_invisible_ignorable_char, is_wide_cjk, next_font_cache_id,
    reorder_rich_text_bidi_with_direction, rich_contains_rtl, script_baseline_offset_pt, split_rich_text_lines,
};
use crate::{BUNDLED_FONTS, EXPORT_FONTS};

const BASE_UI_DPI: f64 = 96.0;
const MAX_LOGICAL_SIZE_PX: f64 = 10_000.0;
const MAX_HOST_FONT_BYTES: usize = 64 * 1024 * 1024;
const MAX_DIR_FONTS: usize = 64;
const MAX_DIR_TOTAL_BYTES: usize = 128 * 1024 * 1024;
const MAX_DIR_MANIFEST_CANDIDATES: usize = 256;
const MAX_NON_ASCII_CHAR_CACHE_ENTRIES: usize = 512;
const MAX_OUTLINE_CACHE_ENTRIES: usize = 2_048;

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
enum FontBytes {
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
enum FontSourceTier {
    HostScriptFallback,
    HostPrimary,
    Bundled,
    EnvOverride,
}

type AsciiGlyphLut = [Option<(u16, f64)>; 128];

struct LoadedFontFace {
    face_uid: u64,
    name: String,
    bytes: FontBytes,
    sfnt_offset: usize,
    face_index: Option<u32>,
    header: TrueTypeFaceHeader,
    ascii_lut: OnceLock<Box<AsciiGlyphLut>>,
    source_tier: FontSourceTier,
    family_kind: FontFamilyKind,
    meta: SfntFaceMeta,
    ascent_em: f64,
    descent_em: f64,
    line_gap_em: f64,
    tabular_digit_em: f64,
    mono_cell_em: f64,
    is_script_fallback: bool,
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

    fn lookup_char(&self, ch: char) -> Option<(u16, f64)> {
        let code = ch as u32;
        if let Some(idx) = usize::try_from(code).ok().filter(|&i| i < 128) {
            let lut = self.ascii_lut.get_or_init(|| self.parsed().map_or_else(|| Box::new([None; 128]), |ttf| ttf.build_ascii_lut()));
            return lut.get(idx).copied().flatten();
        }
        let key = (self.face_uid, ch);
        if let Some(cached) = NON_ASCII_CHAR_CACHE.with(|cell| cell.borrow().get(&key).copied()) {
            return cached;
        }
        let resolved = self.parsed().and_then(|ttf| {
            let gid = ttf.glyph_id(ch)?;
            let adv_em = ttf.advance_em_for_gid(gid)?;
            Some((gid, adv_em))
        });
        NON_ASCII_CHAR_CACHE.with(|cell| {
            let mut map = cell.borrow_mut();
            if map.len() >= MAX_NON_ASCII_CHAR_CACHE_ENTRIES {
                map.clear();
            }
            map.insert(key, resolved);
        });
        resolved
    }

    fn outline_char(&self, ch: char, slope: SpanSlope, origin_x_pt: f64, origin_y_pt: f64, font_size_pt: f64) -> Option<(Vec<GlyphOutlineCmd>, f64)> {
        let (gid, face_adv_em) = self.lookup_char(ch)?;
        let unit_cmds = SystemFontSet::cached_unit_em_outline(gid, self)?;
        let visible = !ch.is_whitespace() && !ch.is_control() && !is_invisible_ignorable_char(ch);
        if visible && unit_cmds.is_empty() {
            return None;
        }
        let slant = slope == SpanSlope::Italic && !self.meta.is_italic;
        let cmds = materialize_unit_em_outline(&unit_cmds, origin_x_pt, origin_y_pt, font_size_pt, slant)?;
        let adv_em = if is_combining_mark(ch) || is_invisible_ignorable_char(ch) || ch.is_control() { 0.0 } else { face_adv_em };
        Some((cmds, adv_em))
    }
}

type OutlineCacheKey = (u64, u16);

#[derive(Debug, Default)]
struct OutlineCache {
    entries: HashMap<OutlineCacheKey, Option<Arc<[GlyphOutlineCmd]>>>,
    order: VecDeque<OutlineCacheKey>,
}

impl OutlineCache {
    fn get(&self, key: OutlineCacheKey) -> Option<Option<Arc<[GlyphOutlineCmd]>>> {
        self.entries.get(&key).cloned()
    }

    fn insert(&mut self, key: OutlineCacheKey, value: Option<Arc<[GlyphOutlineCmd]>>) {
        if let Entry::Occupied(mut occupied) = self.entries.entry(key) {
            occupied.insert(value);
            return;
        }
        if self.entries.len() >= MAX_OUTLINE_CACHE_ENTRIES
            && let Some(evicted) = self.order.pop_front()
        {
            self.entries.remove(&evicted);
        }
        self.order.push_back(key);
        self.entries.insert(key, value);
    }
}

type NonAsciiCharCache = HashMap<(u64, char), Option<(u16, f64)>>;

thread_local! {
    static NON_ASCII_CHAR_CACHE: RefCell<NonAsciiCharCache> = RefCell::new(HashMap::new());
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
    UNIT_OUTLINE_CACHE.with(|cell| cell.borrow().entries.contains_key(&(font_uid, gid)))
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

    /// Shape `text` using an explicit [`TextDirection`] override (`None` infers direction from strong characters).
    #[must_use]
    pub fn shape_line_with_direction(&self, style: &UiTextStyle, text: &str, dpi: u16, direction: Option<TextDirection>) -> ShapedTextLine {
        self.shape_internal(style, text, dpi, direction, true)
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

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn outline_char(
        &self,
        family: FontFamilyKind,
        weight: SpanWeight,
        slope: SpanSlope,
        ch: char,
        origin_x_pt: f64,
        origin_y_pt: f64,
        font_size_pt: f64,
        primary_tiers_only: bool,
    ) -> Option<(Vec<GlyphOutlineCmd>, f64)> {
        let order = self.face_order(family, weight, slope);
        for &idx in order {
            let face = self.faces.get(idx)?;
            let is_primary = matches!(face.source_tier, FontSourceTier::EnvOverride | FontSourceTier::Bundled);
            if primary_tiers_only != is_primary {
                continue;
            }
            if let Some(outlined) = face.outline_char(ch, slope, origin_x_pt, origin_y_pt, font_size_pt) {
                return Some(outlined);
            }
        }
        None
    }

    pub(crate) fn advance_em(&self, family: FontFamilyKind, weight: SpanWeight, slope: SpanSlope, ch: char) -> Option<f64> {
        let order = self.face_order(family, weight, slope);
        for primary_only in [true, false] {
            for &idx in order {
                let face = self.faces.get(idx)?;
                let is_primary = matches!(face.source_tier, FontSourceTier::EnvOverride | FontSourceTier::Bundled);
                if primary_only != is_primary {
                    continue;
                }
                if let Some((_, adv)) = face.lookup_char(ch) {
                    return Some(adv);
                }
            }
        }
        None
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn outline_char_with_face_name(
        &self,
        family: FontFamilyKind,
        weight: SpanWeight,
        slope: SpanSlope,
        ch: char,
        origin_x_pt: f64,
        origin_y_pt: f64,
        font_size_pt: f64,
    ) -> Option<(Vec<GlyphOutlineCmd>, f64, String)> {
        let order = self.face_order(family, weight, slope);
        for &idx in order {
            let face = self.faces.get(idx)?;
            if is_curvebook_symbol_fallback_face(&face.name, &face.meta.family_name) {
                continue;
            }
            if let Some((cmds, adv_em)) = face.outline_char(ch, slope, origin_x_pt, origin_y_pt, font_size_pt) {
                return Some((cmds, adv_em, face.name.clone()));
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

    fn shape_internal(&self, style: &UiTextStyle, text: &str, dpi: u16, dir_override: Option<TextDirection>, collect_glyphs: bool) -> ShapedTextLine {
        let eff_px = effective_size_px(style.size_px, dpi);
        let fallback_dir = dir_override.unwrap_or_else(|| infer_text_direction(text));
        if eff_px <= 0.0 {
            return ShapedTextLine { direction: fallback_dir, ..Default::default() };
        }

        let em = self.primary_metrics_em(style.family, style.weight, style.slope);
        let base_ascent = em.ascent_em * eff_px;
        let base_descent = em.descent_em * eff_px;
        let base_line_height = ((em.ascent_em + em.descent_em + em.line_gap_em).max(1.20)) * eff_px;

        if text.is_empty() {
            return ShapedTextLine {
                visual_text: String::new(),
                direction: fallback_dir,
                metrics: MeasuredTextMetrics { width_px: 0.0, ascent_px: base_ascent, descent_px: base_descent, line_height_px: base_line_height },
                glyphs: Vec::new(),
                missing_glyph_count: 0,
            };
        }

        if style.rich {
            self.shape_rich_text(style, text, eff_px, em, dir_override, collect_glyphs)
        } else {
            self.shape_plain_text(style, text, eff_px, em, fallback_dir, collect_glyphs)
        }
    }

    fn shape_plain_text(
        &self,
        style: &UiTextStyle,
        text: &str,
        eff_px: f64,
        em: LineEmMetrics,
        direction: TextDirection,
        collect_glyphs: bool,
    ) -> ShapedTextLine {
        let base_ascent = em.ascent_em * eff_px;
        let base_descent = em.descent_em * eff_px;
        let line_height = ((em.ascent_em + em.descent_em + em.line_gap_em).max(1.20)) * eff_px;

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
            let reordered;
            let visual_line = if direction == TextDirection::Rtl || contains_rtl_script(clean_line) {
                reordered = reorder_visual_bidi(clean_line, direction);
                reordered.as_str()
            } else {
                clean_line
            };
            if collect_glyphs {
                visual_text.push_str(visual_line);
            }

            let y_line = (line_idx as f64) * line_height;
            let mut pen_x = 0.0_f64;
            for ch in visual_line.chars() {
                let run = self.shape_single_char(style, style.weight, style.slope, ch, pen_x, y_line, eff_px, em, order);
                if run.missing_glyph {
                    missing_count += 1;
                }
                pen_x += run.advance_px;
                if collect_glyphs {
                    glyphs.push(run);
                }
            }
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
        style: &UiTextStyle,
        text: &str,
        eff_px: f64,
        em: LineEmMetrics,
        dir_override: Option<TextDirection>,
        collect_glyphs: bool,
    ) -> ShapedTextLine {
        let parsed = apply_style_to_rich(parse_markup(text), style);
        let direction = dir_override.unwrap_or_else(|| infer_base_direction(&parsed));
        let lines = split_rich_text_lines(&parsed);
        let base_ascent = em.ascent_em * eff_px;
        let base_descent = em.descent_em * eff_px;
        let base_line_height = ((em.ascent_em + em.descent_em + em.line_gap_em).max(1.20)) * eff_px;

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
                for ch in span.text.chars() {
                    if collect_glyphs {
                        visual_text.push(ch);
                    }
                    let run = self.shape_single_char(style, span.weight, span.slope, ch, pen_x, y_span, glyph_px, em, order);
                    if run.missing_glyph {
                        missing_count += 1;
                    }
                    pen_x += run.advance_px;
                    if collect_glyphs {
                        glyphs.push(run);
                    }
                }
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

    #[allow(clippy::too_many_arguments)]
    fn shape_single_char(
        &self,
        style: &UiTextStyle,
        weight: SpanWeight,
        slope: SpanSlope,
        ch: char,
        x_px: f64,
        y_px: f64,
        glyph_px: f64,
        em: LineEmMetrics,
        order: &[usize],
    ) -> ShapedGlyphRun {
        if ch == '\t' {
            let space_run = self.shape_single_char(style, weight, slope, ' ', x_px, y_px, glyph_px, em, order);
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
        self.shape_internal(style, text, dpi, None, false).metrics
    }

    fn shape_line(&self, style: &UiTextStyle, text: &str, dpi: u16) -> ShapedTextLine {
        self.shape_internal(style, text, dpi, None, true)
    }
}

#[derive(Debug, Clone, Copy)]
struct LineEmMetrics {
    ascent_em: f64,
    descent_em: f64,
    line_gap_em: f64,
    tabular_digit_em: f64,
    mono_cell_em: f64,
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

const fn is_tabular_numeral_char(ch: char) -> bool {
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

fn build_loaded_face(
    name: &str,
    bytes: &FontBytes,
    sfnt_offset: usize,
    face_index: Option<u32>,
    font_ref: FontRef<'_>,
    source_tier: FontSourceTier,
    is_script_fallback: bool,
) -> Option<Arc<LoadedFontFace>> {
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

fn append_faces_from_bytes(name: &str, bytes: &FontBytes, source_tier: FontSourceTier, is_script_fallback: bool, out: &mut Vec<Arc<LoadedFontFace>>) {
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

fn is_safe_relative_manifest_path(rel: &str) -> bool {
    if rel.is_empty() {
        return false;
    }
    if let [first, b':', ..] = rel.as_bytes()
        && first.is_ascii_alphabetic()
    {
        return false;
    }
    let path = std::path::Path::new(rel);
    if path.is_absolute() {
        return false;
    }
    let mut has_normal = false;
    for comp in path.components() {
        match comp {
            std::path::Component::Normal(part) => {
                let s = part.to_string_lossy();
                if s.starts_with('\\') || s.split('\\').any(|seg| seg == "..") {
                    return false;
                }
                has_normal = true;
            }
            _ => return false,
        }
    }
    has_normal
}

struct DirFontLoadBudget {
    seen_canon: std::collections::HashSet<std::path::PathBuf>,
    loaded_files: usize,
    attempted_files: usize,
    loaded_bytes: usize,
}

impl DirFontLoadBudget {
    fn new() -> Self {
        Self { seen_canon: std::collections::HashSet::new(), loaded_files: 0, attempted_files: 0, loaded_bytes: 0 }
    }

    const fn exhausted(&self) -> bool {
        self.loaded_files >= MAX_DIR_FONTS || self.loaded_bytes >= MAX_DIR_TOTAL_BYTES
    }
}

fn resolve_contained_regular_file(root: &std::path::Path, root_canon: &std::path::Path, candidate: &std::path::Path) -> Option<std::path::PathBuf> {
    let rel = candidate.strip_prefix(root).ok()?;
    let mut cursor = root.to_path_buf();
    let mut comps = rel.components().peekable();
    let mut saw_file = false;
    while let Some(comp) = comps.next() {
        let std::path::Component::Normal(part) = comp else {
            return None;
        };
        cursor.push(part);
        let ft = std::fs::symlink_metadata(&cursor).ok()?.file_type();
        if ft.is_symlink() {
            return None;
        }
        if comps.peek().is_some() {
            if !ft.is_dir() {
                return None;
            }
        } else {
            if !ft.is_file() {
                return None;
            }
            saw_file = true;
        }
    }
    if !saw_file {
        return None;
    }
    let canon = cursor.canonicalize().ok()?;
    canon.starts_with(root_canon).then_some(canon)
}

fn try_load_contained_font_file(
    root: &std::path::Path,
    root_canon: &std::path::Path,
    candidate: &std::path::Path,
    tier: FontSourceTier,
    budget: &mut DirFontLoadBudget,
    out: &mut Vec<Arc<LoadedFontFace>>,
) {
    if budget.exhausted() {
        return;
    }
    let Some(canon) = resolve_contained_regular_file(root, root_canon, candidate) else {
        return;
    };
    if !budget.seen_canon.insert(canon.clone()) {
        return;
    }
    budget.attempted_files = budget.attempted_files.saturating_add(1);
    let max_bytes = MAX_HOST_FONT_BYTES.min(MAX_DIR_TOTAL_BYTES.saturating_sub(budget.loaded_bytes));
    if max_bytes == 0 {
        return;
    }
    let Some(bytes) = read_regular_bytes_bounded_impl(&canon, max_bytes, false) else {
        return;
    };
    let byte_len = bytes.len();
    let before = out.len();
    let label = candidate.to_string_lossy();
    let shared = FontBytes::Shared(Arc::new(bytes));
    append_faces_from_bytes(&label, &shared, tier, false, out);
    if out.len() > before {
        budget.loaded_files = budget.loaded_files.saturating_add(1);
        budget.loaded_bytes = budget.loaded_bytes.saturating_add(byte_len);
    }
}

fn load_faces_from_dir(dir: &std::path::Path, tier: FontSourceTier, out: &mut Vec<Arc<LoadedFontFace>>) {
    let Ok(dir_canon) = dir.canonicalize() else {
        return;
    };
    let mut budget = DirFontLoadBudget::new();
    let manifest_specs = [(dir.join("fonts").join("manifest.txt"), dir.join("fonts")), (dir.join("manifest.txt"), dir.to_path_buf())];
    for (manifest_path, base_dir) in manifest_specs {
        if budget.exhausted() || budget.attempted_files >= MAX_DIR_MANIFEST_CANDIDATES {
            break;
        }
        let Some(manifest_canon) = resolve_contained_regular_file(dir, &dir_canon, &manifest_path) else {
            continue;
        };
        if let Ok(text) = read_regular_text_no_symlink(&manifest_canon, 256 * 1024) {
            for line in text.lines() {
                if budget.exhausted() || budget.attempted_files >= MAX_DIR_MANIFEST_CANDIDATES {
                    break;
                }
                let raw_line = line.split('#').next().unwrap_or_default().trim();
                let rel = if let Some((first, rest)) = raw_line.split_once(char::is_whitespace)
                    && (first.eq_ignore_ascii_case("ui") || first.eq_ignore_ascii_case("export"))
                {
                    rest.trim()
                } else {
                    raw_line
                };
                if !is_safe_relative_manifest_path(rel) {
                    continue;
                }
                let candidate = base_dir.join(rel);
                try_load_contained_font_file(dir, &dir_canon, &candidate, tier, &mut budget, out);
            }
        }
    }

    if budget.exhausted() {
        return;
    }
    let mut discovered = Vec::new();
    collect_font_files_bounded(dir, 0, &mut discovered);
    discovered.sort();
    for path in discovered {
        if budget.exhausted() {
            break;
        }
        try_load_contained_font_file(dir, &dir_canon, &path, tier, &mut budget, out);
    }
}

fn collect_font_files_bounded(dir: &std::path::Path, depth: usize, out: &mut Vec<std::path::PathBuf>) {
    if depth > 3 || out.len() >= MAX_DIR_FONTS {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut items: Vec<(std::path::PathBuf, std::fs::FileType)> =
        entries.flatten().filter_map(|e| e.file_type().ok().map(|ft| (e.path(), ft))).collect();
    items.sort_by(|a, b| a.0.cmp(&b.0));
    for (path, ft) in items {
        if out.len() >= MAX_DIR_FONTS {
            break;
        }
        if ft.is_symlink() {
            continue;
        }
        if ft.is_dir() {
            collect_font_files_bounded(&path, depth + 1, out);
        } else if ft.is_file() && is_sfnt_extension(&path) {
            out.push(path);
        }
    }
}

fn is_sfnt_extension(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("ttf") || ext.eq_ignore_ascii_case("otf") || ext.eq_ignore_ascii_case("ttc"))
}

fn load_font_file(path: &std::path::Path, tier: FontSourceTier, is_script_fallback: bool, out: &mut Vec<Arc<LoadedFontFace>>) -> bool {
    let Some(bytes) = read_regular_bytes_bounded_impl(path, MAX_HOST_FONT_BYTES, true) else {
        return false;
    };
    let before = out.len();
    let label = path.to_string_lossy();
    let shared = FontBytes::Shared(Arc::new(bytes));
    append_faces_from_bytes(&label, &shared, tier, is_script_fallback, out);
    out.len() > before
}

fn read_regular_text_no_symlink(path: &std::path::Path, max_bytes: usize) -> Result<String, ()> {
    let bytes = read_regular_bytes_bounded_impl(path, max_bytes, false).ok_or(())?;
    String::from_utf8(bytes).map_err(|_| ())
}

fn read_regular_bytes_bounded_impl(path: &std::path::Path, max_bytes: usize, allow_symlinks: bool) -> Option<Vec<u8>> {
    use std::io::Read;
    let pre_meta = if allow_symlinks { std::fs::metadata(path).ok()? } else { std::fs::symlink_metadata(path).ok()? };
    if (!allow_symlinks && pre_meta.file_type().is_symlink())
        || !pre_meta.file_type().is_file()
        || pre_meta.len() > u64::try_from(max_bytes).unwrap_or(u64::MAX)
    {
        return None;
    }
    let file = std::fs::File::open(path).ok()?;
    let fd_meta = file.metadata().ok()?;
    if !fd_meta.file_type().is_file() || fd_meta.len() > u64::try_from(max_bytes).unwrap_or(u64::MAX) {
        return None;
    }
    let cap = usize::try_from(fd_meta.len()).unwrap_or(0).min(max_bytes);
    let mut bytes = Vec::with_capacity(cap);
    let take_cap = u64::try_from(max_bytes).unwrap_or(u64::MAX).saturating_add(1);
    file.take(take_cap).read_to_end(&mut bytes).ok()?;
    (bytes.len() <= max_bytes).then_some(bytes)
}

fn cached_host_system_faces() -> &'static Vec<Arc<LoadedFontFace>> {
    static HOST_FACES: OnceLock<Vec<Arc<LoadedFontFace>>> = OnceLock::new();
    HOST_FACES.get_or_init(discover_host_system_faces)
}

fn discover_host_system_faces() -> Vec<Arc<LoadedFontFace>> {
    const PRIMARY_CANDIDATES: &[&str] = &[
        // macOS sans / mono / serif
        "/System/Library/Fonts/Supplemental/Arial.ttf",
        "/System/Library/Fonts/Supplemental/Arial Bold.ttf",
        "/System/Library/Fonts/Supplemental/Arial Italic.ttf",
        "/System/Library/Fonts/Supplemental/Arial Bold Italic.ttf",
        "/System/Library/Fonts/Helvetica.ttc",
        "/System/Library/Fonts/Geneva.ttf",
        "/System/Library/Fonts/SFNS.ttf",
        "/System/Library/Fonts/SFNSItalic.ttf",
        "/System/Library/Fonts/Supplemental/Courier New.ttf",
        "/System/Library/Fonts/Supplemental/Courier New Bold.ttf",
        "/System/Library/Fonts/Supplemental/Courier New Italic.ttf",
        "/System/Library/Fonts/Supplemental/Courier New Bold Italic.ttf",
        "/System/Library/Fonts/SFNSMono.ttf",
        "/System/Library/Fonts/Monaco.ttf",
        "/System/Library/Fonts/Menlo.ttc",
        "/System/Library/Fonts/Supplemental/Times New Roman.ttf",
        "/System/Library/Fonts/Supplemental/Times New Roman Bold.ttf",
        "/System/Library/Fonts/Supplemental/Times New Roman Italic.ttf",
        "/System/Library/Fonts/Supplemental/Times New Roman Bold Italic.ttf",
        "/System/Library/Fonts/NewYork.ttf",
        "/System/Library/Fonts/NewYorkItalic.ttf",
        // Linux sans / mono / serif (Liberation first: metrically compatible with Arial/Core-14 Helvetica)
        "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Italic.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-BoldItalic.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSerif-Regular.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-Oblique.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-BoldOblique.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono-Bold.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSerif.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSerif-Bold.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSerif-Italic.ttf",
        "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/truetype/noto/NotoSans-Bold.ttf",
        "/usr/share/fonts/truetype/noto/NotoSansMono-Regular.ttf",
        "/usr/share/fonts/truetype/noto/NotoSerif-Regular.ttf",
        "/usr/share/fonts/TTF/DejaVuSans.ttf",
        "/usr/share/fonts/TTF/DejaVuSansMono.ttf",
        "/usr/share/fonts/TTF/DejaVuSerif.ttf",
        // Windows sans / mono / serif
        "C:\\Windows\\Fonts\\segoeui.ttf",
        "C:\\Windows\\Fonts\\segoeuib.ttf",
        "C:\\Windows\\Fonts\\segoeuii.ttf",
        "C:\\Windows\\Fonts\\arial.ttf",
        "C:\\Windows\\Fonts\\arialbd.ttf",
        "C:\\Windows\\Fonts\\ariali.ttf",
        "C:\\Windows\\Fonts\\consola.ttf",
        "C:\\Windows\\Fonts\\consolab.ttf",
        "C:\\Windows\\Fonts\\cour.ttf",
        "C:\\Windows\\Fonts\\times.ttf",
        "C:\\Windows\\Fonts\\timesbd.ttf",
        "C:\\Windows\\Fonts\\timesi.ttf",
    ];
    const SCRIPT_FALLBACKS: &[&str] = &[
        "/System/Library/Fonts/Apple Symbols.ttf",
        "/System/Library/Fonts/SFArabic.ttf",
        "/System/Library/Fonts/SFHebrew.ttf",
        "/System/Library/Fonts/GeezaPro.ttc",
        "/System/Library/Fonts/ArialHB.ttc",
        "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
        "/usr/share/fonts/truetype/noto/NotoSansArabic-Regular.ttf",
        "/usr/share/fonts/truetype/noto/NotoSansHebrew-Regular.ttf",
        "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
        "C:\\Windows\\Fonts\\seguisym.ttf",
        "C:\\Windows\\Fonts\\msyh.ttc",
        "C:\\Windows\\Fonts\\msgothic.ttc",
        "C:\\Windows\\Fonts\\malgun.ttf",
    ];
    const LARGE_CJK_FALLBACKS: &[&str] = &[
        "/System/Library/Fonts/Supplemental/AppleGothic.ttf",
        "/System/Library/Fonts/Hiragino Sans GB.ttc",
        "/System/Library/Fonts/AppleSDGothicNeo.ttc",
    ];

    let mut out = Vec::new();
    for &path in PRIMARY_CANDIDATES {
        let _ = load_font_file(std::path::Path::new(path), FontSourceTier::HostPrimary, false, &mut out);
    }
    let mut loaded_cjk = false;
    for &path in SCRIPT_FALLBACKS {
        if load_font_file(std::path::Path::new(path), FontSourceTier::HostScriptFallback, true, &mut out)
            && (path.contains("Arial Unicode") || path.contains("CJK") || path.contains("msyh") || path.contains("msgothic"))
        {
            loaded_cjk = true;
        }
    }
    if !loaded_cjk {
        for &path in LARGE_CJK_FALLBACKS {
            let _ = load_font_file(std::path::Path::new(path), FontSourceTier::HostScriptFallback, true, &mut out);
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Export Typography & Fallback Tracking (R32.1)
// ---------------------------------------------------------------------------

/// Maximum number of unique sample characters retained per [`ExportFallbackEvent`].
pub const MAX_FALLBACK_SAMPLE_CHARS: usize = 8;

/// Source of a fallback glyph or metric used during export when the primary export font
/// is absent or does not cover a requested character (`R32.1`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FontFallbackSource {
    /// No bundled export font or custom `--ttf-font` was available.
    MissingExportFont,
    /// Uncovered character fell back to a font loaded from runtime `CURVEBOOK_FONTS_DIR`.
    RuntimeFontsDir { face_name: String },
    /// Uncovered character fell back to a host OS system font.
    HostSystemFont { face_name: String },
    /// Uncovered character fell back to built-in cleanroom vector stroke outlines.
    CleanroomStrokeOutline,
    /// A caller-supplied embedded TrueType font could not be parsed, so the export kept the
    /// caller's typography instead (`char_count` is `0`; the event applies to the whole export).
    RejectedEmbeddedFont,
}

/// Aggregated fallback record emitted during export measurement or outlining (`R32.1`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportFallbackEvent {
    pub source: FontFallbackSource,
    pub sample_chars: Vec<char>,
    pub char_count: usize,
}

/// Record a fallback event for `ch` into `events`, aggregating counts by [`FontFallbackSource`]
/// and retaining up to [`MAX_FALLBACK_SAMPLE_CHARS`] unique sample characters.
pub fn record_fallback_event(events: &mut Vec<ExportFallbackEvent>, source: FontFallbackSource, ch: char) {
    if let Some(existing) = events.iter_mut().find(|ev| ev.source == source) {
        existing.char_count = existing.char_count.saturating_add(1);
        if existing.sample_chars.len() < MAX_FALLBACK_SAMPLE_CHARS && !existing.sample_chars.contains(&ch) {
            existing.sample_chars.push(ch);
        }
    } else {
        events.push(ExportFallbackEvent { source, sample_chars: vec![ch], char_count: 1 });
    }
}

pub(crate) fn is_curvebook_symbol_fallback_face(name: &str, family_name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    let f = family_name.to_ascii_lowercase();
    n.contains("curvebook symbols")
        || n.contains("curvebooksymbols")
        || n.contains("curvebook-symbols")
        || f.contains("curvebook symbols")
        || f.contains("curvebooksymbols")
        || f.contains("curvebook-symbols")
}

/// Export-pipeline typography resolver (`R32.1`).
///
/// Resolves primary export faces from either a validated custom `--ttf-font` byte slice or the
/// compiled [`EXPORT_FONTS`] table across 4 static style slots (`Regular`, `Bold`, `Italic`,
/// `BoldItalic`), with deterministic fallback order:
/// 1. Selected primary export face (or custom `--ttf-font`)
/// 2. Runtime `CURVEBOOK_FONTS_DIR` (uncovered characters only)
/// 3. Host OS system fonts (uncovered characters only)
/// 4. Built-in cleanroom stroke outlines (`glyph_paths.rs`)
///
/// Never includes `CurveBook Symbols` (`build_symbol_fallback_truetype_font`, UI-only).
#[derive(Debug, Clone)]
pub struct ExportTypography {
    primary_faces: Vec<Arc<LoadedFontFace>>,
    primary_slots: [Option<usize>; 4],
    is_custom_ttf: bool,
    uses_bundled_export_faces: bool,
    runtime_dir_fonts: SystemFontSet,
    host_fonts: SystemFontSet,
}

impl Default for ExportTypography {
    fn default() -> Self {
        Self::from_bundled_export_fonts()
    }
}

impl ExportTypography {
    /// Return the process-wide cached default [`ExportTypography`] backed by compiled
    /// [`EXPORT_FONTS`], runtime `CURVEBOOK_FONTS_DIR`, and host OS fallback fonts.
    #[must_use]
    pub fn global_default() -> &'static Self {
        static GLOBAL: OnceLock<ExportTypography> = OnceLock::new();
        GLOBAL.get_or_init(Self::from_bundled_export_fonts)
    }

    /// Return the process-wide cached OS-free [`ExportTypography`] backed solely by compiled
    /// [`EXPORT_FONTS`] and built-in clean-room stroke outlines (zero `CURVEBOOK_FONTS_DIR`
    /// lookups and zero host OS font discovery).
    ///
    /// Pure compilation layers such as `curvebook-chart` use this constructor by default so scene
    /// geometry remains strictly OS-free and deterministic across hosts.
    #[must_use]
    pub fn bundled_only() -> &'static Self {
        static BUNDLED_ONLY: OnceLock<ExportTypography> = OnceLock::new();
        BUNDLED_ONLY.get_or_init(Self::from_bundled_export_fonts_only)
    }

    fn load_bundled_primary_faces() -> (Vec<Arc<LoadedFontFace>>, [Option<usize>; 4]) {
        let mut primary_faces = Vec::new();
        if cfg!(feature = "bundled-fonts") {
            for &(name, bytes) in EXPORT_FONTS {
                if !name.is_empty() && !bytes.is_empty() {
                    append_export_primary_faces(name, &FontBytes::Static(bytes), &mut primary_faces);
                }
            }
        }
        let primary_slots = select_primary_slots(&primary_faces);
        (primary_faces, primary_slots)
    }

    fn from_bundled_export_fonts() -> Self {
        let (primary_faces, primary_slots) = Self::load_bundled_primary_faces();
        let uses_bundled_export_faces = !primary_faces.is_empty();
        Self {
            primary_faces,
            primary_slots,
            is_custom_ttf: false,
            uses_bundled_export_faces,
            runtime_dir_fonts: SystemFontSet::from_runtime_env_dir(),
            host_fonts: SystemFontSet::from_host_system(),
        }
    }

    fn from_bundled_export_fonts_only() -> Self {
        let (primary_faces, primary_slots) = Self::load_bundled_primary_faces();
        let uses_bundled_export_faces = !primary_faces.is_empty();
        Self {
            primary_faces,
            primary_slots,
            is_custom_ttf: false,
            uses_bundled_export_faces,
            runtime_dir_fonts: SystemFontSet::cleanroom_only(),
            host_fonts: SystemFontSet::cleanroom_only(),
        }
    }

    /// Construct an [`ExportTypography`] using a validated custom `--ttf-font` byte slice as the
    /// primary face across all 4 style slots, with runtime `CURVEBOOK_FONTS_DIR` and host OS
    /// fallback for uncovered characters.
    ///
    /// # Errors
    /// Returns [`crate::TextError`] if `bytes` is not a valid SFNT/TrueType font.
    pub fn with_custom_ttf(bytes: &[u8]) -> Result<Self, crate::TextError> {
        let face = Self::custom_ttf_face(bytes)?;
        Ok(Self::custom_ttf_with_fallbacks(face, SystemFontSet::from_runtime_env_dir(), SystemFontSet::from_host_system()))
    }

    /// Like [`Self::with_custom_ttf`], but keep this typography's runtime-directory and host
    /// fallback fonts (for example a [`Self::without_fallbacks`] setting) instead of rescanning them.
    ///
    /// # Errors
    /// Returns [`crate::TextError`] if `bytes` is not a valid SFNT/TrueType font.
    pub fn with_custom_ttf_primary(&self, bytes: &[u8]) -> Result<Self, crate::TextError> {
        let face = Self::custom_ttf_face(bytes)?;
        Ok(Self::custom_ttf_with_fallbacks(face, self.runtime_dir_fonts.clone(), self.host_fonts.clone()))
    }

    fn custom_ttf_with_fallbacks(face: Arc<LoadedFontFace>, runtime_dir_fonts: SystemFontSet, host_fonts: SystemFontSet) -> Self {
        Self {
            primary_faces: vec![face],
            primary_slots: [Some(0); 4],
            is_custom_ttf: true,
            uses_bundled_export_faces: false,
            runtime_dir_fonts,
            host_fonts,
        }
    }

    fn custom_ttf_face(bytes: &[u8]) -> Result<Arc<LoadedFontFace>, crate::TextError> {
        let (sfnt_offset, face_index, font_ref) = if let Ok(collection) = CollectionRef::new(bytes) {
            let ttc = TTCHeader::read(FontData::new(bytes)).map_err(|e| crate::TextError::InvalidSfnt { message: e.to_string() })?;
            let offset = ttc
                .table_directory_offsets()
                .first()
                .and_then(|off| usize::try_from(off.get()).ok())
                .ok_or_else(|| crate::TextError::InvalidSfnt { message: String::from("empty TTC header") })?;
            let fr = collection.get(0).map_err(|e| crate::TextError::InvalidSfnt { message: e.to_string() })?;
            (offset, Some(0u32), fr)
        } else {
            let fr = FontRef::new(bytes).map_err(|e| crate::TextError::InvalidSfnt { message: e.to_string() })?;
            (0, None, fr)
        };
        let meta = inspect_sfnt_face_meta(&font_ref, "custom.ttf");
        let face_name = if meta.family_name.is_empty() { String::from("custom.ttf") } else { meta.family_name };
        let shared = FontBytes::Shared(Arc::new(bytes.to_vec()));
        build_loaded_face(&face_name, &shared, sfnt_offset, face_index, font_ref, FontSourceTier::EnvOverride, false)
            .ok_or_else(|| crate::TextError::InvalidSfnt { message: String::from("failed to build export face from custom TTF") })
    }

    /// Construct an [`ExportTypography`] from caller-supplied `(name, sfnt_bytes)` export faces
    /// (for tests and custom font bundles), keeping runtime `CURVEBOOK_FONTS_DIR` and host OS
    /// fallback for uncovered characters.
    #[must_use]
    pub fn from_export_faces(faces: &[(&str, &[u8])]) -> Self {
        let mut primary_faces = Vec::new();
        for &(name, bytes) in faces {
            if !bytes.is_empty() {
                let shared = FontBytes::Shared(Arc::new(bytes.to_vec()));
                append_export_primary_faces(name, &shared, &mut primary_faces);
            }
        }
        let primary_slots = select_primary_slots(&primary_faces);
        Self {
            primary_faces,
            primary_slots,
            is_custom_ttf: false,
            uses_bundled_export_faces: false,
            runtime_dir_fonts: SystemFontSet::from_runtime_env_dir(),
            host_fonts: SystemFontSet::from_host_system(),
        }
    }

    /// Replace the runtime `CURVEBOOK_FONTS_DIR` and host OS fallback [`SystemFontSet`]s.
    #[must_use]
    pub fn with_fallbacks(mut self, runtime_dir_fonts: SystemFontSet, host_fonts: SystemFontSet) -> Self {
        self.runtime_dir_fonts = runtime_dir_fonts;
        self.host_fonts = host_fonts;
        self
    }

    /// Disable runtime `CURVEBOOK_FONTS_DIR` and host OS fallbacks so uncovered characters fall
    /// straight through to built-in cleanroom stroke outlines.
    #[must_use]
    pub fn without_fallbacks(mut self) -> Self {
        self.runtime_dir_fonts = SystemFontSet::cleanroom_only();
        self.host_fonts = SystemFontSet::cleanroom_only();
        self
    }

    /// Returns `true` when at least one primary export face (bundled or custom `--ttf-font`) is loaded.
    #[must_use]
    pub fn has_primary_face(&self) -> bool {
        !self.primary_faces.is_empty()
    }

    /// Returns `true` iff the primary export faces came directly from the static compiled
    /// [`EXPORT_FONTS`] table (true for both [`Self::bundled_only`] and [`Self::global_default`]
    /// when bundled faces are compiled in; false for custom `--ttf-font` or [`Self::from_export_faces`]).
    #[must_use]
    pub const fn uses_bundled_export_faces(&self) -> bool {
        self.uses_bundled_export_faces
    }

    /// Returns `true` when constructed via [`Self::with_custom_ttf`].
    #[must_use]
    pub const fn is_custom_ttf(&self) -> bool {
        self.is_custom_ttf
    }

    /// Parse the selected primary face for `(weight, slope)` as a zero-copy [`TrueTypeFont`].
    #[must_use]
    pub fn primary_face_for_style(&self, weight: SpanWeight, slope: SpanSlope) -> Option<TrueTypeFont<'_>> {
        self.primary_loaded_face(weight, slope)?.parsed()
    }

    /// Return the raw SFNT buffer and sub-font byte offset for the selected primary face of `(weight, slope)`.
    #[must_use]
    pub fn primary_face_bytes(&self, weight: SpanWeight, slope: SpanSlope) -> Option<(&[u8], usize)> {
        let face = self.primary_loaded_face(weight, slope)?;
        Some((face.bytes.as_slice(), face.sfnt_offset))
    }

    /// Return the name of the selected primary face for `(weight, slope)`.
    #[must_use]
    pub fn primary_face_name(&self, weight: SpanWeight, slope: SpanSlope) -> Option<&str> {
        Some(self.primary_loaded_face(weight, slope)?.name.as_str())
    }

    /// Returns `true` when the selected primary face for `(weight, slope)` is natively italic/oblique.
    #[must_use]
    pub fn primary_face_is_italic(&self, weight: SpanWeight, slope: SpanSlope) -> bool {
        self.primary_loaded_face(weight, slope).is_some_and(|f| f.meta.is_italic)
    }

    fn primary_loaded_face(&self, weight: SpanWeight, slope: SpanSlope) -> Option<&LoadedFontFace> {
        let slot = bundled_style_slot(weight, slope);
        let idx = (*self.primary_slots.get(slot)?)?;
        self.primary_faces.get(idx).map(Arc::as_ref)
    }

    pub(crate) fn primary_vertical_em(&self, weight: SpanWeight, slope: SpanSlope) -> (f64, f64) {
        if let Some(face) = self.primary_loaded_face(weight, slope) {
            return (face.ascent_em.clamp_or_lo(0.5, 1.2), face.descent_em.clamp_or_lo(0.1, 0.6));
        }
        (0.80, 0.20)
    }

    /// Single fallback chain for horizontal advances: `primary` -> `runtime_dir_fonts` ->
    /// `host_fonts` -> core14. Returns the advance (em) and the fallback source that supplied it
    /// (`None` when the primary face covered `ch`; `Some(CleanroomStrokeOutline)` for core14).
    pub(crate) fn resolve_advance_em(
        &self,
        family: FontFamilyKind,
        weight: SpanWeight,
        slope: SpanSlope,
        ch: char,
    ) -> (f64, Option<FontFallbackSource>) {
        if let Some((_, adv)) = self.lookup_primary_char(weight, slope, ch) {
            return (adv, None);
        }
        if let Some((adv, face_name)) = self.runtime_dir_fonts.advance_em_with_face_name(family, weight, slope, ch) {
            return (adv, Some(FontFallbackSource::RuntimeFontsDir { face_name }));
        }
        if let Some((adv, face_name)) = self.host_fonts.advance_em_with_face_name(family, weight, slope, ch) {
            return (adv, Some(FontFallbackSource::HostSystemFont { face_name }));
        }
        (core14_advance_em(ch, weight, slope), Some(FontFallbackSource::CleanroomStrokeOutline))
    }

    pub(crate) fn lookup_primary_char(&self, weight: SpanWeight, slope: SpanSlope, ch: char) -> Option<(u16, f64)> {
        self.primary_loaded_face(weight, slope)?.lookup_char(ch)
    }

    pub(crate) fn outline_primary_char(
        &self,
        weight: SpanWeight,
        slope: SpanSlope,
        ch: char,
        origin_x_pt: f64,
        origin_y_pt: f64,
        font_size_pt: f64,
    ) -> Option<(Vec<GlyphOutlineCmd>, f64)> {
        self.primary_loaded_face(weight, slope)?.outline_char(ch, slope, origin_x_pt, origin_y_pt, font_size_pt)
    }

    pub(crate) const fn runtime_dir_fonts(&self) -> &SystemFontSet {
        &self.runtime_dir_fonts
    }

    pub(crate) const fn host_fonts(&self) -> &SystemFontSet {
        &self.host_fonts
    }
}

fn append_export_primary_faces(name: &str, bytes: &FontBytes, out: &mut Vec<Arc<LoadedFontFace>>) {
    let start = out.len();
    append_faces_from_bytes(name, bytes, FontSourceTier::Bundled, false, out);
    let mut idx = start;
    while idx < out.len() {
        let exclude = out.get(idx).is_some_and(|f| is_curvebook_symbol_fallback_face(&f.name, &f.meta.family_name));
        if exclude {
            out.remove(idx);
        } else {
            idx += 1;
        }
    }
}

fn select_primary_slots(faces: &[Arc<LoadedFontFace>]) -> [Option<usize>; 4] {
    let mut selected = [None; 4];
    for weight in [SpanWeight::Regular, SpanWeight::Bold] {
        for slope in [SpanSlope::Upright, SpanSlope::Italic] {
            let want_bold = weight == SpanWeight::Bold;
            let want_italic = slope == SpanSlope::Italic;
            let mut best: Option<(i32, usize)> = None;
            for (idx, face) in faces.iter().enumerate() {
                let lower = face.name.to_ascii_lowercase();
                let is_bold = face.meta.is_bold || lower.contains("bold");
                let is_italic = face.meta.is_italic || lower.contains("italic") || lower.contains("oblique");
                let is_sans = !face.meta.is_fixed_pitch && !face.meta.is_serif && !lower.contains("mono") && !lower.contains("serif");
                let is_regular = (!is_bold && !is_italic) || lower.contains("regular");
                let mut score = 0i32;
                if is_bold == want_bold {
                    score += 4;
                }
                if is_italic == want_italic {
                    score += 4;
                }
                if is_sans {
                    score += 2;
                }
                if is_regular && !want_bold && !want_italic {
                    score += 1;
                }
                if best.is_none_or(|(b_score, _)| score > b_score) {
                    best = Some((score, idx));
                }
            }
            if let Some(slot) = selected.get_mut(bundled_style_slot(weight, slope)) {
                *slot = best.map(|(_, idx)| idx);
            }
        }
    }
    selected
}
