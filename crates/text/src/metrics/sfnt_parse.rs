use std::sync::atomic::{AtomicU64, Ordering};

use curvebook_math::SafeClamp;
use read_fonts::tables::cmap::{Cmap, Cmap0, Cmap4, Cmap12, CmapIterLimits, CmapSubtable, PlatformId};
use read_fonts::tables::head::MacStyle;
use read_fonts::tables::name::Name;
use read_fonts::tables::os2::{Os2, SelectionFlags};
use read_fonts::tables::post::Post;
use read_fonts::types::{GlyphId, Tag};
use read_fonts::{CollectionRef, FontData, FontRead, FontRef, ReadError, TTCHeader, TableProvider};
use serde::{Deserialize, Serialize};

use crate::markup::{SpanSlope, SpanWeight};

use super::core14_advance_em;

/// Cached, pre-validated SFNT scalar metadata for constructing [`TrueTypeFont`] without
/// re-scanning the table directory or re-validating `head`/`hhea`/`maxp`/`hmtx`/`cmap`.
#[derive(Clone, Copy)]
pub(crate) struct TrueTypeFaceHeader {
    units_per_em: u16,
    x_min: i16,
    y_min: i16,
    x_max: i16,
    y_max: i16,
    mac_style: MacStyle,
    index_to_loc_format: i16,
    ascent: i16,
    descent: i16,
    line_gap: i16,
    num_glyphs: u16,
    cmap_subtables: CmapSubtables,
    has_glyf_outlines: bool,
    y_subscript_x_size: i16,
    y_subscript_y_size: i16,
    y_subscript_y_offset: i16,
    y_superscript_x_size: i16,
    y_superscript_y_size: i16,
    y_superscript_y_offset: i16,
}

/// Typographic subscript and superscript sizing and vertical offset metrics normalized to `em`
/// fractions (`1.0` = `units_per_em`).
///
/// Vertical offsets use font Y-up coordinates: negative shifts below the baseline (subscripts,
/// default `-0.2`), positive shifts above the baseline (superscripts, default `+0.5`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ScriptMetrics {
    pub subscript_x_size_em: f64,
    pub subscript_y_size_em: f64,
    pub subscript_y_offset_em: f64,
    pub superscript_x_size_em: f64,
    pub superscript_y_size_em: f64,
    pub superscript_y_offset_em: f64,
}

impl Default for ScriptMetrics {
    fn default() -> Self {
        Self {
            subscript_x_size_em: 0.6,
            subscript_y_size_em: 0.6,
            subscript_y_offset_em: -0.2,
            superscript_x_size_em: 0.6,
            superscript_y_size_em: 0.6,
            superscript_y_offset_em: 0.5,
        }
    }
}

static NEXT_FONT_CACHE_ID: AtomicU64 = AtomicU64::new(1);

pub(crate) fn next_font_cache_id() -> u64 {
    NEXT_FONT_CACHE_ID.fetch_add(1, Ordering::Relaxed)
}

/// Safe, zero-allocation SFNT/TrueType font metric & glyph slice reader backed by `read-fonts`.
#[derive(Clone)]
pub struct TrueTypeFont<'a> {
    font: FontRef<'a>,
    cache_id: u64,
    units_per_em: u16,
    x_min: i16,
    y_min: i16,
    x_max: i16,
    y_max: i16,
    mac_style: MacStyle,
    index_to_loc_format: i16,
    ascent: i16,
    descent: i16,
    line_gap: i16,
    num_glyphs: u16,
    cmap_subtables: CmapSubtables,
    has_glyf_outlines: bool,
    y_subscript_x_size: i16,
    y_subscript_y_size: i16,
    y_subscript_y_offset: i16,
    y_superscript_x_size: i16,
    y_superscript_y_size: i16,
    y_superscript_y_offset: i16,
}

impl std::fmt::Debug for TrueTypeFont<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TrueTypeFont")
            .field("units_per_em", &self.units_per_em)
            .field("num_glyphs", &self.num_glyphs)
            .field("index_to_loc_format", &self.index_to_loc_format)
            .finish_non_exhaustive()
    }
}

impl<'a> TrueTypeFont<'a> {
    /// Parse an SFNT/TrueType font byte slice (`head`, `hhea`, `maxp`, `cmap`, `hmtx`, plus optional
    /// `loca`/`glyf`), returning `None` if malformed or missing required tables.
    #[must_use]
    pub fn parse(bytes: &'a [u8]) -> Option<Self> {
        Self::parse_checked_at(bytes, 0).ok()
    }

    /// Parse an SFNT/TrueType font face starting at `sfnt_offset` inside `bytes` (used both for
    /// standalone SFNT files at `0` and individual faces inside a `.ttc` TrueType collection).
    #[must_use]
    pub fn parse_at(bytes: &'a [u8], sfnt_offset: usize) -> Option<Self> {
        Self::parse_checked_at(bytes, sfnt_offset).ok()
    }

    /// Parse and validate an SFNT/TrueType font byte slice, returning a structured [`crate::TextError`]
    /// on malformed headers, missing required tables, or unsupported `cmap` subtables.
    ///
    /// # Errors
    /// Returns [`crate::TextError`] when the SFNT directory or required tables are invalid.
    pub fn parse_checked(bytes: &'a [u8]) -> Result<Self, crate::TextError> {
        Self::parse_checked_at(bytes, 0)
    }

    /// Parse and validate an SFNT/TrueType font face starting at `sfnt_offset` inside `bytes`.
    ///
    /// # Errors
    /// Returns [`crate::TextError`] when the SFNT directory or required tables are invalid.
    pub fn parse_checked_at(bytes: &'a [u8], sfnt_offset: usize) -> Result<Self, crate::TextError> {
        if let Ok(collection) = CollectionRef::new(bytes) {
            let ttc = TTCHeader::read(FontData::new(bytes)).map_err(map_read_error)?;
            let face_index = ttc
                .table_directory_offsets()
                .iter()
                .position(|off| usize::try_from(off.get()).ok() == Some(sfnt_offset))
                .and_then(|idx| u32::try_from(idx).ok())
                .ok_or_else(|| invalid_sfnt("SFNT offset not found in TTC header"))?;
            let font = collection.get(face_index).map_err(map_read_error)?;
            return Self::from_font_ref(font);
        }
        if sfnt_offset != 0 {
            return Err(invalid_sfnt("non-zero SFNT offset on non-TTC font"));
        }
        let font = FontRef::new(bytes).map_err(map_read_error)?;
        Self::from_font_ref(font)
    }

