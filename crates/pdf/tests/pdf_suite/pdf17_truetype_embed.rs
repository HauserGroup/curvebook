//! Integration tests for PDF 1.7 header selection, TrueType SFNT (`/Subtype /TrueType`,
//! `/FontDescriptor`, `FlateDecode` `/FontFile2`) embedding, BiDi/RTL visual text ordering,
//! and `--no-default-features` / empty-`BUNDLED_FONTS` Core-14 & outlined fallback.

use curvebook_chart::{ChartScene, PointPt, PositionedText, ScenePrimitive, TextAnchor};
use curvebook_palette::{OKABE_ITO_BLUE, Rgba8};
use curvebook_pdf::{PdfExportOptions, PdfVersion, render_pdf, render_pdf_pages};
use curvebook_testkit::Requirement;
use curvebook_text::{BUNDLED_FONTS, RichText, build_minimal_truetype_font, parse_markup, parse_truetype_font_info};
use serde::Deserialize;
use serde::de::value::{Error as DeValueError, MapDeserializer};
use serde::de::{Deserializer, IntoDeserializer, Visitor};

use super::{ParsedPdf, extract_pdf_int};

fn parse_pdf_strict(bytes: &[u8], expected_header: &[u8]) -> Result<ParsedPdf, String> {
    super::parse_pdf_strict(bytes, &[expected_header], true)
}

fn sample_scientific_scene(title: &str) -> ChartScene {
    let mut scene = ChartScene::new("graph-ttf", title, 420.0, 280.0, Some(Rgba8::WHITE));
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: parse_markup("Dose-Response: IC<sub>50</sub> = 2.4 ± 0.3 µM (α = 0.05)"),
        anchor_pt: PointPt::new(210.0, 48.0),
        anchor: TextAnchor::Middle,
        font_size_pt: 12.0,
        rotation_deg: 0.0,
        color: OKABE_ITO_BLUE,
    }));
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: parse_markup("<b>Significant</b> · <i>K</i><sub>d</sub>"),
        anchor_pt: PointPt::new(36.0, 120.0),
        anchor: TextAnchor::Start,
        font_size_pt: 10.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));
    scene
}

#[derive(Clone, Copy)]
enum LegacyFieldValue {
    Bool(bool),
    NoneOption,
    Str(&'static str),
}

impl<'de> Deserializer<'de> for LegacyFieldValue {
    type Error = DeValueError;

    fn deserialize_any<V>(self, visitor: V) -> Result<V::Value, Self::Error>
    where
        V: Visitor<'de>,
    {
        match self {
            Self::Bool(b) => visitor.visit_bool(b),
            Self::NoneOption => visitor.visit_none(),
            Self::Str(s) => visitor.visit_borrowed_str(s),
        }
    }

    fn deserialize_option<V>(self, visitor: V) -> Result<V::Value, Self::Error>
    where
        V: Visitor<'de>,
    {
        match self {
            Self::NoneOption => visitor.visit_none(),
            other => visitor.visit_some(other),
        }
    }

    fn deserialize_enum<V>(self, _name: &'static str, _variants: &'static [&'static str], visitor: V) -> Result<V::Value, Self::Error>
    where
        V: Visitor<'de>,
    {
        match self {
            Self::Str(s) => visitor.visit_enum(s.into_deserializer()),
            other => other.deserialize_any(visitor),
        }
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf unit unit_struct newtype_struct seq tuple
        tuple_struct map struct identifier ignored_any
    }
}

impl<'de> IntoDeserializer<'de, DeValueError> for LegacyFieldValue {
    type Deserializer = Self;

    fn into_deserializer(self) -> Self::Deserializer {
        self
    }
}

#[test]
fn pdf_version_header_and_options_serde_defaults() {
    let default_opts = PdfExportOptions::default();
    assert_eq!(default_opts.version, PdfVersion::Pdf17);
    assert!(default_opts.embedded_truetype_font.is_none());

    let legacy_fields = [
        ("color_space", LegacyFieldValue::Str("Srgb")),
        ("compress_streams", LegacyFieldValue::Bool(true)),
        ("title", LegacyFieldValue::NoneOption),
        ("creator", LegacyFieldValue::Str("CurveBook")),
        ("outline_text", LegacyFieldValue::Bool(false)),
        ("trim_pt", LegacyFieldValue::NoneOption),
        ("bleed_pt", LegacyFieldValue::NoneOption),
    ];
    let from_legacy_map = PdfExportOptions::deserialize(MapDeserializer::new(legacy_fields.into_iter())).expect("deserialize legacy options");
    assert_eq!(from_legacy_map.version, PdfVersion::Pdf17);
    assert!(from_legacy_map.embedded_truetype_font.is_none());

    let scene = sample_scientific_scene("Version Header Check");
    let pdf17 = render_pdf(&scene, &default_opts).expect("render pdf 1.7");
    let parsed17 = parse_pdf_strict(&pdf17, b"%PDF-1.7\n").expect("parse PDF 1.7");
    assert!(parsed17.trailer.contains("/Root 1 0 R"));
    let expected_info = if curvebook_text::ExportTypography::global_default().has_primary_face() { "/Info 3 0 R" } else { "/Info 8 0 R" };
    assert!(parsed17.trailer.contains(expected_info), "expected {expected_info} in trailer: {}", parsed17.trailer);

    let opts14 = PdfExportOptions { version: PdfVersion::Pdf14, ..PdfExportOptions::default() };
    let pdf14 = render_pdf(&scene, &opts14).expect("render pdf 1.4");
    let _parsed14 = parse_pdf_strict(&pdf14, b"%PDF-1.4\n").expect("parse PDF 1.4");
}

#[test]
fn pdf17_embeds_truetype_font_descriptor_and_roundtrips_flate2_fontfile2() {
    let ttf_bytes = build_minimal_truetype_font();
    assert!(ttf_bytes.starts_with(&[0x00, 0x01, 0x00, 0x00]));
    let expected_info = parse_truetype_font_info(&ttf_bytes).expect("parse minimal SFNT");

    let scene = sample_scientific_scene("TrueType Embed Figure");
    let opts = PdfExportOptions {
        version: PdfVersion::Pdf17,
        embedded_truetype_font: Some(ttf_bytes.clone()),
        compress_streams: true,
        ..PdfExportOptions::default()
    };

    let pdf_a = render_pdf(&scene, &opts).expect("render pdf with embedded TTF");
    let pdf_b = render_pdf(&scene, &opts).expect("deterministic re-render");
    assert_eq!(pdf_a, pdf_b, "PDF 1.7 with embedded TTF must be deterministic");

    let parsed = parse_pdf_strict(&pdf_a, b"%PDF-1.7\n").expect("parse PDF 1.7 with embedded TTF");

    let all_objs: String = parsed.objects.values().map(|b| String::from_utf8_lossy(b).into_owned()).collect::<Vec<_>>().join("\n");
    let expected_type0 = format!("/Type /Font /Subtype /Type0 /BaseFont /{} /Encoding /Identity-H /DescendantFonts [", expected_info.postscript_name);
    assert!(all_objs.contains(&expected_type0), "missing /Subtype /Type0 font dictionary: {expected_type0}");
    let expected_cid = format!(
        "/Type /Font /Subtype /CIDFontType2 /BaseFont /{} /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor ",
        expected_info.postscript_name
    );
    assert!(all_objs.contains(&expected_cid), "missing /Subtype /CIDFontType2 descendant dictionary: {expected_cid}");
    assert!(all_objs.contains("/CIDToGIDMap ") && !all_objs.contains("/CIDToGIDMap /Identity"), "expected /CIDToGIDMap stream reference");
    assert!(all_objs.contains("/ToUnicode "), "missing /ToUnicode reference");

    let expected_fd = format!(
        "/Type /FontDescriptor /FontName /{} /Flags {} /FontBBox [{} {} {} {}] /ItalicAngle 0 /Ascent {} /Descent {} /CapHeight {} /StemV {} /FontFile2 ",
        expected_info.postscript_name,
        expected_info.flags,
        expected_info.bbox_1000[0],
        expected_info.bbox_1000[1],
        expected_info.bbox_1000[2],
        expected_info.bbox_1000[3],
        expected_info.ascender_1000,
        expected_info.descender_1000,
        expected_info.cap_height_1000,
        expected_info.stem_v
    );
    assert!(all_objs.contains(&expected_fd), "missing or mismatched /FontDescriptor:\nexpected fragment: {expected_fd}\nactual:\n{all_objs}");

    let (_, ff2_dict, ff2_decoded) =
        parsed.streams.iter().find(|(_, dict, _)| dict.contains("/Length1 ")).expect("missing /FontFile2 stream with /Length1");
    assert!(ff2_dict.contains("/Filter /FlateDecode"), "/FontFile2 must be FlateDecode compressed");
    let declared_len1 = extract_pdf_int(ff2_dict, "/Length1 ").expect("/Length1 integer");
    assert_eq!(declared_len1, ttf_bytes.len());
    assert_eq!(*ff2_decoded, ttf_bytes, "decompressed /FontFile2 must round-trip identically to input SFNT");
    assert!(ff2_decoded.starts_with(&[0x00, 0x01, 0x00, 0x00]), "decompressed /FontFile2 must have SFNT 0x00010000 magic");
    let reparsed_info = parse_truetype_font_info(ff2_decoded).expect("round-trip SFNT parse");
    assert_eq!(reparsed_info, expected_info);

    let page_stream = String::from_utf8(parsed.page_content_streams()[0].2.clone()).expect("UTF-8 page stream");
    assert!(page_stream.contains("/F6 12 Tf"), "regular text must select embedded Type0 font /F6");
    let decoded_text = parsed.decode_page_text(0);
    assert!(
        decoded_text.contains("Dose-Response: IC") && decoded_text.contains("= 2.4 ± 0.3 µM (α = 0.05)"),
        "ToUnicode CMap must decode embedded Type0 text: {decoded_text}"
    );

    // With compress_streams=false, page stream is raw while /FontFile2 stays FlateDecode compressed.
    let raw_opts = PdfExportOptions { compress_streams: false, ..opts };
    let raw_pdf = render_pdf(&scene, &raw_opts).expect("render uncompressed page stream with embedded TTF");
    let raw_parsed = parse_pdf_strict(&raw_pdf, b"%PDF-1.7\n").expect("parse raw stream PDF");
    let (_, _, raw_ff2) = raw_parsed.streams.iter().find(|(_, dict, _)| dict.contains("/Length1 ")).expect("/FontFile2 in raw mode");
    assert_eq!(raw_ff2, &ttf_bytes);
}

#[test]
fn invalid_embedded_ttf_falls_back_cleanly_to_core14() {
    let scene = sample_scientific_scene("Fallback On Invalid TTF");
    for bad_bytes in [Vec::new(), b"not-a-valid-sfnt".to_vec(), b"OTTO\x00\x01\x00\x00invalid".to_vec()] {
        let opts = PdfExportOptions { embedded_truetype_font: Some(bad_bytes), ..PdfExportOptions::default() };
        let pdf = render_pdf(&scene, &opts).expect("graceful Core-14 fallback on invalid TTF");
        let parsed = parse_pdf_strict(&pdf, b"%PDF-1.7\n").expect("parse fallback PDF");
        let objs: String = parsed.objects.values().map(|b| String::from_utf8_lossy(b).into_owned()).collect::<Vec<_>>().join("\n");
        assert!(!objs.contains("/FontFile2"), "invalid TTF must not emit /FontFile2");
        assert!(objs.contains("/BaseFont /Helvetica"), "must fall back to Core-14 Helvetica");
    }
}

#[test]
fn invalid_embedded_ttf_keeps_caller_typography_and_reports_it() {
    // CB-1135: the `*_with_typography` entrypoints must not swap the caller's faces for Core-14
    // when `embedded_truetype_font` is unparsable, and a valid override keeps caller fallbacks.
    use curvebook_pdf::render_pdf_with_typography;
    use curvebook_text::{ExportFallbackEvent, ExportTypography, FontFallbackSource};

    let caller_font = build_synthetic_sfnt("CallerSans", "CallerSans-Regular", &[(0x0020, 280), (0x0041, 600), (0x0042, 620)], false, false);
    let caller = ExportTypography::from_export_faces(&[("CallerSans-Regular.ttf", &caller_font)]).without_fallbacks();
    let text_scene = |text: &str| {
        let mut scene = ChartScene::new("cb-1135", "Caller typography", 300.0, 120.0, Some(Rgba8::WHITE));
        scene.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: RichText::plain(text),
            anchor_pt: PointPt::new(20.0, 60.0),
            anchor: TextAnchor::Start,
            font_size_pt: 12.0,
            rotation_deg: 0.0,
            color: Rgba8::BLACK,
        }));
        scene
    };
    let base_opts = PdfExportOptions { compress_streams: false, outline_text: false, ..PdfExportOptions::default() };

