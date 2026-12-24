//! Integration tests for `ExportTypography`, fallback event tracking, and Core-14 metric
//! compatibility (`R32.1`).

use curvebook_text::metrics::{build_symbol_fallback_truetype_font, core14_advance_em};
use curvebook_text::{
    EXPORT_FONTS, ExportFallbackEvent, ExportTypography, FontFallbackSource, RichSpan, RichText, SpanSlope, SpanWeight, SystemFontSet, TextError,
    char_advance_pt_with_typography, measure_text_pt_with_typography, outline_rich_text_with_typography,
};

use super::sfnt_fixture::{
    assemble_sfnt, build_cmap4_subtable, build_head, build_hhea, build_maxp_v10, build_name_table, build_post_v3, push_i16, push_u16,
    wrap_cmap_subtables,
};

/// Build a synthetic TrueType (`glyf`) font at `1000` unitsPerEm mapping each `(codepoint, advance)`
/// pair (strictly ascending `codepoint`) to a simple 1-triangle glyph.
fn build_custom_width_glyf_font(family: &str, postscript: &str, entries: &[(u16, u16)]) -> Vec<u8> {
    let num_glyphs = u16::try_from(entries.len() + 1).expect("glyph count fits u16");
    let mut hmtx = Vec::with_capacity(usize::from(num_glyphs) * 4);
    push_u16(&mut hmtx, 500);
    push_i16(&mut hmtx, 0);
    for &(_, adv) in entries {
        push_u16(&mut hmtx, adv);
        push_i16(&mut hmtx, 20);
    }

    let mut glyf = Vec::new();
    let mut loca = Vec::with_capacity((usize::from(num_glyphs) + 1) * 2);
    // GID 0 (.notdef): empty glyph
    push_u16(&mut loca, 0);
    for _ in entries {
        push_u16(&mut loca, u16::try_from(glyf.len() / 2).expect("short loca offset"));
        for v in [1i16, 10, 0, 500, 700] {
            push_i16(&mut glyf, v);
        }
        push_u16(&mut glyf, 2); // endPtsOfContours[0]
        push_u16(&mut glyf, 0); // instructionLength
        glyf.extend_from_slice(&[0x37, 0x37, 0x37]);
        glyf.extend_from_slice(&[10, 20, 5]);
        glyf.extend_from_slice(&[10, 0, 25]);
        while !glyf.len().is_multiple_of(4) {
            glyf.push(0);
        }
    }
    push_u16(&mut loca, u16::try_from(glyf.len() / 2).expect("short loca end"));

    let mut segments = Vec::with_capacity(entries.len() + 1);
    for (idx, &(cp, _)) in entries.iter().enumerate() {
        let gid = i32::try_from(idx + 1).expect("gid");
        let delta_u16 = u16::try_from((gid - i32::from(cp)).rem_euclid(65_536)).expect("delta");
        let delta = i16::from_ne_bytes(delta_u16.to_ne_bytes());
        segments.push((cp, cp, delta, 0u16));
    }
    segments.push((0xFFFF, 0xFFFF, 1, 0));

    assemble_sfnt(
        0x0001_0000,
        vec![
            (*b"cmap", wrap_cmap_subtables(&[(3, 1, build_cmap4_subtable(&segments, &[]))])),
            (*b"glyf", glyf),
            (*b"head", build_head(0)),
            (*b"hhea", build_hhea(800, -200, 90, num_glyphs)),
            (*b"hmtx", hmtx),
            (*b"loca", loca),
            (*b"maxp", build_maxp_v10(num_glyphs, 3, 1)),
            (*b"name", build_name_table(family, postscript)),
            (*b"post", build_post_v3()),
        ],
    )
}

