//! SVG path geometry, escaping, and text-anchor fidelity tests.

use curvebook_chart::{ChartScene, FillPaint, FillRule, Path2D, PathCmd, PointPt, PositionedText, RectPt, ScenePrimitive, StrokePaint, TextAnchor};
use curvebook_palette::Rgba8;
use curvebook_svg::{SvgExportOptions, render_svg, validate_svg_structure};
use curvebook_text::{RichSpan, RichText, parse_markup};

#[test]
fn sec10_07_svg_text_font_family_escaping_and_valid_xml_structure() {
    let mut scene = ChartScene::new("svg-sec10-07", "Title with ]]> & <tag>", 300.0, 120.0, Some(Rgba8::WHITE));
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::new(vec![RichSpan { font_family: Some(String::from("Serif]]>\"'<&")), ..RichSpan::plain("Sample Label") }]),
        anchor_pt: PointPt::new(20.0, 60.0),
        font_size_pt: 12.0,
        anchor: TextAnchor::Start,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));

    for embed_fonts in [false, true] {
        let svg =
            render_svg(&scene, &SvgExportOptions { outline_text: false, embed_fonts, ..SvgExportOptions::default() }).expect("render editable svg");
        validate_svg_structure(&svg).expect("editable svg must remain well-formed XML");
        assert!(svg.contains("<text"), "expected <text element");
        assert!(svg.contains("Sample Label"), "expected text content");
        assert!(!svg.contains("Serif]]>"), "raw ]]> must never appear unescaped");
    }
}

fn path_x_bounds(svg: &str) -> Option<(f64, f64)> {
    let mut min_x = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut any = false;
    for chunk in svg.split(" d=\"").skip(1) {
        let Some((d, _)) = chunk.split_once('"') else {
            continue;
        };
        let mut coord_idx = 0usize;
        for cmd in d.split(' ') {
            if cmd.is_empty() || cmd == "Z" {
                continue;
            }
            if cmd.starts_with(['M', 'L', 'Q', 'C']) {
                coord_idx = 0;
            }
            let raw = cmd.trim_start_matches(['M', 'L', 'Q', 'C']);
            if let Ok(val) = raw.parse::<f64>() {
                if coord_idx.is_multiple_of(2) {
                    any = true;
                    min_x = min_x.min(val);
                    max_x = max_x.max(val);
                }
                coord_idx += 1;
            }
        }
    }
    any.then_some((min_x, max_x))
}

#[test]
fn r1_s09_06_svg_multiline_editable_and_outlined_split_lines_accurately() {
    let mut scene = ChartScene::new("g", "MultilineSvg", 300.0, 200.0, Some(Rgba8::WHITE));
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: parse_markup("<b>Line one</b>\r\nLine two\n\nLine four"),
        anchor_pt: PointPt::new(150.0, 60.0),
        font_size_pt: 10.0,
        anchor: TextAnchor::Middle,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));

    let editable = render_svg(&scene, &SvgExportOptions { outline_text: false, ..SvgExportOptions::default() }).expect("render editable svg");
    validate_svg_structure(&editable).expect("valid editable svg");
    assert_eq!(editable.matches("<tspan").count(), 3);
    assert!(editable.contains("x=\"150\""), "line breaks must reset x anchor: {editable}");
    assert!(editable.contains("dy=\"12\""), "1.20 * 10pt line leading expected: {editable}");
    assert!(editable.contains("dy=\"24\""), "blank middle line must preserve 2.40 * 10pt jump: {editable}");
    assert!(!editable.contains("Line one\n"), "raw newline must not stay inside <tspan>");

    // Outlined SVG aligns each line independently: line 0 width must equal "MMMM" alone even with long line 1.
    let mut m_only = ChartScene::new("g", "M", 300.0, 200.0, Some(Rgba8::WHITE));
    m_only.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("MMMM"),
        anchor_pt: PointPt::new(150.0, 60.0),
        font_size_pt: 12.0,
        anchor: TextAnchor::Middle,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));
    let mut multi = ChartScene::new("g", "Multi", 300.0, 200.0, Some(Rgba8::WHITE));
    multi.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("MMMM\nI"),
        anchor_pt: PointPt::new(150.0, 60.0),
        font_size_pt: 12.0,
        anchor: TextAnchor::Middle,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));

    let svg_m = render_svg(&m_only, &SvgExportOptions { outline_text: true, ..SvgExportOptions::default() }).expect("outlined M");
    let svg_multi = render_svg(&multi, &SvgExportOptions { outline_text: true, ..SvgExportOptions::default() }).expect("outlined multi");
    validate_svg_structure(&svg_multi).expect("valid outlined multi svg");

    let (m_min, m_max) = path_x_bounds(&svg_m).expect("M path bounds");
    let (multi_min, multi_max) = path_x_bounds(&svg_multi).expect("multi path bounds");
    // Line 1 ('I') sits strictly inside line 0 ('MMMM') horizontally when per-line middle-anchored.
    assert!((multi_min - m_min).abs() < 0.05 && (multi_max - m_max).abs() < 0.05);
}

