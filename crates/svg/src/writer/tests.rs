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

#[test]
fn clip_registry_validate_rect_rejects_non_finite_and_negative_dims() {
    use curvebook_chart::{ChartScene, Path2D, PointPt, RectPt, ScenePrimitive};
    use curvebook_palette::Rgba8;

    use super::{ClipRegistry, SvgError, SvgExportOptions, render_svg};

    ClipRegistry::validate_rect(RectPt::new(0.0, 0.0, 0.0, 0.0)).expect("zero-extent finite clip rect is valid");

    let bad_rects = [
        RectPt { x: f64::NAN, y: 0.0, width: 10.0, height: 10.0 },
        RectPt { x: 0.0, y: f64::INFINITY, width: 10.0, height: 10.0 },
        RectPt { x: 0.0, y: 0.0, width: f64::NEG_INFINITY, height: 10.0 },
        RectPt { x: 0.0, y: 0.0, width: 10.0, height: f64::NAN },
        RectPt { x: 0.0, y: 0.0, width: -5.0, height: 10.0 },
        RectPt { x: 0.0, y: 0.0, width: 10.0, height: -5.0 },
    ];
    let opts = SvgExportOptions::default();

    for rect in bad_rects {
        let mut clip_scene = ChartScene::new("svg-bad-clip", "Bad Clip", 100.0, 100.0, Some(Rgba8::WHITE));
        clip_scene.primitives.push(ScenePrimitive::PushClip { rect });
        let err = render_svg(&clip_scene, &opts).expect_err("PushClip with invalid rect must fail");
        assert!(matches!(err, SvgError::InvalidScene { .. }), "expected InvalidScene for PushClip {rect:?}, got {err:?}");

        // Invisible path (no active fill or stroke) still validates its clip rectangle.
        let mut invisible_path_scene = ChartScene::new("svg-invis-clip", "Invis Clip", 100.0, 100.0, None);
        invisible_path_scene.primitives.push(ScenePrimitive::Path {
            path: Path2D::line(PointPt::new(0.0, 0.0), PointPt::new(10.0, 10.0)),
            fill: None,
            stroke: None,
            clip: Some(rect),
        });
        let err = render_svg(&invisible_path_scene, &opts).expect_err("invisible path with invalid clip must fail");
        assert!(matches!(err, SvgError::InvalidScene { .. }), "expected InvalidScene for invisible path clip {rect:?}, got {err:?}");
    }
}

