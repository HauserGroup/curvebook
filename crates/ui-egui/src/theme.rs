//! Re-exported pure UI theme derivation from [`curvebook_ui_kit::theme`] plus [`FontBook`].

pub use curvebook_ui_kit::theme::{
    BundledFontEntry, DerivedUiPalette, FontDiagnostics, ThemeSeeds, UiThemeMode, UiThemeSpec, WCAG_AA_TEXT_MIN_RATIO, WCAG_AA_UI_MIN_RATIO,
    WCAG_AAA_TEXT_MIN_RATIO, bundled_font_entries, font_diagnostics, install_fonts, wcag_contrast_ratio,
};

pub use crate::font_book::FontBook;

#[cfg(test)]
mod tests {
    #[test]
    fn font_book_loads_ttc_collections_without_panicking_or_duplicating_blobs() {
        let sfnt = curvebook_text::build_minimal_truetype_font();
        let num_tables = u16::from_be_bytes([sfnt[4], sfnt[5]]) as usize;
        let header_len = 12 + 4 * 2; // 'ttcf'(4) + ver(4) + count(4) + 2 offsets(8)
        let face0_off = header_len;
        let face1_off = header_len + sfnt.len();

        let shift_sfnt = |base_off: usize| -> Vec<u8> {
            let mut copy = sfnt.clone();
            for t in 0..num_tables {
                let off_pos = 12 + t * 16 + 8;
                let orig = u32::from_be_bytes([copy[off_pos], copy[off_pos + 1], copy[off_pos + 2], copy[off_pos + 3]]);
                let shifted = orig + (base_off as u32);
                copy[off_pos..off_pos + 4].copy_from_slice(&shifted.to_be_bytes());
            }
            copy
        };

        let mut ttc = Vec::new();
        ttc.extend_from_slice(b"ttcf");
        ttc.extend_from_slice(&0x0001_0000_u32.to_be_bytes());
        ttc.extend_from_slice(&2_u32.to_be_bytes());
        ttc.extend_from_slice(&(face0_off as u32).to_be_bytes());
        ttc.extend_from_slice(&(face1_off as u32).to_be_bytes());
        ttc.extend_from_slice(&shift_sfnt(face0_off));
        ttc.extend_from_slice(&shift_sfnt(face1_off));

        let mut book = super::FontBook::with_embedded_fallback();
        let fp_before = book.fingerprint();
        let loaded = book.prepend_font_bytes("synthetic/NotoSansCJK-Regular.ttc", ttc);
        assert_eq!(loaded, 2);
        assert_eq!(book.face_names()[0], "synthetic/NotoSansCJK-Regular.ttc");
        assert_eq!(book.face_names()[1], "synthetic/NotoSansCJK-Regular.ttc#1");
        assert!(book.parsed_face(0).is_some());
        assert!(book.parsed_face(1).is_some());
        assert!(book.parsed_faces().len() >= 3);
        assert_ne!(book.fingerprint(), fp_before);
    }
}