    let bad_opts = PdfExportOptions { embedded_truetype_font: Some(b"not-a-valid-sfnt".to_vec()), ..base_opts.clone() };
    let mut events: Vec<ExportFallbackEvent> = Vec::new();
    let pdf = render_pdf_with_typography(&text_scene("AB"), &bad_opts, &caller, Some(&mut events)).expect("render with rejected font");
    let parsed = parse_pdf_strict(&pdf, b"%PDF-1.7\n").expect("parse rejected-font PDF");
    let objs: String = parsed.objects.values().map(|b| String::from_utf8_lossy(b).into_owned()).collect::<Vec<_>>().join("\n");
    assert!(objs.contains("CallerSans-Regular") && objs.contains("/FontFile2"), "caller typography must be embedded:\n{objs}");
    assert!(!objs.contains("/BaseFont /Helvetica"), "must not fall back to Core-14 Helvetica");
    let rejected: Vec<_> = events.iter().filter(|ev| ev.source == FontFallbackSource::RejectedEmbeddedFont).collect();
    assert_eq!(rejected.len(), 1, "rejected font must be reported once: {events:?}");
    assert_eq!(rejected.first().map(|ev| ev.char_count), Some(0));

    // A valid override replaces the primary face but keeps the caller's `without_fallbacks()`.
    let good_opts = PdfExportOptions { embedded_truetype_font: Some(caller_font.clone()), ..base_opts };
    let mut good_events: Vec<ExportFallbackEvent> = Vec::new();
    let _ = render_pdf_with_typography(&text_scene("A\u{4e2d}"), &good_opts, &caller, Some(&mut good_events)).expect("render with valid font");
    assert!(
        good_events.iter().all(|ev| !matches!(ev.source, FontFallbackSource::HostSystemFont { .. } | FontFallbackSource::RuntimeFontsDir { .. })),
        "valid override must keep the caller's cleanroom-only fallbacks: {good_events:?}"
    );
}

#[test]
fn empty_bundled_fonts_core14_and_outlined_fallback_is_fast() {
    let scene1 = sample_scientific_scene("Fallback Page 1");
    let scene2 = sample_scientific_scene("Fallback Page 2");
    let opts = PdfExportOptions { embedded_truetype_font: None, ..PdfExportOptions::default() };
    let pdf = render_pdf_pages(&[scene1.clone(), scene2.clone()], &opts).expect("render fallback PDF");
    let parsed = parse_pdf_strict(&pdf, b"%PDF-1.7\n").expect("parse multi-page fallback PDF");
    let objs: String = parsed.objects.values().map(|b| String::from_utf8_lossy(b).into_owned()).collect::<Vec<_>>().join("\n");
    assert_eq!(parsed.page_content_streams().len(), 2, "expected 2 fallback pages");
    if BUNDLED_FONTS.is_empty() {
        assert!(!objs.contains("/Subtype /TrueType") && !objs.contains("/FontFile2"), "empty BUNDLED_FONTS must stay Core-14");
        assert!(objs.contains("/BaseFont /Helvetica /Encoding /WinAnsiEncoding") && objs.contains("/BaseFont /Symbol >>"));
        assert!(parsed.objects.len() <= 20 && pdf.len() < 16_384, "Core-14 2-page PDF bounded: {} objs, {} B", parsed.objects.len(), pdf.len());
    }
    let outline_opts = PdfExportOptions { outline_text: true, ..opts };
    let outlined_pdf = render_pdf_pages(&[scene1, scene2], &outline_opts).expect("render outlined fallback PDF");
    let outlined_parsed = parse_pdf_strict(&outlined_pdf, b"%PDF-1.7\n").expect("parse outlined fallback PDF");
    let p1_outlined = String::from_utf8(outlined_parsed.streams[0].2.clone()).expect("UTF-8 stream");
    assert!(!p1_outlined.contains(" Tj\n"));
    assert!(p1_outlined.contains(" m\n") && p1_outlined.contains("f\n") && outlined_parsed.objects.len() <= 20);
}

#[test]
fn rtl_arabic_and_hebrew_labels_shape_in_visual_order() {
    let mut scene = ChartScene::new("graph-rtl", "BiDi RTL Labels", 440.0, 260.0, Some(Rgba8::WHITE));
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("שלום 2026"),
        anchor_pt: PointPt::new(220.0, 60.0),
        anchor: TextAnchor::Middle,
        font_size_pt: 12.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("مرحبا (12.5)"),
        anchor_pt: PointPt::new(220.0, 100.0),
        anchor: TextAnchor::Middle,
        font_size_pt: 12.0,
        rotation_deg: 0.0,
        color: OKABE_ITO_BLUE,
    }));
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: parse_markup("<b>שלום</b> <i>עולם</i>"),
        anchor_pt: PointPt::new(40.0, 140.0),
        anchor: TextAnchor::Start,
        font_size_pt: 11.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: parse_markup("IC<sub>50</sub> = שלום"),
        anchor_pt: PointPt::new(40.0, 180.0),
        anchor: TextAnchor::Start,
        font_size_pt: 11.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));

    // Selectable text mode (with embedded TTF) verifies visual LTR ordering of mixed runs & styles.
    let sel_opts = PdfExportOptions { embedded_truetype_font: Some(build_minimal_truetype_font()), ..PdfExportOptions::default() };
    let sel_pdf = render_pdf(&scene, &sel_opts).expect("selectable RTL PDF");
    let sel_parsed = parse_pdf_strict(&sel_pdf, b"%PDF-1.7\n").expect("parse selectable RTL PDF");
    let sel_stream = String::from_utf8(sel_parsed.page_content_streams()[0].2.clone()).expect("UTF-8 page stream");
    let sel_decoded = sel_parsed.decode_page_text(0);

    // Selectable mode must NEVER silently replace non-WinAnsi glyphs with `?`.
    assert!(!sel_decoded.contains('?'), "non-WinAnsi characters must never produce `?` placeholders in PDF:\n{sel_decoded}");

    // Decode each Type0 `<hex> Tj` run together with its exact byte span inside `sel_stream` so we
    // verify both relative visual order AND intervening vector glyph outlines between runs.
    let tu_maps = sel_parsed.tounicode_maps_by_font_obj();
    let page_dict = sel_parsed
        .objects
        .values()
        .find_map(|b| {
            let t = String::from_utf8_lossy(b);
            ((t.contains("/Type /Page\n") || t.contains("/Type /Page ")) && !t.contains("/Type /Pages")).then(|| t.into_owned())
        })
        .expect("page dict");
    let mut tag_to_cmap = std::collections::BTreeMap::new();
    if let Some((_, after_font)) = page_dict.split_once("/Font <<")
        && let Some((font_block, _)) = after_font.split_once(">>")
    {
        let toks: Vec<&str> = font_block.split_whitespace().collect();
        let mut i = 0;
        while i + 3 < toks.len() {
            if let Some(tag) = toks[i].strip_prefix('/')
                && toks[i + 2] == "0"
                && toks[i + 3] == "R"
                && let Ok(obj_id) = toks[i + 1].parse::<usize>()
            {
                if let Some(cmap) = tu_maps.get(&obj_id) {
                    tag_to_cmap.insert(tag.to_owned(), cmap);
                }
                i += 4;
            } else {
                i += 1;
            }
        }
    }
    let mut tj_runs: Vec<(usize, usize, String)> = Vec::new();
    let mut active_tag = String::new();
    let mut byte_off = 0usize;
    for line in sel_stream.split_inclusive('\n') {
        let trimmed = line.trim();
        let start = byte_off;
        let end = byte_off + line.len();
        byte_off = end;
        if let Some(rest) = trimmed.strip_prefix('/')
            && trimmed.ends_with(" Tf")
            && let Some((tag, _)) = rest.split_once(' ')
        {
            active_tag = tag.to_owned();
        } else if let Some(hex_body) = trimmed.strip_prefix('<').and_then(|s| s.strip_suffix("> Tj"))
            && let Some(cmap) = tag_to_cmap.get(&active_tag)
        {
            let mut decoded_run = String::new();
            for chunk in hex_body.as_bytes().chunks(4) {
                if let Ok(h) = std::str::from_utf8(chunk)
                    && let Ok(cid) = u16::from_str_radix(h, 16)
                    && let Some(s) = cmap.get(&cid)
                {
                    decoded_run.push_str(s);
                }
            }
            tj_runs.push((start, end, decoded_run));
        }
    }
    let find_run = |needle: &str, after_byte: usize| -> (usize, usize) {
        tj_runs
            .iter()
            .find(|&&(s, _, ref txt)| s >= after_byte && txt == needle)
            .map(|&(s, e, _)| (s, e))
            .unwrap_or_else(|| panic!("expected decoded Type0 Tj run {needle:?} after byte {after_byte}; runs={tj_runs:?}"))
    };

    // In "שלום 2026" (RTL base), "2026" renders visually to the left of the outlined Hebrew glyphs.
    let (pos_2026, end_2026) = find_run("2026", 0);
    let (pos_12_5, end_12_5) = find_run("12.5", end_2026);
    assert!(pos_2026 < pos_12_5, "2026 must precede 12.5 in stream order");
    assert!(sel_stream.get(end_2026..pos_12_5).is_some_and(|s| s.contains(" m\n")), "Hebrew word after 2026 must emit vector glyph outlines");

    // Between "12.5" and "IC", we have outlined Arabic glyphs for "مرحبا", then the
    // "<b>שלום</b> <i>עולם</i>" line at y=140.0 (PDF y=120.000) containing outlined "עולם",
    // selectable separating space, and outlined "שלום".
    let (pos_ic, end_ic) = find_run("IC", end_12_5);
    assert!(pos_12_5 < pos_ic, "12.5 must precede IC in stream order");
    let mid_seg = sel_stream.get(end_12_5..pos_ic).expect("mid_seg slice");
    let tm_rel = mid_seg.find("120 Tm").expect("space Tm at PDF y=120");
    let tm_abs = end_12_5 + tm_rel;
    let before_space = sel_stream.get(end_12_5..tm_abs).expect("before_space slice");
    assert!(before_space.contains(" m\n"), "outlined glyphs for Arabic and italic Hebrew word must precede separating space");
    let (pos_space, end_space) = find_run(" ", tm_abs);
    assert!(pos_space < pos_ic, "separating space between visual RTL words must precede IC");
    assert!(
        sel_stream.get(end_space..pos_ic).is_some_and(|s| s.contains(" m\n")),
        "bold Hebrew word must emit outlined glyphs after separating space"
    );

    // In "IC<sub>50</sub> = שלום", "IC", subscript "50", and " = " stay selectable while Hebrew outlines follow.
    let (pos_50, end_50) = find_run("50", end_ic);
    let (pos_eq, end_eq) = find_run(" = ", end_50);
    assert!(pos_ic < pos_50 && pos_50 < pos_eq, "IC, 50, and ' = ' must appear in visual order");
    assert!(sel_stream.get(end_eq..).is_some_and(|s| s.contains(" m\n")), "Hebrew word after `IC_50 = ` must emit outlined glyphs");

    // Outlined text mode: with `TextAnchor::Start` at x=20, visual RTL reordering places `"2026"` at x=20
    // (identical to rendering `"2026"` alone) followed to the right by the 4 Hebrew glyphs.
    let mut digits_only_scene = ChartScene::new("graph-rtl-digits", "Digits Control", 320.0, 120.0, Some(Rgba8::WHITE));
    digits_only_scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("2026"),
        anchor_pt: PointPt::new(20.0, 60.0),
        anchor: TextAnchor::Start,
        font_size_pt: 12.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));
    let mut hebrew_num_scene = ChartScene::new("graph-rtl-outline", "RTL Outlined", 320.0, 120.0, Some(Rgba8::WHITE));
    hebrew_num_scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("שלום 2026"),
        anchor_pt: PointPt::new(20.0, 60.0),
        anchor: TextAnchor::Start,
        font_size_pt: 12.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));
    let out_opts = PdfExportOptions { outline_text: true, ..PdfExportOptions::default() };
    let digits_pdf = render_pdf(&digits_only_scene, &out_opts).expect("outlined digits PDF");
    let digits_parsed = parse_pdf_strict(&digits_pdf, b"%PDF-1.7\n").expect("parse digits PDF");
    let digits_stream = super::strip_actual_text_lines(&String::from_utf8(digits_parsed.streams[0].2.clone()).expect("UTF-8 digits stream"));

    let out_pdf = render_pdf(&hebrew_num_scene, &out_opts).expect("outlined RTL PDF");
    let out_parsed = parse_pdf_strict(&out_pdf, b"%PDF-1.7\n").expect("parse outlined RTL PDF");
    let out_stream = super::strip_actual_text_lines(&String::from_utf8(out_parsed.streams[0].2.clone()).expect("UTF-8 outlined stream"));
    let q_count = out_stream.lines().filter(|l| *l == "q").count();
    let big_q_count = out_stream.lines().filter(|l| *l == "Q").count();
    assert_eq!(q_count, big_q_count, "graphics state stack must stay balanced");
    assert!(out_stream.starts_with(&digits_stream), "RTL outlined stream must emit '2026' first (at left anchor x=20)");
    assert!(out_stream.len() > digits_stream.len(), "RTL outlined stream must append Hebrew glyphs to the right of '2026'");
}