#[test]
fn r1_s09_08_svg_outlined_text_applies_bidi_order() {
    let mut bidi_scene = ChartScene::new("g", "SvgBiDi", 300.0, 120.0, Some(Rgba8::WHITE));
    bidi_scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("שלום 2026"),
        anchor_pt: PointPt::new(50.0, 60.0),
        font_size_pt: 12.0,
        anchor: TextAnchor::Start,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));

    let mut digits_scene = ChartScene::new("g", "SvgDigits", 300.0, 120.0, Some(Rgba8::WHITE));
    digits_scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("2026"),
        anchor_pt: PointPt::new(50.0, 60.0),
        font_size_pt: 12.0,
        anchor: TextAnchor::Start,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));

    let opts = SvgExportOptions { outline_text: true, ..SvgExportOptions::default() };
    let bidi_svg = render_svg(&bidi_scene, &opts).expect("render bidi svg");
    let digits_svg = render_svg(&digits_scene, &opts).expect("render digits svg");
    validate_svg_structure(&bidi_svg).expect("valid bidi svg");

    let first_use_def_and_coords = |svg: &str| -> (String, String) {
        let use_line = svg.lines().find(|l| l.trim_start().starts_with("<use ")).expect("glyph <use> instance").trim();
        let (_, after_href) = use_line.split_once(" href=\"#").expect("href attr");
        let (glyph_id, _) = after_href.split_once('"').expect("closing href quote");
        let (_, after_coords) = use_line.split_once(" x=\"").expect("x attr");
        let (coords, _) = after_coords.split_once("\" fill=").expect("coords end");
        let needle = format!("<path id=\"{glyph_id}\" ");
        let def_line = svg.lines().find(|l| l.trim_start().starts_with(&needle)).expect("glyph <path> def").trim();
        let (_, after_d) = def_line.split_once(" d=\"").expect("d attr");
        let (d, _) = after_d.split_once('"').expect("closing d quote");
        (d.to_owned(), coords.to_owned())
    };
    assert_eq!(
        first_use_def_and_coords(&bidi_svg),
        first_use_def_and_coords(&digits_svg),
        "visual LTR digit glyph path and placement must appear identically at start of outlined RTL string"
    );
}

#[test]
fn editable_svg_preserves_space_after_subscript_and_superscript() {
    let mut scene = ChartScene::new("g-sub", "IC<sub>50</sub> (nM)", 240.0, 120.0, Some(Rgba8::WHITE));
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: curvebook_text::parse_markup("IC<sub>50</sub> (nM)"),
        anchor_pt: PointPt::new(20.0, 40.0),
        font_size_pt: 10.0,
        anchor: TextAnchor::Start,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));
    let svg = render_svg(&scene, &SvgExportOptions::default()).expect("render svg");
    validate_svg_structure(&svg).expect("valid svg");
    assert!(svg.contains("xml:space=\"preserve\""), "subscript followed by spaced span must emit xml:space=\"preserve\": {svg}");
    // Metadata <title> must strip markup tags (CB-192).
    assert!(svg.contains("<title>IC50 (nM)</title>"), "SVG <title> must strip markup tags: {svg}");
}

