use read_fonts::FontData;
use read_fonts::FontRead;
use read_fonts::tables::cmap::{Cmap4, Cmap12};

use super::{TrueTypeFontInfo, validate_cmap4, validate_cmap12};

fn make_cmap4_header(seg_count_x2: u16) -> Vec<u8> {
    let mut buf = Vec::new();
    buf.extend_from_slice(&4u16.to_be_bytes()); // format
    buf.extend_from_slice(&16u16.to_be_bytes()); // length
    buf.extend_from_slice(&0u16.to_be_bytes()); // language
    buf.extend_from_slice(&seg_count_x2.to_be_bytes()); // segCountX2
    buf.extend_from_slice(&2u16.to_be_bytes()); // searchRange
    buf.extend_from_slice(&0u16.to_be_bytes()); // entrySelector
    buf.extend_from_slice(&0u16.to_be_bytes()); // rangeShift
    buf
}

fn make_valid_cmap4_single_segment() -> Vec<u8> {
    let mut buf = make_cmap4_header(2);
    // Patch length = 14 + 2 (end) + 2 (pad) + 2 (start) + 2 (delta) + 2 (rangeOffset) = 24
    buf[2..4].copy_from_slice(&24u16.to_be_bytes());
    buf.extend_from_slice(&0xFFFFu16.to_be_bytes()); // endCode[0]
    buf.extend_from_slice(&0u16.to_be_bytes()); // reservedPad
    buf.extend_from_slice(&0xFFFFu16.to_be_bytes()); // startCode[0]
    buf.extend_from_slice(&1u16.to_be_bytes()); // idDelta[0]
    buf.extend_from_slice(&0u16.to_be_bytes()); // idRangeOffset[0]
    buf
}

fn make_cmap12_bytes(num_groups: u32, actual_groups: u32) -> Vec<u8> {
    let total_len = 16u32 + actual_groups * 12;
    let mut buf = Vec::with_capacity(total_len as usize);
    buf.extend_from_slice(&12u16.to_be_bytes()); // format
    buf.extend_from_slice(&0u16.to_be_bytes()); // reserved
    buf.extend_from_slice(&total_len.to_be_bytes()); // length
    buf.extend_from_slice(&0u32.to_be_bytes()); // language
    buf.extend_from_slice(&num_groups.to_be_bytes()); // numGroups
    for i in 0..actual_groups {
        let cp = 0x0041 + i;
        buf.extend_from_slice(&cp.to_be_bytes()); // startCharCode
        buf.extend_from_slice(&cp.to_be_bytes()); // endCharCode
        buf.extend_from_slice(&(1 + i).to_be_bytes()); // startGlyphID
    }
    buf
}

fn minimal_font_info(fs_type: u16) -> TrueTypeFontInfo {
    TrueTypeFontInfo {
        postscript_name: String::from("TestFont-Regular"),
        family_name: String::from("TestFont"),
        units_per_em: 1000,
        ascender_1000: 800,
        descender_1000: -200,
        cap_height_1000: 700,
        italic_angle: 0.0,
        flags: 0,
        stem_v: 80,
        bbox_1000: [0, -200, 600, 800],
        widths_1000: vec![500; 224],
        cmap_basic: Vec::new(),
        fs_type,
    }
}

#[test]
fn validate_cmap4_rejects_invalid_seg_count_and_truncated_segments() {
    let valid_bytes = make_valid_cmap4_single_segment();
    let valid = Cmap4::read(FontData::new(&valid_bytes)).expect("parse valid cmap4");
    assert!(validate_cmap4(&valid).is_ok());

    let mut zero_seg_bytes = make_cmap4_header(0);
    zero_seg_bytes.extend_from_slice(&0u16.to_be_bytes()); // reservedPad (MIN_SIZE = 16)
    let zero_seg = Cmap4::read(FontData::new(&zero_seg_bytes)).expect("parse zero-seg cmap4 header");
    assert!(validate_cmap4(&zero_seg).is_err());

    let mut odd_seg_bytes = make_valid_cmap4_single_segment();
    odd_seg_bytes[6..8].copy_from_slice(&3u16.to_be_bytes());
    let odd_seg = Cmap4::read(FontData::new(&odd_seg_bytes)).expect("parse odd segCountX2 cmap4");
    assert!(validate_cmap4(&odd_seg).is_err());

    // Header claims segCountX2 = 4 (2 segments), buffer has endCode[2] + reservedPad only,
    // so startCode/idDelta/idRangeOffset are truncated.
    let mut truncated_bytes = make_cmap4_header(4);
    truncated_bytes[2..4].copy_from_slice(&20u16.to_be_bytes());
    truncated_bytes.extend_from_slice(&0x0041u16.to_be_bytes());
    truncated_bytes.extend_from_slice(&0xFFFFu16.to_be_bytes());
    truncated_bytes.extend_from_slice(&0u16.to_be_bytes()); // reservedPad
    let truncated = Cmap4::read(FontData::new(&truncated_bytes)).expect("parse truncated cmap4 header");
    assert!(validate_cmap4(&truncated).is_err());
}

