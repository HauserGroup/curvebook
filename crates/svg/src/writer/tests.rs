use super::validate_svg_structure;
use crate::SVG_XMLNS;

#[test]
fn validator_accepts_tolerated_xml_constructs_and_entities() {
    let fixtures = [
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><!-- header comment -->\
             <svg xmlns=\"{SVG_XMLNS}\" viewBox=\"0 0 120 80\">\
             <style><![CDATA[.axis {{ stroke: #000; }}]]></style>\
             <text x=\"10\" y=\"20\" data-label=\"A &amp; B &#x03B1;\">1 &lt; 2 &amp; &#160; &#x03B2;</text>\
             </svg><!-- trailing comment -->"
        ),
        format!("<svg xmlns=\"{SVG_XMLNS}\" viewBox=\"0 0 10 10\"/>"),
        format!("<?xml-stylesheet type=\"text/css\" href=\"fig.css\"?><svg xmlns=\"{SVG_XMLNS}\" viewBox=\"0 0 10 10\"></svg>"),
    ];
    for fixture in fixtures {
        validate_svg_structure(&fixture).unwrap_or_else(|err| panic!("expected valid fixture `{fixture}`, got {err}"));
    }
}

#[test]
fn validator_rejects_malformed_xml_comments_cdata_attrs_and_entities() {
    let invalid = [
        format!("<!-- unclosed comment <svg xmlns=\"{SVG_XMLNS}\" viewBox=\"0 0 10 10\"/>"),
        format!("<!-- bad -- comment --><svg xmlns=\"{SVG_XMLNS}\" viewBox=\"0 0 10 10\"/>"),
        format!("<![CDATA[outside]]><svg xmlns=\"{SVG_XMLNS}\" viewBox=\"0 0 10 10\"/>"),
        format!("stray text<svg xmlns=\"{SVG_XMLNS}\" viewBox=\"0 0 10 10\"/>"),
        format!("<svg xmlns=\"{SVG_XMLNS}\" viewBox=\"0 0 10 10\"/><![CDATA[after]]>"),
        format!("<svg xmlns=\"{SVG_XMLNS}\" viewBox=\"0 0 10 10\"/>stray"),
        format!("<svg xmlns=\"{SVG_XMLNS}\" viewBox=\"0 0 10 10\" id=\"a<b\"/>"),
        format!("<svg xmlns=\"{SVG_XMLNS}\" viewBox=\"0 0 10 10\" id=\"a\" id=\"b\"/>"),
        format!("<svg xmlns=\"{SVG_XMLNS}\" viewBox=\"0 0 10 10\" id=\"&#x0B;\"/>"),
        format!("<svg xmlns=\"{SVG_XMLNS}\" viewBox=\"0 0 10 10\" id=\"A & B\"/>"),
        format!("<svg xmlns=\"{SVG_XMLNS}\" viewBox=\"0 0 10 10\"><text>&foo bar;</text></svg>"),
        format!("<svg xmlns=\"{SVG_XMLNS}\" viewBox=\"0 0 10 10\"><g>"),
        format!("<svg xmlns=\"{SVG_XMLNS}\" viewBox=\"0 0 10 10\"><1bad/></svg>"),
        format!("<svg xmlns=\"{SVG_XMLNS}\" viewBox=\"0 0 10 10\" 1bad=\"x\"/>"),
    ];
    for bad in invalid {
        assert!(validate_svg_structure(&bad).is_err(), "expected validation failure for: {bad}");
    }
}

