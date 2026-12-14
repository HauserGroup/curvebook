//! SFNT table parsing, cmap/glyf outline hardening, and text layout bounds tests.

use super::sfnt_fixture::{
    assemble_sfnt, build_cmap4_subtable, build_glyf_font, build_head, build_hhea, build_name_table, build_post_v3, build_synthetic_cff_otf,
    cff_push_int, push_i16, push_u16, push_u32, wrap_cmap_subtables,
};
use curvebook_palette::Rgba8;
use curvebook_testkit::TempDirGuard;
use curvebook_text::glyph_paths::{
    GlyphOutlineCmd, outline_rich_text_rotated, outline_rich_text_with_typography, outline_ttf_glyph,
    outline_visual_rich_text_rotated_with_typography,
};
use curvebook_text::metrics::{
    core14_advance_em, is_combining_mark, reorder_rich_text_bidi, reorder_rich_text_bidi_with_direction, rich_contains_rtl, split_rich_text_lines,
};
use curvebook_text::{
    EquationSegment, ExportTypography, RichSpan, RichText, SpanScript, SpanSlope, SpanWeight, SystemFontSet, TextDirection, TrueTypeFont,
    measure_text_pt, parse_equation_segments, parse_markup, parse_truetype_font_info,
};
use std::time::Instant;

fn build_synthetic_glyf_sfnt(family_name: &str, codepoint: u16, contours: u16) -> Vec<u8> {
    build_glyf_font(family_name, family_name, -200, codepoint, contours)
}

#[test]
fn sec10_04_non_latin_outlining_uses_system_font_set_while_cleanroom_stays_deterministic() {
    let dir_guard = TempDirGuard::new("p4-sec10-text-non-latin-outline").expect("create temp font dir");
    let dir = dir_guard.path();
    let fonts_sub = dir.join("fonts");
    std::fs::create_dir_all(&fonts_sub).expect("mkdir fonts");
    let cjk_ttf = build_synthetic_glyf_sfnt("CjkTriangleSans", 0x4E2D, 1);
    std::fs::write(fonts_sub.join("CjkTriangleSans.ttf"), &cjk_ttf).expect("write ttf");
    std::fs::write(fonts_sub.join("manifest.txt"), "CjkTriangleSans.ttf\n").expect("write manifest");

    let custom_fonts = SystemFontSet::from_fonts_dir(dir);
    assert_eq!(custom_fonts.face_count(), 1);

    let cleanroom = ExportTypography::from_export_faces(&[]).without_fallbacks();
    let custom_typo = ExportTypography::from_export_faces(&[]).with_fallbacks(custom_fonts, SystemFontSet::cleanroom_only());
    let glyphs = outline_rich_text_with_typography(&RichText::plain("A中"), 0.0, 0.0, 12.0, &custom_typo, None);
    let clean_a = outline_rich_text_with_typography(&RichText::plain("A"), 0.0, 0.0, 12.0, &cleanroom, None);
    assert_eq!(glyphs.len(), 2);
    // Cleanroom Latin 'A' remains deterministic (matches cleanroom_only identically).
    assert_eq!(glyphs[0].commands, clean_a[0].commands);
    // Non-Latin U+4E2D resolves to the synthetic triangle SFNT glyph (5 cmds) instead of the 10-cmd hollow tofu box.
    assert_eq!(glyphs[1].codepoint, '中');
    assert_eq!(glyphs[1].commands.len(), 5, "expected synthetic triangle SFNT contour: {:?}", glyphs[1].commands);

    // Without host/custom fonts, `cleanroom_only()` falls back deterministically to the 2-contour hollow box (10 cmds).
    let fallback = outline_rich_text_with_typography(&RichText::plain("中"), 0.0, 0.0, 12.0, &cleanroom, None);
    assert_eq!(fallback.len(), 1);
    assert_eq!(fallback[0].commands.len(), 10, "expected cleanroom hollow tofu box (10 cmds): {:?}", fallback[0].commands);
    assert_ne!(glyphs[1].commands, fallback[0].commands, "custom SFNT triangle must replace cleanroom tofu box");

    // Combining mark mapped to an empty zero-contour glyph in preferred TTF must fall back to cleanroom vector outline.
    let empty_macron = build_glyf_font("EmptyMacron", "EmptyMacron", -200, 0x0304, 0);
    let empty_ttf = TrueTypeFont::parse_checked(&empty_macron).expect("parse empty macron font");
    assert!(outline_ttf_glyph(&empty_ttf, '\u{0304}', 0.0, 0.0, 12.0, false).expect("mapped empty").is_empty());
    let empty_typo = ExportTypography::with_custom_ttf(&empty_macron).expect("build empty macron typo").without_fallbacks();
    let attached = outline_visual_rich_text_rotated_with_typography(&RichText::plain("x\u{0304}"), 0.0, 0.0, 12.0, 0.0, &empty_typo, None);
    assert_eq!(attached.len(), 2);
    assert_eq!(attached[1].codepoint, '\u{0304}');
    assert!(!attached[1].commands.is_empty(), "combining macron must fall back to cleanroom outline");
    let standalone = outline_visual_rich_text_rotated_with_typography(&RichText::plain("\u{0304}"), 0.0, 0.0, 12.0, 0.0, &empty_typo, None);
    assert_eq!(standalone.len(), 1);
    assert!(!standalone[0].commands.is_empty(), "standalone combining macron must fall back when TTF glyph is empty");
}

#[test]
fn sec10_05_excess_ttf_contours_are_rejected_early_not_silently_truncated() {
    let valid_at_cap = build_synthetic_glyf_sfnt("AtCap", 0x0041, 256);
    let font_ok = TrueTypeFont::parse(&valid_at_cap).expect("parse 256-contour SFNT");
    let cmds_ok = outline_ttf_glyph(&font_ok, 'A', 0.0, 0.0, 12.0, false).expect("256 contours allowed");
    assert_eq!(cmds_ok.len(), 256 * 5);

    let over_cap = build_synthetic_glyf_sfnt("OverCap", 0x0041, 257);
    let font_over = TrueTypeFont::parse(&over_cap).expect("parse 257-contour SFNT");
    assert!(
        outline_ttf_glyph(&font_over, 'A', 0.0, 0.0, 12.0, false).is_none(),
        "TTF glyphs with > 256 contours must return None rather than truncating to 256"
    );
}

