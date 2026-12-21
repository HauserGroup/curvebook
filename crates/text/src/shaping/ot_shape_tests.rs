use std::sync::Arc;

use harfrust::{Buffer, ClusterLevel, Direction, Feature, Script, ShapeOptions, ShaperFont, Tag};

use crate::markup::TextDirection;
use crate::metrics::build_minimal_truetype_font;
use crate::shaping::layout_ctx::{MAX_SHAPE_PLANS, ShapePlanCacheKey, TextLayoutContext};
use crate::shaping::ot_shape::{OtRunOptions, OtShapedGlyph, shape_sfnt_run_into};
use crate::shaping::{FontBytes, FontSourceTier, LoadedFontFace, SystemFontSet, UiTextStyle, build_loaded_face};

fn push_u16(buf: &mut Vec<u8>, v: u16) {
    buf.extend_from_slice(&v.to_be_bytes());
}

fn push_i16(buf: &mut Vec<u8>, v: i16) {
    buf.extend_from_slice(&v.to_be_bytes());
}

fn push_u32(buf: &mut Vec<u8>, v: u32) {
    buf.extend_from_slice(&v.to_be_bytes());
}

fn assemble_sfnt(mut tables: Vec<([u8; 4], Vec<u8>)>) -> Vec<u8> {
    tables.sort_by_key(|(tag, _)| *tag);
    let n = u16::try_from(tables.len()).expect("table count fits u16");
    let mut search_range = 16u16;
    let mut entry_selector = 0u16;
    while search_range * 2 <= n * 16 {
        search_range *= 2;
        entry_selector += 1;
    }
    let mut font = Vec::new();
    push_u32(&mut font, 0x0001_0000);
    push_u16(&mut font, n);
    push_u16(&mut font, search_range);
    push_u16(&mut font, entry_selector);
    push_u16(&mut font, n * 16 - search_range);

    let mut offset = 12 + tables.len() * 16;
    for (tag, data) in &tables {
        font.extend_from_slice(tag);
        push_u32(&mut font, 0);
        push_u32(&mut font, u32::try_from(offset).expect("offset fits u32"));
        push_u32(&mut font, u32::try_from(data.len()).expect("len fits u32"));
        offset += (data.len() + 3) & !3;
    }
    for (_, data) in &tables {
        font.extend_from_slice(data);
        while !font.len().is_multiple_of(4) {
            font.push(0);
        }
    }
    font
}

fn load_face(name: &str, bytes: &[u8]) -> Arc<LoadedFontFace> {
    let shared = FontBytes::Shared(Arc::new(bytes.to_vec()));
    let font_ref = read_fonts::FontRef::new(bytes).expect("parse synthetic SFNT");
    build_loaded_face(name, &shared, 0, None, font_ref, FontSourceTier::EnvOverride, false).expect("build loaded face")
}

