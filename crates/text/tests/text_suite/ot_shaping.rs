//! Dedicated OpenType (`harfrust`) shaping tests: `GPOS` kerning, combining-mark attachment,
//! `GSUB` `tnum` substitution, and `--no-default-features` / `cleanroom_only()` determinism.

use curvebook_testkit::assert_approx_eq;
use curvebook_text::{
    ExportTypography, RichText, SystemFontSet, TextLayoutContext, TextMeasurer, UiTextStyle, measure_text_pt_with_typography,
    outline_rich_text_rotated_with_typography, outline_rich_text_rotated_with_typography_and_ctx, outline_rich_text_with_typography,
};

use super::sfnt_fixture::{
    assemble_sfnt, build_cmap4_subtable, build_head, build_hhea, build_maxp_v10, build_name_table, build_post_v3, push_i16, push_u16, push_u32,
    wrap_cmap_subtables,
};

/// Build a simple 1-contour square TrueType glyph outline for `glyf`.
fn simple_square_glyf() -> Vec<u8> {
    let mut g = Vec::new();
    push_i16(&mut g, 1); // numberOfContours
    push_i16(&mut g, 50); // xMin
    push_i16(&mut g, 0); // yMin
    push_i16(&mut g, 450); // xMax
    push_i16(&mut g, 600); // yMax
    push_u16(&mut g, 3); // endPtsOfContours[0]
    push_u16(&mut g, 0); // instructionLength
    // 4 on-curve points, all 2-byte deltas (flag = 0x01)
    g.extend_from_slice(&[0x01, 0x01, 0x01, 0x01]);
    // x deltas: 50, +400, 0, -400
    for dx in [50i16, 400, 0, -400] {
        push_i16(&mut g, dx);
    }
    // y deltas: 0, 0, +600, 0
    for dy in [0i16, 0, 600, 0] {
        push_i16(&mut g, dy);
    }
    while !g.len().is_multiple_of(4) {
        g.push(0);
    }
    g
}

/// Build an OpenType `GPOS` v1.0 table with a single `kern` PairPos Format 1 lookup covering:
/// - `gid_a + gid_v`: `xAdvance = -120`
/// - `gid_t + gid_o`: `xAdvance = -100`
/// - `gid_x + gid_macron`: second glyph `xPlacement = -320, yPlacement = +180`
/// - `gid_y + gid_circumflex`: second glyph `xPlacement = -300, yPlacement = +190`
struct GposTestGids {
    a: u16,
    v: u16,
    t: u16,
    o: u16,
    x: u16,
    macron: u16,
    y: u16,
    circumflex: u16,
}