#[test]
fn sec10_09_rtl_directed_multispan_reordering_respects_explicit_paragraph_direction() {
    // Mixed neutral + LTR across multiple spans behaves differently under explicit RTL base direction
    // vs auto-inferred LTR direction (neutral '-' adopts RTL direction and moves to the right of LTR run).
    let multi = RichText::new(vec![RichSpan::plain("- "), RichSpan { weight: SpanWeight::Bold, ..RichSpan::plain("IC50") }]);

    let ltr_visual = reorder_rich_text_bidi_with_direction(&multi, TextDirection::Ltr);
    let ltr_str: String = ltr_visual.spans.iter().map(|s| s.text.as_str()).collect();
    assert_eq!(ltr_str, "- IC50");

    let rtl_visual = reorder_rich_text_bidi_with_direction(&multi, TextDirection::Rtl);
    let rtl_str: String = rtl_visual.spans.iter().map(|s| s.text.as_str()).collect();
    assert_eq!(rtl_str, "IC50 -", "RTL container base direction must reorder leading neutral across spans: {rtl_str:?}");
}

#[test]
fn sec10_10_manifest_path_containment_allows_double_dots_in_names_and_rejects_traversal() {
    let root_guard = TempDirGuard::new("p4-sec10-text-manifest-containment").expect("create temp font dir");
    let root = root_guard.path();
    let bundle = root.join("bundle");
    let fonts_sub = bundle.join("fonts");
    let nested_sub = fonts_sub.join("sub");
    std::fs::create_dir_all(&nested_sub).expect("mkdir sub");

    let valid_a = build_synthetic_glyf_sfnt("DotName", 0x0041, 1);
    let valid_b = build_synthetic_glyf_sfnt("NestedDot", 0x0042, 1);
    let evil = build_synthetic_glyf_sfnt("EvilEscape", 0x4E2D, 1);

    std::fs::write(fonts_sub.join("Foo..Bar.ttf"), &valid_a).expect("write Foo..Bar.ttf");
    std::fs::write(nested_sub.join("Nested..Font.ttf"), &valid_b).expect("write Nested..Font.ttf");
    // Place outside.ttf in `root` (parent of `bundle`, two levels above `bundle/fonts/`).
    std::fs::write(root.join("outside.ttf"), &evil).expect("write outside.ttf");

    let abs_escape = root.join("outside.ttf").to_string_lossy().into_owned();
    let manifest = format!(
        "# test manifest\n\
         Foo..Bar.ttf\n\
         sub/Nested..Font.ttf\n\
         ../outside.ttf\n\
         ../../outside.ttf\n\
         sub/../Foo..Bar.ttf\n\
         {abs_escape}\n\
         \\escaped.ttf\n"
    );
    std::fs::write(fonts_sub.join("manifest.txt"), manifest).expect("write manifest");

    let loaded = SystemFontSet::from_fonts_dir(&bundle);
    assert_eq!(loaded.face_count(), 2, "Foo..Bar.ttf and sub/Nested..Font.ttf must load while ../, ../../, sub/../, and /abs paths are rejected");

    // Repeated manifest entries deduplicate to 1 loaded face (no OOM amplification).
    let dedup_dir = root.join("dedup_bundle");
    let dedup_fonts = dedup_dir.join("fonts");
    std::fs::create_dir_all(&dedup_fonts).expect("mkdir dedup_fonts");
    std::fs::write(dedup_fonts.join("a.ttf"), &valid_a).expect("write a.ttf");
    std::fs::write(dedup_fonts.join("manifest.txt"), "a.ttf\n".repeat(1_000)).expect("write repeated manifest");
    assert_eq!(SystemFontSet::from_fonts_dir(&dedup_dir).face_count(), 1, "repeated manifest entries must deduplicate");

    // > MAX_DIR_FONTS (64) distinct manifest entries are capped at 64.
    let cap_dir = root.join("cap_bundle");
    let cap_fonts = cap_dir.join("fonts");
    std::fs::create_dir_all(&cap_fonts).expect("mkdir cap_fonts");
    let mut cap_manifest = String::new();
    for idx in 0..72u16 {
        let name = format!("f{idx:03}.ttf");
        std::fs::write(cap_fonts.join(&name), build_synthetic_glyf_sfnt(&format!("CapFont{idx}"), 0x0041, 1)).expect("write cap font");
        cap_manifest.push_str(&name);
        cap_manifest.push('\n');
    }
    std::fs::write(cap_fonts.join("manifest.txt"), &cap_manifest).expect("write cap manifest");
    assert_eq!(SystemFontSet::from_fonts_dir(&cap_dir).face_count(), 64, "manifest font loading must respect MAX_DIR_FONTS=64");

    // Symlinked font file, symlinked subdirectory, and symlinked manifest must all be rejected.
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;

        let outside_dir = root.join("outside_dir");
        std::fs::create_dir_all(&outside_dir).expect("mkdir outside_dir");
        let outside_font = outside_dir.join("secret.ttf");
        std::fs::write(&outside_font, &evil).expect("write outside font");

        let sym_bundle = root.join("sym_bundle");
        let sym_fonts = sym_bundle.join("fonts");
        std::fs::create_dir_all(&sym_fonts).expect("mkdir sym_fonts");
        symlink(&outside_font, sym_fonts.join("escape.ttf")).expect("symlink escape.ttf");
        symlink(&outside_dir, sym_fonts.join("sub")).expect("symlink sub dir");
        std::fs::write(sym_fonts.join("manifest.txt"), "escape.ttf\nsub/secret.ttf\n").expect("write sym manifest");
        assert_eq!(SystemFontSet::from_fonts_dir(&sym_bundle).face_count(), 0, "symlinked files/dirs must never load");

        let outside_manifest = root.join("outside_manifest.txt");
        std::fs::write(&outside_manifest, "a.ttf\n").expect("write outside manifest");
        let sym_manifest_bundle = root.join("sym_manifest_bundle");
        std::fs::create_dir_all(sym_manifest_bundle.join("fonts")).expect("mkdir");
        symlink(&outside_manifest, sym_manifest_bundle.join("fonts").join("manifest.txt")).expect("symlink manifest");
        assert_eq!(SystemFontSet::from_fonts_dir(&sym_manifest_bundle).face_count(), 0);
    }
}