#[test]
fn synthetic_sfnt_custom_widths_drive_measure_and_outline_and_symbol_seam() {
    // Distinct synthetic widths: 'A' = 900/1000 em, 'B' = 300/1000 em, 'α' = 950/1000 em.
    let bytes = build_custom_width_glyf_font("CustomExport", "CustomExport-Regular", &[(0x0041, 900), (0x0042, 300), (0x03B1, 950)]);

    let custom = ExportTypography::with_custom_ttf(&bytes).expect("valid synthetic SFNT").without_fallbacks();
    assert!(custom.has_primary_face());
    assert!(custom.is_custom_ttf());

    let from_faces = ExportTypography::from_export_faces(&[("CustomExport-Regular.ttf", &bytes)]).without_fallbacks();
    assert!(from_faces.has_primary_face());
    assert!(!from_faces.is_custom_ttf());

    let rich = RichText::plain("AB");
    for typo in [&custom, &from_faces] {
        let mut measure_fallbacks = Vec::new();
        let metrics = measure_text_pt_with_typography(&rich, 10.0, typo, Some(&mut measure_fallbacks));
        assert!((metrics.width_pt - 12.0).abs() < 1e-9, "expected 9.0 + 3.0 = 12.0 pt, got {}", metrics.width_pt);
        assert!(measure_fallbacks.is_empty(), "covered Latin chars must not record fallbacks: {measure_fallbacks:?}");

        let mut outline_fallbacks = Vec::new();
        let outlines = outline_rich_text_with_typography(&rich, 0.0, 12.0, 10.0, typo, Some(&mut outline_fallbacks));
        assert_eq!(outlines.len(), 2);
        assert!((outlines[0].advance_x_pt - 9.0).abs() < 1e-9, "A advance mismatch: {}", outlines[0].advance_x_pt);
        assert!((outlines[1].advance_x_pt - 3.0).abs() < 1e-9, "B advance mismatch: {}", outlines[1].advance_x_pt);
        assert!((outlines[1].origin_x_pt - 9.0).abs() < 1e-9, "B origin mismatch: {}", outlines[1].origin_x_pt);
        assert!(!outlines[0].commands.is_empty());
        assert!(!outlines[1].commands.is_empty());
        assert!(outline_fallbacks.is_empty(), "covered Latin outlines must not record fallbacks: {outline_fallbacks:?}");

        // Greek/math widths read from the active export font's hmtx table.
        let alpha = RichText::plain("α");
        let alpha_metrics = measure_text_pt_with_typography(&alpha, 10.0, typo, None);
        assert!((alpha_metrics.width_pt - 9.5).abs() < 1e-9);
    }

    // Invalid custom TTF bytes must fail with a typed TextError.
    let err = ExportTypography::with_custom_ttf(&[0, 1, 2, 3]).expect_err("malformed TTF must fail");
    assert!(matches!(err, TextError::InvalidSfnt { .. }));
}