#[test]
fn svg_output_budget_enforced_incrementally_before_later_primitives() {
    use curvebook_chart::{ChartScene, Path2D, PointPt, ScenePrimitive, StrokePaint};
    use curvebook_palette::Rgba8;
    use curvebook_text::ExportTypography;

    use super::{SvgError, SvgExportOptions, SvgRenderCtx, render_svg_with_limits};

    // Primitive 0..6 exceed the 300-byte budget; the trailing primitive has a NaN coordinate
    // that would return InvalidScene if incremental check_output_budget did not abort first.
    let mut scene = ChartScene::new("svg-inc-budget", "Inc Budget", 200.0, 100.0, None);
    for i in 0..8u32 {
        scene.primitives.push(ScenePrimitive::Path {
            path: Path2D::line(PointPt::new(0.0, f64::from(i)), PointPt::new(100.0, f64::from(i))),
            fill: None,
            stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.0)),
            clip: None,
        });
    }
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::line(PointPt::new(f64::NAN, 0.0), PointPt::new(10.0, 10.0)),
        fill: None,
        stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.0)),
        clip: None,
    });

    let err = render_svg_with_limits(&scene, &SvgExportOptions::default(), &[], 200).expect_err("must fail incrementally on budget");
    assert!(matches!(err, SvgError::ResourceLimit { .. }), "expected ResourceLimit before trailing NaN path, got {err:?}");

    let opts = SvgExportOptions::default();
    let mut ctx = SvgRenderCtx::new(&opts, ExportTypography::global_default(), None, String::new(), 64, String::from("t"), 64);
    ctx.body.push_str("0123456789");
    ctx.defs_estimated_bytes = 50;
    ctx.check_output_budget(4).expect("exact budget boundary must succeed");
    assert!(matches!(ctx.check_output_budget(5), Err(SvgError::ResourceLimit { .. })));
    assert!(matches!(ctx.check_output_budget(usize::MAX), Err(SvgError::ResourceLimit { .. })));

    // CB-1787: A single huge path overflowing remaining byte budget inside `write_path_d_into`
    // must return `SvgError::ResourceLimit` (never `InvalidScene`).
    let mut big_path = Path2D::new();
    big_path.commands.push(curvebook_chart::PathCmd::MoveTo(PointPt::new(0.0, 0.0)));
    for i in 1..200u32 {
        big_path.commands.push(curvebook_chart::PathCmd::LineTo(PointPt::new(f64::from(i) * 1.25, f64::from(i) * 0.75)));
    }
    let mut single_path_scene = ChartScene::new("svg-big-path", "Big Path", 200.0, 200.0, None);
    single_path_scene.primitives.push(ScenePrimitive::Path {
        path: big_path,
        fill: None,
        stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.0)),
        clip: None,
    });
    let err = render_svg_with_limits(&single_path_scene, &SvgExportOptions::default(), &[], 600).expect_err("big path must hit budget");
    assert!(matches!(err, SvgError::ResourceLimit { .. }), "oversized SVG path must return ResourceLimit, got {err:?}");
}

#[test]
fn validator_rejects_invalid_length_and_finite_number_list_attributes() {
    use super::SvgError;

    let valid = [format!(
        "<svg xmlns=\"{SVG_XMLNS}\" viewBox=\"0 0 100 100\" width=\"100pt\" height=\"50%\">\
             <rect x=\"-5\" y=\"-2.5\" width=\"0\" height=\"10\" opacity=\"0.5\" stroke-dasharray=\"none\"/>\
             <line x1=\"0\" y1=\"0\" x2=\"10\" y2=\"10\" stroke-width=\"1.5\" stroke-dasharray=\"4,2\" stroke-opacity=\"0.8\"/>\
             <text x=\"0\" y=\"0\" dx=\"1,2 3\">ok</text>\
             </svg>"
    )];
    for doc in valid {
        validate_svg_structure(&doc).unwrap_or_else(|err| panic!("expected valid SVG `{doc}`, got {err}"));
    }

    let invalid = [
        // validate_length_list: negative when non-negative required, non-finite, empty, non-numeric
        format!("<svg xmlns=\"{SVG_XMLNS}\" viewBox=\"0 0 10 10\" width=\"-10pt\"/>"),
        format!("<svg xmlns=\"{SVG_XMLNS}\" viewBox=\"0 0 10 10\" height=\"-1\"/>"),
        format!("<svg xmlns=\"{SVG_XMLNS}\" viewBox=\"0 0 10 10\"><path d=\"M0 0\" stroke-width=\"-0.5\"/></svg>"),
        format!("<svg xmlns=\"{SVG_XMLNS}\" viewBox=\"0 0 10 10\"><text x=\"NaN\" y=\"0\">a</text></svg>"),
        format!("<svg xmlns=\"{SVG_XMLNS}\" viewBox=\"0 0 10 10\"><text x=\"0\" y=\"inf\">a</text></svg>"),
        format!("<svg xmlns=\"{SVG_XMLNS}\" viewBox=\"0 0 10 10\" width=\"\"/>"),
        format!("<svg xmlns=\"{SVG_XMLNS}\" viewBox=\"0 0 10 10\"><circle cx=\"5\" cy=\"5\" r=\"bogus\"/></svg>"),
        // validate_finite_number_list: negative, non-finite, empty, non-numeric
        format!("<svg xmlns=\"{SVG_XMLNS}\" viewBox=\"0 0 10 10\"><rect x=\"0\" y=\"0\" width=\"5\" height=\"5\" opacity=\"-0.1\"/></svg>"),
        format!("<svg xmlns=\"{SVG_XMLNS}\" viewBox=\"0 0 10 10\"><rect x=\"0\" y=\"0\" width=\"5\" height=\"5\" fill-opacity=\"NaN\"/></svg>"),
        format!("<svg xmlns=\"{SVG_XMLNS}\" viewBox=\"0 0 10 10\"><rect x=\"0\" y=\"0\" width=\"5\" height=\"5\" stroke-opacity=\"inf\"/></svg>"),
        format!("<svg xmlns=\"{SVG_XMLNS}\" viewBox=\"0 0 10 10\"><rect x=\"0\" y=\"0\" width=\"5\" height=\"5\" opacity=\"\"/></svg>"),
        format!("<svg xmlns=\"{SVG_XMLNS}\" viewBox=\"0 0 10 10\"><path d=\"M0 0\" stroke-dasharray=\"-2,4\"/></svg>"),
        format!("<svg xmlns=\"{SVG_XMLNS}\" viewBox=\"0 0 10 10\"><path d=\"M0 0\" stroke-dasharray=\"NaN\"/></svg>"),
        format!("<svg xmlns=\"{SVG_XMLNS}\" viewBox=\"0 0 10 10\"><path d=\"M0 0\" stroke-dasharray=\"\"/></svg>"),
    ];
    for bad in invalid {
        let err = validate_svg_structure(&bad).expect_err(&format!("expected validation failure for: {bad}"));
        assert!(matches!(err, SvgError::ValidationFailed { .. }), "expected ValidationFailed for `{bad}`, got {err:?}");
    }
}