fn bbox_of_cmds(cmds: &[GlyphOutlineCmd]) -> Option<(f64, f64, f64, f64)> {
    let mut min_x = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    let mut any = false;
    for cmd in cmds {
        let pts: &[(f64, f64)] = match *cmd {
            GlyphOutlineCmd::MoveTo { x_pt, y_pt } | GlyphOutlineCmd::LineTo { x_pt, y_pt } => &[(x_pt, y_pt)],
            GlyphOutlineCmd::QuadTo { cx_pt, cy_pt, x_pt, y_pt } => &[(cx_pt, cy_pt), (x_pt, y_pt)],
            GlyphOutlineCmd::CubicTo { c1x_pt, c1y_pt, c2x_pt, c2y_pt, x_pt, y_pt } => &[(c1x_pt, c1y_pt), (c2x_pt, c2y_pt), (x_pt, y_pt)],
            GlyphOutlineCmd::Close => &[],
        };
        for &(x, y) in pts {
            any = true;
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }
    }
    any.then_some((min_x, max_x, min_y, max_y))
}

fn build_synthetic_sfnt_with_cmap4(num_glyphs: u16, segments: &[(u16, u16, i16, u16)], extra_glyph_ids: &[u16]) -> Option<Vec<u8>> {
    let cmap = wrap_cmap_subtables(&[(3, 1, build_cmap4_subtable(segments, extra_glyph_ids))]);
    let mut maxp = vec![0u8; 6];
    maxp[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    maxp[4..6].copy_from_slice(&num_glyphs.to_be_bytes());
    let mut hmtx = vec![0u8; usize::from(num_glyphs.max(1)) * 4];
    hmtx[0..2].copy_from_slice(&500u16.to_be_bytes());
    let mut os2 = vec![0u8; 78];
    os2[4..6].copy_from_slice(&400u16.to_be_bytes());
    Some(assemble_sfnt(
        0x0001_0000,
        vec![
            (*b"OS/2", os2),
            (*b"cmap", cmap),
            (*b"head", build_head(0)),
            (*b"hhea", build_hhea(800, -200, 0, 1)),
            (*b"hmtx", hmtx),
            (*b"maxp", maxp),
            (*b"name", build_name_table("Audit", "Audit")),
            (*b"post", build_post_v3()),
        ],
    ))
}

#[test]
fn r1_s09_09_cmap4_sparse_and_sentinel_segments_complete_fast() {
    let mut segments = Vec::with_capacity(2001);
    for i in 0..2000u16 {
        let start = i * 32;
        let end = (start + 31).min(0xFFFE);
        segments.push((start, end, 0i16, 0u16));
    }
    segments.push((0xFFFF, 0xFFFF, 1i16, 0u16));
    let sfnt = build_synthetic_sfnt_with_cmap4(1, &segments, &[]).expect("build synthetic sfnt");

    let t0 = Instant::now();
    let info = parse_truetype_font_info(&sfnt).expect("valid sparse SFNT");
    let elapsed = t0.elapsed();
    assert!(elapsed.as_secs_f64() < 0.05, "collect_cmap_format4 took too long: {elapsed:?}");
    assert!(info.cmap_basic.is_empty());

    // Valid mappings with negative wrapping idDelta still resolve accurately.
    let seg_valid = [(0x0041, 0x0043, -64i16, 0u16), (0xFFFF, 0xFFFF, 1i16, 0u16)];
    let sfnt_valid = build_synthetic_sfnt_with_cmap4(4, &seg_valid, &[]).expect("build valid sfnt");
    let valid_info = parse_truetype_font_info(&sfnt_valid).expect("valid mapped SFNT");
    assert_eq!(valid_info.cmap_basic, vec![(0x41, 1), (0x42, 2), (0x43, 3)]);
}

#[test]
fn host_tier_sans_face_supplies_latin_outlines_ahead_of_cleanroom_strokes() {
    let host_a_bytes = build_synthetic_glyf_sfnt("HostSans", 0x0041, 1);
    let host_mark_bytes = build_synthetic_glyf_sfnt("HostMarkSans", 0x0301, 1);
    let host_fonts = SystemFontSet::from_host_sfnt_bytes(&[("HostSans.ttf", &host_a_bytes), ("HostMarkSans.ttf", &host_mark_bytes)]);
    let cleanroom = ExportTypography::from_export_faces(&[]).without_fallbacks();
    let host_typo = ExportTypography::from_export_faces(&[]).with_fallbacks(SystemFontSet::cleanroom_only(), host_fonts.clone());

    // Host-tier sans face supplies Latin 'A' ahead of built-in single-stroke outlines.
    let host_ab = outline_rich_text_with_typography(&RichText::plain("AB"), 0.0, 20.0, 12.0, &host_typo, None);
    let clean_ab = outline_rich_text_with_typography(&RichText::plain("AB"), 0.0, 20.0, 12.0, &cleanroom, None);
    assert_eq!(host_ab.len(), 2);
    assert_eq!(host_ab[0].codepoint, 'A');
    assert_eq!(host_ab[0].commands.len(), 5, "host-tier synthetic triangle contour (5 cmds) must win over cleanroom stroke");
    assert_ne!(host_ab[0].commands, clean_ab[0].commands, "host-tier face must replace built-in single-stroke outline for Latin 'A'");

    // Advance width comes from the host-tier face that drew 'A'.
    let host_a_ttf = TrueTypeFont::parse(&host_a_bytes).expect("parse host sans font");
    let expected_adv_pt = host_a_ttf.advance_em('A').expect("host 'A' advance") * 12.0;
    assert!((host_ab[0].advance_x_pt - expected_adv_pt).abs() < 1e-6, "advance must come from the face that drew 'A'");
    assert!((host_ab[1].origin_x_pt - expected_adv_pt).abs() < 1e-6, "next glyph pen_x must use host face advance");

    // Uncovered Latin 'B' falls back to the built-in single-stroke outline (shifted by 'A''s host advance).
    let clean_b_at_pen = outline_rich_text_with_typography(&RichText::plain("B"), expected_adv_pt, 20.0, 12.0, &cleanroom, None);
    assert_eq!(host_ab[1].commands, clean_b_at_pen[0].commands, "uncovered glyph must fall back to cleanroom stroke");

    // Combining-mark branch also prefers host-tier faces ahead of built-in single-stroke outlines.
    let host_mark = outline_rich_text_with_typography(&RichText::plain("A\u{0301}"), 0.0, 20.0, 12.0, &host_typo, None);
    let clean_mark = outline_rich_text_with_typography(&RichText::plain("A\u{0301}"), 0.0, 20.0, 12.0, &cleanroom, None);
    assert_eq!(host_mark.len(), 2);
    assert_eq!(host_mark[1].commands.len(), 5, "combining mark must use host-tier SFNT contour");
    assert_ne!(host_mark[1].commands, clean_mark[1].commands);

    // Embedded TTF (PDF export preferred_ttf) still takes precedence over host-tier and env-override faces.
    let embedded_bytes = build_synthetic_glyf_sfnt("EmbeddedPdfSans", 0x0041, 2);
    let embedded_ttf = TrueTypeFont::parse(&embedded_bytes).expect("parse embedded pdf font");
    let env_override_bytes = build_synthetic_glyf_sfnt("EnvOverrideSans", 0x0041, 3);
    let env_fonts = SystemFontSet::from_sfnt_bytes(&[("EnvOverrideSans.ttf", &env_override_bytes)]);

    let embedded_over_host =
        ExportTypography::with_custom_ttf(&embedded_bytes).expect("build embedded typo").with_fallbacks(SystemFontSet::cleanroom_only(), host_fonts);
    let from_embedded = outline_visual_rich_text_rotated_with_typography(&RichText::plain("A"), 0.0, 20.0, 12.0, 0.0, &embedded_over_host, None);
    assert_eq!(from_embedded[0].commands.len(), 10, "embedded TTF (2 contours = 10 cmds) must beat host-tier face");
    let expected_embedded_adv = embedded_ttf.advance_em('A').expect("embedded 'A' advance") * 12.0;
    assert!((from_embedded[0].advance_x_pt - expected_embedded_adv).abs() < 1e-6);

    let embedded_over_env =
        ExportTypography::with_custom_ttf(&embedded_bytes).expect("build embedded typo").with_fallbacks(env_fonts, SystemFontSet::cleanroom_only());
    let from_embedded_over_env =
        outline_visual_rich_text_rotated_with_typography(&RichText::plain("A"), 0.0, 20.0, 12.0, 0.0, &embedded_over_env, None);
    assert_eq!(from_embedded_over_env[0].commands.len(), 10, "embedded TTF must beat CURVEBOOK_FONTS_DIR/env-override face");
}

#[test]
fn r1_s09_07_accented_latin_and_combining_marks_do_not_collapse_to_fallback_box() {
    let cleanroom = ExportTypography::from_export_faces(&[]).without_fallbacks();
    let box_cmds = outline_rich_text_with_typography(&RichText::plain("\u{4E2D}"), 0.0, 20.0, 12.0, &cleanroom, None)[0].commands.len();
    for ch in ['é', 'ü', 'ñ', 'ç', 'ß', 'ö', 'Á', 'Č', 'ğ', 'Ł', 'ł', 'Œ', 'œ', 'ř', 'š', 'ž', 'ð', 'þ', 'ø', 'Æ', 'æ'] {
        let s = ch.to_string();
        let glyphs = outline_rich_text_with_typography(&RichText::plain(&s), 0.0, 20.0, 12.0, &cleanroom, None);
        assert_eq!(glyphs.len(), 1, "single glyph for {ch}");
        assert!(!glyphs[0].commands.is_empty(), "non-empty contour for {ch}");
        assert_ne!(glyphs[0].commands.len(), box_cmds, "glyph {ch} ({s}) must not use 4-corner fallback box");
        assert!(matches!(glyphs[0].commands.last(), Some(GlyphOutlineCmd::Close)), "closed contour for {ch}");
    }

    // Combining marks must carry zero advance and sit above their base glyph rather than after advance.
    assert!(is_combining_mark('\u{0301}'));
    assert_eq!(core14_advance_em('\u{0301}', curvebook_text::SpanWeight::Regular, curvebook_text::SpanSlope::Upright), 0.0);
    let combined = outline_rich_text_with_typography(&RichText::plain("e\u{0301}"), 0.0, 20.0, 12.0, &cleanroom, None);
    assert_eq!(combined.len(), 2);
    assert_eq!(combined[1].advance_x_pt, 0.0);
    let Some(base_box) = bbox_of_cmds(&combined[0].commands) else {
        panic!("base glyph bbox");
    };
    let Some(mark_box) = bbox_of_cmds(&combined[1].commands) else {
        panic!("combining mark bbox");
    };
    assert!(mark_box.0 >= base_box.0 - 1.0 && mark_box.1 <= base_box.1 + 1.0, "mark {mark_box:?} must align horizontally over base {base_box:?}");
    assert!(mark_box.2 < base_box.2, "above combining mark {mark_box:?} must sit above base x-height {base_box:?}");
    assert_eq!(measure_text_pt(&RichText::plain("e\u{0301}"), 12.0).width_pt, measure_text_pt(&RichText::plain("é"), 12.0).width_pt);

    // Combining mark over uppercase sits cleanly above cap height.
    let cap_combined = outline_rich_text_with_typography(&RichText::plain("E\u{0301}"), 0.0, 20.0, 12.0, &cleanroom, None);
    let Some(cap_box) = bbox_of_cmds(&cap_combined[0].commands) else {
        panic!("cap E bbox");
    };
    let Some(cap_mark) = bbox_of_cmds(&cap_combined[1].commands) else {
        panic!("cap E mark bbox");
    };
    assert!(cap_mark.3 <= cap_box.2 + 0.5, "cap accent {cap_mark:?} must clear cap height {cap_box:?}");

    // Standalone combining mark renders with finite closed contour without collapsing to degenerate sliver.
    let solo = outline_rich_text_with_typography(&RichText::plain("\u{0308}"), 10.0, 20.0, 12.0, &cleanroom, None);
    let Some(solo_box) = bbox_of_cmds(&solo[0].commands) else {
        panic!("standalone mark bbox");
    };
    assert!(solo_box.0 >= 10.0 && (solo_box.1 - solo_box.0) > 0.5);
}

#[test]
fn r1_s09_08_and_06_shared_helpers_reorder_bidi_and_split_lines() {
    let rich = RichText::new(vec![
        RichSpan { color: Some(Rgba8::rgb(200, 0, 0)), ..RichSpan::plain("ש") },
        RichSpan { color: Some(Rgba8::rgb(0, 0, 200)), ..RichSpan::plain("לום 2026\r\nבוקר") },
    ]);
    assert!(rich_contains_rtl(&rich));
    let lines = split_rich_text_lines(&rich);
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0].plain_text(), "שלום 2026");
    assert_eq!(lines[1].plain_text(), "בוקר");

    let visual_line0 = reorder_rich_text_bidi(&lines[0]);
    assert_eq!(visual_line0.plain_text(), "2026 םולש");

    // outline_rich_text_rotated applies BiDi reordering automatically.
    let outlines = outline_rich_text_rotated(&RichText::plain("שלום 2026"), 0.0, 20.0, 12.0, 0.0);
    let chars: Vec<char> = outlines.iter().map(|g| g.codepoint).collect();
    assert_eq!(chars, vec!['2', '0', '2', '6', ' ', 'ם', 'ו', 'ל', 'ש']);

    // Multi-line markup maintains line count and ignores CR without breaking span styles.
    let ml = parse_markup("<b>Alpha</b>\r\n<i>Beta</i>");
    let ml_lines = split_rich_text_lines(&ml);
    assert_eq!(ml_lines.len(), 2);
    assert_eq!(ml_lines[0].plain_text(), "Alpha");
    assert_eq!(ml_lines[1].plain_text(), "Beta");
}

