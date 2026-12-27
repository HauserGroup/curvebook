use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as FmtWrite;
use std::sync::{Arc, OnceLock};

use curvebook_math::SafeClamp;
use curvebook_palette::Rgba8;
use curvebook_text::metrics::{core14_advance_em, is_combining_mark};
use curvebook_text::{
    ExportFallbackEvent, ExportTypography, FontFamilyKind, PositionedGlyphOutline, RichSpan, RichText, SpanSlope, SpanWeight, TextLayoutContext,
    TrueTypeFont, TrueTypeFontInfo, effective_span_scale, is_invisible_ignorable_char, logical_rtl_slice,
    outline_visual_rich_text_rotated_with_typography_and_ctx,
};
use harfrust::Font as HarfFont;
use subsetter::GlyphRemapper;
use unicode_normalization::UnicodeNormalization;

use super::text_shaping::{ShapedPdfGlyph, shape_embedded_pdf_run};
use super::{DocEmbeddedFace, MAX_PDF_OUTPUT_BYTES, PdfError, compress_slice_bounded, write_pdf_obj, write_pdf_stream_obj};

/// Hard ceiling on input SFNT byte length accepted by the PDF font subsetter (8 MiB, `R32.4`).
pub(super) const MAX_SUBSET_INPUT_BYTES: usize = 8 * 1024 * 1024;

/// Hard ceiling on distinct original glyph IDs included in a single PDF font subset (`R32.4`).
pub(super) const MAX_SUBSET_GLYPHS: usize = 16_384;

/// Canonical 4-slot static font style index for embedded PDF TrueType faces (`R32.1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) enum EmbeddedStyleSlot {
    Regular = 0,
    Bold = 1,
    Italic = 2,
    BoldItalic = 3,
}

impl EmbeddedStyleSlot {
    pub(super) const ALL: [Self; 4] = [Self::Regular, Self::Bold, Self::Italic, Self::BoldItalic];

    pub(super) const fn from_style(weight: SpanWeight, slope: SpanSlope) -> Self {
        match (weight, slope) {
            (SpanWeight::Regular, SpanSlope::Upright) => Self::Regular,
            (SpanWeight::Bold, SpanSlope::Upright) => Self::Bold,
            (SpanWeight::Regular, SpanSlope::Italic) => Self::Italic,
            (SpanWeight::Bold, SpanSlope::Italic) => Self::BoldItalic,
        }
    }

    pub(super) const fn weight(self) -> SpanWeight {
        match self {
            Self::Regular | Self::Italic => SpanWeight::Regular,
            Self::Bold | Self::BoldItalic => SpanWeight::Bold,
        }
    }

    pub(super) const fn slope(self) -> SpanSlope {
        match self {
            Self::Regular | Self::Bold => SpanSlope::Upright,
            Self::Italic | Self::BoldItalic => SpanSlope::Italic,
        }
    }

    pub(super) const fn index(self) -> usize {
        self as usize
    }

    pub(super) const fn pdf_font_id(self) -> PdfFontId {
        match self {
            Self::Regular => PdfFontId::EmbeddedRegular,
            Self::Bold => PdfFontId::EmbeddedBold,
            Self::Italic => PdfFontId::EmbeddedItalic,
            Self::BoldItalic => PdfFontId::EmbeddedBoldItalic,
        }
    }
}

pub(super) struct EmbeddedTrueTypeFace<'a> {
    raw_bytes: &'a [u8],
    parsed: Option<TrueTypeFont<'a>>,
    harf_font_cached: Option<&'static OnceLock<Option<HarfFont>>>,
    harf_font_owned: OnceLock<Option<HarfFont>>,
    info: TrueTypeFontInfo,
    ps_name: String,
    canonical_font_id: PdfFontId,
    is_natively_bold: bool,
    is_natively_italic: bool,
    should_subset: bool,
}

impl EmbeddedTrueTypeFace<'_> {
    pub(super) fn raw_bytes(&self) -> &[u8] {
        self.raw_bytes
    }

    pub(super) fn info(&self) -> &TrueTypeFontInfo {
        &self.info
    }

    pub(super) fn ps_name(&self) -> &str {
        &self.ps_name
    }

    pub(super) const fn canonical_font_id(&self) -> PdfFontId {
        self.canonical_font_id
    }

    pub(super) const fn is_natively_bold(&self) -> bool {
        self.is_natively_bold
    }

    pub(super) const fn is_natively_italic(&self) -> bool {
        self.is_natively_italic
    }

    pub(super) const fn should_subset(&self) -> bool {
        self.should_subset
    }

    /// Look up the TrueType glyph ID, quantized advance width in ems, and 1000-unit PDF `/W` width
    /// (rounded to 3 decimal places in glyph space) for `ch`.
    ///
    /// Both PDF `/W` entries and cursor/anchor placement use the exact same quantized width so
    /// layout never drifts from PDF viewer glyph painting across long runs.
    /// Returns `None` when `ch` is unmapped (`.notdef` / GID 0) in this face's Unicode `cmap`.
    pub(super) fn lookup_unicode_glyph(&self, ch: char) -> Option<(u16, f64, f64)> {
        let ttf = self.parsed.as_ref()?;
        let gid = ttf.glyph_id(ch)?;
        let adv_em = ttf.advance_em_for_gid(gid)?;
        let w_1000 = quantize_pdf_width_1000(adv_em);
        Some((gid, w_1000 / 1000.0, w_1000))
    }

    /// Look up the quantized 1000-unit nominal `/W` advance width for an arbitrary TrueType `gid`.
    pub(super) fn width_1000_for_gid(&self, gid: u16) -> Option<f64> {
        let ttf = self.parsed.as_ref()?;
        let adv_em = ttf.advance_em_for_gid(gid)?;
        Some(quantize_pdf_width_1000(adv_em))
    }

    /// Lazily obtain the `harfrust::Font` for OpenType `GSUB`/`GPOS` shaping of this face.
    pub(super) fn harf_font(&self) -> Option<&HarfFont> {
        if let Some(cached) = self.harf_font_cached {
            return cached.get().and_then(Option::as_ref);
        }
        self.harf_font_owned
            .get_or_init(|| {
                let blob: Arc<dyn AsRef<[u8]> + Send + Sync> = Arc::new(self.raw_bytes.to_vec());
                HarfFont::new(blob, 0)
            })
            .as_ref()
    }

    /// Default 1000-unit advance width (`/DW`) for CIDFontType2 (`.notdef` advance or `556` fallback).
    pub(super) fn default_width_1000(&self) -> f64 {
        self.parsed.as_ref().and_then(|ttf| ttf.advance_em_for_gid(0)).map_or(556.0, quantize_pdf_width_1000)
    }
}