#[test]
fn invisible_path_rejects_non_finite_coordinates() {
    use curvebook_chart::{ChartScene, Path2D, PathCmd, PointPt, ScenePrimitive};

    use super::{SvgError, SvgExportOptions, render_svg};

    let opts = SvgExportOptions::default();

    let mut finite_scene = ChartScene::new("svg-invis-ok", "Finite Invis", 100.0, 100.0, None);
    finite_scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::line(PointPt::new(0.0, 0.0), PointPt::new(10.0, 10.0)),
        fill: None,
        stroke: None,
        clip: None,
    });
    render_svg(&finite_scene, &opts).expect("finite invisible path must succeed");

    let bad_cmds = [
        PathCmd::MoveTo(PointPt::new(f64::NAN, 0.0)),
        PathCmd::LineTo(PointPt::new(0.0, f64::INFINITY)),
        PathCmd::QuadTo { control: PointPt::new(f64::NEG_INFINITY, 1.0), to: PointPt::new(2.0, 2.0) },
        PathCmd::QuadTo { control: PointPt::new(1.0, 1.0), to: PointPt::new(2.0, f64::NAN) },
        PathCmd::CubicTo { c1: PointPt::new(f64::NAN, 0.0), c2: PointPt::new(1.0, 1.0), to: PointPt::new(2.0, 2.0) },
        PathCmd::CubicTo { c1: PointPt::new(0.0, 0.0), c2: PointPt::new(1.0, f64::INFINITY), to: PointPt::new(2.0, 2.0) },
        PathCmd::CubicTo { c1: PointPt::new(0.0, 0.0), c2: PointPt::new(1.0, 1.0), to: PointPt::new(f64::NEG_INFINITY, 2.0) },
    ];
    for cmd in bad_cmds {
        let mut path = Path2D::new();
        path.commands.push(cmd);
        let mut scene = ChartScene::new("svg-invis-nan", "NaN Invis", 100.0, 100.0, None);
        scene.primitives.push(ScenePrimitive::Path { path, fill: None, stroke: None, clip: None });
        let err = render_svg(&scene, &opts).expect_err("non-finite invisible path must fail");
        assert!(matches!(err, SvgError::InvalidScene { .. }), "expected InvalidScene for {cmd:?}, got {err:?}");
    }
}

