use crate::markup::SpanWeight;

use super::core14::{core14_ascii_width_1000, core14_symbol_width_1000};
#[cfg(test)]
use super::sfnt_parse::TrueTypeFont;

/// printable ASCII (`32..=126`), Latin-1 (`160..=255`), and scientific Greek
/// (`α`, `β`, `γ`, `Δ`, `μ`, `σ`).
///
/// Produces a valid binary font with `OS/2`, `cmap` (format 4), `glyf`, `head`, `hhea`,
/// `hmtx`, `loca`, `maxp`, `name`, and `post` tables without bundling external `.ttf` files.
#[must_use]
pub fn build_minimal_truetype_font() -> Vec<u8> {
    let glyphs = build_minimal_glyph_specs();
    let cmap = build_minimal_cmap_table();
    let name = build_sfnt_name_table("CurveBook Sans", "Regular", "CurveBook-Sans-Regular", "CurveBook Sans Regular", "CurveBookSans-Regular");
    build_sfnt_from_specs(&glyphs, cmap, name, 0x0000_0083, 32, 0x03C3)
}

/// Build an in-memory cleanroom TrueType fallback font containing CurveBook's mandatory UI and
/// scientific symbols (`→ ▾ ● ✓ ± ≤ ≥ μ χ²` plus directional/math/statistical glyphs) (`R15.1`).
///
/// Used as a deterministic fallback SFNT layer after `CURVEBOOK_FONTS_DIR` and host OS system
/// fonts so headless environments and primary faces lacking specific symbol glyphs never render
/// missing-glyph placeholders.
#[must_use]
pub fn build_symbol_fallback_truetype_font() -> Vec<u8> {
    let (glyphs, cmap) = build_symbol_fallback_glyphs_and_cmap();
    let name =
        build_sfnt_name_table("CurveBook Symbols", "Regular", "CurveBook-Symbols-Regular", "CurveBook Symbols Regular", "CurveBookSymbols-Regular");
    // Unicode ranges: Latin-1 (bit 1), Greek (bit 7), General Punctuation (bit 31/upper),
    // Arrows + Math Operators + Geometric Shapes + Dingbats.
    build_sfnt_from_specs(&glyphs, cmap, name, 0x0000_0082, 0x00B0, 0x2717)
}

fn build_sfnt_from_specs(
    glyphs: &[MinimalGlyphSpec],
    cmap: Vec<u8>,
    name: Vec<u8>,
    unicode_range_1: u32,
    first_char: u16,
    last_char: u16,
) -> Vec<u8> {
    let num_glyphs = glyphs.len() as u16;
    let (glyf, loca, font_bbox, h_extents) = build_glyf_and_loca(glyphs);
    let hmtx = build_hmtx_table(glyphs);
    let head = build_head_table(font_bbox);
    let hhea = build_hhea_table(num_glyphs, h_extents);
    let maxp = build_maxp_table(num_glyphs);
    let os2 = build_os2_table(unicode_range_1, first_char, last_char);
    let post = build_minimal_post_table();

    assemble_sfnt_tables(&[
        (*b"OS/2", os2),
        (*b"cmap", cmap),
        (*b"glyf", glyf),
        (*b"head", head),
        (*b"hhea", hhea),
        (*b"hmtx", hmtx),
        (*b"loca", loca),
        (*b"maxp", maxp),
        (*b"name", name),
        (*b"post", post),
    ])
}

// --- Pure-Rust Minimal SFNT / TrueType Builder Helpers ---

struct MinimalGlyphSpec {
    advance: u16,
    lsb: i16,
    bbox: Option<[i16; 4]>,
}

struct HheaExtents {
    advance_max: u16,
    min_lsb: i16,
    min_rsb: i16,
    x_max_extent: i16,
}

