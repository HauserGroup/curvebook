//! Synthetic fonts for text-shaping and font-embedding tests, built byte by byte.
#![allow(clippy::expect_used)] // Fixture sizes are fixed at compile time.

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

/// Build an SFNT font with `A` (gid 1), `V` (gid 2), `1` (gid 3), tabular `1` (gid 4):
/// - `GPOS` `kern` PairPos: `A + V` adjusts `xAdvance` by `-120`
/// - `GSUB` `tnum` SingleSubst: `gid 3 -> gid 4` (advance `600` instead of `400`)
#[must_use]
pub fn kern_and_tnum_sfnt() -> Vec<u8> {
    kern_and_tnum_sfnt_with_glyf(Vec::new(), 0)
}

/// The kerning and tabular-digit fixture with a triangle outline in each glyph.
#[must_use]
pub fn outlined_kern_and_tnum_sfnt() -> Vec<u8> {
    let mut outline: Vec<u8> = [1i16, 0, 0, 100, 100, 2, 0].iter().flat_map(|v| v.to_be_bytes()).collect();
    outline.extend([0x01; 3]); // On-curve points with 16-bit deltas.
    outline.extend([0i16, 100, 0, 0, 0, 100].iter().flat_map(|v| v.to_be_bytes()));
    outline.resize(outline.len().next_multiple_of(4), 0);
    let half_len = u16::try_from(outline.len() / 2).expect("short loca offset");
    kern_and_tnum_sfnt_with_glyf(outline, half_len)
}

fn kern_and_tnum_sfnt_with_glyf(outline: Vec<u8>, half_len: u16) -> Vec<u8> {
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

    let glyf = if outline.is_empty() { vec![0u8; 4] } else { outline.repeat(usize::from(num_glyphs)) };
    let loca = (0..=num_glyphs).flat_map(|i| (i * half_len).to_be_bytes()).collect();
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
#[must_use]
pub fn gsub_expansion_bomb_sfnt() -> Vec<u8> {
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