#[test]
fn sanitize_svg_id_enforces_ascii_xml_id_rules() {
    use super::sanitize_svg_id;

    assert_eq!(sanitize_svg_id(""), "group");
    assert_eq!(sanitize_svg_id("   "), "group");
    assert_eq!(sanitize_svg_id("---"), "group");
    assert_eq!(sanitize_svg_id("αβγ"), "group");
    assert_eq!(sanitize_svg_id("123"), "_123");
    assert_eq!(sanitize_svg_id("0-panel"), "_0-panel");
    assert_eq!(sanitize_svg_id("series-1"), "series-1");
    assert_eq!(sanitize_svg_id("Series 1 (Ctrl)"), "Series-1-Ctrl");
    assert_eq!(sanitize_svg_id("_valid_id-2"), "_valid_id-2");
}

#[test]
fn unique_group_id_deduplicates_collisions_deterministically() {
    use std::collections::HashSet;

    use super::unique_group_id;

    let mut used = HashSet::new();
    assert_eq!(unique_group_id(&mut used, "series-1"), "series-1");
    assert_eq!(unique_group_id(&mut used, "series-1"), "series-1-2");
    assert_eq!(unique_group_id(&mut used, "series-1"), "series-1-3");
    assert_eq!(unique_group_id(&mut used, "axes"), "axes");
    assert_eq!(unique_group_id(&mut used, "axes"), "axes-2");
    assert_eq!(unique_group_id(&mut used, ""), "group");
    assert_eq!(unique_group_id(&mut used, "???"), "group-2");
}

#[test]
fn fmt_compact_f64_trims_trailing_zeros_and_normalizes_negative_zero() {
    use super::{SvgError, fmt_compact_f64};

    assert_eq!(fmt_compact_f64(12.500, 3).expect("12.5"), "12.5");
    assert_eq!(fmt_compact_f64(10.000, 3).expect("10"), "10");
    assert_eq!(fmt_compact_f64(-0.0001, 3).expect("-0.0001 -> 0"), "0");
    assert_eq!(fmt_compact_f64(-0.0, 3).expect("-0.0 -> 0"), "0");
    assert_eq!(fmt_compact_f64(0.25, 3).expect("0.25"), "0.25");
    assert_eq!(fmt_compact_f64(123.456, 3).expect("123.456"), "123.456");
    assert_eq!(fmt_compact_f64(10.0, 0).expect("10 prec 0"), "10");
    assert!(matches!(fmt_compact_f64(f64::NAN, 3), Err(SvgError::InvalidScene { .. })));
    assert!(matches!(fmt_compact_f64(f64::INFINITY, 3), Err(SvgError::InvalidScene { .. })));
}

#[test]
fn unclosed_push_group_and_extra_pop_group_emit_well_formed_svg() {
    use curvebook_chart::{ChartScene, Path2D, PointPt, ScenePrimitive, StrokePaint};
    use curvebook_palette::Rgba8;

    use crate::{SvgExportOptions, render_svg, validate_svg_structure};

    let mut scene = ChartScene::new("svg-unbalanced-group", "Unbalanced", 120.0, 80.0, None);
    scene.pop_group(); // extra pop at depth 0 must be ignored
    scene.push_group("outer");
    scene.push_group("outer");
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::line(PointPt::new(10.0, 10.0), PointPt::new(100.0, 70.0)),
        fill: None,
        stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.0)),
        clip: None,
    });
    // Intentionally omit both PopGroup calls to verify clean auto-closing.

    let svg = render_svg(&scene, &SvgExportOptions::default()).expect("render svg");
    validate_svg_structure(&svg).expect("auto-closed groups must be valid XML");
    let ids: Vec<&str> = svg.split("<g id=\"").skip(1).filter_map(|chunk| chunk.split('"').next()).collect();
    assert_eq!(ids.len(), 2, "{svg}");
    assert!(ids[0].starts_with("cb-") && ids[0].ends_with("-outer"), "{ids:?}");
    assert_eq!(ids[1], format!("{}-2", ids[0]));
}