fn build_minimal_glyph_specs() -> Vec<MinimalGlyphSpec> {
    let mut glyphs = Vec::with_capacity(198);
    // GID 0: .notdef
    glyphs.push(MinimalGlyphSpec { advance: 556, lsb: 60, bbox: Some([60, 0, 496, 720]) });
    // GIDs 1..=95: ASCII 32..=126
    for code in 32u8..=126u8 {
        glyphs.push(glyph_spec_for_char(char::from(code)));
    }
    // GIDs 96..=191: Latin-1 160..=255
    for code in 160u8..=255u8 {
        glyphs.push(glyph_spec_for_char(char::from(code)));
    }
    // GIDs 192..=197: Greek Δ, α, β, γ, μ, σ
    for ch in ['\u{0394}', '\u{03B1}', '\u{03B2}', '\u{03B3}', '\u{03BC}', '\u{03C3}'] {
        glyphs.push(glyph_spec_for_char(ch));
    }
    glyphs
}

fn glyph_spec_for_char(ch: char) -> MinimalGlyphSpec {
    let advance = minimal_char_width_1000(ch);
    if matches!(ch, ' ' | '\u{00A0}' | '\u{00AD}') {
        return MinimalGlyphSpec { advance, lsb: 0, bbox: None };
    }
    let adv_i16 = i16::try_from(advance).unwrap_or(556);
    let pad = (adv_i16 / 10).max(20);
    let x_min = pad;
    let x_max = (adv_i16 - pad).max(x_min + 40);
    let (y_min, y_max) = if ch.is_ascii_uppercase() || ch.is_ascii_digit() || matches!(ch, 'Δ' | 'b' | 'd' | 'f' | 'h' | 'k' | 'l' | 't') {
        (0, 720)
    } else if matches!(ch, 'g' | 'j' | 'p' | 'q' | 'y' | 'β' | 'γ' | 'μ') {
        (-200, 520)
    } else {
        (0, 520)
    };
    MinimalGlyphSpec { advance, lsb: x_min, bbox: Some([x_min, y_min, x_max, y_max]) }
}

fn minimal_char_width_1000(ch: char) -> u16 {
    if let Some(w) = core14_ascii_width_1000(ch, SpanWeight::Regular) {
        return w;
    }
    if let Some(w) = core14_symbol_width_1000(ch) {
        return w;
    }
    match ch {
        '\u{00A0}' => 278,
        '\u{00AD}' => 333,
        '\u{00C6}' | '\u{00D0}'..='\u{00D6}' | '\u{00D8}'..='\u{00DE}' => 722,
        '\u{00C0}'..='\u{00C5}' | '\u{00C7}'..='\u{00CF}' => 667,
        '\u{00EC}'..='\u{00EF}' => 278,
        '\u{00E6}' | '\u{00FD}'..='\u{00FF}' => 611,
        '\u{03C7}' => 540,
        '\u{2013}' => 556,
        '\u{2014}' => 1000,
        '\u{2026}' => 800,
        '\u{2190}'..='\u{2193}' => 720,
        '\u{2212}' | '\u{00D7}' | '\u{00F7}' => 580,
        '\u{221E}' | '\u{2248}' | '\u{2260}' => 600,
        '\u{25B2}' | '\u{25B6}' | '\u{25B8}' | '\u{25BC}' | '\u{25BE}' | '\u{25C0}' => 560,
        '\u{25CF}' => 600,
        '\u{2713}' | '\u{2717}' => 700,
        _ => 556,
    }
}

/// Strictly sorted, non-overlapping BMP codepoint ranges covered by
/// [`build_symbol_fallback_truetype_font`].
const SYMBOL_FALLBACK_RANGES: &[(u16, u16)] = &[
    (0x00B0, 0x00B3), // ° ± ² ³
    (0x00B7, 0x00B7), // ·
    (0x00D7, 0x00D7), // ×
    (0x00F7, 0x00F7), // ÷
    (0x0394, 0x0394), // Δ
    (0x03B1, 0x03B3), // α β γ
    (0x03BC, 0x03BC), // μ
    (0x03C3, 0x03C3), // σ
    (0x03C7, 0x03C7), // χ
    (0x2013, 0x2014), // – —
    (0x2026, 0x2026), // …
    (0x2190, 0x2193), // ← ↑ → ↓
    (0x2212, 0x2212), // −
    (0x2219, 0x2219), // ∙
    (0x221E, 0x221E), // ∞
    (0x2248, 0x2248), // ≈
    (0x2260, 0x2260), // ≠
    (0x2264, 0x2265), // ≤ ≥
    (0x25B2, 0x25B2), // ▲
    (0x25B6, 0x25B6), // ▶
    (0x25B8, 0x25B8), // ▸
    (0x25BC, 0x25BC), // ▼
    (0x25BE, 0x25BE), // ▾
    (0x25C0, 0x25C0), // ◀
    (0x25CF, 0x25CF), // ●
    (0x2713, 0x2713), // ✓
    (0x2717, 0x2717), // ✗
];