#[test]
fn non_winansi_cjk_cyrillic_and_hebrew_never_substitute_question_marks() {
    let mut scene = ChartScene::new("non-winansi", "Non-WinAnsi Labels", 420.0, 260.0, Some(Rgba8::WHITE));
    for (idx, (label, anchor, rot, color)) in [
        ("濃度 (nM)", TextAnchor::Start, 0.0, Rgba8::BLACK),
        ("Концентрация", TextAnchor::Middle, 0.0, OKABE_ITO_BLUE),
        ("שלום", TextAnchor::End, 0.0, Rgba8::BLACK.with_alpha(128)),
        ("Why? 濃度<sup>2</sup>", TextAnchor::Start, 35.0, Rgba8::BLACK),
    ]
    .into_iter()
    .enumerate()
    {
        scene.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: parse_markup(label),
            anchor_pt: PointPt::new(80.0, 45.0 + (idx as f64) * 45.0),
            anchor,
            font_size_pt: 12.0,
            rotation_deg: rot,
            color,
        }));
    }

    for embedded in [None, Some(build_minimal_truetype_font())] {
        let opts = PdfExportOptions { compress_streams: false, outline_text: false, embedded_truetype_font: embedded, ..PdfExportOptions::default() };
        let bytes = render_pdf(&scene, &opts).expect("render non-WinAnsi selectable PDF");
        let parsed = parse_pdf_strict(&bytes, b"%PDF-1.7\n").expect("strict PDF parse");
        let stream = String::from_utf8(parsed.page_content_streams()[0].2.clone()).expect("UTF-8 stream");
        let decoded = parsed.decode_page_text(0);

        // Never emit `?` placeholder substitutions for non-WinAnsi/non-Symbol scripts.
        for bad in ["??", "????", "????????????", "? "] {
            assert!(!decoded.split('|').any(|seg| seg == bad), "unexpected placeholder {bad} in decoded PDF text:\n{decoded}");
        }

        // Literal ASCII runs remain selectable (including literal `?` in `Why?`).
        assert!(decoded.contains(" (nM)|"), "expected selectable ` (nM)` suffix:\n{decoded}");
        assert!(decoded.contains("Why? |"), "expected literal `?` preserved in `Why? `:\n{decoded}");
        assert!(decoded.contains("2|"), "expected selectable superscript `2`:\n{decoded}");
        assert!(stream.contains("/GSa128 gs"), "expected semi-transparent outlined alpha state:\n{stream}");

        // Outlined glyph contours must be emitted outside `BT ... ET` with balanced `q`/`Q`.
        assert!(stream.contains(" m\n") && (stream.contains("f\n") || stream.contains("S\n")));
        let q_count = stream.lines().filter(|l| *l == "q").count();
        let big_q_count = stream.lines().filter(|l| *l == "Q").count();
        assert_eq!(q_count, big_q_count, "graphics state `q`/`Q` must balance");
        let bt_count = stream.lines().filter(|l| *l == "BT").count();
        let et_count = stream.lines().filter(|l| *l == "ET").count();
        assert_eq!(bt_count, et_count, "text block `BT`/`ET` must balance");
        assert!(bt_count > 0);
    }
}

#[test]
fn cld_compiled_graph_exports_deterministic_pdf17_with_selectable_and_outlined_letters() {
    use curvebook_chart::compile_graph;
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, Cell, ColumnDesignHint, ColumnTable, CompactLetterDisplaySpec, DataSheet, GraphSheet, OneWayAnovaSpec,
        PairwiseComparisonRecord, PairwiseDisplayMode, ProjectDocument, ResultSheet, ResultStatus, SheetId, TableArchetype,
    };

    let mut table = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 4).expect("column table");
    table.data_sets[0].title = String::from("Ctrl");
    table.data_sets[1].title = String::from("Mid");
    table.data_sets[2].title = String::from("High");
    for (c, base) in [(0, 10.0), (1, 14.0), (2, 22.0)] {
        table.data_sets[c].cells =
            vec![vec![Cell::number(base - 1.0)], vec![Cell::number(base)], vec![Cell::number(base + 1.0)], vec![Cell::number(base)]].into();
    }
    let ds = DataSheet::new(SheetId::new("col-cld"), "Treatment", TableArchetype::Column(table)).expect("ds");
    let spec =
        AnalysisSpec::new(SheetId::new("res-cld"), SheetId::new("col-cld"), AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).expect("spec");
    let mut res = ResultSheet::new(spec).expect("res");
    res.status = ResultStatus::UpToDate;
    res.pairwise_comparisons = vec![
        PairwiseComparisonRecord {
            group_a: 0,
            group_b: 1,
            label_a: String::from("Ctrl"),
            label_b: String::from("Mid"),
            estimate_diff: Some(-4.0),
            raw_p_or_q: 0.14,
            is_fdr_q: false,
            significant: false,
        },
        PairwiseComparisonRecord {
            group_a: 0,
            group_b: 2,
            label_a: String::from("Ctrl"),
            label_b: String::from("High"),
            estimate_diff: Some(-12.0),
            raw_p_or_q: 0.001,
            is_fdr_q: false,
            significant: true,
        },
        PairwiseComparisonRecord {
            group_a: 1,
            group_b: 2,
            label_a: String::from("Mid"),
            label_b: String::from("High"),
            estimate_diff: Some(-8.0),
            raw_p_or_q: 0.12,
            is_fdr_q: false,
            significant: false,
        },
    ];

    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("graph-cld"), &ds).expect("gs");
    gs.spec.title = String::from("CLD PDF 1.7 Figure");
    gs.spec.compact_letter_display = Some(CompactLetterDisplaySpec::new(SheetId::new("res-cld")));
    gs.spec.pairwise_display_mode = PairwiseDisplayMode::CompactLetterDisplayOnly;

    let mut gs_ctl = gs.clone();
    gs_ctl.spec.pairwise_display_mode = PairwiseDisplayMode::BracketsOnly;
    gs_ctl.spec.compact_letter_display = None;

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds).expect("add ds");
    doc.add_result_sheet(res).expect("add res");
    doc.add_graph_sheet(gs.clone()).expect("add gs");

    let scene_cld = compile_graph(&gs, &doc).expect("compile cld scene");
    let scene_ctl = compile_graph(&gs_ctl, &doc).expect("compile control scene");

    for embedded in [None, Some(build_minimal_truetype_font())] {
        let sel_opts = PdfExportOptions {
            version: PdfVersion::Pdf17,
            compress_streams: true,
            outline_text: false,
            embedded_truetype_font: embedded.clone(),
            ..PdfExportOptions::default()
        };
        let pdf_1 = render_pdf(&scene_cld, &sel_opts).expect("first cld pdf");
        let pdf_2 = render_pdf(&scene_cld, &sel_opts).expect("second cld pdf");
        assert_eq!(pdf_1, pdf_2, "%PDF-1.7 CLD output must be byte-deterministic");

        let parsed = parse_pdf_strict(&pdf_1, b"%PDF-1.7\n").expect("strict %PDF-1.7 parse");
        let decoded = parsed.decode_page_text(0);

        assert!(decoded.contains("a|"), "missing `a` in %PDF-1.7 decoded text: {decoded}");
        assert!(decoded.contains("ab|"), "missing `ab` in %PDF-1.7 decoded text: {decoded}");
        assert!(decoded.contains("b|"), "missing `b` in %PDF-1.7 decoded text: {decoded}");

        let pdf_ctl = render_pdf(&scene_ctl, &sel_opts).expect("control pdf");
        let parsed_ctl = parse_pdf_strict(&pdf_ctl, b"%PDF-1.7\n").expect("strict control %PDF-1.7 parse");
        let decoded_ctl = parsed_ctl.decode_page_text(0);
        assert!(!decoded_ctl.contains("ab|"), "control PDF must not emit CLD `ab`: {decoded_ctl}");
    }

    let out_opts = PdfExportOptions { version: PdfVersion::Pdf17, outline_text: true, ..PdfExportOptions::default() };
    let out_pdf = render_pdf(&scene_cld, &out_opts).expect("outlined cld pdf");
    let out_parsed = parse_pdf_strict(&out_pdf, b"%PDF-1.7\n").expect("strict outlined %PDF-1.7 parse");
    let out_stream = String::from_utf8(out_parsed.streams[0].2.clone()).expect("UTF-8 outlined stream");
    let q_count = out_stream.lines().filter(|l| *l == "q").count();
    let big_q_count = out_stream.lines().filter(|l| *l == "Q").count();
    assert_eq!(q_count, big_q_count, "outlined graphics stack q/Q must balance");
    assert!(!out_stream.contains(" Tj\n"), "outlined PDF must not emit Tj text operators");
}

#[test]
fn pdf17_prunes_unreferenced_fonts_and_omits_font_dict_when_outlined() {
    let mut ascii_scene = ChartScene::new("graph-pruned", "ASCII TrueType", 320.0, 220.0, Some(Rgba8::WHITE));
    ascii_scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: parse_markup("Linear Calibration"),
        anchor_pt: PointPt::new(160.0, 40.0),
        anchor: TextAnchor::Middle,
        font_size_pt: 12.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));

    let find_page_dict = |parsed: &ParsedPdf| -> String {
        parsed
            .objects
            .values()
            .map(|b| String::from_utf8_lossy(b).into_owned())
            .find(|s| s.contains("/Type /Page ") || s.contains("/Type /Page\n"))
            .expect("missing /Type /Page object")
    };

    // 1. Outlined PDF must omit `/Font << ... >>` from the Page `/Resources` dictionary completely.
    let out_opts = PdfExportOptions { version: PdfVersion::Pdf17, outline_text: true, ..PdfExportOptions::default() };
    let out_pdf = render_pdf(&ascii_scene, &out_opts).expect("outlined pdf");
    let out_parsed = parse_pdf_strict(&out_pdf, b"%PDF-1.7\n").expect("strict outlined pdf");
    let out_page = find_page_dict(&out_parsed);
    assert!(!out_page.contains("/Font"), "outlined Page /Resources must omit unused /Font dict:\n{out_page}");

    // 2. Embedded TrueType ASCII PDF must list only `/F5` and omit unused Core-14 Type 1 font refs (`/F1`..`/F4`).
    let ttf_opts = PdfExportOptions {
        version: PdfVersion::Pdf17,
        outline_text: false,
        embedded_truetype_font: Some(build_minimal_truetype_font()),
        ..PdfExportOptions::default()
    };
    let ttf_pdf = render_pdf(&ascii_scene, &ttf_opts).expect("ttf pdf");
    let ttf_parsed = parse_pdf_strict(&ttf_pdf, b"%PDF-1.7\n").expect("strict ttf pdf");
    let ttf_page = find_page_dict(&ttf_parsed);
    assert!(ttf_page.contains("/F6 "), "expected embedded TrueType `/F6` reference in Page /Resources:\n{ttf_page}");
    for unused in ["/F1 ", "/F2 ", "/F3 ", "/F4 ", "/F5 "] {
        assert!(!ttf_page.contains(unused), "unreferenced Core-14 font {unused} leaked into Page /Resources:\n{ttf_page}");
    }
}

#[test]
fn pdf_selectable_invisible_midline_span_preserves_cursor_advance() {
    use curvebook_text::RichSpan;

    let mut scene = ChartScene::new("pdf-invis-span", "Invisible Span Advance", 240.0, 100.0, Some(Rgba8::WHITE));
    let mut rich = RichText::default();
    rich.spans.push(RichSpan::plain("Left"));
    let mut gap = RichSpan::plain("HIDDEN_GAP");
    gap.color = Some(Rgba8::rgba(0, 0, 0, 0));
    rich.spans.push(gap);
    rich.spans.push(RichSpan::plain("Right"));

    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich,
        anchor_pt: PointPt::new(20.0, 50.0),
        anchor: TextAnchor::Start,
        font_size_pt: 12.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));

    let opts = PdfExportOptions { version: PdfVersion::Pdf17, compress_streams: false, outline_text: false, ..PdfExportOptions::default() };
    let bytes = render_pdf(&scene, &opts).expect("render pdf");
    let parsed = parse_pdf_strict(&bytes, b"%PDF-1.7\n").expect("strict pdf parse");
    let page_streams = parsed.page_content_streams();
    let stream = String::from_utf8(page_streams[0].2.clone()).expect("UTF-8 stream");

    let decoded = parsed.decode_page_text(0);
    assert!(!decoded.contains("HIDDEN_GAP"), "0-alpha span must not emit literal text:\n{decoded}");
    assert!(decoded.contains("Left|") && decoded.contains("Right|"), "Left and Right must remain selectable:\n{decoded}");
    assert_eq!(stream.matches("BT\n").count(), 2, "invisible mid-line span must close BT and open a new BT:\n{stream}");
    assert_eq!(stream.matches("ET\n").count(), 2, "invisible mid-line span must balance ET:\n{stream}");
    assert_eq!(stream.matches(" Tm\n").count(), 2, "invisible mid-line span must emit a new Tm before subsequent text:\n{stream}");
}

fn build_synthetic_sfnt(family: &str, postscript: &str, entries: &[(u16, u16)], is_bold: bool, is_italic: bool) -> Vec<u8> {
    let glyph_advances: Vec<u16> = entries.iter().map(|&(_, adv)| adv).collect();
    let cmap_entries: Vec<(u16, u16)> = entries.iter().enumerate().map(|(idx, &(cp, _))| (cp, u16::try_from(idx + 1).expect("gid"))).collect();
    build_synthetic_sfnt_ex(family, postscript, 1000, &glyph_advances, &cmap_entries, is_bold, is_italic)
}