fn make_simple_square_glyph() -> Vec<u8> {
    let mut g = Vec::new();
    push_i16(&mut g, 1); // numberOfContours
    push_i16(&mut g, 100);
    push_i16(&mut g, 100);
    push_i16(&mut g, 500);
    push_i16(&mut g, 500);
    push_u16(&mut g, 3); // endPtsOfContours[0]
    push_u16(&mut g, 0); // instructionLength
    g.extend_from_slice(&[0x01, 0x01, 0x01, 0x01]);
    for dx in [100_i16, 400, 0, -400] {
        push_i16(&mut g, dx);
    }
    for dy in [100_i16, 0, 400, 0] {
        push_i16(&mut g, dy);
    }
    while !g.len().is_multiple_of(4) {
        g.push(0);
    }
    g
}

fn make_simple_many_point_glyph(n_points: usize) -> Vec<u8> {
    let mut g = Vec::new();
    push_i16(&mut g, 1); // numberOfContours
    push_i16(&mut g, 0);
    push_i16(&mut g, 0);
    push_i16(&mut g, 500);
    push_i16(&mut g, 500);
    push_u16(&mut g, u16::try_from(n_points - 1).expect("n_points fits in u16"));
    push_u16(&mut g, 0); // instructionLength
    // on-curve (0x01) + x_same (0x10) + y_same (0x20) => 0 delta bytes per point.
    g.resize(g.len() + n_points, 0x31);
    while !g.len().is_multiple_of(4) {
        g.push(0);
    }
    g
}

