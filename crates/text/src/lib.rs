//! Scientific typography, axis tick formatting, superscripts/subscripts, Greek symbols and p-value
//! label layout for CurveBook.
//!
//! Layer L2 crate. Governing spec: `docs/implementation/graphing-and-layouts.md` (§3.3) and `docs/development.md` (§Fonts).
#![forbid(unsafe_code)]
#![doc(test(attr(forbid(unsafe_code))))]
#![deny(clippy::indexing_slicing)]

pub mod edit;
pub mod embed;
pub mod glyph_paths;
pub mod inline_box;
pub mod markup;
pub mod metrics;
pub mod number;
pub mod shaping;

use std::fmt;

pub use edit::{
    ClusterCursor, SpanStyle, StyleRun, StyleToggle, StyledTextBuffer, TextAffinity, ceil_char, floor_char, floor_cluster, insertion_style, line_at,
    line_col, line_end, line_start, next_char, next_cluster, next_line_offset, next_word, normalize, paragraph_at, prev_char, prev_cluster,
    prev_line_offset, prev_word, range_has_style, replace_range, replace_range_styled, rich_len, serialize_markup, slice_spans, style_at,
    style_range, toggle_range_style, word_at,
};

pub use embed::{EmbeddedFont, FontEmbeddingPermission, embed_font_subset, font_embedding_permission, format_unicode_range};
pub use inline_box::{InlineBox, InlineBoxLineLayout, ResolvedInlineBox, measure_rich_text_with_inline_boxes};

pub use glyph_paths::{
    GlyphOutlineCmd, PositionedGlyphOutline, has_cleanroom_vector_outline, outline_rich_text, outline_rich_text_rotated_with_typography,
    outline_rich_text_rotated_with_typography_and_ctx, outline_rich_text_with_typography, outline_rich_text_with_typography_and_ctx,
    outline_visual_rich_text_rotated_with_typography, outline_visual_rich_text_rotated_with_typography_and_ctx,
};
pub use markup::{
    BidiRun, EquationSegment, MAX_FONT_ATTR_BYTES, RichSpan, RichText, SpanScript, SpanSlope, SpanWeight, TexDelimiter, TextBoxAlign,
    TextBoxStylePatch, TextDirection, apply_text_box_style_patch, contains_rtl_script, expand_template_hooks, extract_braced, extract_braced_opt_ws,
    is_rtl_locale, is_valid_font_family_attr, logical_rtl_slice, lookup_greek_escape, lookup_latex_escape, lookup_math_escape, lookup_roman_operator,
    match_balanced_math_delimiters, parse_equation_segments, parse_explicit_text_align, parse_markup, parse_tex_delimiter_token,
    parse_text_box_directives, reorder_visual_bidi, sanitize_font_family_attr, sanitize_metadata_text, shape_bidi_runs, unwrap_outer_math_delimiters,
};
pub use metrics::{
    RICH_TEXT_LINE_HEIGHT_MULT, SfntVariationAxis, SfntVerticalMetricsEm, TextMetricsPt, TrueTypeFont, TrueTypeFontInfo, VisualBidiSpan,
    build_minimal_truetype_font, char_advance_pt_with_typography, effective_span_scale, font_ref_has_vector_outlines, has_bundled_or_ttf_font,
    is_invisible_ignorable_char, measure_text_pt, measure_text_pt_with_typography, measure_text_pt_with_typography_and_ctx, parse_truetype_font_info,
    reorder_rich_text_bidi_with_logical, script_baseline_offset_pt, sfnt_face_has_vector_outlines, sfnt_variation_axes, sfnt_vertical_metrics_em,
    strip_invisible_chars, system_cjk_font_candidates,
};
pub use number::{
    EngineeringSiOptions, LocaleNumberPolicy, format_axis_tick, format_axis_tick_fixed, format_axis_tick_series,
    format_axis_tick_series_with_options, format_axis_tick_with_format, format_axis_tick_with_format_and_sig, format_axis_ticks_with_step,
    format_engineering_si_with_options, format_pvalue_label, format_pvalue_label_at_alpha, shared_tick_decimals,
};
pub use shaping::{
    ExportFallbackEvent, ExportTypography, FontFallbackSource, FontFamilyKind, MAX_FALLBACK_SAMPLE_CHARS, MeasuredTextMetrics, ShapedGlyphRun,
    ShapedTextLine, SystemFontSet, TextLayoutContext, TextMeasurer, UiTextStyle, record_fallback_event,
};