fn build_gpos_kern_and_mark_table(gids: GposTestGids) -> Vec<u8> {
    let GposTestGids { a: gid_a, v: gid_v, t: gid_t, o: gid_o, x: gid_x, macron: gid_macron, y: gid_y, circumflex: gid_circumflex } = gids;
    // Subtable 1 (PairPos Format 1) for kern (valueFormat1 = 0x0004 [xAdvance], valueFormat2 = 0)
    // Coverage glyphs must be strictly ascending: [gid_a, gid_t]
    let mut kern_sub = Vec::new();
    push_u16(&mut kern_sub, 1); // posFormat = 1
    push_u16(&mut kern_sub, 14); // coverageOffset (header 10 + 2 pairSetOffsets 4 = 14)
    push_u16(&mut kern_sub, 0x0004); // valueFormat1 = X_ADVANCE
    push_u16(&mut kern_sub, 0x0000); // valueFormat2 = 0
    push_u16(&mut kern_sub, 2); // pairSetCount = 2
    // Coverage format 1 with 2 glyphs = 4 + 4 = 8 bytes (at offset 14..22)
    push_u16(&mut kern_sub, 22); // pairSetOffset[0] (for gid_a)
    push_u16(&mut kern_sub, 28); // pairSetOffset[1] (for gid_t)
    // Coverage (offset 14)
    push_u16(&mut kern_sub, 1); // coverageFormat = 1
    push_u16(&mut kern_sub, 2); // glyphCount = 2
    push_u16(&mut kern_sub, gid_a);
    push_u16(&mut kern_sub, gid_t);
    // PairSet[0] (offset 22): 1 pair (gid_v, xAdvance = -120) -> 2 + 4 = 6 bytes
    push_u16(&mut kern_sub, 1);
    push_u16(&mut kern_sub, gid_v);
    push_i16(&mut kern_sub, -120);
    // PairSet[1] (offset 28): 1 pair (gid_o, xAdvance = -100) -> 6 bytes
    push_u16(&mut kern_sub, 1);
    push_u16(&mut kern_sub, gid_o);
    push_i16(&mut kern_sub, -100);

    // Subtable 2 (PairPos Format 1) for mark offsets on x+macron and y+circumflex
    // valueFormat1 = 0, valueFormat2 = 0x0003 (X_PLACEMENT | Y_PLACEMENT)
    // Coverage glyphs strictly ascending: [gid_x, gid_y]
    let mut mark_sub = Vec::new();
    push_u16(&mut mark_sub, 1); // posFormat = 1
    push_u16(&mut mark_sub, 14); // coverageOffset
    push_u16(&mut mark_sub, 0x0000); // valueFormat1 = 0
    push_u16(&mut mark_sub, 0x0003); // valueFormat2 = X_PLACEMENT | Y_PLACEMENT
    push_u16(&mut mark_sub, 2); // pairSetCount = 2
    push_u16(&mut mark_sub, 22); // pairSetOffset[0] (for gid_x)
    push_u16(&mut mark_sub, 30); // pairSetOffset[1] (for gid_y)
    // Coverage (offset 14)
    push_u16(&mut mark_sub, 1);
    push_u16(&mut mark_sub, 2);
    push_u16(&mut mark_sub, gid_x);
    push_u16(&mut mark_sub, gid_y);
    // PairSet[0] (offset 22): 1 pair (gid_macron, xPlacement = -320, yPlacement = 180) -> 2 + 6 = 8 bytes
    push_u16(&mut mark_sub, 1);
    push_u16(&mut mark_sub, gid_macron);
    push_i16(&mut mark_sub, -320);
    push_i16(&mut mark_sub, 180);
    // PairSet[1] (offset 30): 1 pair (gid_circumflex, xPlacement = -300, yPlacement = 190) -> 8 bytes
    push_u16(&mut mark_sub, 1);
    push_u16(&mut mark_sub, gid_circumflex);
    push_i16(&mut mark_sub, -300);
    push_i16(&mut mark_sub, 190);

    // Assemble GPOS v1.0:
    // Header: 10 bytes
    // ScriptList at 10 (length 20: 1 script DFLT -> defaultLangSys with feature 0)
    // FeatureList at 30 (length 14: 1 feature 'kern' -> lookup 0 and lookup 1)
    // LookupList at 44 (2 lookups: lookup0 = kern_sub, lookup1 = mark_sub)
    let mut gpos = Vec::new();
    push_u16(&mut gpos, 1); // major
    push_u16(&mut gpos, 0); // minor
    push_u16(&mut gpos, 10); // scriptListOffset
    push_u16(&mut gpos, 30); // featureListOffset
    push_u16(&mut gpos, 46); // lookupListOffset

    // ScriptList (at 10, 20 bytes -> ends at 30)
    push_u16(&mut gpos, 1); // scriptCount
    gpos.extend_from_slice(b"DFLT");
    push_u16(&mut gpos, 8); // scriptOffset (relative to ScriptList: 2 + 6 = 8)
    // ScriptTable (at 18): defaultLangSysOffset = 4, langSysCount = 0
    push_u16(&mut gpos, 4);
    push_u16(&mut gpos, 0);
    // LangSysTable (at 22, 8 bytes): lookupOrder=0, reqFeature=0xFFFF, featureCount=1, featureIdx=0
    push_u16(&mut gpos, 0);
    push_u16(&mut gpos, 0xFFFF);
    push_u16(&mut gpos, 1);
    push_u16(&mut gpos, 0);

    // FeatureList (at 30, 16 bytes -> ends at 46)
    push_u16(&mut gpos, 1); // featureCount
    gpos.extend_from_slice(b"kern");
    push_u16(&mut gpos, 8); // featureOffset (relative to FeatureList: 2 + 6 = 8)
    // FeatureTable (at 38, 8 bytes): params=0, lookupCount=2, lookupIndices=[0, 1]
    push_u16(&mut gpos, 0);
    push_u16(&mut gpos, 2);
    push_u16(&mut gpos, 0);
    push_u16(&mut gpos, 1);

    // LookupList (at 46):
    // lookupCount=2 (2 bytes) + 2 offsets (4 bytes) = 6 bytes
    // Lookup 0 header (8 bytes) + kern_sub
    // Lookup 1 header (8 bytes) + mark_sub
    let l0_off: u16 = 6;
    let l0_len = u16::try_from(8 + kern_sub.len()).expect("l0 len");
    let l1_off = l0_off + l0_len;
    push_u16(&mut gpos, 2);
    push_u16(&mut gpos, l0_off);
    push_u16(&mut gpos, l1_off);

    // Lookup 0 (PairPos = type 2)
    push_u16(&mut gpos, 2); // lookupType = PairPos
    push_u16(&mut gpos, 0); // lookupFlag
    push_u16(&mut gpos, 1); // subTableCount
    push_u16(&mut gpos, 8); // subtableOffset (relative to Lookup 0)
    gpos.extend_from_slice(&kern_sub);

    // Lookup 1 (PairPos = type 2)
    push_u16(&mut gpos, 2); // lookupType = PairPos
    push_u16(&mut gpos, 0); // lookupFlag
    push_u16(&mut gpos, 1); // subTableCount
    push_u16(&mut gpos, 8); // subtableOffset (relative to Lookup 1)
    gpos.extend_from_slice(&mark_sub);

    gpos
}