fn make_compound_glyph(components: &[(u16, i16, i16)]) -> Vec<u8> {
    let mut g = Vec::new();
    push_i16(&mut g, -1); // numberOfContours < 0 => compound
    push_i16(&mut g, 0);
    push_i16(&mut g, 0);
    push_i16(&mut g, 500);
    push_i16(&mut g, 500);
    for (idx, &(comp_gid, dx, dy)) in components.iter().enumerate() {
        let mut flags: u16 = 0x0003; // ARG_1_AND_2_ARE_WORDS | ARGS_ARE_XY_VALUES
        if idx + 1 < components.len() {
            flags |= 0x0020; // MORE_COMPONENTS
        }
        push_u16(&mut g, flags);
        push_u16(&mut g, comp_gid);
        push_i16(&mut g, dx);
        push_i16(&mut g, dy);
    }
    while !g.len().is_multiple_of(4) {
        g.push(0);
    }
    g
}

/// Build an SFNT font whose `gid 1..=N` map sequentially to `'A', 'B', ...`.
fn build_ttf_from_glyphs(glyph_blobs: &[Vec<u8>]) -> Vec<u8> {
    let num_glyphs = u16::try_from(glyph_blobs.len()).expect("glyph count fits u16");
    assert!((2..=27).contains(&num_glyphs));
    let end_code = 0x0041_u16 + (num_glyphs - 2);
    let mut maxp = vec![0u8; 6];
    maxp[0..4].copy_from_slice(&0x0001_0000_u32.to_be_bytes());
    maxp[4..6].copy_from_slice(&num_glyphs.to_be_bytes());
    let mut hmtx = Vec::with_capacity(usize::from(num_glyphs) * 4);
    for _ in 0..num_glyphs {
        push_u16(&mut hmtx, 600);
        push_i16(&mut hmtx, 0);
    }
    let cmap = wrap_cmap_subtables(&[(3, 1, build_cmap4_subtable(&[(0x0041, end_code, 1 - 0x0041_i16, 0), (0xFFFF, 0xFFFF, 1, 0)], &[]))]);
    let mut glyf = Vec::new();
    let mut loca = Vec::with_capacity((usize::from(num_glyphs) + 1) * 4);
    for blob in glyph_blobs {
        push_u32(&mut loca, u32::try_from(glyf.len()).expect("glyf offset fits u32"));
        glyf.extend_from_slice(blob);
    }
    push_u32(&mut loca, u32::try_from(glyf.len()).expect("glyf end fits u32"));
    assemble_sfnt(
        0x0001_0000,
        vec![
            (*b"cmap", cmap),
            (*b"glyf", glyf),
            (*b"head", build_head(1)),
            (*b"hhea", build_hhea(800, -200, 0, num_glyphs)),
            (*b"hmtx", hmtx),
            (*b"loca", loca),
            (*b"maxp", maxp),
        ],
    )
}

