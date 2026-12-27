use std::sync::{Arc, OnceLock};

use curvebook_math::SafeClamp;
use read_fonts::{CollectionRef, FontData, FontRead, FontRef, TTCHeader};
use serde::{Deserialize, Serialize};

use crate::EXPORT_FONTS;
use crate::markup::{SpanSlope, SpanWeight};
use crate::metrics::{TrueTypeFont, bundled_style_slot, core14_advance_em, inspect_sfnt_face_meta};

use super::{FontBytes, FontFamilyKind, FontSourceTier, LoadedFontFace, OutlinedSfntChar, SystemFontSet, append_faces_from_bytes, build_loaded_face};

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

pub(crate) fn is_explicit_named_font_request(requested: Option<&str>) -> Option<&str> {
    let raw = requested?.trim();
    if raw.is_empty() {
        return None;
    }
    let lower = raw.to_ascii_lowercase();
    if matches!(lower.as_str(), "sans-serif" | "system-ui" | "-apple-system" | "ui-sans-serif" | "tabular" | "grid") {
        return None;
    }
    Some(raw)
}

pub(crate) fn requested_font_candidates(requested: &str) -> impl Iterator<Item = &str> {
    requested.split(',').filter_map(|part| {
        let trimmed = part.trim().trim_matches(|c| c == '"' || c == '\'').trim();
        (!trimmed.is_empty()).then_some(trimmed)
    })
}

pub(crate) fn face_matches_requested_candidate(face: &LoadedFontFace, candidate: &str) -> bool {
    let cand = candidate.trim().to_ascii_lowercase();
    if cand.is_empty() {
        return false;
    }
    match cand.as_str() {
        "serif" => return face.meta.is_serif && !face.meta.is_fixed_pitch,
        "monospace" => return face.meta.is_fixed_pitch,
        "sans-serif" | "system-ui" | "-apple-system" | "ui-sans-serif" => return !face.meta.is_serif && !face.meta.is_fixed_pitch,
        _ => {}
    }
    let matches_label = |label: &str| -> bool {
        let low = label.trim().to_ascii_lowercase();
        let stem = low.strip_suffix(".ttf").or_else(|| low.strip_suffix(".otf")).or_else(|| low.strip_suffix(".ttc")).unwrap_or(&low);
        if stem == cand {
            return true;
        }
        stem.strip_prefix(&cand).is_some_and(|rest| rest.starts_with([' ', '-', '_', '.']))
    };
    matches_label(&face.meta.family_name) || matches_label(&face.name)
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

    /// Returns `true` when `requested_family` is empty/default or its primary candidate matches the
    /// active primary export face for `(weight, slope)` (`CB-1780`).
    #[must_use]
    pub fn primary_face_satisfies_family(&self, requested_family: Option<&str>, weight: SpanWeight, slope: SpanSlope) -> bool {
        let Some(req) = is_explicit_named_font_request(requested_family) else {
            return true;
        };
        let Some(primary) = self.primary_loaded_face(weight, slope) else {
            return false;
        };
        requested_font_candidates(req).next().is_some_and(|first| face_matches_requested_candidate(primary, first))
    }

    pub(super) fn primary_loaded_face_ref(&self, weight: SpanWeight, slope: SpanSlope) -> Option<&LoadedFontFace> {
        self.primary_loaded_face(weight, slope)
    }

    pub(super) fn primary_face_by_idx(&self, idx: usize) -> Option<&LoadedFontFace> {
        self.primary_faces.get(idx).map(Arc::as_ref)
    }

    pub(super) fn resolve_primary_named_face_idx(&self, candidate: &str, weight: SpanWeight, slope: SpanSlope, ch: char) -> Option<usize> {
        let want_bold = weight == SpanWeight::Bold;
        let want_italic = slope == SpanSlope::Italic;
        let mut best: Option<(i32, usize)> = None;
        for (idx, face) in self.primary_faces.iter().enumerate() {
            if !face_matches_requested_candidate(face, candidate) || face.lookup_char(ch).is_none() {
                continue;
            }
            let lower = face.name.to_ascii_lowercase();
            let is_bold = face.meta.is_bold || lower.contains("bold");
            let is_italic = face.meta.is_italic || lower.contains("italic") || lower.contains("oblique");
            let mut score = 0i32;
            if is_bold == want_bold {
                score += 4;
            }
            if is_italic == want_italic {
                score += 4;
            }
            if best.is_none_or(|(b_score, _)| score > b_score) {
                best = Some((score, idx));
            }
        }
        best.map(|(_, idx)| idx)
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

    /// Single fallback chain for horizontal advances: named family (if explicitly requested) ->
    /// `primary` -> `runtime_dir_fonts` -> `host_fonts` -> core14. Returns the advance (em) and
    /// the fallback source that supplied it (`None` when the requested or primary face covered `ch`).
    pub(crate) fn resolve_advance_em_for_family(
        &self,
        requested_family: Option<&str>,
        family: FontFamilyKind,
        weight: SpanWeight,
        slope: SpanSlope,
        ch: char,
    ) -> (f64, Option<FontFallbackSource>) {
        if let Some(req) = is_explicit_named_font_request(requested_family) {
            for cand in requested_font_candidates(req) {
                if let Some(idx) = self.resolve_primary_named_face_idx(cand, weight, slope, ch)
                    && let Some((_, adv)) = self.primary_face_by_idx(idx).and_then(|f| f.lookup_char(ch))
                {
                    return (adv, None);
                }
                if let Some((adv, _)) = self.runtime_dir_fonts.advance_em_matching_family(cand, family, weight, slope, ch) {
                    return (adv, None);
                }
                if let Some((adv, _)) = self.host_fonts.advance_em_matching_family(cand, family, weight, slope, ch) {
                    return (adv, None);
                }
            }
            if let Some((_, adv)) = self.lookup_primary_char(weight, slope, ch) {
                let fallback_name = self.primary_face_name(weight, slope).unwrap_or("default export font");
                return (adv, Some(FontFallbackSource::HostSystemFont { face_name: format!("{fallback_name} (requested font '{req}' not found)") }));
            }
        }
        self.resolve_advance_em(family, weight, slope, ch)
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
    ) -> Option<OutlinedSfntChar> {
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