/// Build an OpenType `GSUB` v1.0 table with a single `tnum` SingleSubst Format 2 lookup
/// substituting `gid_one -> gid_one_tnum`.
fn build_gsub_tnum_table(gid_one: u16, gid_one_tnum: u16) -> Vec<u8> {
    // SingleSubst Format 2 subtable:
    // substFormat=2, coverageOffset=8, glyphCount=1, substituteGlyphIDs=[gid_one_tnum]
    // Coverage Format 1 (at offset 8): format=1, count=1, glyphArray=[gid_one]
    let mut sub = Vec::new();
    push_u16(&mut sub, 2); // substFormat = 2
    push_u16(&mut sub, 8); // coverageOffset
    push_u16(&mut sub, 1); // glyphCount = 1
    push_u16(&mut sub, gid_one_tnum);
    // Coverage (at 8)
    push_u16(&mut sub, 1);
    push_u16(&mut sub, 1);
    push_u16(&mut sub, gid_one);

    let mut gsub = Vec::new();
    push_u16(&mut gsub, 1); // major
    push_u16(&mut gsub, 0); // minor
    push_u16(&mut gsub, 10); // scriptListOffset
    push_u16(&mut gsub, 30); // featureListOffset
    push_u16(&mut gsub, 44); // lookupListOffset

    // ScriptList (at 10, 20 bytes)
    push_u16(&mut gsub, 1);
    gsub.extend_from_slice(b"DFLT");
    push_u16(&mut gsub, 8);
    push_u16(&mut gsub, 4);
    push_u16(&mut gsub, 0);
    push_u16(&mut gsub, 0);
    push_u16(&mut gsub, 0xFFFF);
    push_u16(&mut gsub, 1);
    push_u16(&mut gsub, 0);

    // FeatureList (at 30, 14 bytes)
    push_u16(&mut gsub, 1);
    gsub.extend_from_slice(b"tnum");
    push_u16(&mut gsub, 8);
    push_u16(&mut gsub, 0);
    push_u16(&mut gsub, 1);
    push_u16(&mut gsub, 0);

    // LookupList (at 44)
    push_u16(&mut gsub, 1);
    push_u16(&mut gsub, 4); // lookup 0 offset
    push_u16(&mut gsub, 1); // lookupType = SingleSubst
    push_u16(&mut gsub, 0); // lookupFlag
    push_u16(&mut gsub, 1); // subTableCount
    push_u16(&mut gsub, 8); // subtableOffset
    gsub.extend_from_slice(&sub);

    gsub
}