#[test]
fn svg_scalar_trims_trailing_zeros_and_normalizes_negative_zero() {
    use super::format::format_scalar;

    assert_eq!(format_scalar(10.0, 3).expect("10.0"), "10");
    assert_eq!(format_scalar(1.5, 3).expect("1.5"), "1.5");
    assert_eq!(format_scalar(1.25, 2).expect("1.25"), "1.25");
    assert_eq!(format_scalar(-0.0, 3).expect("-0.0"), "0");
    assert_eq!(format_scalar(-0.0001, 3).expect("-0.0001"), "0");
    assert_eq!(format_scalar(-0.0001, 0).expect("-0.0001 prec 0"), "0");
    assert_eq!(format_scalar(100.0, 0).expect("100.0 prec 0"), "100");
    assert!(format_scalar(f64::NAN, 3).is_err());
    assert!(format_scalar(f64::INFINITY, 3).is_err());
}

#[test]
fn svg_path_elides_zero_delta_lineto_and_collapses_orthogonal_segments() {
    use curvebook_chart::{ChartScene, Path2D, PathCmd, PointPt, ScenePrimitive, StrokePaint};
    use curvebook_palette::Rgba8;

    use crate::{SvgExportOptions, render_svg, validate_svg_structure};

    let mut scene = ChartScene::new("svg-hv", "Orthogonal", 400.0, 300.0, None);
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D {
            commands: vec![
                PathCmd::MoveTo(PointPt::new(100.125, 200.25)),
                // Zero-delta at prec=3 -> elided.
                PathCmd::LineTo(PointPt::new(100.1251, 200.2501)),
                // Horizontal with shorter relative delta (+5 vs 105.125) -> h5.
                PathCmd::LineTo(PointPt::new(105.125, 200.25)),
                // Vertical with shorter relative delta (-2 vs 198.25) -> v-2.
                PathCmd::LineTo(PointPt::new(105.125, 198.25)),
                // Horizontal back to 10 (abs "10" shorter than rel "-95.125") -> H10.
                PathCmd::LineTo(PointPt::new(10.0, 198.25)),
                // Vertical to 5 (abs "5" shorter than rel "-193.25") -> V5.
                PathCmd::LineTo(PointPt::new(10.0, 5.0)),
                PathCmd::Close,
                // After Close, current point resets to subpath start (100.125, 200.25);
                // a vertical move from subpath start must collapse to V/v.
                PathCmd::LineTo(PointPt::new(100.125, 210.25)),
            ],
        },
        fill: None,
        stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.0)),
        clip: None,
    });

    let svg = render_svg(&scene, &SvgExportOptions { precision: 3, ..SvgExportOptions::default() }).expect("render orthogonal svg");
    validate_svg_structure(&svg).expect("valid orthogonal svg");
    assert!(svg.contains("d=\"M100.125 200.25 h5 v-2 H10 V5 Z v10\""), "expected compact H/V/h/v path with zero-delta LineTo elided:\n{svg}");
}