#[test]
fn validate_cmap12_rejects_truncated_groups_and_accepts_complete() {
    let valid_bytes = make_cmap12_bytes(1, 1);
    let valid = Cmap12::read(FontData::new(&valid_bytes)).expect("parse valid cmap12");
    assert!(validate_cmap12(&valid).is_ok());

    let truncated_bytes = make_cmap12_bytes(2, 0);
    let truncated = Cmap12::read(FontData::new(&truncated_bytes)).expect("parse truncated cmap12 header");
    assert!(validate_cmap12(&truncated).is_err());
}

#[test]
fn truetype_font_info_allows_document_embedding_respects_fs_type_bits() {
    assert!(minimal_font_info(0x0000).allows_document_embedding());
    assert!(minimal_font_info(0x0004).allows_document_embedding());
    assert!(minimal_font_info(0x0008).allows_document_embedding());
    assert!(minimal_font_info(0x0006).allows_document_embedding());
    assert!(!minimal_font_info(0x0002).allows_document_embedding());
    assert!(!minimal_font_info(0x0200).allows_document_embedding());
    assert!(!minimal_font_info(0x0204).allows_document_embedding());
}

fn sfnt_table_checksum(payload: &[u8]) -> u32 {
    let mut sum = 0u32;
    for chunk in payload.chunks(4) {
        let mut word = [0u8; 4];
        if let Some(dst) = word.get_mut(..chunk.len()) {
            dst.copy_from_slice(chunk);
        }
        sum = sum.wrapping_add(u32::from_be_bytes(word));
    }
    sum
}

/// Rebuild `base` SFNT with table `from` renamed to `to` (or dropped when `to` is `None`),
/// re-sorting the table directory and recomputing every table checksum and `head.checkSumAdjustment`.
fn rewrite_sfnt_table_tag(base: &[u8], from: [u8; 4], to: Option<[u8; 4]>) -> Vec<u8> {
    let num_tables = usize::from(u16::from_be_bytes([base.get(4).copied().unwrap_or(0), base.get(5).copied().unwrap_or(0)]));
    let mut tables: std::collections::BTreeMap<[u8; 4], Vec<u8>> = std::collections::BTreeMap::new();
    for idx in 0..num_tables {
        let rec = 12 + idx * 16;
        let Some(entry) = base.get(rec..rec + 16) else {
            break;
        };
        let tag = [entry[0], entry[1], entry[2], entry[3]];
        let off = u32::from_be_bytes([entry[8], entry[9], entry[10], entry[11]]) as usize;
        let len = u32::from_be_bytes([entry[12], entry[13], entry[14], entry[15]]) as usize;
        if let Some(payload) = base.get(off..off + len) {
            if tag == from {
                if let Some(new_tag) = to {
                    tables.insert(new_tag, payload.to_vec());
                }
            } else {
                tables.insert(tag, payload.to_vec());
            }
        }
    }
    if let Some(head) = tables.get_mut(b"head")
        && let Some(adj) = head.get_mut(8..12)
    {
        adj.copy_from_slice(&0u32.to_be_bytes());
    }
    let n = u16::try_from(tables.len()).expect("table count fits u16");
    let mut search_range = 16u16;
    let mut entry_selector = 0u16;
    while search_range * 2 <= n * 16 {
        search_range *= 2;
        entry_selector += 1;
    }
    let range_shift = n * 16 - search_range;
    let mut out = Vec::new();
    out.extend_from_slice(&[0x00, 0x01, 0x00, 0x00]);
    out.extend_from_slice(&n.to_be_bytes());
    out.extend_from_slice(&search_range.to_be_bytes());
    out.extend_from_slice(&entry_selector.to_be_bytes());
    out.extend_from_slice(&range_shift.to_be_bytes());

    let mut offset = 12 + tables.len() * 16;
    let mut head_offset = None;
    for (tag, payload) in &tables {
        if tag == b"head" {
            head_offset = Some(offset);
        }
        let sum = sfnt_table_checksum(payload);
        out.extend_from_slice(tag);
        out.extend_from_slice(&sum.to_be_bytes());
        out.extend_from_slice(&u32::try_from(offset).expect("offset fits u32").to_be_bytes());
        out.extend_from_slice(&u32::try_from(payload.len()).expect("len fits u32").to_be_bytes());
        offset += (payload.len() + 3) & !3;
    }
    for payload in tables.values() {
        out.extend_from_slice(payload);
        while !out.len().is_multiple_of(4) {
            out.push(0);
        }
    }
    if let Some(h_off) = head_offset {
        let total = sfnt_table_checksum(&out);
        let adj = 0xB1B0_AFBAu32.wrapping_sub(total);
        if let Some(dst) = out.get_mut(h_off + 8..h_off + 12) {
            dst.copy_from_slice(&adj.to_be_bytes());
        }
    }
    out
}

