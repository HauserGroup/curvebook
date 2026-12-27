//! TrueType/OpenType font subsetting and `OS/2.fsType` licensing compliance for embedded
//! `@font-face` rules in exported SVG documents.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::fmt::Write as _;

use skrifa::MetadataProvider;
use skrifa::raw::collections::IntSet;
use skrifa::raw::tables::glyf::Glyph;
use skrifa::raw::tables::gpos::{CursivePos, MarkBasePos, MarkLigPos, MarkMarkPos, PairPos, PositionSubtables, SinglePos, ValueRecord};
use skrifa::raw::tables::gsub::{AlternateSubst, LigatureSubst, ReverseChainSingleSubst, SingleSubst, SubstitutionSubtables};
use skrifa::raw::tables::layout::{ChainedSequenceContext, CoverageTable, SequenceContext};
use skrifa::raw::types::{GlyphId, Tag};
use skrifa::raw::{ReadError, TableProvider};

const CMAP_TAG: Tag = Tag::new(b"cmap");
const OS2_TAG: Tag = Tag::new(b"OS/2");
const HEAD_TAG: Tag = Tag::new(b"head");
const CFF_TAG: Tag = Tag::new(b"CFF ");
const CFF2_TAG: Tag = Tag::new(b"CFF2");
const GLYF_TAG: Tag = Tag::new(b"glyf");
const LOCA_TAG: Tag = Tag::new(b"loca");
const POST_TAG: Tag = Tag::new(b"post");
const GSUB_TAG: Tag = Tag::new(b"GSUB");
const GPOS_TAG: Tag = Tag::new(b"GPOS");
const BASE_TAG: Tag = Tag::new(b"BASE");
const KERN_TAG: Tag = Tag::new(b"kern");

/// Tables that decide kerning, ligatures and mark placement. They refer to glyphs by number.
///
/// They are kept or dropped together, because shapers read one in the light of another: `GPOS`
/// kerning hides the `kern` table, and `GPOS` and `GDEF` turn off the shaper's own mark placement.
const LAYOUT_TAGS: [Tag; 5] = [GSUB_TAG, GPOS_TAG, Tag::new(b"GDEF"), BASE_TAG, KERN_TAG];

/// Tables copied unchanged by [`subset_keeping_layout`].
const KEPT_TAGS: [Tag; 10] = [
    Tag::new(b"hhea"),
    Tag::new(b"hmtx"),
    Tag::new(b"maxp"),
    Tag::new(b"vhea"),
    Tag::new(b"vmtx"),
    Tag::new(b"cvt "),
    Tag::new(b"fpgm"),
    Tag::new(b"prep"),
    Tag::new(b"gasp"),
    Tag::new(b"name"),
];

/// Hard upper bound on assembled SFNT output size (64 MiB).
const MAX_EMBEDDED_FONT_BYTES: usize = 64 << 20;

/// What a font's OpenType `OS/2.fsType` licence bitfield permits for document embedding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FontEmbeddingPermission {
    /// Outline embedding and glyph subsetting are both permitted.
    Subset,
    /// Outline embedding is permitted, but bit 8 (`0x0100`, No Subsetting) requires the whole face.
    Whole,
    /// Restricted License (`0x0002` alone) or Bitmap Embedding Only (`0x0200`): outline embedding is forbidden.
    Forbidden,
}

impl FontEmbeddingPermission {
    /// Decode OpenType `OS/2.fsType` usage and subsetting flags.
    ///
    /// Bits 0–3 specify usage permissions where the least-restrictive set bit wins:
    /// `0x0000` (installable), `0x0004` (Preview & Print), and `0x0008` (Editable) permit embedding,
    /// whereas `0x0002` alone (Restricted License) forbids it. Bit 8 (`0x0100`) forbids subsetting
    /// and bit 9 (`0x0200`) permits bitmap embedding only (forbidding outline embedding).
    #[must_use]
    pub const fn from_fs_type(fs_type: u16) -> Self {
        let restricted_only = (fs_type & 0x0002) != 0 && (fs_type & 0x000C) == 0;
        let bitmap_only = (fs_type & 0x0200) != 0;
        if restricted_only || bitmap_only {
            Self::Forbidden
        } else if (fs_type & 0x0100) != 0 {
            Self::Whole
        } else {
            Self::Subset
        }
    }

    /// Whether outline font embedding is permitted at all (subset or whole).
    #[must_use]
    pub const fn allows_embedding(self) -> bool {
        !matches!(self, Self::Forbidden)
    }

    /// Whether glyph subsetting is permitted.
    #[must_use]
    pub const fn allows_subsetting(self) -> bool {
        matches!(self, Self::Subset)
    }
}

/// An assembled TrueType/OpenType font file ready for base64 embedding in SVG `@font-face`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmbeddedFont {
    /// Standalone SFNT binary with valid table checksums and `head.checkSumAdjustment`.
    pub data: Vec<u8>,
    /// `true` for CFF/CFF2 outlines (`font/otf`, `format("opentype")`), `false` for TrueType (`font/ttf`, `format("truetype")`).
    pub cff: bool,
    /// `true` if the face was subset to the requested characters; `false` if embedded whole.
    pub subset: bool,
}

/// Inspect the `OS/2.fsType` embedding permission of an SFNT/TTC binary at `face_index`.
/// Faces lacking an `OS/2` table default to [`FontEmbeddingPermission::Subset`].
#[must_use]
pub fn font_embedding_permission(sfnt_bytes: &[u8], face_index: u32) -> Option<FontEmbeddingPermission> {
    let font = skrifa::FontRef::from_index(sfnt_bytes, face_index).ok()?;
    Some(font.os2().ok().map_or(FontEmbeddingPermission::Subset, |os2| FontEmbeddingPermission::from_fs_type(os2.fs_type())))
}