fn quantize_pdf_width_1000(adv_em: f64) -> f64 {
    ((adv_em * 1000.0).clamp_or_lo(0.0, 65_535.0) * 1000.0).round() / 1000.0
}

fn format_pdf_width_1000(out: &mut String, w_1000: f64) {
    let millis = (w_1000 * 1000.0).round();
    if !millis.is_finite() || millis <= 0.0 {
        out.push('0');
        return;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let m = millis as u64;
    let int_part = m / 1000;
    let frac_part = m % 1000;
    if frac_part == 0 {
        let _ = write!(out, "{int_part}");
    } else if frac_part.is_multiple_of(100) {
        let _ = write!(out, "{int_part}.{}", frac_part / 100);
    } else if frac_part.is_multiple_of(10) {
        let _ = write!(out, "{int_part}.{:02}", frac_part / 10);
    } else {
        let _ = write!(out, "{int_part}.{frac_part:03}");
    }
}

/// Per-face CID allocation recorded across pages for emitting `/CIDToGIDMap`, `/W`, and
/// `/ToUnicode` (`R32.2`).
///
/// Sequential 16-bit CIDs starting at `1` are keyed by `(gid, unicode_str)` so distinct Unicode
/// scalars or ligature clusters sharing a single TrueType glyph (such as `µ` U+00B5 and `μ` U+03BC,
/// or `fi` ligature) receive distinct CIDs, map to the same GID in `/CIDToGIDMap`, and preserve
/// their exact Unicode text in `/ToUnicode`.
pub(super) struct EmbeddedFaceUsage {
    key_to_cid: BTreeMap<(u16, String), u16>,
    /// Sorted map from allocated `cid` (`>= 1`) -> `(gid, width_1000, unicode_text)`.
    pub(super) cid_map: BTreeMap<u16, (u16, f64, String)>,
    next_cid: u16,
}

impl Default for EmbeddedFaceUsage {
    fn default() -> Self {
        Self { key_to_cid: BTreeMap::new(), cid_map: BTreeMap::new(), next_cid: 1 }
    }
}

impl EmbeddedFaceUsage {
    pub(super) fn allocate(&mut self, gid: u16, width_1000: f64, unicode: &str) -> Result<u16, PdfError> {
        let key = (gid, unicode.to_owned());
        if let Some(&cid) = self.key_to_cid.get(&key) {
            return Ok(cid);
        }
        if self.next_cid == 0 {
            return Err(PdfError::ResourceLimit { message: String::from("embedded PDF font exceeded 65,535 distinct (glyph, Unicode) CID entries") });
        }
        let cid = self.next_cid;
        self.next_cid = self.next_cid.wrapping_add(1);
        self.key_to_cid.insert(key, cid);
        self.cid_map.insert(cid, (gid, width_1000, unicode.to_owned()));
        Ok(cid)
    }
}

/// Deduplicated embedded TrueType faces for the up to 4 style slots (`Regular`, `Bold`, `Italic`,
/// `BoldItalic`) resolved from an [`ExportTypography`].
pub(super) struct EmbeddedPdfFonts<'a> {
    faces: Vec<EmbeddedTrueTypeFace<'a>>,
    slot_face: [Option<usize>; 4],
}

impl<'a> EmbeddedPdfFonts<'a> {
    pub(super) const fn empty() -> Self {
        Self { faces: Vec::new(), slot_face: [None; 4] }
    }

    pub(super) fn faces(&self) -> &[EmbeddedTrueTypeFace<'a>] {
        &self.faces
    }

    pub(super) fn face_for_style(&self, weight: SpanWeight, slope: SpanSlope) -> Option<&EmbeddedTrueTypeFace<'a>> {
        let slot = EmbeddedStyleSlot::from_style(weight, slope);
        let idx = (*self.slot_face.get(slot.index())?)?;
        self.faces.get(idx)
    }

    pub(super) fn face_index_for_font_id(&self, font: PdfFontId) -> Option<usize> {
        self.faces.iter().position(|f| f.canonical_font_id == font)
    }
}

struct CachedBundledPdfFace {
    raw_bytes: &'static [u8],
    harf_font: OnceLock<Option<HarfFont>>,
    info: TrueTypeFontInfo,
    ps_name: String,
    canonical_font_id: PdfFontId,
    is_natively_bold: bool,
    is_natively_italic: bool,
}

struct CachedBundledPdfFonts {
    faces: Vec<CachedBundledPdfFace>,
    slot_face: [Option<usize>; 4],
}

fn cached_bundled_pdf_faces() -> &'static CachedBundledPdfFonts {
    static CACHED: OnceLock<CachedBundledPdfFonts> = OnceLock::new();
    CACHED.get_or_init(|| {
        let typography = ExportTypography::bundled_only();
        let Ok(resolved) = resolve_embedded_pdf_fonts_uncached(typography, MAX_PDF_OUTPUT_BYTES) else {
            return CachedBundledPdfFonts { faces: Vec::new(), slot_face: [None; 4] };
        };
        let faces = resolved
            .faces
            .into_iter()
            .map(|face| {
                let harf_font = OnceLock::new();
                let _ = harf_font.set(HarfFont::new(face.raw_bytes, 0));
                CachedBundledPdfFace {
                    raw_bytes: face.raw_bytes,
                    harf_font,
                    info: face.info,
                    ps_name: face.ps_name,
                    canonical_font_id: face.canonical_font_id,
                    is_natively_bold: face.is_natively_bold,
                    is_natively_italic: face.is_natively_italic,
                }
            })
            .collect();
        CachedBundledPdfFonts { faces, slot_face: resolved.slot_face }
    })
}

pub(super) fn is_truetype_sfnt(bytes: &[u8]) -> bool {
    bytes.get(0..4).is_some_and(|tag| tag == [0x00, 0x01, 0x00, 0x00] || tag == b"true")
}

fn sanitize_pdf_font_name(primary: &str, fallback: &str) -> String {
    let pick = |raw: &str| -> String {
        raw.chars().filter(|&c| c.is_ascii_graphic() && !matches!(c, '(' | ')' | '<' | '>' | '[' | ']' | '{' | '}' | '/' | '%' | '#')).collect()
    };
    let clean = pick(primary);
    if !clean.is_empty() {
        return clean;
    }
    let fb = pick(fallback);
    if !fb.is_empty() { fb } else { String::from("CurveBookEmbedded") }
}