    /// Parse a single SFNT or TrueType Collection (`.ttc`) byte slice into `(sfnt_offset, font)` pairs.
    #[must_use]
    pub fn parse_collection(bytes: &'a [u8]) -> Vec<(usize, Self)> {
        if let (Ok(collection), Ok(ttc)) = (CollectionRef::new(bytes), TTCHeader::read(FontData::new(bytes))) {
            return ttc
                .table_directory_offsets()
                .iter()
                .enumerate()
                .take(64)
                .filter_map(|(idx, off_be)| {
                    let off = usize::try_from(off_be.get()).ok()?;
                    let idx_u32 = u32::try_from(idx).ok()?;
                    let font = collection.get(idx_u32).ok()?;
                    let parsed = Self::from_font_ref(font).ok()?;
                    Some((off, parsed))
                })
                .collect();
        }
        Self::parse_at(bytes, 0).map_or_else(Vec::new, |font| vec![(0, font)])
    }

    pub(crate) fn from_font_ref(font: FontRef<'a>) -> Result<Self, crate::TextError> {
        validate_sfnt_directory(&font)?;
        let head = font.head().map_err(map_read_error)?;
        let units_per_em = head.units_per_em();
        if !(16..=16384).contains(&units_per_em) {
            return Err(invalid_sfnt("head unitsPerEm outside 16..=16384"));
        }
        let hhea = font.hhea().map_err(map_read_error)?;
        let maxp = font.maxp().map_err(map_read_error)?;
        let num_glyphs = maxp.num_glyphs();
        if num_glyphs == 0 {
            return Err(invalid_sfnt("maxp numGlyphs is zero"));
        }
        let num_h_metrics = hhea.number_of_h_metrics();
        if num_h_metrics == 0 || num_h_metrics > num_glyphs {
            return Err(invalid_sfnt("hhea numberOfHMetrics out of range for maxp numGlyphs"));
        }
        let hmtx_data = font.table_data(Tag::new(b"hmtx")).ok_or(crate::TextError::MissingSfntTable { tag: *b"hmtx" })?;
        if hmtx_data.len() < usize::from(num_h_metrics) * 4 {
            return Err(invalid_sfnt("hmtx table shorter than numberOfHMetrics * 4"));
        }
        let _ = font.hmtx().map_err(map_read_error)?;
        let cmap = font.cmap().map_err(map_read_error)?;
        let cmap_subtables = CmapSubtables::parse(&cmap)?;
        let has_glyf_outlines = font.table_data(Tag::new(b"loca")).is_some() && font.table_data(Tag::new(b"glyf")).is_some();
        let (y_sub_x, y_sub_y, y_sub_off, y_sup_x, y_sup_y, y_sup_off) = font.os2().ok().map_or((0, 0, 0, 0, 0, 0), |os2| {
            (
                os2.y_subscript_x_size(),
                os2.y_subscript_y_size(),
                os2.y_subscript_y_offset(),
                os2.y_superscript_x_size(),
                os2.y_superscript_y_size(),
                os2.y_superscript_y_offset(),
            )
        });

        Ok(Self {
            font,
            cache_id: next_font_cache_id(),
            units_per_em,
            x_min: head.x_min(),
            y_min: head.y_min(),
            x_max: head.x_max(),
            y_max: head.y_max(),
            mac_style: head.mac_style(),
            index_to_loc_format: head.index_to_loc_format(),
            ascent: hhea.ascender().to_i16(),
            descent: hhea.descender().to_i16(),
            line_gap: hhea.line_gap().to_i16(),
            num_glyphs,
            cmap_subtables,
            has_glyf_outlines,
            y_subscript_x_size: y_sub_x,
            y_subscript_y_size: y_sub_y,
            y_subscript_y_offset: y_sub_off,
            y_superscript_x_size: y_sup_x,
            y_superscript_y_size: y_sup_y,
            y_superscript_y_offset: y_sup_off,
        })
    }

    pub(crate) const fn header(&self) -> TrueTypeFaceHeader {
        TrueTypeFaceHeader {
            units_per_em: self.units_per_em,
            x_min: self.x_min,
            y_min: self.y_min,
            x_max: self.x_max,
            y_max: self.y_max,
            mac_style: self.mac_style,
            index_to_loc_format: self.index_to_loc_format,
            ascent: self.ascent,
            descent: self.descent,
            line_gap: self.line_gap,
            num_glyphs: self.num_glyphs,
            cmap_subtables: self.cmap_subtables,
            has_glyf_outlines: self.has_glyf_outlines,
            y_subscript_x_size: self.y_subscript_x_size,
            y_subscript_y_size: self.y_subscript_y_size,
            y_subscript_y_offset: self.y_subscript_y_offset,
            y_superscript_x_size: self.y_superscript_x_size,
            y_superscript_y_size: self.y_superscript_y_size,
            y_superscript_y_offset: self.y_superscript_y_offset,
        }
    }

    pub(crate) const fn cache_id(&self) -> u64 {
        self.cache_id
    }

    pub(crate) const fn from_font_ref_with_header(font: FontRef<'a>, header: TrueTypeFaceHeader, cache_id: u64) -> Self {
        Self {
            font,
            cache_id,
            units_per_em: header.units_per_em,
            x_min: header.x_min,
            y_min: header.y_min,
            x_max: header.x_max,
            y_max: header.y_max,
            mac_style: header.mac_style,
            index_to_loc_format: header.index_to_loc_format,
            ascent: header.ascent,
            descent: header.descent,
            line_gap: header.line_gap,
            num_glyphs: header.num_glyphs,
            cmap_subtables: header.cmap_subtables,
            has_glyf_outlines: header.has_glyf_outlines,
            y_subscript_x_size: header.y_subscript_x_size,
            y_subscript_y_size: header.y_subscript_y_size,
            y_subscript_y_offset: header.y_subscript_y_offset,
            y_superscript_x_size: header.y_superscript_x_size,
            y_superscript_y_size: header.y_superscript_y_size,
            y_superscript_y_offset: header.y_superscript_y_offset,
        }
    }

