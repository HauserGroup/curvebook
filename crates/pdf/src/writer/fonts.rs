use std::fmt::Write as FmtWrite;
use std::sync::OnceLock;

use curvebook_palette::Rgba8;
use curvebook_text::glyph_paths::outline_visual_rich_text_rotated_with_fonts_and_ttf;
use curvebook_text::metrics::{core14_advance_em, is_combining_mark};
use curvebook_text::{
    BUNDLED_FONTS, PositionedGlyphOutline, RichSpan, RichText, SpanSlope, SpanWeight, SystemFontSet, TrueTypeFont, TrueTypeFontInfo,
    effective_span_scale, is_invisible_ignorable_char,
};
use unicode_normalization::UnicodeNormalization;

use super::{MAX_PDF_OUTPUT_BYTES, PdfError, PdfExportOptions, compress_slice_bounded, write_pdf_obj, write_pdf_stream_obj};

pub(super) struct EmbeddedTrueTypeFont<'a> {
    raw_bytes: &'a [u8],
    parsed: TrueTypeFont<'a>,
    info: TrueTypeFontInfo,
    ps_name: String,
}

pub(super) struct CachedBundledPdfFont {
    raw_bytes: &'static [u8],
    parsed: TrueTypeFont<'static>,
    info: TrueTypeFontInfo,
    ps_name: String,
    compressed: Vec<u8>,
}

pub(super) enum EmbeddedTrueTypeSource<'a> {
    Cached(&'static CachedBundledPdfFont),
    Custom(Box<EmbeddedTrueTypeFont<'a>>),
}

impl<'a> EmbeddedTrueTypeSource<'a> {
    pub(super) fn raw_bytes(&self) -> &[u8] {
        match self {
            Self::Cached(c) => c.raw_bytes,
            Self::Custom(f) => f.raw_bytes,
        }
    }

    pub(super) fn parsed(&self) -> &TrueTypeFont<'_> {
        match self {
            Self::Cached(c) => &c.parsed,
            Self::Custom(f) => &f.parsed,
        }
    }

    pub(super) fn info(&self) -> &TrueTypeFontInfo {
        match self {
            Self::Cached(c) => &c.info,
            Self::Custom(f) => &f.info,
        }
    }

    pub(super) fn ps_name(&self) -> &str {
        match self {
            Self::Cached(c) => &c.ps_name,
            Self::Custom(f) => &f.ps_name,
        }
    }

    pub(super) fn precompressed(&self) -> Option<&'static [u8]> {
        match self {
            Self::Cached(c) => Some(c.compressed.as_slice()),
            Self::Custom(_) => None,
        }
    }
}

fn cached_bundled_pdf_font() -> Option<&'static CachedBundledPdfFont> {
    static CACHED: OnceLock<Option<CachedBundledPdfFont>> = OnceLock::new();
    CACHED
        .get_or_init(|| {
            let (raw_bytes, parsed, info) = BUNDLED_FONTS.iter().find_map(|&(_, bytes)| {
                let entry = parse_embedded_sfnt(bytes)?;
                entry.2.allows_document_embedding().then_some(entry)
            })?;
            let ps_name = sanitize_pdf_font_name(&info.postscript_name, &info.family_name);
            let compressed = compress_slice_bounded(raw_bytes, MAX_PDF_OUTPUT_BYTES, "embedded PDF font").ok()?;
            Some(CachedBundledPdfFont { raw_bytes, parsed, info, ps_name, compressed })
        })
        .as_ref()
}