/// Build an SFNT font with `A` (gid 1), `V` (gid 2), `1` (gid 3), tabular `1` (gid 4):
/// - `GPOS` `kern` PairPos: `A + V` adjusts `xAdvance` by `-120`
/// - `GSUB` `tnum` SingleSubst: `gid 3 -> gid 4` (advance `600` instead of `400`)
fn build_kern_and_tnum_sfnt() -> Vec<u8> {
    let num_glyphs: u16 = 5;
    let mut head = vec![0u8; 54];
    if let Some(dst) = head.get_mut(0..4) {
        dst.copy_from_slice(&0x0001_0000u32.to_be_bytes());
    }
    if let Some(dst) = head.get_mut(12..16) {
        dst.copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes());
    }
    if let Some(dst) = head.get_mut(18..20) {
        dst.copy_from_slice(&1000u16.to_be_bytes());
    }

    let mut hhea = vec![0u8; 36];
    if let Some(dst) = hhea.get_mut(0..4) {
        dst.copy_from_slice(&0x0001_0000u32.to_be_bytes());
    }
    if let Some(dst) = hhea.get_mut(4..6) {
        dst.copy_from_slice(&800i16.to_be_bytes());
    }
    if let Some(dst) = hhea.get_mut(6..8) {
        dst.copy_from_slice(&(-200i16).to_be_bytes());
    }
    if let Some(dst) = hhea.get_mut(34..36) {
        dst.copy_from_slice(&num_glyphs.to_be_bytes());
    }

    let mut maxp = vec![0u8; 32];
    if let Some(dst) = maxp.get_mut(0..4) {
        dst.copy_from_slice(&0x0001_0000u32.to_be_bytes());
    }
    if let Some(dst) = maxp.get_mut(4..6) {
        dst.copy_from_slice(&num_glyphs.to_be_bytes());
    }

    let mut hmtx = Vec::new();
    for adv in [500u16, 650, 620, 400, 600] {
        push_u16(&mut hmtx, adv);
        push_i16(&mut hmtx, 0);
    }

    // cmap4 segments: '1' (0x31 -> gid 3), 'A' (0x41 -> gid 1), 'V' (0x56 -> gid 2), sentinel 0xFFFF
    let segs: [(u16, u16, i16); 4] = [(0x0031, 0x0031, 3 - 0x0031), (0x0041, 0x0041, 1 - 0x0041), (0x0056, 0x0056, 2 - 0x0056), (0xFFFF, 0xFFFF, 1)];
    let sub_len = u16::try_from(16 + segs.len() * 8).expect("cmap4 len");
    let mut cmap = Vec::new();
    for v in [0u16, 1, 3, 1] {
        push_u16(&mut cmap, v);
    }
    push_u32(&mut cmap, 12);
    for v in [4u16, sub_len, 0, u16::try_from(segs.len() * 2).expect("segCountX2"), 0, 0, 0] {
        push_u16(&mut cmap, v);
    }
    for &(_, end, _) in &segs {
        push_u16(&mut cmap, end);
    }
    push_u16(&mut cmap, 0);
    for &(start, _, _) in &segs {
        push_u16(&mut cmap, start);
    }
    for &(_, _, delta) in &segs {
        push_i16(&mut cmap, delta);
    }
    for _ in &segs {
        push_u16(&mut cmap, 0);
    }

    // GPOS: DFLT -> kern -> Lookup 0 (PairPos fmt 1: gid 1 + gid 2 -> xAdvance -120)
    let mut gpos = Vec::new();
    for v in [1u16, 0, 10, 30, 44] {
        push_u16(&mut gpos, v);
    }
    push_u16(&mut gpos, 1);
    gpos.extend_from_slice(b"DFLT");
    for v in [8u16, 4, 0, 0, 0xFFFF, 1, 0] {
        push_u16(&mut gpos, v);
    }
    push_u16(&mut gpos, 1);
    gpos.extend_from_slice(b"kern");
    for v in [8u16, 0, 1, 0] {
        push_u16(&mut gpos, v);
    }
    // LookupList at 44: count=1, offset=4 -> Lookup 0 (type 2 PairPos, flag 0, subTableCount 1, subTableOffset 8)
    for v in [1u16, 4, 2, 0, 1, 8] {
        push_u16(&mut gpos, v);
    }
    // PairPos fmt 1: coverage at 12, valueFormat1=0x0004 (xAdvance), valueFormat2=0, pairSetCount=1, pairSetOff=18
    for v in [1u16, 12, 0x0004, 0, 1, 18] {
        push_u16(&mut gpos, v);
    }
    // Coverage fmt 1: [gid 1] (6 bytes at 12..18)
    for v in [1u16, 1, 1] {
        push_u16(&mut gpos, v);
    }
    // PairSet[0] at 18: pairValueCount=1, secondGlyph=2, xAdvance=-120
    push_u16(&mut gpos, 1);
    push_u16(&mut gpos, 2);
    push_i16(&mut gpos, -120);

    // GSUB: DFLT -> tnum -> Lookup 0 (SingleSubst fmt 2: gid 3 -> gid 4)
    let mut gsub = Vec::new();
    for v in [1u16, 0, 10, 30, 44] {
        push_u16(&mut gsub, v);
    }
    push_u16(&mut gsub, 1);
    gsub.extend_from_slice(b"DFLT");
    for v in [8u16, 4, 0, 0, 0xFFFF, 1, 0] {
        push_u16(&mut gsub, v);
    }
    push_u16(&mut gsub, 1);
    gsub.extend_from_slice(b"tnum");
    for v in [8u16, 0, 1, 0] {
        push_u16(&mut gsub, v);
    }
    // LookupList at 44: count=1, offset=4 -> Lookup 0 (type 1 SingleSubst, flag 0, subTableCount 1, subTableOffset 8)
    for v in [1u16, 4, 1, 0, 1, 8] {
        push_u16(&mut gsub, v);
    }
    // SingleSubst fmt 2: coverage at 8, glyphCount=1, substitute=[4]; Coverage fmt 1: [3]
    for v in [2u16, 8, 1, 4, 1, 1, 3] {
        push_u16(&mut gsub, v);
    }

    let glyf = vec![0u8; 4];
    let loca = vec![0u8; (usize::from(num_glyphs) + 1) * 2];
    let mut post = vec![0u8; 32];
    if let Some(dst) = post.get_mut(0..4) {
        dst.copy_from_slice(&0x0003_0000u32.to_be_bytes());
    }

    assemble_sfnt(vec![
        (*b"GPOS", gpos),
        (*b"GSUB", gsub),
        (*b"cmap", cmap),
        (*b"glyf", glyf),
        (*b"head", head),
        (*b"hhea", hhea),
        (*b"hmtx", hmtx),
        (*b"loca", loca),
        (*b"maxp", maxp),
        (*b"post", post),
    ])
}