    pub(crate) const fn font_ref(&self) -> &FontRef<'a> {
        &self.font
    }

    #[must_use]
    pub const fn units_per_em(&self) -> u16 {
        self.units_per_em
    }

    #[must_use]
    pub const fn ascent(&self) -> i16 {
        self.ascent
    }

    #[must_use]
    pub const fn descent(&self) -> i16 {
        self.descent
    }

    #[must_use]
    pub const fn line_gap(&self) -> i16 {
        self.line_gap
    }

    #[must_use]
    pub const fn num_glyphs(&self) -> u16 {
        self.num_glyphs
    }

    #[must_use]
    pub const fn index_to_loc_format(&self) -> i16 {
        self.index_to_loc_format
    }

    #[must_use]
    pub const fn has_glyf_outlines(&self) -> bool {
        self.has_glyf_outlines
    }

    /// Return `OS/2` subscript and superscript sizing and vertical offset metrics normalized to
    /// `em` fractions (`units_per_em`), falling back to `0.6em` scale and `-0.2em`/`+0.5em`
    /// offsets whenever `OS/2` is absent or a metric value is non-positive.
    #[must_use]
    pub fn script_metrics(&self) -> ScriptMetrics {
        let upem = f64::from(self.units_per_em);
        let norm_pos = |val: i16, fallback: f64| if val > 0 { f64::from(val) / upem } else { fallback };
        ScriptMetrics {
            subscript_x_size_em: norm_pos(self.y_subscript_x_size, 0.6),
            subscript_y_size_em: norm_pos(self.y_subscript_y_size, 0.6),
            subscript_y_offset_em: if self.y_subscript_y_offset > 0 { -f64::from(self.y_subscript_y_offset) / upem } else { -0.2 },
            superscript_x_size_em: norm_pos(self.y_superscript_x_size, 0.6),
            superscript_y_size_em: norm_pos(self.y_superscript_y_size, 0.6),
            superscript_y_offset_em: norm_pos(self.y_superscript_y_offset, 0.5),
        }
    }

    /// Map Unicode scalar value `ch` to a non-zero TrueType glyph index via `cmap`.
    #[must_use]
    pub fn glyph_id(&self, ch: char) -> Option<u16> {
        let cmap = self.font.cmap().ok()?;
        let rec = cmap.encoding_records().get(self.cmap_subtables.primary_idx)?;
        let sub = rec.subtable(cmap.offset_data()).ok()?;
        let gid = u16::try_from(sub.map_codepoint(u32::from(ch))?.to_u32()).ok()?;
        (gid != 0 && gid < self.num_glyphs).then_some(gid)
    }

    /// Read raw advance width in font design units from `hmtx` for `glyph_id`.
    #[must_use]
    pub fn glyph_advance_units(&self, glyph_id: u16) -> Option<u16> {
        if glyph_id >= self.num_glyphs {
            return None;
        }
        let hmtx = self.font.hmtx().ok()?;
        hmtx.advance(GlyphId::from(glyph_id))
    }

    /// Compute normalized `em` advance width for an already-resolved `glyph_id`.
    #[must_use]
    pub fn advance_em_for_gid(&self, glyph_id: u16) -> Option<f64> {
        let adv = self.glyph_advance_units(glyph_id)?;
        Some(f64::from(adv) / f64::from(self.units_per_em))
    }

    /// Compute normalized `em` advance width for Unicode `ch` when mapped in `cmap`.
    #[must_use]
    pub fn advance_em(&self, ch: char) -> Option<f64> {
        let gid = self.glyph_id(ch)?;
        self.advance_em_for_gid(gid)
    }

    /// Build a 128-entry ASCII `(glyph_id, advance_em)` lookup table in a single `cmap` + `hmtx` pass.
    pub(crate) fn build_ascii_lut(&self) -> Box<[Option<(u16, f64)>; 128]> {
        let mut lut = Box::new([None; 128]);
        let Ok(cmap) = self.font.cmap() else {
            return lut;
        };
        let Some(rec) = cmap.encoding_records().get(self.cmap_subtables.primary_idx) else {
            return lut;
        };
        let Ok(sub) = rec.subtable(cmap.offset_data()) else {
            return lut;
        };
        let Ok(hmtx) = self.font.hmtx() else {
            return lut;
        };
        let upem = f64::from(self.units_per_em);
        for (code, slot) in lut.iter_mut().enumerate() {
            let Ok(cp) = u32::try_from(code) else {
                continue;
            };
            if let Some(gid_raw) = sub.map_codepoint(cp)
                && let Ok(gid) = u16::try_from(gid_raw.to_u32())
                && gid != 0
                && gid < self.num_glyphs
                && let Some(adv) = hmtx.advance(GlyphId::from(gid))
            {
                *slot = Some((gid, f64::from(adv) / upem));
            }
        }
        lut
    }

    /// Return the raw `glyf` table slice for `glyph_id` (empty slice for empty glyphs like space).
    #[must_use]
    pub fn glyf_slice(&self, glyph_id: u16) -> Option<&'a [u8]> {
        if glyph_id >= self.num_glyphs {
            return None;
        }
        let loca = self.font.loca(Some(self.index_to_loc_format == 1)).ok()?;
        let glyf = self.font.table_data(Tag::new(b"glyf"))?;
        let idx = usize::from(glyph_id);
        let start = usize::try_from(loca.get_raw(idx)?).ok()?;
        let end = usize::try_from(loca.get_raw(idx + 1)?).ok()?;
        if end < start || end > glyf.len() {
            return None;
        }
        glyf.as_bytes().get(start..end)
    }

    /// Extract PDF-descriptor metadata, Windows-1252 widths, and Unicode `cmap` mappings from this
    /// already-parsed SFNT face without re-scanning the SFNT directory.
    ///
    /// # Errors
    /// Returns [`crate::TextError`] if optional `OS/2`, `post`, `name`, or `cmap` subtable payloads
    /// are malformed.
    pub fn inspect_info(&self) -> Result<TrueTypeFontInfo, crate::TextError> {
        let os2_metrics = self.font.table_data(Tag::new(b"OS/2")).map(parse_os2_table).transpose()?;
        let post_metrics = self.font.table_data(Tag::new(b"post")).map(parse_post_table).transpose()?;
        let (parsed_family, parsed_ps) = self.font.table_data(Tag::new(b"name")).map(parse_name_table).transpose()?.unwrap_or_default();
        let cmap = self.font.cmap().map_err(map_read_error)?;
        let cmap_basic = collect_cmap_mappings(&cmap, self.cmap_subtables, self.num_glyphs)?;

        let units_per_em = self.units_per_em;
        let raw_asc = if self.ascent != 0 { self.ascent } else { os2_metrics.map_or(800, |m| m.typo_ascender) };
        let raw_desc = if self.descent != 0 { self.descent } else { os2_metrics.map_or(-200, |m| m.typo_descender) };

        let ascender_1000 = scale_font_units_1000(i32::from(raw_asc), units_per_em);
        let descender_1000 = scale_font_units_1000(i32::from(raw_desc), units_per_em);
        let cap_height_1000 = os2_metrics
            .and_then(|m| m.cap_height)
            .filter(|&c| c > 0)
            .map_or_else(|| (ascender_1000 * 7 / 8).max(1), |c| scale_font_units_1000(i32::from(c), units_per_em));

        let is_italic_flag = os2_metrics.is_some_and(|m| m.is_italic) || self.mac_style.contains(MacStyle::ITALIC);
        let italic_angle = post_metrics.map_or(if is_italic_flag { -12.0 } else { 0.0 }, |p| p.italic_angle);

        let is_fixed_pitch = post_metrics.is_some_and(|p| p.is_fixed_pitch);
        let is_serif = os2_metrics.is_some_and(|m| (1..=7).contains(&((m.family_class >> 8) & 0xFF)));
        let mut flags = 32u32;
        if is_fixed_pitch {
            flags |= 1;
        }
        if is_serif {
            flags |= 2;
        }
        if italic_angle.abs() > 1e-6 || is_italic_flag {
            flags |= 64;
        }

        let weight_class = os2_metrics.map_or(if self.mac_style.contains(MacStyle::BOLD) { 700 } else { 400 }, |m| m.weight_class);
        let stem_v = (10 + (i32::from(weight_class) / 100) * 18).clamp_or_lo(30, 300);

        let bbox_1000 = [
            scale_font_units_1000(i32::from(self.x_min), units_per_em),
            scale_font_units_1000(i32::from(self.y_min), units_per_em),
            scale_font_units_1000(i32::from(self.x_max), units_per_em),
            scale_font_units_1000(i32::from(self.y_max), units_per_em),
        ];

        let widths_1000 = build_win1252_widths(self, &cmap_basic)?;

        let family_name = if !parsed_family.is_empty() {
            parsed_family
        } else if !parsed_ps.is_empty() {
            parsed_ps.clone()
        } else {
            String::from("CurveBook Sans")
        };
        let postscript_name = if !parsed_ps.is_empty() { sanitize_postscript_name(&parsed_ps) } else { sanitize_postscript_name(&family_name) };

        let fs_type = os2_metrics.map_or(0, |m| m.fs_type);
        Ok(TrueTypeFontInfo {
            postscript_name,
            family_name,
            units_per_em,
            ascender_1000,
            descender_1000,
            cap_height_1000,
            italic_angle,
            flags,
            stem_v,
            bbox_1000,
            widths_1000,
            cmap_basic,
            fs_type,
        })
    }
}

