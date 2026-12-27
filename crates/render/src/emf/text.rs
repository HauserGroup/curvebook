use curvebook_chart::{PointPt, PositionedText, RectPt};
use curvebook_palette::Rgba8;
use curvebook_text::{
    ExportFallbackEvent, ExportTypography, RICH_TEXT_LINE_HEIGHT_MULT, RichSpan, RichText, SpanScript, contains_rtl_script, effective_span_scale,
    measure_text_pt_with_typography,
    metrics::{reorder_rich_text_bidi_with_logical, rich_contains_rtl, split_rich_text_lines},
    script_baseline_offset_pt,
};

use crate::rasterizer::RenderError;

use super::handles::normalize_emf_font_family;
use super::{
    BoundsRect, EMR_EXTTEXTOUTW, EmfWriter, GM_COMPATIBLE, LOGICAL_SCALE, STOCK_ANSI_VAR_FONT, blend_over_bg, colorref, point_is_finite,
    point_to_logical, pt_to_dev_px, push_rect_bytes, scale_logical,
};

/// `[MS-EMF]` §2.1.11 `ETO_IGNORELANGUAGE` (`0x1000`): string is already in visual display order,
/// preventing Windows GDI / Uniscribe from reversing RTL spans a second time (`CB-1782`).
const ETO_IGNORELANGUAGE: u32 = 0x0000_1000;

pub(super) struct EmfTextSpanSpec<'a> {
    pub(super) span: &'a RichSpan,
    pub(super) origin_pt: PointPt,
    pub(super) size_pt: f64,
    pub(super) rad: f64,
    pub(super) escapement_tenths: i32,
    pub(super) color: Rgba8,
    pub(super) typography: &'a ExportTypography,
    pub(super) is_visual_rtl: bool,
}

impl EmfWriter {
    pub(super) fn emit_text(
        &mut self,
        text: &PositionedText,
        typography: &ExportTypography,
        mut fallbacks: Option<&mut Vec<ExportFallbackEvent>>,
    ) -> Result<(), RenderError> {
        if !point_is_finite(text.anchor_pt) || !text.font_size_pt.is_finite() || text.font_size_pt <= 0.0 || text.rich.spans.is_empty() {
            return Ok(());
        }
        let lines = split_rich_text_lines(&text.rich);
        if lines.is_empty() {
            return Ok(());
        }
        let line_step = text.font_size_pt * RICH_TEXT_LINE_HEIGHT_MULT;
        let norm_deg = if text.rotation_deg.is_finite() { text.rotation_deg.rem_euclid(360.0) } else { 0.0 };
        let rad = norm_deg.to_radians();
        let (sin_a, cos_a) = rad.sin_cos();
        let escapement_tenths = (((-norm_deg).rem_euclid(360.0) * 10.0).round() as i32).rem_euclid(3600);

        for (line_idx, line) in lines.iter().enumerate() {
            if line.spans.is_empty() {
                continue;
            }
            let total_w = measure_text_pt_with_typography(line, text.font_size_pt, typography, fallbacks.as_deref_mut()).width_pt;
            let anchor_dx = text.anchor.horizontal_offset_pt(total_w);
            let line_y = (line_idx as f64) * line_step;
            let mut cursor_x = anchor_dx;

            let visual_spans;
            let span_entries: Vec<(&RichSpan, &str, bool)> = if rich_contains_rtl(line) {
                visual_spans = reorder_rich_text_bidi_with_logical(line);
                visual_spans.iter().map(|vs| (&vs.span, vs.logical_text.as_str(), vs.is_rtl)).collect()
            } else {
                line.spans.iter().map(|s| (s, s.text.as_str(), false)).collect()
            };

            for (span, logical_text, is_rtl) in span_entries {
                if span.text.is_empty() {
                    continue;
                }
                let span_size_pt = text.font_size_pt * effective_span_scale(span);
                let baseline_dy = line_y + script_baseline_offset_pt(span.script, text.font_size_pt);
                let measure_span = RichSpan { text: logical_text.to_owned(), ..span.clone() };
                let span_w = measure_text_pt_with_typography(&RichText::new(vec![measure_span]), text.font_size_pt, typography, None).width_pt;
                let raw_color = span.color.unwrap_or(text.color);
                if raw_color.a > 0 && span_size_pt > 0.0 {
                    let x_pt = text.anchor_pt.x + cursor_x * cos_a - baseline_dy * sin_a;
                    let y_pt = text.anchor_pt.y + cursor_x * sin_a + baseline_dy * cos_a;
                    let origin = PointPt::new(x_pt, y_pt);
                    let color = if raw_color.a == u8::MAX {
                        raw_color
                    } else {
                        let span_box = text_span_bbox_pt(origin, span_w, span_size_pt, sin_a, cos_a);
                        let under_color = self.effective_under_color(span_box);
                        blend_over_bg(raw_color, under_color)
                    };
                    self.emit_text_span(EmfTextSpanSpec {
                        span,
                        origin_pt: origin,
                        size_pt: span_size_pt,
                        rad,
                        escapement_tenths,
                        color,
                        typography,
                        is_visual_rtl: is_rtl || contains_rtl_script(&span.text),
                    })?;
                }
                cursor_x += span_w;
            }
        }
        Ok(())
    }