fn build_symbol_fallback_glyphs_and_cmap() -> (Vec<MinimalGlyphSpec>, Vec<u8>) {
    let total_chars: usize = SYMBOL_FALLBACK_RANGES.iter().map(|&(s, e)| usize::from(e - s) + 1).sum();
    let mut glyphs = Vec::with_capacity(total_chars + 1);
    glyphs.push(MinimalGlyphSpec { advance: 556, lsb: 60, bbox: Some([60, 0, 496, 720]) });

    let mut segments = Vec::with_capacity(SYMBOL_FALLBACK_RANGES.len() + 1);
    let mut next_gid: i32 = 1;
    for &(start, end) in SYMBOL_FALLBACK_RANGES {
        let delta = i16::try_from(next_gid - i32::from(start)).unwrap_or(0);
        segments.push((start, end, delta));
        for code in start..=end {
            let ch = char::from_u32(u32::from(code)).unwrap_or('?');
            glyphs.push(glyph_spec_for_char(ch));
            next_gid += 1;
        }
    }
    segments.push((0xFFFF, 0xFFFF, 1));
    (glyphs, build_bmp_cmap_table(&segments))
}

fn build_glyf_and_loca(glyphs: &[MinimalGlyphSpec]) -> (Vec<u8>, Vec<u8>, [i16; 4], HheaExtents) {
    let mut glyf = Vec::new();
    let mut loca = Vec::with_capacity((glyphs.len() + 1) * 2);
    let mut min_x = i16::MAX;
    let mut min_y = i16::MAX;
    let mut max_x = i16::MIN;
    let mut max_y = i16::MIN;
    let mut adv_max = 0u16;
    let mut min_lsb = i16::MAX;
    let mut min_rsb = i16::MAX;
    let mut x_max_extent = i16::MIN;

    for g in glyphs {
        push_u16_be(&mut loca, u16::try_from(glyf.len() / 2).unwrap_or(u16::MAX));
        adv_max = adv_max.max(g.advance);
        min_lsb = min_lsb.min(g.lsb);

        if let Some([x0, y0, x1, y1]) = g.bbox {
            min_x = min_x.min(x0);
            min_y = min_y.min(y0);
            max_x = max_x.max(x1);
            max_y = max_y.max(y1);
            let adv_i16 = i16::try_from(g.advance).unwrap_or(556);
            min_rsb = min_rsb.min(adv_i16.saturating_sub(x1));
            x_max_extent = x_max_extent.max(x1);

            push_i16_be(&mut glyf, 1); // numberOfContours
            push_i16_be(&mut glyf, x0);
            push_i16_be(&mut glyf, y0);
            push_i16_be(&mut glyf, x1);
            push_i16_be(&mut glyf, y1);
            push_u16_be(&mut glyf, 3); // endPtsOfContours[0]
            push_u16_be(&mut glyf, 0); // instructionLength
            glyf.extend_from_slice(&[0x01, 0x01, 0x01, 0x01]);
            // Clockwise Y-up rectangle: (x0,y0) -> (x0,y1) -> (x1,y1) -> (x1,y0)
            for dx in [x0, 0, x1 - x0, 0] {
                push_i16_be(&mut glyf, dx);
            }
            for dy in [y0, y1 - y0, 0, y0 - y1] {
                push_i16_be(&mut glyf, dy);
            }
            if !glyf.len().is_multiple_of(2) {
                glyf.push(0);
            }
        }
    }
    push_u16_be(&mut loca, u16::try_from(glyf.len() / 2).unwrap_or(u16::MAX));

    let bbox = if min_x <= max_x { [min_x, min_y, max_x, max_y] } else { [0, -200, 955, 720] };
    let extents = HheaExtents {
        advance_max: adv_max,
        min_lsb: if min_lsb == i16::MAX { 0 } else { min_lsb },
        min_rsb: if min_rsb == i16::MAX { 0 } else { min_rsb },
        x_max_extent: if x_max_extent == i16::MIN { bbox[2] } else { x_max_extent },
    };
    (glyf, loca, bbox, extents)
}