fn is_truetype_sfnt(bytes: &[u8]) -> bool {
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

fn parse_embedded_sfnt(bytes: &[u8]) -> Option<(&[u8], TrueTypeFont<'_>, TrueTypeFontInfo)> {
    if !is_truetype_sfnt(bytes) {
        return None;
    }
    let parsed = TrueTypeFont::parse_checked(bytes).ok()?;
    let info = parsed.inspect_info().ok()?;
    Some((bytes, parsed, info))
}

pub(super) fn resolve_embedded_truetype(options: &PdfExportOptions, max_raw_bytes: usize) -> Result<Option<EmbeddedTrueTypeSource<'_>>, PdfError> {
    if let Some(bytes) = options.embedded_truetype_font.as_deref() {
        if bytes.len() > max_raw_bytes {
            return Err(PdfError::ResourceLimit {
                message: format!("embedded PDF TrueType font size {} bytes exceeds maximum {max_raw_bytes} bytes", bytes.len()),
            });
        }
        let Some((raw_bytes, parsed, info)) = parse_embedded_sfnt(bytes) else {
            return Ok(None);
        };
        if !info.allows_document_embedding() {
            return Err(PdfError::InvalidScene {
                message: format!(
                    "TrueType font '{}' forbids document embedding (OS/2 fsType = 0x{:04X}); use a font that permits embedding or enable outline_text",
                    info.family_name, info.fs_type
                ),
            });
        }
        let ps_name = sanitize_pdf_font_name(&info.postscript_name, &info.family_name);
        return Ok(Some(EmbeddedTrueTypeSource::Custom(Box::new(EmbeddedTrueTypeFont { raw_bytes, parsed, info, ps_name }))));
    }
    Ok(cached_bundled_pdf_font().map(EmbeddedTrueTypeSource::Cached))
}