/// Errors produced when inspecting or validating SFNT / TrueType font binaries.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum TextError {
    /// SFNT header, directory, or table payload is malformed or truncated.
    InvalidSfnt { message: String },
    /// Required SFNT table is missing.
    MissingSfntTable { tag: [u8; 4] },
    /// No supported Unicode `cmap` subtable (format 4, 12, or 0) is present.
    UnsupportedCmap { message: String },
}

impl fmt::Display for TextError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSfnt { message } => write!(f, "invalid SFNT font: {message}"),
            Self::MissingSfntTable { tag } => {
                let label = String::from_utf8_lossy(tag);
                write!(f, "missing required SFNT table '{label}'")
            }
            Self::UnsupportedCmap { message } => write!(f, "unsupported SFNT cmap table: {message}"),
        }
    }
}

impl std::error::Error for TextError {}

include!(concat!(env!("OUT_DIR"), "/bundled_fonts.rs"));

/// Whether bundled fonts are compiled into this build of `curvebook-text`.
#[must_use]
pub const fn has_bundled_fonts_feature() -> bool {
    cfg!(feature = "bundled-fonts")
}

#[cfg(test)]
mod tests {
    use curvebook_math::{AxisScale, PValueFormat};

    use super::{
        BUNDLED_FONTS, LocaleNumberPolicy, SpanScript, SpanWeight, expand_template_hooks, format_axis_tick, format_pvalue_label, measure_text_pt,
        outline_rich_text, parse_markup,
    };

    #[test]
    fn bundled_fonts_slice_is_accessible() {
        if !super::has_bundled_fonts_feature() {
            assert!(BUNDLED_FONTS.is_empty(), "cleanroom build without bundled-fonts must expose empty BUNDLED_FONTS");
        }
        for &(name, bytes) in BUNDLED_FONTS {
            assert!(!name.is_empty(), "bundled font entry must have a non-empty name");
            assert!(bytes.len() >= 12, "bundled font '{name}' must carry a valid SFNT header");
        }
    }

    #[test]
    fn markup_metrics_and_numbers_roundtrip() {
        let rich = parse_markup("<b>IC<sub>50</sub></b> (nM)");
        assert_eq!(rich.plain_text(), "IC50 (nM)");
        assert_eq!(rich.spans.len(), 3);
        assert_eq!(rich.spans[0].weight, SpanWeight::Bold);
        assert_eq!(rich.spans[1].script, SpanScript::Subscript);

        let expanded = expand_template_hooks("Slope = {{slope}}", |key| (key == "slope").then(|| String::from("1.25")));
        assert_eq!(expanded, "Slope = 1.25");

        let bounds = measure_text_pt(&rich, 10.0);
        assert!(bounds.width_pt > 0.0);
        assert!(bounds.height_pt() > 0.0);

        let outlines = outline_rich_text(&rich, 0.0, 12.0, 10.0);
        assert_eq!(outlines.len(), rich.plain_text().chars().count());

        let policy = LocaleNumberPolicy::default();
        assert_eq!(format_axis_tick(100.0, AxisScale::Linear, &policy), "100");
        assert_eq!(format_pvalue_label(0.0023, PValueFormat::FourDecimal, true, true, &policy), "P = 0.0023 **");
    }