/// Build an SFNT font whose `GSUB` `ccmp` feature chains 5 MultipleSubst (type 2) lookups,
/// each expanding `gid 1 -> [gid 1; 10]`, so shaping `"A"` attempts `10^5 = 100,000` glyphs and
/// trips `harfrust::Buffer::MAX_LEN_MIN` (`65,536`) with `allocation_successful() == false`.
fn build_gsub_expansion_bomb_sfnt() -> Vec<u8> {
    let num_glyphs: u16 = 2;
    let mut head = vec![0u8; 54];
    if let Some(dst) = head.get_mut(0..4) {
        dst.copy_from_slice(&0x0001_0000u32.to_be_bytes());
    }
    if let Some(dst) = head.get_mut(12..16) {
        dst.copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes());
    }
    if let Some(dst) = head.get_mut(18..20) {
        dst.copy_from_slice(&1000u16.to_be_bytes());
    }

    let mut hhea = vec![0u8; 36];
    if let Some(dst) = hhea.get_mut(0..4) {
        dst.copy_from_slice(&0x0001_0000u32.to_be_bytes());
    }
    if let Some(dst) = hhea.get_mut(4..6) {
        dst.copy_from_slice(&800i16.to_be_bytes());
    }
    if let Some(dst) = hhea.get_mut(6..8) {
        dst.copy_from_slice(&(-200i16).to_be_bytes());
    }
    if let Some(dst) = hhea.get_mut(34..36) {
        dst.copy_from_slice(&num_glyphs.to_be_bytes());
    }

    let mut maxp = vec![0u8; 32];
    if let Some(dst) = maxp.get_mut(0..4) {
        dst.copy_from_slice(&0x0001_0000u32.to_be_bytes());
    }
    if let Some(dst) = maxp.get_mut(4..6) {
        dst.copy_from_slice(&num_glyphs.to_be_bytes());
    }

    let mut hmtx = Vec::new();
    for adv in [500u16, 700] {
        push_u16(&mut hmtx, adv);
        push_i16(&mut hmtx, 0);
    }

    // cmap4 mapping 'A' (0x41) -> gid 1
    let segs: [(u16, u16, i16); 2] = [(0x0041, 0x0041, 1 - 0x0041), (0xFFFF, 0xFFFF, 1)];
    let sub_len = u16::try_from(16 + segs.len() * 8).expect("cmap4 len");
    let mut cmap = Vec::new();
    for v in [0u16, 1, 3, 1] {
        push_u16(&mut cmap, v);
    }
    push_u32(&mut cmap, 12);
    for v in [4u16, sub_len, 0, 4, 0, 0, 0] {
        push_u16(&mut cmap, v);
    }
    for &(_, end, _) in &segs {
        push_u16(&mut cmap, end);
    }
    push_u16(&mut cmap, 0);
    for &(start, _, _) in &segs {
        push_u16(&mut cmap, start);
    }
    for &(_, _, delta) in &segs {
        push_i16(&mut cmap, delta);
    }
    for _ in &segs {
        push_u16(&mut cmap, 0);
    }

    // MultipleSubst subtable: format=1, coverageOffset=8, sequenceCount=1, sequenceOffset[0]=14
    // Coverage at 8 (6 bytes): format=1, glyphCount=1, gid=1
    // Sequence at 14 (22 bytes): glyphCount=10, substitute=[1; 10]
    let mut multi_sub = Vec::new();
    for v in [1u16, 8, 1, 14, 1, 1, 1, 10] {
        push_u16(&mut multi_sub, v);
    }
    for _ in 0..10 {
        push_u16(&mut multi_sub, 1);
    }
    // Single Lookup table (type 2 MultipleSubst, flag 0, subTableCount 1, subTableOffset 8) + multi_sub
    let mut lookup = Vec::new();
    for v in [2u16, 0, 1, 8] {
        push_u16(&mut lookup, v);
    }
    lookup.extend_from_slice(&multi_sub);

    // GSUB: ScriptList at 10 (20 bytes), FeatureList at 30 (22 bytes: `ccmp` with 5 lookups), LookupList at 52
    let mut gsub = Vec::new();
    for v in [1u16, 0, 10, 30, 52] {
        push_u16(&mut gsub, v);
    }
    // ScriptList (20 bytes)
    push_u16(&mut gsub, 1);
    gsub.extend_from_slice(b"DFLT");
    for v in [8u16, 4, 0, 0, 0xFFFF, 1, 0] {
        push_u16(&mut gsub, v);
    }
    // FeatureList (22 bytes): 1 feature `ccmp`, FeatureTable at offset 8 -> params=0, lookupCount=5, indices=[0,1,2,3,4]
    push_u16(&mut gsub, 1);
    gsub.extend_from_slice(b"ccmp");
    for v in [8u16, 0, 5, 0, 1, 2, 3, 4] {
        push_u16(&mut gsub, v);
    }
    // LookupList at 52: 5 distinct Lookup entries all sharing the same lookup offset (12)
    push_u16(&mut gsub, 5);
    let lookup_off = u16::try_from(2 + 5 * 2).expect("lookup off");
    for _ in 0..5 {
        push_u16(&mut gsub, lookup_off);
    }
    gsub.extend_from_slice(&lookup);

    let glyf = vec![0u8; 4];
    let loca = vec![0u8; (usize::from(num_glyphs) + 1) * 2];
    let mut post = vec![0u8; 32];
    if let Some(dst) = post.get_mut(0..4) {
        dst.copy_from_slice(&0x0003_0000u32.to_be_bytes());
    }

    assemble_sfnt(vec![
        (*b"GSUB", gsub),
        (*b"cmap", cmap),
        (*b"glyf", glyf),
        (*b"head", head),
        (*b"hhea", hhea),
        (*b"hmtx", hmtx),
        (*b"loca", loca),
        (*b"maxp", maxp),
        (*b"post", post),
    ])
}