fn parse_embedded_sfnt(bytes: &[u8]) -> Option<(&[u8], TrueTypeFontInfo)> {
    if !is_truetype_sfnt(bytes) {
        return None;
    }
    let parsed = TrueTypeFont::parse_checked(bytes).ok()?;
    let info = parsed.inspect_info().ok()?;
    Some((bytes, info))
}

fn resolve_embedded_pdf_fonts_uncached<'a>(typography: &'a ExportTypography, max_raw_bytes: usize) -> Result<EmbeddedPdfFonts<'a>, PdfError> {
    if !typography.has_primary_face() {
        return Ok(EmbeddedPdfFonts::empty());
    }

    let mut faces: Vec<EmbeddedTrueTypeFace<'a>> = Vec::new();
    let mut slot_face: [Option<usize>; 4] = [None; 4];

    for slot in EmbeddedStyleSlot::ALL {
        let weight = slot.weight();
        let slope = slot.slope();
        let Some((raw_bytes, sfnt_offset)) = typography.primary_face_bytes(weight, slope) else {
            continue;
        };
        if sfnt_offset != 0 || !is_truetype_sfnt(raw_bytes) {
            continue;
        }
        if typography.is_custom_ttf() && raw_bytes.len() > max_raw_bytes {
            return Err(PdfError::ResourceLimit {
                message: format!("embedded PDF TrueType font size {} bytes exceeds maximum {max_raw_bytes} bytes", raw_bytes.len()),
            });
        }
        if let Some(existing_idx) = faces.iter().position(|f| std::ptr::eq(f.raw_bytes, raw_bytes) || f.raw_bytes == raw_bytes) {
            if let Some(entry) = slot_face.get_mut(slot.index()) {
                *entry = Some(existing_idx);
            }
            continue;
        }
        let Some((raw_bytes, info)) = parse_embedded_sfnt(raw_bytes) else {
            continue;
        };
        if !info.allows_document_embedding() {
            if typography.is_custom_ttf() {
                return Err(PdfError::InvalidScene {
                    message: format!(
                        "TrueType font '{}' forbids document embedding (OS/2 fsType = 0x{:04X}); use a font that permits embedding or enable outline_text",
                        info.family_name, info.fs_type
                    ),
                });
            }
            continue;
        }
        let ps_name = sanitize_pdf_font_name(&info.postscript_name, &info.family_name);
        let face_name_lower = typography.primary_face_name(weight, slope).unwrap_or("").to_ascii_lowercase();
        let ps_lower = ps_name.to_ascii_lowercase();
        let is_natively_bold = info.stem_v >= 118 || face_name_lower.contains("bold") || ps_lower.contains("bold");
        let is_natively_italic = typography.primary_face_is_italic(weight, slope)
            || (info.flags & 64) != 0
            || info.italic_angle.abs() >= 0.05
            || face_name_lower.contains("italic")
            || face_name_lower.contains("oblique")
            || ps_lower.contains("italic")
            || ps_lower.contains("oblique");

        let idx = faces.len();
        faces.push(EmbeddedTrueTypeFace {
            raw_bytes,
            parsed: TrueTypeFont::parse(raw_bytes),
            harf_font_cached: None,
            harf_font_owned: OnceLock::new(),
            info,
            ps_name,
            canonical_font_id: slot.pdf_font_id(),
            is_natively_bold,
            is_natively_italic,
            should_subset: typography.uses_bundled_export_faces(),
        });
        if let Some(entry) = slot_face.get_mut(slot.index()) {
            *entry = Some(idx);
        }
    }

    // Distinct style faces for Bold / Italic / BoldItalic never need faux stroke or slant.
    if let (Some(r), Some(b)) = (slot_face[0], slot_face[1])
        && b != r
        && let Some(face) = faces.get_mut(b)
    {
        face.is_natively_bold = true;
    }
    if let (Some(r), Some(i)) = (slot_face[0], slot_face[2])
        && i != r
        && let Some(face) = faces.get_mut(i)
    {
        face.is_natively_italic = true;
    }
    if let (Some(i), Some(bi)) = (slot_face[2], slot_face[3])
        && bi != i
        && let Some(face) = faces.get_mut(bi)
    {
        face.is_natively_bold = true;
    }
    if let (Some(b), Some(bi)) = (slot_face[1], slot_face[3])
        && bi != b
        && let Some(face) = faces.get_mut(bi)
    {
        face.is_natively_italic = true;
    }

    Ok(EmbeddedPdfFonts { faces, slot_face })
}

pub(super) fn resolve_embedded_pdf_fonts<'a>(typography: &'a ExportTypography, max_raw_bytes: usize) -> Result<EmbeddedPdfFonts<'a>, PdfError> {
    if !typography.has_primary_face() {
        return Ok(EmbeddedPdfFonts::empty());
    }
    if typography.uses_bundled_export_faces() {
        let cached = cached_bundled_pdf_faces();
        let faces = cached
            .faces
            .iter()
            .map(|c| EmbeddedTrueTypeFace {
                raw_bytes: c.raw_bytes,
                parsed: TrueTypeFont::parse(c.raw_bytes),
                harf_font_cached: Some(&c.harf_font),
                harf_font_owned: OnceLock::new(),
                info: c.info.clone(),
                ps_name: c.ps_name.clone(),
                canonical_font_id: c.canonical_font_id,
                is_natively_bold: c.is_natively_bold,
                is_natively_italic: c.is_natively_italic,
                should_subset: true,
            })
            .collect();
        return Ok(EmbeddedPdfFonts { faces, slot_face: cached.slot_face });
    }
    resolve_embedded_pdf_fonts_uncached(typography, max_raw_bytes)
}

/// Compute a deterministic ISO 32000-1 §9.6.4 6-uppercase-ASCII-letter subset tag (`ABCDEF`)
/// from the PostScript font name and sorted original glyph IDs via FNV-1a 64-bit hashing (`R32.4`).
pub(super) fn compute_subset_tag(ps_name: &str, sorted_orig_gids: &[u16]) -> String {
    use curvebook_chart::scene::{FNV1A_64_OFFSET_BASIS, fnv1a_64_step};
    let mut hash = FNV1A_64_OFFSET_BASIS;
    hash = fnv1a_64_step(hash, ps_name.as_bytes());
    hash = fnv1a_64_step(hash, &[0u8]);
    for &gid in sorted_orig_gids {
        hash = fnv1a_64_step(hash, &gid.to_be_bytes());
    }
    let mut tag = String::with_capacity(6);
    let mut rem = hash;
    for _ in 0..6 {
        let letter_idx = u8::try_from(rem % 26).unwrap_or(0);
        rem /= 26;
        tag.push(char::from(b'A' + letter_idx));
    }
    tag
}

