//! Pure-Rust OpenType `GSUB` single-substitution probing (`tnum`, `subs`, `sups`) backed by
//! `read-fonts`.
//!
//! Supports GSUB LookupType 1 (Single Substitution, Format 1 and Format 2) directly and when
//! wrapped in LookupType 7 (Extension Substitution). Script runs enforce an **all-or-nothing**
//! coverage invariant so mixed scientific strings like `10^-3` or `IC_50` never mix native
//! typographic script glyphs with geometrically synthesized glyphs.

use read_fonts::TableProvider;
use read_fonts::tables::gsub::{ExtensionSubtable, Gsub, SingleSubst, SubstitutionLookup};
pub use read_fonts::types::{GlyphId, Tag};

use crate::metrics::{ScriptMetrics, TrueTypeFont};

/// OpenType feature tag for tabular lining figures (`tnum`).
pub const TAG_TNUM: Tag = Tag::new(b"tnum");

/// OpenType feature tag for native subscript glyphs (`subs`).
pub const TAG_SUBS: Tag = Tag::new(b"subs");

/// OpenType feature tag for native superscript glyphs (`sups`).
pub const TAG_SUPS: Tag = Tag::new(b"sups");

/// Result of probing OpenType `GSUB` script substitution (`subs` / `sups`) for a text run.
///
/// Enforces **all-or-nothing** coverage so mixed runs such as `10^-3` or `IC_50` never combine
/// native typographic script glyphs with geometrically scaled and shifted glyphs.
#[derive(Debug, Clone, PartialEq)]
pub enum ScriptRunResolution {
    /// Every non-whitespace character in the run has a native `GSUB` single-substitution glyph.
    /// Whitespace characters retain their base `cmap` glyph ID (or `.notdef` if unmapped).
    Native(Vec<GlyphId>),
    /// At least one non-whitespace character lacked `GSUB` coverage (or the run was empty /
    /// whitespace-only, or the font has no `GSUB` table), so the caller should synthesize the
    /// entire run using the font's normalized `OS/2` [`ScriptMetrics`].
    Synthesize(ScriptMetrics),
}

/// Probe `GSUB` LookupType 1 (Single Substitution, Format 1 & Format 2, including LookupType 7
/// extensions) for a single-glyph substitution under `feature` (such as [`TAG_TNUM`], [`TAG_SUBS`],
/// or [`TAG_SUPS`]).
///
/// Returns `None` when the font has no `GSUB` table, the feature is absent, `gid` is uncovered,
/// or the substituted glyph ID is out of range (`0` or `>= num_glyphs`).
#[must_use]
pub fn substitute_single(font: &TrueTypeFont<'_>, feature: Tag, gid: GlyphId) -> Option<GlyphId> {
    if gid == GlyphId::NOTDEF || gid.to_u32() >= u32::from(font.num_glyphs()) {
        return None;
    }
    let gsub = font.font_ref().gsub().ok()?;
    substitute_single_in_gsub(&gsub, font.num_glyphs(), feature, gid)
}

/// Resolve a subscript or superscript text run under `feature` (`subs` or `sups`) with an
/// **all-or-nothing** `GSUB` coverage check.
///
/// Returns [`ScriptRunResolution::Native`] only when `text` contains at least one non-whitespace
/// character and 100% of non-whitespace characters map via `cmap` and have a valid `GSUB`
/// single substitution for `feature`. Otherwise returns [`ScriptRunResolution::Synthesize`]
/// carrying the font's normalized `OS/2` [`ScriptMetrics`].
#[must_use]
pub fn resolve_script_run(font: &TrueTypeFont<'_>, text: &str, feature: Tag) -> ScriptRunResolution {
    if text.is_empty() {
        return ScriptRunResolution::Synthesize(font.script_metrics());
    }
    let Ok(gsub) = font.font_ref().gsub() else {
        return ScriptRunResolution::Synthesize(font.script_metrics());
    };
    let num_glyphs = font.num_glyphs();
    let mut resolved = Vec::with_capacity(text.len());
    let mut has_non_whitespace = false;

    for ch in text.chars() {
        if ch.is_whitespace() {
            let ws_gid = font.glyph_id(ch).map_or(GlyphId::NOTDEF, GlyphId::from);
            resolved.push(ws_gid);
            continue;
        }
        has_non_whitespace = true;
        let Some(base_u16) = font.glyph_id(ch) else {
            return ScriptRunResolution::Synthesize(font.script_metrics());
        };
        let Some(sub_gid) = substitute_single_in_gsub(&gsub, num_glyphs, feature, GlyphId::from(base_u16)) else {
            return ScriptRunResolution::Synthesize(font.script_metrics());
        };
        resolved.push(sub_gid);
    }

    if !has_non_whitespace {
        return ScriptRunResolution::Synthesize(font.script_metrics());
    }
    ScriptRunResolution::Native(resolved)
}