fn shape_uncached(face: &LoadedFontFace, text: &str, opts: OtRunOptions) -> Vec<OtShapedGlyph> {
    let harf_font = face.harf_font().expect("harf font");
    let upem = f64::from(harf_font.units_per_em().max(1));
    let mut buf = Buffer::new();
    buf.set_cluster_level(ClusterLevel::MonotoneCharacters);
    buf.push_str(text);
    let dir = match opts.direction {
        TextDirection::Ltr => Direction::LeftToRight,
        TextDirection::Rtl => Direction::RightToLeft,
    };
    buf.set_direction(dir);
    buf.guess_segment_properties();
    buf.set_direction(dir);
    let kern_feat = Feature::new(Tag::new(b"kern"), u32::from(opts.kerning), ..);
    let tnum_feat = Feature::new(Tag::new(b"tnum"), 1, ..);
    let features: &[Feature] = if opts.tabular_nums { &[kern_feat, tnum_feat] } else { &[kern_feat] };
    let shaper = ShaperFont::new(harf_font);
    harfrust::shape(&shaper, &mut buf, ShapeOptions::new().features(features)).expect("uncached shape succeeds");
    assert!(buf.allocation_successful());
    buf.glyph_infos()
        .iter()
        .zip(buf.glyph_positions().iter())
        .map(|(info, pos)| OtShapedGlyph {
            gid: u16::try_from(info.glyph_id).expect("gid u16"),
            cluster: info.cluster,
            x_advance_em: f64::from(pos.x_advance) / upem,
            y_advance_em: f64::from(pos.y_advance) / upem,
            x_offset_em: f64::from(pos.x_offset) / upem,
            y_offset_em: f64::from(pos.y_offset) / upem,
        })
        .collect()
}