/// Build a synthetic SFNT font containing:
/// - ASCII `'0'..='9'`, `'A'`, `'T'`, `'V'`, `'o'`, `'x'`, `'y'`
/// - Combining marks `U+0302` (circumflex) and `U+0304` (macron)
/// - Extra glyph for `tnum` `'1'`
/// - `GPOS` kerning (`AV = -120`, `To = -100`) and mark offsets (`x + U+0304`, `y + U+0302`)
/// - `GSUB` `tnum` substitution for `'1'`
fn build_ot_test_sfnt() -> (Vec<u8>, u16, u16) {
    // Glyph table layout (num_glyphs = 20):
    // 0: .notdef
    // 1..=10: '0'..='9' (proportional: '1' = 350, others = 600)
    // 11: 'A' (650)
    // 12: 'T' (620)
    // 13: 'V' (650)
    // 14: 'o' (550)
    // 15: 'x' (520)
    // 16: 'y' (520)
    // 17: U+0302 combining circumflex (0)
    // 18: U+0304 combining macron (0)
    // 19: tabular '1' (600)
    let num_glyphs: u16 = 20;
    let gid_one: u16 = 2;
    let gid_a: u16 = 11;
    let gid_t: u16 = 12;
    let gid_v: u16 = 13;
    let gid_o: u16 = 14;
    let gid_x: u16 = 15;
    let gid_y: u16 = 16;
    let gid_circumflex: u16 = 17;
    let gid_macron: u16 = 18;
    let gid_one_tnum: u16 = 19;

    let head = build_head(1); // loca format 1 (u32)
    let hhea = build_hhea(800, -200, 100, num_glyphs);
    let maxp = build_maxp_v10(num_glyphs, 4, 1);
    let post = build_post_v3();
    let name = build_name_table("OtTest Sans", "OtTest-Sans");

    let mut hmtx = Vec::new();
    let widths: [u16; 20] = [500, 600, 350, 600, 600, 600, 600, 600, 600, 600, 600, 650, 620, 650, 550, 520, 520, 0, 0, 600];
    for w in widths {
        push_u16(&mut hmtx, w);
        push_i16(&mut hmtx, 20);
    }

    let square = simple_square_glyf();
    let mut glyf = Vec::new();
    let mut loca = Vec::new();
    for _ in 0..num_glyphs {
        push_u32(&mut loca, u32::try_from(glyf.len()).expect("glyf off"));
        glyf.extend_from_slice(&square);
    }
    push_u32(&mut loca, u32::try_from(glyf.len()).expect("glyf end"));

    // cmap format 4 segments (sorted by endCode)
    let segments = [
        (0x0030u16, 0x0039u16, 1i16 - 0x0030i16, 0u16), // '0'..='9' -> 1..=10
        (0x0041, 0x0041, 11 - 0x0041, 0),               // 'A' -> 11
        (0x0054, 0x0054, 12 - 0x0054, 0),               // 'T' -> 12
        (0x0056, 0x0056, 13 - 0x0056, 0),               // 'V' -> 13
        (0x006F, 0x006F, 14 - 0x006F, 0),               // 'o' -> 14
        (0x0078, 0x0078, 15 - 0x0078, 0),               // 'x' -> 15
        (0x0079, 0x0079, 16 - 0x0079, 0),               // 'y' -> 16
        (0x0302, 0x0302, 17 - 0x0302, 0),               // U+0302 -> 17
        (0x0304, 0x0304, 18 - 0x0304, 0),               // U+0304 -> 18
        (0xFFFF, 0xFFFF, 1, 0),                         // sentinel
    ];
    let sub4 = build_cmap4_subtable(&segments, &[]);
    let mut cmap = Vec::new();
    push_u16(&mut cmap, 0);
    push_u16(&mut cmap, 1);
    push_u16(&mut cmap, 3);
    push_u16(&mut cmap, 1);
    push_u32(&mut cmap, 12);
    cmap.extend_from_slice(&sub4);

    let gpos = build_gpos_kern_and_mark_table(GposTestGids {
        a: gid_a,
        v: gid_v,
        t: gid_t,
        o: gid_o,
        x: gid_x,
        macron: gid_macron,
        y: gid_y,
        circumflex: gid_circumflex,
    });
    let gsub = build_gsub_tnum_table(gid_one, gid_one_tnum);

    let sfnt = assemble_sfnt(
        0x0001_0000,
        vec![
            (*b"GPOS", gpos),
            (*b"GSUB", gsub),
            (*b"cmap", cmap),
            (*b"glyf", glyf),
            (*b"head", head),
            (*b"hhea", hhea),
            (*b"hmtx", hmtx),
            (*b"loca", loca),
            (*b"maxp", maxp),
            (*b"name", name),
            (*b"post", post),
        ],
    );
    (sfnt, gid_one, gid_one_tnum)
}