/// Subset an SFNT/TTC face at `face_index` to the glyphs required by `chars`, honoring `OS/2.fsType`.
///
/// - Returns `None` when the font is unreadable or `OS/2.fsType` forbids outline embedding.
/// - Returns the whole face (`subset: false`) when bit 8 (`0x0100`, No Subsetting) is set, when
///   `chars` is empty, when the subsetter cannot process the face's outlines, or when a CFF face has
///   kerning, ligature or mark-placement rules for `chars`, which its subset could not keep.
/// - Otherwise returns a valid SFNT with only the outlines that text made of `chars` can use, plus
///   `.notdef`, a freshly generated `cmap` (format 4 BMP and format 12 when needed), and a patched
///   `OS/2` table. A TrueType face keeps its layout tables unless they cannot affect text made of
///   `chars`, so text is spaced as with the whole face.
#[must_use]
pub fn embed_font_subset(sfnt_bytes: &[u8], face_index: u32, chars: &[char]) -> Option<EmbeddedFont> {
    let font = skrifa::FontRef::from_index(sfnt_bytes, face_index).ok()?;
    let permission = font.os2().ok().map_or(FontEmbeddingPermission::Subset, |os2| FontEmbeddingPermission::from_fs_type(os2.fs_type()));
    let cff = font.table_data(CFF_TAG).is_some() || font.table_data(CFF2_TAG).is_some();
    let whole = || Some(EmbeddedFont { data: assemble_sfnt(font.table_directory.sfnt_version(), collect_tables(&font))?, cff, subset: false });

    match permission {
        FontEmbeddingPermission::Forbidden => None,
        FontEmbeddingPermission::Whole => whole(),
        FontEmbeddingPermission::Subset => {
            if chars.is_empty() {
                return whole();
            }
            let subset = match (layout_affects_text(&font, chars), cff) {
                (false, _) => subset_sfnt(sfnt_bytes, face_index, &font, chars),
                (true, false) => subset_keeping_layout(&font, chars).map(|data| (data, false)),
                (true, true) => None,
            };
            match subset {
                Some((data, sub_cff)) => Some(EmbeddedFont { data, cff: sub_cff, subset: true }),
                None => whole(),
            }
        }
    }
}

/// Format a sorted set of Unicode characters as a CSS `@font-face` `unicode-range` descriptor value
/// (e.g. `U+0020,U+0030-0039,U+0041-005A`). Returns an empty string when `chars` is empty.
#[must_use]
pub fn format_unicode_range(chars: &BTreeSet<char>) -> String {
    let mut out = String::new();
    let mut range: Option<(u32, u32)> = None;

    let flush = |dst: &mut String, (start, end): (u32, u32)| {
        if !dst.is_empty() {
            dst.push(',');
        }
        if start == end {
            let _ = write!(dst, "U+{start:04X}");
        } else {
            let _ = write!(dst, "U+{start:04X}-{end:04X}");
        }
    };

    for &ch in chars {
        let cp = u32::from(ch);
        match range {
            Some((start, end)) if cp == end + 1 => range = Some((start, cp)),
            Some(prev) => {
                flush(&mut out, prev);
                range = Some((cp, cp));
            }
            None => range = Some((cp, cp)),
        }
    }
    if let Some(last) = range {
        flush(&mut out, last);
    }
    out
}

fn collect_tables<'a>(font: &skrifa::FontRef<'a>) -> Vec<(Tag, Cow<'a, [u8]>)> {
    font.table_directory
        .table_records()
        .iter()
        .filter_map(|rec| font.table_data(rec.tag()).map(|d| (rec.tag(), Cow::Borrowed(d.as_bytes()))))
        .collect()
}

/// Whether dropping the layout tables could change how text made of `chars` is shaped.
/// Anything unreadable or unrecognised counts as a yes.
fn layout_affects_text(font: &skrifa::FontRef<'_>, chars: &[char]) -> bool {
    if LAYOUT_TAGS.iter().all(|&tag| font.table_data(tag).is_none()) {
        return false;
    }
    let charmap = font.charmap();
    let glyphs: IntSet<GlyphId> = chars.iter().filter_map(|&ch| charmap.map(ch)).chain([GlyphId::NOTDEF]).collect();
    font.table_data(BASE_TAG).is_some()
        || chars.iter().any(|&ch| crate::metrics::is_combining_mark(ch))
        || gdef_declares_mark(font, &glyphs)
        || gsub_affects_glyphs(font, &glyphs)
        || gpos_affects_glyphs(font, &glyphs)
        || (font.table_data(KERN_TAG).is_some() && kern_affects_glyphs(font, &glyphs).unwrap_or(true))
}

fn gdef_declares_mark(font: &skrifa::FontRef<'_>, glyphs: &IntSet<GlyphId>) -> bool {
    const MARK_CLASS: u32 = 3;
    if font.table_data(Tag::new(b"GDEF")).is_none() {
        return false;
    }
    let Ok(gdef) = font.gdef() else {
        return true;
    };
    match gdef.glyph_class_def() {
        Some(Ok(classes)) => glyphs.iter().any(|gid| classes.get(gid) == MARK_CLASS),
        Some(Err(_)) => true,
        None => false,
    }
}

fn covers(coverage: Result<CoverageTable<'_>, ReadError>, glyphs: &IntSet<GlyphId>) -> bool {
    coverage.ok().is_none_or(|cov| cov.iter().any(|gid| glyphs.contains(gid)))
}

/// Whether any subtable is of an unlisted format or covers one of the glyphs.
macro_rules! any_covers {
    ($subtables:expr, $glyphs:expr, $($format:path)|+) => {
        $subtables.iter().any(|sub| match sub {
            $(Ok($format(table)) => covers(table.coverage(), $glyphs),)+
            _ => true,
        })
    };
}

fn gsub_affects_glyphs(font: &skrifa::FontRef<'_>, glyphs: &IntSet<GlyphId>) -> bool {
    if font.table_data(GSUB_TAG).is_none() {
        return false;
    }
    let Ok(lookups) = font.gsub().and_then(|gsub| gsub.lookup_list()) else {
        return true;
    };
    lookups.lookups().iter().any(|lookup| match lookup.and_then(|lookup| lookup.subtables()) {
        Ok(SubstitutionSubtables::Single(subs)) => any_covers!(subs, glyphs, SingleSubst::Format1 | SingleSubst::Format2),
        Ok(SubstitutionSubtables::Multiple(subs)) => subs.iter().any(|sub| covers(sub.and_then(|table| table.coverage()), glyphs)),
        Ok(SubstitutionSubtables::Alternate(subs)) => any_covers!(subs, glyphs, AlternateSubst::Format1),
        Ok(SubstitutionSubtables::Ligature(subs)) => any_covers!(subs, glyphs, LigatureSubst::Format1),
        Ok(SubstitutionSubtables::Contextual(subs)) => subs.iter().any(|sub| context_applies(sub, glyphs)),
        Ok(SubstitutionSubtables::ChainContextual(subs)) => subs.iter().any(|sub| chain_context_applies(sub, glyphs)),
        Ok(SubstitutionSubtables::Reverse(subs)) => any_covers!(subs, glyphs, ReverseChainSingleSubst::Format1),
        Ok(SubstitutionSubtables::EmptyExtension) => false,
        Err(_) => true,
    })
}

