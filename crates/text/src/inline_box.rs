//! Inline-box layout primitive (`InlineBox`) for embedding fixed-size objects (such as inline
//! Knuth Appendix G TeX equations or legend swatches) inside multi-line [`RichText`] annotations.

use serde::{Deserialize, Serialize};

use crate::markup::RichText;
use crate::metrics::{RICH_TEXT_LINE_HEIGHT_MULT, effective_span_scale, is_invisible_ignorable_char, script_baseline_offset_pt};
use crate::shaping::ot_shape::ExportSpanStyle;
use crate::shaping::{ExportTypography, FontFamilyKind};

/// An inline object anchored at UTF-8 `byte_index` inside a [`RichText`] paragraph.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct InlineBox {
    /// Caller-assigned stable identifier returned in [`ResolvedInlineBox::id`].
    pub id: u64,
    /// UTF-8 byte offset in `rich.plain_text()` where this box is inserted.
    pub byte_index: usize,
    /// Horizontal advance width in PostScript points (`pt`).
    pub width_pt: f64,
    /// Total vertical height in PostScript points (`pt`).
    pub height_pt: f64,
    /// Distance from the box bottom to the text baseline in points (positive lifts box upward;
    /// negative lets the box descend below the baseline, e.g. `-depth_pt` for math fractions).
    pub baseline_offset_pt: f64,
}

/// Resolved Y-down placement of an [`InlineBox`] after multi-line layout.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ResolvedInlineBox {
    pub id: u64,
    /// Left edge X offset in points relative to the line origin.
    pub x_pt: f64,
    /// Top edge Y offset in points relative to the first line's baseline (Y-down: negative is above baseline).
    pub y_pt: f64,
    pub width_pt: f64,
    pub height_pt: f64,
}

/// Combined typographic bounds and resolved inline-box placements for a multi-line [`RichText`].
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct InlineBoxLineLayout {
    pub width_pt: f64,
    pub ascent_pt: f64,
    pub descent_pt: f64,
    pub line_height_pt: f64,
    pub placements: Vec<ResolvedInlineBox>,
}

impl InlineBoxLineLayout {
    /// Total typographic height (`ascent_pt + descent_pt`).
    #[must_use]
    pub const fn height_pt(&self) -> f64 {
        self.ascent_pt + self.descent_pt
    }
}

