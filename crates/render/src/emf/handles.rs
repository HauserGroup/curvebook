use curvebook_chart::{LineCap, LineJoin, StrokePaint};
use curvebook_palette::{LineDashStyle, Rgba8};
use curvebook_text::{FontFamilyKind, SpanSlope, SpanWeight};

use crate::rasterizer::RenderError;

use super::{
    BS_SOLID, EMR_CREATEBRUSHINDIRECT, EMR_CREATEPEN, EMR_DELETEOBJECT, EMR_EXTCREATEFONTINDIRECTW, EMR_EXTCREATEPEN, EMR_SELECTOBJECT,
    EMR_SETTEXTCOLOR, EmfWriter, MAX_CACHED_BRUSHES, MAX_CACHED_FONTS, MAX_CACHED_PENS, PS_ENDCAP_FLAT, PS_ENDCAP_ROUND, PS_ENDCAP_SQUARE,
    PS_GEOMETRIC, PS_JOIN_BEVEL, PS_JOIN_MITER, PS_JOIN_ROUND, PS_SOLID, PS_USERSTYLE, STOCK_ANSI_VAR_FONT, STOCK_BLACK_PEN, STOCK_NULL_BRUSH,
    STOCK_NULL_PEN, blend_over_bg, colorref, scale_logical,
};

pub(super) struct HandlePool {
    free_slots: Vec<u32>,
    next_slot: u32,
    max_slot_used: u16,
}

impl HandlePool {
    pub(super) const fn new() -> Self {
        // Handle slot 0 is reserved by the ECMA-234 Enhanced Metafile specification.
        Self { free_slots: Vec::new(), next_slot: 1, max_slot_used: 0 }
    }

    pub(super) fn alloc(&mut self) -> Result<u32, RenderError> {
        let slot = if let Some(reused) = self.free_slots.pop() {
            reused
        } else {
            let s = self.next_slot;
            self.next_slot =
                self.next_slot.checked_add(1).ok_or_else(|| RenderError::EncodingFailed { message: String::from("EMF handle table overflow") })?;
            s
        };
        let slot_u16 = u16::try_from(slot).map_err(|_| RenderError::EncodingFailed { message: String::from("EMF handle count exceeds u16") })?;
        if slot_u16 > self.max_slot_used {
            self.max_slot_used = slot_u16;
        }
        Ok(slot)
    }

    pub(super) fn free(&mut self, slot: u32) {
        self.free_slots.push(slot);
    }