fn build_hmtx_table(glyphs: &[MinimalGlyphSpec]) -> Vec<u8> {
    let mut hmtx = Vec::with_capacity(glyphs.len() * 4);
    for g in glyphs {
        push_u16_be(&mut hmtx, g.advance);
        push_i16_be(&mut hmtx, g.lsb);
    }
    hmtx
}

fn build_head_table(bbox: [i16; 4]) -> Vec<u8> {
    let mut head = vec![0u8; 54];
    write_u32_be_at(&mut head, 0, 0x0001_0000); // major=1, minor=0
    write_u32_be_at(&mut head, 4, 0x0001_0000); // fontRevision 1.0
    write_u32_be_at(&mut head, 12, 0x5F0F_3CF5); // magicNumber
    write_u16_be_at(&mut head, 16, 0x000B); // flags
    write_u16_be_at(&mut head, 18, 1000); // unitsPerEm
    write_i16_be_at(&mut head, 36, bbox[0]);
    write_i16_be_at(&mut head, 38, bbox[1]);
    write_i16_be_at(&mut head, 40, bbox[2]);
    write_i16_be_at(&mut head, 42, bbox[3]);
    write_u16_be_at(&mut head, 46, 8); // lowestRecPPEM
    write_i16_be_at(&mut head, 48, 2); // fontDirectionHint
    head
}

fn build_hhea_table(num_glyphs: u16, ext: HheaExtents) -> Vec<u8> {
    let mut hhea = vec![0u8; 36];
    write_u32_be_at(&mut hhea, 0, 0x0001_0000);
    write_i16_be_at(&mut hhea, 4, 800);
    write_i16_be_at(&mut hhea, 6, -200);
    write_i16_be_at(&mut hhea, 8, 100);
    write_u16_be_at(&mut hhea, 10, ext.advance_max);
    write_i16_be_at(&mut hhea, 12, ext.min_lsb);
    write_i16_be_at(&mut hhea, 14, ext.min_rsb);
    write_i16_be_at(&mut hhea, 16, ext.x_max_extent);
    write_i16_be_at(&mut hhea, 18, 1); // caretSlopeRise
    write_u16_be_at(&mut hhea, 34, num_glyphs);
    hhea
}

fn build_maxp_table(num_glyphs: u16) -> Vec<u8> {
    let mut maxp = vec![0u8; 32];
    write_u32_be_at(&mut maxp, 0, 0x0001_0000); // v1.0
    write_u16_be_at(&mut maxp, 4, num_glyphs);
    write_u16_be_at(&mut maxp, 6, 4); // maxPoints
    write_u16_be_at(&mut maxp, 8, 1); // maxContours
    write_u16_be_at(&mut maxp, 28, 2); // maxSizeOfInstructions
    maxp
}