#[test]
fn r1_s09_10_exponential_64_pow_8_compound_tree_stops_within_budget() {
    // Acyclic 8-level 64-way fanout tree:
    // gid 1 ('A') = simple square
    // gid 2 ('B') = 64 x gid 1 (valid 1-level 64-component glyph: 65 components, 256 points)
    // gid 3 ('C') = 64 x gid 2 (4161 components -> exceeds total component budget)
    // ...
    // gid 9 ('I') = 64 x gid 8 (64^7 leaf instances)
    let mut glyphs = Vec::with_capacity(10);
    glyphs.push(Vec::new());
    glyphs.push(make_simple_square_glyph());
    for parent_gid in 1_u16..=8 {
        let comps = [(parent_gid, 10, 0); 64];
        glyphs.push(make_compound_glyph(&comps));
    }

    let sfnt = build_ttf_from_glyphs(&glyphs);
    let ttf = TrueTypeFont::parse(&sfnt).expect("parse synthetic exponential TTF");

    let simple_cmds = outline_ttf_glyph(&ttf, 'A', 0.0, 20.0, 12.0, false).expect("simple glyph 'A' must decode");
    assert_eq!(simple_cmds.len(), 6);

    let one_level_cmds = outline_ttf_glyph(&ttf, 'B', 0.0, 20.0, 12.0, false).expect("1-level 64-component glyph 'B' must remain valid");
    assert_eq!(one_level_cmds.len(), 64 * 6);

    let t0 = Instant::now();
    assert!(outline_ttf_glyph(&ttf, 'C', 0.0, 20.0, 12.0, false).is_none(), "2-level 64x64 compound glyph must abort cleanly");
    assert!(outline_ttf_glyph(&ttf, 'I', 0.0, 20.0, 12.0, false).is_none(), "64^7 exponential compound tree must abort cleanly");
    assert!(t0.elapsed().as_secs_f64() < 0.1, "budget rejection took too long: {:?}", t0.elapsed());
}

#[test]
fn r1_s09_10_self_referential_and_cyclic_compound_glyphs_return_none() {
    // gid 1 ('A') -> self-loop (1 component)
    // gid 2 ('B') -> self-loop (64 components)
    // gid 3 ('C') <-> gid 4 ('D') mutual cycle
    let glyphs = vec![
        Vec::new(),
        make_compound_glyph(&[(1, 0, 0)]),
        make_compound_glyph(&[(2, 0, 0); 64]),
        make_compound_glyph(&[(4, 10, 0)]),
        make_compound_glyph(&[(3, 0, 10)]),
    ];
    let sfnt = build_ttf_from_glyphs(&glyphs);
    let ttf = TrueTypeFont::parse(&sfnt).expect("parse cyclic TTF");

    let t0 = Instant::now();
    for ch in ['A', 'B', 'C', 'D'] {
        assert!(outline_ttf_glyph(&ttf, ch, 0.0, 20.0, 12.0, false).is_none(), "cyclic glyph {ch:?} must return None");
    }
    assert!(t0.elapsed().as_secs_f64() < 0.1, "cycle rejection took too long: {:?}", t0.elapsed());
}

#[test]
fn r1_s09_10_compound_point_budget_caps_total_points_across_components() {
    // gid 1 ('A') = 1000-point simple glyph
    // gid 2 ('B') = 4 x gid 1 (4000 points total, 5 components -> within total budget)
    // gid 3 ('C') = 20 x gid 1 (20_000 points total, 21 components -> exceeds total point budget)
    let glyphs = vec![Vec::new(), make_simple_many_point_glyph(1000), make_compound_glyph(&[(1, 0, 0); 4]), make_compound_glyph(&[(1, 0, 0); 20])];
    let sfnt = build_ttf_from_glyphs(&glyphs);
    let ttf = TrueTypeFont::parse(&sfnt).expect("parse point-budget TTF");

    let ok_cmds = outline_ttf_glyph(&ttf, 'B', 0.0, 20.0, 12.0, false).expect("4x1000-point compound glyph must succeed");
    assert_eq!(ok_cmds.len(), 4 * 1002);

    assert!(outline_ttf_glyph(&ttf, 'C', 0.0, 20.0, 12.0, false).is_none(), "20x1000-point compound glyph must exceed total point budget");
}