/// Map `text` to glyph IDs, applying the OpenType `tnum` (tabular lining figures) single
/// substitution to each ASCII digit where available and preserving the base `cmap` glyph ID
/// (or `.notdef` if unmapped) for all other characters.
#[must_use]
pub fn substitute_tabular_numerals(font: &TrueTypeFont<'_>, text: &str) -> Vec<GlyphId> {
    let gsub = font.font_ref().gsub().ok();
    let num_glyphs = font.num_glyphs();
    let mut out = Vec::with_capacity(text.len());

    for ch in text.chars() {
        let base_gid = font.glyph_id(ch).map_or(GlyphId::NOTDEF, GlyphId::from);
        if ch.is_ascii_digit()
            && base_gid != GlyphId::NOTDEF
            && let Some(ref table) = gsub
            && let Some(tab_gid) = substitute_single_in_gsub(table, num_glyphs, TAG_TNUM, base_gid)
        {
            out.push(tab_gid);
        } else {
            out.push(base_gid);
        }
    }
    out
}

/// Maximum `GSUB` feature/lookup/subtable traversal steps per substitution probe (`CB-1271`).
const MAX_GSUB_PROBE_STEPS: usize = 4096;

fn substitute_single_in_gsub(gsub: &Gsub<'_>, num_glyphs: u16, feature: Tag, gid: GlyphId) -> Option<GlyphId> {
    let feature_list = gsub.feature_list().ok()?;
    let lookup_list = gsub.lookup_list().ok()?;
    let lookups = lookup_list.lookups();
    let feat_data = feature_list.offset_data();
    let mut steps = 0_usize;

    for rec in feature_list.feature_records() {
        steps += 1;
        if steps > MAX_GSUB_PROBE_STEPS {
            return None;
        }
        if rec.feature_tag() != feature {
            continue;
        }
        let Ok(feat) = rec.feature(feat_data) else {
            continue;
        };
        for lookup_idx in feat.lookup_list_indices() {
            steps += 1;
            if steps > MAX_GSUB_PROBE_STEPS {
                return None;
            }
            let Ok(lookup) = lookups.get(usize::from(lookup_idx.get())) else {
                continue;
            };
            if let Some(sub) = apply_lookup(&lookup, gid, num_glyphs, &mut steps) {
                return Some(sub);
            }
            if steps > MAX_GSUB_PROBE_STEPS {
                return None;
            }
        }
    }
    None
}

fn apply_lookup(lookup: &SubstitutionLookup<'_>, gid: GlyphId, num_glyphs: u16, steps: &mut usize) -> Option<GlyphId> {
    match lookup {
        SubstitutionLookup::Single(single_lookup) => {
            for subtable in single_lookup.subtables().iter().flatten() {
                *steps += 1;
                if *steps > MAX_GSUB_PROBE_STEPS {
                    return None;
                }
                if let Some(sub) = apply_single_subst(&subtable, gid, num_glyphs) {
                    return Some(sub);
                }
            }
            None
        }
        SubstitutionLookup::Extension(ext_lookup) => {
            for ext in ext_lookup.subtables().iter().flatten() {
                *steps += 1;
                if *steps > MAX_GSUB_PROBE_STEPS {
                    return None;
                }
                if let ExtensionSubtable::Single(single_ext) = ext
                    && let Ok(subtable) = single_ext.extension()
                    && let Some(sub) = apply_single_subst(&subtable, gid, num_glyphs)
                {
                    return Some(sub);
                }
            }
            None
        }
        _ => None,
    }
}