/// Measure `rich` at `font_size_pt` with embedded `boxes` anchored by UTF-8 `byte_index`,
/// expanding line ascent/descent around each box and returning resolved `(id, x_pt, y_pt)` placements.
#[must_use]
pub fn measure_rich_text_with_inline_boxes(
    rich: &RichText,
    font_size_pt: f64,
    boxes: &[InlineBox],
    typography: &ExportTypography,
) -> InlineBoxLineLayout {
    let base_size = if font_size_pt.is_finite() && font_size_pt > 0.0 { font_size_pt } else { 0.0 };
    if base_size == 0.0 || (rich.is_empty() && boxes.is_empty()) {
        return InlineBoxLineLayout::default();
    }

    let mut sorted_boxes: Vec<InlineBox> = boxes
        .iter()
        .copied()
        .filter(|b| b.width_pt.is_finite() && b.width_pt >= 0.0 && b.height_pt.is_finite() && b.height_pt >= 0.0 && b.baseline_offset_pt.is_finite())
        .collect();
    sorted_boxes.sort_by_key(|b| (b.byte_index, b.id));

    let mut line_widths: Vec<f64> = vec![0.0];
    let mut line_ascents: Vec<f64> = vec![base_size * 0.80];
    let mut line_descents: Vec<f64> = vec![base_size * 0.20];
    let mut pending_placements: Vec<(usize, InlineBox, f64)> = Vec::with_capacity(sorted_boxes.len());

    let mut cur_line = 0usize;
    let mut cur_byte = 0usize;
    let mut box_cursor = 0usize;
    let mut no_fallbacks = None;

    let emit_boxes_up_to = |target_byte: usize,
                            cur_line: usize,
                            box_cursor: &mut usize,
                            line_widths: &mut [f64],
                            line_ascents: &mut [f64],
                            line_descents: &mut [f64],
                            pending_placements: &mut Vec<(usize, InlineBox, f64)>| {
        while let Some(&ib) = sorted_boxes.get(*box_cursor) {
            if ib.byte_index > target_byte {
                break;
            }
            let x_pt = line_widths.get(cur_line).copied().unwrap_or(0.0);
            let box_ascent = (ib.height_pt + ib.baseline_offset_pt).max(0.0);
            let box_descent = (-ib.baseline_offset_pt).max(0.0);
            if let Some(w) = line_widths.get_mut(cur_line) {
                *w += ib.width_pt;
            }
            if let Some(a) = line_ascents.get_mut(cur_line) {
                *a = a.max(box_ascent);
            }
            if let Some(d) = line_descents.get_mut(cur_line) {
                *d = d.max(box_descent);
            }
            pending_placements.push((cur_line, ib, x_pt));
            *box_cursor += 1;
        }
    };

    for span in &rich.spans {
        let scale = effective_span_scale(span);
        let glyph_size = base_size * scale;
        let y_offset = script_baseline_offset_pt(span.script, base_size);
        let (asc_em, desc_em) = typography.primary_vertical_em(span.weight, span.slope);
        let family = span.font_family.as_deref().map_or(FontFamilyKind::UiSans, FontFamilyKind::from_family_name);
        let span_style = ExportSpanStyle { requested_family: span.font_family.as_deref(), family, weight: span.weight, slope: span.slope };
        let span_asc = (-y_offset + asc_em * glyph_size).max(0.0);
        let span_desc = (y_offset + desc_em * glyph_size).max(0.0);

        let mut seg_start = 0usize;
        for (rel_idx, ch) in span.text.char_indices() {
            let abs_byte = cur_byte + rel_idx;
            let has_box_here = sorted_boxes.get(box_cursor).is_some_and(|b| b.byte_index <= abs_byte);
            if ch == '\n' || has_box_here {
                if let Some(seg) = span.text.get(seg_start..rel_idx)
                    && !seg.is_empty()
                {
                    let adv = glyph_size * typography.measure_span_line_em(span_style, seg, &mut no_fallbacks);
                    if let Some(w) = line_widths.get_mut(cur_line) {
                        *w += adv;
                    }
                    if let Some(a) = line_ascents.get_mut(cur_line) {
                        *a = a.max(span_asc);
                    }
                    if let Some(d) = line_descents.get_mut(cur_line) {
                        *d = d.max(span_desc);
                    }
                }
                if has_box_here {
                    emit_boxes_up_to(
                        abs_byte,
                        cur_line,
                        &mut box_cursor,
                        &mut line_widths,
                        &mut line_ascents,
                        &mut line_descents,
                        &mut pending_placements,
                    );
                }
                if ch == '\n' {
                    cur_line += 1;
                    line_widths.push(0.0);
                    line_ascents.push(base_size * 0.80);
                    line_descents.push(base_size * 0.20);
                    seg_start = rel_idx + 1;
                } else {
                    seg_start = rel_idx;
                }
            }
        }
        if let Some(tail) = span.text.get(seg_start..)
            && !tail.is_empty()
            && tail.chars().any(|ch| ch != '\r' && !is_invisible_ignorable_char(ch))
        {
            let adv = glyph_size * typography.measure_span_line_em(span_style, tail, &mut no_fallbacks);
            if let Some(w) = line_widths.get_mut(cur_line) {
                *w += adv;
            }
            if let Some(a) = line_ascents.get_mut(cur_line) {
                *a = a.max(span_asc);
            }
            if let Some(d) = line_descents.get_mut(cur_line) {
                *d = d.max(span_desc);
            }
        }
        cur_byte += span.text.len();
    }

    // Flush any remaining inline boxes anchored at or beyond end-of-text.
    emit_boxes_up_to(usize::MAX, cur_line, &mut box_cursor, &mut line_widths, &mut line_ascents, &mut line_descents, &mut pending_placements);

    let max_width = line_widths.iter().copied().fold(0.0_f64, f64::max);
    let max_ascent = line_ascents.iter().copied().fold(base_size * 0.80, f64::max);
    let max_descent = line_descents.iter().copied().fold(base_size * 0.20, f64::max);
    let line_height_pt = (base_size * RICH_TEXT_LINE_HEIGHT_MULT).max(max_ascent + max_descent);
    let extra_lines = line_widths.len().saturating_sub(1) as f64;

    let placements = pending_placements
        .into_iter()
        .map(|(line_idx, ib, x_pt)| {
            let baseline_y = (line_idx as f64) * line_height_pt;
            let top_y = baseline_y - (ib.height_pt + ib.baseline_offset_pt);
            ResolvedInlineBox { id: ib.id, x_pt, y_pt: top_y, width_pt: ib.width_pt, height_pt: ib.height_pt }
        })
        .collect();

    InlineBoxLineLayout {
        width_pt: max_width,
        ascent_pt: max_ascent,
        descent_pt: max_descent + extra_lines * line_height_pt,
        line_height_pt,
        placements,
    }
}