pub(crate) const fn bundled_style_slot(weight: SpanWeight, slope: SpanSlope) -> usize {
    let w = match weight {
        SpanWeight::Regular => 0,
        SpanWeight::Bold => 1,
    };
    let s = match slope {
        SpanSlope::Upright => 0,
        SpanSlope::Italic => 1,
    };
    w * 2 + s
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct SfntFaceMeta {
    pub(crate) family_name: String,
    pub(crate) is_bold: bool,
    pub(crate) is_italic: bool,
    pub(crate) is_fixed_pitch: bool,
    pub(crate) is_serif: bool,
    pub(crate) is_variable: bool,
}

fn validate_sfnt_directory(font: &FontRef<'_>) -> Result<(), crate::TextError> {
    let bytes_len = font.data().len();
    let dir = font.table_directory();
    let num_tables = dir.num_tables();
    if num_tables == 0 || num_tables > 128 {
        return Err(invalid_sfnt("invalid SFNT numTables"));
    }
    let records = dir.table_records();
    if records.len() != usize::from(num_tables) {
        return Err(invalid_sfnt("SFNT table directory truncated"));
    }
    for rec in records {
        let offset = usize::try_from(rec.offset()).map_err(|_| invalid_sfnt("invalid table offset"))?;
        if offset == 0 {
            return Err(invalid_sfnt("null SFNT table offset"));
        }
        let length = usize::try_from(rec.length()).map_err(|_| invalid_sfnt("invalid table length"))?;
        let end = offset.checked_add(length).ok_or_else(|| invalid_sfnt("table range overflow"))?;
        if end > bytes_len {
            return Err(invalid_sfnt("SFNT table extends past EOF"));
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Copy)]
struct CmapSubtables {
    primary_idx: usize,
    best_fmt4: Option<usize>,
    best_fmt12: Option<usize>,
    best_fmt0: Option<usize>,
}

impl CmapSubtables {
    fn parse(cmap: &Cmap<'_>) -> Result<Self, crate::TextError> {
        let num_tables = cmap.num_tables();
        if num_tables == 0 {
            return Err(crate::TextError::UnsupportedCmap { message: String::from("cmap has zero encoding records") });
        }
        let records = cmap.encoding_records();
        if records.len() != usize::from(num_tables) {
            return Err(invalid_sfnt("cmap encoding records truncated"));
        }

        let mut primary: Option<(i32, usize)> = None;
        let mut best_fmt4: Option<(i32, usize)> = None;
        let mut best_fmt12: Option<(i32, usize)> = None;
        let mut best_fmt0: Option<(i32, usize)> = None;
        let data = cmap.offset_data();

        for (idx, rec) in records.iter().enumerate() {
            let sub = match rec.subtable(data) {
                Ok(sub) => sub,
                Err(ReadError::InvalidFormat(_)) => continue,
                Err(err) => return Err(map_read_error(err)),
            };
            let fmt = match &sub {
                CmapSubtable::Format0(_) => 0u16,
                CmapSubtable::Format4(sub4) => {
                    validate_cmap4(sub4)?;
                    4u16
                }
                CmapSubtable::Format12(sub12) => {
                    validate_cmap12(sub12)?;
                    12u16
                }
                _ => continue,
            };
            let rank = cmap_subtable_rank(rec.platform_id(), rec.encoding_id(), fmt);
            if primary.is_none_or(|(b_rank, _)| rank > b_rank) {
                primary = Some((rank, idx));
            }
            match fmt {
                4 if best_fmt4.is_none_or(|(r, _)| rank > r) => best_fmt4 = Some((rank, idx)),
                12 if best_fmt12.is_none_or(|(r, _)| rank > r) => best_fmt12 = Some((rank, idx)),
                0 if best_fmt0.is_none_or(|(r, _)| rank > r) => best_fmt0 = Some((rank, idx)),
                _ => {}
            }
        }

        let Some((_, primary_idx)) = primary else {
            return Err(crate::TextError::UnsupportedCmap { message: String::from("no format 0, 4, or 12 cmap subtable found") });
        };
        Ok(Self {
            primary_idx,
            best_fmt4: best_fmt4.map(|(_, idx)| idx),
            best_fmt12: best_fmt12.map(|(_, idx)| idx),
            best_fmt0: best_fmt0.map(|(_, idx)| idx),
        })
    }
}

const fn cmap_subtable_rank(platform: PlatformId, encoding: u16, fmt: u16) -> i32 {
    match (platform, encoding, fmt) {
        (PlatformId::Windows, 10, 12) => 100,
        (PlatformId::Unicode, 4, 12) => 95,
        (PlatformId::Windows, 1, 4) => 90,
        (PlatformId::Unicode, 3, 4) => 85,
        (PlatformId::Unicode, _, 4) => 80,
        (PlatformId::Unicode, _, 12) => 75,
        (PlatformId::Macintosh, 0, 0) => 20,
        _ => 10,
    }
}

fn validate_cmap4(sub4: &Cmap4<'_>) -> Result<(), crate::TextError> {
    let seg_count_x2 = sub4.seg_count_x2();
    if seg_count_x2 < 2 || !seg_count_x2.is_multiple_of(2) {
        return Err(invalid_sfnt("invalid cmap4 segCountX2"));
    }
    let seg_count = usize::from(seg_count_x2 / 2);
    if sub4.end_code().len() != seg_count
        || sub4.start_code().len() != seg_count
        || sub4.id_delta().len() != seg_count
        || sub4.id_range_offsets().len() != seg_count
    {
        return Err(invalid_sfnt("cmap format 4 segments truncated"));
    }
    Ok(())
}

fn validate_cmap12(sub12: &Cmap12<'_>) -> Result<(), crate::TextError> {
    if usize::try_from(sub12.num_groups()).ok() != Some(sub12.groups().len()) {
        return Err(invalid_sfnt("cmap format 12 groups truncated"));
    }
    Ok(())
}

pub(crate) fn inspect_sfnt_face_meta(font: &FontRef<'_>, fallback_name: &str) -> SfntFaceMeta {
    let os2 = font.table_data(Tag::new(b"OS/2")).and_then(|d| parse_os2_table(d).ok());
    let post = font.table_data(Tag::new(b"post")).and_then(|d| parse_post_table(d).ok());
    let parsed_names = font.table_data(Tag::new(b"name")).and_then(|d| parse_name_table(d).ok());
    let is_variable = font.table_data(Tag::new(b"fvar")).is_some();

    let mac_style = font.head().map_or_else(|_| MacStyle::empty(), |h| h.mac_style());
    let family_name = parsed_names.map(|(fam, ps)| if !fam.is_empty() { fam } else { ps }).unwrap_or_default();
    let combined_label = format!("{} {}", family_name.to_ascii_lowercase(), fallback_name.to_ascii_lowercase());

    let is_bold = os2.is_some_and(|m| m.weight_class >= 600 || m.is_bold) || mac_style.contains(MacStyle::BOLD) || combined_label.contains("bold");
    let is_italic = os2.is_some_and(|m| m.is_italic)
        || mac_style.contains(MacStyle::ITALIC)
        || post.is_some_and(|p| p.italic_angle.abs() > 1e-6)
        || combined_label.contains("italic")
        || combined_label.contains("oblique");
    let name_family = crate::shaping::FontFamilyKind::from_family_name(&combined_label);
    let is_fixed_pitch = post.is_some_and(|p| p.is_fixed_pitch) || name_family == crate::shaping::FontFamilyKind::UiMono;
    let is_serif = !is_fixed_pitch
        && (os2.is_some_and(|m| (1..=7).contains(&((m.family_class >> 8) & 0xFF))) || name_family == crate::shaping::FontFamilyKind::ScientificSerif);

    SfntFaceMeta { family_name, is_bold, is_italic, is_fixed_pitch, is_serif, is_variable }
}

// ---------------------------------------------------------------------------
// SFNT Inspection, Pure-Rust Fallback TTF Builder & CJK Font Candidates
// ---------------------------------------------------------------------------

const MAX_CMAP_COLLECT: usize = 65_536;

/// Parsed metadata, descriptor metrics, Windows-1252 advance widths, and Unicode `cmap`
/// mappings extracted from a TrueType/OpenType SFNT binary.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrueTypeFontInfo {
    pub postscript_name: String,
    pub family_name: String,
    pub units_per_em: u16,
    pub ascender_1000: i32,
    pub descender_1000: i32,
    pub cap_height_1000: i32,
    pub italic_angle: f64,
    pub flags: u32,
    pub stem_v: i32,
    pub bbox_1000: [i32; 4],
    pub widths_1000: Vec<u16>,
    pub cmap_basic: Vec<(u32, u16)>,
    /// OpenType `OS/2.fsType` embedding licensing bitfield (`0` = installable).
    #[serde(default)]
    pub fs_type: u16,
}

impl TrueTypeFontInfo {
    /// Returns `true` iff the font's OpenType `OS/2.fsType` licensing flags permit embedding
    /// outline font data into exported documents (PDF/SVG).
    ///
    /// Per the OpenType specification, bits 0–3 specify usage permissions (least-restrictive bit
    /// wins when multiple are set): bit 1 (`0x0002`) alone means Restricted License embedding
    /// (forbidden), while `0x0000` (installable), bit 2 (`0x0004`, Preview & Print), and bit 3
    /// (`0x0008`, Editable) permit embedding. Bit 9 (`0x0200`, Bitmap embedding only) forbids
    /// outline embedding.
    #[must_use]
    pub const fn allows_document_embedding(&self) -> bool {
        crate::embed::FontEmbeddingPermission::from_fs_type(self.fs_type).allows_embedding()
    }

    /// Returns `true` iff `OS/2.fsType` permits both embedding and subsetting (bit 8 `0x0100` clear).
    #[must_use]
    pub const fn allows_subsetting(&self) -> bool {
        crate::embed::FontEmbeddingPermission::from_fs_type(self.fs_type).allows_subsetting()
    }
    /// Look up the TrueType glyph ID for Unicode scalar `ch` (`0` for `.notdef` when unmapped).
    #[must_use]
    pub fn glyph_id(&self, ch: char) -> u16 {
        let target = u32::from(ch);
        if let Ok(idx) = self.cmap_basic.binary_search_by_key(&target, |&(cp, _)| cp) {
            return self.cmap_basic.get(idx).map_or(0, |&(_, gid)| gid);
        }
        if self.cmap_basic.len() <= 64 {
            return self.cmap_basic.iter().find(|&&(cp, _)| cp == target).map_or(0, |&(_, gid)| gid);
        }
        0
    }

    /// Compute the advance width in PostScript points (`pt`) for `ch` at `font_size_pt`.
    #[must_use]
    pub fn width_pt(&self, ch: char, font_size_pt: f64) -> f64 {
        if !font_size_pt.is_finite() || font_size_pt <= 0.0 || matches!(ch, '\n' | '\r') {
            return 0.0;
        }
        if ch == '\t' {
            return 4.0 * self.width_pt(' ', font_size_pt);
        }
        if self.glyph_id(ch) != 0
            && let Some(code) = char_to_win1252_byte(ch)
            && code >= 32
            && let Some(&w1000) = self.widths_1000.get(usize::from(code - 32))
        {
            return f64::from(w1000) * font_size_pt / 1000.0;
        }
        core14_advance_em(ch, SpanWeight::Regular, SpanSlope::Upright) * font_size_pt
    }
}

/// Inspect an SFNT/TrueType byte slice (`head`, `hhea`, `maxp`, `hmtx`, `OS/2`, `post`, `name`,
/// and `cmap` format 4 / 12) with strict bounds checking and zero panics.
///
/// # Errors
/// Returns [`crate::TextError`] if the SFNT header or any table is malformed, truncated, or lacks
/// required tables (`head`, `hhea`, `maxp`, `hmtx`, `cmap`).
pub fn parse_truetype_font_info(sfnt_bytes: &[u8]) -> Result<TrueTypeFontInfo, crate::TextError> {
    TrueTypeFont::parse_checked(sfnt_bytes)?.inspect_info()
}

/// Variable-font axis bounds and default value extracted from an SFNT `fvar` table.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SfntVariationAxis {
    pub tag: [u8; 4],
    pub min_value: f32,
    pub default_value: f32,
    pub max_value: f32,
}