    pub(super) fn emit_text_span(&mut self, spec: EmfTextSpanSpec<'_>) -> Result<(), RenderError> {
        let EmfTextSpanSpec { span, origin_pt, size_pt, rad, escapement_tenths, color, typography, is_visual_rtl } = spec;
        let remaining = self.max_output_bytes.saturating_sub(self.buf.len());
        let max_units = remaining.saturating_sub(84) / 6;
        let mut needed_units = 0usize;
        for ch in span.text.chars() {
            if ch == '\n' || ch == '\r' {
                continue;
            }
            let unit_count = if ch == '\t' { 4 } else { ch.len_utf16() };
            needed_units = needed_units.saturating_add(unit_count);
            if needed_units > max_units {
                return Err(RenderError::EncodingFailed {
                    message: format!("EMF text span exceeds maximum output budget {} bytes", self.max_output_bytes),
                });
            }
        }
        if needed_units == 0 {
            return Ok(());
        }

        let mut utf16_units: Vec<u16> = Vec::with_capacity(needed_units);
        let mut dx_logical: Vec<u32> = Vec::with_capacity(needed_units);
        let mut total_adv_pt = 0.0_f64;
        let mut single_char = RichText::new(vec![RichSpan {
            text: String::with_capacity(4),
            weight: span.weight,
            slope: span.slope,
            script: SpanScript::default(),
            underline: false,
            scale: 1.0,
            color: None,
            font_family: span.font_family.clone(),
        }]);
        let mut measure_char_adv = |ch: char| -> f64 {
            if let Some(s) = single_char.spans.first_mut() {
                s.text.clear();
                s.text.push(ch);
            }
            measure_text_pt_with_typography(&single_char, size_pt, typography, None).width_pt.max(0.0)
        };

        for ch in span.text.chars() {
            if ch == '\n' || ch == '\r' {
                continue;
            }
            if ch == '\t' {
                let space_adv_pt = measure_char_adv(' ');
                let space_adv_log = scale_logical(space_adv_pt).max(0) as u32;
                for _ in 0..4 {
                    utf16_units.push(u16::from(b' '));
                    dx_logical.push(space_adv_log);
                }
                total_adv_pt += 4.0 * space_adv_pt;
                continue;
            }
            let adv_pt = measure_char_adv(ch);
            let adv_log = scale_logical(adv_pt).max(0) as u32;
            let mut u16_buf = [0u16; 2];
            let encoded = ch.encode_utf16(&mut u16_buf);
            if let Some(&first) = encoded.first() {
                utf16_units.push(first);
                dx_logical.push(adv_log);
            }
            if let Some(&second) = encoded.get(1) {
                utf16_units.push(second);
                dx_logical.push(0);
            }
            total_adv_pt += adv_pt;
        }

        let family = normalize_emf_font_family(span.font_family.as_deref());
        let (font_handle, font_cached) = self.acquire_font(family, size_pt, escapement_tenths, span.weight, span.slope, span.underline)?;
        self.select_font(font_handle)?;
        self.set_text_color(colorref(color))?;

        let (lx, ly) = point_to_logical(origin_pt);
        let (sin_a, cos_a) = rad.sin_cos();
        let mut span_bounds = BoundsRect::empty();
        for u in [0.0_f64, total_adv_pt] {
            for v in [-size_pt, 0.25 * size_pt] {
                let px = origin_pt.x + u * cos_a - v * sin_a;
                let py = origin_pt.y + u * sin_a + v * cos_a;
                span_bounds.include_pt(pt_to_dev_px(px), pt_to_dev_px(py));
            }
        }
        self.bounds.include_rect(span_bounds);

        let n_chars =
            u32::try_from(utf16_units.len()).map_err(|_| RenderError::EncodingFailed { message: String::from("EMF text length overflow") })?;
        let str_bytes = utf16_units.len() * 2;
        let padded_str_bytes = (str_bytes + 3) & !3;
        let off_string: u32 = 76; // 28 (EMR_EXTTEXTOUTW fields before EMRTEXT) + 40 (EMRTEXT) + 8 (EMR header)
        let off_dx = off_string + padded_str_bytes as u32;
        let ex_scale = (2540.0_f64 / (72.0 * LOGICAL_SCALE)) as f32;

        let payload_len = (off_dx as usize)
            .checked_add(dx_logical.len().saturating_mul(4))
            .and_then(|n| n.checked_sub(8))
            .ok_or_else(|| RenderError::EncodingFailed { message: String::from("EMF text payload size overflow") })?;
        self.ensure_budget(8usize.saturating_add((payload_len + 3) & !3))?;
        let mut payload = Vec::with_capacity(payload_len);
        push_rect_bytes(&mut payload, span_bounds.as_ltrb(self.metrics.vp_w, self.metrics.vp_h));
        payload.extend_from_slice(&GM_COMPATIBLE.to_le_bytes());
        payload.extend_from_slice(&ex_scale.to_le_bytes());
        payload.extend_from_slice(&ex_scale.to_le_bytes());
        // EMRTEXT structure:
        payload.extend_from_slice(&lx.to_le_bytes());
        payload.extend_from_slice(&ly.to_le_bytes());
        payload.extend_from_slice(&n_chars.to_le_bytes());
        payload.extend_from_slice(&off_string.to_le_bytes());
        let f_options = if is_visual_rtl { ETO_IGNORELANGUAGE } else { 0u32 };
        payload.extend_from_slice(&f_options.to_le_bytes()); // fOptions
        push_rect_bytes(&mut payload, [0, 0, -1, -1]); // rcl (unused without ETO_OPAQUE/ETO_CLIPPED)
        payload.extend_from_slice(&off_dx.to_le_bytes());
        for unit in &utf16_units {
            payload.extend_from_slice(&unit.to_le_bytes());
        }
        payload.resize(payload.len() + (padded_str_bytes - str_bytes), 0);
        for dx in &dx_logical {
            payload.extend_from_slice(&dx.to_le_bytes());
        }

        self.emit_record(EMR_EXTTEXTOUTW, &payload)?;
        if !font_cached {
            self.select_font(STOCK_ANSI_VAR_FONT)?;
            self.delete_object(font_handle)?;
        }
        Ok(())
    }
}

fn text_span_bbox_pt(origin_pt: PointPt, span_w: f64, size_pt: f64, sin_a: f64, cos_a: f64) -> Option<RectPt> {
    let adv = if span_w.is_finite() && span_w > 0.0 { span_w } else { 0.0 };
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for u in [0.0_f64, adv] {
        for v in [-size_pt, 0.25 * size_pt] {
            let px = origin_pt.x + u * cos_a - v * sin_a;
            let py = origin_pt.y + u * sin_a + v * cos_a;
            if !px.is_finite() || !py.is_finite() {
                return None;
            }
            min_x = min_x.min(px);
            min_y = min_y.min(py);
            max_x = max_x.max(px);
            max_y = max_y.max(py);
        }
    }
    Some(RectPt::new(min_x, min_y, (max_x - min_x).max(0.0), (max_y - min_y).max(0.0)))
}