#[test]
fn sec10_07_font_face_family_alignment_and_cdata_escaping() {
    use curvebook_chart::{ChartScene, PointPt, PositionedText, ScenePrimitive, TextAnchor};
    use curvebook_palette::Rgba8;
    use curvebook_text::{RichSpan, RichText};

    use super::{escape_cdata_text, render_svg_with_bundled_fonts};
    use crate::SvgExportOptions;

    assert_eq!(escape_cdata_text("x]]>y"), "x]]]]><![CDATA[>y");

    let mut scene = ChartScene::new("svg-sec10-07", "Font Alignment", 320.0, 120.0, Some(Rgba8::WHITE));
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::new(vec![
            RichSpan::plain("Default Family "),
            RichSpan { font_family: Some(String::from("ChartSerif")), ..RichSpan::plain("Explicit") },
        ]),
        anchor_pt: PointPt::new(20.0, 60.0),
        font_size_pt: 12.0,
        anchor: TextAnchor::Start,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));

    let synthetic_fonts: &[(&str, &[u8])] = &[("Plot]]>Sans", b"\x00\x01\x00\x00fontbytes")];
    let opts = SvgExportOptions { outline_text: false, embed_fonts: true, ..SvgExportOptions::default() };
    let svg = render_svg_with_bundled_fonts(&scene, &opts, synthetic_fonts).expect("render svg with bundled fonts");

    validate_svg_structure(&svg).expect("SVG with ]]> font name must pass XML validation");
    assert!(svg.contains("@font-face"), "expected @font-face rule: {svg}");
    assert!(svg.contains("Plot]]\\3e Sans"), "CSS font-family must escape '>' inside CDATA: {svg}");
    assert_eq!(svg.matches("]]></style>").count(), 1, "CDATA must terminate exactly once at </style>: {svg}");
    assert!(svg.contains("font-family=\"&quot;Plot]]\\3e Sans&quot;"), "text font-family must include aligned @font-face name: {svg}");
    assert!(svg.contains("ChartSerif"), "explicit span font-family should remain in fallback stack: {svg}");

    let no_embed = SvgExportOptions { outline_text: false, embed_fonts: false, ..SvgExportOptions::default() };
    let plain_svg = render_svg_with_bundled_fonts(&scene, &no_embed, synthetic_fonts).expect("render without font embed");
    assert!(!plain_svg.contains("@font-face"));
    assert!(!plain_svg.contains("Plot]]"));
}

#[test]
fn transparent_bg_omits_sheet_background_and_preserves_foreground() {
    use curvebook_chart::{ChartScene, FillPaint, Path2D, RectPt, ScenePrimitive};
    use curvebook_palette::Rgba8;

    use crate::{SvgExportOptions, render_svg, validate_svg_structure};

    let mut scene = ChartScene::new("svg-trans", "Transparent SVG", 200.0, 120.0, Some(Rgba8::WHITE));
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::rect(RectPt::new(20.0, 20.0, 60.0, 40.0)),
        fill: Some(FillPaint::solid(Rgba8::rgb(12, 90, 180))),
        stroke: None,
        clip: None,
    });

    let opaque = render_svg(&scene, &SvgExportOptions { transparent_bg: false, ..SvgExportOptions::default() }).expect("opaque svg");
    validate_svg_structure(&opaque).expect("opaque svg valid");
    assert!(opaque.contains("fill=\"#FFFFFF\""), "opaque SVG must include white sheet background: {opaque}");
    assert!(opaque.contains("fill=\"#0C5AB4\""), "opaque SVG must include foreground path: {opaque}");

    let transparent = render_svg(&scene, &SvgExportOptions { transparent_bg: true, ..SvgExportOptions::default() }).expect("transparent svg");
    validate_svg_structure(&transparent).expect("transparent svg valid");
    assert!(!transparent.contains("fill=\"#FFFFFF\""), "transparent SVG must omit opaque white background: {transparent}");
    assert!(transparent.contains("fill=\"#0C5AB4\""), "transparent SVG must preserve foreground path: {transparent}");
}

#[test]
fn aud11_07_svg_output_byte_budget_enforced_incrementally() {
    use curvebook_chart::{ChartScene, Path2D, PointPt, ScenePrimitive, StrokePaint};
    use curvebook_palette::Rgba8;

    use super::{SvgError, SvgExportOptions, render_svg_with_limits};

    let mut scene = ChartScene::new("svg-budget", "Budget", 200.0, 100.0, Some(Rgba8::WHITE));
    for i in 0..50u32 {
        scene.primitives.push(ScenePrimitive::Path {
            path: Path2D::line(PointPt::new(0.0, f64::from(i)), PointPt::new(100.0, f64::from(i))),
            fill: None,
            stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.0)),
            clip: None,
        });
    }
    let err = render_svg_with_limits(&scene, &SvgExportOptions::default(), &[], 1024).expect_err("must reject over-budget SVG");
    assert!(matches!(err, SvgError::ResourceLimit { .. }));
}