/// Vertical font metrics normalized by `units_per_em` for UI cap-height centring (`V5.8`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SfntVerticalMetricsEm {
    pub ascent_em: f32,
    pub descent_em: f32,
    pub leading_em: f32,
    pub cap_height_em: Option<f32>,
}

/// Inspect variable-font axes (`fvar`) on an SFNT or `.ttc` sub-face; returns empty on static or invalid faces.
#[must_use]
pub fn sfnt_variation_axes(sfnt_bytes: &[u8], face_index: u32) -> Vec<SfntVariationAxis> {
    use skrifa::MetadataProvider as _;

    let Ok(font) = skrifa::FontRef::from_index(sfnt_bytes, face_index) else {
        return Vec::new();
    };
    font.axes()
        .iter()
        .map(|axis| SfntVariationAxis {
            tag: axis.tag().into_bytes(),
            min_value: axis.min_value(),
            default_value: axis.default_value(),
            max_value: axis.max_value(),
        })
        .collect()
}

#[derive(Default)]
struct BoundsOutlinePen {
    max_y: Option<f32>,
}

impl BoundsOutlinePen {
    fn record_y(&mut self, y: f32) {
        if y.is_finite() {
            self.max_y = Some(self.max_y.map_or(y, |prev| prev.max(y)));
        }
    }
}