/// Subset a bundled TrueType face to the glyphs recorded in `usage` (plus `.notdef` / GID 0 and
/// any composite-glyph components retained by `subsetter`), returning `(subset_sfnt, remapper,
/// tag_prefixed_pdf_font_name)`.
pub(super) fn subset_embedded_face(face: &EmbeddedTrueTypeFace<'_>, usage: &EmbeddedFaceUsage) -> Result<(Vec<u8>, GlyphRemapper, String), PdfError> {
    if face.raw_bytes().len() > MAX_SUBSET_INPUT_BYTES {
        return Err(PdfError::ResourceLimit {
            message: format!(
                "embedded PDF font '{}' size {} bytes exceeds subsetting input budget {} bytes",
                face.ps_name(),
                face.raw_bytes().len(),
                MAX_SUBSET_INPUT_BYTES
            ),
        });
    }
    let mut orig_gid_set = BTreeSet::new();
    orig_gid_set.insert(0u16);
    for &(orig_gid, _, _) in usage.cid_map.values() {
        orig_gid_set.insert(orig_gid);
    }
    if orig_gid_set.len() > MAX_SUBSET_GLYPHS {
        return Err(PdfError::ResourceLimit {
            message: format!(
                "embedded PDF font '{}' glyph count {} exceeds subsetting budget {}",
                face.ps_name(),
                orig_gid_set.len(),
                MAX_SUBSET_GLYPHS
            ),
        });
    }
    let orig_gids: Vec<u16> = orig_gid_set.into_iter().collect();
    let remapper = GlyphRemapper::new_from_glyphs_sorted(&orig_gids);
    let subset_sfnt = subsetter::subset(face.raw_bytes(), 0, &remapper)
        .map_err(|err| PdfError::InvalidScene { message: format!("failed to subset embedded PDF font '{}': {err}", face.ps_name()) })?;
    if subset_sfnt.len() > MAX_SUBSET_INPUT_BYTES {
        return Err(PdfError::ResourceLimit {
            message: format!(
                "subsetted PDF font '{}' size {} bytes exceeds subsetting output budget {} bytes",
                face.ps_name(),
                subset_sfnt.len(),
                MAX_SUBSET_INPUT_BYTES
            ),
        });
    }
    let tag = compute_subset_tag(face.ps_name(), &orig_gids);
    let pdf_font_name = format!("{tag}+{}", face.ps_name());
    Ok((subset_sfnt, remapper, pdf_font_name))
}

/// Build the raw big-endian `/CIDToGIDMap` stream (ISO 32000-1 §9.7.4.2) of `2 * (max_cid + 1)`
/// bytes where entry `cid` holds the 2-byte big-endian TrueType GID (CID 0 -> GID 0).
/// When `remapper` is `Some`, each original GID is mapped to its new subset GID.
pub(super) fn build_cid_to_gid_map(usage: &EmbeddedFaceUsage, remapper: Option<&GlyphRemapper>) -> Result<Vec<u8>, PdfError> {
    let max_cid = usage.cid_map.keys().next_back().copied().unwrap_or(0);
    let entry_count = usize::from(max_cid) + 1;
    let mut bytes = vec![0u8; entry_count * 2];
    for (&cid, &(orig_gid, _, _)) in &usage.cid_map {
        let target_gid = match remapper {
            Some(map) => map
                .get(orig_gid)
                .ok_or_else(|| PdfError::InvalidScene { message: format!("subset glyph remapper missing original GID {orig_gid} for CID {cid}") })?,
            None => orig_gid,
        };
        let offset = usize::from(cid) * 2;
        if let Some(dst) = bytes.get_mut(offset..offset + 2) {
            dst.copy_from_slice(&target_gid.to_be_bytes());
        }
    }
    Ok(bytes)
}

fn account_stream_bytes(cumulative: &mut usize, added: usize, max_output_bytes: usize, label: &str) -> Result<(), PdfError> {
    *cumulative = cumulative
        .checked_add(added)
        .ok_or_else(|| PdfError::ResourceLimit { message: format!("{label} exceeds output byte limit {max_output_bytes}") })?;
    if *cumulative > max_output_bytes {
        return Err(PdfError::ResourceLimit { message: format!("{label} exceeds output byte limit {max_output_bytes}") });
    }
    Ok(())
}

/// Prepare a used embedded TrueType face for PDF serialization: subset bundled export faces
/// (leaving untrusted custom `--ttf-font` faces whole), Flate-compress `/FontFile2`,
/// `/CIDToGIDMap`, and `/ToUnicode` within the remaining document byte budget.
pub(super) fn prepare_doc_embedded_face<'a>(
    face: &'a EmbeddedTrueTypeFace<'a>,
    usage: &'a EmbeddedFaceUsage,
    max_output_bytes: usize,
    cumulative_stream_bytes: &mut usize,
) -> Result<DocEmbeddedFace<'a>, PdfError> {
    let (pdf_font_name, uncompressed_font_len, compressed_font, remapper) = if face.should_subset() {
        let (subset_sfnt, remapper, name) = subset_embedded_face(face, usage)?;
        let remaining = max_output_bytes.saturating_sub(*cumulative_stream_bytes);
        let compressed = compress_slice_bounded(&subset_sfnt, remaining, "embedded PDF font")?;
        account_stream_bytes(cumulative_stream_bytes, compressed.len(), max_output_bytes, "embedded PDF font")?;
        (name, subset_sfnt.len(), compressed, Some(remapper))
    } else {
        let remaining = max_output_bytes.saturating_sub(*cumulative_stream_bytes);
        let compressed = compress_slice_bounded(face.raw_bytes(), remaining, "embedded PDF font")?;
        account_stream_bytes(cumulative_stream_bytes, compressed.len(), max_output_bytes, "embedded PDF font")?;
        (face.ps_name().to_owned(), face.raw_bytes().len(), compressed, None)
    };

    let ctg_raw = build_cid_to_gid_map(usage, remapper.as_ref())?;
    let remaining = max_output_bytes.saturating_sub(*cumulative_stream_bytes);
    let compressed_cid_to_gid = compress_slice_bounded(&ctg_raw, remaining, "PDF CIDToGIDMap")?;
    account_stream_bytes(cumulative_stream_bytes, compressed_cid_to_gid.len(), max_output_bytes, "PDF CIDToGIDMap")?;

    let cmap_text = build_tounicode_cmap(usage);
    let remaining = max_output_bytes.saturating_sub(*cumulative_stream_bytes);
    let compressed_tounicode = compress_slice_bounded(cmap_text.as_bytes(), remaining, "PDF ToUnicode CMap")?;
    account_stream_bytes(cumulative_stream_bytes, compressed_tounicode.len(), max_output_bytes, "PDF ToUnicode CMap")?;

    Ok(DocEmbeddedFace { face, usage, pdf_font_name, uncompressed_font_len, compressed_font, compressed_cid_to_gid, compressed_tounicode })
}