#[test]
fn svg_outlined_glyphs_deduplicate_into_defs_and_use_with_group_rotation() {
    use curvebook_chart::{ChartScene, PointPt, PositionedText, ScenePrimitive, TextAnchor};
    use curvebook_palette::Rgba8;
    use curvebook_text::{ExportTypography, RichText, build_minimal_truetype_font};

    use crate::{SvgExportOptions, render_svg_with_typography, validate_svg_structure};

    let ttf_bytes = build_minimal_truetype_font();
    let typo = ExportTypography::with_custom_ttf(&ttf_bytes).expect("minimal ttf").without_fallbacks();

    let mut single_scene = ChartScene::new("glyph-dedup-1", "Single", 300.0, 120.0, None);
    single_scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("A"),
        anchor_pt: PointPt::new(20.0, 60.0),
        anchor: TextAnchor::Start,
        font_size_pt: 12.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));

    let mut repeat_scene = ChartScene::new("glyph-dedup-2", "Repeated", 300.0, 120.0, None);
    repeat_scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("AAAAAAAAAA"),
        anchor_pt: PointPt::new(20.0, 60.0),
        anchor: TextAnchor::Start,
        font_size_pt: 12.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));
    repeat_scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("AAAAA"),
        anchor_pt: PointPt::new(20.0, 90.0),
        anchor: TextAnchor::Start,
        font_size_pt: 12.0,
        rotation_deg: -45.0,
        color: Rgba8::BLACK,
    }));

    let opts = SvgExportOptions { outline_text: true, ..SvgExportOptions::default() };
    let svg_single = render_svg_with_typography(&single_scene, &opts, &typo, None).expect("single glyph svg");
    let svg_repeat = render_svg_with_typography(&repeat_scene, &opts, &typo, None).expect("repeated glyph svg");
    validate_svg_structure(&svg_single).expect("valid single svg");
    validate_svg_structure(&svg_repeat).expect("valid repeated svg");

    // 15 occurrences of 'A' share a single `<path id="cb-<12hex>-g0" .../>` in `<defs>`.
    assert!(svg_repeat.contains("xmlns:xlink=\"http://www.w3.org/1999/xlink\""), "outlined SVG with <use> defs must declare xmlns:xlink");
    let (_, after_id) = svg_repeat.split_once("<path id=\"").unwrap_or(("", ""));
    let (glyph_id, _) = after_id.split_once('"').unwrap_or(("", ""));
    assert!(
        glyph_id.starts_with("cb-") && glyph_id.ends_with("-g0") && glyph_id.len() == "cb-".len() + 12 + "-g0".len(),
        "unexpected prefixed glyph id {glyph_id:?}"
    );
    assert_eq!(svg_repeat.matches("<path id=\"").count(), 1, "expected exactly 1 deduplicated glyph <path> def:\n{svg_repeat}");
    let use_needle = format!("<use xlink:href=\"#{glyph_id}\" href=\"#{glyph_id}\"");
    assert_eq!(svg_repeat.matches(&use_needle).count(), 15, "expected 15 <use> instances referencing #{glyph_id}:\n{svg_repeat}");
    assert!(
        svg_repeat.contains("<g transform=\"rotate(-45, 20, 90)\" role=\"img\" aria-label=\"AAAAA\">"),
        "expected single <g transform=\"rotate(...)\"> wrapper with aria-label for rotated outlined text:\n{svg_repeat}"
    );
    // Size stays compact: 15 glyphs must be well under 10x a single glyph SVG.
    assert!(
        svg_repeat.len() < svg_single.len() * 10,
        "deduplicated 15-glyph SVG ({} B) should be compact vs single-glyph ({} B)",
        svg_repeat.len(),
        svg_single.len()
    );
}

#[test]
fn svg_path_preserves_zero_length_stroked_subpath_dot() {
    use curvebook_chart::{ChartScene, LineCap, Path2D, PathCmd, PointPt, ScenePrimitive, StrokePaint};
    use curvebook_palette::Rgba8;

    use crate::{SvgExportOptions, render_svg, validate_svg_structure};

    let mut scene = ChartScene::new("svg-dot", "Stroked Dot", 100.0, 100.0, None);
    let mut stroke = StrokePaint::solid(Rgba8::BLACK, 4.0);
    stroke.cap = LineCap::Round;
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D {
            commands: vec![
                PathCmd::MoveTo(PointPt::new(10.0, 20.0)),
                PathCmd::LineTo(PointPt::new(10.0, 20.0)),
                PathCmd::MoveTo(PointPt::new(50.0, 60.0)),
                PathCmd::LineTo(PointPt::new(50.0, 60.0)),
            ],
        },
        fill: None,
        stroke: Some(stroke),
        clip: None,
    });

    let svg = render_svg(&scene, &SvgExportOptions::default()).expect("render zero-length stroked dots");
    validate_svg_structure(&svg).expect("valid dot svg");
    assert!(svg.contains("d=\"M10 20 h0 M50 60 h0\""), "zero-length stroked subpaths must retain segment for cap rendering:\n{svg}");
}