fn build_synthetic_sfnt_ex(
    family: &str,
    postscript: &str,
    units_per_em: u16,
    glyph_advances: &[u16],
    cmap_entries: &[(u16, u16)],
    is_bold: bool,
    is_italic: bool,
) -> Vec<u8> {
    fn push_u16(buf: &mut Vec<u8>, v: u16) {
        buf.extend_from_slice(&v.to_be_bytes());
    }
    fn push_i16(buf: &mut Vec<u8>, v: i16) {
        buf.extend_from_slice(&v.to_be_bytes());
    }
    fn push_u32(buf: &mut Vec<u8>, v: u32) {
        buf.extend_from_slice(&v.to_be_bytes());
    }
    fn put(buf: &mut [u8], off: usize, bytes: &[u8]) {
        if let Some(dst) = buf.get_mut(off..off + bytes.len()) {
            dst.copy_from_slice(bytes);
        }
    }

    let num_glyphs = u16::try_from(glyph_advances.len() + 1).expect("glyph count");
    let mut head = vec![0u8; 54];
    put(&mut head, 0, &0x0001_0000u32.to_be_bytes());
    put(&mut head, 12, &0x5F0F_3CF5u32.to_be_bytes());
    put(&mut head, 18, &units_per_em.to_be_bytes());
    put(&mut head, 36, &0i16.to_be_bytes());
    put(&mut head, 38, &(-200i16).to_be_bytes());
    put(&mut head, 40, &900i16.to_be_bytes());
    put(&mut head, 42, &800i16.to_be_bytes());
    let mac_style: u16 = u16::from(is_bold) | (u16::from(is_italic) << 1);
    put(&mut head, 44, &mac_style.to_be_bytes());

    let mut hhea = vec![0u8; 36];
    put(&mut hhea, 0, &0x0001_0000u32.to_be_bytes());
    put(&mut hhea, 4, &800i16.to_be_bytes());
    put(&mut hhea, 6, &(-200i16).to_be_bytes());
    put(&mut hhea, 8, &90i16.to_be_bytes());
    put(&mut hhea, 34, &num_glyphs.to_be_bytes());

    let mut maxp = vec![0u8; 32];
    put(&mut maxp, 0, &0x0001_0000u32.to_be_bytes());
    put(&mut maxp, 4, &num_glyphs.to_be_bytes());
    put(&mut maxp, 6, &3u16.to_be_bytes());
    put(&mut maxp, 8, &1u16.to_be_bytes());

    let mut hmtx = Vec::with_capacity(usize::from(num_glyphs) * 4);
    push_u16(&mut hmtx, units_per_em / 2);
    push_i16(&mut hmtx, 0);
    for &adv in glyph_advances {
        push_u16(&mut hmtx, adv);
        push_i16(&mut hmtx, 20);
    }

    let mut glyf = Vec::new();
    let mut loca = Vec::with_capacity((usize::from(num_glyphs) + 1) * 2);
    push_u16(&mut loca, 0);
    for _ in glyph_advances {
        push_u16(&mut loca, u16::try_from(glyf.len() / 2).expect("loca"));
        for v in [1i16, 10, 0, 500, 700] {
            push_i16(&mut glyf, v);
        }
        push_u16(&mut glyf, 2);
        push_u16(&mut glyf, 0);
        glyf.extend_from_slice(&[0x37, 0x37, 0x37]);
        glyf.extend_from_slice(&[10, 20, 5]);
        glyf.extend_from_slice(&[10, 0, 25]);
        while !glyf.len().is_multiple_of(4) {
            glyf.push(0);
        }
    }
    push_u16(&mut loca, u16::try_from(glyf.len() / 2).expect("loca end"));

    let seg_count = u16::try_from(cmap_entries.len() + 1).expect("seg count");
    let seg_count_x2 = seg_count * 2;
    let mut search_range = 2u16;
    let mut entry_selector = 0u16;
    while search_range * 2 <= seg_count_x2 {
        search_range *= 2;
        entry_selector += 1;
    }
    let range_shift = seg_count_x2 - search_range;
    let mut sub4 = Vec::new();
    push_u16(&mut sub4, 4);
    push_u16(&mut sub4, 0);
    push_u16(&mut sub4, 0);
    push_u16(&mut sub4, seg_count_x2);
    push_u16(&mut sub4, search_range);
    push_u16(&mut sub4, entry_selector);
    push_u16(&mut sub4, range_shift);
    for &(cp, _) in cmap_entries {
        push_u16(&mut sub4, cp);
    }
    push_u16(&mut sub4, 0xFFFF);
    push_u16(&mut sub4, 0);
    for &(cp, _) in cmap_entries {
        push_u16(&mut sub4, cp);
    }
    push_u16(&mut sub4, 0xFFFF);
    for &(cp, gid) in cmap_entries {
        let delta = u16::try_from((i32::from(gid) - i32::from(cp)).rem_euclid(65_536)).expect("delta");
        push_u16(&mut sub4, delta);
    }
    push_u16(&mut sub4, 1);
    for _ in 0..seg_count {
        push_u16(&mut sub4, 0);
    }
    let sub4_len = u16::try_from(sub4.len()).expect("sub4 len");
    put(&mut sub4, 2, &sub4_len.to_be_bytes());
    let mut cmap = Vec::new();
    push_u16(&mut cmap, 0);
    push_u16(&mut cmap, 1);
    push_u16(&mut cmap, 3);
    push_u16(&mut cmap, 1);
    push_u32(&mut cmap, 12);
    cmap.extend_from_slice(&sub4);

    let fam_u16: Vec<u8> = family.encode_utf16().flat_map(u16::to_be_bytes).collect();
    let ps_u16: Vec<u8> = postscript.encode_utf16().flat_map(u16::to_be_bytes).collect();
    let mut name = Vec::new();
    push_u16(&mut name, 0);
    push_u16(&mut name, 2);
    push_u16(&mut name, 30);
    for (name_id, len, off) in [(1u16, fam_u16.len(), 0usize), (6u16, ps_u16.len(), fam_u16.len())] {
        push_u16(&mut name, 3);
        push_u16(&mut name, 1);
        push_u16(&mut name, 0x0409);
        push_u16(&mut name, name_id);
        push_u16(&mut name, u16::try_from(len).expect("name len"));
        push_u16(&mut name, u16::try_from(off).expect("name off"));
    }
    name.extend_from_slice(&fam_u16);
    name.extend_from_slice(&ps_u16);

    let mut post = vec![0u8; 32];
    put(&mut post, 0, &0x0003_0000u32.to_be_bytes());
    if is_italic {
        // -12.0 degrees in Fixed 16.16 format
        put(&mut post, 4, &((-12i32) << 16).to_be_bytes());
    }

    let mut os2 = vec![0u8; 96];
    put(&mut os2, 0, &4u16.to_be_bytes());
    let weight_class: u16 = if is_bold { 700 } else { 400 };
    put(&mut os2, 4, &weight_class.to_be_bytes());
    let fs_selection: u16 = match (is_bold, is_italic) {
        (false, false) => 0x0040,
        (true, false) => 0x0020,
        (false, true) => 0x0001,
        (true, true) => 0x0021,
    };
    put(&mut os2, 62, &fs_selection.to_be_bytes());
    put(&mut os2, 68, &800i16.to_be_bytes());
    put(&mut os2, 70, &(-200i16).to_be_bytes());
    put(&mut os2, 88, &700i16.to_be_bytes());

    let mut tables = vec![
        (*b"OS/2", os2),
        (*b"cmap", cmap),
        (*b"glyf", glyf),
        (*b"head", head),
        (*b"hhea", hhea),
        (*b"hmtx", hmtx),
        (*b"loca", loca),
        (*b"maxp", maxp),
        (*b"name", name),
        (*b"post", post),
    ];
    tables.sort_by_key(|(tag, _)| *tag);
    let num_tables = u16::try_from(tables.len()).expect("table count");
    let mut sr = 16u16;
    let mut es = 0u16;
    while sr * 2 <= num_tables * 16 {
        sr *= 2;
        es += 1;
    }
    let rs = num_tables * 16 - sr;
    let mut out = Vec::new();
    push_u32(&mut out, 0x0001_0000);
    push_u16(&mut out, num_tables);
    push_u16(&mut out, sr);
    push_u16(&mut out, es);
    push_u16(&mut out, rs);
    let mut offset = 12 + usize::from(num_tables) * 16;
    let mut offsets = Vec::with_capacity(tables.len());
    for (_, data) in &tables {
        offsets.push(offset);
        offset += (data.len() + 3) & !3;
    }
    for ((tag, data), off) in tables.iter().zip(offsets.iter()) {
        out.extend_from_slice(tag);
        push_u32(&mut out, 0);
        push_u32(&mut out, u32::try_from(*off).expect("table off"));
        push_u32(&mut out, u32::try_from(data.len()).expect("table len"));
    }
    for (_, data) in tables {
        out.extend_from_slice(&data);
        while !out.len().is_multiple_of(4) {
            out.push(0);
        }
    }
    out
}

#[test]
fn pdf_four_face_export_typography_embeds_only_used_styles_without_faux_stroke_or_slant() {
    use curvebook_pdf::render_pdf_with_typography;
    use curvebook_text::{ExportFallbackEvent, ExportTypography, FontFallbackSource};

    let ascii_a_z = &[(0x0020, 280), (0x0041, 600), (0x0042, 620), (0x0061, 520), (0x0062, 540)];
    let reg = build_synthetic_sfnt("ExportSans", "ExportSans-Regular", ascii_a_z, false, false);
    let bold = build_synthetic_sfnt("ExportSans", "ExportSans-Bold", &[(0x0020, 280), (0x0041, 720), (0x0042, 740)], true, false);
    let ital = build_synthetic_sfnt("ExportSans", "ExportSans-Italic", &[(0x0020, 280), (0x0041, 610), (0x0042, 630)], false, true);
    let bi = build_synthetic_sfnt("ExportSans", "ExportSans-BoldItalic", &[(0x0020, 280), (0x0041, 750), (0x0042, 770)], true, true);

    let typo = ExportTypography::from_export_faces(&[
        ("ExportSans-Regular.ttf", &reg),
        ("ExportSans-Bold.ttf", &bold),
        ("ExportSans-Italic.ttf", &ital),
        ("ExportSans-BoldItalic.ttf", &bi),
    ])
    .without_fallbacks();

    let opts = PdfExportOptions { compress_streams: false, outline_text: false, ..PdfExportOptions::default() };

    // 1. Regular-only figure embeds exactly 1 FontFile2 (/F6), not 4.
    let mut reg_scene = ChartScene::new("pdf-reg-only", "Regular Only", 300.0, 140.0, Some(Rgba8::WHITE));
    reg_scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("AB"),
        anchor_pt: PointPt::new(20.0, 60.0),
        anchor: TextAnchor::Start,
        font_size_pt: 12.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));
    let reg_pdf = render_pdf_with_typography(&reg_scene, &opts, &typo, None).expect("regular-only pdf");
    let reg_parsed = parse_pdf_strict(&reg_pdf, b"%PDF-1.7\n").expect("parse regular-only pdf");
    let reg_ff2_count = reg_parsed.streams.iter().filter(|(_, dict, _)| dict.contains("/Length1 ")).count();
    assert_eq!(reg_ff2_count, 1, "Regular-only scene must embed exactly 1 /FontFile2, got {reg_ff2_count}");

    // 2. Regular + Bold + Italic figure embeds exactly 3 /FontFile2 faces (/F6, /F7, /F8),
    //    uses real Bold and Italic without faux stroke (`2 Tr`) or faux slant (`0.212500`).
    let mut styled_scene = ChartScene::new("pdf-3-styles", "Three Styles", 320.0, 140.0, Some(Rgba8::WHITE));
    styled_scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: parse_markup("A <b>A</b> <i>B</i>"),
        anchor_pt: PointPt::new(20.0, 60.0),
        anchor: TextAnchor::Start,
        font_size_pt: 12.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));
    let styled_pdf = render_pdf_with_typography(&styled_scene, &opts, &typo, None).expect("3-style pdf");
    let styled_parsed = parse_pdf_strict(&styled_pdf, b"%PDF-1.7\n").expect("parse 3-style pdf");
    let styled_ff2_count = styled_parsed.streams.iter().filter(|(_, dict, _)| dict.contains("/Length1 ")).count();
    assert_eq!(styled_ff2_count, 3, "Regular+Bold+Italic scene must embed 3 /FontFile2 faces (not 4), got {styled_ff2_count}");
    let styled_stream = String::from_utf8(styled_parsed.page_content_streams()[0].2.clone()).expect("UTF-8 stream");
    assert!(styled_stream.contains("/F6 12 Tf"), "Regular must select /F6:\n{styled_stream}");
    assert!(styled_stream.contains("/F7 12 Tf"), "Bold must select /F7:\n{styled_stream}");
    assert!(styled_stream.contains("/F8 12 Tf"), "Italic must select /F8:\n{styled_stream}");
    assert!(!styled_stream.contains("/F9 "), "Unused BoldItalic /F9 must not be selected:\n{styled_stream}");
    assert!(!styled_stream.contains("2 Tr\n"), "Real Bold face must not use faux bold stroke:\n{styled_stream}");
    assert!(!styled_stream.contains("0.2125"), "Real Italic face must not use faux italic slant:\n{styled_stream}");

    // 3. Single-face custom TTF falls back to faux stroke (`2 Tr`) and faux slant (`0.2125`) and embeds 1 face.
    let custom_typo = ExportTypography::with_custom_ttf(&reg).expect("custom ttf").without_fallbacks();
    let custom_pdf = render_pdf_with_typography(&styled_scene, &opts, &custom_typo, None).expect("custom ttf pdf");
    let custom_parsed = parse_pdf_strict(&custom_pdf, b"%PDF-1.7\n").expect("parse custom ttf pdf");
    let custom_ff2_count = custom_parsed.streams.iter().filter(|(_, dict, _)| dict.contains("/Length1 ")).count();
    assert_eq!(custom_ff2_count, 1, "Single custom TTF must embed exactly 1 /FontFile2");
    let custom_stream = String::from_utf8(custom_parsed.page_content_streams()[0].2.clone()).expect("UTF-8 stream");
    assert!(custom_stream.contains("2 Tr\n"), "Single-face custom TTF must apply faux bold stroke:\n{custom_stream}");
    assert!(custom_stream.contains("0.2125"), "Single-face custom TTF must apply faux italic slant:\n{custom_stream}");

    // 4. Empty ExportTypography preserves Core-14 without /FontFile2 or /Subtype /TrueType.
    let empty_typo = ExportTypography::from_export_faces(&[]).without_fallbacks();
    let core14_pdf = render_pdf_with_typography(&styled_scene, &opts, &empty_typo, None).expect("core14 pdf");
    let core14_parsed = parse_pdf_strict(&core14_pdf, b"%PDF-1.7\n").expect("parse core14 pdf");
    let core14_objs: String = core14_parsed.objects.values().map(|b| String::from_utf8_lossy(b).into_owned()).collect::<Vec<_>>().join("\n");
    assert!(!core14_objs.contains("/FontFile2"), "empty typography must not emit /FontFile2");
    assert!(!core14_objs.contains("/Subtype /TrueType"), "empty typography must stay Core-14");

    // 5. Outlined fallback character records ExportFallbackEvent.
    let mut fb_scene = ChartScene::new("pdf-fb", "Fallback", 300.0, 120.0, Some(Rgba8::WHITE));
    fb_scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("A中"),
        anchor_pt: PointPt::new(20.0, 60.0),
        anchor: TextAnchor::Start,
        font_size_pt: 12.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));
    let mut fallbacks: Vec<ExportFallbackEvent> = Vec::new();
    let _ = render_pdf_with_typography(&fb_scene, &opts, &typo, Some(&mut fallbacks)).expect("fallback pdf");
    assert!(
        fallbacks.iter().any(|ev| ev.source == FontFallbackSource::CleanroomStrokeOutline && ev.sample_chars.contains(&'中')),
        "expected CleanroomStrokeOutline fallback for uncovered non-WinAnsi '中', got: {fallbacks:?}"
    );
}