#[test]
fn svg_precision_zero_preserves_hairline_width_dashes_and_font_size() {
    let mut scene = ChartScene::new("g-prec0", "Precision", 200.0, 120.0, Some(Rgba8::WHITE));
    let mut stroke = curvebook_chart::StrokePaint::solid(Rgba8::BLACK, 0.25);
    stroke.dash = curvebook_palette::LineDashStyle::Dashed;
    scene.primitives.push(ScenePrimitive::Path {
        path: curvebook_chart::Path2D::line(PointPt::new(10.0, 20.0), PointPt::new(180.0, 20.0)),
        fill: None,
        stroke: Some(stroke),
        clip: None,
    });
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("Label"),
        anchor_pt: PointPt::new(20.0, 60.0),
        font_size_pt: 6.5,
        anchor: TextAnchor::Start,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));
    let opts = SvgExportOptions { precision: 0, ..SvgExportOptions::default() };
    let svg = render_svg(&scene, &opts).expect("render svg at precision 0");
    validate_svg_structure(&svg).expect("valid svg");
    assert!(svg.contains("stroke-width=\"0.25\""), "0.25 pt hairline must not round to 0: {svg}");
    assert!(svg.contains("stroke-dasharray=\""), "dashed hairline must keep its dash pattern: {svg}");
    assert!(svg.contains("font-size=\"6.5\""), "6.5 pt font must keep fractional size: {svg}");
}

#[test]
fn svg_embed_fonts_warns_when_no_embeddable_faces_available() {
    let opts = SvgExportOptions { embed_fonts: true, outline_text: false, ..SvgExportOptions::default() };
    let warning = curvebook_svg::svg_embed_fonts_warning_for_faces(&opts, &[]);
    assert!(warning.is_some(), "empty font set with embed_fonts=true must produce a warning");
    let opts_outline = SvgExportOptions { embed_fonts: true, outline_text: true, ..SvgExportOptions::default() };
    assert!(curvebook_svg::svg_embed_fonts_warning_for_faces(&opts_outline, &[]).is_none(), "outline_text=true does not rely on embedded fonts");
}

#[test]
fn svg_strips_invisible_ignorable_chars_and_title_controls() {
    let mut scene = ChartScene::new("g-inv", "CO<sub>2</sub>\u{0007}\u{0001} uptake", 240.0, 120.0, Some(Rgba8::WHITE));
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("Fluor\u{00AD}escence"),
        anchor_pt: PointPt::new(20.0, 40.0),
        font_size_pt: 10.0,
        anchor: TextAnchor::Start,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));
    let svg = render_svg(&scene, &SvgExportOptions::default()).expect("render svg");
    validate_svg_structure(&svg).expect("valid svg");
    assert!(svg.contains("<title>CO2 uptake</title>"), "title must strip markup and controls: {svg}");
    assert!(svg.contains(">Fluorescence</tspan>"), "soft hyphen must be stripped from editable SVG text: {svg}");
    assert!(!svg.contains('\u{00AD}'));
}

fn compound_same_winding_hole_path() -> Path2D {
    let mut path = Path2D::new();
    for (x0, y0, x1, y1) in [(10.0, 10.0, 90.0, 90.0), (30.0, 30.0, 70.0, 70.0)] {
        path.commands.push(PathCmd::MoveTo(PointPt::new(x0, y0)));
        path.commands.push(PathCmd::LineTo(PointPt::new(x1, y0)));
        path.commands.push(PathCmd::LineTo(PointPt::new(x1, y1)));
        path.commands.push(PathCmd::LineTo(PointPt::new(x0, y1)));
        path.commands.push(PathCmd::Close);
    }
    path
}