#[test]
fn r1_s09_10_valid_diamond_dag_and_depth_limit_behave_cleanly() {
    // gid 1 ('A') = simple square
    // gid 2 ('B') = 2 x gid 1 (sibling reuse / diamond DAG)
    // gid 3 ('C') = 2 x gid 2 (2-level diamond DAG -> 4 leaf squares)
    // gid 4..=10 ('D'..='J') = linear chain up to depth 7 (valid)
    // gid 11 ('K') = depth 8 chain (exceeds MAX_TTF_COMPONENT_DEPTH)
    let mut glyphs =
        vec![Vec::new(), make_simple_square_glyph(), make_compound_glyph(&[(1, 0, 0), (1, 100, 0)]), make_compound_glyph(&[(2, 0, 0), (2, 0, 100)])];
    glyphs.push(make_compound_glyph(&[(1, 10, 0)])); // gid 4 ('D'): depth 1
    for prev_gid in 4_u16..=10 {
        glyphs.push(make_compound_glyph(&[(prev_gid, 10, 0)]));
    }
    // gid 10 ('J') has depth 7; gid 11 ('K') has depth 8.

    let sfnt = build_ttf_from_glyphs(&glyphs);
    let ttf = TrueTypeFont::parse(&sfnt).expect("parse DAG & depth TTF");

    let dag_cmds = outline_ttf_glyph(&ttf, 'C', 0.0, 20.0, 12.0, false).expect("valid diamond DAG must decode");
    assert_eq!(dag_cmds.len(), 4 * 6);

    let depth7_cmds = outline_ttf_glyph(&ttf, 'J', 0.0, 20.0, 12.0, false).expect("depth-7 chain must decode");
    assert_eq!(depth7_cmds.len(), 6);

    assert!(outline_ttf_glyph(&ttf, 'K', 0.0, 20.0, 12.0, false).is_none(), "depth-8 chain must abort cleanly");
}

#[test]
fn cff_outline_enforces_contour_subr_and_finiteness_budgets() {
    let push_op = |buf: &mut Vec<u8>, dx: i32, dy: i32, op: u8| {
        cff_push_int(buf, dx);
        cff_push_int(buf, dy);
        buf.push(op);
    };

    // 1. Valid 1-contour CFF triangle outlines cleanly; NaN origin & overflowing coords return None.
    let mut tri_cs = Vec::new();
    push_op(&mut tri_cs, 100, 100, 21); // rmoveto
    push_op(&mut tri_cs, 200, 0, 5); // rlineto
    push_op(&mut tri_cs, -100, 200, 5);
    tri_cs.push(14); // endchar
    let ok_otf = build_synthetic_cff_otf(&tri_cs, &[]);
    let ok_ttf = TrueTypeFont::parse_checked(&ok_otf).expect("parse valid CFF OTF");
    assert!(!outline_ttf_glyph(&ok_ttf, 'A', 0.0, 0.0, 12.0, false).expect("valid CFF triangle").is_empty());
    assert!(outline_ttf_glyph(&ok_ttf, 'A', f64::NAN, 0.0, 12.0, false).is_none());
    assert!(outline_ttf_glyph(&ok_ttf, 'A', 1.5e308, 0.0, 1e308, false).is_none());

    // 2. CFF glyph with 257 contours (> MAX_TTF_CONTOURS=256) returns None.
    let mut many_contours = Vec::new();
    for _ in 0..257 {
        push_op(&mut many_contours, 1, 1, 21);
        push_op(&mut many_contours, 2, 0, 5);
        push_op(&mut many_contours, 0, 2, 5);
    }
    many_contours.push(14);
    let over_otf = build_synthetic_cff_otf(&many_contours, &[]);
    let over_ttf = TrueTypeFont::parse_checked(&over_otf).expect("parse over-contour CFF OTF");
    assert!(outline_ttf_glyph(&over_ttf, 'A', 0.0, 0.0, 12.0, false).is_none(), "CFF glyph with >256 contours must be rejected");

    // 3. CFF Type 2 subroutine amplification bomb (8 nested levels, 4x fanout = 4^8 calls) aborts rapidly.
    let mut leaf = Vec::new();
    push_op(&mut leaf, 1, 1, 5);
    leaf.push(11); // return
    let mut subrs = vec![leaf];
    for level in 1..=8i32 {
        let mut s = Vec::new();
        for _ in 0..4 {
            cff_push_int(&mut s, (level - 1) - 107);
            s.push(29); // callgsubr
        }
        s.push(11);
        subrs.push(s);
    }
    let mut root_cs = Vec::new();
    push_op(&mut root_cs, 10, 10, 21);
    cff_push_int(&mut root_cs, 8 - 107);
    root_cs.push(29);
    root_cs.push(14);
    let subr_refs: Vec<&[u8]> = subrs.iter().map(Vec::as_slice).collect();
    let bomb_otf = build_synthetic_cff_otf(&root_cs, &subr_refs);
    let bomb_ttf = TrueTypeFont::parse_checked(&bomb_otf).expect("parse CFF subr bomb");
    let t0 = Instant::now();
    assert!(outline_ttf_glyph(&bomb_ttf, 'A', 0.0, 0.0, 12.0, false).is_none(), "CFF subr bomb must be rejected");
    assert!(t0.elapsed().as_secs_f64() < 1.0, "CFF subr bomb must reject rapidly, took {:?}", t0.elapsed());
}