#[test]
fn shape_plan_cache_reuses_entries_and_distinguishes_run_keys() {
    let bytes = build_minimal_truetype_font();
    let face = load_face("Minimal.ttf", &bytes);
    let mut ctx = TextLayoutContext::new();
    assert_eq!(ctx.shape_plan_cache_len(), 0);

    let ltr_kern = OtRunOptions { direction: TextDirection::Ltr, tabular_nums: false, kerning: true };
    assert!(shape_sfnt_run_into(&face, "Alpha", ltr_kern, &mut ctx));
    assert_eq!(ctx.shape_plan_cache_len(), 1);

    let key_latin_ltr = ShapePlanCacheKey {
        face_uid: face.face_uid,
        script: Some(Script::LATIN),
        direction: Direction::LeftToRight,
        language: None,
        tabular_nums: false,
        kerning: true,
    };
    let ptr_first = ctx.shape_plans.get_ref(&key_latin_ltr).map(std::ptr::from_ref);
    assert!(ptr_first.is_some(), "expected Latin LTR plan in cache");

    // Shaping another Latin string with identical options reuses the exact cached ShapePlan instance.
    assert!(shape_sfnt_run_into(&face, "Beta", ltr_kern, &mut ctx));
    assert_eq!(ctx.shape_plan_cache_len(), 1);
    let ptr_second = ctx.shape_plans.get_ref(&key_latin_ltr).map(std::ptr::from_ref);
    assert_eq!(ptr_first, ptr_second, "cache hit must reuse compiled ShapePlan without rebuilding");

    // Varying tabular_nums, kerning, direction, or script inserts distinct entries.
    assert!(shape_sfnt_run_into(&face, "123", OtRunOptions { direction: TextDirection::Ltr, tabular_nums: true, kerning: true }, &mut ctx));
    assert_eq!(ctx.shape_plan_cache_len(), 2);

    assert!(shape_sfnt_run_into(&face, "Alpha", OtRunOptions { direction: TextDirection::Ltr, tabular_nums: false, kerning: false }, &mut ctx));
    assert_eq!(ctx.shape_plan_cache_len(), 3);

    assert!(shape_sfnt_run_into(&face, "Alpha", OtRunOptions { direction: TextDirection::Rtl, tabular_nums: false, kerning: true }, &mut ctx));
    assert_eq!(ctx.shape_plan_cache_len(), 4);

    assert!(shape_sfnt_run_into(&face, "αβγ", ltr_kern, &mut ctx));
    assert_eq!(ctx.shape_plan_cache_len(), 5);

    // clear_scratch preserves cached plans; clear_shape_plan_cache empties them.
    ctx.clear_scratch();
    assert_eq!(ctx.shape_plan_cache_len(), 5);
    ctx.clear_shape_plan_cache();
    assert_eq!(ctx.shape_plan_cache_len(), 0);
}

#[test]
fn shape_plan_cache_evicts_oldest_fifo_at_max_shape_plans() {
    let bytes = build_minimal_truetype_font();
    let mut ctx = TextLayoutContext::new();
    let opts = OtRunOptions { direction: TextDirection::Ltr, tabular_nums: false, kerning: true };

    let mut keys = Vec::with_capacity(MAX_SHAPE_PLANS + 1);
    for idx in 0..=MAX_SHAPE_PLANS {
        let face = load_face(&format!("Face-{idx}.ttf"), &bytes);
        assert!(shape_sfnt_run_into(&face, "A", opts, &mut ctx));
        keys.push(ShapePlanCacheKey {
            face_uid: face.face_uid,
            script: Some(Script::LATIN),
            direction: Direction::LeftToRight,
            language: None,
            tabular_nums: false,
            kerning: true,
        });
    }

    assert_eq!(ctx.shape_plan_cache_len(), MAX_SHAPE_PLANS);
    let first = keys.first().expect("first key");
    assert!(!ctx.shape_plans.contains_key(first), "oldest ShapePlan must be evicted FIFO once MAX_SHAPE_PLANS is exceeded");
    for key in keys.iter().skip(1) {
        assert!(ctx.shape_plans.contains_key(key), "newer ShapePlan must remain cached");
    }
}