#[test]
fn svg_path_emits_evenodd_fill_rule_and_preserves_nonzero_bytes() {
    let path = compound_same_winding_hole_path();
    let clip = Some(RectPt::new(5.0, 5.0, 90.0, 90.0));
    let color = Rgba8::rgb(24, 92, 168);

    let build_scene = |fill: Option<FillPaint>, stroke: Option<StrokePaint>| {
        let mut s = ChartScene::new("fill-rule", "FillRule", 100.0, 100.0, None);
        s.primitives.push(ScenePrimitive::Path { path: path.clone(), fill, stroke, clip });
        s
    };

    let opts = SvgExportOptions::default();

    // 1. EvenOdd fill-only emits `fill-rule="evenodd"` and remains valid XML.
    let eo_svg = render_svg(&build_scene(Some(FillPaint::with_rule(color, FillRule::EvenOdd)), None), &opts).expect("render evenodd svg");
    validate_svg_structure(&eo_svg).expect("valid evenodd svg");
    assert!(eo_svg.contains("fill=\"#185CA8\" fill-rule=\"evenodd\""), "expected fill-rule=\"evenodd\": {eo_svg}");

    // 2. EvenOdd translucent fill + stroke preserves fill-opacity and emits fill-rule="evenodd".
    let eo_translucent = render_svg(
        &build_scene(Some(FillPaint::with_rule(color.with_alpha(128), FillRule::EvenOdd)), Some(StrokePaint::solid(Rgba8::BLACK, 1.0))),
        &opts,
    )
    .expect("render translucent evenodd svg");
    validate_svg_structure(&eo_translucent).expect("valid translucent evenodd svg");
    assert!(eo_translucent.contains("fill-opacity=\"") && eo_translucent.contains(" fill-rule=\"evenodd\""), "{eo_translucent}");

    // 3. NonZero omits fill-rule (keeping NonZero SVGs byte-identical) and differs in clipPath ID prefix from EvenOdd.
    let nz_solid = render_svg(&build_scene(Some(FillPaint::solid(color)), None), &opts).expect("render solid svg");
    let nz_explicit = render_svg(&build_scene(Some(FillPaint::with_rule(color, FillRule::NonZero)), None), &opts).expect("render nonzero svg");
    assert_eq!(nz_solid, nz_explicit, "FillPaint::solid and FillRule::NonZero must be byte-identical");
    assert!(!nz_solid.contains("fill-rule="), "NonZero <path> must omit fill-rule attribute: {nz_solid}");

    let extract_clip_id = |svg: &str| -> String {
        svg.split("<clipPath id=\"").nth(1).and_then(|rest| rest.split_once('"')).map(|(id, _)| id.to_owned()).expect("clipPath id present")
    };
    assert_ne!(extract_clip_id(&eo_svg), extract_clip_id(&nz_solid), "scene_id_prefix must distinguish EvenOdd scenes from NonZero scenes");

    // 4. Transparent EvenOdd fill with active stroke emits fill="none" without fill-rule="evenodd".
    let stroke_only = render_svg(
        &build_scene(Some(FillPaint::with_rule(Rgba8::TRANSPARENT, FillRule::EvenOdd)), Some(StrokePaint::solid(Rgba8::BLACK, 1.0))),
        &opts,
    )
    .expect("render stroke-only svg");
    validate_svg_structure(&stroke_only).expect("valid stroke-only svg");
    assert!(stroke_only.contains("fill=\"none\"") && !stroke_only.contains("fill-rule=\"evenodd\""), "{stroke_only}");
}