pub(super) fn write_truetype_font_objects(
    pdf: &mut Vec<u8>,
    offsets: &mut [usize],
    ttf: &EmbeddedTrueTypeSource<'_>,
    compressed_bytes: &[u8],
    font_id: usize,
    desc_id: usize,
    stream_id: usize,
) {
    let info = ttf.info();
    let ps_name = ttf.ps_name();
    let mut widths = String::with_capacity(224 * 5);
    for idx in 0..224usize {
        if idx > 0 {
            widths.push(' ');
        }
        let w = info.widths_1000.get(idx).copied().unwrap_or(556);
        let _ = write!(widths, "{w}");
    }
    let font_dict = format!(
        "<< /Type /Font /Subtype /TrueType /BaseFont /{} /FirstChar 32 /LastChar 255 /Widths [{}] /FontDescriptor {} 0 R /Encoding /WinAnsiEncoding >>\n",
        ps_name, widths, desc_id
    );
    write_pdf_obj(pdf, offsets, font_id, font_dict.as_bytes());

    let flags = if info.flags == 0 { 32 } else { info.flags };
    let [b0, b1, b2, b3] = info.bbox_1000;
    let italic_str =
        if info.italic_angle.is_finite() && info.italic_angle.abs() >= 0.05 { format!("{:.2}", info.italic_angle) } else { String::from("0") };
    let desc_dict = format!(
        "<< /Type /FontDescriptor /FontName /{} /Flags {} /FontBBox [{} {} {} {}] /ItalicAngle {} /Ascent {} /Descent {} /CapHeight {} /StemV {} /FontFile2 {} 0 R >>\n",
        ps_name, flags, b0, b1, b2, b3, italic_str, info.ascender_1000, info.descender_1000, info.cap_height_1000, info.stem_v, stream_id
    );
    write_pdf_obj(pdf, offsets, desc_id, desc_dict.as_bytes());

    let header = format!("<< /Length {} /Length1 {} /Filter /FlateDecode >>\nstream\n", compressed_bytes.len(), ttf.raw_bytes().len());
    write_pdf_stream_obj(pdf, offsets, stream_id, &header, compressed_bytes);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum PdfFontId {
    Helvetica,
    HelveticaBold,
    HelveticaOblique,
    Symbol,
    HelveticaBoldOblique,
    EmbeddedTrueType,
}

impl PdfFontId {
    pub(super) const fn tag(self) -> &'static str {
        match self {
            Self::Helvetica => "F1",
            Self::HelveticaBold => "F2",
            Self::HelveticaOblique => "F3",
            Self::Symbol => "F4",
            Self::HelveticaBoldOblique => "F5",
            Self::EmbeddedTrueType => "F6",
        }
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

pub(super) enum SpanPdfSegment {
    PdfText { font: PdfFontId, bytes: Vec<u8>, width_pt: f64 },
    Outlined(String),
}

fn push_outlined_text(segments: &mut Vec<SpanPdfSegment>, text: &str) {
    if let Some(SpanPdfSegment::Outlined(existing)) = segments.last_mut() {
        existing.push_str(text);
    } else {
        segments.push(SpanPdfSegment::Outlined(text.to_owned()));
    }
}

pub(super) fn split_span_into_pdf_segments(span: &RichSpan, base_font_size_pt: f64, embedded_info: Option<&TrueTypeFontInfo>) -> Vec<SpanPdfSegment> {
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
            let space_font = if embedded_info.is_some_and(|info| info.glyph_id(' ') != 0) { PdfFontId::EmbeddedTrueType } else { core14_font };
            let w = winansi_char_width_pt(' ', span.weight, span.slope, space_font, size_pt, embedded_info);
            for _ in 0..4 {
                push_pdf_segment_byte(&mut segments, space_font, b' ', w);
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

        if let Some(win_byte) = try_winansi_font_byte(ch)
            && embedded_info.is_some_and(|info| info.glyph_id(ch) != 0)
        {
            let w = winansi_char_width_pt(ch, span.weight, span.slope, PdfFontId::EmbeddedTrueType, size_pt, embedded_info);
            push_pdf_segment_byte(&mut segments, PdfFontId::EmbeddedTrueType, win_byte, w);
        } else if let Some(sym_byte) = symbol_font_byte(ch) {
            let w = size_pt * core14_advance_em(ch, span.weight, span.slope);
            push_pdf_segment_byte(&mut segments, PdfFontId::Symbol, sym_byte, w);
        } else if let Some(win_byte) = try_winansi_font_byte(ch) {
            let w = winansi_char_width_pt(ch, span.weight, span.slope, core14_font, size_pt, embedded_info);
            push_pdf_segment_byte(&mut segments, core14_font, win_byte, w);
        } else {
            let mut utf8 = [0_u8; 4];
            push_outlined_text(&mut segments, ch.encode_utf8(&mut utf8));
        }
    }
    segments
}

fn push_pdf_segment_byte(segments: &mut Vec<SpanPdfSegment>, font: PdfFontId, byte: u8, char_width_pt: f64) {
    if let Some(SpanPdfSegment::PdfText { font: prev_font, bytes, width_pt }) = segments.last_mut()
        && *prev_font == font
    {
        bytes.push(byte);
        *width_pt += char_width_pt;
    } else {
        segments.push(SpanPdfSegment::PdfText { font, bytes: vec![byte], width_pt: char_width_pt });
    }
}

fn winansi_char_width_pt(
    ch: char,
    weight: SpanWeight,
    slope: SpanSlope,
    base_font: PdfFontId,
    size_pt: f64,
    embedded_info: Option<&TrueTypeFontInfo>,
) -> f64 {
    if base_font == PdfFontId::EmbeddedTrueType
        && let Some(info) = embedded_info
    {
        info.width_pt(ch, size_pt)
    } else {
        size_pt * core14_advance_em(ch, weight, slope)
    }
}

pub(super) enum PreparedPdfSegment {
    PdfText { font: PdfFontId, bytes: Vec<u8>, width_pt: f64 },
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
    embedded_info: Option<&TrueTypeFontInfo>,
    embedded_ttf: Option<&TrueTypeFont<'_>>,
) -> PreparedSpan<'a> {
    let color = span.color.unwrap_or(base_color);
    if span.text.is_empty() {
        return PreparedSpan { span, color, width_pt: 0.0, segments: Vec::new() };
    }
    let raw_segs = split_span_into_pdf_segments(span, base_font_size_pt, embedded_info);
    let mut width_pt = 0.0_f64;
    let mut segments = Vec::with_capacity(if color.a == 0 { 0 } else { raw_segs.len() });
    for seg in raw_segs {
        match seg {
            SpanPdfSegment::PdfText { font, bytes, width_pt: seg_w } => {
                width_pt += seg_w;
                if color.a > 0 {
                    segments.push(PreparedPdfSegment::PdfText { font, bytes, width_pt: seg_w });
                }
            }
            SpanPdfSegment::Outlined(slice) => {
                let (glyphs, seg_w) = build_outlined_fallback_glyphs(&slice, span, base_font_size_pt, embedded_ttf);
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
    embedded_ttf: Option<&TrueTypeFont<'_>>,
) -> (Vec<PositionedGlyphOutline>, f64) {
    let single_span = RichText::new(vec![RichSpan { text: slice.to_owned(), ..span.clone() }]);
    let glyphs =
        outline_visual_rich_text_rotated_with_fonts_and_ttf(&single_span, 0.0, 0.0, base_font_size_pt, 0.0, SystemFontSet::global(), embedded_ttf);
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