impl skrifa::outline::OutlinePen for BoundsOutlinePen {
    fn move_to(&mut self, _x: f32, y: f32) {
        self.record_y(y);
    }

    fn line_to(&mut self, _x: f32, y: f32) {
        self.record_y(y);
    }

    fn quad_to(&mut self, _cx0: f32, cy0: f32, _x: f32, y: f32) {
        self.record_y(cy0);
        self.record_y(y);
    }

    fn curve_to(&mut self, _cx0: f32, cy0: f32, _cx1: f32, cy1: f32, _x: f32, y: f32) {
        self.record_y(cy0);
        self.record_y(cy1);
        self.record_y(y);
    }

    fn close(&mut self) {}
}

/// Extract vertical alignment metrics in `em` units for `face_index` at `coords` (`V5.8`).
///
/// Falls back to measuring the uppercase `'H'` glyph outline height when `OS/2` omits `sCapHeight`.
#[must_use]
pub fn sfnt_vertical_metrics_em(sfnt_bytes: &[u8], face_index: u32, coords: &[([u8; 4], f32)]) -> Option<SfntVerticalMetricsEm> {
    use skrifa::MetadataProvider as _;

    let font = skrifa::FontRef::from_index(sfnt_bytes, face_index).ok()?;
    let location = font.axes().location(coords.iter().map(|(tag, val)| (skrifa::Tag::new(tag), *val)));
    let m = font.metrics(skrifa::instance::Size::unscaled(), &location);
    let upem = f32::from(m.units_per_em);
    if !upem.is_finite() || upem <= 0.0 {
        return None;
    }
    let mut cap_height_em = m.cap_height.filter(|v| v.is_finite() && *v > 0.0).map(|v| v / upem);
    if cap_height_em.is_none()
        && let Some(gid) = font.charmap().map('H')
        && let Some(glyph) = font.outline_glyphs().get(gid)
    {
        let mut pen = BoundsOutlinePen::default();
        if glyph.draw(skrifa::outline::DrawSettings::unhinted(skrifa::instance::Size::unscaled(), &location), &mut pen).is_ok() {
            cap_height_em = pen.max_y.filter(|v| v.is_finite() && *v > 0.0).map(|v| v / upem);
        }
    }
    Some(SfntVerticalMetricsEm { ascent_em: m.ascent / upem, descent_em: m.descent / upem, leading_em: m.leading / upem, cap_height_em })
}

fn invalid_sfnt(message: impl Into<String>) -> crate::TextError {
    crate::TextError::InvalidSfnt { message: message.into() }
}

