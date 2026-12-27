//! TrueType/OpenType font subsetting and `OS/2.fsType` licensing compliance for embedded
//! `@font-face` rules in exported SVG documents.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::fmt::Write as _;

use skrifa::MetadataProvider;
use skrifa::raw::TableProvider;
use skrifa::raw::collections::IntSet;
use skrifa::raw::tables::glyf::Glyph;
use skrifa::raw::tables::gpos::{CursivePos, MarkBasePos, MarkLigPos, MarkMarkPos, PairPos, PositionSubtables, SinglePos, ValueRecord};
use skrifa::raw::tables::gsub::{AlternateSubst, LigatureSubst, ReverseChainSingleSubst, SingleSubst, SubstitutionSubtables};
use skrifa::raw::tables::layout::{ChainedSequenceContext, CoverageTable, SequenceContext};
use skrifa::raw::types::{GlyphId, Tag};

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
const GDEF_TAG: Tag = Tag::new(b"GDEF");
const BASE_TAG: Tag = Tag::new(b"BASE");
const KERN_TAG: Tag = Tag::new(b"kern");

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
///   kerning, ligature or mark-placement tables, which its subset could not keep.
/// - Otherwise returns a valid SFNT with only the outlines that text made of `chars` can use, plus
///   `.notdef`, a freshly generated `cmap` (format 4 BMP and format 12 when needed), and a patched
///   `OS/2` table. TrueType faces keep their layout tables, so text is spaced as with the whole face.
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
            let initial_keep = mapped_glyph_set(&font, chars);
            let needs_layout = layout_affects_glyphs(&font, &initial_keep);
            let subset = match (needs_layout, cff) {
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

fn mapped_glyph_set(font: &skrifa::FontRef<'_>, chars: &[char]) -> IntSet<GlyphId> {
    let charmap = font.charmap();
    let num_glyphs = font.maxp().ok().map(|m| m.num_glyphs()).unwrap_or(0);
    let mut keep: IntSet<GlyphId> = IntSet::empty();
    let _ = keep.insert(GlyphId::NOTDEF);
    for &ch in chars {
        if let Some(gid) = charmap.map(ch) {
            let raw = gid.to_u32();
            if raw != 0 && (num_glyphs == 0 || raw < u32::from(num_glyphs)) {
                let _ = keep.insert(gid);
            }
        }
    }
    keep
}

fn coverage_intersects(cov: &CoverageTable<'_>, keep: &IntSet<GlyphId>) -> bool {
    cov.iter().any(|gid| keep.contains(gid))
}

fn value_record_nonzero(vr: &ValueRecord<'_>) -> bool {
    vr.x_placement().unwrap_or(0) != 0
        || vr.y_placement().unwrap_or(0) != 0
        || vr.x_advance().unwrap_or(0) != 0
        || vr.y_advance().unwrap_or(0) != 0
        || vr.x_placement_device().is_some()
        || vr.y_placement_device().is_some()
        || vr.x_advance_device().is_some()
        || vr.y_advance_device().is_some()
}

fn gsub_affects_glyphs(font: &skrifa::FontRef<'_>, keep: &IntSet<GlyphId>) -> bool {
    if font.table_data(GSUB_TAG).is_none() {
        return false;
    }
    let Ok(gsub) = font.gsub() else {
        return true;
    };
    let Ok(lookups) = gsub.lookup_list() else {
        return true;
    };
    for lookup in lookups.lookups().iter() {
        let Ok(lookup) = lookup else {
            return true;
        };
        let Ok(subtables) = lookup.subtables() else {
            return true;
        };
        match subtables {
            SubstitutionSubtables::Single(subs) => {
                for sub in subs.iter() {
                    let Ok(sub) = sub else {
                        return true;
                    };
                    let hit = match sub {
                        SingleSubst::Format1(f1) => f1.coverage().ok().is_none_or(|cov| coverage_intersects(&cov, keep)),
                        SingleSubst::Format2(f2) => f2.coverage().ok().is_none_or(|cov| coverage_intersects(&cov, keep)),
                        _ => true,
                    };
                    if hit {
                        return true;
                    }
                }
            }
            SubstitutionSubtables::Multiple(subs) => {
                for sub in subs.iter() {
                    let Ok(sub) = sub else {
                        return true;
                    };
                    let Ok(cov) = sub.coverage() else {
                        return true;
                    };
                    if coverage_intersects(&cov, keep) {
                        return true;
                    }
                }
            }
            SubstitutionSubtables::Alternate(subs) => {
                for sub in subs.iter() {
                    let Ok(sub) = sub else {
                        return true;
                    };
                    let hit = match sub {
                        AlternateSubst::Format1(f1) => f1.coverage().ok().is_none_or(|cov| coverage_intersects(&cov, keep)),
                        _ => true,
                    };
                    if hit {
                        return true;
                    }
                }
            }
            SubstitutionSubtables::Ligature(subs) => {
                for sub in subs.iter() {
                    let Ok(sub) = sub else {
                        return true;
                    };
                    let hit = match sub {
                        LigatureSubst::Format1(f1) => f1.coverage().ok().is_none_or(|cov| coverage_intersects(&cov, keep)),
                        _ => true,
                    };
                    if hit {
                        return true;
                    }
                }
            }
            SubstitutionSubtables::Contextual(subs) => {
                for sub in subs.iter() {
                    let Ok(sub) = sub else {
                        return true;
                    };
                    if seq_context_affects_glyphs(&sub, keep) {
                        return true;
                    }
                }
            }
            SubstitutionSubtables::ChainContextual(subs) => {
                for sub in subs.iter() {
                    let Ok(sub) = sub else {
                        return true;
                    };
                    if chain_context_affects_glyphs(&sub, keep) {
                        return true;
                    }
                }
            }
            SubstitutionSubtables::Reverse(subs) => {
                for sub in subs.iter() {
                    let Ok(sub) = sub else {
                        return true;
                    };
                    let hit = match sub {
                        ReverseChainSingleSubst::Format1(f1) => f1.coverage().ok().is_none_or(|cov| coverage_intersects(&cov, keep)),
                        _ => true,
                    };
                    if hit {
                        return true;
                    }
                }
            }
            SubstitutionSubtables::EmptyExtension => {}
        }
    }
    false
}

fn seq_context_affects_glyphs(sub: &SequenceContext<'_>, keep: &IntSet<GlyphId>) -> bool {
    match sub {
        SequenceContext::Format1(f1) => f1.coverage().ok().is_none_or(|cov| coverage_intersects(&cov, keep)),
        SequenceContext::Format2(f2) => f2.coverage().ok().is_none_or(|cov| coverage_intersects(&cov, keep)),
        SequenceContext::Format3(f3) => {
            let covs = f3.coverages();
            if covs.is_empty() {
                return false;
            }
            covs.iter().all(|c| c.ok().is_none_or(|cov| coverage_intersects(&cov, keep)))
        }
        _ => true,
    }
}

fn chain_context_affects_glyphs(sub: &ChainedSequenceContext<'_>, keep: &IntSet<GlyphId>) -> bool {
    match sub {
        ChainedSequenceContext::Format1(f1) => f1.coverage().ok().is_none_or(|cov| coverage_intersects(&cov, keep)),
        ChainedSequenceContext::Format2(f2) => f2.coverage().ok().is_none_or(|cov| coverage_intersects(&cov, keep)),
        ChainedSequenceContext::Format3(f3) => {
            let inputs = f3.input_coverages();
            if inputs.is_empty() {
                return false;
            }
            inputs.iter().all(|c| c.ok().is_none_or(|cov| coverage_intersects(&cov, keep)))
        }
        _ => true,
    }
}

fn pair_pos_affects_glyphs(sub: &PairPos<'_>, keep: &IntSet<GlyphId>) -> bool {
    match sub {
        PairPos::Format1(f1) => {
            let Ok(cov) = f1.coverage() else {
                return true;
            };
            let sets = f1.pair_sets();
            for (idx, g1) in cov.iter().enumerate() {
                if !keep.contains(g1) {
                    continue;
                }
                let Ok(pair_set) = sets.get(idx) else {
                    return true;
                };
                for rec in pair_set.pair_value_records().iter() {
                    let Ok(rec) = rec else {
                        return true;
                    };
                    if keep.contains(GlyphId::from(rec.second_glyph()))
                        && (value_record_nonzero(rec.value_record1()) || value_record_nonzero(rec.value_record2()))
                    {
                        return true;
                    }
                }
            }
            false
        }
        PairPos::Format2(f2) => {
            let Ok(cov) = f2.coverage() else {
                return true;
            };
            if !coverage_intersects(&cov, keep) {
                return false;
            }
            let (Ok(cd1), Ok(cd2)) = (f2.class_def1(), f2.class_def2()) else {
                return true;
            };
            let c1_recs = f2.class1_records();
            let mut classes1 = BTreeSet::new();
            let mut classes2 = BTreeSet::new();
            for gid in keep.iter() {
                let (Ok(c1), Ok(c2)) = (usize::try_from(cd1.get(gid)), usize::try_from(cd2.get(gid))) else {
                    return true;
                };
                if cov.get(gid).is_some() {
                    classes1.insert(c1);
                }
                classes2.insert(c2);
            }
            for c1 in classes1 {
                let Ok(row) = c1_recs.get(c1) else {
                    return true;
                };
                let c2_recs = row.class2_records();
                for &c2 in &classes2 {
                    let Ok(cell) = c2_recs.get(c2) else {
                        return true;
                    };
                    if value_record_nonzero(cell.value_record1()) || value_record_nonzero(cell.value_record2()) {
                        return true;
                    }
                }
            }
            false
        }
        _ => true,
    }
}

fn gpos_affects_glyphs(font: &skrifa::FontRef<'_>, keep: &IntSet<GlyphId>) -> bool {
    if font.table_data(GPOS_TAG).is_none() {
        return false;
    }
    let Ok(gpos) = font.gpos() else {
        return true;
    };
    let Ok(lookups) = gpos.lookup_list() else {
        return true;
    };
    for lookup in lookups.lookups().iter() {
        let Ok(lookup) = lookup else {
            return true;
        };
        let Ok(subtables) = lookup.subtables() else {
            return true;
        };
        match subtables {
            PositionSubtables::Single(subs) => {
                for sub in subs.iter() {
                    let Ok(sub) = sub else {
                        return true;
                    };
                    let hit = match sub {
                        SinglePos::Format1(f1) => f1.coverage().ok().is_none_or(|cov| coverage_intersects(&cov, keep)),
                        SinglePos::Format2(f2) => f2.coverage().ok().is_none_or(|cov| coverage_intersects(&cov, keep)),
                        _ => true,
                    };
                    if hit {
                        return true;
                    }
                }
            }
            PositionSubtables::Pair(subs) => {
                for sub in subs.iter() {
                    let Ok(sub) = sub else {
                        return true;
                    };
                    if pair_pos_affects_glyphs(&sub, keep) {
                        return true;
                    }
                }
            }
            PositionSubtables::Cursive(subs) => {
                for sub in subs.iter() {
                    let Ok(sub) = sub else {
                        return true;
                    };
                    let hit = match sub {
                        CursivePos::Format1(f1) => f1.coverage().ok().is_none_or(|cov| coverage_intersects(&cov, keep)),
                        _ => true,
                    };
                    if hit {
                        return true;
                    }
                }
            }
            PositionSubtables::MarkToBase(subs) => {
                for sub in subs.iter() {
                    let Ok(sub) = sub else {
                        return true;
                    };
                    let hit = match sub {
                        MarkBasePos::Format1(f1) => {
                            let (Ok(mc), Ok(bc)) = (f1.mark_coverage(), f1.base_coverage()) else {
                                return true;
                            };
                            coverage_intersects(&mc, keep) && coverage_intersects(&bc, keep)
                        }
                        _ => true,
                    };
                    if hit {
                        return true;
                    }
                }
            }
            PositionSubtables::MarkToLig(subs) => {
                for sub in subs.iter() {
                    let Ok(sub) = sub else {
                        return true;
                    };
                    let hit = match sub {
                        MarkLigPos::Format1(f1) => {
                            let (Ok(mc), Ok(lc)) = (f1.mark_coverage(), f1.ligature_coverage()) else {
                                return true;
                            };
                            coverage_intersects(&mc, keep) && coverage_intersects(&lc, keep)
                        }
                        _ => true,
                    };
                    if hit {
                        return true;
                    }
                }
            }
            PositionSubtables::MarkToMark(subs) => {
                for sub in subs.iter() {
                    let Ok(sub) = sub else {
                        return true;
                    };
                    let hit = match sub {
                        MarkMarkPos::Format1(f1) => {
                            let (Ok(m1), Ok(m2)) = (f1.mark1_coverage(), f1.mark2_coverage()) else {
                                return true;
                            };
                            coverage_intersects(&m1, keep) && coverage_intersects(&m2, keep)
                        }
                        _ => true,
                    };
                    if hit {
                        return true;
                    }
                }
            }
            PositionSubtables::Contextual(subs) => {
                for sub in subs.iter() {
                    let Ok(sub) = sub else {
                        return true;
                    };
                    if seq_context_affects_glyphs(&sub, keep) {
                        return true;
                    }
                }
            }
            PositionSubtables::ChainContextual(subs) => {
                for sub in subs.iter() {
                    let Ok(sub) = sub else {
                        return true;
                    };
                    if chain_context_affects_glyphs(&sub, keep) {
                        return true;
                    }
                }
            }
            PositionSubtables::EmptyExtension => {}
        }
    }
    false
}

fn read_u16_be(bytes: &[u8], off: usize) -> Option<u16> {
    let s = bytes.get(off..off.checked_add(2)?)?;
    Some(u16::from_be_bytes([*s.first()?, *s.get(1)?]))
}

fn kern_affects_glyphs(font: &skrifa::FontRef<'_>, keep: &IntSet<GlyphId>) -> bool {
    let Some(data) = font.table_data(KERN_TAG) else {
        return false;
    };
    let bytes = data.as_bytes();
    let (Some(version), Some(n_tables)) = (read_u16_be(bytes, 0), read_u16_be(bytes, 2)) else {
        return true;
    };
    if version != 0 {
        return true;
    }
    let mut off = 4usize;
    for _ in 0..n_tables {
        let (Some(sub_ver), Some(sub_len), Some(cov)) = (read_u16_be(bytes, off), read_u16_be(bytes, off + 2), read_u16_be(bytes, off + 4)) else {
            return true;
        };
        let Some(sub_end) = off.checked_add(usize::from(sub_len)) else {
            return true;
        };
        let format = cov >> 8;
        if sub_ver != 0 || format != 0 || sub_end > bytes.len() || sub_len < 14 {
            return true;
        }
        let Some(n_pairs) = read_u16_be(bytes, off + 6) else {
            return true;
        };
        let pairs_start = off + 14;
        let Some(pairs_bytes) = usize::from(n_pairs).checked_mul(6) else {
            return true;
        };
        let Some(pairs_end) = pairs_start.checked_add(pairs_bytes) else {
            return true;
        };
        if pairs_end > sub_end {
            return true;
        }
        for i in 0..usize::from(n_pairs) {
            let p = pairs_start + i * 6;
            let (Some(left), Some(right), Some(val)) = (read_u16_be(bytes, p), read_u16_be(bytes, p + 2), read_u16_be(bytes, p + 4)) else {
                return true;
            };
            if val != 0 && keep.contains(GlyphId::from(left)) && keep.contains(GlyphId::from(right)) {
                return true;
            }
        }
        off = sub_end;
    }
    false
}

fn layout_affects_glyphs(font: &skrifa::FontRef<'_>, keep: &IntSet<GlyphId>) -> bool {
    font.table_data(BASE_TAG).is_some() || gsub_affects_glyphs(font, keep) || gpos_affects_glyphs(font, keep) || kern_affects_glyphs(font, keep)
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
    let keep_gsub = gsub_affects_glyphs(font, &keep);
    let keep_gpos = gpos_affects_glyphs(font, &keep);
    let keep_gdef = keep_gsub || keep_gpos;
    let keep_base = font.table_data(BASE_TAG).is_some();
    let keep_kern = kern_affects_glyphs(font, &keep);
    let mut tables: Vec<(Tag, Cow<'_, [u8]>)> = KEPT_TAGS
        .iter()
        .copied()
        .chain(keep_gsub.then_some(GSUB_TAG))
        .chain(keep_gpos.then_some(GPOS_TAG))
        .chain(keep_gdef.then_some(GDEF_TAG))
        .chain(keep_base.then_some(BASE_TAG))
        .chain(keep_kern.then_some(KERN_TAG))
        .filter_map(|tag| font.table_data(tag).map(|data| (tag, Cow::Borrowed(data.as_bytes()))))
        .collect();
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