fn build_os2_table(unicode_range_1: u32, first_char: u16, last_char: u16) -> Vec<u8> {
    let mut os2 = vec![0u8; 96];
    write_u16_be_at(&mut os2, 0, 4); // version 4
    write_i16_be_at(&mut os2, 2, 556); // xAvgCharWidth
    write_u16_be_at(&mut os2, 4, 400); // usWeightClass
    write_u16_be_at(&mut os2, 6, 5); // usWidthClass
    write_i16_be_at(&mut os2, 10, 650);
    write_i16_be_at(&mut os2, 12, 600);
    write_i16_be_at(&mut os2, 16, 140);
    write_i16_be_at(&mut os2, 18, 650);
    write_i16_be_at(&mut os2, 20, 600);
    write_i16_be_at(&mut os2, 24, 480);
    write_i16_be_at(&mut os2, 26, 50);
    write_i16_be_at(&mut os2, 28, 260);
    write_i16_be_at(&mut os2, 30, 0x0800); // Sans-serif
    write_bytes_at(&mut os2, 32, &[2, 11, 5, 2, 2, 2, 2, 2, 2, 4]); // PANOSE
    write_u32_be_at(&mut os2, 42, unicode_range_1);
    write_bytes_at(&mut os2, 58, b"LCFT");
    write_u16_be_at(&mut os2, 62, 0x0040); // REGULAR
    write_u16_be_at(&mut os2, 64, first_char); // usFirstCharIndex
    write_u16_be_at(&mut os2, 66, last_char); // usLastCharIndex
    write_i16_be_at(&mut os2, 68, 800);
    write_i16_be_at(&mut os2, 70, -200);
    write_i16_be_at(&mut os2, 72, 100);
    write_u16_be_at(&mut os2, 74, 850);
    write_u16_be_at(&mut os2, 76, 220);
    write_u32_be_at(&mut os2, 78, 1); // Latin-1 codepage
    write_i16_be_at(&mut os2, 86, 520); // sxHeight
    write_i16_be_at(&mut os2, 88, 720); // sCapHeight
    write_u16_be_at(&mut os2, 92, 32); // usBreakChar
    os2
}

fn build_minimal_cmap_table() -> Vec<u8> {
    // 7 sorted non-overlapping segments:
    // (32..=126)->gid 1..=95, (160..=255)->gid 96..=191, Δ->192, α..=γ->193..=195, μ->196, σ->197, 0xFFFF->0
    const SEGMENTS: [(u16, u16, i16); 7] = [
        (32, 126, -31),
        (160, 255, -64),
        (0x0394, 0x0394, -724),
        (0x03B1, 0x03B3, -752),
        (0x03BC, 0x03BC, -760),
        (0x03C3, 0x03C3, -766),
        (0xFFFF, 0xFFFF, 1),
    ];
    build_bmp_cmap_table(&SEGMENTS)
}

fn build_bmp_cmap_table(segments: &[(u16, u16, i16)]) -> Vec<u8> {
    let seg_count = u16::try_from(segments.len()).unwrap_or(1);
    let max_pow2 = 1u16 << (15u32.saturating_sub(seg_count.leading_zeros()));
    let search_range = max_pow2 * 2;
    let entry_selector = u16::try_from(max_pow2.trailing_zeros()).unwrap_or(0);
    let range_shift = seg_count * 2 - search_range;

    let mut sub = Vec::new();
    let sub_len = 16u16 + seg_count * 8;
    push_u16_be(&mut sub, 4); // format
    push_u16_be(&mut sub, sub_len);
    push_u16_be(&mut sub, 0); // language
    push_u16_be(&mut sub, seg_count * 2);
    push_u16_be(&mut sub, search_range);
    push_u16_be(&mut sub, entry_selector);
    push_u16_be(&mut sub, range_shift);
    for &(_, end, _) in segments {
        push_u16_be(&mut sub, end);
    }
    push_u16_be(&mut sub, 0); // reservedPad
    for &(start, _, _) in segments {
        push_u16_be(&mut sub, start);
    }
    for &(_, _, delta) in segments {
        push_i16_be(&mut sub, delta);
    }
    for _ in 0..segments.len() {
        push_u16_be(&mut sub, 0);
    }

    let header_len = 4u32 + 2 * 8;
    let mut cmap = Vec::with_capacity(header_len as usize + sub.len());
    push_u16_be(&mut cmap, 0); // version
    push_u16_be(&mut cmap, 2); // numTables
    push_u16_be(&mut cmap, 0);
    push_u16_be(&mut cmap, 3);
    push_u32_be(&mut cmap, header_len);
    push_u16_be(&mut cmap, 3);
    push_u16_be(&mut cmap, 1);
    push_u32_be(&mut cmap, header_len);
    cmap.extend_from_slice(&sub);
    cmap
}