fn map_read_error(err: ReadError) -> crate::TextError {
    match err {
        ReadError::TableIsMissing(tag) => crate::TextError::MissingSfntTable { tag: tag.into_bytes() },
        other => invalid_sfnt(other.to_string()),
    }
}

#[derive(Clone, Copy)]
struct Os2Metrics {
    weight_class: u16,
    family_class: i16,
    fs_type: u16,
    is_bold: bool,
    is_italic: bool,
    typo_ascender: i16,
    typo_descender: i16,
    cap_height: Option<i16>,
}

fn parse_os2_table(data: FontData<'_>) -> Result<Os2Metrics, crate::TextError> {
    let os2 = Os2::read(data).map_err(map_read_error)?;
    if os2.version() >= 2 && data.len() < 96 {
        return Err(invalid_sfnt("OS/2 v2+ table shorter than 96 bytes"));
    }
    let fs = os2.fs_selection();
    Ok(Os2Metrics {
        weight_class: os2.us_weight_class(),
        family_class: os2.s_family_class(),
        fs_type: os2.fs_type(),
        is_bold: fs.contains(SelectionFlags::BOLD),
        is_italic: fs.contains(SelectionFlags::ITALIC),
        typo_ascender: os2.s_typo_ascender(),
        typo_descender: os2.s_typo_descender(),
        cap_height: if os2.version() >= 2 { os2.s_cap_height() } else { None },
    })
}

#[derive(Clone, Copy)]
struct PostMetrics {
    italic_angle: f64,
    is_fixed_pitch: bool,
}

fn parse_post_table(data: FontData<'_>) -> Result<PostMetrics, crate::TextError> {
    let post = Post::read(data).map_err(map_read_error)?;
    Ok(PostMetrics { italic_angle: f64::from(post.italic_angle().to_bits()) / 65536.0, is_fixed_pitch: post.is_fixed_pitch() != 0 })
}

fn parse_name_table(data: FontData<'_>) -> Result<(String, String), crate::TextError> {
    let name = Name::read(data).map_err(map_read_error)?;
    if name.version() > 1 {
        return Err(invalid_sfnt("unsupported name table format"));
    }
    if usize::from(name.storage_offset()) > data.len() {
        return Err(invalid_sfnt("name stringOffset past end of table"));
    }
    let records = name.name_record();
    if records.len() != usize::from(name.count()) {
        return Err(invalid_sfnt("name records truncated"));
    }
    let string_data = name.string_data();
    let mut best_family: Option<(i32, String)> = None;
    let mut best_ps: Option<(i32, String)> = None;

    for rec in records {
        let decoded = rec.string(string_data).map_err(map_read_error)?;
        let name_id = rec.name_id().to_u16();
        if !matches!(name_id, 1 | 6 | 16) {
            continue;
        }
        let cleaned: String = decoded.chars().filter(|&c| c != '\0' && (c >= ' ' || c.is_whitespace())).collect();
        let trimmed = cleaned.trim().to_owned();
        if trimmed.is_empty() {
            continue;
        }

        let base_rank = match (rec.platform_id(), rec.language_id()) {
            (3, 0x0409) => 100,
            (3, _) => 80,
            (0, _) => 70,
            (1, 0) => 50,
            (1, _) => 30,
            _ => 10,
        };
        if name_id == 6 {
            if best_ps.as_ref().is_none_or(|(r, _)| base_rank > *r) {
                best_ps = Some((base_rank, trimmed));
            }
        } else {
            let fam_rank = base_rank + if name_id == 16 { 10 } else { 0 };
            if best_family.as_ref().is_none_or(|(r, _)| fam_rank > *r) {
                best_family = Some((fam_rank, trimmed));
            }
        }
    }

    Ok((best_family.map_or_else(String::new, |(_, s)| s), best_ps.map_or_else(String::new, |(_, s)| s)))
}

fn insert_cmap_entry(out: &mut std::collections::BTreeMap<u32, u16>, cp: u32, gid_u16: u16) -> bool {
    if out.contains_key(&cp) {
        return true;
    }
    if out.len() >= MAX_CMAP_COLLECT {
        return false;
    }
    out.insert(cp, gid_u16);
    true
}

fn collect_cmap_subtable_at(
    records: &[read_fonts::tables::cmap::EncodingRecord],
    data: read_fonts::FontData<'_>,
    idx: usize,
    num_glyphs: u16,
    merged: &mut std::collections::BTreeMap<u32, u16>,
) -> Result<(), crate::TextError> {
    let Some(rec) = records.get(idx) else {
        return Ok(());
    };
    match rec.subtable(data).map_err(map_read_error)? {
        CmapSubtable::Format12(sub12) => collect_cmap_format12(&sub12, num_glyphs, merged),
        CmapSubtable::Format4(sub4) => collect_cmap_format4(&sub4, num_glyphs, merged),
        CmapSubtable::Format0(sub0) => {
            collect_cmap_format0(&sub0, num_glyphs, merged);
            Ok(())
        }
        _ => Ok(()),
    }
}

fn collect_cmap_mappings(cmap: &Cmap<'_>, subtables: CmapSubtables, num_glyphs: u16) -> Result<Vec<(u32, u16)>, crate::TextError> {
    let mut merged = std::collections::BTreeMap::new();
    let records = cmap.encoding_records();
    let data = cmap.offset_data();
    let mut visited = [None::<usize>; 4];
    let mut visited_len = 0usize;

    let mut try_collect = |idx: usize, merged: &mut std::collections::BTreeMap<u32, u16>| -> Result<(), crate::TextError> {
        if visited.get(..visited_len).is_some_and(|seen| seen.contains(&Some(idx))) {
            return Ok(());
        }
        if let Some(slot) = visited.get_mut(visited_len) {
            *slot = Some(idx);
            visited_len += 1;
        }
        collect_cmap_subtable_at(records, data, idx, num_glyphs, merged)
    };

    // Always collect `primary_idx` first (Format 12 when preferred) so `TrueTypeFontInfo::glyph_id`
    // matches `TrueTypeFont::glyph_id` deterministically and supplementary codepoints are never
    // truncated behind a large Format 4 subtable.
    try_collect(subtables.primary_idx, &mut merged)?;
    if let Some(idx) = subtables.best_fmt12 {
        try_collect(idx, &mut merged)?;
    }
    if let Some(idx) = subtables.best_fmt4 {
        try_collect(idx, &mut merged)?;
    }
    if merged.is_empty()
        && let Some(idx) = subtables.best_fmt0
    {
        try_collect(idx, &mut merged)?;
    }

    Ok(merged.into_iter().collect())
}