/// Build the uncompressed Adobe `/ToUnicode` CMap stream (ISO 32000-1 §9.10.3) mapping every used
/// 2-byte big-endian CID (`<CCCC>`) to its UTF-16BE Unicode scalar value(s) (`<UUUU>` / surrogate
/// pair for non-BMP), chunked into `<= 100` entries per `beginbfchar` block.
pub(super) fn build_tounicode_cmap(usage: &EmbeddedFaceUsage) -> String {
    let mut cmap = String::with_capacity(512 + usage.cid_map.len() * 18);
    cmap.push_str(
        "/CIDInit /ProcSet findresource begin\n\
         12 dict begin\n\
         begincmap\n\
         /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n\
         /CMapName /Adobe-Identity-UCS def\n\
         /CMapType 2 def\n\
         1 begincodespacerange\n\
         <0000> <FFFF>\n\
         endcodespacerange\n",
    );
    let entries: Vec<(u16, &str)> = usage.cid_map.iter().filter(|(_, (_, _, s))| !s.is_empty()).map(|(&cid, (_, _, s))| (cid, s.as_str())).collect();
    for chunk in entries.chunks(100) {
        let _ = writeln!(cmap, "{} beginbfchar", chunk.len());
        for &(cid, text) in chunk {
            let _ = write!(cmap, "<{cid:04X}> <");
            for u in text.encode_utf16() {
                let _ = write!(cmap, "{u:04X}");
            }
            cmap.push_str(">\n");
        }
        cmap.push_str("endbfchar\n");
    }
    cmap.push_str(
        "endcmap\n\
         CMapName currentdict /CMap defineresource pop\n\
         end\n\
         end\n",
    );
    cmap
}

fn format_cid_widths_array(usage: &EmbeddedFaceUsage) -> String {
    let mut out = String::with_capacity(usage.cid_map.len() * 10 + 4);
    let mut iter = usage.cid_map.iter().peekable();
    let mut first_run = true;
    while let Some((&start_cid, &(_, first_w, _))) = iter.next() {
        if !first_run {
            out.push(' ');
        }
        first_run = false;
        let _ = write!(out, "{start_cid} [");
        format_pdf_width_1000(&mut out, first_w);
        let mut prev_cid = start_cid;
        while let Some(&(&next_cid, &(_, next_w, _))) = iter.peek() {
            if next_cid == prev_cid.saturating_add(1) {
                out.push(' ');
                format_pdf_width_1000(&mut out, next_w);
                prev_cid = next_cid;
                let _ = iter.next();
            } else {
                break;
            }
        }
        out.push(']');
    }
    out
}

/// Object IDs for a composite Type0 / CIDFontType2 embedded TrueType face (`R32.2`).
#[derive(Debug, Clone, Copy)]
pub(super) struct Type0FontObjIds {
    pub(super) type0_id: usize,
    pub(super) cid_id: usize,
    pub(super) desc_id: usize,
    pub(super) stream_id: usize,
    pub(super) cid_to_gid_id: usize,
    pub(super) tounicode_id: usize,
}

/// Emit the 6 PDF objects for a composite `Type0` / `CIDFontType2` TrueType face
/// (`Type0` Font, `CIDFontType2` descendant, `FontDescriptor`, compressed `FontFile2`, compressed
/// `CIDToGIDMap`, and compressed `ToUnicode` CMap).
pub(super) fn write_type0_truetype_font_objects(pdf: &mut Vec<u8>, offsets: &mut [usize], entry: &DocEmbeddedFace<'_>, ids: Type0FontObjIds) {
    let face = entry.face;
    let info = face.info();
    let pdf_font_name = entry.pdf_font_name.as_str();

    let type0_dict = format!(
        "<< /Type /Font /Subtype /Type0 /BaseFont /{} /Encoding /Identity-H /DescendantFonts [{} 0 R] /ToUnicode {} 0 R >>\n",
        pdf_font_name, ids.cid_id, ids.tounicode_id
    );
    write_pdf_obj(pdf, offsets, ids.type0_id, type0_dict.as_bytes());

    let default_w = face.default_width_1000();
    let default_w_int = if default_w.is_finite() { default_w.round() as i64 } else { 1000 };
    let widths_str = format_cid_widths_array(entry.usage);
    let cid_dict = format!(
        "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /{} /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor {} 0 R /CIDToGIDMap {} 0 R /DW {} /W [{}] >>\n",
        pdf_font_name, ids.desc_id, ids.cid_to_gid_id, default_w_int, widths_str
    );
    write_pdf_obj(pdf, offsets, ids.cid_id, cid_dict.as_bytes());

    let flags = if info.flags == 0 { 32 } else { info.flags };
    let [b0, b1, b2, b3] = info.bbox_1000;
    let italic_str =
        if info.italic_angle.is_finite() && info.italic_angle.abs() >= 0.05 { format!("{:.2}", info.italic_angle) } else { String::from("0") };
    let desc_dict = format!(
        "<< /Type /FontDescriptor /FontName /{} /Flags {} /FontBBox [{} {} {} {}] /ItalicAngle {} /Ascent {} /Descent {} /CapHeight {} /StemV {} /FontFile2 {} 0 R >>\n",
        pdf_font_name, flags, b0, b1, b2, b3, italic_str, info.ascender_1000, info.descender_1000, info.cap_height_1000, info.stem_v, ids.stream_id
    );
    write_pdf_obj(pdf, offsets, ids.desc_id, desc_dict.as_bytes());

    let font_header =
        format!("<< /Length {} /Length1 {} /Filter /FlateDecode >>\nstream\n", entry.compressed_font.len(), entry.uncompressed_font_len);
    write_pdf_stream_obj(pdf, offsets, ids.stream_id, &font_header, &entry.compressed_font);

    let ctg_header = format!("<< /Length {} /Filter /FlateDecode >>\nstream\n", entry.compressed_cid_to_gid.len());
    write_pdf_stream_obj(pdf, offsets, ids.cid_to_gid_id, &ctg_header, &entry.compressed_cid_to_gid);

    let cmap_header = format!("<< /Length {} /Filter /FlateDecode >>\nstream\n", entry.compressed_tounicode.len());
    write_pdf_stream_obj(pdf, offsets, ids.tounicode_id, &cmap_header, &entry.compressed_tounicode);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum PdfFontId {
    Helvetica,
    HelveticaBold,
    HelveticaOblique,
    Symbol,
    HelveticaBoldOblique,
    EmbeddedRegular,
    EmbeddedBold,
    EmbeddedItalic,
    EmbeddedBoldItalic,
}

impl PdfFontId {
    pub(super) const fn tag(self) -> &'static str {
        match self {
            Self::Helvetica => "F1",
            Self::HelveticaBold => "F2",
            Self::HelveticaOblique => "F3",
            Self::Symbol => "F4",
            Self::HelveticaBoldOblique => "F5",
            Self::EmbeddedRegular => "F6",
            Self::EmbeddedBold => "F7",
            Self::EmbeddedItalic => "F8",
            Self::EmbeddedBoldItalic => "F9",
        }
    }

    pub(super) const fn is_embedded_truetype(self) -> bool {
        matches!(self, Self::EmbeddedRegular | Self::EmbeddedBold | Self::EmbeddedItalic | Self::EmbeddedBoldItalic)
    }

    pub(super) const fn from_style(weight: SpanWeight, slope: SpanSlope) -> Self {
        match (weight, slope) {
            (SpanWeight::Regular, SpanSlope::Upright) => Self::Helvetica,
            (SpanWeight::Bold, SpanSlope::Upright) => Self::HelveticaBold,
            (SpanWeight::Regular, SpanSlope::Italic) => Self::HelveticaOblique,
            (SpanWeight::Bold, SpanSlope::Italic) => Self::HelveticaBoldOblique,
        }
    }
}