#[test]
fn export_fallback_order_tracks_sources_and_never_uses_curvebook_symbols() {
    let primary_bytes = build_custom_width_glyf_font("PrimaryExport", "PrimaryExport-Regular", &[(0x0041, 650)]);
    let runtime_bytes = build_custom_width_glyf_font("RuntimeFallback", "RuntimeFallback-Regular", &[(0x2713, 700)]);
    let host_bytes = build_custom_width_glyf_font("HostFallback", "HostFallback-Regular", &[(0x0634, 620), (0x4E2D, 1000)]);
    let symbol_fallback_bytes = build_symbol_fallback_truetype_font();

    // Even if `CurveBook Symbols` is injected into runtime or host fallback sets, export must skip it.
    let runtime_set =
        SystemFontSet::from_sfnt_bytes(&[("CurveBook Symbols", &symbol_fallback_bytes), ("RuntimeFallback-Regular.ttf", &runtime_bytes)]);
    let host_set = SystemFontSet::from_host_sfnt_bytes(&[("CurveBook Symbols", &symbol_fallback_bytes), ("HostFallback-Regular.ttf", &host_bytes)]);
    let typo = ExportTypography::from_export_faces(&[("PrimaryExport-Regular.ttf", &primary_bytes)]).with_fallbacks(runtime_set, host_set);

    // 1. Covered character never records a fallback.
    let mut covered_events = Vec::new();
    let _ = measure_text_pt_with_typography(&RichText::plain("AAA"), 10.0, &typo, Some(&mut covered_events));
    let _ = outline_rich_text_with_typography(&RichText::plain("AAA"), 0.0, 10.0, 10.0, &typo, Some(&mut covered_events));
    assert!(covered_events.is_empty(), "covered chars must never fall back: {covered_events:?}");

    // 2. Uncovered chars route through runtime -> host -> cleanroom stroke, skipping CurveBook Symbols.
    //    Note: '∞' (U+221E) IS present in `CurveBook Symbols`, so falling through to
    //    `CleanroomStrokeOutline` proves `CurveBook Symbols` is never used.
    let mixed = RichText::plain("A✓中ش∞");
    let mut events: Vec<ExportFallbackEvent> = Vec::new();
    let outlines = outline_rich_text_with_typography(&mixed, 0.0, 12.0, 10.0, &typo, Some(&mut events));
    assert_eq!(outlines.len(), 5);
    assert!(outlines.iter().all(|g| !g.commands.is_empty()), "every visible glyph must emit contours");

    assert!(
        events.iter().any(|ev| {
            matches!(&ev.source, FontFallbackSource::RuntimeFontsDir { face_name } if face_name == "RuntimeFallback-Regular.ttf")
                && ev.char_count == 1
                && ev.sample_chars == vec!['✓']
        }),
        "expected RuntimeFontsDir fallback for '✓', got: {events:?}"
    );
    assert!(
        events.iter().any(|ev| {
            matches!(&ev.source, FontFallbackSource::HostSystemFont { face_name } if face_name == "HostFallback-Regular.ttf")
                && ev.char_count == 2
                && ev.sample_chars.contains(&'中')
                && ev.sample_chars.contains(&'ش')
        }),
        "expected HostSystemFont fallback for CJK '中' and RTL 'ش', got: {events:?}"
    );
    assert!(
        events.iter().any(|ev| ev.source == FontFallbackSource::CleanroomStrokeOutline && ev.sample_chars.contains(&'∞')),
        "expected CleanroomStrokeOutline fallback for '∞' (never CurveBook Symbols), got: {events:?}"
    );
    for ev in &events {
        match &ev.source {
            FontFallbackSource::RuntimeFontsDir { face_name } | FontFallbackSource::HostSystemFont { face_name } => {
                assert!(!face_name.to_ascii_lowercase().contains("curvebook symbols"), "CurveBook Symbols must never be used in exports: {ev:?}");
            }
            FontFallbackSource::MissingExportFont | FontFallbackSource::CleanroomStrokeOutline | FontFallbackSource::RejectedEmbeddedFont => {}
        }
    }

    // 3. Passing `CurveBook Symbols` directly as a primary export face is also rejected.
    let sym_only = ExportTypography::from_export_faces(&[("CurveBook Symbols", &symbol_fallback_bytes)]).without_fallbacks();
    assert!(!sym_only.has_primary_face(), "CurveBook Symbols must never load as primary export face");
    let mut missing_events = Vec::new();
    let _ = outline_rich_text_with_typography(&RichText::plain("A✓"), 0.0, 12.0, 10.0, &sym_only, Some(&mut missing_events));
    assert!(
        missing_events.iter().any(|ev| ev.source == FontFallbackSource::MissingExportFont && ev.char_count == 2),
        "expected MissingExportFont when no primary export face is loaded: {missing_events:?}"
    );
    assert!(
        missing_events.iter().any(|ev| ev.source == FontFallbackSource::CleanroomStrokeOutline && ev.char_count == 2),
        "expected CleanroomStrokeOutline when fallbacks are disabled: {missing_events:?}"
    );
}