#[test]
fn pdf_synthetic_custom_width_font_compile_draw_parity() {
    use curvebook_pdf::render_pdf_with_typography;
    use curvebook_text::{ExportTypography, measure_text_pt_with_typography};

    // Custom widths: 'A' = 900/1000 em, 'B' = 300/1000 em -> "AB" at 10pt = 12.0pt.
    let custom_bytes = build_synthetic_sfnt("WideNarrow", "WideNarrow-Regular", &[(0x0041, 900), (0x0042, 300)], false, false);
    let typo = ExportTypography::with_custom_ttf(&custom_bytes).expect("valid custom sfnt").without_fallbacks();
    let measured = measure_text_pt_with_typography(&RichText::plain("AB"), 10.0, &typo, None);
    assert!((measured.width_pt - 12.0).abs() < 1e-9, "expected 12.0pt width, got {}", measured.width_pt);

    let mut scene = ChartScene::new("pdf-parity", "Parity", 240.0, 120.0, Some(Rgba8::WHITE));
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("AB"),
        anchor_pt: PointPt::new(100.0, 60.0),
        anchor: TextAnchor::End,
        font_size_pt: 10.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("AB"),
        anchor_pt: PointPt::new(100.0, 80.0),
        anchor: TextAnchor::Middle,
        font_size_pt: 10.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));

    let opts = PdfExportOptions { compress_streams: false, outline_text: false, ..PdfExportOptions::default() };
    let pdf = render_pdf_with_typography(&scene, &opts, &typo, None).expect("render parity pdf");
    let parsed = parse_pdf_strict(&pdf, b"%PDF-1.7\n").expect("parse parity pdf");
    let stream = String::from_utf8(parsed.page_content_streams()[0].2.clone()).expect("UTF-8 stream");

    // End anchor at x=100 with 12.0pt width places Tm tx at 88; Middle anchor places tx at 94.
    assert!(stream.contains("88 60 Tm\n"), "End anchor Tm tx must equal 100 - 12 = 88:\n{stream}");
    assert!(stream.contains("94 40 Tm\n"), "Middle anchor Tm tx must equal 100 - 6 = 94:\n{stream}");
}

#[test]
fn pdf_missing_winansi_char_uses_runtime_fallback_parity_not_helvetica() {
    use curvebook_pdf::render_pdf_with_typography;
    use curvebook_text::{EXPORT_FONTS, ExportFallbackEvent, ExportTypography, FontFallbackSource, SystemFontSet, measure_text_pt_with_typography};

    // Custom --ttf-font covers 'A' (900/1000 em) and 'B' (300/1000 em), but lacks '€' (U+20AC).
    let primary_bytes = build_synthetic_sfnt("PrimaryNoEuro", "PrimaryNoEuro-Regular", &[(0x0041, 900), (0x0042, 300)], false, false);
    // Runtime fallback SFNT covers '€' (U+20AC) with a wide 1200/1000 em advance (Helvetica is 556/1000 em).
    let fallback_bytes = build_synthetic_sfnt("EuroFallback", "EuroFallback-Regular", &[(0x20AC, 1200)], false, false);
    let runtime_fb = SystemFontSet::from_sfnt_bytes(&[("EuroFallback.ttf", &fallback_bytes)]);
    let typo = ExportTypography::with_custom_ttf(&primary_bytes)
        .expect("valid custom primary sfnt")
        .with_fallbacks(runtime_fb, SystemFontSet::cleanroom_only());

    // Verify uses_bundled_export_faces() semantics (Finding #3).
    assert!(!typo.uses_bundled_export_faces(), "custom TTF typography must not claim bundled export faces");
    assert!(!ExportTypography::from_export_faces(&[]).uses_bundled_export_faces());
    assert_eq!(ExportTypography::bundled_only().uses_bundled_export_faces(), !EXPORT_FONTS.is_empty());

    // "A€B" at 10pt: 9.0 + 12.0 + 3.0 = 24.0pt (distinct from Helvetica's 5.56pt for '€').
    let measured = measure_text_pt_with_typography(&RichText::plain("A€B"), 10.0, &typo, None);
    assert!((measured.width_pt - 24.0).abs() < 1e-9, "expected 24.0pt measured width, got {}", measured.width_pt);

    let mut scene = ChartScene::new("pdf-euro-fb", "Euro Fallback Parity", 240.0, 120.0, Some(Rgba8::WHITE));
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("A€B"),
        anchor_pt: PointPt::new(100.0, 60.0),
        anchor: TextAnchor::End,
        font_size_pt: 10.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));

    let opts = PdfExportOptions { compress_streams: false, outline_text: false, ..PdfExportOptions::default() };
    let mut fallbacks: Vec<ExportFallbackEvent> = Vec::new();
    let pdf = render_pdf_with_typography(&scene, &opts, &typo, Some(&mut fallbacks)).expect("render euro fallback pdf");
    let parsed = parse_pdf_strict(&pdf, b"%PDF-1.7\n").expect("parse euro fallback pdf");
    let page_dict =
        parsed.objects.values().map(|b| String::from_utf8_lossy(b).into_owned()).find(|s| s.contains("/Type /Page ")).expect("page object");
    let stream = String::from_utf8(parsed.page_content_streams()[0].2.clone()).expect("UTF-8 stream");

    // End anchor at x=100 with 24.0pt width places 'A' at x = 100 - 24 = 76,
    // outlined '€' (12.0pt wide) at x = 85..97, and 'B' at x = 97.
    assert!(stream.contains("76 60 Tm\n"), "'A' must start at 100 - 24 = 76:\n{stream}");
    assert!(stream.contains("97 60 Tm\n"), "'B' must start at 76 + 9 + 12 = 97:\n{stream}");
    assert!(!stream.contains("/F1 "), "must not fall back to unembedded Core-14 Helvetica (/F1) for '€':\n{stream}");
    assert!(!page_dict.contains("/F1 "), "page /Resources must not reference unembedded Core-14 Helvetica (/F1):\n{page_dict}");
    assert!(
        fallbacks.iter().any(|ev| matches!(&ev.source, FontFallbackSource::RuntimeFontsDir { .. }) && ev.sample_chars.contains(&'€')),
        "expected RuntimeFontsDir fallback event for '€', got: {fallbacks:?}"
    );
}

#[test]
fn r32_2_unicode_type0_cidfont_tounicode_multipage_and_four_styles() {
    use curvebook_pdf::render_pdf_pages_with_typography;
    use curvebook_text::ExportTypography;

    const SAMPLE: &str = "α-synuclein β ≤ 5 µM ± 2 Ω Δ χ ∞ ≈ ≠ ≥ ° × ÷";
    let mut entries: Vec<(u16, u16)> = (0x0020u16..=0x007Eu16).map(|cp| (cp, 520)).collect();
    for ch in ['α', 'β', '≤', 'µ', '±', 'Ω', 'Δ', 'χ', '∞', '≈', '≠', '≥', '°', '×', '÷', 'é'] {
        entries.push((u16::try_from(u32::from(ch)).expect("BMP"), 610));
    }
    entries.sort_by_key(|&(cp, _)| cp);
    entries.dedup_by_key(|e| e.0);
    let reg = build_synthetic_sfnt("UniSci", "UniSci-Regular", &entries, false, false);
    let bold = build_synthetic_sfnt("UniSci", "UniSci-Bold", &entries, true, false);
    let ital = build_synthetic_sfnt("UniSci", "UniSci-Italic", &entries, false, true);
    let bi = build_synthetic_sfnt("UniSci", "UniSci-BoldItalic", &entries, true, true);

    let typo = ExportTypography::from_export_faces(&[
        ("UniSci-Regular.ttf", &reg),
        ("UniSci-Bold.ttf", &bold),
        ("UniSci-Italic.ttf", &ital),
        ("UniSci-BoldItalic.ttf", &bi),
    ])
    .without_fallbacks();

    let mut page1 = ChartScene::new("r32-2-p1", "Unicode Page 1", 440.0, 200.0, Some(Rgba8::WHITE));
    page1.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain(SAMPLE),
        anchor_pt: PointPt::new(20.0, 60.0),
        anchor: TextAnchor::Start,
        font_size_pt: 12.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));
    // Combining mark `e\u{0301}` normalizes via NFC to precomposed `é` (Type0 selectable),
    // while `q\u{0301}` has no NFC precomposed form and outlines cleanly without `?`.
    page1.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("e\u{0301} q\u{0301}"),
        anchor_pt: PointPt::new(20.0, 100.0),
        anchor: TextAnchor::Start,
        font_size_pt: 12.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));

    let mut page2 = ChartScene::new("r32-2-p2", "Unicode Page 2", 440.0, 200.0, Some(Rgba8::WHITE));
    page2.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: parse_markup("<b>Bold α</b> <i>Italic β</i> <b><i>BoldItalic Ω</i></b>"),
        anchor_pt: PointPt::new(20.0, 60.0),
        anchor: TextAnchor::Start,
        font_size_pt: 12.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));

    let opts = PdfExportOptions { version: PdfVersion::Pdf17, compress_streams: true, outline_text: false, ..PdfExportOptions::default() };
    let pdf = render_pdf_pages_with_typography(&[page1, page2], &opts, &typo, None).expect("render multipage Type0 PDF");
    let parsed = parse_pdf_strict(&pdf, b"%PDF-1.7\n").expect("strict parse multipage Type0 PDF");

    let all_objs: String = parsed.objects.values().map(|b| String::from_utf8_lossy(b).into_owned()).collect::<Vec<_>>().join("\n");
    assert!(!all_objs.contains("/BaseFont /Helvetica"), "embedded Type0 PDF must emit zero Standard-14 /Helvetica:\n{all_objs}");
    assert!(!all_objs.contains("/BaseFont /Symbol"), "embedded Type0 PDF must emit zero Standard-14 /Symbol:\n{all_objs}");
    assert!(!all_objs.contains("/Subtype /TrueType"), "embedded fonts must be Type0/CIDFontType2, not simple /Subtype /TrueType");
    assert_eq!(all_objs.matches("/Subtype /Type0").count(), 4, "all 4 used styles must emit /Subtype /Type0");
    assert_eq!(all_objs.matches("/Subtype /CIDFontType2").count(), 4, "all 4 used styles must emit /Subtype /CIDFontType2");
    assert_eq!(all_objs.matches("/Encoding /Identity-H").count(), 4);
    assert_eq!(all_objs.matches("/CIDToGIDMap ").count(), 4);
    assert!(!all_objs.contains("/CIDToGIDMap /Identity"), "Type0 faces must emit stream /CIDToGIDMap, not /Identity");
    assert_eq!(parsed.streams.iter().filter(|(_, dict, _)| dict.contains("/Length1 ")).count(), 4, "all 4 /FontFile2 streams present");

    let p1_stream = String::from_utf8(parsed.page_content_streams()[0].2.clone()).expect("p1 stream");
    let p2_stream = String::from_utf8(parsed.page_content_streams()[1].2.clone()).expect("p2 stream");
    assert!(!p2_stream.contains("2 Tr\n"), "4-face Type0 Bold must not use faux stroke");
    assert!(!p2_stream.contains("0.212500"), "4-face Type0 Italic must not use faux slant");
    assert!(p1_stream.contains(" m\n"), "non-NFC combining cluster q+U+0301 must emit vector outline");

    let p1_text = parsed.decode_page_text(0);
    let p2_text = parsed.decode_page_text(1);
    assert!(p1_text.contains(SAMPLE), "ToUnicode CMap must round-trip full Greek + scientific symbols:\n{p1_text}");
    assert!(p1_text.contains('é'), "NFC-normalized e+U+0301 -> é must round-trip via ToUnicode:\n{p1_text}");
    assert!(
        p2_text.contains("Bold α") && p2_text.contains("Italic β") && p2_text.contains("BoldItalic Ω"),
        "all 4 styles must round-trip via ToUnicode:\n{p2_text}"
    );
}