/// Encoded glyph payload for a selectable PDF text run (`R32.2`).
pub(super) enum PdfTextEncoding {
    /// Standard-14 Type1 single-byte string (WinAnsi or Symbol), emitted as `(...) Tj`.
    SingleByte(Vec<u8>),
    /// Composite Type0 `/Identity-H` OpenType-shaped run emitted as `<CCCC...> Tj` or
    /// `[<CCCC...> adj <CCCC...>] TJ`, carrying nominal `/W` widths, `TJ` kerning/positioning
    /// adjustments, and `/ToUnicode` cluster strings.
    ShapedIdentity { glyphs: Vec<ShapedPdfGlyph>, trailing_adj_1000: f64 },
}

impl PdfTextEncoding {
    pub(super) fn is_empty(&self) -> bool {
        match self {
            Self::SingleByte(b) => b.is_empty(),
            Self::ShapedIdentity { glyphs, .. } => glyphs.is_empty(),
        }
    }
}

pub(super) enum SpanPdfSegment {
    PdfText { font: PdfFontId, encoding: PdfTextEncoding, width_pt: f64 },
    Outlined(String),
}

fn push_outlined_text(segments: &mut Vec<SpanPdfSegment>, text: &str) {
    if let Some(SpanPdfSegment::Outlined(existing)) = segments.last_mut() {
        existing.push_str(text);
    } else {
        segments.push(SpanPdfSegment::Outlined(text.to_owned()));
    }
}

pub(super) fn split_span_into_pdf_segments(
    span: &RichSpan,
    base_font_size_pt: f64,
    embedded_face: Option<&EmbeddedTrueTypeFace<'_>>,
    typography: &ExportTypography,
) -> Vec<SpanPdfSegment> {
    let has_primary_face = typography.has_primary_face();
    let size_pt = effective_span_font_size(base_font_size_pt, span);
    let core14_font = PdfFontId::from_style(span.weight, span.slope);
    let family_kind = span.font_family.as_deref().map(FontFamilyKind::from_family_name);
    // Any explicit non-default font family not satisfied by the embedded primary face must flow
    // through ExportTypography so named fonts (e.g. Georgia, Courier New, Verdana) are resolved or
    // warned about instead of silently drawing in the primary export font (`CB-1780`).
    let force_outlined_family = matches!(family_kind, Some(FontFamilyKind::ScientificSerif | FontFamilyKind::UiMono))
        || !typography.primary_face_satisfies_family(span.font_family.as_deref(), span.weight, span.slope);
    let tabular_nums = matches!(family_kind, Some(FontFamilyKind::GridTabular));
    let mut segments: Vec<SpanPdfSegment> = Vec::new();
    let mut embedded_run = String::new();
    let normalized: String = span.text.nfc().filter(|&ch| !is_invisible_ignorable_char(ch)).collect();
    let mut chars = normalized.chars().peekable();

    while let Some(ch) = chars.next() {
        if matches!(ch, '\n' | '\r') {
            continue;
        }
        if ch == '\t' {
            if !force_outlined_family
                && let Some(face) = embedded_face
                && face.lookup_unicode_glyph(' ').is_some()
            {
                embedded_run.push_str("    ");
            } else {
                flush_embedded_run(&mut segments, &mut embedded_run, embedded_face, size_pt, tabular_nums);
                if !force_outlined_family && !has_primary_face {
                    let w = size_pt * core14_advance_em(' ', span.weight, span.slope);
                    for _ in 0..4 {
                        push_pdf_segment_byte(&mut segments, core14_font, b' ', w);
                    }
                } else {
                    push_outlined_text(&mut segments, "    ");
                }
            }
            continue;
        }
        if chars.peek().is_some_and(|&next| is_combining_mark(next)) {
            let mut cluster = String::new();
            cluster.push(ch);
            while let Some(&next) = chars.peek() {
                if is_combining_mark(next) {
                    cluster.push(next);
                    chars.next();
                } else {
                    break;
                }
            }
            if !force_outlined_family
                && let Some(face) = embedded_face
                && cluster.chars().all(|c| face.lookup_unicode_glyph(c).is_some())
            {
                embedded_run.push_str(&cluster);
            } else {
                flush_embedded_run(&mut segments, &mut embedded_run, embedded_face, size_pt, tabular_nums);
                push_outlined_text(&mut segments, &cluster);
            }
            continue;
        }

        if !force_outlined_family
            && let Some(face) = embedded_face
            && face.lookup_unicode_glyph(ch).is_some()
        {
            embedded_run.push(ch);
        } else {
            flush_embedded_run(&mut segments, &mut embedded_run, embedded_face, size_pt, tabular_nums);
            if !force_outlined_family
                && !has_primary_face
                && let Some(sym_byte) = symbol_font_byte(ch)
            {
                let w = size_pt * core14_advance_em(ch, span.weight, span.slope);
                push_pdf_segment_byte(&mut segments, PdfFontId::Symbol, sym_byte, w);
            } else if !force_outlined_family
                && !has_primary_face
                && let Some(win_byte) = try_winansi_font_byte(ch)
            {
                let w = size_pt * core14_advance_em(ch, span.weight, span.slope);
                push_pdf_segment_byte(&mut segments, core14_font, win_byte, w);
            } else {
                let mut utf8 = [0_u8; 4];
                push_outlined_text(&mut segments, ch.encode_utf8(&mut utf8));
            }
        }
    }
    flush_embedded_run(&mut segments, &mut embedded_run, embedded_face, size_pt, tabular_nums);
    segments
}