#[test]
fn ot_kerning_reduces_advance_for_av_and_to() {
    let (sfnt, _, _) = build_ot_test_sfnt();
    let fonts = SystemFontSet::from_sfnt_bytes(&[("OtTest.ttf", &sfnt)]);
    let style = UiTextStyle::ui_sans(20.0);

    let w_a = fonts.measure(&style, "A", 96).width_px;
    let w_v = fonts.measure(&style, "V", 96).width_px;
    let w_av = fonts.measure(&style, "AV", 96).width_px;
    assert_approx_eq(w_av, w_a + w_v - 0.12 * 20.0, 1e-6, 1e-6, "AV GPOS kerning in SystemFontSet");
    assert!(w_av < w_a + w_v, "kerning must tighten AV advance");

    let w_t = fonts.measure(&style, "T", 96).width_px;
    let w_o = fonts.measure(&style, "o", 96).width_px;
    let w_to = fonts.measure(&style, "To", 96).width_px;
    assert_approx_eq(w_to, w_t + w_o - 0.10 * 20.0, 1e-6, 1e-6, "To GPOS kerning in SystemFontSet");

    // ExportTypography measurement & outlining must apply the exact same GPOS kerning.
    let typo = ExportTypography::with_custom_ttf(&sfnt).expect("custom ttf").without_fallbacks();
    let m_av = measure_text_pt_with_typography(&RichText::plain("AV"), 20.0, &typo, None);
    assert_approx_eq(m_av.width_pt, (0.65 + 0.65 - 0.12) * 20.0, 1e-6, 1e-6, "AV GPOS kerning in ExportTypography");

    let outlines = outline_rich_text_with_typography(&RichText::plain("AV"), 10.0, 20.0, 20.0, &typo, None);
    assert_eq!(outlines.len(), 2);
    assert_approx_eq(outlines[0].advance_x_pt, (0.65 - 0.12) * 20.0, 1e-6, 1e-6, "kerned A advance in outlines");
    assert_approx_eq(outlines[1].origin_x_pt, 10.0 + (0.65 - 0.12) * 20.0, 1e-6, 1e-6, "kerned V origin_x in outlines");
}