fn gpos_affects_glyphs(font: &skrifa::FontRef<'_>, glyphs: &IntSet<GlyphId>) -> bool {
    if font.table_data(GPOS_TAG).is_none() {
        return false;
    }
    let Ok(lookups) = font.gpos().and_then(|gpos| gpos.lookup_list()) else {
        return true;
    };
    lookups.lookups().iter().any(|lookup| match lookup.and_then(|lookup| lookup.subtables()) {
        Ok(PositionSubtables::Single(subs)) => any_covers!(subs, glyphs, SinglePos::Format1 | SinglePos::Format2),
        Ok(PositionSubtables::Pair(subs)) => subs.iter().any(|sub| sub.ok().and_then(|pair| pair_adjusts(&pair, glyphs)).unwrap_or(true)),
        Ok(PositionSubtables::Cursive(subs)) => any_covers!(subs, glyphs, CursivePos::Format1),
        Ok(PositionSubtables::MarkToBase(subs)) => subs.iter().any(|sub| match sub {
            Ok(MarkBasePos::Format1(table)) => covers(table.mark_coverage(), glyphs),
            _ => true,
        }),
        Ok(PositionSubtables::MarkToLig(subs)) => subs.iter().any(|sub| match sub {
            Ok(MarkLigPos::Format1(table)) => covers(table.mark_coverage(), glyphs),
            _ => true,
        }),
        Ok(PositionSubtables::MarkToMark(subs)) => subs.iter().any(|sub| match sub {
            Ok(MarkMarkPos::Format1(table)) => covers(table.mark1_coverage(), glyphs),
            _ => true,
        }),
        Ok(PositionSubtables::Contextual(subs)) => subs.iter().any(|sub| context_applies(sub, glyphs)),
        Ok(PositionSubtables::ChainContextual(subs)) => subs.iter().any(|sub| chain_context_applies(sub, glyphs)),
        Ok(PositionSubtables::EmptyExtension) => false,
        Err(_) => true,
    })
}

fn context_applies(sub: Result<SequenceContext<'_>, ReadError>, glyphs: &IntSet<GlyphId>) -> bool {
    match sub {
        Ok(SequenceContext::Format1(table)) => covers(table.coverage(), glyphs),
        Ok(SequenceContext::Format2(table)) => covers(table.coverage(), glyphs),
        Ok(SequenceContext::Format3(table)) => table.coverages().iter().all(|cov| covers(cov, glyphs)),
        _ => true,
    }
}

fn chain_context_applies(sub: Result<ChainedSequenceContext<'_>, ReadError>, glyphs: &IntSet<GlyphId>) -> bool {
    match sub {
        Ok(ChainedSequenceContext::Format1(table)) => covers(table.coverage(), glyphs),
        Ok(ChainedSequenceContext::Format2(table)) => covers(table.coverage(), glyphs),
        Ok(ChainedSequenceContext::Format3(table)) => table.input_coverages().iter().all(|cov| covers(cov, glyphs)),
        _ => true,
    }
}

/// Whether the subtable moves any pair of the glyphs; `None` when it cannot be read.
fn pair_adjusts(sub: &PairPos<'_>, glyphs: &IntSet<GlyphId>) -> Option<bool> {
    match sub {
        PairPos::Format1(table) => {
            let sets = table.pair_sets();
            for (idx, first) in table.coverage().ok()?.iter().enumerate() {
                if !glyphs.contains(first) {
                    continue;
                }
                for pair in sets.get(idx).ok()?.pair_value_records().iter() {
                    let pair = pair.ok()?;
                    if glyphs.contains(GlyphId::from(pair.second_glyph())) && (moves(pair.value_record1()) || moves(pair.value_record2())) {
                        return Some(true);
                    }
                }
            }
            Some(false)
        }
        PairPos::Format2(table) => {
            let (coverage, class1, class2) = (table.coverage().ok()?, table.class_def1().ok()?, table.class_def2().ok()?);
            let firsts: BTreeSet<u32> = glyphs.iter().filter(|&gid| coverage.get(gid).is_some()).map(|gid| class1.get(gid)).collect();
            let seconds: BTreeSet<u32> = glyphs.iter().map(|gid| class2.get(gid)).collect();
            for first in firsts {
                let row = table.class1_records().get(usize::try_from(first).ok()?).ok()?;
                for &second in &seconds {
                    let cell = row.class2_records().get(usize::try_from(second).ok()?).ok()?;
                    if moves(cell.value_record1()) || moves(cell.value_record2()) {
                        return Some(true);
                    }
                }
            }
            Some(false)
        }
        _ => None,
    }
}

fn moves(value: &ValueRecord<'_>) -> bool {
    [value.x_placement(), value.y_placement(), value.x_advance(), value.y_advance()].iter().any(|v| v.is_some_and(|v| v != 0))
        || [value.x_placement_device(), value.y_placement_device(), value.x_advance_device(), value.y_advance_device()].iter().any(Option::is_some)
}

/// Whether the `kern` table moves any pair of the glyphs; `None` when it cannot be read or is not
/// made only of pair lists (format 0).
fn kern_affects_glyphs(font: &skrifa::FontRef<'_>, glyphs: &IntSet<GlyphId>) -> Option<bool> {
    let data = font.table_data(KERN_TAG)?;
    let u16_at = |at: usize| data.read_at::<u16>(at).ok();
    if u16_at(0)? != 0 {
        return None;
    }
    let mut at = 4usize;
    for _ in 0..u16_at(2)? {
        let (version, len, format) = (u16_at(at)?, usize::from(u16_at(at + 2)?), u16_at(at + 4)? >> 8);
        let pairs = usize::from(u16_at(at + 6)?);
        if version != 0 || format != 0 || 14 + pairs * 6 > len {
            return None;
        }
        for pair in (0..pairs).map(|i| at + 14 + i * 6) {
            let (left, right, value) = (u16_at(pair)?, u16_at(pair + 2)?, u16_at(pair + 4)?);
            if value != 0 && glyphs.contains(GlyphId::from(left)) && glyphs.contains(GlyphId::from(right)) {
                return Some(true);
            }
        }
        at += len;
    }
    Some(false)
}