#[test]
fn export_font_style_slots_select_regular_bold_italic_bold_italic() {
    let reg = build_custom_width_glyf_font("ExportSans", "ExportSans-Regular", &[(0x0041, 600)]);
    let bold = build_custom_width_glyf_font("ExportSans", "ExportSans-Bold", &[(0x0041, 700)]);
    let ital = build_custom_width_glyf_font("ExportSans", "ExportSans-Italic", &[(0x0041, 620)]);
    let bi = build_custom_width_glyf_font("ExportSans", "ExportSans-BoldItalic", &[(0x0041, 720)]);

    let typo = ExportTypography::from_export_faces(&[
        ("ExportSans-Regular.ttf", &reg),
        ("ExportSans-Bold.ttf", &bold),
        ("ExportSans-Italic.ttf", &ital),
        ("ExportSans-BoldItalic.ttf", &bi),
    ])
    .without_fallbacks();

    let cases = [
        (SpanWeight::Regular, SpanSlope::Upright, "ExportSans-Regular.ttf", 6.0),
        (SpanWeight::Bold, SpanSlope::Upright, "ExportSans-Bold.ttf", 7.0),
        (SpanWeight::Regular, SpanSlope::Italic, "ExportSans-Italic.ttf", 6.2),
        (SpanWeight::Bold, SpanSlope::Italic, "ExportSans-BoldItalic.ttf", 7.2),
    ];
    for (weight, slope, expected_name, expected_w) in cases {
        assert_eq!(typo.primary_face_name(weight, slope), Some(expected_name));
        let rich = RichText::new(vec![RichSpan { weight, slope, ..RichSpan::plain("A") }]);
        let m = measure_text_pt_with_typography(&rich, 10.0, &typo, None);
        assert!((m.width_pt - expected_w).abs() < 1e-9, "style ({weight:?}, {slope:?}) width {} != {expected_w}", m.width_pt);
    }
}

#[test]
fn helvetica_range_widths_match_core14_when_liberation_sans_or_export_fonts_present() {
    let host_liberation_paths = [
        ("LiberationSans-Regular.ttf", "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf"),
        ("LiberationSans-Bold.ttf", "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf"),
        ("LiberationSans-Italic.ttf", "/usr/share/fonts/truetype/liberation/LiberationSans-Italic.ttf"),
        ("LiberationSans-BoldItalic.ttf", "/usr/share/fonts/truetype/liberation/LiberationSans-BoldItalic.ttf"),
    ];

    let owned_faces: Vec<(&str, Vec<u8>)> = if EXPORT_FONTS.is_empty() {
        host_liberation_paths.iter().filter_map(|&(name, path)| std::fs::read(path).ok().map(|bytes| (name, bytes))).collect()
    } else {
        Vec::new()
    };

    let borrowed_faces: Vec<(&str, &[u8])> =
        if !EXPORT_FONTS.is_empty() { EXPORT_FONTS.to_vec() } else { owned_faces.iter().map(|(name, bytes)| (*name, bytes.as_slice())).collect() };

    if borrowed_faces.is_empty() {
        curvebook_testkit::Requirement::new("CURVEBOOK_REQUIRE_EXPORT_FONTS").skip(
            "helvetica_range_widths_match_core14_when_liberation_sans_or_export_fonts_present",
            "neither EXPORT_FONTS nor host Liberation Sans is available",
        );
        return;
    }

    let typo = ExportTypography::from_export_faces(&borrowed_faces).without_fallbacks();
    assert!(typo.has_primary_face());

    let weights = if typo.primary_face_name(SpanWeight::Bold, SpanSlope::Upright) != typo.primary_face_name(SpanWeight::Regular, SpanSlope::Upright) {
        vec![SpanWeight::Regular, SpanWeight::Bold]
    } else {
        vec![SpanWeight::Regular]
    };

    for weight in weights {
        for code in 0x20u8..=0x7Eu8 {
            let ch = char::from(code);
            let export_w = char_advance_pt_with_typography(ch, 1000.0, weight, SpanSlope::Upright, &typo);
            let core14_w = core14_advance_em(ch, weight, SpanSlope::Upright) * 1000.0;
            assert!(
                (export_w - core14_w).abs() <= 2.0,
                "Helvetica-range width drift for {ch:?} ({weight:?}): export={export_w:.3}, core14={core14_w:.3}"
            );
        }
    }
}