#[test]
fn ot_combining_marks_apply_gpos_x_and_y_offsets() {
    let (sfnt, _, _) = build_ot_test_sfnt();
    let fonts = SystemFontSet::from_sfnt_bytes(&[("OtTest.ttf", &sfnt)]);
    let style = UiTextStyle::ui_sans(20.0);

    // x + combining macron (U+0304): GPOS sets xPlacement = -320, yPlacement = +180 (Y-up -> Y-down -180)
    let shaped_x = fonts.shape_line(&style, "x\u{0304}", 96);
    assert_eq!(shaped_x.glyphs.len(), 2);
    assert_eq!(shaped_x.glyphs[1].advance_px, 0.0);
    assert_approx_eq(shaped_x.glyphs[1].x_px, (0.52 - 0.32) * 20.0, 1e-6, 1e-6, "x-bar GPOS x_px");
    assert_approx_eq(shaped_x.glyphs[1].y_px, -0.18 * 20.0, 1e-6, 1e-6, "x-bar GPOS y_px (Y-down)");

    // y + combining circumflex (U+0302): GPOS sets xPlacement = -300, yPlacement = +190
    let typo = ExportTypography::with_custom_ttf(&sfnt).expect("custom ttf").without_fallbacks();
    let outlines_y = outline_rich_text_with_typography(&RichText::plain("y\u{0302}"), 10.0, 30.0, 20.0, &typo, None);
    assert_eq!(outlines_y.len(), 2);
    assert_eq!(outlines_y[1].advance_x_pt, 0.0);
    assert_approx_eq(outlines_y[1].origin_x_pt, 10.0 + (0.52 - 0.30) * 20.0, 1e-6, 1e-6, "y-hat GPOS origin_x_pt");
    assert_approx_eq(outlines_y[1].origin_y_pt, 30.0 - 0.19 * 20.0, 1e-6, 1e-6, "y-hat GPOS origin_y_pt (Y-down)");
}

#[test]
fn ot_tnum_substitutes_tabular_glyph_id_and_uniformizes_digits() {
    let (sfnt, gid_one, gid_one_tnum) = build_ot_test_sfnt();
    let fonts = SystemFontSet::from_sfnt_bytes(&[("OtTest.ttf", &sfnt)]);

    let prop_style = UiTextStyle::ui_sans(16.0).with_tabular_nums(false);
    let prop_line = fonts.shape_line(&prop_style, "1", 96);
    assert_eq!(prop_line.glyphs.len(), 1);
    assert_eq!(prop_line.glyphs[0].glyph_id, Some(gid_one));
    assert_approx_eq(prop_line.metrics.width_px, 0.35 * 16.0, 1e-6, 1e-6, "proportional 1 advance");

    let tab_style = UiTextStyle::ui_sans(16.0).with_tabular_nums(true);
    let tab_line = fonts.shape_line(&tab_style, "1", 96);
    assert_eq!(tab_line.glyphs.len(), 1);
    assert_eq!(tab_line.glyphs[0].glyph_id, Some(gid_one_tnum), "tnum GSUB must substitute tabular '1' gid");
    let w0 = fonts.measure(&tab_style, "0", 96).width_px;
    for d in '0'..='9' {
        let wd = fonts.measure(&tab_style, &d.to_string(), 96).width_px;
        assert_approx_eq(wd, w0, 1e-6, 1e-6, "tabular digit uniformity");
    }
}

#[test]
fn cleanroom_only_fallback_remains_deterministic_without_sfnt() {
    let fonts = SystemFontSet::cleanroom_only();
    assert_eq!(fonts.face_count(), 0);
    let style = UiTextStyle::ui_sans(14.0);
    for sample in ["AV", "To", "x\u{0304}", "y\u{0302}", "0123456789"] {
        let line = fonts.shape_line(&style, sample, 96);
        assert_eq!(line.missing_glyph_count, 0, "cleanroom fallback missing glyph for {sample:?}");
        assert!(line.metrics.width_px > 0.0);
    }
    let clean_typo = ExportTypography::from_export_faces(&[]).without_fallbacks();
    let out = outline_rich_text_with_typography(&RichText::plain("x\u{0304} y\u{0302}"), 0.0, 14.0, 12.0, &clean_typo, None);
    assert!(out.iter().any(|g| g.codepoint == '\u{0304}' && !g.commands.is_empty()));
    assert!(out.iter().any(|g| g.codepoint == '\u{0302}' && !g.commands.is_empty()));
}