    pub(super) const fn n_handles(&self) -> u16 {
        self.max_slot_used.saturating_add(1)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct PenKey {
    colorref: u32,
    width_log: i32,
    use_ext: bool,
    dash: LineDashStyle,
    cap: LineCap,
    join: LineJoin,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct FontKey {
    family: String,
    lf_height: i32,
    escapement_tenths: i32,
    weight: SpanWeight,
    slope: SpanSlope,
    underline: bool,
}

impl EmfWriter {
    pub(super) fn acquire_solid_brush(&mut self, color: Rgba8) -> Result<(u32, bool), RenderError> {
        let key = colorref(color);
        if let Some(&handle) = self.brush_cache.get(&key) {
            return Ok((handle, true));
        }
        let handle = self.create_solid_brush(color)?;
        if self.brush_cache.len() < MAX_CACHED_BRUSHES {
            self.brush_cache.insert(key, handle);
            Ok((handle, true))
        } else {
            Ok((handle, false))
        }
    }

    fn create_solid_brush(&mut self, color: Rgba8) -> Result<u32, RenderError> {
        let handle = self.handles.alloc()?;
        let mut payload = Vec::with_capacity(16);
        payload.extend_from_slice(&handle.to_le_bytes());
        payload.extend_from_slice(&BS_SOLID.to_le_bytes());
        payload.extend_from_slice(&colorref(color).to_le_bytes());
        payload.extend_from_slice(&0u32.to_le_bytes()); // lbHatch
        self.emit_record(EMR_CREATEBRUSHINDIRECT, &payload)?;
        Ok(handle)
    }

    pub(super) fn acquire_pen(&mut self, stroke: StrokePaint) -> Result<(u32, bool), RenderError> {
        let width_log = scale_logical(stroke.width_pt).max(1);
        let color = blend_over_bg(stroke.color, self.bg_color);
        // Windows GDI `EMR_CREATEPEN` (`PS_SOLID`) forces round caps and joins for strokes wider
        // than 1 device pixel, so thick solid strokes with flat/square caps or miter/bevel joins
        // must use geometric `EMR_EXTCREATEPEN`. Keep `EMR_CREATEPEN` for narrow <=1pt Butt/Miter
        // or Round/Round solid pens.
        let non_round_thick = stroke.width_pt > 1.0 && (stroke.cap != LineCap::Round || stroke.join != LineJoin::Round);
        let use_ext = stroke.dash != LineDashStyle::Solid || stroke.cap == LineCap::Square || stroke.join == LineJoin::Bevel || non_round_thick;
        let key = PenKey { colorref: colorref(color), width_log, use_ext, dash: stroke.dash, cap: stroke.cap, join: stroke.join };
        if let Some(&handle) = self.pen_cache.get(&key) {
            return Ok((handle, true));
        }
        let handle = self.create_pen(key)?;
        if self.pen_cache.len() < MAX_CACHED_PENS {
            self.pen_cache.insert(key, handle);
            Ok((handle, true))
        } else {
            Ok((handle, false))
        }
    }

    fn create_pen(&mut self, key: PenKey) -> Result<u32, RenderError> {
        let handle = self.handles.alloc()?;

        if !key.use_ext {
            let mut payload = Vec::with_capacity(20);
            payload.extend_from_slice(&handle.to_le_bytes());
            payload.extend_from_slice(&PS_SOLID.to_le_bytes());
            payload.extend_from_slice(&key.width_log.to_le_bytes());
            payload.extend_from_slice(&0i32.to_le_bytes());
            payload.extend_from_slice(&key.colorref.to_le_bytes());
            self.emit_record(EMR_CREATEPEN, &payload)?;
            return Ok(handle);
        }

        let cap_bits = match key.cap {
            LineCap::Butt => PS_ENDCAP_FLAT,
            LineCap::Round => PS_ENDCAP_ROUND,
            LineCap::Square => PS_ENDCAP_SQUARE,
        };
        let join_bits = match key.join {
            LineJoin::Miter => PS_JOIN_MITER,
            LineJoin::Round => PS_JOIN_ROUND,
            LineJoin::Bevel => PS_JOIN_BEVEL,
        };
        let dash_mults = key.dash.dash_multipliers();
        let style_bits = if dash_mults.is_empty() { PS_SOLID } else { PS_USERSTYLE };
        let pen_style = PS_GEOMETRIC | style_bits | cap_bits | join_bits;

        let style_entries: Vec<u32> = dash_mults.iter().map(|m| ((m * f64::from(key.width_log)).round() as i64).max(1) as u32).collect();
        let n_entries = u32::try_from(style_entries.len()).unwrap_or(0);

        let mut payload = Vec::with_capacity(48 + style_entries.len().max(1) * 4);
        payload.extend_from_slice(&handle.to_le_bytes());
        payload.extend_from_slice(&0u32.to_le_bytes()); // offBmi
        payload.extend_from_slice(&0u32.to_le_bytes()); // cbBmi
        payload.extend_from_slice(&0u32.to_le_bytes()); // offBits
        payload.extend_from_slice(&0u32.to_le_bytes()); // cbBits
        // EXTLOGPEN fields:
        payload.extend_from_slice(&pen_style.to_le_bytes());
        payload.extend_from_slice(&(key.width_log as u32).to_le_bytes());
        payload.extend_from_slice(&BS_SOLID.to_le_bytes());
        payload.extend_from_slice(&key.colorref.to_le_bytes());
        payload.extend_from_slice(&0u32.to_le_bytes()); // elpHatch
        payload.extend_from_slice(&n_entries.to_le_bytes());
        if style_entries.is_empty() {
            payload.extend_from_slice(&0u32.to_le_bytes()); // trailing StyleEntry[0] padding per Win32 EXTLOGPEN
        } else {
            for entry in &style_entries {
                payload.extend_from_slice(&entry.to_le_bytes());
            }
        }
        self.emit_record(EMR_EXTCREATEPEN, &payload)?;
        Ok(handle)
    }

    pub(super) fn acquire_font(
        &mut self,
        family: &str,
        size_pt: f64,
        escapement_tenths: i32,
        weight: SpanWeight,
        slope: SpanSlope,
        underline: bool,
    ) -> Result<(u32, bool), RenderError> {
        let lf_height = -scale_logical(size_pt).max(1);
        let key = FontKey { family: family.to_owned(), lf_height, escapement_tenths, weight, slope, underline };
        if let Some(&handle) = self.font_cache.get(&key) {
            return Ok((handle, true));
        }
        let handle = self.create_font(family, size_pt, escapement_tenths, weight, slope, underline)?;
        if self.font_cache.len() < MAX_CACHED_FONTS {
            self.font_cache.insert(key, handle);
            Ok((handle, true))
        } else {
            Ok((handle, false))
        }
    }

    fn create_font(
        &mut self,
        family: &str,
        size_pt: f64,
        escapement_tenths: i32,
        weight: SpanWeight,
        slope: SpanSlope,
        underline: bool,
    ) -> Result<u32, RenderError> {
        let handle = self.handles.alloc()?;
        let lf_height = -scale_logical(size_pt).max(1);
        let lf_weight: i32 = match weight {
            SpanWeight::Regular => 400,
            SpanWeight::Bold => 700,
        };
        let lf_italic: u8 = u8::from(slope == SpanSlope::Italic);
        let lf_underline: u8 = u8::from(underline);

        // Emit full 332-byte `EMR_EXTCREATEFONTINDIRECTW` (`EXTLOGFONTW` = 320 bytes).
        let mut payload = Vec::with_capacity(324);
        payload.extend_from_slice(&handle.to_le_bytes());
        // LOGFONTW (92 bytes):
        payload.extend_from_slice(&lf_height.to_le_bytes());
        payload.extend_from_slice(&0i32.to_le_bytes()); // lfWidth
        payload.extend_from_slice(&escapement_tenths.to_le_bytes());
        payload.extend_from_slice(&escapement_tenths.to_le_bytes()); // lfOrientation
        payload.extend_from_slice(&lf_weight.to_le_bytes());
        payload.push(lf_italic);
        payload.push(lf_underline); // lfUnderline
        payload.push(0); // lfStrikeOut
        payload.push(1); // DEFAULT_CHARSET
        payload.push(0); // OUT_DEFAULT_PRECIS
        payload.push(0); // CLIP_DEFAULT_PRECIS
        payload.push(4); // ANTIALIASED_QUALITY
        let pitch_and_family: u8 = match FontFamilyKind::from_family_name(family) {
            FontFamilyKind::UiMono => 0x31,                               // FIXED_PITCH | FF_MODERN
            FontFamilyKind::ScientificSerif => 0x12,                      // VARIABLE_PITCH | FF_ROMAN
            FontFamilyKind::UiSans | FontFamilyKind::GridTabular => 0x22, // VARIABLE_PITCH | FF_SWISS
        };
        payload.push(pitch_and_family);
        push_utf16_fixed(&mut payload, family, 32); // lfFaceName[32] (64 bytes)
        // EXTLOGFONTW extension (228 bytes):
        push_utf16_fixed(&mut payload, family, 64); // elfFullName[64] (128 bytes)
        let style_name = match (weight, slope) {
            (SpanWeight::Regular, SpanSlope::Upright) => "Regular",
            (SpanWeight::Bold, SpanSlope::Upright) => "Bold",
            (SpanWeight::Regular, SpanSlope::Italic) => "Italic",
            (SpanWeight::Bold, SpanSlope::Italic) => "Bold Italic",
        };
        push_utf16_fixed(&mut payload, style_name, 32); // elfStyle[32] (64 bytes)
        payload.resize(payload.len() + 36, 0); // elfVersion..elfPanose + 2-byte struct alignment
        self.emit_record(EMR_EXTCREATEFONTINDIRECTW, &payload)?;
        Ok(handle)
    }

    pub(super) fn select_object(&mut self, handle: u32) -> Result<(), RenderError> {
        self.emit_u32_record(EMR_SELECTOBJECT, &[handle])
    }

    pub(super) fn select_brush(&mut self, handle: u32) -> Result<(), RenderError> {
        if self.active_dc.brush != handle {
            self.select_object(handle)?;
            self.active_dc.brush = handle;
        }
        Ok(())
    }

    pub(super) fn select_pen(&mut self, handle: u32) -> Result<(), RenderError> {
        if self.active_dc.pen != handle {
            self.select_object(handle)?;
            self.active_dc.pen = handle;
        }
        Ok(())
    }

    pub(super) fn select_font(&mut self, handle: u32) -> Result<(), RenderError> {
        if self.active_dc.font != handle {
            self.select_object(handle)?;
            self.active_dc.font = handle;
        }
        Ok(())
    }

    pub(super) fn set_text_color(&mut self, cr: u32) -> Result<(), RenderError> {
        if self.active_dc.text_color != Some(cr) {
            self.emit_u32_record(EMR_SETTEXTCOLOR, &[cr])?;
            self.active_dc.text_color = Some(cr);
        }
        Ok(())
    }

    pub(super) fn cleanup_cached_handles(&mut self) -> Result<(), RenderError> {
        if !self.brush_cache.is_empty() && self.active_dc.brush != 0 && self.active_dc.brush != STOCK_NULL_BRUSH {
            self.select_brush(STOCK_NULL_BRUSH)?;
        }
        if !self.pen_cache.is_empty() && self.active_dc.pen != 0 && self.active_dc.pen != STOCK_BLACK_PEN && self.active_dc.pen != STOCK_NULL_PEN {
            self.select_pen(STOCK_BLACK_PEN)?;
        }
        if !self.font_cache.is_empty() && self.active_dc.font != 0 && self.active_dc.font != STOCK_ANSI_VAR_FONT {
            self.select_font(STOCK_ANSI_VAR_FONT)?;
        }
        let mut to_delete: Vec<u32> = Vec::with_capacity(self.brush_cache.len() + self.pen_cache.len() + self.font_cache.len());
        to_delete.extend(self.brush_cache.drain().map(|(_, h)| h));
        to_delete.extend(self.pen_cache.drain().map(|(_, h)| h));
        to_delete.extend(self.font_cache.drain().map(|(_, h)| h));
        to_delete.sort_unstable();
        for handle in to_delete {
            self.delete_object(handle)?;
        }
        Ok(())
    }

    pub(super) fn delete_object(&mut self, handle: u32) -> Result<(), RenderError> {
        self.emit_u32_record(EMR_DELETEOBJECT, &[handle])?;
        self.handles.free(handle);
        Ok(())
    }
}

/// Normalize an optional CSS/scene font-family list to a Windows GDI `LOGFONTW.lfFaceName`.
///
/// Defaults to `"Arial"`, which is metrically identical to Liberation Sans (the bundled export
/// sans-serif family) and universally installed on Windows and Microsoft Office.
pub(super) fn normalize_emf_font_family(raw: Option<&str>) -> &str {
    let Some(list) = raw else {
        return "Arial";
    };
    for candidate in list.split(',') {
        let trimmed = candidate.trim().trim_matches(|c| c == '"' || c == '\'').trim();
        if trimmed.is_empty() {
            continue;
        }
        return match trimmed.to_ascii_lowercase().as_str() {
            "sans-serif" | "system-ui" | "-apple-system" => "Arial",
            "serif" => "Times New Roman",
            "monospace" => "Courier New",
            _ => trimmed,
        };
    }
    "Arial"
}

pub(super) fn push_utf16_fixed(out: &mut Vec<u8>, text: &str, max_units: usize) {
    let mut written = 0usize;
    let mut buf = [0u16; 2];
    for ch in text.chars() {
        let encoded = ch.encode_utf16(&mut buf);
        if written.saturating_add(encoded.len()).saturating_add(1) > max_units {
            break;
        }
        for &unit in encoded.iter() {
            out.extend_from_slice(&unit.to_le_bytes());
            written += 1;
        }
    }
    while written < max_units {
        out.extend_from_slice(&0u16.to_le_bytes());
        written += 1;
    }
}
