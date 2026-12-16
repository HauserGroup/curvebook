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