    #[test]
    fn text_box_style_patch_preserves_rgba_alpha_across_edits() {
        use curvebook_palette::Rgba8;
        let translucent = Rgba8::rgba(255, 0, 0, 64);
        let (colored, _) =
            super::apply_text_box_style_patch("Note", 10.0, &super::TextBoxStylePatch { color: Some(translucent), ..Default::default() });
        assert_eq!(colored, "<color=\"#FF000040\">Note</color>");
        let parsed = parse_markup(&colored);
        assert_eq!(parsed.spans.len(), 1);
        assert_eq!(parsed.spans[0].color, Some(translucent));

        let (centered, _) = super::apply_text_box_style_patch(
            &colored,
            10.0,
            &super::TextBoxStylePatch { align: Some(super::TextBoxAlign::Center), ..Default::default() },
        );
        assert!(centered.contains("#FF000040"), "alignment edit must keep alpha: {centered}");
        let (_, _, inner) = super::parse_text_box_directives(&centered);
        let parsed_after = parse_markup(inner);
        assert_eq!(parsed_after.spans[0].color, Some(translucent));
    }

    #[test]
    fn text_box_style_patch_respects_tag_nesting_for_adjacent_and_nested_spans() {
        use curvebook_palette::Rgba8;
        // Adjacent bold spans must not be treated as a single enclosing <b>...</b> wrapper.
        let (toggled, _) = super::apply_text_box_style_patch(
            "<b>First</b> <b>Second</b>",
            10.0,
            &super::TextBoxStylePatch { toggle_bold: true, ..Default::default() },
        );
        assert_eq!(toggled, "<b><b>First</b> <b>Second</b></b>");
        let parsed = parse_markup(&toggled);
        assert_eq!(parsed.plain_text(), "First Second");
        assert!(parsed.spans.iter().all(|s| s.weight == SpanWeight::Bold));

        // Nested enclosing wrapper unwraps only the outer pair.
        let (unwrapped, _) =
            super::apply_text_box_style_patch("<b>a <b>b</b> c</b>", 10.0, &super::TextBoxStylePatch { toggle_bold: true, ..Default::default() });
        assert_eq!(unwrapped, "a <b>b</b> c");

        // Whole-box color replaces separately colored spans across the entire text box.
        let green = Rgba8::rgb(0, 170, 0);
        let (recolored, _) = super::apply_text_box_style_patch(
            "<color=\"#FF0000\">First</color> <color=\"#0000FF\">Second</color>",
            10.0,
            &super::TextBoxStylePatch { color: Some(green), ..Default::default() },
        );
        let parsed_color = parse_markup(&recolored);
        assert_eq!(parsed_color.plain_text(), "First Second");
        assert!(parsed_color.spans.iter().all(|s| s.color == Some(green)), "all spans must take new color: {parsed_color:?}");
    }

    #[test]
    fn invisible_ignorable_chars_measure_and_outline_like_plain_text() {
        let dirty = parse_markup("Fluor\u{00AD}\u{200D}\u{200E}\u{FEFF}\u{0007}escence");
        let clean = parse_markup("Fluorescence");
        let m_dirty = measure_text_pt(&dirty, 10.0);
        let m_clean = measure_text_pt(&clean, 10.0);
        assert!((m_dirty.width_pt - m_clean.width_pt).abs() < 1e-9, "width mismatch: {m_dirty:?} vs {m_clean:?}");

        let o_dirty = outline_rich_text(&dirty, 0.0, 12.0, 10.0);
        let o_clean = outline_rich_text(&clean, 0.0, 12.0, 10.0);
        let visible_dirty: Vec<_> = o_dirty.iter().filter(|g| !g.commands.is_empty() || g.advance_x_pt != 0.0).collect();
        let visible_clean: Vec<_> = o_clean.iter().filter(|g| !g.commands.is_empty() || g.advance_x_pt != 0.0).collect();
        assert_eq!(visible_dirty.len(), visible_clean.len());
        for (a, b) in visible_dirty.iter().zip(visible_clean.iter()) {
            assert_eq!(a.codepoint, b.codepoint);
            assert!((a.origin_x_pt - b.origin_x_pt).abs() < 1e-9);
            assert!((a.advance_x_pt - b.advance_x_pt).abs() < 1e-9);
            assert_eq!(a.commands.len(), b.commands.len());
        }
    }
}
