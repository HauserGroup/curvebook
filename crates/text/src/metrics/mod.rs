//! Deterministic PostScript-point text layout metrics (`1 pt = 1/72 inch`).
//!
//! Provides clean-room Adobe Core-14 Helvetica (Regular/Bold/Oblique/BoldOblique) and Symbol
//! advance-width tables when `BUNDLED_FONTS` is empty, plus a safe zero-panic SFNT/TrueType
//! (`head`/`hhea`/`maxp`/`cmap`/`hmtx`/`loca`/`glyf`) metric and glyph-slice reader when bundled
//! font faces are active.

mod core14;
mod sfnt_builder;
mod sfnt_parse;

pub use core14::core14_advance_em;
pub(crate) use core14::is_wide_cjk;
use core14::{core14_accented_latin_width_1000, core14_ascii_width_1000, core14_cyrillic_width_1000, core14_symbol_width_1000};
pub use sfnt_builder::{build_minimal_truetype_font, build_symbol_fallback_truetype_font};
pub(crate) use sfnt_parse::{SfntFaceMeta, TrueTypeFaceHeader, bundled_style_slot, inspect_sfnt_face_meta, next_font_cache_id};
pub use sfnt_parse::{
    SfntVariationAxis, SfntVerticalMetricsEm, TrueTypeFont, TrueTypeFontInfo, parse_truetype_font_info, sfnt_variation_axes, sfnt_vertical_metrics_em,
};

#[cfg(test)]
use curvebook_math::SafeClamp;
use serde::{Deserialize, Serialize};

use crate::BUNDLED_FONTS;
use crate::markup::{RichSpan, RichText, SpanScript, SpanSlope, SpanWeight, TextDirection, contains_rtl_script, shape_bidi_runs};
use crate::shaping::{ExportFallbackEvent, ExportTypography, FontFallbackSource, FontFamilyKind, record_fallback_event};

/// Bounding box and vertical font metrics measured in PostScript points (`pt`).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct TextMetricsPt {
    pub width_pt: f64,
    pub ascent_pt: f64,
    pub descent_pt: f64,
    pub line_height_pt: f64,
}

impl TextMetricsPt {
    /// Total typographic box height (`ascent_pt + descent_pt`).
    #[must_use]
    pub const fn height_pt(self) -> f64 {
        self.ascent_pt + self.descent_pt
    }
}

/// Default rich-text line height multiplier relative to the base font size (`1.20 * font_size_pt`).
pub const RICH_TEXT_LINE_HEIGHT_MULT: f64 = 1.20;

/// Effective scale factor for a [`RichSpan`], preventing double-scaling when `scale` is already
/// pre-set to a script factor (e.g. `0.7` from [`crate::parse_markup`]) while still applying `0.7`
/// when a caller constructs a `Superscript`/`Subscript` span with default `scale = 1.0`.
#[must_use]
pub fn effective_span_scale(span: &RichSpan) -> f64 {
    let raw = if span.scale.is_finite() && span.scale > 0.0 { span.scale } else { 1.0 };
    match span.script {
        SpanScript::Baseline => raw,
        SpanScript::Superscript | SpanScript::Subscript => {
            if (raw - 1.0).abs() <= 1e-9 {
                0.7
            } else {
                raw
            }
        }
    }
}

/// Baseline Y-offset in Y-down PostScript points (`negative` shifts upward, `positive` downward).
#[must_use]
pub const fn script_baseline_offset_pt(script: SpanScript, base_size_pt: f64) -> f64 {
    match script {
        SpanScript::Baseline => 0.0,
        SpanScript::Superscript => -0.35 * base_size_pt,
        SpanScript::Subscript => 0.20 * base_size_pt,
    }
}

/// Single-switch seam (`R32.1` -> `R32.2`): when `true`, characters covered by the
/// Core-14 Symbol table (Greek and mathematical operators) read their advance widths from
/// the active export font's `hmtx` table so scene compilation and every writer (including
/// R32.2 Unicode `Type0` PDF fonts) share a single Greek/math width source.
pub const USE_EXPORT_FONT_FOR_SYMBOL_WIDTHS: bool = true;