#[test]
fn r32_2_staged_liberation_sans_zero_std14_and_pdftotext_extraction() {
    use curvebook_text::ExportTypography;

    let typo = ExportTypography::global_default();
    if !typo.has_primary_face() {
        Requirement::new("CURVEBOOK_REQUIRE_EXPORT_FONTS")
            .skip("r32_2_staged_liberation_sans_zero_std14_and_pdftotext_extraction", "no staged export font loaded");
        return;
    }

    const SAMPLE: &str = "α-synuclein β ≤ 5 µM (μ) ± 2 Ω Δ χ ∞ ≈ ≠ ≥ ° × ÷";
    let mut scene = ChartScene::new("r32-2-liberation", "Liberation Sans Unicode PDF", 480.0, 180.0, Some(Rgba8::WHITE));
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain(SAMPLE),
        anchor_pt: PointPt::new(20.0, 60.0),
        anchor: TextAnchor::Start,
        font_size_pt: 12.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: parse_markup("<b>Bold α</b> <i>Italic β</i> <b><i>BoldItalic Ω</i></b>"),
        anchor_pt: PointPt::new(20.0, 100.0),
        anchor: TextAnchor::Start,
        font_size_pt: 12.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));

    let pdf = render_pdf(&scene, &PdfExportOptions::default()).expect("render staged Liberation Sans PDF");
    let parsed = parse_pdf_strict(&pdf, b"%PDF-1.7\n").expect("strict parse staged PDF");
    let all_objs: String = parsed.objects.values().map(|b| String::from_utf8_lossy(b).into_owned()).collect::<Vec<_>>().join("\n");
    assert!(!all_objs.contains("/BaseFont /Helvetica"), "staged Liberation Sans PDF must contain zero /Helvetica:\n{all_objs}");
    assert!(!all_objs.contains("/BaseFont /Symbol"), "staged Liberation Sans PDF must contain zero /Symbol:\n{all_objs}");
    assert!(all_objs.contains("/Subtype /Type0") && all_objs.contains("/Subtype /CIDFontType2") && all_objs.contains("/Encoding /Identity-H"));

    let decoded = parsed.decode_page_text(0);
    assert!(decoded.contains("α-synuclein β ≤ 5 \u{00B5}M (\u{03BC}) ± 2 Ω"), "ToUnicode CMap must decode staged PDF text:\n{decoded}");

    // If poppler's `pdftotext` is installed, verify real external text extraction!
    if let Ok(check) = std::process::Command::new("pdftotext").arg("-v").output()
        && (check.status.success() || !check.stderr.is_empty())
    {
        let tmp = std::env::temp_dir().join(format!("cb-r32-2-pdftotext-{}.pdf", std::process::id()));
        std::fs::write(&tmp, &pdf).expect("write temp pdf for pdftotext");
        let out = std::process::Command::new("pdftotext").arg(&tmp).arg("-").output().expect("run pdftotext");
        let _ = std::fs::remove_file(&tmp);
        assert!(out.status.success(), "pdftotext failed: {}", String::from_utf8_lossy(&out.stderr));
        let extracted = String::from_utf8_lossy(&out.stdout);
        assert!(
            extracted.contains("α-synuclein β ≤ 5 \u{00B5}M (\u{03BC}) ± 2 Ω"),
            "pdftotext must extract exact Unicode string (preserving both U+00B5 and U+03BC) from staged Liberation Sans PDF; got:\n{extracted}"
        );
    }
}

#[test]
fn r32_2_shared_glyph_preserves_distinct_micro_and_greek_mu_across_pages() {
    use curvebook_pdf::render_pdf_pages_with_typography;
    use curvebook_text::ExportTypography;

    // Synthetic font where BOTH U+00B5 ('µ' MICRO SIGN) and U+03BC ('μ' GREEK SMALL LETTER MU)
    // map to the exact same TrueType GID (GID 3).
    let glyph_advances = [278u16, 600, 580, 722]; // GID 1=' ', GID 2='5', GID 3=shared µ/μ, GID 4='M'
    let cmap_entries = [(0x0020u16, 1u16), (0x0035, 2), (0x004D, 4), (0x00B5, 3), (0x03BC, 3)];
    let font_bytes = build_synthetic_sfnt_ex("SharedMu", "SharedMu-Regular", 1000, &glyph_advances, &cmap_entries, false, false);
    let typo = ExportTypography::with_custom_ttf(&font_bytes).expect("shared mu ttf").without_fallbacks();

    let mut page1 = ChartScene::new("shared-mu-p1", "Page 1", 320.0, 120.0, Some(Rgba8::WHITE));
    page1.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("5 \u{00B5}M 5 \u{03BC}M"),
        anchor_pt: PointPt::new(20.0, 60.0),
        anchor: TextAnchor::Start,
        font_size_pt: 12.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));
    let mut page2 = ChartScene::new("shared-mu-p2", "Page 2", 320.0, 120.0, Some(Rgba8::WHITE));
    page2.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("5 \u{03BC}M 5 \u{00B5}M"),
        anchor_pt: PointPt::new(20.0, 60.0),
        anchor: TextAnchor::Start,
        font_size_pt: 12.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));

    let pdf = render_pdf_pages_with_typography(&[page1, page2], &PdfExportOptions::default(), &typo, None).expect("render shared-glyph PDF");
    let parsed = parse_pdf_strict(&pdf, b"%PDF-1.7\n").expect("parse shared-glyph PDF");

    // Verify /CIDToGIDMap stream maps two distinct CIDs to the same GID (3).
    let cid_dict = parsed
        .objects
        .values()
        .find_map(|b| {
            let s = String::from_utf8_lossy(b);
            s.contains("/Subtype /CIDFontType2").then(|| s.into_owned())
        })
        .expect("CIDFontType2 dict");
    let ctg_after = cid_dict.split_once("/CIDToGIDMap ").expect("CIDToGIDMap ref").1;
    let ctg_id: usize = ctg_after.split_whitespace().next().expect("ctg id").parse().expect("ctg id int");
    let (_, _, ctg_bytes) = parsed.streams.iter().find(|(id, _, _)| *id == ctg_id).expect("CIDToGIDMap stream");
    assert_eq!(ctg_bytes.len() % 2, 0);
    assert_eq!(&ctg_bytes[0..2], &[0x00, 0x00], "CID 0 must map to GID 0");
    let gids_mapped_to_3: Vec<usize> =
        ctg_bytes.as_chunks::<2>().0.iter().enumerate().skip(1).filter_map(|(cid, &pair)| (u16::from_be_bytes(pair) == 3).then_some(cid)).collect();
    assert_eq!(gids_mapped_to_3.len(), 2, "expected 2 distinct CIDs pointing to shared GID 3, got: {gids_mapped_to_3:?}");

    // Verify CMap decoding preserves BOTH distinct scalars across both pages.
    let p1_text = parsed.decode_page_text(0);
    let p2_text = parsed.decode_page_text(1);
    assert!(p1_text.contains("5 \u{00B5}M 5 \u{03BC}M"), "page 1 must preserve both U+00B5 and U+03BC: {p1_text:?}");
    assert!(p2_text.contains("5 \u{03BC}M 5 \u{00B5}M"), "page 2 must preserve both U+03BC and U+00B5: {p2_text:?}");

    // Verify external `/usr/bin/pdftotext` (or PATH `pdftotext`) preserves BOTH distinct characters!
    let pdftotext_bin = if std::path::Path::new("/usr/bin/pdftotext").is_file() { "/usr/bin/pdftotext" } else { "pdftotext" };
    if let Ok(check) = std::process::Command::new(pdftotext_bin).arg("-v").output()
        && (check.status.success() || !check.stderr.is_empty())
    {
        let tmp = std::env::temp_dir().join(format!("cb-r32-2-shared-mu-{}.pdf", std::process::id()));
        std::fs::write(&tmp, &pdf).expect("write temp pdf for pdftotext");
        let out = std::process::Command::new(pdftotext_bin).arg(&tmp).arg("-").output().expect("run pdftotext");
        let _ = std::fs::remove_file(&tmp);
        assert!(out.status.success(), "pdftotext failed: {}", String::from_utf8_lossy(&out.stderr));
        let extracted = String::from_utf8_lossy(&out.stdout);
        assert!(
            extracted.contains("5 \u{00B5}M 5 \u{03BC}M") && extracted.contains("5 \u{03BC}M 5 \u{00B5}M"),
            "pdftotext must preserve both U+00B5 and U+03BC across pages; got: {extracted:?}"
        );
    }
}

#[test]
fn r32_2_fractional_w_advances_match_pdf_placement_without_drift() {
    use curvebook_pdf::render_pdf_with_typography;
    use curvebook_text::ExportTypography;

    // 2048-UPEM SFNT font with 1025-unit advance for 'A' -> 1025 / 2048 * 1000 = 500.48828125.
    // Over 256 characters at 12 pt, integer rounding to 500 would drift by ~1.5 pt!
    let font_bytes = build_synthetic_sfnt_ex("FracAdv", "FracAdv-Regular", 2048, &[1025], &[(u16::from(b'A'), 1)], false, false);
    let typo = ExportTypography::with_custom_ttf(&font_bytes).expect("frac adv ttf").without_fallbacks();

    const RUN_LEN: usize = 256;
    const FONT_SIZE_PT: f64 = 12.0;
    const ANCHOR_X: f64 = 1800.0;
    let run = "A".repeat(RUN_LEN);

    let mut scene = ChartScene::new("frac-adv", "Fractional Advance", 2000.0, 120.0, Some(Rgba8::WHITE));
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain(&run),
        anchor_pt: PointPt::new(ANCHOR_X, 60.0),
        anchor: TextAnchor::End,
        font_size_pt: FONT_SIZE_PT,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));

    let pdf = render_pdf_with_typography(&scene, &PdfExportOptions::default(), &typo, None).expect("render frac-adv PDF");
    let parsed = parse_pdf_strict(&pdf, b"%PDF-1.7\n").expect("parse frac-adv PDF");

    // Extract the emitted /W width for CID 1 ('A').
    let cid_dict = parsed
        .objects
        .values()
        .find_map(|b| {
            let s = String::from_utf8_lossy(b);
            s.contains("/Subtype /CIDFontType2").then(|| s.into_owned())
        })
        .expect("CIDFontType2 dict");
    // ISO 32000-1 Table 117 requires /DW to be an integer (no decimal point), while /W may be fractional.
    let dw_val_str = cid_dict.split_once("/DW ").expect("/DW entry").1.split_once(" /W ").expect("end of /DW").0.trim();
    assert!(!dw_val_str.contains('.'), "ISO 32000-1 Table 117 requires integer /DW without decimal point, got {dw_val_str:?} in:\n{cid_dict}");
    let _dw_int: i64 = dw_val_str.parse().expect("/DW must parse as integer");

    let w_section = cid_dict.split_once("/W [").expect("/W array").1.split_once("] >>").expect("end of /W").0;
    // Format is "1 [500.488]"
    let w_val_str = w_section.split_once('[').expect("w open").1.split_once(']').expect("w close").0.trim();
    let emitted_w_1000: f64 = w_val_str.parse().expect("parse fractional /W value");
    assert!(
        (emitted_w_1000 - 500.488).abs() < 1e-6,
        "expected fractional /W width ~500.488 for 1025/2048 advance, got {w_val_str:?} in /W [{w_section}]"
    );

    // Extract the emitted Tm x-coordinate for TextAnchor::End at ANCHOR_X.
    let stream = String::from_utf8(parsed.page_content_streams()[0].2.clone()).expect("UTF-8 stream");
    let tm_line = stream.lines().find(|l| l.ends_with(" Tm")).expect("Tm line");
    let tm_tokens: Vec<&str> = tm_line.split_whitespace().collect();
    let tm_x: f64 = tm_tokens[4].parse().expect("parse Tm x");
    let pdf_cursor_width_pt = ANCHOR_X - tm_x;
    let viewer_painted_width_pt = (emitted_w_1000 / 1000.0) * FONT_SIZE_PT * (RUN_LEN as f64);

    assert!(
        (viewer_painted_width_pt - pdf_cursor_width_pt).abs() < 0.01,
        "PDF /W painted width ({viewer_painted_width_pt:.4} pt) drifted from cursor/anchor width ({pdf_cursor_width_pt:.4} pt)"
    );
}