#[test]
fn svg_export_typography_font_stack_and_selective_style_embedding() {
    use curvebook_svg::render_svg_with_typography;
    use curvebook_text::{ExportFallbackEvent, ExportTypography, FontFallbackSource, build_minimal_truetype_font};

    let custom_bytes = build_minimal_truetype_font();

    // Build 4 distinct minimal valid SFNT faces by varying the PostScript/name via ExportTypography's
    // filename classification + distinct byte payloads (padding trailing 4 bytes does not invalidate
    // SFNT table offsets, and makes each face byte-distinct for deduplication!).
    let mut reg = build_minimal_truetype_font();
    reg.extend_from_slice(&[0, 0, 0, 1]);
    let mut bold = build_minimal_truetype_font();
    bold.extend_from_slice(&[0, 0, 0, 2]);
    let mut ital = build_minimal_truetype_font();
    ital.extend_from_slice(&[0, 0, 0, 3]);
    let mut bi = build_minimal_truetype_font();
    bi.extend_from_slice(&[0, 0, 0, 4]);

    let four_face_typo = ExportTypography::from_export_faces(&[
        ("LiberationSans-Regular.ttf", &reg),
        ("LiberationSans-Bold.ttf", &bold),
        ("LiberationSans-Italic.ttf", &ital),
        ("LiberationSans-BoldItalic.ttf", &bi),
    ])
    .without_fallbacks();

    // 1. Regular-only scene with embed_fonts=true: Liberation Sans stack + exactly 1 @font-face (400/normal).
    let mut reg_scene = ChartScene::new("svg-reg", "Regular", 240.0, 100.0, Some(Rgba8::WHITE));
    reg_scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("Regular Label"),
        anchor_pt: PointPt::new(20.0, 50.0),
        anchor: TextAnchor::Start,
        font_size_pt: 11.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));
    let embed_opts = SvgExportOptions { embed_fonts: true, outline_text: false, ..SvgExportOptions::default() };
    let reg_svg = render_svg_with_typography(&reg_scene, &embed_opts, &four_face_typo, None).expect("render regular svg");
    validate_svg_structure(&reg_svg).expect("valid regular svg");
    assert!(
        reg_svg.contains("font-family=\"Liberation Sans, Arial, Helvetica, sans-serif\""),
        "expected Liberation Sans font stack when export faces present:\n{reg_svg}"
    );
    assert_eq!(reg_svg.matches("@font-face").count(), 1, "Regular-only scene must embed 1 @font-face:\n{reg_svg}");
    assert!(
        reg_svg.contains("@font-face { font-family: \"Liberation Sans\"; font-weight: 400; font-style: normal;"),
        "expected explicit font-weight: 400 and font-style: normal:\n{reg_svg}"
    );

    // 2. Regular + Bold + Italic scene with embed_fonts=true: embeds exactly 3 faces (not BoldItalic).
    let mut styled_scene = ChartScene::new("svg-styled", "Styled", 240.0, 100.0, Some(Rgba8::WHITE));
    styled_scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: parse_markup("Reg <b>Bold</b> <i>Ital</i>"),
        anchor_pt: PointPt::new(20.0, 50.0),
        anchor: TextAnchor::Start,
        font_size_pt: 11.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));
    let styled_svg = render_svg_with_typography(&styled_scene, &embed_opts, &four_face_typo, None).expect("render styled svg");
    validate_svg_structure(&styled_svg).expect("valid styled svg");
    assert_eq!(styled_svg.matches("@font-face").count(), 3, "Regular+Bold+Italic must embed 3 @font-face rules:\n{styled_svg}");
    assert!(styled_svg.contains("font-weight: 400; font-style: normal;"), "missing Regular descriptor");
    assert!(styled_svg.contains("font-weight: 700; font-style: normal;"), "missing Bold descriptor");
    assert!(styled_svg.contains("font-weight: 400; font-style: italic;"), "missing Italic descriptor");
    assert!(!styled_svg.contains("font-weight: 700; font-style: italic;"), "unused BoldItalic must not be embedded");

    // 3. Empty ExportTypography preserves Helvetica, Arial, sans-serif without @font-face.
    let empty_typo = ExportTypography::from_export_faces(&[]).without_fallbacks();
    let empty_svg = render_svg_with_typography(&reg_scene, &embed_opts, &empty_typo, None).expect("render empty typo svg");
    validate_svg_structure(&empty_svg).expect("valid empty typo svg");
    assert!(empty_svg.contains("font-family=\"Helvetica, Arial, sans-serif\""), "empty typography must preserve Helvetica stack:\n{empty_svg}");
    assert!(!empty_svg.contains("@font-face"), "empty typography must not emit @font-face");

    // 4. Custom TTF uses custom family name in font-family and @font-face.
    let custom_typo = ExportTypography::with_custom_ttf(&custom_bytes).expect("custom ttf").without_fallbacks();
    let custom_svg = render_svg_with_typography(&reg_scene, &embed_opts, &custom_typo, None).expect("render custom svg");
    validate_svg_structure(&custom_svg).expect("valid custom svg");
    assert_eq!(custom_svg.matches("@font-face").count(), 1);
    assert!(custom_svg.contains("CurveBook Sans"), "custom TTF family name must appear in SVG:\n{custom_svg}");

    // 5. Outlined SVG routes through ExportTypography and records fallback events.
    let mut fb_scene = ChartScene::new("svg-fb", "Fallback", 240.0, 100.0, Some(Rgba8::WHITE));
    fb_scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("A∞"),
        anchor_pt: PointPt::new(20.0, 50.0),
        anchor: TextAnchor::Start,
        font_size_pt: 11.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));
    let outline_opts = SvgExportOptions { outline_text: true, ..SvgExportOptions::default() };
    let mut fallbacks: Vec<ExportFallbackEvent> = Vec::new();
    let outlined_svg = render_svg_with_typography(&fb_scene, &outline_opts, &four_face_typo, Some(&mut fallbacks)).expect("render outlined svg");
    validate_svg_structure(&outlined_svg).expect("valid outlined svg");
    assert!(
        fallbacks.iter().any(|ev| ev.source == FontFallbackSource::CleanroomStrokeOutline && ev.sample_chars.contains(&'∞')),
        "expected CleanroomStrokeOutline fallback for uncovered '∞', got: {fallbacks:?}"
    );

    // 6. Editable font-embedded SVG (`embed_fonts: true`) records viewer-substitution fallbacks
    //    for characters outside the embedded primary face (such as CJK), and none for covered ASCII.
    let mut covered_fb: Vec<ExportFallbackEvent> = Vec::new();
    let _ = render_svg_with_typography(&reg_scene, &embed_opts, &four_face_typo, Some(&mut covered_fb)).expect("render covered embedded svg");
    assert!(covered_fb.is_empty(), "covered ASCII text must not emit embedded-SVG fallback warnings: {covered_fb:?}");

    let mut cjk_scene = ChartScene::new("svg-cjk", "CJK", 240.0, 100.0, Some(Rgba8::WHITE));
    cjk_scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("Dose 浓度 テスト"),
        anchor_pt: PointPt::new(20.0, 50.0),
        anchor: TextAnchor::Start,
        font_size_pt: 11.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));
    let mut cjk_fb: Vec<ExportFallbackEvent> = Vec::new();
    let cjk_svg = render_svg_with_typography(&cjk_scene, &embed_opts, &four_face_typo, Some(&mut cjk_fb)).expect("render cjk embedded svg");
    validate_svg_structure(&cjk_svg).expect("valid cjk embedded svg");
    let viewer_sub = cjk_fb
        .iter()
        .find(|ev| ev.source == FontFallbackSource::HostSystemFont { face_name: String::from("viewer-substituted") })
        .expect("expected viewer-substituted fallback event for uncovered CJK characters in font-embedded SVG");
    assert_eq!(viewer_sub.char_count, 5, "expected 5 uncovered CJK characters, got: {viewer_sub:?}");
    assert!(viewer_sub.sample_chars.contains(&'浓') && viewer_sub.sample_chars.contains(&'度'));
    assert!(!viewer_sub.sample_chars.contains(&'D') && !viewer_sub.sample_chars.contains(&' '));
}