fn flush_embedded_run(
    segments: &mut Vec<SpanPdfSegment>,
    embedded_run: &mut String,
    embedded_face: Option<&EmbeddedTrueTypeFace<'_>>,
    size_pt: f64,
    tabular_nums: bool,
) {
    if embedded_run.is_empty() {
        return;
    }
    let Some(face) = embedded_face else {
        embedded_run.clear();
        return;
    };
    if let Some(shaped) = shape_embedded_pdf_run(face, embedded_run, size_pt, tabular_nums) {
        segments.push(SpanPdfSegment::PdfText {
            font: face.canonical_font_id(),
            encoding: PdfTextEncoding::ShapedIdentity { glyphs: shaped.glyphs, trailing_adj_1000: shaped.trailing_adj_1000 },
            width_pt: shaped.width_pt,
        });
    } else {
        let mut glyphs = Vec::with_capacity(embedded_run.len());
        let mut width_pt = 0.0_f64;
        for ch in embedded_run.chars() {
            if let Some((gid, adv_em, w_1000)) = face.lookup_unicode_glyph(ch) {
                glyphs.push(ShapedPdfGlyph { gid, width_1000: w_1000, x_adj_before_1000: 0.0, y_offset_em: 0.0, unicode: ch.to_string() });
                width_pt += adv_em * size_pt;
            }
        }
        if !glyphs.is_empty() {
            segments.push(SpanPdfSegment::PdfText {
                font: face.canonical_font_id(),
                encoding: PdfTextEncoding::ShapedIdentity { glyphs, trailing_adj_1000: 0.0 },
                width_pt,
            });
        }
    }
    embedded_run.clear();
}

fn push_pdf_segment_byte(segments: &mut Vec<SpanPdfSegment>, font: PdfFontId, byte: u8, char_width_pt: f64) {
    if let Some(SpanPdfSegment::PdfText { font: prev_font, encoding: PdfTextEncoding::SingleByte(bytes), width_pt }) = segments.last_mut()
        && *prev_font == font
    {
        bytes.push(byte);
        *width_pt += char_width_pt;
    } else {
        segments.push(SpanPdfSegment::PdfText { font, encoding: PdfTextEncoding::SingleByte(vec![byte]), width_pt: char_width_pt });
    }
}

pub(super) enum PreparedPdfSegment {
    PdfText { font: PdfFontId, encoding: PdfTextEncoding, width_pt: f64 },
    Outlined { glyphs: Vec<PositionedGlyphOutline>, actual_text: String, width_pt: f64 },
}

pub(super) struct PreparedSpan<'a> {
    pub(super) span: &'a RichSpan,
    pub(super) color: Rgba8,
    pub(super) width_pt: f64,
    pub(super) segments: Vec<PreparedPdfSegment>,
}

pub(super) struct SelectableSpanSpec<'a> {
    pub(super) span: &'a RichSpan,
    pub(super) logical_text: &'a str,
    pub(super) is_rtl: bool,
    pub(super) base_color: Rgba8,
    pub(super) base_font_size_pt: f64,
}

pub(super) fn prepare_selectable_span<'a>(
    spec: SelectableSpanSpec<'a>,
    embedded_fonts: &EmbeddedPdfFonts<'_>,
    typography: &ExportTypography,
    mut fallbacks: Option<&mut Vec<ExportFallbackEvent>>,
    text_ctx: &mut TextLayoutContext,
) -> PreparedSpan<'a> {
    let SelectableSpanSpec { span, logical_text, is_rtl, base_color, base_font_size_pt } = spec;
    let color = span.color.unwrap_or(base_color);
    if span.text.is_empty() {
        return PreparedSpan { span, color, width_pt: 0.0, segments: Vec::new() };
    }
    let embedded_face = embedded_fonts.face_for_style(span.weight, span.slope);
    let raw_segs = split_span_into_pdf_segments(span, base_font_size_pt, embedded_face, typography);
    let mut width_pt = 0.0_f64;
    let mut segments = Vec::with_capacity(if color.a == 0 { 0 } else { raw_segs.len() });
    for seg in raw_segs {
        match seg {
            SpanPdfSegment::PdfText { font, encoding, width_pt: seg_w } => {
                width_pt += seg_w;
                if color.a > 0 {
                    segments.push(PreparedPdfSegment::PdfText { font, encoding, width_pt: seg_w });
                }
            }
            SpanPdfSegment::Outlined(slice) => {
                let (glyphs, seg_w) = build_outlined_fallback_glyphs(&slice, span, base_font_size_pt, typography, fallbacks.as_deref_mut(), text_ctx);
                width_pt += seg_w;
                if color.a > 0 {
                    let actual_text = if !is_rtl {
                        slice
                    } else if slice.len() == span.text.len() {
                        logical_text.to_owned()
                    } else {
                        logical_rtl_slice(&slice)
                    };
                    segments.push(PreparedPdfSegment::Outlined { glyphs, actual_text, width_pt: seg_w });
                }
            }
        }
    }
    PreparedSpan { span, color, width_pt, segments }
}

fn build_outlined_fallback_glyphs(
    slice: &str,
    span: &RichSpan,
    base_font_size_pt: f64,
    typography: &ExportTypography,
    fallbacks: Option<&mut Vec<ExportFallbackEvent>>,
    text_ctx: &mut TextLayoutContext,
) -> (Vec<PositionedGlyphOutline>, f64) {
    let single_span = RichText::new(vec![RichSpan { text: slice.to_owned(), ..span.clone() }]);
    let glyphs =
        outline_visual_rich_text_rotated_with_typography_and_ctx(&single_span, (0.0, 0.0), base_font_size_pt, 0.0, typography, fallbacks, text_ctx);
    let pen_x = glyphs.iter().map(|g| if g.advance_x_pt.is_finite() { g.advance_x_pt } else { 0.0 }).sum();
    (glyphs, pen_x)
}