#[test]
fn r32_2_missing_greek_uses_runtime_fallback_parity_not_symbol() {
    use curvebook_pdf::render_pdf_with_typography;
    use curvebook_text::{ExportFallbackEvent, ExportTypography, FontFallbackSource, SystemFontSet, measure_text_pt_with_typography};

    // Custom --ttf-font covers 'A' (900/1000 em), but lacks Greek 'α' (U+03B1).
    let primary_bytes = build_synthetic_sfnt("PrimaryNoGreek", "PrimaryNoGreek-Regular", &[(0x0041, 900)], false, false);
    // Runtime fallback SFNT covers 'α' (U+03B1) with a wide 1100/1000 em advance (Standard-14 Symbol is 631/1000 em).
    let fallback_bytes = build_synthetic_sfnt("GreekFallback", "GreekFallback-Regular", &[(0x03B1, 1100)], false, false);
    let runtime_fb = SystemFontSet::from_sfnt_bytes(&[("GreekFallback.ttf", &fallback_bytes)]);
    let typo =
        ExportTypography::with_custom_ttf(&primary_bytes).expect("valid primary sfnt").with_fallbacks(runtime_fb, SystemFontSet::cleanroom_only());

    // "Aα" at 10pt: 9.0 + 11.0 = 20.0pt (distinct from Symbol's 6.31pt for 'α').
    let measured = measure_text_pt_with_typography(&RichText::plain("Aα"), 10.0, &typo, None);
    assert!((measured.width_pt - 20.0).abs() < 1e-9, "expected 20.0pt measured width, got {}", measured.width_pt);

    let mut scene = ChartScene::new("pdf-greek-fb", "Greek Fallback Parity", 240.0, 120.0, Some(Rgba8::WHITE));
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("Aα"),
        anchor_pt: PointPt::new(100.0, 60.0),
        anchor: TextAnchor::End,
        font_size_pt: 10.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));

    let opts = PdfExportOptions { compress_streams: false, outline_text: false, ..PdfExportOptions::default() };
    let mut fallbacks: Vec<ExportFallbackEvent> = Vec::new();
    let pdf = render_pdf_with_typography(&scene, &opts, &typo, Some(&mut fallbacks)).expect("render greek fallback pdf");
    let parsed = parse_pdf_strict(&pdf, b"%PDF-1.7\n").expect("parse greek fallback pdf");
    let page_dict =
        parsed.objects.values().map(|b| String::from_utf8_lossy(b).into_owned()).find(|s| s.contains("/Type /Page ")).expect("page object");
    let stream = String::from_utf8(parsed.page_content_streams()[0].2.clone()).expect("UTF-8 stream");

    // End anchor at x=100 with 20.0pt width places 'A' at x = 100 - 20 = 80,
    // followed by outlined 'α' (11.0pt wide) without dropping to Standard-14 Symbol (/F4).
    assert!(stream.contains("80 60 Tm\n"), "'A' must start at 100 - 20 = 80:\n{stream}");
    assert!(stream.contains(" m\n"), "uncovered 'α' must emit vector outline paths:\n{stream}");
    assert!(!stream.contains("/F4 "), "must not fall back to unembedded Standard-14 Symbol (/F4) for 'α':\n{stream}");
    assert!(!page_dict.contains("/F4 "), "page /Resources must not reference unembedded Standard-14 Symbol (/F4):\n{page_dict}");
    assert!(
        fallbacks.iter().any(|ev| matches!(&ev.source, FontFallbackSource::RuntimeFontsDir { .. }) && ev.sample_chars.contains(&'α')),
        "expected RuntimeFontsDir fallback event for 'α', got: {fallbacks:?}"
    );
}

fn parse_sfnt_num_glyphs_and_tables(sfnt: &[u8]) -> Result<(u16, Vec<[u8; 4]>), String> {
    if sfnt.len() < 12 {
        return Err(format!("SFNT too short: {} bytes", sfnt.len()));
    }
    let tag = &sfnt[0..4];
    if tag != [0x00, 0x01, 0x00, 0x00] && tag != b"true" {
        return Err(format!("unexpected SFNT magic: {tag:02X?}"));
    }
    let num_tables = usize::from(u16::from_be_bytes([sfnt[4], sfnt[5]]));
    let mut table_tags = Vec::with_capacity(num_tables);
    let mut maxp_num_glyphs: Option<u16> = None;
    for i in 0..num_tables {
        let rec = 12 + i * 16;
        if rec + 16 > sfnt.len() {
            return Err(format!("truncated SFNT table record {i}"));
        }
        let t: [u8; 4] = sfnt[rec..rec + 4].try_into().expect("4-byte tag");
        let off = usize::try_from(u32::from_be_bytes(sfnt[rec + 8..rec + 12].try_into().expect("off"))).expect("usize off");
        let len = usize::try_from(u32::from_be_bytes(sfnt[rec + 12..rec + 16].try_into().expect("len"))).expect("usize len");
        if off.checked_add(len).is_none_or(|end| end > sfnt.len()) {
            return Err(format!("SFNT table {:?} out of bounds ({off}..+{len} > {})", std::str::from_utf8(&t), sfnt.len()));
        }
        if &t == b"maxp" {
            if len < 6 {
                return Err(format!("maxp table too short: {len}"));
            }
            maxp_num_glyphs = Some(u16::from_be_bytes([sfnt[off + 4], sfnt[off + 5]]));
        }
        table_tags.push(t);
    }
    let num_glyphs = maxp_num_glyphs.ok_or_else(|| String::from("missing maxp table in SFNT"))?;
    Ok((num_glyphs, table_tags))
}

fn extract_pdf_name_after<'a>(dict: &'a str, key: &str) -> Option<&'a str> {
    let (_, rest) = dict.split_once(key)?;
    let rest = rest.strip_prefix('/')?;
    let end = rest.find(|c: char| c.is_ascii_whitespace() || matches!(c, '/' | '[' | ']' | '<' | '>' | '(' | ')')).unwrap_or(rest.len());
    rest.get(..end)
}

fn is_valid_subset_tag(prefix: &str) -> bool {
    prefix.len() == 6 && prefix.bytes().all(|b| b.is_ascii_uppercase())
}

#[test]
fn r32_4_user_custom_ttf_is_never_subsetted() {
    use curvebook_pdf::render_pdf_with_typography;
    use curvebook_text::ExportTypography;

    let entries: Vec<(u16, u16)> = (0x0020u16..=0x007Eu16).map(|cp| (cp, 550)).collect();
    let custom_bytes = build_synthetic_sfnt("UserCustom", "UserCustom-Regular", &entries, false, false);
    let (full_num_glyphs, _) = parse_sfnt_num_glyphs_and_tables(&custom_bytes).expect("parse synthetic SFNT");

    let mut scene = ChartScene::new("r32-4-custom", "Custom TTF Whole Embed", 320.0, 120.0, Some(Rgba8::WHITE));
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("AB"),
        anchor_pt: PointPt::new(20.0, 60.0),
        anchor: TextAnchor::Start,
        font_size_pt: 12.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));

    // Both `PdfExportOptions::embedded_truetype_font` and `ExportTypography::with_custom_ttf`
    // must embed the untrusted user TTF whole without ever calling `subsetter`.
    let pdf_via_opts = render_pdf(&scene, &PdfExportOptions { embedded_truetype_font: Some(custom_bytes.clone()), ..PdfExportOptions::default() })
        .expect("render custom TTF via options");
    let custom_typo = ExportTypography::with_custom_ttf(&custom_bytes).expect("custom typo").without_fallbacks();
    let pdf_via_typo =
        render_pdf_with_typography(&scene, &PdfExportOptions::default(), &custom_typo, None).expect("render custom TTF via typography");

    for (label, pdf) in [("options", pdf_via_opts), ("typography", pdf_via_typo)] {
        let parsed = parse_pdf_strict(&pdf, b"%PDF-1.7\n").expect("parse custom TTF PDF");
        let type0_dict =
            parsed.objects.values().map(|b| String::from_utf8_lossy(b).into_owned()).find(|s| s.contains("/Subtype /Type0")).expect("Type0 dict");
        let cid_dict = parsed
            .objects
            .values()
            .map(|b| String::from_utf8_lossy(b).into_owned())
            .find(|s| s.contains("/Subtype /CIDFontType2"))
            .expect("CIDFontType2 dict");
        let desc_dict = parsed
            .objects
            .values()
            .map(|b| String::from_utf8_lossy(b).into_owned())
            .find(|s| s.contains("/Type /FontDescriptor"))
            .expect("FontDescriptor dict");

        let t0_name = extract_pdf_name_after(&type0_dict, "/BaseFont ").expect("Type0 /BaseFont");
        let cid_name = extract_pdf_name_after(&cid_dict, "/BaseFont ").expect("CID /BaseFont");
        let desc_name = extract_pdf_name_after(&desc_dict, "/FontName ").expect("Descriptor /FontName");
        assert_eq!(t0_name, "UserCustom-Regular", "{label}: custom TTF must NOT carry a subset tag prefix");
        assert_eq!(cid_name, "UserCustom-Regular", "{label}: CID /BaseFont must NOT carry a subset tag prefix");
        assert_eq!(desc_name, "UserCustom-Regular", "{label}: Descriptor /FontName must NOT carry a subset tag prefix");
        assert!(!t0_name.contains('+'), "{label}: custom TTF font name must not contain '+'");

        let (_, ff2_dict, ff2_bytes) = parsed.streams.iter().find(|(_, dict, _)| dict.contains("/Length1 ")).expect("FontFile2 stream");
        let len1 = extract_pdf_int(ff2_dict, "/Length1 ").expect("/Length1");
        assert_eq!(len1, custom_bytes.len(), "{label}: custom TTF /Length1 must equal full SFNT byte length");
        assert_eq!(ff2_bytes, &custom_bytes, "{label}: custom TTF /FontFile2 must match original bytes unmodified");
        let (embedded_num_glyphs, _) = parse_sfnt_num_glyphs_and_tables(ff2_bytes).expect("parse embedded custom SFNT");
        assert_eq!(embedded_num_glyphs, full_num_glyphs, "{label}: custom TTF must retain all glyphs");
    }
}