#[test]
fn text_layout_context_matches_stateless_shaping_and_caches_outlines() {
    let (sfnt, _, _) = build_ot_test_sfnt();
    let fonts = SystemFontSet::from_sfnt_bytes(&[("OtTest.ttf", &sfnt)]);
    let mut ctx = TextLayoutContext::new();

    let samples = ["AV To", "x\u{0304} y\u{0302}", "0123456789", "AV\nTo\nx\u{0304}"];
    let styles = [UiTextStyle::ui_sans(16.0), UiTextStyle::grid_tabular(14.0), UiTextStyle::ui_sans(15.0).with_rich(true)];

    for _round in 0..3 {
        for style in &styles {
            for sample in &samples {
                let stateless_m = fonts.measure(style, sample, 144);
                let ctx_m = fonts.measure_with_ctx(&mut ctx, style, sample, 144);
                assert_eq!(stateless_m, ctx_m, "measure parity for {sample:?}");

                let stateless_s = fonts.shape_line(style, sample, 144);
                let ctx_s = fonts.shape_line_with_ctx(&mut ctx, style, sample, 144);
                assert_eq!(stateless_s, ctx_s, "shape_line parity for {sample:?}");
            }
        }
        ctx.clear_scratch();
    }

    // Context-owned outline cache populates and produces bit-identical outlines to stateless outlining.
    let typo = ExportTypography::with_custom_ttf(&sfnt).expect("custom ttf").without_fallbacks();
    let rich = RichText::plain("AV To x\u{0304} y\u{0302}");
    assert_eq!(ctx.outline_cache_len(), 0);
    let stateless_out = outline_rich_text_rotated_with_typography(&rich, 10.0, 20.0, 18.0, 15.0, &typo, None);
    let ctx_out_1 = outline_rich_text_rotated_with_typography_and_ctx(&rich, (10.0, 20.0), 18.0, 15.0, &typo, None, &mut ctx);
    assert_eq!(stateless_out, ctx_out_1);
    assert!(ctx.outline_cache_len() > 0, "TextLayoutContext outline cache must populate");

    let ctx_out_2 = outline_rich_text_rotated_with_typography_and_ctx(&rich, (10.0, 20.0), 18.0, 15.0, &typo, None, &mut ctx);
    assert_eq!(stateless_out, ctx_out_2);

    ctx.clear_outline_cache();
    assert_eq!(ctx.outline_cache_len(), 0);
}