/// Adobe Type 1 Symbol font encoding map (PDF Reference Appendix D.4).
/// Covers full uppercase/lowercase Greek (`Α..Ω`, `α..ω`, variants `ϑ`, `ϒ`, `ϕ`, `ϖ`, `ς`) and
/// scientific mathematical operators (`±`, `≤`, `≥`, `×`, `÷`, `≈`, `≠`, `≡`, `∝`, `∞`, `µ`, `−`, `°`,
/// `⋅`, `√`, `∑`, `∏`, `∫`, `∂`, `∇`, arrows, and set/logic symbols).
fn symbol_font_byte(ch: char) -> Option<u8> {
    let code = match ch {
        // Uppercase Greek
        'Α' => 0x41,
        'Β' => 0x42,
        'Γ' => 0x47,
        'Δ' | '\u{2206}' => 0x44,
        'Ε' => 0x45,
        'Ζ' => 0x5A,
        'Η' => 0x48,
        'Θ' => 0x51,
        'Ι' => 0x49,
        'Κ' => 0x4B,
        'Λ' => 0x4C,
        'Μ' => 0x4D,
        'Ν' => 0x4E,
        'Ξ' => 0x58,
        'Ο' => 0x4F,
        'Π' => 0x50,
        'Ρ' => 0x52,
        'Σ' => 0x53,
        'Τ' => 0x54,
        'Υ' => 0x55,
        'ϒ' => 0xA1,
        'Φ' => 0x46,
        'Χ' => 0x43,
        'Ψ' => 0x59,
        'Ω' | '\u{2126}' => 0x57,
        // Lowercase Greek & micro sign
        'α' => 0x61,
        'β' => 0x62,
        'γ' => 0x67,
        'δ' => 0x64,
        'ε' | 'ϵ' => 0x65,
        'ζ' => 0x7A,
        'η' => 0x68,
        'θ' => 0x71,
        'ϑ' => 0x4A,
        'ι' => 0x69,
        'κ' => 0x6B,
        'λ' => 0x6C,
        'μ' | 'µ' => 0x6D,
        'ν' => 0x6E,
        'ξ' => 0x78,
        'ο' => 0x6F,
        'π' => 0x70,
        'ρ' => 0x72,
        'ς' => 0x56,
        'σ' => 0x73,
        'τ' => 0x74,
        'υ' => 0x75,
        'φ' => 0x66,
        'ϕ' => 0x6A,
        'χ' => 0x63,
        'ψ' => 0x79,
        'ω' => 0x77,
        'ϖ' => 0x76,
        // Scientific math & relational operators
        '∀' => 0x22,
        '∃' => 0x24,
        '∋' => 0x27,
        '∗' => 0x2A,
        '−' => 0x2D,
        '≅' => 0x40,
        '∴' => 0x5C,
        '⊥' => 0x5E,
        '∼' => 0x7E,
        '′' => 0xA2,
        '≤' => 0xA3,
        '⁄' => 0xA4,
        '∞' => 0xA5,
        '↔' => 0xAB,
        '←' => 0xAC,
        '↑' => 0xAD,
        '→' => 0xAE,
        '↓' => 0xAF,
        '°' => 0xB0,
        '±' => 0xB1,
        '″' => 0xB2,
        '≥' => 0xB3,
        '×' => 0xB4,
        '∝' => 0xB5,
        '∂' => 0xB6,
        '÷' => 0xB8,
        '≠' => 0xB9,
        '≡' => 0xBA,
        '≈' => 0xBB,
        '⊗' => 0xC4,
        '⊕' => 0xC5,
        '∅' => 0xC6,
        '∩' => 0xC7,
        '∪' => 0xC8,
        '⊃' => 0xC9,
        '⊇' => 0xCA,
        '⊄' => 0xCB,
        '⊂' => 0xCC,
        '⊆' => 0xCD,
        '∈' => 0xCE,
        '∉' => 0xCF,
        '∠' => 0xD0,
        '∇' => 0xD1,
        '∏' => 0xD5,
        '√' => 0xD6,
        '⋅' => 0xD7,
        '¬' => 0xD8,
        '∧' => 0xD9,
        '∨' => 0xDA,
        '⇔' => 0xDB,
        '⇐' => 0xDC,
        '⇑' => 0xDD,
        '⇒' => 0xDE,
        '⇓' => 0xDF,
        '◊' => 0xE0,
        '∑' => 0xE5,
        '∫' => 0xF2,
        _ => return None,
    };
    Some(code)
}

/// WinAnsiEncoding (`Windows-1252`) single-byte character encoder (PDF Appendix D.2).
/// Returns `None` for characters outside Windows-1252 so non-WinAnsi glyphs render via vector outlines.
fn try_winansi_font_byte(ch: char) -> Option<u8> {
    let byte = match ch {
        c if (' '..='~').contains(&c) => c as u8,
        '€' => 0x80,
        '‚' => 0x82,
        'ƒ' => 0x83,
        '„' => 0x84,
        '…' => 0x85,
        '†' => 0x86,
        '‡' => 0x87,
        'ˆ' => 0x88,
        '‰' => 0x89,
        'Š' => 0x8A,
        '‹' => 0x8B,
        'Œ' => 0x8C,
        'Ž' => 0x8E,
        '‘' => 0x91,
        '’' => 0x92,
        '“' => 0x93,
        '”' => 0x94,
        '•' => 0x95,
        '–' => 0x96,
        '—' => 0x97,
        '˜' => 0x98,
        '™' => 0x99,
        'š' => 0x9A,
        '›' => 0x9B,
        'œ' => 0x9C,
        'ž' => 0x9E,
        'Ÿ' => 0x9F,
        c if ('\u{00A0}'..='\u{00FF}').contains(&c) && c != '\u{00AD}' => c as u8,
        _ => return None,
    };
    Some(byte)
}

pub(super) fn write_pdf_bytes_literal(out: &mut String, bytes: &[u8]) {
    out.push('(');
    for &b in bytes {
        match b {
            b'\\' => out.push_str("\\\\"),
            b'(' => out.push_str("\\("),
            b')' => out.push_str("\\)"),
            0x20..=0x7E => out.push(b as char),
            other => {
                let _ = write!(out, "\\{other:03o}");
            }
        }
    }
    out.push(')');
}

pub(super) fn effective_span_font_size(base_font_size_pt: f64, span: &RichSpan) -> f64 {
    (base_font_size_pt * effective_span_scale(span)).max(0.5)
}

#[cfg(test)]
impl<'a> EmbeddedTrueTypeFace<'a> {
    pub(super) fn stub_for_subset_test(raw_bytes: &'a [u8], info: TrueTypeFontInfo, ps_name: &str) -> Self {
        Self {
            raw_bytes,
            parsed: None,
            harf_font_cached: None,
            harf_font_owned: OnceLock::new(),
            info,
            ps_name: ps_name.to_owned(),
            canonical_font_id: PdfFontId::EmbeddedRegular,
            is_natively_bold: false,
            is_natively_italic: false,
            should_subset: true,
        }
    }
}