/// Returns whether Symbol-range (Greek/math) advance widths should be read from the active
/// export font rather than the Core-14 Symbol table (`R32.1` -> `R32.2` seam).
#[must_use]
pub const fn use_export_font_for_symbol_widths() -> bool {
    USE_EXPORT_FONT_FOR_SYMBOL_WIDTHS
}

pub(crate) fn symbol_override_advance_em(ch: char) -> Option<f64> {
    if use_export_font_for_symbol_widths() {
        return None;
    }
    if core14_ascii_width_1000(ch, SpanWeight::Regular).is_some()
        || core14_accented_latin_width_1000(ch, SpanWeight::Regular).is_some()
        || core14_cyrillic_width_1000(ch, SpanWeight::Regular).is_some()
    {
        return None;
    }
    core14_symbol_width_1000(ch).map(|w| f64::from(w) / 1000.0)
}

/// Measure deterministic typographic bounds in PostScript points for `rich` at `font_size_pt`
/// using [`ExportTypography::global_default`].
///
/// Accounts for per-codepoint active export-font `hmtx` widths (or Core-14 Helvetica tables
/// when no export font is active), Core-14 Symbol widths for Greek/math (`R32.1`), bold/italic
/// style, superscript/subscript scales, and baseline vertical offsets.
#[must_use]
pub fn measure_text_pt(rich: &RichText, font_size_pt: f64) -> TextMetricsPt {
    measure_text_pt_with_typography(rich, font_size_pt, ExportTypography::global_default(), None)
}

/// Measure deterministic typographic bounds in PostScript points for `rich` at `font_size_pt`
/// using `typography`, optionally recording any fallback events into `fallbacks`.
#[must_use]
pub fn measure_text_pt_with_typography(
    rich: &RichText,
    font_size_pt: f64,
    typography: &ExportTypography,
    mut fallbacks: Option<&mut Vec<ExportFallbackEvent>>,
) -> TextMetricsPt {
    let base_size = if font_size_pt.is_finite() && font_size_pt > 0.0 { font_size_pt } else { 0.0 };
    if base_size == 0.0 || rich.is_empty() {
        return TextMetricsPt::default();
    }

    let mut current_line_width = 0.0_f64;
    let mut max_line_width = 0.0_f64;
    let mut line_count = 1usize;
    let mut max_ascent = 0.0_f64;
    let mut max_descent = 0.0_f64;
    let mut has_visible_chars = false;

    for span in &rich.spans {
        if span.text.is_empty() {
            continue;
        }
        let scale = effective_span_scale(span);
        let glyph_size = base_size * scale;
        let y_offset = script_baseline_offset_pt(span.script, base_size);
        let (asc_em, desc_em) = typography.primary_vertical_em(span.weight, span.slope);
        let family = span_font_family_kind(span);
        max_ascent = max_ascent.max(-y_offset + asc_em * glyph_size);
        max_descent = max_descent.max(y_offset + desc_em * glyph_size);

        for ch in span.text.chars() {
            if ch == '\n' {
                max_line_width = max_line_width.max(current_line_width);
                current_line_width = 0.0;
                line_count += 1;
                continue;
            }
            if ch == '\r' || is_invisible_ignorable_char(ch) {
                continue;
            }
            has_visible_chars = true;
            let adv_em = char_advance_em_with_typography(ch, span.weight, span.slope, family, typography, &mut fallbacks);
            current_line_width += glyph_size * adv_em;
        }
    }

    max_line_width = max_line_width.max(current_line_width);
    if !has_visible_chars && line_count == 1 {
        return TextMetricsPt::default();
    }
    if max_ascent == 0.0 && max_descent == 0.0 {
        max_ascent = base_size * 0.80;
        max_descent = base_size * 0.20;
    }

    let single_line_height = (base_size * RICH_TEXT_LINE_HEIGHT_MULT).max(max_ascent + max_descent);
    let extra_lines = line_count.saturating_sub(1) as f64;
    let total_descent = max_descent + extra_lines * single_line_height;

    TextMetricsPt { width_pt: max_line_width, ascent_pt: max_ascent, descent_pt: total_descent, line_height_pt: single_line_height }
}