fn collect_cmap_format4(sub4: &Cmap4<'_>, num_glyphs: u16, out: &mut std::collections::BTreeMap<u32, u16>) -> Result<(), crate::TextError> {
    for (start_be, end_be) in sub4.start_code().iter().zip(sub4.end_code().iter()) {
        if start_be.get() > end_be.get() {
            return Err(invalid_sfnt("cmap4 segment has startCode > endCode"));
        }
    }
    if out.len() >= MAX_CMAP_COLLECT {
        return Ok(());
    }
    for (cp, gid) in sub4.iter() {
        if cp == 0xFFFF {
            continue;
        }
        if let Ok(gid_u16) = u16::try_from(gid.to_u32())
            && gid_u16 != 0
            && gid_u16 < num_glyphs
            && !insert_cmap_entry(out, cp, gid_u16)
        {
            return Ok(());
        }
    }
    Ok(())
}

fn collect_cmap_format12(sub12: &Cmap12<'_>, num_glyphs: u16, out: &mut std::collections::BTreeMap<u32, u16>) -> Result<(), crate::TextError> {
    for group in sub12.groups() {
        if group.start_char_code() > group.end_char_code() {
            return Err(invalid_sfnt("cmap12 group has startCharCode > endCharCode"));
        }
    }
    if out.len() >= MAX_CMAP_COLLECT {
        return Ok(());
    }
    let limits = CmapIterLimits { max_char: u32::from(char::MAX), glyph_count: u32::from(num_glyphs) };
    for (cp, gid) in sub12.iter_with_limits(limits) {
        if let Ok(gid_u16) = u16::try_from(gid.to_u32())
            && gid_u16 != 0
            && gid_u16 < num_glyphs
            && !insert_cmap_entry(out, cp, gid_u16)
        {
            return Ok(());
        }
    }
    Ok(())
}

fn collect_cmap_format0(sub0: &Cmap0<'_>, num_glyphs: u16, out: &mut std::collections::BTreeMap<u32, u16>) {
    if out.len() >= MAX_CMAP_COLLECT {
        return;
    }
    for (code, &gid_byte) in sub0.glyph_id_array().iter().enumerate() {
        let gid = u16::from(gid_byte);
        if gid != 0 && gid < num_glyphs && !insert_cmap_entry(out, code as u32, gid) {
            return;
        }
    }
}

fn build_win1252_widths(font: &TrueTypeFont<'_>, cmap: &[(u32, u16)]) -> Result<Vec<u16>, crate::TextError> {
    let units_per_em = font.units_per_em();
    let notdef_adv = font.glyph_advance_units(0).ok_or_else(|| invalid_sfnt("hmtx advance offset out of bounds"))?;
    let notdef_1000 = u16::try_from(scale_font_units_1000(i32::from(notdef_adv), units_per_em).clamp_or_lo(0, i32::from(u16::MAX))).unwrap_or(500);
    let mut widths = Vec::with_capacity(224);

    for code in 32u8..=255u8 {
        let gid = win1252_byte_to_char(code)
            .and_then(|ch| cmap.binary_search_by_key(&u32::from(ch), |&(cp, _)| cp).ok().and_then(|idx| cmap.get(idx).map(|&(_, g)| g)))
            .unwrap_or(0);
        if gid == 0 {
            widths.push(notdef_1000);
            continue;
        }
        let adv = font.glyph_advance_units(gid).ok_or_else(|| invalid_sfnt("hmtx advance offset out of bounds"))?;
        let scaled = scale_font_units_1000(i32::from(adv), units_per_em).clamp_or_lo(0, i32::from(u16::MAX));
        widths.push(u16::try_from(scaled).unwrap_or(notdef_1000));
    }
    Ok(widths)
}

fn scale_font_units_1000(value: i32, units_per_em: u16) -> i32 {
    let upem = i64::from(units_per_em.max(1));
    let num = i64::from(value) * 1000;
    let rounded = if num >= 0 { (num + upem / 2) / upem } else { (num - upem / 2) / upem };
    i32::try_from(rounded).unwrap_or(if rounded >= 0 { i32::MAX } else { i32::MIN })
}

fn sanitize_postscript_name(raw: &str) -> String {
    let cleaned: String =
        raw.chars().filter(|&c| c.is_ascii_graphic() && !matches!(c, '(' | ')' | '<' | '>' | '[' | ']' | '{' | '}' | '/' | '%' | '#')).collect();
    if cleaned.is_empty() { String::from("CurveBookSans-Regular") } else { cleaned }
}

const WIN1252_80_9F: [Option<char>; 32] = [
    Some('\u{20AC}'),
    None,
    Some('\u{201A}'),
    Some('\u{0192}'),
    Some('\u{201E}'),
    Some('\u{2026}'),
    Some('\u{2020}'),
    Some('\u{2021}'),
    Some('\u{02C6}'),
    Some('\u{2030}'),
    Some('\u{0160}'),
    Some('\u{2039}'),
    Some('\u{0152}'),
    None,
    Some('\u{017D}'),
    None,
    None,
    Some('\u{2018}'),
    Some('\u{2019}'),
    Some('\u{201C}'),
    Some('\u{201D}'),
    Some('\u{2022}'),
    Some('\u{2013}'),
    Some('\u{2014}'),
    Some('\u{02DC}'),
    Some('\u{2122}'),
    Some('\u{0161}'),
    Some('\u{203A}'),
    Some('\u{0153}'),
    None,
    Some('\u{017E}'),
    Some('\u{0178}'),
];

fn win1252_byte_to_char(code: u8) -> Option<char> {
    match code {
        0x20..=0x7E | 0xA0..=0xFF => Some(code as char),
        0x80..=0x9F => WIN1252_80_9F.get(usize::from(code - 0x80)).copied().flatten(),
        _ => None,
    }
}

fn char_to_win1252_byte(ch: char) -> Option<u8> {
    let cp = ch as u32;
    if (0x20..=0x7E).contains(&cp) || (0xA0..=0xFF).contains(&cp) {
        return u8::try_from(cp).ok();
    }
    for (idx, entry) in WIN1252_80_9F.iter().enumerate() {
        if *entry == Some(ch) {
            return u8::try_from(0x80 + idx).ok();
        }
    }
    None
}

#[cfg(test)]
#[path = "sfnt_parse_tests.rs"]
mod tests;
