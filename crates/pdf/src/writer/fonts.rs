use std::collections::BTreeMap;
use std::fmt::Write as FmtWrite;
use std::sync::OnceLock;

use curvebook_math::SafeClamp;
use curvebook_palette::Rgba8;
use curvebook_text::metrics::{core14_advance_em, is_combining_mark};
use curvebook_text::{
    ExportFallbackEvent, ExportTypography, PositionedGlyphOutline, RichSpan, RichText, SpanSlope, SpanWeight, TrueTypeFont, TrueTypeFontInfo,
    effective_span_scale, is_invisible_ignorable_char, outline_visual_rich_text_rotated_with_typography,
};
use unicode_normalization::UnicodeNormalization;

use super::{MAX_PDF_OUTPUT_BYTES, PdfError, compress_slice_bounded, write_pdf_obj, write_pdf_stream_obj};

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
    info: TrueTypeFontInfo,
    ps_name: String,
    canonical_font_id: PdfFontId,
    is_natively_bold: bool,
    is_natively_italic: bool,
    precompressed: Option<&'static [u8]>,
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

    pub(super) const fn precompressed(&self) -> Option<&'static [u8]> {
        self.precompressed
    }

    /// Look up the TrueType glyph ID, quantized advance width in ems, and 1000-unit PDF `/W` width
    /// (rounded to 3 decimal places in glyph space) for `ch`.
    ///
    /// Both PDF `/W` entries and cursor/anchor placement use the exact same quantized width so
    /// layout never drifts from PDF viewer glyph painting across long runs.
    /// Returns `None` when `ch` is unmapped (`.notdef` / GID 0) in this face's Unicode `cmap`.
    pub(super) fn lookup_unicode_glyph(&self, ch: char) -> Option<(u16, f64, f64)> {
        let ttf = TrueTypeFont::parse(self.raw_bytes)?;
        let gid = ttf.glyph_id(ch)?;
        let adv_em = ttf.advance_em_for_gid(gid)?;
        let w_1000 = quantize_pdf_width_1000(adv_em);
        Some((gid, w_1000 / 1000.0, w_1000))
    }

    /// Default 1000-unit advance width (`/DW`) for CIDFontType2 (`.notdef` advance or `556` fallback).
    pub(super) fn default_width_1000(&self) -> f64 {
        TrueTypeFont::parse(self.raw_bytes).and_then(|ttf| ttf.advance_em_for_gid(0)).map_or(556.0, quantize_pdf_width_1000)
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
/// Sequential 16-bit CIDs starting at `1` are keyed by `(gid, char)` so distinct Unicode scalars
/// sharing a single TrueType glyph (such as `µ` U+00B5 and `μ` U+03BC) receive distinct CIDs,
/// map to the same GID in `/CIDToGIDMap`, and preserve their exact Unicode scalar in `/ToUnicode`.
pub(super) struct EmbeddedFaceUsage {
    key_to_cid: BTreeMap<(u16, char), u16>,
    /// Sorted map from allocated `cid` (`>= 1`) -> `(gid, width_1000, unicode_scalar)`.
    pub(super) cid_map: BTreeMap<u16, (u16, f64, char)>,
    next_cid: u16,
}

impl Default for EmbeddedFaceUsage {
    fn default() -> Self {
        Self { key_to_cid: BTreeMap::new(), cid_map: BTreeMap::new(), next_cid: 1 }
    }
}

impl EmbeddedFaceUsage {
    pub(super) fn allocate(&mut self, gid: u16, width_1000: f64, ch: char) -> Result<u16, PdfError> {
        if let Some(&cid) = self.key_to_cid.get(&(gid, ch)) {
            return Ok(cid);
        }
        if self.next_cid == 0 {
            return Err(PdfError::ResourceLimit { message: String::from("embedded PDF font exceeded 65,535 distinct (glyph, Unicode) CID entries") });
        }
        let cid = self.next_cid;
        self.next_cid = self.next_cid.wrapping_add(1);
        self.key_to_cid.insert((gid, ch), cid);
        self.cid_map.insert(cid, (gid, width_1000, ch));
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
    info: TrueTypeFontInfo,
    ps_name: String,
    canonical_font_id: PdfFontId,
    is_natively_bold: bool,
    is_natively_italic: bool,
    compressed: Vec<u8>,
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
        let mut faces = Vec::with_capacity(resolved.faces.len());
        let mut slot_remap: Vec<Option<usize>> = Vec::with_capacity(resolved.faces.len());
        for face in resolved.faces {
            let Ok(compressed) = compress_slice_bounded(face.raw_bytes, MAX_PDF_OUTPUT_BYTES, "embedded PDF font") else {
                slot_remap.push(None);
                continue;
            };
            let new_idx = faces.len();
            faces.push(CachedBundledPdfFace {
                raw_bytes: face.raw_bytes,
                info: face.info,
                ps_name: face.ps_name,
                canonical_font_id: face.canonical_font_id,
                is_natively_bold: face.is_natively_bold,
                is_natively_italic: face.is_natively_italic,
                compressed,
            });
            slot_remap.push(Some(new_idx));
        }
        let mut slot_face = [None; 4];
        for (dst, src) in slot_face.iter_mut().zip(resolved.slot_face.iter()) {
            *dst = src.and_then(|old_idx| slot_remap.get(old_idx).copied().flatten());
        }
        CachedBundledPdfFonts { faces, slot_face }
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
            info,
            ps_name,
            canonical_font_id: slot.pdf_font_id(),
            is_natively_bold,
            is_natively_italic,
            precompressed: None,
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
                info: c.info.clone(),
                ps_name: c.ps_name.clone(),
                canonical_font_id: c.canonical_font_id,
                is_natively_bold: c.is_natively_bold,
                is_natively_italic: c.is_natively_italic,
                precompressed: Some(c.compressed.as_slice()),
            })
            .collect();
        return Ok(EmbeddedPdfFonts { faces, slot_face: cached.slot_face });
    }
    resolve_embedded_pdf_fonts_uncached(typography, max_raw_bytes)
}