/// Wrap a single-face SFNT into a one-face TrueType Collection (`ttcf`), rebasing table offsets.
fn wrap_sfnt_in_ttc(sfnt: &[u8]) -> Vec<u8> {
    const HEADER: usize = 16;
    let mut out = Vec::new();
    out.extend_from_slice(b"ttcf");
    out.extend_from_slice(&[0, 1, 0, 0, 0, 0, 0, 1, 0, 0, 0, HEADER as u8]);
    let mut body = sfnt.to_vec();
    let num_tables = usize::from(u16::from_be_bytes([body[4], body[5]]));
    for i in 0..num_tables {
        let at = 12 + 16 * i + 8;
        let off = u32::from_be_bytes([body[at], body[at + 1], body[at + 2], body[at + 3]]) + HEADER as u32;
        body[at..at + 4].copy_from_slice(&off.to_be_bytes());
    }
    out.extend_from_slice(&body);
    out
}

#[test]
fn issue_cb911_with_custom_ttf_accepts_ttc_collection() {
    let sfnt = build_custom_width_glyf_font("TtcFace", "TtcFace-Regular", &[(0x0041, 640)]);
    let ttc = wrap_sfnt_in_ttc(&sfnt);
    let typo = ExportTypography::with_custom_ttf(&ttc).expect("valid .ttc must load").without_fallbacks();
    assert!(typo.has_primary_face());
    let w = measure_text_pt_with_typography(&RichText::plain("A"), 10.0, &typo, None).width_pt;
    assert!((w - 6.4).abs() < 1e-9, "got {w}");
}

#[test]
fn issue_cb910_measure_and_outline_share_fallback_without_primary_face() {
    let host_bytes = build_custom_width_glyf_font("HostFallback", "HostFallback-Regular", &[(0x0020, 300), (0x0041, 800)]);
    let host_set = SystemFontSet::from_host_sfnt_bytes(&[("HostFallback-Regular.ttf", &host_bytes)]);
    let typo = ExportTypography::from_export_faces(&[]).with_fallbacks(SystemFontSet::from_sfnt_bytes(&[]), host_set);
    assert!(!typo.has_primary_face());
    let rich = RichText::plain("A A");
    let measured = measure_text_pt_with_typography(&rich, 10.0, &typo, None).width_pt;
    assert!((measured - (8.0 + 3.0 + 8.0)).abs() < 1e-9, "measured {measured}");
    let outlines = outline_rich_text_with_typography(&rich, 0.0, 10.0, 10.0, &typo, None);
    let last = outlines.last().expect("glyphs");
    assert!((last.origin_x_pt - 11.0).abs() < 1e-9, "outline pen of 2nd A must follow host advances, got {}", last.origin_x_pt);
}

#[test]
fn measure_and_outline_emit_identical_fallback_events_without_primary_face() {
    // Host font covers 'A' (0x41) and combining acute (0x301); no primary export face is loaded.
    let host_bytes = build_custom_width_glyf_font("HostFallback", "HostFallback-Regular", &[(0x0041, 800), (0x0301, 0)]);
    let host_set = SystemFontSet::from_host_sfnt_bytes(&[("HostFallback-Regular.ttf", &host_bytes)]);
    let typo = ExportTypography::from_export_faces(&[]).with_fallbacks(SystemFontSet::from_sfnt_bytes(&[]), host_set);
    assert!(!typo.has_primary_face());

    let rich = RichText::plain("A\u{0301}");
    let mut measure_fb = Vec::new();
    let _ = measure_text_pt_with_typography(&rich, 10.0, &typo, Some(&mut measure_fb));
    let mut outline_fb = Vec::new();
    let _ = outline_rich_text_with_typography(&rich, 0.0, 10.0, 10.0, &typo, Some(&mut outline_fb));

    assert_eq!(
        outline_fb, measure_fb,
        "measurement and outlining must emit identical fallback events without primary face (no duplicate HostSystemFont or combining-mark count)"
    );
}