/// Measure advance width in PostScript points for a single character under a span style using
/// [`ExportTypography::global_default`].
#[must_use]
pub fn char_advance_pt(ch: char, font_size_pt: f64, weight: SpanWeight, slope: SpanSlope) -> f64 {
    char_advance_pt_with_typography(ch, font_size_pt, weight, slope, ExportTypography::global_default())
}

/// Measure advance width in PostScript points for a single character under a span style using
/// `typography`.
#[must_use]
pub fn char_advance_pt_with_typography(ch: char, font_size_pt: f64, weight: SpanWeight, slope: SpanSlope, typography: &ExportTypography) -> f64 {
    if !font_size_pt.is_finite() || font_size_pt <= 0.0 {
        return 0.0;
    }
    let mut no_fallbacks = None;
    font_size_pt * char_advance_em_with_typography(ch, weight, slope, FontFamilyKind::UiSans, typography, &mut no_fallbacks)
}

fn span_font_family_kind(span: &RichSpan) -> FontFamilyKind {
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

fn char_advance_em_with_typography(
    ch: char,
    weight: SpanWeight,
    slope: SpanSlope,
    family: FontFamilyKind,
    typography: &ExportTypography,
    fallbacks: &mut Option<&mut Vec<ExportFallbackEvent>>,
) -> f64 {
    if matches!(ch, '\n' | '\r') || is_invisible_ignorable_char(ch) || is_combining_mark(ch) {
        return 0.0;
    }
    if ch == '\t' {
        return 4.0 * char_advance_em_with_typography(' ', weight, slope, family, typography, fallbacks);
    }
    if let Some(sym_adv) = symbol_override_advance_em(ch) {
        return sym_adv;
    }
    let (adv, source) = typography.resolve_advance_em(family, weight, slope, ch);
    if let Some(source) = source
        && !ch.is_whitespace()
        && let Some(events) = fallbacks.as_deref_mut()
    {
        // Without a bundled or custom export font every non-primary advance is a missing-font
        // fallback, whichever host or cleanroom source supplied it (R32.1 `missing_export_font`).
        let source = if typography.has_primary_face() { source } else { FontFallbackSource::MissingExportFont };
        record_fallback_event(events, source, ch);
    }
    adv
}

/// Returns `true` if `ch` is a Unicode non-spacing combining mark (`BidiClass::NSM`) with zero
/// horizontal advance across Latin, Greek, Cyrillic, Hebrew, Arabic, and other scripts.
#[must_use]
pub fn is_combining_mark(ch: char) -> bool {
    unicode_bidi::bidi_class(ch) == unicode_bidi::BidiClass::NSM
}

/// Returns `true` if `ch` is a default-ignorable, format, or non-whitespace control character
/// (such as soft hyphen U+00AD, ZWJ/ZWNJ/ZWSP, LRM/RLM, BOM U+FEFF, or C0/C1 controls other
/// than `\t`/`\n`/`\r`) that must have zero advance and emit no visible glyph across all formats.
#[must_use]
pub const fn is_invisible_ignorable_char(ch: char) -> bool {
    matches!(
        ch as u32,
        0x0000..=0x0008
            | 0x000B..=0x000C
            | 0x000E..=0x001F
            | 0x007F..=0x009F
            | 0x00AD
            | 0x034F
            | 0x061C
            | 0x200B..=0x200F
            | 0x202A..=0x202E
            | 0x2060..=0x2064
            | 0x2066..=0x206F
            | 0xFE00..=0xFE0F
            | 0xFEFF
            | 0xFFF9..=0xFFFB
            | 0xE0001
            | 0xE0020..=0xE007F
            | 0xE0100..=0xE01EF
    )
}

/// Remove all [`is_invisible_ignorable_char`] code points from `raw`.
#[must_use]
pub fn strip_invisible_chars(raw: &str) -> String {
    if !raw.chars().any(is_invisible_ignorable_char) {
        return raw.to_owned();
    }
    raw.chars().filter(|&ch| !is_invisible_ignorable_char(ch)).collect()
}

/// Split `rich` into individual lines separated by `\n` (ignoring `\r`), preserving per-span styling.
#[must_use]
pub fn split_rich_text_lines(rich: &RichText) -> Vec<RichText> {
    if rich.spans.is_empty() {
        return Vec::new();
    }
    let mut lines: Vec<Vec<RichSpan>> = vec![Vec::new()];
    for span in &rich.spans {
        for (idx, part) in span.text.split('\n').enumerate() {
            if idx > 0 {
                lines.push(Vec::new());
            }
            let cleaned = if part.contains('\r') { part.replace('\r', "") } else { part.to_owned() };
            if !cleaned.is_empty()
                && let Some(cur) = lines.last_mut()
            {
                cur.push(RichSpan { text: cleaned, ..span.clone() });
            }
        }
    }
    lines.into_iter().map(RichText::new).collect()
}

/// Returns `true` if any span in `rich` contains an RTL script character.
#[must_use]
pub fn rich_contains_rtl(rich: &RichText) -> bool {
    rich.spans.iter().any(|span| contains_rtl_script(&span.text))
}

fn strong_char_direction(ch: char) -> Option<TextDirection> {
    match unicode_bidi::bidi_class(ch) {
        unicode_bidi::BidiClass::R | unicode_bidi::BidiClass::AL => Some(TextDirection::Rtl),
        unicode_bidi::BidiClass::L => Some(TextDirection::Ltr),
        _ => None,
    }
}

pub(crate) fn infer_text_direction(text: &str) -> TextDirection {
    text.chars().find_map(strong_char_direction).unwrap_or(TextDirection::Ltr)
}

pub(crate) fn infer_base_direction(rich: &RichText) -> TextDirection {
    rich.spans.iter().flat_map(|span| span.text.chars()).find_map(strong_char_direction).unwrap_or(TextDirection::Ltr)
}

fn consume_chars_prefix(text: &str, cursor: &mut usize, char_count: usize) -> String {
    let start = *cursor;
    let mut end = start;
    for _ in 0..char_count {
        let Some(ch) = text.get(end..).and_then(|s| s.chars().next()) else {
            break;
        };
        end += ch.len_utf8();
    }
    *cursor = end;
    text.get(start..end).unwrap_or_default().to_owned()
}

/// Reorder `rich` into visual left-to-right span order while preserving span styles and character
/// count, inferring the paragraph base direction from the first strong character.
#[must_use]
pub fn reorder_rich_text_bidi(rich: &RichText) -> RichText {
    reorder_rich_text_bidi_with_direction(rich, infer_base_direction(rich))
}

/// Reorder `rich` into visual left-to-right span order under an explicit paragraph `base_dir`
/// while preserving span styles and character count across multi-span runs.
#[must_use]
pub fn reorder_rich_text_bidi_with_direction(rich: &RichText, base_dir: TextDirection) -> RichText {
    if rich.spans.len() == 1
        && let Some(span) = rich.spans.first()
    {
        let visual_spans = shape_bidi_runs(&span.text, base_dir).into_iter().map(|run| RichSpan { text: run.text, ..span.clone() }).collect();
        return RichText::new(visual_spans);
    }

    let mut plain = String::new();
    let mut span_ranges = Vec::with_capacity(rich.spans.len());
    for span in &rich.spans {
        if span.text.is_empty() {
            continue;
        }
        let start = plain.len();
        plain.push_str(&span.text);
        span_ranges.push((start, plain.len(), span));
    }
    if plain.is_empty() {
        return rich.clone();
    }

    let mut visual_spans = Vec::new();
    for run in shape_bidi_runs(&plain, base_dir) {
        if let Some(&(_, _, single_span)) = span_ranges.iter().find(|&&(s, e, _)| s <= run.start_byte && run.end_byte <= e) {
            visual_spans.push(RichSpan { text: run.text, ..single_span.clone() });
            continue;
        }
        let mut cursor = 0usize;
        let push_slice = |s_start: usize, s_end: usize, span: &RichSpan, cursor: &mut usize, dst: &mut Vec<RichSpan>| {
            let o_start = run.start_byte.max(s_start);
            let o_end = run.end_byte.min(s_end);
            if o_start < o_end
                && let Some(slice) = plain.get(o_start..o_end)
            {
                let piece = consume_chars_prefix(&run.text, cursor, slice.chars().count());
                if !piece.is_empty() {
                    dst.push(RichSpan { text: piece, ..span.clone() });
                }
            }
        };
        match run.direction {
            TextDirection::Ltr => {
                for &(s_start, s_end, span) in &span_ranges {
                    push_slice(s_start, s_end, span, &mut cursor, &mut visual_spans);
                }
            }
            TextDirection::Rtl => {
                for &(s_start, s_end, span) in span_ranges.iter().rev() {
                    push_slice(s_start, s_end, span, &mut cursor, &mut visual_spans);
                }
            }
        }
        if cursor < run.text.len()
            && let Some(tail) = run.text.get(cursor..)
            && let Some(last) = visual_spans.last_mut()
        {
            last.text.push_str(tail);
        }
    }
    RichText::new(visual_spans)
}

pub(crate) fn char_advance_em_with_font(ch: char, weight: SpanWeight, slope: SpanSlope, bundled: Option<&TrueTypeFont<'_>>) -> f64 {
    if matches!(ch, '\n' | '\r') || is_invisible_ignorable_char(ch) {
        return 0.0;
    }
    if ch == '\t' {
        return 4.0 * char_advance_em_with_font(' ', weight, slope, bundled);
    }
    if let Some(ttf) = bundled
        && let Some(adv) = ttf.advance_em(ch)
    {
        return adv;
    }
    core14_advance_em(ch, weight, slope)
}

#[cfg(test)]
fn font_vertical_em(bundled: Option<&TrueTypeFont<'_>>) -> (f64, f64) {
    if let Some(ttf) = bundled {
        let upem = f64::from(ttf.units_per_em());
        if upem > 0.0 {
            let asc = (f64::from(ttf.ascent()) / upem).clamp_or_lo(0.5, 1.2);
            let desc = (-f64::from(ttf.descent()) / upem).clamp_or_lo(0.1, 0.6);
            return (asc, desc);
        }
    }
    (0.80, 0.20)
}

/// Return `true` when at least one valid bundled TrueType/OpenType font is compiled into
/// [`BUNDLED_FONTS`].
#[must_use]
pub fn has_bundled_or_ttf_font() -> bool {
    BUNDLED_FONTS.iter().any(|&(_, bytes)| TrueTypeFont::parse(bytes).is_some())
}

/// Standard macOS, Windows, and Linux CJK fallback font family names ordered by `locale`.
#[must_use]
pub fn system_cjk_font_candidates(locale: &str) -> &'static [&'static str] {
    const JA_CANDIDATES: &[&str] =
        &["Hiragino Sans", "Hiragino Kaku Gothic ProN", "Hirakaku", "Yu Gothic", "Meiryo", "Noto Sans CJK JP", "Noto Sans JP", "BIZ UDPGothic"];
    const KO_CANDIDATES: &[&str] = &["Apple SD Gothic Neo", "Malgun Gothic", "Noto Sans CJK KR", "Noto Sans KR", "NanumGothic"];
    const ZH_HANT_CANDIDATES: &[&str] = &["PingFang TC", "Microsoft JhengHei", "Noto Sans CJK TC", "Noto Sans TC", "Heiti TC"];
    const ZH_HANS_CANDIDATES: &[&str] = &["PingFang SC", "Microsoft YaHei", "Noto Sans CJK SC", "Noto Sans SC", "Hiragino Sans GB", "Heiti SC"];
    const GENERIC_CJK_CANDIDATES: &[&str] = &[
        "Noto Sans CJK",
        "PingFang SC",
        "PingFang TC",
        "Hiragino Sans",
        "Hiragino Kaku Gothic ProN",
        "Hirakaku",
        "Yu Gothic",
        "Malgun Gothic",
        "Microsoft YaHei",
        "Microsoft JhengHei",
    ];

    let normalized = locale.trim().to_ascii_lowercase().replace('_', "-");
    if normalized == "ja" || normalized.starts_with("ja-") {
        JA_CANDIDATES
    } else if normalized == "ko" || normalized.starts_with("ko-") {
        KO_CANDIDATES
    } else if normalized.starts_with("zh-tw")
        || normalized.starts_with("zh-hk")
        || normalized.starts_with("zh-mo")
        || normalized.starts_with("zh-hant")
    {
        ZH_HANT_CANDIDATES
    } else if normalized == "zh" || normalized.starts_with("zh-") {
        ZH_HANS_CANDIDATES
    } else {
        GENERIC_CJK_CANDIDATES
    }
}