#[test]
fn r32_4_bundled_liberation_sans_subset_tags_gids_tounicode_and_poppler_qa() {
    use curvebook_pdf::render_pdf_pages;
    use curvebook_text::{EXPORT_FONTS, ExportTypography};

    let typo = ExportTypography::global_default();
    if !typo.uses_bundled_export_faces() {
        Requirement::new("CURVEBOOK_REQUIRE_EXPORT_FONTS")
            .skip("r32_4_bundled_liberation_sans_subset_tags_gids_tounicode_and_poppler_qa", "no bundled export fonts staged");
        return;
    }

    const P1_SAMPLE: &str = "α-synuclein β ≤ 5 \u{00B5}M (\u{03BC}) ± 2 Ω Δ χ ∞ ≈ ≠ ≥ ° × ÷ café naïve Ångström ö";

    let mut page1 = ChartScene::new("r32-4-p1", "Subset Page 1", 520.0, 180.0, Some(Rgba8::WHITE));
    page1.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain(P1_SAMPLE),
        anchor_pt: PointPt::new(20.0, 60.0),
        anchor: TextAnchor::Start,
        font_size_pt: 12.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));

    let mut page2 = ChartScene::new("r32-4-p2", "Subset Page 2", 520.0, 180.0, Some(Rgba8::WHITE));
    page2.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: parse_markup("<b>Bold é</b> <i>Italic ö</i> <b><i>BoldItalic Å</i></b>"),
        anchor_pt: PointPt::new(20.0, 60.0),
        anchor: TextAnchor::Start,
        font_size_pt: 12.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));

    let opts = PdfExportOptions::default();
    let pdf_a = render_pdf_pages(&[page1.clone(), page2.clone()], &opts).expect("render subsetted Liberation Sans PDF");
    let pdf_b = render_pdf_pages(&[page1, page2], &opts).expect("deterministic re-render");
    assert_eq!(pdf_a, pdf_b, "subsetted Liberation Sans PDF must be 100% byte-deterministic");

    let parsed = parse_pdf_strict(&pdf_a, b"%PDF-1.7\n").expect("strict parse subsetted PDF");
    let all_objs: String = parsed.objects.values().map(|b| String::from_utf8_lossy(b).into_owned()).collect::<Vec<_>>().join("\n");

    // Zero Standard-14 font references remain.
    assert!(!all_objs.contains("/BaseFont /Helvetica"), "subsetted PDF must contain zero /Helvetica:\n{all_objs}");
    assert!(!all_objs.contains("/BaseFont /Symbol"), "subsetted PDF must contain zero /Symbol:\n{all_objs}");

    // Full bundled Liberation Sans totals for size/glyph-count comparison.
    let full_bundled_total_bytes: usize = EXPORT_FONTS.iter().map(|(_, bytes)| bytes.len()).sum();
    let full_regular_glyphs = EXPORT_FONTS
        .iter()
        .find(|(name, _)| name.ends_with("LiberationSans-Regular.ttf"))
        .map(|(_, bytes)| parse_sfnt_num_glyphs_and_tables(bytes).expect("parse full LiberationSans-Regular").0)
        .expect("bundled LiberationSans-Regular.ttf");

    let mut type0_count = 0usize;
    let mut total_subset_ff2_bytes = 0usize;
    for body in parsed.objects.values() {
        let dict = String::from_utf8_lossy(body);
        if !dict.contains("/Subtype /Type0") {
            continue;
        }
        type0_count += 1;

        let t0_name = extract_pdf_name_after(&dict, "/BaseFont ").expect("Type0 /BaseFont");
        let (tag, ps_name) = t0_name.split_once('+').unwrap_or_else(|| panic!("expected ABCDEF+PsName, got {t0_name:?}"));
        assert!(is_valid_subset_tag(tag), "subset tag must match ^[A-Z]{{6}}$, got {tag:?} in {t0_name:?}");
        assert!(ps_name.starts_with("LiberationSans"), "unexpected PostScript name {ps_name:?}");

        let cid_id = extract_pdf_int(&dict, "/DescendantFonts [").expect("DescendantFonts id");
        let tu_id = extract_pdf_int(&dict, "/ToUnicode ").expect("ToUnicode id");
        let cid_dict = String::from_utf8_lossy(parsed.objects.get(&cid_id).expect("CIDFontType2 obj"));
        let cid_name = extract_pdf_name_after(&cid_dict, "/BaseFont ").expect("CIDFontType2 /BaseFont");
        assert_eq!(cid_name, t0_name, "CIDFontType2 /BaseFont must match Type0 /BaseFont");

        let desc_id = extract_pdf_int(&cid_dict, "/FontDescriptor ").expect("FontDescriptor id");
        let ctg_id = extract_pdf_int(&cid_dict, "/CIDToGIDMap ").expect("CIDToGIDMap id");
        let desc_dict = String::from_utf8_lossy(parsed.objects.get(&desc_id).expect("FontDescriptor obj"));
        let desc_name = extract_pdf_name_after(&desc_dict, "/FontName ").expect("FontDescriptor /FontName");
        assert_eq!(desc_name, t0_name, "FontDescriptor /FontName must match Type0 /BaseFont");

        let ff2_id = extract_pdf_int(&desc_dict, "/FontFile2 ").expect("FontFile2 id");
        let (_, ff2_dict, ff2_bytes) = parsed.streams.iter().find(|(id, _, _)| *id == ff2_id).expect("FontFile2 stream");
        let len1 = extract_pdf_int(ff2_dict, "/Length1 ").expect("/Length1");
        assert_eq!(len1, ff2_bytes.len(), "/Length1 must equal uncompressed subset SFNT byte length");
        total_subset_ff2_bytes += ff2_bytes.len();

        let (subset_num_glyphs, tables) = parse_sfnt_num_glyphs_and_tables(ff2_bytes).expect("parse subset SFNT");
        for required in [*b"head", *b"hhea", *b"hmtx", *b"maxp", *b"loca", *b"glyf"] {
            assert!(tables.contains(&required), "subset SFNT missing required table {:?}", std::str::from_utf8(&required));
        }
        assert!(
            subset_num_glyphs < full_regular_glyphs / 10,
            "subset numGlyphs ({subset_num_glyphs}) must be drastically smaller than full Liberation Sans ({full_regular_glyphs})"
        );

        // Every /CIDToGIDMap entry must map to a valid subset GID < subset_num_glyphs.
        let (_, _, ctg_bytes) = parsed.streams.iter().find(|(id, _, _)| *id == ctg_id).expect("CIDToGIDMap stream");
        assert_eq!(ctg_bytes.len() % 2, 0);
        assert!(ctg_bytes.len() >= 4, "CIDToGIDMap must contain CID 0 + at least one mapped CID");
        assert_eq!(&ctg_bytes[0..2], &[0x00, 0x00], "CID 0 must map to GID 0");
        for (cid, pair) in ctg_bytes.as_chunks::<2>().0.iter().enumerate() {
            let gid = u16::from_be_bytes(*pair);
            assert!(gid < subset_num_glyphs, "{t0_name}: CID {cid} mapped to GID {gid} >= subset numGlyphs ({subset_num_glyphs})");
        }

        // Verify /ToUnicode stream is present and decodes valid bfchar entries.
        let (_, _, tu_bytes) = parsed.streams.iter().find(|(id, _, _)| *id == tu_id).expect("ToUnicode stream");
        let tu_str = std::str::from_utf8(tu_bytes).expect("UTF-8 ToUnicode CMap");
        assert!(tu_str.contains("beginbfchar"), "ToUnicode CMap must contain beginbfchar entries");
    }

    assert_eq!(type0_count, 4, "expected all 4 used Liberation Sans styles as subsetted Type0 fonts");
    assert!(
        total_subset_ff2_bytes < full_bundled_total_bytes / 10,
        "subset SFNTs ({total_subset_ff2_bytes} B) must shrink dramatically vs full bundled fonts ({full_bundled_total_bytes} B)"
    );
    assert!(pdf_a.len() < 120_000, "subsetted 4-style scientific PDF ({} bytes) should be compact (< 120 KiB vs > 1.4 MiB unsubsetted)", pdf_a.len());

    // ToUnicode CMap round-trip for Latin, Greek, scientific symbols, and accented/composite glyphs.
    let p1_text = parsed.decode_page_text(0);
    let p2_text = parsed.decode_page_text(1);
    assert!(p1_text.contains(P1_SAMPLE), "page 1 ToUnicode round-trip failed:\n{p1_text}");
    assert!(
        p2_text.contains("Bold é") && p2_text.contains("Italic ö") && p2_text.contains("BoldItalic Å"),
        "page 2 ToUnicode round-trip failed:\n{p2_text}"
    );

    verify_poppler_subset_qa(&pdf_a);
}

fn verify_poppler_subset_qa(pdf_bytes: &[u8]) {
    let scratch_pdf = std::env::temp_dir().join(format!("cb-r32-4-subset-{}.pdf", std::process::id()));
    std::fs::write(&scratch_pdf, pdf_bytes).expect("write temp pdf for poppler QA");

    if let Ok(out) = std::process::Command::new("pdffonts").arg(&scratch_pdf).output()
        && out.status.success()
    {
        let stdout = String::from_utf8_lossy(&out.stdout);
        let font_lines: Vec<&str> = stdout.lines().skip(2).filter(|l| !l.trim().is_empty()).collect();
        assert_eq!(font_lines.len(), 4, "pdffonts must report exactly 4 embedded fonts:\n{stdout}");
        for line in font_lines {
            let cols: Vec<&str> = line.split_whitespace().collect();
            let name = cols.first().copied().unwrap_or("");
            let (tag, ps) = name.split_once('+').unwrap_or_else(|| panic!("pdffonts expected subset tag in {line:?}"));
            assert!(is_valid_subset_tag(tag), "pdffonts invalid subset tag in {line:?}");
            assert!(ps.starts_with("LiberationSans"), "pdffonts unexpected font {line:?}");
            assert!(!line.contains("Helvetica") && !line.contains("Symbol"), "pdffonts leaked Standard-14 font: {line:?}");
            assert!(cols.windows(3).any(|w| w == ["yes", "yes", "yes"]), "pdffonts must report emb=yes sub=yes uni=yes:\n{stdout}");
        }
    }

    if let Ok(out) = std::process::Command::new("pdftotext").arg(&scratch_pdf).arg("-").output()
        && out.status.success()
    {
        let extracted = String::from_utf8_lossy(&out.stdout);
        assert!(
            extracted.contains("α-synuclein β ≤ 5 \u{00B5}M (\u{03BC}) ± 2 Ω")
                && extracted.contains("café naïve Ångström ö")
                && extracted.contains("Bold é")
                && extracted.contains("Italic ö")
                && extracted.contains("BoldItalic Å"),
            "pdftotext must extract exact Latin, Greek, scientific, and composite accented glyphs:\n{extracted}"
        );
    }

    let ppm_prefix = std::env::temp_dir().join(format!("cb-r32-4-ppm-{}", std::process::id()));
    if let Ok(out) = std::process::Command::new("pdftoppm").args(["-png", "-r", "150"]).arg(&scratch_pdf).arg(&ppm_prefix).output()
        && out.status.success()
    {
        for page_num in [1, 2] {
            let png_path = std::env::temp_dir().join(format!("cb-r32-4-ppm-{}-{page_num}.png", std::process::id()));
            let png_bytes = std::fs::read(&png_path).unwrap_or_else(|e| panic!("missing rendered PNG {png_path:?}: {e}"));
            assert!(png_bytes.starts_with(b"\x89PNG\r\n\x1a\n"), "pdftoppm output must be a valid PNG");
            assert!(png_bytes.len() > 1000, "rendered PNG for page {page_num} unexpectedly tiny: {} bytes", png_bytes.len());
            let _ = std::fs::remove_file(&png_path);
        }
    }

    let _ = std::fs::remove_file(&scratch_pdf);
}

#[test]
fn cb_782_embedded_truetype_face_reuses_parsed_font_for_many_characters() {
    let sfnt = build_synthetic_sfnt(
        "ReuseTest",
        "ReuseTest-Regular",
        &[
            (u16::from(b' '), 300),
            (u16::from(b'A'), 600),
            (u16::from(b'B'), 600),
            (u16::from(b'C'), 600),
            (0x03B1, 550), // α
            (0x03B2, 550), // β
        ],
        false,
        false,
    );
    let typo = curvebook_text::ExportTypography::from_export_faces(&[("ReuseTest-Regular.ttf", &sfnt)]).without_fallbacks();
    let long_text = "ABC αβ ".repeat(400);
    let mut scene = ChartScene::new("cb782-long", "CB-782", 500.0, 120.0, Some(Rgba8::WHITE));
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain(&long_text),
        anchor_pt: PointPt::new(12.0, 60.0),
        anchor: TextAnchor::Start,
        font_size_pt: 8.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));

    let pdf_bytes =
        curvebook_pdf::render_pdf_with_typography(&scene, &PdfExportOptions::default(), &typo, None).expect("render PDF with embedded TrueType");
    let parsed = super::parse_pdf_strict(&pdf_bytes, &[b"%PDF-1.7"], true).expect("parse generated PDF");
    let decoded = parsed.decode_page_text(0);
    assert!(decoded.contains("ABC αβ"), "decoded PDF text must preserve mapped Unicode glyphs: {decoded}");
}

#[test]
fn issue_cb954_with_typography_entrypoints_honor_options_embedded_truetype_font() {
    use curvebook_pdf::{render_pdf_page_refs_with_typography, render_pdf_pages_with_typography, render_pdf_with_typography};
    use curvebook_text::ExportTypography;

    let font = build_synthetic_sfnt("OptionsFont", "OptionsFont-Regular", &[(0x0020, 280), (0x0041, 600), (0x0042, 620)], false, false);
    let opts = PdfExportOptions { compress_streams: false, outline_text: false, embedded_truetype_font: Some(font), ..PdfExportOptions::default() };
    let empty_typo = ExportTypography::from_export_faces(&[]).without_fallbacks();
    let mut scene = ChartScene::new("pdf-opt-font", "Options Font", 200.0, 100.0, Some(Rgba8::WHITE));
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("AB"),
        anchor_pt: PointPt::new(20.0, 50.0),
        anchor: TextAnchor::Start,
        font_size_pt: 12.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));
    let count_ff2 = |bytes: &[u8]| {
        let parsed = parse_pdf_strict(bytes, b"%PDF-1.7\n").expect("parse pdf");
        parsed.streams.iter().filter(|(_, dict, _)| dict.contains("/Length1 ")).count()
    };
    let single = render_pdf_with_typography(&scene, &opts, &empty_typo, None).expect("single");
    assert_eq!(count_ff2(&single), 1, "render_pdf_with_typography must embed options.embedded_truetype_font");
    let pages = render_pdf_pages_with_typography(std::slice::from_ref(&scene), &opts, &empty_typo, None).expect("pages");
    assert_eq!(count_ff2(&pages), 1);
    let refs = render_pdf_page_refs_with_typography(&[&scene], &opts, &empty_typo, None).expect("refs");
    assert_eq!(count_ff2(&refs), 1);
}