#[test]
fn crafted_gsub_aliasing_explosion_completes_within_step_budget() {
    use curvebook_text::opentype::{TAG_TNUM, substitute_single};
    use read_fonts::types::GlyphId;

    // Build a crafted SFNT with an aliased GSUB table:
    // 500 `tnum` FeatureRecords pointing to 1 Feature containing 500 lookup indices pointing to
    // 1 SingleSubst Lookup containing 500 subtable offsets pointing to 1 Format1 subtable (500^3 = 1.25e8 iterations if unbounded).
    let num_glyphs = 4u16;
    let mut hmtx = Vec::new();
    for _ in 0..num_glyphs {
        push_u16(&mut hmtx, 500);
        push_i16(&mut hmtx, 0);
    }
    let segments = vec![(0x0030, 0x0030, 1 - 0x0030_i32 as i16, 0u16), (0xFFFF, 0xFFFF, 1, 0)];

    // Construct GSUB table bytes manually.
    // Header (10 bytes): major=1, minor=0, scriptListOffset=10, featureListOffset=14, lookupListOffset=...
    let n_feats: u16 = 500;
    let n_lookups: u16 = 500;
    let n_subtables: u16 = 500;
    let mut gsub = Vec::new();
    let feat_list_off = 14u16;
    let feat_records_bytes = 2 + usize::from(n_feats) * 6;
    let feat_table_off = feat_records_bytes; // relative to FeatureList
    let feat_table_bytes = 4 + usize::from(n_lookups) * 2;
    let lookup_list_off = usize::from(feat_list_off) + feat_records_bytes + feat_table_bytes;
    let lookup_list_header_bytes = 4; // count=1, offset[0]=4
    let lookup_table_bytes = 6 + usize::from(n_subtables) * 2;
    let subtable_off_rel_lookup = lookup_table_bytes;

    // GSUB header
    push_u16(&mut gsub, 1);
    push_u16(&mut gsub, 0);
    push_u16(&mut gsub, 10); // scriptListOffset (empty ScriptList of 2 bytes at offset 10..12, padded to 14)
    push_u16(&mut gsub, feat_list_off);
    push_u16(&mut gsub, u16::try_from(lookup_list_off).expect("lookup list off"));
    // Empty ScriptList (4 bytes at 10..14)
    push_u16(&mut gsub, 0);
    push_u16(&mut gsub, 0);
    // FeatureList at feat_list_off
    push_u16(&mut gsub, n_feats);
    for _ in 0..n_feats {
        gsub.extend_from_slice(b"tnum");
        push_u16(&mut gsub, u16::try_from(feat_table_off).expect("feat table off"));
    }
    // Single shared Feature table
    push_u16(&mut gsub, 0); // featureParamsOffset
    push_u16(&mut gsub, n_lookups);
    for _ in 0..n_lookups {
        push_u16(&mut gsub, 0); // lookup index 0
    }
    // LookupList
    push_u16(&mut gsub, 1); // lookupCount
    push_u16(&mut gsub, u16::try_from(lookup_list_header_bytes).expect("lookup[0] off"));
    // Lookup[0] (Type 1 Single, flag=0, n_subtables)
    push_u16(&mut gsub, 1);
    push_u16(&mut gsub, 0);
    push_u16(&mut gsub, n_subtables);
    for _ in 0..n_subtables {
        push_u16(&mut gsub, u16::try_from(subtable_off_rel_lookup).expect("subtable off"));
    }
    // SingleSubst Format 1 (never matches GID 1 because coverage only maps GID 2 -> GID 3)
    push_u16(&mut gsub, 1); // format=1
    push_u16(&mut gsub, 6); // coverageOffset
    push_i16(&mut gsub, 1); // deltaGlyphID
    // Coverage Format 1: glyphCount=1, glyphArray=[2]
    push_u16(&mut gsub, 1);
    push_u16(&mut gsub, 1);
    push_u16(&mut gsub, 2);

    let sfnt = assemble_sfnt(
        0x0001_0000,
        vec![
            (*b"cmap", wrap_cmap_subtables(&[(3, 1, build_cmap4_subtable(&segments, &[]))])),
            (*b"GSUB", gsub),
            (*b"head", build_head(0)),
            (*b"hhea", build_hhea(800, -200, 90, num_glyphs)),
            (*b"hmtx", hmtx),
            (*b"maxp", build_maxp_v10(num_glyphs, 0, 0)),
            (*b"name", build_name_table("CraftedGsub", "CraftedGsub-Regular")),
            (*b"post", build_post_v3()),
        ],
    );
    let ttf = curvebook_text::metrics::TrueTypeFont::parse(&sfnt).expect("valid crafted SFNT");

    let t0 = std::time::Instant::now();
    let res = substitute_single(&ttf, TAG_TNUM, GlyphId::from(1u16));
    let elapsed = t0.elapsed();
    assert_eq!(res, None);
    assert!(elapsed < std::time::Duration::from_millis(200), "bounded GSUB probe took {elapsed:?} on aliased explosion");
}