fn pack_ttc(faces: &[Vec<u8>]) -> Vec<u8> {
    let header_len = 12 + faces.len() * 4;
    let mut offsets = Vec::with_capacity(faces.len());
    let mut cursor = header_len;
    for face in faces {
        offsets.push(cursor);
        cursor += face.len();
    }
    let mut ttc = Vec::with_capacity(cursor);
    ttc.extend_from_slice(b"ttcf");
    ttc.extend_from_slice(&0x0001_0000u32.to_be_bytes());
    ttc.extend_from_slice(&u32::try_from(faces.len()).expect("face count").to_be_bytes());
    for &off in &offsets {
        ttc.extend_from_slice(&u32::try_from(off).expect("face offset").to_be_bytes());
    }
    for (face, &base) in faces.iter().zip(&offsets) {
        let mut shifted = face.clone();
        let num_tables = usize::from(u16::from_be_bytes([shifted.get(4).copied().unwrap_or(0), shifted.get(5).copied().unwrap_or(0)]));
        for idx in 0..num_tables {
            let off_pos = 12 + idx * 16 + 8;
            if let Some(slice) = shifted.get_mut(off_pos..off_pos + 4) {
                let raw = u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]) as usize;
                let new_off = u32::try_from(raw + base).expect("shifted offset");
                slice.copy_from_slice(&new_off.to_be_bytes());
            }
        }
        ttc.extend_from_slice(&shifted);
    }
    ttc
}

#[test]
fn vector_outline_detection_rejects_hvgl_and_bitmap_only_faces_and_handles_ttc() {
    use super::{font_ref_has_vector_outlines, sfnt_face_has_vector_outlines};
    use crate::metrics::build_minimal_truetype_font;

    let valid_glyf = build_minimal_truetype_font();
    let valid_ref = read_fonts::FontRef::new(&valid_glyf).expect("parse valid minimal TTF");
    assert!(font_ref_has_vector_outlines(&valid_ref));
    assert!(sfnt_face_has_vector_outlines(&valid_glyf, 0));
    assert!(!sfnt_face_has_vector_outlines(&valid_glyf, 1), "non-zero index on single SFNT must be rejected");

    // Renaming `glyf` -> `hvgl` (as in macOS 15+/26+ PingFang) or bitmap-only tables must be rejected.
    let hvgl_only = rewrite_sfnt_table_tag(&valid_glyf, *b"glyf", Some(*b"hvgl"));
    let hvgl_ref = read_fonts::FontRef::new(&hvgl_only).expect("parse hvgl-only SFNT");
    assert!(!font_ref_has_vector_outlines(&hvgl_ref));
    assert!(!sfnt_face_has_vector_outlines(&hvgl_only, 0));

    let cbdt_only = rewrite_sfnt_table_tag(&valid_glyf, *b"glyf", Some(*b"CBDT"));
    assert!(!sfnt_face_has_vector_outlines(&cbdt_only, 0));

    let sbix_only = rewrite_sfnt_table_tag(&valid_glyf, *b"glyf", Some(*b"sbix"));
    assert!(!sfnt_face_has_vector_outlines(&sbix_only, 0));

    // `glyf` without `loca` or `loca` without `glyf` must be rejected.
    let glyf_without_loca = rewrite_sfnt_table_tag(&valid_glyf, *b"loca", None);
    assert!(!sfnt_face_has_vector_outlines(&glyf_without_loca, 0));
    let loca_without_glyf = rewrite_sfnt_table_tag(&valid_glyf, *b"glyf", None);
    assert!(!sfnt_face_has_vector_outlines(&loca_without_glyf, 0));

    // `CFF `, `CFF2`, and `VARC` outline tables are accepted even without `glyf`.
    for tag in [*b"CFF ", *b"CFF2", *b"VARC"] {
        let renamed = rewrite_sfnt_table_tag(&valid_glyf, *b"glyf", Some(tag));
        assert!(sfnt_face_has_vector_outlines(&renamed, 0), "expected outline table {:?} to be accepted", tag);
    }

    // TTC collection containing [hvgl-only face, valid glyf face]: face 0 rejected, face 1 accepted, OOB rejected.
    let ttc = pack_ttc(&[hvgl_only, valid_glyf]);
    assert!(!sfnt_face_has_vector_outlines(&ttc, 0));
    assert!(sfnt_face_has_vector_outlines(&ttc, 1));
    assert!(!sfnt_face_has_vector_outlines(&ttc, 2));

    // Truncated / malformed bytes never panic.
    assert!(!sfnt_face_has_vector_outlines(&[], 0));
    assert!(!sfnt_face_has_vector_outlines(b"not-a-font", 0));
}