#[test]
fn cached_shape_plan_matches_uncached_harfrust_across_ltr_kerning_and_tnum() {
    let sfnt = build_kern_and_tnum_sfnt();
    let face = load_face("KernTnum.ttf", &sfnt);
    let mut ctx = TextLayoutContext::new();

    let cases = [
        ("AV1", OtRunOptions { direction: TextDirection::Ltr, tabular_nums: false, kerning: true }),
        ("AV1", OtRunOptions { direction: TextDirection::Ltr, tabular_nums: false, kerning: false }),
        ("AV1", OtRunOptions { direction: TextDirection::Ltr, tabular_nums: true, kerning: true }),
        ("AV1", OtRunOptions { direction: TextDirection::Ltr, tabular_nums: true, kerning: false }),
        ("AV1", OtRunOptions { direction: TextDirection::Rtl, tabular_nums: true, kerning: true }),
    ];

    for &(text, opts) in &cases {
        let expected = shape_uncached(&face, text, opts);
        // Cold miss (compiles and caches plan)
        assert!(shape_sfnt_run_into(&face, text, opts, &mut ctx));
        assert_eq!(ctx.ot_glyph_scratch, expected, "cold cached plan diverged for {opts:?}");
        // Warm hit (reuses cached plan)
        assert!(shape_sfnt_run_into(&face, text, opts, &mut ctx));
        assert_eq!(ctx.ot_glyph_scratch, expected, "warm cached plan diverged for {opts:?}");
    }

    // Confirm kerning and tnum actually took effect on the synthetic fixture.
    let kern_on = shape_uncached(&face, "AV", OtRunOptions { direction: TextDirection::Ltr, tabular_nums: false, kerning: true });
    let kern_off = shape_uncached(&face, "AV", OtRunOptions { direction: TextDirection::Ltr, tabular_nums: false, kerning: false });
    let a_on = kern_on.first().expect("A kern on").x_advance_em;
    let a_off = kern_off.first().expect("A kern off").x_advance_em;
    assert!((a_on - (a_off - 0.12)).abs() < 1e-9, "expected -0.12 em kerning adjustment: {a_on} vs {a_off}");

    let tnum_on = shape_uncached(&face, "1", OtRunOptions { direction: TextDirection::Ltr, tabular_nums: true, kerning: true });
    let tnum_off = shape_uncached(&face, "1", OtRunOptions { direction: TextDirection::Ltr, tabular_nums: false, kerning: true });
    assert_eq!(tnum_off.first().expect("proportional 1").gid, 3);
    assert_eq!(tnum_on.first().expect("tabular 1").gid, 4);
}

#[test]
fn unsuccessful_harfrust_buffer_allocation_falls_back_to_per_char_emission() {
    let bomb = build_gsub_expansion_bomb_sfnt();
    let face = load_face("GsubBomb.ttf", &bomb);

    // Precondition: raw harfrust::shape returns Ok(()) while marking allocation_successful() == false.
    let harf_font = face.harf_font().expect("parse bomb font in harfrust");
    let mut raw_buf = Buffer::new();
    raw_buf.set_cluster_level(ClusterLevel::MonotoneCharacters);
    raw_buf.push_str("A");
    raw_buf.set_direction(Direction::LeftToRight);
    raw_buf.guess_segment_properties();
    raw_buf.set_direction(Direction::LeftToRight);
    let shaper = ShaperFont::new(harf_font);
    assert!(harfrust::shape(&shaper, &mut raw_buf, ShapeOptions::new()).is_ok());
    assert!(!raw_buf.allocation_successful(), "fixture precondition: GSUB expansion bomb must exhaust harfrust buffer budget");

    // shape_sfnt_run_into must detect !buf.allocation_successful() and return false cleanly.
    let mut ctx = TextLayoutContext::new();
    let opts = OtRunOptions { direction: TextDirection::Ltr, tabular_nums: false, kerning: true };
    assert!(!shape_sfnt_run_into(&face, "AAA", opts, &mut ctx));

    // Callers (SystemFontSet) cleanly fall back to per-char glyph emission without truncating text.
    let fonts = SystemFontSet::from_sfnt_bytes(&[("GsubBomb.ttf", &bomb)]);
    assert_eq!(fonts.face_count(), 1);
    let shaped = fonts.shape_line_with_ctx(&mut ctx, &UiTextStyle::ui_sans(10.0), "AAA", 96);
    assert_eq!(shaped.glyphs.len(), 3, "fallback must preserve all 3 characters instead of truncating");
    assert_eq!(shaped.missing_glyph_count, 0);
    for g in &shaped.glyphs {
        assert_eq!(g.ch, 'A');
        assert_eq!(g.glyph_id, Some(1));
        assert!((g.advance_px - 7.0).abs() < 1e-6, "expected 700/1000 * 10 = 7.0 px fallback advance, got {}", g.advance_px);
    }
}