/// Build the raw big-endian `/CIDToGIDMap` stream (ISO 32000-1 §9.7.4.2) of `2 * (max_cid + 1)`
/// bytes where entry `cid` holds the 2-byte big-endian TrueType GID (CID 0 -> GID 0).
pub(super) fn build_cid_to_gid_map(usage: &EmbeddedFaceUsage) -> Vec<u8> {
    let max_cid = usage.cid_map.keys().next_back().copied().unwrap_or(0);
    let entry_count = usize::from(max_cid) + 1;
    let mut bytes = vec![0u8; entry_count * 2];
    for (&cid, &(gid, _, _)) in &usage.cid_map {
        let offset = usize::from(cid) * 2;
        if let Some(dst) = bytes.get_mut(offset..offset + 2) {
            dst.copy_from_slice(&gid.to_be_bytes());
        }
    }
    bytes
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
    let entries: Vec<(u16, char)> = usage.cid_map.iter().map(|(&cid, &(_, _, ch))| (cid, ch)).collect();
    for chunk in entries.chunks(100) {
        let _ = writeln!(cmap, "{} beginbfchar", chunk.len());
        for &(cid, ch) in chunk {
            let mut utf16 = [0u16; 2];
            let units = ch.encode_utf16(&mut utf16);
            let _ = write!(cmap, "<{cid:04X}> <");
            for &u in units.iter() {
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

/// Emit the 6 PDF objects for a whole-font composite `Type0` / `CIDFontType2` TrueType face
/// (`Type0` Font, `CIDFontType2` descendant, `FontDescriptor`, compressed `FontFile2`, compressed
/// `CIDToGIDMap`, and compressed `ToUnicode` CMap).
#[allow(clippy::too_many_arguments)]
pub(super) fn write_type0_truetype_font_objects(
    pdf: &mut Vec<u8>,
    offsets: &mut [usize],
    face: &EmbeddedTrueTypeFace<'_>,
    usage: &EmbeddedFaceUsage,
    compressed_font_bytes: &[u8],
    compressed_cid_to_gid_bytes: &[u8],
    compressed_tounicode_bytes: &[u8],
    ids: Type0FontObjIds,
) {
    let info = face.info();
    let ps_name = face.ps_name();

    let type0_dict = format!(
        "<< /Type /Font /Subtype /Type0 /BaseFont /{} /Encoding /Identity-H /DescendantFonts [{} 0 R] /ToUnicode {} 0 R >>\n",
        ps_name, ids.cid_id, ids.tounicode_id
    );
    write_pdf_obj(pdf, offsets, ids.type0_id, type0_dict.as_bytes());

    let default_w = face.default_width_1000();
    let default_w_int = if default_w.is_finite() { default_w.round() as i64 } else { 1000 };
    let widths_str = format_cid_widths_array(usage);
    let cid_dict = format!(
        "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /{} /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor {} 0 R /CIDToGIDMap {} 0 R /DW {} /W [{}] >>\n",
        ps_name, ids.desc_id, ids.cid_to_gid_id, default_w_int, widths_str
    );
    write_pdf_obj(pdf, offsets, ids.cid_id, cid_dict.as_bytes());

    let flags = if info.flags == 0 { 32 } else { info.flags };
    let [b0, b1, b2, b3] = info.bbox_1000;
    let italic_str =
        if info.italic_angle.is_finite() && info.italic_angle.abs() >= 0.05 { format!("{:.2}", info.italic_angle) } else { String::from("0") };
    let desc_dict = format!(
        "<< /Type /FontDescriptor /FontName /{} /Flags {} /FontBBox [{} {} {} {}] /ItalicAngle {} /Ascent {} /Descent {} /CapHeight {} /StemV {} /FontFile2 {} 0 R >>\n",
        ps_name, flags, b0, b1, b2, b3, italic_str, info.ascender_1000, info.descender_1000, info.cap_height_1000, info.stem_v, ids.stream_id
    );
    write_pdf_obj(pdf, offsets, ids.desc_id, desc_dict.as_bytes());

    let font_header = format!("<< /Length {} /Length1 {} /Filter /FlateDecode >>\nstream\n", compressed_font_bytes.len(), face.raw_bytes().len());
    write_pdf_stream_obj(pdf, offsets, ids.stream_id, &font_header, compressed_font_bytes);

    let ctg_header = format!("<< /Length {} /Filter /FlateDecode >>\nstream\n", compressed_cid_to_gid_bytes.len());
    write_pdf_stream_obj(pdf, offsets, ids.cid_to_gid_id, &ctg_header, compressed_cid_to_gid_bytes);

    let cmap_header = format!("<< /Length {} /Filter /FlateDecode >>\nstream\n", compressed_tounicode_bytes.len());
    write_pdf_stream_obj(pdf, offsets, ids.tounicode_id, &cmap_header, compressed_tounicode_bytes);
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
    /// Composite Type0 `/Identity-H` 2-byte big-endian CIDs, emitted as `<CCCC...> Tj`,
    /// carrying `(gid, width_1000, unicode_char)` for `/CIDToGIDMap`, `/W`, and `/ToUnicode`.
    IdentityGids(Vec<(u16, f64, char)>),
}

impl PdfTextEncoding {
    pub(super) fn is_empty(&self) -> bool {
        match self {
            Self::SingleByte(b) => b.is_empty(),
            Self::IdentityGids(g) => g.is_empty(),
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
    has_primary_face: bool,
) -> Vec<SpanPdfSegment> {
    let size_pt = effective_span_font_size(base_font_size_pt, span);
    let core14_font = PdfFontId::from_style(span.weight, span.slope);
    let mut segments: Vec<SpanPdfSegment> = Vec::new();
    let normalized: String = span.text.nfc().filter(|&ch| !is_invisible_ignorable_char(ch)).collect();
    let mut chars = normalized.chars().peekable();

    while let Some(ch) = chars.next() {
        if matches!(ch, '\n' | '\r') {
            continue;
        }
        if ch == '\t' {
            if let Some(face) = embedded_face
                && let Some((gid, adv_em, w_1000)) = face.lookup_unicode_glyph(' ')
            {
                let w = adv_em * size_pt;
                for _ in 0..4 {
                    push_pdf_segment_gid(&mut segments, face.canonical_font_id(), gid, w_1000, ' ', w);
                }
            } else if !has_primary_face {
                let w = size_pt * core14_advance_em(' ', span.weight, span.slope);
                for _ in 0..4 {
                    push_pdf_segment_byte(&mut segments, core14_font, b' ', w);
                }
            } else {
                push_outlined_text(&mut segments, "    ");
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
            push_outlined_text(&mut segments, &cluster);
            continue;
        }

        if let Some(face) = embedded_face
            && let Some((gid, adv_em, w_1000)) = face.lookup_unicode_glyph(ch)
        {
            let w = adv_em * size_pt;
            push_pdf_segment_gid(&mut segments, face.canonical_font_id(), gid, w_1000, ch, w);
        } else if !has_primary_face && let Some(sym_byte) = symbol_font_byte(ch) {
            let w = size_pt * core14_advance_em(ch, span.weight, span.slope);
            push_pdf_segment_byte(&mut segments, PdfFontId::Symbol, sym_byte, w);
        } else if !has_primary_face && let Some(win_byte) = try_winansi_font_byte(ch) {
            let w = size_pt * core14_advance_em(ch, span.weight, span.slope);
            push_pdf_segment_byte(&mut segments, core14_font, win_byte, w);
        } else {
            let mut utf8 = [0_u8; 4];
            push_outlined_text(&mut segments, ch.encode_utf8(&mut utf8));
        }
    }
    segments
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

fn push_pdf_segment_gid(segments: &mut Vec<SpanPdfSegment>, font: PdfFontId, gid: u16, w_1000: f64, ch: char, char_width_pt: f64) {
    if let Some(SpanPdfSegment::PdfText { font: prev_font, encoding: PdfTextEncoding::IdentityGids(gids), width_pt }) = segments.last_mut()
        && *prev_font == font
    {
        gids.push((gid, w_1000, ch));
        *width_pt += char_width_pt;
    } else {
        segments.push(SpanPdfSegment::PdfText { font, encoding: PdfTextEncoding::IdentityGids(vec![(gid, w_1000, ch)]), width_pt: char_width_pt });
    }
}

pub(super) enum PreparedPdfSegment {
    PdfText { font: PdfFontId, encoding: PdfTextEncoding, width_pt: f64 },
    Outlined { glyphs: Vec<PositionedGlyphOutline>, width_pt: f64 },
}

pub(super) struct PreparedSpan<'a> {
    pub(super) span: &'a RichSpan,
    pub(super) color: Rgba8,
    pub(super) width_pt: f64,
    pub(super) segments: Vec<PreparedPdfSegment>,
}

pub(super) fn prepare_selectable_span<'a>(
    span: &'a RichSpan,
    base_color: Rgba8,
    base_font_size_pt: f64,
    embedded_fonts: &EmbeddedPdfFonts<'_>,
    typography: &ExportTypography,
    mut fallbacks: Option<&mut Vec<ExportFallbackEvent>>,
) -> PreparedSpan<'a> {
    let color = span.color.unwrap_or(base_color);
    if span.text.is_empty() {
        return PreparedSpan { span, color, width_pt: 0.0, segments: Vec::new() };
    }
    let embedded_face = embedded_fonts.face_for_style(span.weight, span.slope);
    let raw_segs = split_span_into_pdf_segments(span, base_font_size_pt, embedded_face, typography.has_primary_face());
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
                let (glyphs, seg_w) = build_outlined_fallback_glyphs(&slice, span, base_font_size_pt, typography, fallbacks.as_deref_mut());
                width_pt += seg_w;
                if color.a > 0 {
                    segments.push(PreparedPdfSegment::Outlined { glyphs, width_pt: seg_w });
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
) -> (Vec<PositionedGlyphOutline>, f64) {
    let single_span = RichText::new(vec![RichSpan { text: slice.to_owned(), ..span.clone() }]);
    let glyphs = outline_visual_rich_text_rotated_with_typography(&single_span, 0.0, 0.0, base_font_size_pt, 0.0, typography, fallbacks);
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