fn apply_single_subst(subtable: &SingleSubst<'_>, gid: GlyphId, num_glyphs: u16) -> Option<GlyphId> {
    match subtable {
        SingleSubst::Format1(f1) => {
            let cov = f1.coverage().ok()?;
            let _ = cov.get(gid)?;
            let base = u16::try_from(gid.to_u32()).ok()?;
            let sub_u16 = base.wrapping_add_signed(f1.delta_glyph_id());
            (sub_u16 != 0 && sub_u16 < num_glyphs).then(|| GlyphId::from(sub_u16))
        }
        SingleSubst::Format2(f2) => {
            let cov = f2.coverage().ok()?;
            let cov_idx = usize::try_from(cov.get(gid)?).ok()?;
            let sub_u16 = f2.substitute_glyph_ids().get(cov_idx)?.get().to_u16();
            (sub_u16 != 0 && sub_u16 < num_glyphs).then(|| GlyphId::from(sub_u16))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metrics::build_minimal_truetype_font;

    fn push_u16(buf: &mut Vec<u8>, v: u16) {
        buf.extend_from_slice(&v.to_be_bytes());
    }

    fn push_i16(buf: &mut Vec<u8>, v: i16) {
        buf.extend_from_slice(&v.to_be_bytes());
    }

    fn push_u32(buf: &mut Vec<u8>, v: u32) {
        buf.extend_from_slice(&v.to_be_bytes());
    }

    /// Rebuild an SFNT binary from `base_sfnt`, optionally removing a table tag and/or
    /// inserting/replacing table payloads.
    fn rebuild_sfnt(base_sfnt: &[u8], remove_tag: Option<[u8; 4]>, overrides: &[([u8; 4], Vec<u8>)]) -> Vec<u8> {
        let num_tables = usize::from(u16::from_be_bytes([base_sfnt[4], base_sfnt[5]]));
        let mut tables: Vec<([u8; 4], Vec<u8>)> = Vec::new();
        for i in 0..num_tables {
            let rec = 12 + i * 16;
            let tag = [base_sfnt[rec], base_sfnt[rec + 1], base_sfnt[rec + 2], base_sfnt[rec + 3]];
            if remove_tag == Some(tag) || overrides.iter().any(|(ot, _)| *ot == tag) {
                continue;
            }
            let off = u32::from_be_bytes([base_sfnt[rec + 8], base_sfnt[rec + 9], base_sfnt[rec + 10], base_sfnt[rec + 11]]) as usize;
            let len = u32::from_be_bytes([base_sfnt[rec + 12], base_sfnt[rec + 13], base_sfnt[rec + 14], base_sfnt[rec + 15]]) as usize;
            tables.push((tag, base_sfnt[off..off + len].to_vec()));
        }
        for (tag, data) in overrides {
            tables.push((*tag, data.clone()));
        }
        tables.sort_by_key(|(t, _)| *t);

        let count = tables.len() as u16;
        let max_pow2 = 1u16 << (15u32.saturating_sub(count.leading_zeros()));
        let search_range = max_pow2 * 16;
        let entry_selector = max_pow2.trailing_zeros() as u16;
        let range_shift = count * 16 - search_range;

        let dir_size = 12 + tables.len() * 16;
        let mut out = Vec::new();
        push_u32(&mut out, 0x0001_0000);
        push_u16(&mut out, count);
        push_u16(&mut out, search_range);
        push_u16(&mut out, entry_selector);
        push_u16(&mut out, range_shift);

        let mut cur_off = dir_size;
        for (tag, data) in &tables {
            out.extend_from_slice(tag);
            push_u32(&mut out, 0); // checksum (not checked by read-fonts)
            push_u32(&mut out, cur_off as u32);
            push_u32(&mut out, data.len() as u32);
            cur_off += (data.len() + 3) & !3;
        }
        for (_, data) in &tables {
            out.extend_from_slice(data);
            while !out.len().is_multiple_of(4) {
                out.push(0);
            }
        }
        out
    }

    /// Build a valid GSUB v1.0 table with three features:
    /// - `subs` (Lookup 0): SingleSubst Format 2 mapping `'0'` -> gid 180, `'5'` -> gid 185
    /// - `sups` (Lookup 1): SingleSubst Format 2 mapping `'3'` -> gid 190 (note: `'-'` NOT covered)
    /// - `tnum` (Lookup 2): LookupType 7 Extension -> SingleSubst Format 1 with delta `+100` for `'0'..='9'`
    fn build_test_gsub(font: &TrueTypeFont<'_>) -> Vec<u8> {
        let gid_0 = font.glyph_id('0').expect("gid 0");
        let gid_3 = font.glyph_id('3').expect("gid 3");
        let gid_5 = font.glyph_id('5').expect("gid 5");
        let gid_9 = font.glyph_id('9').expect("gid 9");

        // Subtable 0 (subs): SingleSubst Format 2: coverage [gid_0, gid_5] -> [180, 185]
        let mut st0 = Vec::new();
        push_u16(&mut st0, 2); // format 2
        push_u16(&mut st0, 10); // coverageOffset (header 6 + 2*2)
        push_u16(&mut st0, 2); // glyphCount
        push_u16(&mut st0, 180);
        push_u16(&mut st0, 185);
        // Coverage Format 1: [gid_0, gid_5]
        push_u16(&mut st0, 1);
        push_u16(&mut st0, 2);
        push_u16(&mut st0, gid_0);
        push_u16(&mut st0, gid_5);

        // Subtable 1 (sups): SingleSubst Format 2: coverage [gid_3] -> [190]
        let mut st1 = Vec::new();
        push_u16(&mut st1, 2); // format 2
        push_u16(&mut st1, 8); // coverageOffset (header 6 + 1*2)
        push_u16(&mut st1, 1); // glyphCount
        push_u16(&mut st1, 190);
        // Coverage Format 1: [gid_3]
        push_u16(&mut st1, 1);
        push_u16(&mut st1, 1);
        push_u16(&mut st1, gid_3);

        // Subtable 2 (tnum): Extension Format 1 -> SingleSubst Format 1 (delta +100) for gid_0..=gid_9
        let mut st2 = Vec::new();
        push_u16(&mut st2, 1); // Extension substFormat = 1
        push_u16(&mut st2, 1); // extensionLookupType = 1 (Single)
        push_u32(&mut st2, 8); // extensionOffset = 8 (immediately follows)
        // SingleSubst Format 1:
        push_u16(&mut st2, 1); // format 1
        push_u16(&mut st2, 6); // coverageOffset
        push_i16(&mut st2, 100); // deltaGlyphID = +100
        // Coverage Format 2 (range): gid_0..=gid_9, startCoverageIndex = 0
        push_u16(&mut st2, 2);
        push_u16(&mut st2, 1); // rangeCount
        push_u16(&mut st2, gid_0);
        push_u16(&mut st2, gid_9);
        push_u16(&mut st2, 0);

        let build_lookup = |lookup_type: u16, subtable: &[u8]| -> Vec<u8> {
            let mut l = Vec::new();
            push_u16(&mut l, lookup_type);
            push_u16(&mut l, 0); // lookupFlag
            push_u16(&mut l, 1); // subTableCount
            push_u16(&mut l, 8); // subtableOffsets[0]
            l.extend_from_slice(subtable);
            l
        };
        let l0 = build_lookup(1, &st0);
        let l1 = build_lookup(1, &st1);
        let l2 = build_lookup(7, &st2);

        // LookupList: count=3, offsets[3] (2 + 6 = 8 bytes header)
        let mut lookup_list = Vec::new();
        push_u16(&mut lookup_list, 3);
        let l0_off = 8u16;
        let l1_off = l0_off + l0.len() as u16;
        let l2_off = l1_off + l1.len() as u16;
        push_u16(&mut lookup_list, l0_off);
        push_u16(&mut lookup_list, l1_off);
        push_u16(&mut lookup_list, l2_off);
        lookup_list.extend_from_slice(&l0);
        lookup_list.extend_from_slice(&l1);
        lookup_list.extend_from_slice(&l2);

        // FeatureList: 3 features sorted by tag: subs (0), sups (1), tnum (2)
        // Header: count(2) + 3 * FeatureRecord(6) = 20 bytes
        let mut feature_list = Vec::new();
        push_u16(&mut feature_list, 3);
        let f_tags: [([u8; 4], u16); 3] = [(*b"subs", 0), (*b"sups", 1), (*b"tnum", 2)];
        for (i, (tag, _)) in f_tags.iter().enumerate() {
            feature_list.extend_from_slice(tag);
            push_u16(&mut feature_list, 20 + (i as u16) * 6);
        }
        for (_, lookup_idx) in f_tags {
            push_u16(&mut feature_list, 0); // featureParamsOffset
            push_u16(&mut feature_list, 1); // lookupIndexCount
            push_u16(&mut feature_list, lookup_idx);
        }

        // Minimal empty ScriptList (2 bytes: scriptCount = 0)
        let script_list = vec![0u8, 0u8];

        // GSUB v1.0 header: major(2) + minor(2) + scriptListOff(2) + featureListOff(2) + lookupListOff(2) = 10 bytes
        let script_off = 10u16;
        let feature_off = script_off + script_list.len() as u16;
        let lookup_off = feature_off + feature_list.len() as u16;

        let mut gsub = Vec::new();
        push_u16(&mut gsub, 1); // majorVersion
        push_u16(&mut gsub, 0); // minorVersion
        push_u16(&mut gsub, script_off);
        push_u16(&mut gsub, feature_off);
        push_u16(&mut gsub, lookup_off);
        gsub.extend_from_slice(&script_list);
        gsub.extend_from_slice(&feature_list);
        gsub.extend_from_slice(&lookup_list);
        gsub
    }

    #[test]
    fn os2_script_metrics_normalize_and_fallback_cleanly() {
        let minimal = build_minimal_truetype_font();
        let font = TrueTypeFont::parse(&minimal).expect("parse minimal font");
        let sm = font.script_metrics();
        // build_minimal_truetype_font writes 1000 upem, sub(650, 600, off=140), sup(650, 600, off=480)
        assert!((sm.subscript_x_size_em - 0.65).abs() < 1e-9);
        assert!((sm.subscript_y_size_em - 0.60).abs() < 1e-9);
        assert!((sm.subscript_y_offset_em - (-0.14)).abs() < 1e-9);
        assert!((sm.superscript_x_size_em - 0.65).abs() < 1e-9);
        assert!((sm.superscript_y_size_em - 0.60).abs() < 1e-9);
        assert!((sm.superscript_y_offset_em - 0.48).abs() < 1e-9);

        // Header round-trip preserves script metrics.
        let rebuilt_from_header = TrueTypeFont::from_font_ref_with_header(font.font_ref().clone(), font.header(), font.cache_id());
        assert_eq!(rebuilt_from_header.script_metrics(), sm);

        // Missing OS/2 falls back to 0.6em scale and -0.2em/+0.5em offsets.
        let no_os2 = rebuild_sfnt(&minimal, Some(*b"OS/2"), &[]);
        let font_no_os2 = TrueTypeFont::parse(&no_os2).expect("parse font without OS/2");
        assert_eq!(font_no_os2.script_metrics(), ScriptMetrics::default());

        // Non-positive OS/2 values fall back per field cleanly.
        let mut zero_os2 = vec![0u8; 96];
        zero_os2[0..2].copy_from_slice(&4u16.to_be_bytes());
        // Set negative ySubscriptYOffset (-50) and zero sizes; leave ySuperscriptYOffset = 420.
        zero_os2[16..18].copy_from_slice(&(-50i16).to_be_bytes());
        zero_os2[24..26].copy_from_slice(&420i16.to_be_bytes());
        let patched = rebuild_sfnt(&minimal, None, &[(*b"OS/2", zero_os2)]);
        let font_patched = TrueTypeFont::parse(&patched).expect("parse patched OS/2");
        let sm_patched = font_patched.script_metrics();
        assert!((sm_patched.subscript_x_size_em - 0.6).abs() < 1e-9);
        assert!((sm_patched.subscript_y_size_em - 0.6).abs() < 1e-9);
        assert!((sm_patched.subscript_y_offset_em - (-0.2)).abs() < 1e-9);
        assert!((sm_patched.superscript_x_size_em - 0.6).abs() < 1e-9);
        assert!((sm_patched.superscript_y_size_em - 0.6).abs() < 1e-9);
        assert!((sm_patched.superscript_y_offset_em - 0.42).abs() < 1e-9);
    }

    #[test]
    fn gsub_single_substitution_and_all_or_nothing_script_resolution() {
        let minimal = build_minimal_truetype_font();
        let base_font = TrueTypeFont::parse(&minimal).expect("parse base font");
        let gsub_bytes = build_test_gsub(&base_font);
        let with_gsub = rebuild_sfnt(&minimal, None, &[(*b"GSUB", gsub_bytes)]);
        let font = TrueTypeFont::parse(&with_gsub).expect("parse font with GSUB");

        let gid_0 = GlyphId::from(font.glyph_id('0').expect("gid 0"));
        let gid_3 = GlyphId::from(font.glyph_id('3').expect("gid 3"));
        let gid_5 = GlyphId::from(font.glyph_id('5').expect("gid 5"));
        let gid_a = GlyphId::from(font.glyph_id('a').expect("gid a"));

        // Direct single substitution: Format 2 (subs/sups) and Extension + Format 1 (tnum)
        assert_eq!(substitute_single(&font, TAG_SUBS, gid_0), Some(GlyphId::from(180u16)));
        assert_eq!(substitute_single(&font, TAG_SUBS, gid_5), Some(GlyphId::from(185u16)));
        assert_eq!(substitute_single(&font, TAG_SUBS, gid_a), None);
        assert_eq!(substitute_single(&font, TAG_SUPS, gid_3), Some(GlyphId::from(190u16)));
        assert_eq!(substitute_single(&font, TAG_TNUM, gid_0), Some(GlyphId::from(gid_0.to_u32() + 100)));
        assert_eq!(substitute_single(&font, Tag::new(b"liga"), gid_0), None);
        assert_eq!(substitute_single(&font, TAG_SUBS, GlyphId::NOTDEF), None);

        // Font without GSUB returns None / Synthesize
        assert_eq!(substitute_single(&base_font, TAG_SUBS, gid_0), None);
        assert_eq!(resolve_script_run(&base_font, "50", TAG_SUBS), ScriptRunResolution::Synthesize(base_font.script_metrics()));

        // All-or-nothing script run: 100% covered -> Native
        assert_eq!(resolve_script_run(&font, "50", TAG_SUBS), ScriptRunResolution::Native(vec![GlyphId::from(185u16), GlyphId::from(180u16)]));
        // Whitespace preserved in Native run
        let ws_gid = GlyphId::from(font.glyph_id(' ').expect("gid space"));
        assert_eq!(
            resolve_script_run(&font, "5 0", TAG_SUBS),
            ScriptRunResolution::Native(vec![GlyphId::from(185u16), ws_gid, GlyphId::from(180u16)])
        );

        // Mixed run `10^-3` (superscript "-3"): `3` is covered but `-` is NOT -> Synthesize
        assert_eq!(resolve_script_run(&font, "-3", TAG_SUPS), ScriptRunResolution::Synthesize(font.script_metrics()));
        // Mixed run "5a": `5` is covered but `a` is NOT -> Synthesize
        assert_eq!(resolve_script_run(&font, "5a", TAG_SUBS), ScriptRunResolution::Synthesize(font.script_metrics()));
        // Empty and whitespace-only runs -> Synthesize
        assert_eq!(resolve_script_run(&font, "", TAG_SUBS), ScriptRunResolution::Synthesize(font.script_metrics()));
        assert_eq!(resolve_script_run(&font, "   ", TAG_SUBS), ScriptRunResolution::Synthesize(font.script_metrics()));
    }

    #[test]
    fn tabular_numerals_substitutes_digits_and_preserves_other_glyphs() {
        let minimal = build_minimal_truetype_font();
        let base_font = TrueTypeFont::parse(&minimal).expect("parse base font");
        let gsub_bytes = build_test_gsub(&base_font);
        let with_gsub = rebuild_sfnt(&minimal, None, &[(*b"GSUB", gsub_bytes)]);
        let font = TrueTypeFont::parse(&with_gsub).expect("parse font with GSUB");

        let g_minus = GlyphId::from(font.glyph_id('-').expect("gid -"));
        let g_1 = GlyphId::from(font.glyph_id('1').expect("gid 1"));
        let g_dot = GlyphId::from(font.glyph_id('.').expect("gid ."));
        let g_5 = GlyphId::from(font.glyph_id('5').expect("gid 5"));
        let g_0 = GlyphId::from(font.glyph_id('0').expect("gid 0"));

        let tabular = substitute_tabular_numerals(&font, "-1.50");
        assert_eq!(
            tabular,
            vec![g_minus, GlyphId::from(g_1.to_u32() + 100), g_dot, GlyphId::from(g_5.to_u32() + 100), GlyphId::from(g_0.to_u32() + 100),]
        );

        // Without GSUB, original glyph IDs are preserved.
        let fallback = substitute_tabular_numerals(&base_font, "-1.50");
        assert_eq!(fallback, vec![g_minus, g_1, g_dot, g_5, g_0]);
    }
}