/// Subset a TrueType face without renumbering its glyphs, so that its layout tables stay valid.
///
/// Every glyph that a substitution or a composite outline can reach from `chars` keeps its outline;
/// all others become empty. Returns `None` when a table cannot be read.
fn subset_keeping_layout(font: &skrifa::FontRef<'_>, chars: &[char]) -> Option<Vec<u8>> {
    let (glyf, loca, num_glyphs) = (font.glyf().ok()?, font.loca(None).ok()?, font.maxp().ok()?.num_glyphs());
    let charmap = font.charmap();
    let mut map: Vec<(u32, u16)> = chars
        .iter()
        .filter_map(|&ch| {
            let gid = u16::try_from(charmap.map(ch)?.to_u32()).ok().filter(|&g| g != 0 && g < num_glyphs)?;
            Some((u32::from(ch), gid))
        })
        .collect();
    map.sort_unstable();
    map.dedup_by_key(|m| m.0);
    if map.is_empty() {
        return None;
    }

    let mut keep: IntSet<GlyphId> = IntSet::empty();
    let _ = keep.insert(GlyphId::NOTDEF);
    keep.extend(map.iter().map(|&(_, gid)| GlyphId::from(gid)));
    if font.table_data(GSUB_TAG).is_some() {
        font.gsub().ok()?.closure_glyphs_with_num_glyphs(&IntSet::all(), &mut keep, u32::from(num_glyphs)).ok()?;
    }
    let mut pending: Vec<GlyphId> = keep.iter().collect();
    while let Some(gid) = pending.pop() {
        if let Some(Glyph::Composite(composite)) = loca.get(gid, &glyf)?.into_glyph() {
            pending.extend(composite.components().map(|c| c.glyph).filter(|&part| keep.insert(part)));
        }
    }

    let outlines = font.table_data(GLYF_TAG)?.as_bytes();
    let mut new_glyf: Vec<u8> = Vec::new();
    let mut offsets: Vec<u32> = Vec::with_capacity(usize::from(num_glyphs) + 1);
    for gid in 0..num_glyphs {
        offsets.push(u32::try_from(new_glyf.len()).ok()?);
        if keep.contains(GlyphId::from(gid)) {
            let idx = usize::from(gid);
            let (start, end) = (usize::try_from(loca.get_raw(idx)?).ok()?, usize::try_from(loca.get_raw(idx + 1)?).ok()?);
            new_glyf.extend_from_slice(outlines.get(start..end)?);
            new_glyf.resize(new_glyf.len().next_multiple_of(4), 0);
        }
    }
    offsets.push(u32::try_from(new_glyf.len()).ok()?);

    let short_loca = new_glyf.len() <= 131_070;
    let index_to_loc_format: i16 = if short_loca { 0 } else { 1 };
    let mut new_loca: Vec<u8> = Vec::with_capacity(offsets.len() * if short_loca { 2 } else { 4 });
    for off in offsets {
        if short_loca {
            let half = u16::try_from(off / 2).ok()?;
            new_loca.extend_from_slice(&half.to_be_bytes());
        } else {
            new_loca.extend_from_slice(&off.to_be_bytes());
        }
    }

    let mut head = font.table_data(HEAD_TAG)?.as_bytes().to_vec();
    head.get_mut(50..52)?.copy_from_slice(&index_to_loc_format.to_be_bytes());
    let mut tables: Vec<(Tag, Cow<'_, [u8]>)> =
        KEPT_TAGS.iter().chain(&LAYOUT_TAGS).filter_map(|&tag| font.table_data(tag).map(|data| (tag, Cow::Borrowed(data.as_bytes())))).collect();
    tables.push((HEAD_TAG, Cow::Owned(head)));
    tables.push((GLYF_TAG, Cow::Owned(new_glyf)));
    tables.push((LOCA_TAG, Cow::Owned(new_loca)));
    tables.push((CMAP_TAG, Cow::Owned(build_cmap(&map)?)));
    if let Some(os2) = font.table_data(OS2_TAG) {
        tables.push((OS2_TAG, Cow::Owned(patch_os2_char_range(os2.as_bytes(), &map))));
    }
    if let Some(header) = font.table_data(POST_TAG).and_then(|post| post.as_bytes().get(..32)) {
        let mut post = header.to_vec();
        post.get_mut(..4)?.copy_from_slice(&0x0003_0000u32.to_be_bytes()); // version 3: no glyph names
        tables.push((POST_TAG, Cow::Owned(post)));
    }
    assemble_sfnt(font.table_directory.sfnt_version(), tables)
}

fn subset_sfnt(sfnt_bytes: &[u8], face_index: u32, font: &skrifa::FontRef<'_>, chars: &[char]) -> Option<(Vec<u8>, bool)> {
    let charmap = font.charmap();
    let mut remapper = subsetter::GlyphRemapper::new();
    let mut map: Vec<(u32, u16)> = chars
        .iter()
        .filter_map(|&ch| {
            let gid = u16::try_from(charmap.map(ch)?.to_u32()).ok().filter(|&g| g != 0)?;
            Some((u32::from(ch), remapper.remap(gid)))
        })
        .collect();
    map.sort_unstable();
    map.dedup_by_key(|m| m.0);
    if map.is_empty() {
        return None;
    }

    let raw_subset = subsetter::subset(sfnt_bytes, face_index, &remapper).ok()?;
    let sub = skrifa::FontRef::new(&raw_subset).ok()?;
    let cff = sub.table_data(CFF_TAG).is_some() || sub.table_data(CFF2_TAG).is_some();

    let mut tables: Vec<(Tag, Cow<'_, [u8]>)> = collect_tables(&sub).into_iter().filter(|(tag, _)| *tag != CMAP_TAG && *tag != OS2_TAG).collect();
    tables.push((CMAP_TAG, Cow::Owned(build_cmap(&map)?)));
    if let Some(os2) = font.table_data(OS2_TAG) {
        tables.push((OS2_TAG, Cow::Owned(patch_os2_char_range(os2.as_bytes(), &map))));
    }
    Some((assemble_sfnt(sub.table_directory.sfnt_version(), tables)?, cff))
}

fn patch_os2_char_range(os2: &[u8], map: &[(u32, u16)]) -> Vec<u8> {
    let mut out = os2.to_vec();
    let clamp_bmp = |cp: u32| u16::try_from(cp).unwrap_or(u16::MAX).to_be_bytes();
    if let (Some(&(first, _)), Some(&(last, _)), Some(slot)) = (map.first(), map.last(), out.get_mut(64..68)) {
        if let Some(lo) = slot.get_mut(0..2) {
            lo.copy_from_slice(&clamp_bmp(first));
        }
        if let Some(hi) = slot.get_mut(2..4) {
            hi.copy_from_slice(&clamp_bmp(last));
        }
    }
    out
}

fn contiguous_glyph_runs(map: &[(u32, u16)]) -> Vec<(u32, u32, u16)> {
    let mut out: Vec<(u32, u32, u16)> = Vec::new();
    for &(cp, gid) in map {
        match out.last_mut() {
            Some((start, end, first_gid)) if cp == *end + 1 && u32::from(gid) == u32::from(*first_gid) + (cp - *start) => {
                *end = cp;
            }
            _ => out.push((cp, cp, gid)),
        }
    }
    out
}

fn build_cmap(map: &[(u32, u16)]) -> Option<Vec<u8>> {
    let all = contiguous_glyph_runs(map);
    let last_cp = all.last()?.1;
    let bmp_pairs: Vec<(u32, u16)> = map.iter().copied().filter(|&(cp, _)| cp < 0xFFFF).collect();
    let mut bmp = contiguous_glyph_runs(&bmp_pairs);
    bmp.push((0xFFFF, 0xFFFF, 0));

    let f4_len = 16usize.checked_add(8usize.checked_mul(bmp.len())?)?;
    let emit_f4 = f4_len <= usize::from(u16::MAX);
    let emit_f12 = !emit_f4 || last_cp >= 0xFFFF;

    let mut subtables: Vec<(u16, Vec<u8>)> = Vec::new();
    if emit_f4 {
        subtables.push((1, build_cmap_format4(&bmp, f4_len)?));
    }
    if emit_f12 {
        subtables.push((10, build_cmap_format12(&all)?));
    }

    let mut out = Vec::new();
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&u16::try_from(subtables.len()).ok()?.to_be_bytes());
    let mut offset = 4usize.checked_add(8usize.checked_mul(subtables.len())?)?;
    for &(encoding_id, ref subtable) in &subtables {
        out.extend_from_slice(&3u16.to_be_bytes()); // Windows platform
        out.extend_from_slice(&encoding_id.to_be_bytes());
        out.extend_from_slice(&u32::try_from(offset).ok()?.to_be_bytes());
        offset = offset.checked_add(subtable.len())?;
    }
    for (_, subtable) in subtables {
        out.extend_from_slice(&subtable);
    }
    Some(out)
}

fn build_cmap_format4(bmp: &[(u32, u32, u16)], f4_len: usize) -> Option<Vec<u8>> {
    let seg_count_x2 = u16::try_from(bmp.len().checked_mul(2)?).ok()?;
    let entry_selector = u16::try_from(bmp.len().ilog2()).ok()?;
    let search_range = 2u16.checked_pow(u32::from(entry_selector))?.checked_mul(2)?;
    let range_shift = seg_count_x2.checked_sub(search_range)?;

    let mut s = Vec::with_capacity(f4_len);
    for v in [4u16, u16::try_from(f4_len).ok()?, 0u16, seg_count_x2, search_range, entry_selector, range_shift] {
        s.extend_from_slice(&v.to_be_bytes());
    }
    let to_u16 = |cp: u32| u16::try_from(cp).unwrap_or(u16::MAX);
    for &(_, end, _) in bmp {
        s.extend_from_slice(&to_u16(end).to_be_bytes());
    }
    s.extend_from_slice(&0u16.to_be_bytes()); // reservedPad
    for &(start, _, _) in bmp {
        s.extend_from_slice(&to_u16(start).to_be_bytes());
    }
    for &(start, end, gid) in bmp {
        let delta = if end == 0xFFFF { 1u16 } else { gid.wrapping_sub(to_u16(start)) };
        s.extend_from_slice(&delta.to_be_bytes());
    }
    for _ in bmp {
        s.extend_from_slice(&0u16.to_be_bytes()); // idRangeOffset = 0
    }
    Some(s)
}

fn build_cmap_format12(runs: &[(u32, u32, u16)]) -> Option<Vec<u8>> {
    let n = u32::try_from(runs.len()).ok()?;
    let len = 16u32.checked_add(12u32.checked_mul(n)?)?;
    let mut s = Vec::with_capacity(usize::try_from(len).ok()?);
    s.extend_from_slice(&12u16.to_be_bytes());
    s.extend_from_slice(&0u16.to_be_bytes());
    s.extend_from_slice(&len.to_be_bytes());
    s.extend_from_slice(&0u32.to_be_bytes());
    s.extend_from_slice(&n.to_be_bytes());
    for &(start, end, gid) in runs {
        s.extend_from_slice(&start.to_be_bytes());
        s.extend_from_slice(&end.to_be_bytes());
        s.extend_from_slice(&u32::from(gid).to_be_bytes());
    }
    Some(s)
}

fn sfnt_checksum(data: &[u8]) -> u32 {
    let (words, rest) = data.as_chunks::<4>();
    let mut tail = [0u8; 4];
    if let Some(dst) = tail.get_mut(..rest.len()) {
        dst.copy_from_slice(rest);
    }
    words.iter().chain([&tail]).fold(0u32, |sum, w| sum.wrapping_add(u32::from_be_bytes(*w)))
}

fn assemble_sfnt(version: u32, mut tables: Vec<(Tag, Cow<'_, [u8]>)>) -> Option<Vec<u8>> {
    tables.sort_by_key(|t| t.0);
    tables.dedup_by_key(|t| t.0);
    let num_tables = u16::try_from(tables.len()).ok().filter(|&n| n > 0)?;
    let entry_selector = u16::try_from(num_tables.ilog2()).ok()?;
    let search_range = 2u16.checked_pow(u32::from(entry_selector))?.checked_mul(16)?;
    let range_shift = num_tables.checked_mul(16)?.checked_sub(search_range)?;

    let header_len = 12usize.checked_add(16usize.checked_mul(tables.len())?)?;
    let total_size = tables.iter().try_fold(header_len, |acc, (_, data)| acc.checked_add(data.len().checked_add(3)?))?;
    if total_size > MAX_EMBEDDED_FONT_BYTES {
        return None;
    }

    let mut out = Vec::with_capacity(total_size);
    out.extend_from_slice(&version.to_be_bytes());
    for v in [num_tables, search_range, entry_selector, range_shift] {
        out.extend_from_slice(&v.to_be_bytes());
    }

    let mut offset = header_len;
    let mut head_adj_offset = None;
    for (tag, data) in &mut tables {
        if *tag == HEAD_TAG {
            data.to_mut().get_mut(8..12)?.fill(0);
            head_adj_offset = Some(offset.checked_add(8)?);
        }
        out.extend_from_slice(&tag.to_be_bytes());
        out.extend_from_slice(&sfnt_checksum(data).to_be_bytes());
        out.extend_from_slice(&u32::try_from(offset).ok()?.to_be_bytes());
        out.extend_from_slice(&u32::try_from(data.len()).ok()?.to_be_bytes());
        offset = offset.checked_add(data.len().next_multiple_of(4))?;
    }
    for (_, data) in &tables {
        out.extend_from_slice(data);
        out.resize(out.len().next_multiple_of(4), 0);
    }
    if let Some(at) = head_adj_offset {
        let adjustment = 0xB1B0_AFBA_u32.wrapping_sub(sfnt_checksum(&out));
        out.get_mut(at..at + 4)?.copy_from_slice(&adjustment.to_be_bytes());
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use skrifa::MetadataProvider;
    use skrifa::raw::TableProvider;
    use skrifa::raw::types::Tag;

    use super::{FontEmbeddingPermission, embed_font_subset, font_embedding_permission, format_unicode_range, sfnt_checksum};
    use crate::metrics::build_minimal_truetype_font;

    fn patch_os2_fs_type(sfnt: &[u8], fs_type: u16) -> Vec<u8> {
        let font = skrifa::FontRef::new(sfnt).expect("valid sfnt");
        let mut tables: Vec<(Tag, std::borrow::Cow<'_, [u8]>)> = font
            .table_directory
            .table_records()
            .iter()
            .filter_map(|rec| font.table_data(rec.tag()).map(|d| (rec.tag(), std::borrow::Cow::Borrowed(d.as_bytes()))))
            .collect();
        let mut os2 = vec![0u8; 78];
        os2[8..10].copy_from_slice(&fs_type.to_be_bytes());
        tables.retain(|(t, _)| *t != Tag::new(b"OS/2"));
        tables.push((Tag::new(b"OS/2"), std::borrow::Cow::Owned(os2)));
        super::assemble_sfnt(font.table_directory.sfnt_version(), tables).expect("assemble patched sfnt")
    }

    #[test]
    fn fs_type_permission_matrix_honors_usage_subset_and_bitmap_bits() {
        // Installable (0x0000), Preview & Print (0x0004), Editable (0x0008) -> Subset.
        assert_eq!(FontEmbeddingPermission::from_fs_type(0x0000), FontEmbeddingPermission::Subset);
        assert_eq!(FontEmbeddingPermission::from_fs_type(0x0004), FontEmbeddingPermission::Subset);
        assert_eq!(FontEmbeddingPermission::from_fs_type(0x0008), FontEmbeddingPermission::Subset);
        // Least-restrictive usage bit wins when multiple bits are set (0x0002 | 0x0004 -> Subset).
        assert_eq!(FontEmbeddingPermission::from_fs_type(0x0006), FontEmbeddingPermission::Subset);
        assert_eq!(FontEmbeddingPermission::from_fs_type(0x000A), FontEmbeddingPermission::Subset);

        // Bit 8 (0x0100, No Subsetting) forces whole-face embedding.
        assert_eq!(FontEmbeddingPermission::from_fs_type(0x0100), FontEmbeddingPermission::Whole);
        assert_eq!(FontEmbeddingPermission::from_fs_type(0x0104), FontEmbeddingPermission::Whole);
        assert_eq!(FontEmbeddingPermission::from_fs_type(0x0108), FontEmbeddingPermission::Whole);
        assert!(FontEmbeddingPermission::Whole.allows_embedding());
        assert!(!FontEmbeddingPermission::Whole.allows_subsetting());

        // Bit 1 alone (0x0002, Restricted License) or Bit 9 (0x0200, Bitmap only) forbids embedding.
        assert_eq!(FontEmbeddingPermission::from_fs_type(0x0002), FontEmbeddingPermission::Forbidden);
        assert_eq!(FontEmbeddingPermission::from_fs_type(0x0102), FontEmbeddingPermission::Forbidden);
        assert_eq!(FontEmbeddingPermission::from_fs_type(0x0200), FontEmbeddingPermission::Forbidden);
        assert_eq!(FontEmbeddingPermission::from_fs_type(0x0204), FontEmbeddingPermission::Forbidden);
        assert_eq!(FontEmbeddingPermission::from_fs_type(0x0308), FontEmbeddingPermission::Forbidden);
        assert!(!FontEmbeddingPermission::Forbidden.allows_embedding());
    }

    #[test]
    fn subset_ttf_has_valid_checksums_cmap_and_honors_no_subsetting_bit() {
        let base_ttf = build_minimal_truetype_font();

        // Installable (default): subsets cleanly and maps requested glyphs.
        let sub = embed_font_subset(&base_ttf, 0, &['A']).expect("subset minimal ttf");
        assert!(sub.subset);
        assert!(!sub.cff);
        // Whole-file checksum must equal OpenType magic 0xB1B0AFBA.
        assert_eq!(sfnt_checksum(&sub.data), 0xB1B0_AFBA, "subset TTF head.checkSumAdjustment invalid");
        let parsed = skrifa::FontRef::new(&sub.data).expect("reparse subset ttf");
        assert!(parsed.charmap().map('A').is_some(), "subset cmap must map 'A'");
        assert!(parsed.maxp().expect("maxp").num_glyphs() <= 3, "subset should keep only .notdef + requested glyph");

        // Bit 8 (0x0100, No Subsetting): falls back to whole-face embedding.
        let no_subset_ttf = patch_os2_fs_type(&base_ttf, 0x0100);
        assert_eq!(font_embedding_permission(&no_subset_ttf, 0), Some(FontEmbeddingPermission::Whole));
        let whole = embed_font_subset(&no_subset_ttf, 0, &['A']).expect("whole fallback");
        assert!(!whole.subset, "bit 8 (0x0100) must forbid subsetting and embed whole face");
        assert_eq!(sfnt_checksum(&whole.data), 0xB1B0_AFBA);

        // Bit 1 alone (0x0002, Restricted) and Bit 9 (0x0200, Bitmap only): forbidden -> None.
        let restricted_ttf = patch_os2_fs_type(&base_ttf, 0x0002);
        assert!(embed_font_subset(&restricted_ttf, 0, &['A']).is_none());
        let bitmap_ttf = patch_os2_fs_type(&base_ttf, 0x0200);
        assert!(embed_font_subset(&bitmap_ttf, 0, &['A']).is_none());
    }

    #[test]
    fn subset_keeps_kerning_and_substitutions_but_only_reachable_outlines() {
        use harfrust::{Direction, Feature, ShapeOptions, ShaperFont};

        // `A` and `V` are kerned; tabular figures replace `1` (glyph 3) with glyph 4, which has no character of its own.
        let whole = with_triangle_outlines(&curvebook_testkit::sfnt::kern_and_tnum_sfnt());
        let shape = |sfnt: &[u8], text: &str| -> Vec<(u32, i32)> {
            let font = harfrust::Font::new(std::sync::Arc::new(sfnt.to_vec()) as std::sync::Arc<dyn AsRef<[u8]> + Send + Sync>, 0).expect("font");
            let mut buf = harfrust::Buffer::new();
            buf.push_str(text);
            buf.set_direction(Direction::LeftToRight);
            buf.guess_segment_properties();
            let features = [Feature::new(harfrust::Tag::new(b"tnum"), 1, ..)];
            harfrust::shape(&ShaperFont::new(&font), &mut buf, ShapeOptions::new().features(&features)).expect("shape");
            buf.glyph_infos().iter().zip(buf.glyph_positions()).map(|(i, p)| (i.glyph_id, p.x_advance)).collect()
        };
        assert_eq!(shape(&whole, "AV1"), vec![(1, 530), (2, 620), (4, 600)]);

        let sub = embed_font_subset(&whole, 0, &['A', 'V', '1']).expect("subset");
        assert!(sub.subset);
        assert_eq!(shape(&sub.data, "AV1"), shape(&whole, "AV1"));

        let sub = embed_font_subset(&whole, 0, &['1']).expect("subset");
        assert_eq!(sfnt_checksum(&sub.data), 0xB1B0_AFBA);
        let font = skrifa::FontRef::new(&sub.data).expect("font");
        assert_eq!(font.head().expect("head").index_to_loc_format(), 0, "compact layout subset should use 16-bit loca");
        let (loca, glyf) = (font.loca(None).expect("loca"), font.glyf().expect("glyf"));
        let outlined: Vec<u32> = (0..5).filter(|&g| loca.get(g.into(), &glyf).expect("entry").glyph().is_some()).collect();
        assert_eq!(outlined, vec![0, 3, 4], "only .notdef, `1` and its tabular form");
        assert!(font.charmap().map('A').is_none());

        // When no layout lookup or kern pair applies to the requested chars, use compact renumbering subset.
        let inert = embed_font_subset(&whole, 0, &['A']).expect("inert layout subset");
        assert!(inert.subset);
        assert_eq!(sfnt_checksum(&inert.data), 0xB1B0_AFBA);
        let inert_font = skrifa::FontRef::new(&inert.data).expect("inert font");
        assert!(inert_font.charmap().map('A').is_some());
        assert!(inert_font.maxp().expect("maxp").num_glyphs() <= 3, "inert layout tables should allow full renumbering subset");
    }

    /// Cluster, advance and offsets of each shaped glyph.
    fn shaped(sfnt: &[u8], text: &str) -> Vec<(u32, i32, i32, i32)> {
        let data = std::sync::Arc::new(sfnt.to_vec()) as std::sync::Arc<dyn AsRef<[u8]> + Send + Sync>;
        let font = harfrust::Font::new(data, 0).expect("font");
        let mut buf = harfrust::Buffer::new();
        buf.push_str(text);
        buf.set_direction(harfrust::Direction::LeftToRight);
        buf.guess_segment_properties();
        harfrust::shape(&harfrust::ShaperFont::new(&font), &mut buf, harfrust::ShapeOptions::new()).expect("shape");
        buf.glyph_infos().iter().zip(buf.glyph_positions()).map(|(i, p)| (i.cluster, p.x_advance, p.x_offset, p.y_offset)).collect()
    }

    fn be16(values: &[i32]) -> Vec<u8> {
        values.iter().flat_map(|&v| u16::try_from(v & 0xFFFF).expect("masked").to_be_bytes()).collect()
    }

    /// The kerning test font with `tables` replaced (`None` removes a table).
    fn with_tables(tables: &[(&[u8; 4], Option<Vec<u8>>)]) -> Vec<u8> {
        let base = with_triangle_outlines(&curvebook_testkit::sfnt::kern_and_tnum_sfnt());
        let font = skrifa::FontRef::new(&base).expect("font");
        let mut all = super::collect_tables(&font);
        for (tag, data) in tables {
            all.retain(|(t, _)| *t != Tag::new(tag));
            if let Some(data) = data {
                all.push((Tag::new(tag), data.clone().into()));
            }
        }
        super::assemble_sfnt(font.table_directory.sfnt_version(), all).expect("assemble")
    }

    /// A layout table holding one lookup of type `kind` with one subtable, under `feature`.
    fn layout_table(feature: [u8; 4], kind: i32, subtable: &[i32]) -> Vec<u8> {
        let mut t = be16(&[1, 0, 10, 30, 44, 1]);
        t.extend(b"DFLT");
        t.extend(be16(&[8, 4, 0, 0, 0xFFFF, 1, 0, 1]));
        t.extend(feature);
        t.extend(be16(&[8, 0, 1, 0, 1, 4, kind, 0, 1, 8]));
        t.extend(be16(subtable));
        t
    }

    /// A `kern` table with the single pair `A` + `V`.
    fn kern_table(value: i32) -> Vec<u8> {
        be16(&[0, 1, 0, 20, 1, 1, 6, 0, 0, 1, 2, value])
    }

    /// A character map from each `(character, glyph)`, in character order.
    fn cmap(map: &[(char, u16)]) -> Option<Vec<u8>> {
        super::build_cmap(&map.iter().map(|&(c, g)| (u32::from(c), g)).collect::<Vec<_>>())
    }

    #[test]
    fn subset_keeps_layout_tables_when_text_has_combining_marks() {
        // `GPOS` only kerns `A` + `V`, yet its presence stops the shaper from placing the macron itself.
        let macron = with_tables(&[(b"cmap", cmap(&[('A', 1), ('\u{304}', 3)]))]);
        let sub = embed_font_subset(&macron, 0, &['A', '\u{304}']).expect("subset");
        assert!(sub.subset);
        assert_eq!(shaped(&sub.data, "A\u{304}"), shaped(&macron, "A\u{304}"));

        // `GDEF` can declare any glyph a mark, which removes its advance: here glyph 3, the digit `1`.
        let gdef = be16(&[1, 0, 12, 0, 0, 0, 1, 3, 1, 3]);
        let declared = with_tables(&[(b"GDEF", Some(gdef))]);
        assert_eq!(shaped(&declared, "A1")[1].1, 0, "fixture must zero the declared mark's advance");
        let sub = embed_font_subset(&declared, 0, &['A', '1']).expect("subset");
        assert_eq!(shaped(&sub.data, "A1"), shaped(&declared, "A1"));
    }

    #[test]
    fn subset_does_not_activate_a_kern_table_that_gpos_overrides() {
        // Glyph 3 has no pair in `GPOS`, whose `kern` feature makes shapers ignore the `kern` table.
        let gpos = layout_table(*b"kern", 2, &[1, 12, 4, 0, 1, 18, 1, 1, 3, 1, 3, -50]);
        let font = with_tables(&[(b"GPOS", Some(gpos)), (b"kern", Some(kern_table(-300)))]);
        assert_eq!(shaped(&font, "AV")[0].1, 650, "GPOS kerning must hide the kern table in the whole font");
        let sub = embed_font_subset(&font, 0, &['A', 'V']).expect("subset");
        assert_eq!(shaped(&sub.data, "AV"), shaped(&font, "AV"));
    }

    #[test]
    fn layout_checks_find_every_rule_that_reaches_the_text() {
        let glyphs = |font: &[u8], chars: &[char]| {
            skrifa::FontRef::new(&embed_font_subset(font, 0, chars).expect("subset").data).expect("font").maxp().expect("maxp").num_glyphs()
        };
        // All five glyphs stay when a layout table is needed; only `.notdef` and the text's glyphs otherwise.
        let (kept, renumbered) = (5, 3);
        let text = ['A', 'V'];
        let none = with_tables(&[(b"GPOS", None), (b"GSUB", None)]);
        assert_eq!(glyphs(&none, &text), renumbered);

        // Each subtable is written for `first`, its leading glyph: 1 (`A`) is in the text and 3 (`1`) is not.
        type Case = (&'static str, &'static [u8; 4], i32, fn(i32) -> Vec<i32>);
        let cases: [Case; 12] = [
            ("single substitution", b"GSUB", 1, |g| vec![1, 6, 1, 1, 1, g]),
            ("multiple substitution", b"GSUB", 2, |g| vec![1, 8, 1, 14, 1, 1, g, 1, 4]),
            ("alternate substitution", b"GSUB", 3, |g| vec![1, 8, 1, 14, 1, 1, g, 1, 4]),
            ("ligature", b"GSUB", 4, |g| vec![1, 8, 1, 14, 1, 1, g, 1, 4, 4, 2, 2]),
            ("context", b"GSUB", 5, |g| vec![3, 1, 0, 8, 1, 1, g]),
            ("chained context", b"GSUB", 6, |g| vec![3, 0, 1, 12, 0, 0, 1, 1, g]),
            ("reverse chain", b"GSUB", 8, |g| vec![1, 12, 0, 0, 1, 4, 1, 1, g]),
            ("single position", b"GPOS", 1, |g| vec![1, 8, 4, 40, 1, 1, g]),
            ("pair by glyph", b"GPOS", 2, |g| vec![1, 12, 4, 0, 1, 18, 1, 1, g, 1, 2, -40]),
            ("pair by class", b"GPOS", 2, |g| vec![2, 18, 4, 0, 24, 24, 1, 1, -40, 1, 1, g, 1, 0, 0]),
            ("cursive", b"GPOS", 3, |g| vec![1, 10, 1, 0, 0, 1, 1, g]),
            ("position context", b"GPOS", 7, |g| vec![3, 1, 0, 8, 1, 1, g]),
        ];
        for (name, tag, kind, subtable) in cases {
            for (first, expected) in [(1, kept), (3, renumbered)] {
                let feature = if tag == b"GSUB" { *b"liga" } else { *b"kern" };
                let mut font = vec![(b"GPOS", None), (b"GSUB", None)];
                font.push((tag, Some(layout_table(feature, kind, &subtable(first)))));
                assert_eq!(glyphs(&with_tables(&font), &text), expected, "{name}, first glyph {first}");
            }
        }

        let kern = |data: Vec<u8>| with_tables(&[(b"GPOS", None), (b"GSUB", None), (b"kern", Some(data))]);
        assert_eq!(glyphs(&kern(kern_table(-300)), &text), kept, "kern pair in the text");
        assert_eq!(glyphs(&kern(kern_table(-300)), &['A', '1']), renumbered, "kern pair outside the text");
        assert_eq!(glyphs(&kern(kern_table(0)), &text), renumbered, "kern pair without an adjustment");
        // An unreadable table counts as needed.
        assert_eq!(glyphs(&kern(be16(&[0, 1, 0])), &text), kept, "truncated kern table");
        assert_eq!(glyphs(&with_tables(&[(b"GSUB", None), (b"GPOS", Some(be16(&[1, 0, 10, 30, 400])))]), &text), kept, "GPOS without lookups");
    }

    /// Give every glyph of a font without outlines the same triangle.
    fn with_triangle_outlines(sfnt: &[u8]) -> Vec<u8> {
        let font = skrifa::FontRef::new(sfnt).expect("font");
        let mut outline: Vec<u8> = [1i16, 0, 0, 100, 100, 2, 0].iter().flat_map(|v| v.to_be_bytes()).collect();
        outline.extend([0x01; 3]); // three on-curve points with 16-bit deltas
        outline.extend([0i16, 100, 0, 0, 0, 100].iter().flat_map(|v| v.to_be_bytes()));
        outline.resize(outline.len().next_multiple_of(4), 0);
        let count = usize::from(font.maxp().expect("maxp").num_glyphs());
        let loca: Vec<u8> = (0..=count).flat_map(|i| u16::try_from(i * outline.len() / 2).expect("offset").to_be_bytes()).collect();
        let mut tables = super::collect_tables(&font);
        tables.retain(|(tag, _)| *tag != super::GLYF_TAG && *tag != super::LOCA_TAG);
        tables.push((super::GLYF_TAG, outline.repeat(count).into()));
        tables.push((super::LOCA_TAG, loca.into()));
        super::assemble_sfnt(font.table_directory.sfnt_version(), tables).expect("assemble")
    }

    #[test]
    fn format_unicode_range_groups_contiguous_codepoints() {
        let empty = BTreeSet::new();
        assert_eq!(format_unicode_range(&empty), "");

        let chars: BTreeSet<char> = [' ', '0', '1', '2', 'A', 'B', 'C', 'µ'].into_iter().collect();
        assert_eq!(format_unicode_range(&chars), "U+0020,U+0030-0032,U+0041-0043,U+00B5");
    }
}