fn build_sfnt_name_table(family: &str, style: &str, unique_id: &str, full_name: &str, ps_name: &str) -> Vec<u8> {
    let entries: [(u16, &str); 5] = [(1, family), (2, style), (3, unique_id), (4, full_name), (6, ps_name)];
    let mut str_buf = Vec::new();
    let mut records = Vec::new();
    for (name_id, text) in entries {
        let start = str_buf.len() as u16;
        for unit in text.encode_utf16() {
            push_u16_be(&mut str_buf, unit);
        }
        let len = (str_buf.len() as u16) - start;
        records.push((name_id, len, start));
    }

    let string_offset = 6u16 + (records.len() as u16) * 12;
    let mut name = Vec::with_capacity(usize::from(string_offset) + str_buf.len());
    push_u16_be(&mut name, 0); // format
    push_u16_be(&mut name, records.len() as u16);
    push_u16_be(&mut name, string_offset);
    for (name_id, len, offset) in records {
        push_u16_be(&mut name, 3); // Windows
        push_u16_be(&mut name, 1); // Unicode BMP
        push_u16_be(&mut name, 0x0409); // en-US
        push_u16_be(&mut name, name_id);
        push_u16_be(&mut name, len);
        push_u16_be(&mut name, offset);
    }
    name.extend_from_slice(&str_buf);
    name
}

fn build_minimal_post_table() -> Vec<u8> {
    let mut post = vec![0u8; 32];
    write_u32_be_at(&mut post, 0, 0x0003_0000); // format 3.0
    write_i16_be_at(&mut post, 8, -100); // underlinePosition
    write_i16_be_at(&mut post, 10, 50); // underlineThickness
    post
}

fn assemble_sfnt_tables(tables: &[([u8; 4], Vec<u8>)]) -> Vec<u8> {
    let num_tables = tables.len() as u16;
    let max_pow2 = 8u16; // largest power of 2 <= 10
    let search_range = max_pow2 * 16;
    let entry_selector = 3u16;
    let range_shift = num_tables * 16 - search_range;

    let dir_size = 12 + tables.len() * 16;
    let mut font = Vec::with_capacity(dir_size + tables.iter().map(|(_, d)| d.len() + 3).sum::<usize>());
    push_u32_be(&mut font, 0x0001_0000);
    push_u16_be(&mut font, num_tables);
    push_u16_be(&mut font, search_range);
    push_u16_be(&mut font, entry_selector);
    push_u16_be(&mut font, range_shift);

    let mut cur_offset = dir_size;
    let mut head_offset = 0usize;
    for (tag, data) in tables {
        if tag == b"head" {
            head_offset = cur_offset;
        }
        font.extend_from_slice(tag);
        push_u32_be(&mut font, sfnt_checksum(data));
        push_u32_be(&mut font, cur_offset as u32);
        push_u32_be(&mut font, data.len() as u32);
        cur_offset += (data.len() + 3) & !3;
    }
    for (_, data) in tables {
        font.extend_from_slice(data);
        while !font.len().is_multiple_of(4) {
            font.push(0);
        }
    }

    if head_offset > 0 {
        let total = sfnt_checksum(&font);
        let adj = 0xB1B0_AFBAu32.wrapping_sub(total);
        if let Some(slot) = font.get_mut(head_offset + 8..head_offset + 12) {
            slot.copy_from_slice(&adj.to_be_bytes());
        }
    }
    font
}

fn sfnt_checksum(data: &[u8]) -> u32 {
    let mut sum = 0u32;
    let (chunks, rem) = data.as_chunks::<4>();
    for &c in chunks {
        sum = sum.wrapping_add(u32::from_be_bytes(c));
    }
    if !rem.is_empty() {
        let mut tail = [0u8; 4];
        for (dst, &src) in tail.iter_mut().zip(rem.iter()) {
            *dst = src;
        }
        sum = sum.wrapping_add(u32::from_be_bytes(tail));
    }
    sum
}