#[test]
fn svg_embed_fonts_records_fallback_when_face_disallows_embedding() {
    use curvebook_svg::render_svg_with_typography;
    use curvebook_text::{ExportFallbackEvent, ExportTypography, FontFallbackSource, build_minimal_truetype_font};

    // Build a valid synthetic SFNT covering ASCII "ABC" whose OS/2 fsType = 0x0002 (Restricted License embedding).
    let mut restricted = build_minimal_truetype_font();
    let num_tables = u16::from_be_bytes([restricted[4], restricted[5]]) as usize;
    let mut patched_os2 = false;
    for i in 0..num_tables {
        let rec = 12 + i * 16;
        if &restricted[rec..rec + 4] == b"OS/2" {
            let off = u32::from_be_bytes([restricted[rec + 8], restricted[rec + 9], restricted[rec + 10], restricted[rec + 11]]) as usize;
            restricted[off + 8] = 0x00;
            restricted[off + 9] = 0x02;
            patched_os2 = true;
        }
    }
    assert!(patched_os2, "minimal SFNT fixture must include an OS/2 table");

    let restricted_typo = ExportTypography::from_export_faces(&[("Restricted-Regular.ttf", &restricted)]).without_fallbacks();
    let mut scene = ChartScene::new("svg-restricted", "Restricted Face", 200.0, 80.0, Some(Rgba8::WHITE));
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("ABC"),
        anchor_pt: PointPt::new(20.0, 40.0),
        anchor: TextAnchor::Start,
        font_size_pt: 11.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));

    let embed_opts = SvgExportOptions { embed_fonts: true, outline_text: false, ..SvgExportOptions::default() };
    let mut fallbacks: Vec<ExportFallbackEvent> = Vec::new();
    let svg = render_svg_with_typography(&scene, &embed_opts, &restricted_typo, Some(&mut fallbacks)).expect("render svg");
    validate_svg_structure(&svg).expect("valid svg");
    assert!(!svg.contains("@font-face"), "restricted OS/2 fsType=0x0002 face must not emit @font-face:\n{svg}");
    let viewer_sub = fallbacks
        .iter()
        .find(|ev| ev.source == FontFallbackSource::HostSystemFont { face_name: String::from("viewer-substituted") })
        .expect("expected viewer-substituted fallback event when face is skipped due to embedding restrictions");
    assert_eq!(viewer_sub.char_count, 3, "all 3 visible characters in 'ABC' must record viewer substitution: {viewer_sub:?}");
    assert!(viewer_sub.sample_chars.contains(&'A') && viewer_sub.sample_chars.contains(&'B') && viewer_sub.sample_chars.contains(&'C'));
}