#[test]
fn svg_rejects_over_primitive_budget_before_rasterizing_selective_layers() {
    use curvebook_chart::{ChartScene, Path2D, PointPt, RasterLayer, RectPt, ScenePrimitive, StrokePaint};
    use curvebook_palette::Rgba8;

    use super::{MAX_SVG_PRIMITIVES, SvgError, SvgExportOptions, render_svg};

    let mut scene = ChartScene::new("svg-over-budget-layer", "Over Budget", 100.0, 100.0, Some(Rgba8::WHITE));
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::rect(RectPt::new(0.0, 0.0, 100.0, 100.0)),
        fill: Some(curvebook_chart::FillPaint::solid(Rgba8::WHITE)),
        stroke: None,
        clip: None,
    });
    let line = ScenePrimitive::Path {
        path: Path2D::line(PointPt::new(1.0, 1.0), PointPt::new(10.0, 10.0)),
        fill: None,
        stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.0)),
        clip: None,
    };
    scene.primitives.resize(MAX_SVG_PRIMITIVES + 10, line);
    scene.raster_layers.push(RasterLayer {
        id: String::from("layer-0"),
        primitive_start: 0,
        primitive_end: 5,
        bounds_pt: RectPt::new(0.0, 0.0, 5000.0, 5000.0),
        clip: None,
        dpi: 600,
    });

    let opts = SvgExportOptions { transparent_bg: true, rasterize_layers: true, ..SvgExportOptions::default() };
    let t0 = std::time::Instant::now();
    let err = render_svg(&scene, &opts).expect_err("must reject effective_prim_count > MAX_SVG_PRIMITIVES");
    assert!(matches!(err, SvgError::ResourceLimit { .. }), "expected ResourceLimit, got {err:?}");
    assert!(t0.elapsed().as_millis() < 500, "budget check should reject before rasterizing selective layer: {:?}", t0.elapsed());
}

#[test]
fn svg_editable_text_enforces_output_budget_per_span_before_entity_expansion() {
    use curvebook_chart::{ChartScene, Path2D, PointPt, PositionedText, ScenePrimitive, StrokePaint, TextAnchor};
    use curvebook_palette::Rgba8;
    use curvebook_text::RichText;

    use super::{SvgError, SvgExportOptions, render_svg_with_limits};

    let mut scene = ChartScene::new("svg-text-budget", "Text Budget", 200.0, 100.0, None);
    // 100 '&' chars expand to 500 bytes of `&amp;` in XML.
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("&".repeat(100)),
        anchor_pt: PointPt::new(10.0, 20.0),
        anchor: TextAnchor::Start,
        font_size_pt: 12.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));
    // Trailing invalid primitive proves write_editable_text aborted before returning to render_svg_core.
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::line(PointPt::new(f64::NAN, 0.0), PointPt::new(5.0, 5.0)),
        fill: None,
        stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.0)),
        clip: None,
    });

    let err = render_svg_with_limits(&scene, &SvgExportOptions::default(), &[], 400).expect_err("must reject XML-expanded span");
    assert!(matches!(err, SvgError::ResourceLimit { .. }), "expected ResourceLimit inside write_editable_text, got {err:?}");
}