#[test]
fn r2_s09_03_equation_segments_preserve_math_multiplication_braces_and_script_fractions() -> Result<(), Box<dyn std::error::Error>> {
    // 1. Math-mode multiplication `*` is preserved literally and never paired as Markdown *italic*.
    let mult = parse_equation_segments(r"$Y = a*x + b*z$");
    assert_eq!(mult.len(), 1);
    let EquationSegment::Inline(rich) = &mult[0] else {
        return Err(format!("expected inline segment for multiplication equation, got {mult:?}").into());
    };
    assert_eq!(rich.plain_text(), "Y = a*x + b*z");
    assert!(rich.spans.iter().all(|s| s.slope == SpanSlope::Upright), "math * must stay upright: {:?}", rich.spans);

    // 2. Braced grouping `{...}` inside math delimiters and fractions collapses cleanly without literal braces.
    let grouped = parse_equation_segments(r"$Y = {A + B} * X$");
    assert_eq!(grouped.len(), 1);
    let EquationSegment::Inline(grouped_rich) = &grouped[0] else {
        return Err(format!("expected inline segment for grouped math equation, got {grouped:?}").into());
    };
    assert_eq!(grouped_rich.plain_text(), "Y = A + B * X");

    // 3. Numerator and denominator inside `\frac` stay in math mode (preserving `*` and stripping `{...}`).
    let frac = parse_equation_segments(r"\frac{a*x + {b + c}}{d*y}");
    assert_eq!(frac.len(), 1);
    let EquationSegment::Fraction { numerator, denominator } = &frac[0] else {
        return Err(format!("expected stacked fraction segment, got {frac:?}").into());
    };
    let [EquationSegment::Inline(num_rich)] = numerator.as_slice() else {
        return Err(format!("expected single inline numerator, got {numerator:?}").into());
    };
    let [EquationSegment::Inline(den_rich)] = denominator.as_slice() else {
        return Err(format!("expected single inline denominator, got {denominator:?}").into());
    };
    assert_eq!(num_rich.plain_text(), "a*x + b + c");
    assert_eq!(den_rich.plain_text(), "d*y");
    assert!(num_rich.spans.iter().all(|s| s.slope == SpanSlope::Upright));
    assert!(den_rich.spans.iter().all(|s| s.slope == SpanSlope::Upright));

    // 4. Unbraced `^\frac{num}{den}` and `_\frac{num}{den}` remain inline superscript/subscript fractions.
    let exp_seg = parse_equation_segments(r"$e^\frac{1}{2}$");
    assert_eq!(exp_seg.len(), 1, "superscript frac must stay inline: {exp_seg:?}");
    let EquationSegment::Inline(exp_rich) = &exp_seg[0] else {
        return Err(format!("expected inline segment for e^\\frac{{1}}{{2}}, got {exp_seg:?}").into());
    };
    assert_eq!(exp_rich.plain_text(), "e1/2");
    assert_eq!(exp_rich.spans[0], RichSpan { text: "e".to_owned(), script: SpanScript::Baseline, ..exp_rich.spans[0].clone() });
    assert!(exp_rich.spans.iter().any(|s| s.text == "1/2" && s.script == SpanScript::Superscript), "spans={:?}", exp_rich.spans);

    let sub_seg = parse_equation_segments(r"$x_\frac{1}{2}$");
    assert_eq!(sub_seg.len(), 1, "subscript frac must stay inline: {sub_seg:?}");
    let EquationSegment::Inline(sub_rich) = &sub_seg[0] else {
        return Err(format!("expected inline segment for x_\\frac{{1}}{{2}}, got {sub_seg:?}").into());
    };
    assert_eq!(sub_rich.plain_text(), "x1/2");
    assert!(sub_rich.spans.iter().any(|s| s.text == "1/2" && s.script == SpanScript::Subscript), "spans={:?}", sub_rich.spans);

    // 5. Following baseline `\frac` after `^\frac` still splits cleanly as a stacked Fraction segment.
    let mixed = parse_equation_segments(r"$a^\frac{1}{2} + \frac{3}{4}$");
    assert_eq!(mixed.len(), 2, "expected inline script-frac plus baseline Fraction: {mixed:?}");
    assert!(matches!(&mixed[0], EquationSegment::Inline(r) if r.plain_text() == "a1/2 + "));
    assert!(matches!(&mixed[1], EquationSegment::Fraction { .. }));
    Ok(())
}

#[test]
fn preferred_ttf_and_combining_mark_outline_cache_parity_and_no_aba() {
    // 1. Combining mark mapped in preferred_ttf (1 contour) caches and scales cleanly across sizes/slants.
    let macron_bytes = build_synthetic_glyf_sfnt("MacronOne", 0x0304, 1);
    let macron_typo = ExportTypography::with_custom_ttf(&macron_bytes).expect("build macron typo").without_fallbacks();
    let rich_plain = RichText::plain("x\u{0304}x\u{0304}");
    let out_12 = outline_visual_rich_text_rotated_with_typography(&rich_plain, 0.0, 0.0, 12.0, 0.0, &macron_typo, None);
    let out_24 = outline_visual_rich_text_rotated_with_typography(&rich_plain, 0.0, 0.0, 24.0, 0.0, &macron_typo, None);
    assert_eq!(out_12.len(), 4);
    assert_eq!(out_12[1].commands.len(), 5, "preferred_ttf combining mark must emit 1-contour triangle (5 cmds)");
    assert_eq!(out_12[3].commands.len(), 5, "second combining mark hit must emit identical contour count");
    assert_eq!(out_24[1].commands.len(), 5, "24pt cached combining mark must rescale cleanly");
    assert_ne!(out_12[1].commands, out_24[1].commands, "24pt materialized outline must scale coordinates from unit-em cache");

    // 2. Two distinct synthetic fonts with different contour counts parsed sequentially must never ABA-collide.
    let mut reusable_buf = build_synthetic_glyf_sfnt("OneContour", 0x0041, 1);
    let len1 = {
        let ttf1 = TrueTypeFont::parse_checked(&reusable_buf).expect("parse 1-contour font");
        outline_ttf_glyph(&ttf1, 'A', 0.0, 0.0, 12.0, false).expect("1-contour A").len()
    };
    let three_contour = build_synthetic_glyf_sfnt("ThreeContour", 0x0041, 3);
    reusable_buf.clear();
    reusable_buf.extend_from_slice(&three_contour);
    let len3 = {
        let ttf3 = TrueTypeFont::parse_checked(&reusable_buf).expect("parse 3-contour font");
        outline_ttf_glyph(&ttf3, 'A', 0.0, 0.0, 12.0, false).expect("3-contour A").len()
    };
    assert_eq!(len1, 5);
    assert_eq!(len3, 15, "distinct TrueTypeFont parsed into same buffer must not return stale cached outline");
}