#[test]
fn cb_746_outlined_svg_text_renders_valid_paths_within_budget() {
    use curvebook_svg::render_svg_with_typography;
    use curvebook_text::ExportTypography;

    let typo = ExportTypography::bundled_only();
    let mut scene = ChartScene::new("svg-outlined-budget", "Budget", 400.0, 100.0, Some(Rgba8::WHITE));
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("ABCDEFGHIJ".repeat(10)),
        anchor_pt: PointPt::new(10.0, 50.0),
        anchor: TextAnchor::Start,
        font_size_pt: 12.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));

    let opts = SvgExportOptions { outline_text: true, ..SvgExportOptions::default() };
    let svg = render_svg_with_typography(&scene, &opts, typo, None).expect("outlined text within budget must render");
    validate_svg_structure(&svg).expect("valid svg");
    assert!(svg.contains("<path d=\""), "outlined text must emit glyph path elements");
}

#[test]
fn interleaved_push_clip_and_push_group_closes_clip_at_pop_clip() {
    use curvebook_chart::{FillPaint, Path2D, RectPt};

    let mut scene = ChartScene::new("svg-interleaved", "Interleaved", 200.0, 100.0, Some(Rgba8::WHITE));
    scene.primitives.push(ScenePrimitive::PushClip { rect: RectPt::new(10.0, 10.0, 50.0, 50.0) });
    scene.primitives.push(ScenePrimitive::PushGroup { id: String::from("series-a") });
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::rect(RectPt::new(12.0, 12.0, 10.0, 10.0)),
        fill: Some(FillPaint::solid(Rgba8::rgb(200, 0, 0))),
        stroke: None,
        clip: None,
    });
    scene.primitives.push(ScenePrimitive::PopClip);
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::rect(RectPt::new(120.0, 12.0, 10.0, 10.0)),
        fill: Some(FillPaint::solid(Rgba8::rgb(0, 0, 200))),
        stroke: None,
        clip: None,
    });
    scene.primitives.push(ScenePrimitive::PopGroup);

    let svg = render_svg(&scene, &SvgExportOptions { pretty: true, ..SvgExportOptions::default() }).expect("render interleaved svg");
    validate_svg_structure(&svg).expect("valid svg xml");

    // First path (red) must sit inside clip-path, while second path (blue) must appear AFTER clip-path closes.
    let clip_open = svg.find("clip-path=\"url(#").expect("clip-path open");
    let red_pos = svg.find("#C80000").expect("red path");
    let blue_pos = svg.find("#0000C8").expect("blue path");
    assert!(clip_open < red_pos && red_pos < blue_pos);
    let between = svg.get(red_pos..blue_pos).expect("slice between red and blue");
    assert!(
        between.matches("</g>").count() >= 2,
        "PopClip inside PushGroup must close inner group and clip group before reopening group for unclipped blue path:\n{svg}"
    );
}