#[test]
fn svg_outlined_text_emits_xml_escaped_role_img_and_aria_label() {
    use curvebook_chart::{ChartScene, PointPt, PositionedText, ScenePrimitive, TextAnchor};
    use curvebook_palette::Rgba8;
    use curvebook_text::{ExportTypography, RichText, build_minimal_truetype_font};

    use crate::{SvgExportOptions, render_svg_with_typography, validate_svg_structure};

    let ttf_bytes = build_minimal_truetype_font();
    let typo = ExportTypography::with_custom_ttf(&ttf_bytes).expect("minimal ttf").without_fallbacks();

    let mut scene = ChartScene::new("svg-a11y-outline", "A11y Outlines", 300.0, 140.0, None);
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("A < B & \"C\""),
        anchor_pt: PointPt::new(20.0, 50.0),
        anchor: TextAnchor::Start,
        font_size_pt: 12.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("Y-axis > 0"),
        anchor_pt: PointPt::new(40.0, 100.0),
        anchor: TextAnchor::Middle,
        font_size_pt: 12.0,
        rotation_deg: -90.0,
        color: Rgba8::BLACK,
    }));

    let opts = SvgExportOptions { outline_text: true, ..SvgExportOptions::default() };
    let svg = render_svg_with_typography(&scene, &opts, &typo, None).expect("render outlined svg");
    validate_svg_structure(&svg).expect("outlined svg with aria-label must pass XML validation");
    assert!(
        svg.contains("<g role=\"img\" aria-label=\"A &lt; B &amp; &quot;C&quot;\">"),
        "expected XML-escaped aria-label on unrotated outlined <g>:\n{svg}"
    );
    assert!(
        svg.contains("<g transform=\"rotate(-90, 40, 100)\" role=\"img\" aria-label=\"Y-axis &gt; 0\">"),
        "expected XML-escaped aria-label on rotated outlined <g>:\n{svg}"
    );
}

#[test]
fn svg_embedded_font_face_subsets_ttf_with_format_and_unicode_range() {
    use curvebook_chart::{ChartScene, PointPt, PositionedText, ScenePrimitive, TextAnchor};
    use curvebook_palette::Rgba8;
    use curvebook_text::{EXPORT_FONTS, ExportTypography, RichText, build_minimal_truetype_font};

    use crate::{SvgExportOptions, render_svg_with_typography, validate_svg_structure};

    let ttf_bytes = build_minimal_truetype_font();
    let typo = ExportTypography::with_custom_ttf(&ttf_bytes).expect("minimal ttf").without_fallbacks();

    let mut scene = ChartScene::new("svg-subset-font", "Subset Font", 240.0, 100.0, None);
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("AB"),
        anchor_pt: PointPt::new(20.0, 50.0),
        anchor: TextAnchor::Start,
        font_size_pt: 12.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));

    let opts = SvgExportOptions { outline_text: false, embed_fonts: true, ..SvgExportOptions::default() };
    let svg = render_svg_with_typography(&scene, &opts, &typo, None).expect("render embedded svg");
    validate_svg_structure(&svg).expect("embedded subset svg must be valid XML");
    assert!(svg.contains("format(\"truetype\")"), "expected format(\"truetype\") in @font-face:\n{svg}");
    assert!(svg.contains("unicode-range: U+0041-0042;"), "expected unicode-range in @font-face:\n{svg}");

    // When bundled export fonts are compiled in, verify dramatic size reduction vs raw base64 face.
    if let Some((_, raw_face)) = EXPORT_FONTS.first() {
        let bundled_svg = render_svg_with_typography(&scene, &opts, ExportTypography::global_default(), None).expect("bundled svg");
        validate_svg_structure(&bundled_svg).expect("bundled subset svg valid");
        assert!(bundled_svg.contains("format(\"truetype\")"));
        assert!(bundled_svg.contains("unicode-range: U+0041-0042;"));
        let raw_b64_len = raw_face.len().div_ceil(3) * 4;
        assert!(
            bundled_svg.len() * 4 < raw_b64_len,
            "subset embedded SVG ({} bytes) should be far smaller than whole base64 face ({raw_b64_len} bytes)",
            bundled_svg.len()
        );
    }
}