fn push_u16_be(buf: &mut Vec<u8>, v: u16) {
    buf.extend_from_slice(&v.to_be_bytes());
}

fn push_i16_be(buf: &mut Vec<u8>, v: i16) {
    buf.extend_from_slice(&v.to_be_bytes());
}

fn push_u32_be(buf: &mut Vec<u8>, v: u32) {
    buf.extend_from_slice(&v.to_be_bytes());
}

fn write_bytes_at(buf: &mut [u8], offset: usize, src: &[u8]) {
    if let Some(dst) = buf.get_mut(offset..offset.saturating_add(src.len())) {
        dst.copy_from_slice(src);
    }
}

fn write_u16_be_at(buf: &mut [u8], offset: usize, v: u16) {
    write_bytes_at(buf, offset, &v.to_be_bytes());
}

fn write_i16_be_at(buf: &mut [u8], offset: usize, v: i16) {
    write_bytes_at(buf, offset, &v.to_be_bytes());
}

fn write_u32_be_at(buf: &mut [u8], offset: usize, v: u32) {
    write_bytes_at(buf, offset, &v.to_be_bytes());
}

#[cfg(test)]
mod symbol_fallback_tests {
    use super::{TrueTypeFont, build_minimal_truetype_font, build_symbol_fallback_truetype_font};

    #[test]
    fn symbol_fallback_sfnt_maps_all_mandatory_r15_1_symbols() {
        let bytes = build_symbol_fallback_truetype_font();
        let parsed = TrueTypeFont::parse(&bytes).expect("parse symbol fallback SFNT");
        for ch in ['→', '▾', '●', '✓', '±', '≤', '≥', 'μ', 'χ', '²'] {
            let gid = parsed.glyph_id(ch);
            assert!(gid.is_some(), "missing glyph for mandatory symbol {ch:?} (U+{:04X})", u32::from(ch));
            assert!(parsed.advance_em(ch).is_some(), "missing advance width for {ch:?}");
        }

        // Preserve build_minimal_truetype_font contract: lacks '▾' (U+25BE) and '≤' (U+2264).
        let minimal = build_minimal_truetype_font();
        let min_parsed = TrueTypeFont::parse(&minimal).expect("parse minimal SFNT");
        assert!(min_parsed.glyph_id('A').is_some());
        assert!(min_parsed.glyph_id('▾').is_none());
        assert!(min_parsed.glyph_id('≤').is_none());
    }

    #[test]
    fn aud11_02_font_vertical_em_handles_i16_min_descender() {
        let mut bytes = build_minimal_truetype_font();
        // Patch `hhea` table descender (offset 6 inside `hhea`) to `i16::MIN` (-32768).
        let num_tables = usize::from(u16::from_be_bytes([bytes[4], bytes[5]]));
        let mut hhea_off = None;
        for i in 0..num_tables {
            let rec = 12 + i * 16;
            if &bytes[rec..rec + 4] == b"hhea" {
                hhea_off = Some(u32::from_be_bytes([bytes[rec + 8], bytes[rec + 9], bytes[rec + 10], bytes[rec + 11]]) as usize);
                break;
            }
        }
        let off = hhea_off.expect("hhea table");
        bytes[off + 6..off + 8].copy_from_slice(&i16::MIN.to_be_bytes());
        let parsed = TrueTypeFont::parse_checked(&bytes).expect("parse patched i16::MIN hhea font");
        assert_eq!(parsed.descent(), i16::MIN);
        let typo = crate::ExportTypography::with_custom_ttf(&bytes).expect("build ExportTypography from patched font");
        let (_asc, desc) = typo.primary_vertical_em(crate::SpanWeight::Regular, crate::SpanSlope::Upright);
        assert!((desc - 0.6).abs() < 1e-9, "expected clamped 0.6 descent_em for i16::MIN descender, got {desc}");
    }
}
