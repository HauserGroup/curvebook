use std::sync::Arc;

use curvebook_testkit::sfnt::{gsub_expansion_bomb_sfnt, kern_and_tnum_sfnt};
use harfrust::{Buffer, ClusterLevel, Direction, Feature, Script, ShapeOptions, ShaperFont, Tag};

use crate::markup::TextDirection;
use crate::metrics::build_minimal_truetype_font;
use crate::shaping::layout_ctx::{MAX_SHAPE_PLANS, ShapePlanCacheKey, TextLayoutContext};
use crate::shaping::ot_shape::{OtRunOptions, OtShapedGlyph, shape_sfnt_run_into};
use crate::shaping::{FontBytes, FontSourceTier, LoadedFontFace, SystemFontSet, UiTextStyle, build_loaded_face};

fn load_face(name: &str, bytes: &[u8]) -> Arc<LoadedFontFace> {
    let shared = FontBytes::Shared(Arc::new(bytes.to_vec()));
    let font_ref = read_fonts::FontRef::new(bytes).expect("parse synthetic SFNT");
    build_loaded_face(name, &shared, 0, None, font_ref, FontSourceTier::EnvOverride, false).expect("build loaded face")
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
    let sfnt = kern_and_tnum_sfnt();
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
    let bomb = gsub_expansion_bomb_sfnt();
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

#[test]
fn named_span_font_family_resolves_before_primary_and_warns_when_missing() {
    use crate::glyph_paths::outline_rich_text_with_typography;
    use crate::markup::parse_markup;
    use crate::metrics::measure_text_pt_with_typography;
    use crate::shaping::{ExportFallbackEvent, ExportTypography, FontFallbackSource};

    let primary_bytes = build_minimal_truetype_font();
    let georgia_bytes = build_minimal_truetype_font();
    let runtime_fonts = SystemFontSet::from_sfnt_bytes(&[("Georgia", &georgia_bytes)]);
    let typo = ExportTypography::from_export_faces(&[("PrimarySans", &primary_bytes)]).with_fallbacks(runtime_fonts, SystemFontSet::cleanroom_only());

    let plain_av = parse_markup("AV");
    let georgia_av = parse_markup("<font=\"Georgia\">AV</font>");
    let missing_av = parse_markup("<font=\"MissingSerif\">AV</font>");

    let primary_outlines = outline_rich_text_with_typography(&plain_av, 0.0, 0.0, 10.0, &typo, None);
    let primary_cache_id = primary_outlines.first().expect("primary A").font_cache_id;

    // 1. Present requested font (`Georgia`) is chosen ahead of the primary face with zero warnings.
    let mut georgia_outline_fb: Vec<ExportFallbackEvent> = Vec::new();
    let georgia_outlines = outline_rich_text_with_typography(&georgia_av, 0.0, 0.0, 10.0, &typo, Some(&mut georgia_outline_fb));
    assert!(georgia_outline_fb.is_empty(), "found requested font must not warn: {georgia_outline_fb:?}");
    let georgia_cache_id = georgia_outlines.first().expect("georgia A").font_cache_id;
    assert_ne!(georgia_cache_id, 0);
    assert_ne!(georgia_cache_id, primary_cache_id, "requested Georgia must not use PrimarySans face");

    let mut georgia_measure_fb: Vec<ExportFallbackEvent> = Vec::new();
    let georgia_metrics = measure_text_pt_with_typography(&georgia_av, 10.0, &typo, Some(&mut georgia_measure_fb));
    assert!(georgia_measure_fb.is_empty(), "measuring found requested font must not warn: {georgia_measure_fb:?}");
    let outlined_w: f64 = georgia_outlines.iter().map(|g| g.advance_x_pt).sum();
    assert!((georgia_metrics.width_pt - outlined_w).abs() < 1e-6, "measured {} != outlined {outlined_w}", georgia_metrics.width_pt);

    // 2. Missing requested font (`MissingSerif`) falls back to primary and emits a warning naming it.
    let mut missing_outline_fb: Vec<ExportFallbackEvent> = Vec::new();
    let missing_outlines = outline_rich_text_with_typography(&missing_av, 0.0, 0.0, 10.0, &typo, Some(&mut missing_outline_fb));
    assert_eq!(missing_outlines.first().expect("fallback A").font_cache_id, primary_cache_id);
    assert!(
        missing_outline_fb
            .iter()
            .any(|ev| matches!(&ev.source, FontFallbackSource::HostSystemFont { face_name } if face_name.contains("MissingSerif"))),
        "missing requested font must record fallback warning, got: {missing_outline_fb:?}"
    );

    let mut missing_measure_fb: Vec<ExportFallbackEvent> = Vec::new();
    let _ = measure_text_pt_with_typography(&missing_av, 10.0, &typo, Some(&mut missing_measure_fb));
    assert!(
        missing_measure_fb
            .iter()
            .any(|ev| matches!(&ev.source, FontFallbackSource::HostSystemFont { face_name } if face_name.contains("MissingSerif"))),
        "measuring missing requested font must record fallback warning, got: {missing_measure_fb:?}"
    );
}

#[test]
fn rtl_measurement_matches_outlined_width_and_preserves_zwnj_zero_width() {
    use crate::glyph_paths::outline_rich_text_with_typography;
    use crate::markup::RichText;
    use crate::metrics::measure_text_pt_with_typography;
    use crate::shaping::ExportTypography;

    let typo = ExportTypography::global_default();
    let arabic = RichText::plain("مرحبا بالعالم");
    let measured = measure_text_pt_with_typography(&arabic, 12.0, typo, None);
    let outlined = outline_rich_text_with_typography(&arabic, 0.0, 0.0, 12.0, typo, None);
    let outlined_w: f64 = outlined.iter().map(|g| g.advance_x_pt).sum();
    assert!((measured.width_pt - outlined_w).abs() < 1e-6, "RTL measured width {} must match outlined width {outlined_w}", measured.width_pt);

    // ZWNJ (U+200C) and ZWJ (U+200D) stay in the shaped run with zero advance and zero visible contours (`CB-1794`).
    let persian = RichText::plain("می\u{200C}خواهم");
    let mut persian_fb = Vec::new();
    let p_outlines = outline_rich_text_with_typography(&persian, 0.0, 0.0, 12.0, typo, Some(&mut persian_fb));
    let p_measured = measure_text_pt_with_typography(&persian, 12.0, typo, None);
    let p_outlined_w: f64 = p_outlines.iter().map(|g| g.advance_x_pt).sum();
    assert!((p_measured.width_pt - p_outlined_w).abs() < 1e-6);
    for g in p_outlines.iter().filter(|g| matches!(g.codepoint, '\u{200C}' | '\u{200D}')) {
        assert_eq!(g.advance_x_pt, 0.0);
        assert!(g.commands.is_empty());
    }
    assert!(
        !persian_fb.iter().any(|ev| ev.sample_chars.contains(&'\u{200C}') || ev.sample_chars.contains(&'\u{200D}')),
        "ZWNJ/ZWJ must not trigger fallback warnings: {persian_fb:?}"
    );
}

#[test]
fn cleanroom_vulgar_fractions_have_distinct_outlines() {
    use crate::glyph_paths::{has_cleanroom_vector_outline, outline_rich_text_with_typography};
    use crate::markup::RichText;
    use crate::shaping::ExportTypography;

    let cleanroom = ExportTypography::from_export_faces(&[]).without_fallbacks();
    for ch in ['¼', '½', '¾'] {
        assert!(has_cleanroom_vector_outline(ch));
    }
    let q1 = outline_rich_text_with_typography(&RichText::plain("¼"), 0.0, 0.0, 12.0, &cleanroom, None);
    let q2 = outline_rich_text_with_typography(&RichText::plain("½"), 0.0, 0.0, 12.0, &cleanroom, None);
    let q3 = outline_rich_text_with_typography(&RichText::plain("¾"), 0.0, 0.0, 12.0, &cleanroom, None);
    assert_ne!(q1[0].commands, q2[0].commands, "¼ and ½ must not share identical cleanroom outlines");
    assert_ne!(q1[0].commands, q3[0].commands, "¼ and ¾ must not share identical cleanroom outlines");
    assert_ne!(q2[0].commands, q3[0].commands, "½ and ¾ must not share identical cleanroom outlines");
}
