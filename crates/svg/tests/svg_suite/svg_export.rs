#![allow(clippy::unwrap_used, clippy::expect_used)]

use curvebook_chart::{
    ChartScene, FillPaint, LineCap, LineJoin, Path2D, PathCmd, PointPt, PositionedText, RectPt, ScenePrimitive, SceneRasterImage, StrokePaint,
    TextAnchor, compile_graph, compile_layout,
};
use curvebook_doc::{
    CropInsetsPt, DataSheet, GraphSheet, ImageMimeKind, LayoutSheet, LayoutSpec, MAX_IMAGE_DIM_PX, ProjectDocument, SheetId, SubcolumnMode,
    TableArchetype, XyTable,
};
use curvebook_palette::{LineDashStyle, OKABE_ITO_BLUE, OKABE_ITO_VERMILION, Rgba8};
use curvebook_svg::{MAX_SVG_PATH_COMMANDS, MAX_SVG_PRIMITIVES, SVG_XMLNS, SvgError, SvgExportOptions, render_svg, validate_svg_structure};
use curvebook_text::{RichSpan, RichText, SpanScript, SpanSlope, SpanWeight, parse_markup};

fn sample_rich_scene() -> ChartScene {
    let mut scene = ChartScene::new("graph-dose", "IC50 & α-Curve <Test> \"1\" 'A'", 320.0, 240.0, Some(Rgba8::WHITE));
    let plot = RectPt::new(40.0, 24.0, 250.0, 176.0);

    scene.primitives.push(ScenePrimitive::PushClip { rect: plot });
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D {
            commands: vec![
                PathCmd::MoveTo(PointPt::new(40.0, 160.0)),
                PathCmd::LineTo(PointPt::new(140.0, 120.0)),
                PathCmd::LineTo(PointPt::new(290.0, 60.0)),
                PathCmd::LineTo(PointPt::new(290.0, 180.0)),
                PathCmd::LineTo(PointPt::new(40.0, 180.0)),
                PathCmd::Close,
            ],
        },
        fill: Some(FillPaint::solid(OKABE_ITO_BLUE.with_alpha(85))),
        stroke: None,
        clip: None,
    });
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D {
            commands: vec![
                PathCmd::MoveTo(PointPt::new(40.0, 140.0)),
                PathCmd::QuadTo { control: PointPt::new(150.0, 40.0), to: PointPt::new(290.0, 80.0) },
            ],
        },
        fill: None,
        stroke: Some(StrokePaint {
            color: OKABE_ITO_VERMILION,
            width_pt: 1.5,
            dash: LineDashStyle::Dashed,
            cap: LineCap::Round,
            join: LineJoin::Round,
        }),
        clip: Some(plot),
    });
    scene.primitives.push(ScenePrimitive::PopClip);

    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: parse_markup("<b>IC<sub>50</sub></b> = 10<sup>-6</sup> µM (α, β, ΔG, χ²)"),
        anchor_pt: PointPt::new(165.0, 224.0),
        anchor: TextAnchor::Middle,
        font_size_pt: 10.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: parse_markup("<i>Response</i> (%)"),
        anchor_pt: PointPt::new(14.0, 112.0),
        anchor: TextAnchor::Middle,
        font_size_pt: 10.0,
        rotation_deg: -90.0,
        color: Rgba8::BLACK,
    }));

    scene
}

#[test]
fn byte_determinism_across_repeated_exports_and_negative_zero() {
    let mut scene = sample_rich_scene();
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::line(PointPt::new(-0.0, -0.0), PointPt::new(10.0, -1e-7)),
        fill: None,
        stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.0)),
        clip: Some(RectPt { x: -0.0, y: -0.0, width: 100.0, height: 100.0 }),
    });
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("Origin"),
        anchor_pt: PointPt::new(-0.0, -0.0),
        anchor: TextAnchor::Start,
        font_size_pt: 9.0,
        rotation_deg: -0.0,
        color: Rgba8::BLACK,
    }));

    for outline in [false, true] {
        for pretty in [true, false] {
            let opts = SvgExportOptions { pretty, include_xml_declaration: true, outline_text: outline, ..SvgExportOptions::default() };
            let first = render_svg(&scene, &opts).expect("first render");
            let second = render_svg(&scene, &opts).expect("second render");
            assert_eq!(first, second, "SVG output must be byte-for-byte deterministic (outline={outline}, pretty={pretty})");
            assert!(!first.contains("-0.000"), "negative zero leaked into SVG: {first}");
            assert!(!first.contains("\"-0\""), "negative zero integer leaked into SVG: {first}");
            validate_svg_structure(&first).expect("valid deterministic SVG");
        }
    }

    let prec0_opts = SvgExportOptions { precision: 0, ..SvgExportOptions::default() };
    let prec0_svg = render_svg(&scene, &prec0_opts).expect("precision 0 render");
    assert!(prec0_svg.contains("width=\"320pt\" height=\"240pt\" viewBox=\"0 0 320 240\""));
    assert!(!prec0_svg.contains("\"-0\""), "precision 0 must normalize -0.0 to 0: {prec0_svg}");
    assert!(!prec0_svg.contains("M-0 "), "precision 0 path must normalize -0.0 to 0: {prec0_svg}");
    assert!(!prec0_svg.contains(" -0 "), "precision 0 path arg must normalize -0.0 to 0: {prec0_svg}");
    validate_svg_structure(&prec0_svg).expect("precision 0 valid");
}

#[test]
fn svg11_root_metadata_and_path_geometry() {
    let mut scene = ChartScene::new("s1", "Cubic & Quad Curves", 200.0, 150.0, None);
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D {
            commands: vec![
                PathCmd::MoveTo(PointPt::new(10.0, 20.0)),
                PathCmd::CubicTo { c1: PointPt::new(40.0, 10.0), c2: PointPt::new(80.0, 90.0), to: PointPt::new(120.0, 50.0) },
                PathCmd::QuadTo { control: PointPt::new(150.0, 20.0), to: PointPt::new(180.0, 80.0) },
                PathCmd::Close,
            ],
        },
        fill: Some(FillPaint::solid(Rgba8::rgb(0x1B, 0x9E, 0x77))),
        stroke: Some(StrokePaint { color: Rgba8::BLACK, width_pt: 2.0, dash: LineDashStyle::Solid, cap: LineCap::Square, join: LineJoin::Bevel }),
        clip: None,
    });

    let opts = SvgExportOptions { include_xml_declaration: true, include_metadata: true, precision: 2, ..SvgExportOptions::default() };
    let svg = render_svg(&scene, &opts).expect("render svg");
    validate_svg_structure(&svg).expect("valid svg");

    assert!(svg.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n"));
    assert!(svg.contains(&format!("xmlns=\"{SVG_XMLNS}\"")));
    assert!(svg.contains("version=\"1.1\""));
    assert!(svg.contains("width=\"200pt\" height=\"150pt\" viewBox=\"0 0 200 150\""));
    assert!(svg.contains("<title>Cubic &amp; Quad Curves</title>"));
    assert!(svg.contains("d=\"M10 20 C40 10 80 90 120 50 Q150 20 180 80 Z\""));
    assert!(svg.contains("stroke-linecap=\"square\" stroke-linejoin=\"bevel\""));
    assert!(!svg.contains("stroke-dasharray="), "solid stroke must omit dasharray");

    let no_meta = SvgExportOptions { include_metadata: false, ..opts };
    let svg_no_meta = render_svg(&scene, &no_meta).expect("render without metadata");
    assert!(!svg_no_meta.contains("<title>"));
}

#[test]
fn editable_text_supports_rich_tspans_greek_anchors_and_rotation() {
    let mut scene = ChartScene::new("t1", "Typography", 300.0, 200.0, None);
    let rich = RichText::new(vec![
        RichSpan { text: String::from("IC"), weight: SpanWeight::Bold, ..RichSpan::plain("") },
        RichSpan { text: String::from("50"), script: SpanScript::Subscript, scale: 0.7, ..RichSpan::plain("") },
        RichSpan { text: String::from(" (10"), ..RichSpan::plain("") },
        RichSpan { text: String::from("-6"), script: SpanScript::Superscript, scale: 0.7, ..RichSpan::plain("") },
        RichSpan { text: String::from(" µM α/β/γ/Δ/χ)"), slope: SpanSlope::Italic, color: Some(OKABE_ITO_BLUE), ..RichSpan::plain("") },
    ]);

    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich,
        anchor_pt: PointPt::new(150.0, 100.0),
        anchor: TextAnchor::End,
        font_size_pt: 12.0,
        rotation_deg: 45.0,
        color: Rgba8::BLACK,
    }));

    let svg = render_svg(&scene, &SvgExportOptions { outline_text: false, ..SvgExportOptions::default() }).expect("render editable text");
    validate_svg_structure(&svg).expect("valid editable text svg");

    assert!(svg.contains("<text "));
    assert!(svg.contains("text-anchor=\"end\""));
    assert!(svg.contains("transform=\"rotate(45, 150, 100)\""));
    assert!(svg.contains("font-weight=\"bold\""));
    assert!(svg.contains("font-style=\"italic\""));
    assert!(svg.contains("fill=\"#0072B2\""));
    assert!(svg.contains("µM α/β/γ/Δ/χ"));
    assert!(svg.contains("font-size=\"8.4\""), "sub/sup scale 0.7 * 12 = 8.4");
    assert!(svg.contains("dy=\"2.4\""), "subscript shifts down by 0.20 * 12 = 2.4");
    assert!(svg.contains("dy=\"-2.4\""), "baseline span after subscript restores baseline with dy=-2.4");
    assert!(svg.contains("dy=\"-4.2\""), "superscript shifts up by -0.35 * 12 = -4.2");
    assert!(svg.contains("dy=\"4.2\""), "baseline span after superscript restores baseline with dy=+4.2");
    assert!(!svg.contains("</tspan>\n"), "must not inject whitespace between <tspan> elements");
    assert!(!svg.contains("</tspan> <tspan"), "must not inject spaces between <tspan> elements");
}

#[test]
fn outlined_glyph_mode_emits_paths_without_text_elements_and_honors_anchor_and_rotation() {
    let make_scene = |anchor: TextAnchor, rotation_deg: f64| {
        let mut s = ChartScene::new("o1", "", 240.0, 180.0, None);
        s.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: parse_markup("IC<sub>50</sub> αβ"),
            anchor_pt: PointPt::new(120.0, 90.0),
            anchor,
            font_size_pt: 12.0,
            rotation_deg,
            color: Rgba8::rgba(10, 20, 30, 200),
        }));
        s
    };

    let opts = SvgExportOptions { outline_text: true, ..SvgExportOptions::default() };
    let svg_start = render_svg(&make_scene(TextAnchor::Start, 0.0), &opts).expect("outlined start");
    let svg_end = render_svg(&make_scene(TextAnchor::End, 0.0), &opts).expect("outlined end");
    let svg_rot = render_svg(&make_scene(TextAnchor::Middle, 90.0), &opts).expect("outlined rotated");

    for svg in [&svg_start, &svg_end, &svg_rot] {
        validate_svg_structure(svg).expect("valid outlined SVG");
        assert!(!svg.contains("<text"), "outlined mode must not emit <text>");
        assert!(!svg.contains("<tspan"), "outlined mode must not emit <tspan>");
        assert!(svg.contains("xmlns:xlink=\"http://www.w3.org/1999/xlink\""), "outlined SVG with <use> defs must declare xmlns:xlink");
        let (_, after_id) = svg.split_once("<path id=\"").unwrap_or(("", ""));
        let (glyph_id, _) = after_id.split_once('"').unwrap_or(("", ""));
        assert!(
            glyph_id.starts_with("cb-") && glyph_id.ends_with("-g0") && glyph_id.len() == "cb-".len() + 12 + "-g0".len(),
            "unexpected glyph id {glyph_id:?}"
        );
        assert!(svg.contains("<defs>") && svg.contains(&format!("<path id=\"{glyph_id}\" d=\"")));
        assert!(
            svg.contains(&format!("<use xlink:href=\"#{glyph_id}\" href=\"#{glyph_id}\"")),
            "outlined mode must emit <use> glyph instances with xlink:href and href"
        );
        assert!(svg.contains("fill=\"#0A141E\" fill-opacity=\"0.784\" fill-rule=\"nonzero\" stroke=\"none\""));
    }
    assert!(
        svg_rot.contains("<g transform=\"rotate(90, 120, 90)\" role=\"img\" aria-label=\""),
        "rotated outlined text must wrap glyph <use>s in <g transform=\"rotate(...)\" role=\"img\" aria-label=\"...\">"
    );
    assert_ne!(svg_start, svg_end, "TextAnchor::End must shift glyph positions relative to Start");
    assert_ne!(svg_start, svg_rot, "90 deg rotation must transform glyph group");
}

#[test]
fn clip_rects_nesting_and_deduplication() {
    let mut scene = ChartScene::new("clip", "Clipped", 200.0, 200.0, None);
    let outer = RectPt::new(10.0, 10.0, 180.0, 180.0);
    let inner = RectPt::new(30.0, 30.0, 100.0, 100.0);

    // Extra PopClip at depth 0 should be safely ignored; unclosed PushClip should auto-close.
    scene.primitives.push(ScenePrimitive::PopClip);
    scene.primitives.push(ScenePrimitive::PushClip { rect: outer });
    scene.primitives.push(ScenePrimitive::PushClip { rect: inner });
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::line(PointPt::new(0.0, 0.0), PointPt::new(200.0, 200.0)),
        fill: None,
        stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.0)),
        clip: Some(outer),
    });
    scene.primitives.push(ScenePrimitive::PopClip);
    // Intentionally omit second PopClip to verify clean auto-closing.

    let svg = render_svg(&scene, &SvgExportOptions::default()).expect("render clipped");
    validate_svg_structure(&svg).expect("balanced clip SVG");

    assert!(svg.contains("<defs>"));
    let prefix = svg.split("<clipPath id=\"").nth(1).and_then(|s| s.split("-clip-0\">").next()).expect("prefixed clip-0");
    assert!(prefix.starts_with("cb-"), "expected cb-<hash> prefix, got {prefix}");
    assert!(svg.contains(&format!("<clipPath id=\"{prefix}-clip-0\">")));
    assert!(svg.contains(&format!("<clipPath id=\"{prefix}-clip-1\">")));
    assert_eq!(svg.matches("<clipPath ").count(), 2, "identical outer clip rect must be deduplicated");
    assert!(svg.contains(&format!("<g clip-path=\"url(#{prefix}-clip-0)\">")));
    assert!(svg.contains(&format!("<g clip-path=\"url(#{prefix}-clip-1)\">")));
    assert!(svg.contains(&format!("clip-path=\"url(#{prefix}-clip-0)\"/>")));
    assert_eq!(svg.matches("<g ").count(), svg.matches("</g>").count());
}

#[test]
fn dash_arrays_and_translucent_fills_and_strokes() {
    let mut scene = ChartScene::new("styles", "Styles", 200.0, 120.0, None);
    let styles = [
        LineDashStyle::Solid,
        LineDashStyle::Dashed,
        LineDashStyle::Dotted,
        LineDashStyle::DashDot,
        LineDashStyle::DashDotDot,
        LineDashStyle::LongDash,
    ];

    for (idx, dash) in styles.into_iter().enumerate() {
        let y = 15.0 + (idx as f64) * 15.0;
        scene.primitives.push(ScenePrimitive::Path {
            path: Path2D::line(PointPt::new(10.0, y), PointPt::new(190.0, y)),
            fill: Some(FillPaint::solid(Rgba8::rgba(0x00, 0x72, 0xB2, 128))),
            stroke: Some(StrokePaint { color: Rgba8::rgba(0xD5, 0x5E, 0x00, 64), width_pt: 2.0, dash, cap: LineCap::Round, join: LineJoin::Miter }),
            clip: None,
        });
    }

    let svg = render_svg(&scene, &SvgExportOptions { precision: 0, ..SvgExportOptions::default() }).expect("render styles");
    validate_svg_structure(&svg).expect("valid styles SVG");

    assert!(svg.contains("fill=\"#0072B2\" fill-opacity=\"0.502\""));
    assert!(svg.contains("stroke=\"#D55E00\" stroke-opacity=\"0.251\""));
    assert!(svg.contains("stroke-dasharray=\"8,5\""), "Dashed with width 2 -> 4*2, 2.5*2");
    assert!(svg.contains("stroke-dasharray=\"2,4\""), "Dotted with width 2 -> 1*2, 2*2");
    assert!(svg.contains("stroke-dasharray=\"9,4,2,4\""), "DashDot");
    assert!(svg.contains("stroke-dasharray=\"9,4,2,4,2,4\""), "DashDotDot");
    assert!(svg.contains("stroke-dasharray=\"14,6\""), "LongDash");
    assert_eq!(svg.matches("stroke-dasharray=").count(), 5, "Solid must not emit dasharray");
}

#[test]
fn xml_escaping_and_entity_preservation() {
    let mut scene = ChartScene::new("esc", "p < 0.001 & \"Group A's\" > B", 240.0, 100.0, None);
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::new(vec![RichSpan {
            text: String::from("A < B & C > D \"q\" 's'"),
            font_family: Some(String::from("Noto & \"Sans\"")),
            ..RichSpan::plain("")
        }]),
        anchor_pt: PointPt::new(20.0, 50.0),
        anchor: TextAnchor::Start,
        font_size_pt: 11.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));

    let svg = render_svg(&scene, &SvgExportOptions::default()).expect("render escaped");
    validate_svg_structure(&svg).expect("valid escaped SVG");
    assert!(svg.contains("<title>p &lt; 0.001 &amp; &quot;Group A&apos;s&quot; &gt; B</title>"));
    assert!(svg.contains(">A &lt; B &amp; C &gt; D &quot;q&quot; &apos;s&apos;</tspan>"));
    assert!(svg.contains("font-family=\"Noto &amp; &quot;Sans&quot;\""));
}

#[test]
fn validator_rejects_malformed_and_non_finite_svgs_and_invalid_scenes() {
    let mut bad_scene = ChartScene::new("bad", "Bad", 100.0, 100.0, None);
    bad_scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::line(PointPt::new(0.0, f64::NAN), PointPt::new(10.0, 10.0)),
        fill: None,
        stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.0)),
        clip: None,
    });
    assert!(matches!(render_svg(&bad_scene, &SvgExportOptions::default()), Err(SvgError::InvalidScene { .. })));

    let mut bad_dim = ChartScene::new("bad-dim", "Bad", 100.0, 100.0, None);
    bad_dim.width_pt = 0.0;
    assert!(matches!(render_svg(&bad_dim, &SvgExportOptions::default()), Err(SvgError::InvalidScene { .. })));

    let invalid_svgs = [
        "",
        "<g xmlns=\"http://www.w3.org/2000/svg\"></g>",
        "<svg viewBox=\"0 0 100 100\"></svg>",
        "<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>",
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 100 100\"><g></svg>",
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 100 100\"></svg><g/>",
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 NaN 100\"></svg>",
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 100 100\"><path d=\"M0 inf L10 10\"/></svg>",
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 100 100\"><text transform=\"rotate(NaN, 0, 0)\"></text></svg>",
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 100 100\"><text><tspan>A & B</tspan></text></svg>",
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 100 100\"><text><tspan>A\u{0000}B</tspan></text></svg>",
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 100 100\"><text><tspan>A\u{000B}B</tspan></text></svg>",
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 100 100\"><text><tspan>A\u{0001}B</tspan></text></svg>",
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 100 100\"><text><tspan>A\u{FFFE}B</tspan></text></svg>",
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 100 100\"><text><tspan>A\u{FFFF}B</tspan></text></svg>",
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 100 100\"><text><tspan>&#0;</tspan></text></svg>",
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 100 100\"><text><tspan>&#x0B;</tspan></text></svg>",
    ];
    for bad in invalid_svgs {
        assert!(validate_svg_structure(bad).is_err(), "expected validation failure for: {bad}");
    }

    // Valid scientific text content containing literal "NaN" or "Infinity" must still pass.
    let valid_nan_label =
        format!("<svg xmlns=\"{SVG_XMLNS}\" viewBox=\"0 0 100 100\"><text x=\"10\" y=\"20\"><tspan>NaN / Infinity</tspan></text></svg>");
    validate_svg_structure(&valid_nan_label).expect("literal text 'NaN' must be allowed");

    // Compact scientific path syntax must validate cleanly.
    let compact_path = format!("<svg xmlns=\"{SVG_XMLNS}\" viewBox=\"0 0 100 100\"><path d=\"M1e-2-3.5L10,20Z\" stroke-width=\"1pt\"/></svg>");
    validate_svg_structure(&compact_path).expect("compact SVG path syntax must validate");

    let defaults = SvgExportOptions::default();
    assert!(!defaults.outline_text);
    assert!(defaults.pretty);
    assert_eq!(defaults.precision, 3);
}

#[test]
fn compiled_chart_and_layout_scenes_export_valid_svg() {
    let mut doc = ProjectDocument::default();
    let archetype = TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 2, 6).expect("xy table"));
    let data = DataSheet::new(SheetId::new("data-1"), "Kinetics", archetype).expect("data sheet");
    let graph = GraphSheet::new_uninitialized_for_data(SheetId::new("graph-1"), &data).expect("graph sheet");
    let layout = LayoutSheet::new(SheetId::new("layout-1"), "Figure 1", LayoutSpec::default()).expect("layout sheet");
    doc.add_data_sheet(data).expect("add data");
    doc.add_graph_sheet(graph.clone()).expect("add graph");
    doc.add_layout_sheet(layout.clone()).expect("add layout");

    let g_scene = compile_graph(&graph, &doc).expect("compile graph");
    let l_scene = compile_layout(&layout, &doc).expect("compile layout");

    for scene in [&g_scene, &l_scene] {
        for outline_text in [false, true] {
            let opts = SvgExportOptions { outline_text, ..SvgExportOptions::default() };
            let svg = render_svg(scene, &opts).expect("export compiled scene");
            validate_svg_structure(&svg).expect("validate compiled scene SVG");
        }
    }
}

#[test]
fn render_svg_strips_xml_forbidden_control_and_noncharacter_codepoints() {
    let mut scene = ChartScene::new("xml-ctrl", "Dose\u{0000}\u{000B}\u{FFFE}Curve\u{FFFF}", 240.0, 120.0, Some(Rgba8::WHITE));
    let mut span = RichSpan::plain("Group\u{000B}A\u{0001}B\u{000C}C\u{001F}D\u{FFFE}\u{FFFF}\t\n");
    span.font_family = Some(String::from("Helv\u{0007}etica"));
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::new(vec![span]),
        anchor_pt: PointPt::new(20.0, 40.0),
        font_size_pt: 12.0,
        anchor: TextAnchor::Start,
        color: Rgba8::BLACK,
        rotation_deg: 0.0,
    }));

    let svg = render_svg(&scene, &SvgExportOptions::default()).expect("render SVG");
    let invalid: Vec<char> =
        svg.chars().filter(|&c| !matches!(c as u32, 0x09 | 0x0A | 0x0D | 0x20..=0xD7FF | 0xE000..=0xFFFD | 0x10000..=0x10_FFFF)).collect();
    assert!(invalid.is_empty(), "SVG output contains forbidden XML 1.0 chars: {invalid:?}");
    assert!(svg.contains("<title>DoseCurve</title>"));
    assert!(svg.contains("font-family=\"Helvetica\""));
    validate_svg_structure(&svg).expect("sanitized SVG must validate");
}

fn cld_sample_document() -> (ProjectDocument, GraphSheet) {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, BracketLabelMode, BracketStyle, Cell, ColumnDesignHint, ColumnTable, CompactLetterDisplaySpec, OneWayAnovaSpec,
        PairwiseBracketSpec, PairwiseComparisonRecord, PairwiseDisplayMode, ResultSheet, ResultStatus,
    };

    let mut table = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 4).expect("column table");
    for (col, (title, base)) in [("Ctrl", 10.0), ("Mid", 14.0), ("High", 22.0)].into_iter().enumerate() {
        let ds = table.data_sets.get_mut(col).expect("column dataset");
        ds.title = String::from(title);
        ds.cells = vec![vec![Cell::number(base - 1.0)], vec![Cell::number(base)], vec![Cell::number(base + 1.0)], vec![Cell::number(base)]].into();
    }
    let ds = DataSheet::new(SheetId::new("col-cld"), "Treatment", TableArchetype::Column(table)).expect("data sheet");
    let spec = AnalysisSpec::new(SheetId::new("res-cld"), SheetId::new("col-cld"), AnalysisKind::OneWayAnova(OneWayAnovaSpec::default()))
        .expect("anova spec");
    let mut res = ResultSheet::new(spec).expect("result sheet");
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
            ci_lower: None,
            ci_upper: None,
            ci_coverage: None,
            standard_error: None,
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
            ci_lower: None,
            ci_upper: None,
            ci_coverage: None,
            standard_error: None,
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
            ci_lower: None,
            ci_upper: None,
            ci_coverage: None,
            standard_error: None,
        },
    ];

    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("graph-cld"), &ds).expect("graph sheet");
    gs.spec.title = String::from("CLD Export Title");
    gs.spec.compact_letter_display = Some(CompactLetterDisplaySpec::new(SheetId::new("res-cld")));
    gs.spec.pairwise_display_mode = PairwiseDisplayMode::CompactLetterDisplayOnly;
    gs.spec.comparisons = vec![PairwiseBracketSpec {
        result_sheet_id: SheetId::new("res-cld"),
        group_a: 0,
        group_b: 2,
        style: BracketStyle::Square,
        label_mode: BracketLabelMode::Custom(String::from("**sig**")),
        hide_if_non_significant: false,
        stroke_width_pt: 1.0,
        font_size_pt: 8.5,
        bracket_step_pt: Some(14.0),
        cells: None,
    }];

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds).expect("add data");
    doc.add_result_sheet(res).expect("add result");
    doc.add_graph_sheet(gs.clone()).expect("add graph");
    (doc, gs)
}

fn extract_svg_text_xy(svg: &str, tspan_text: &str) -> (f64, f64) {
    let needle = format!(">{tspan_text}</tspan>");
    let line = svg.lines().find(|l| l.contains(&needle)).expect("SVG text line for CLD label");
    let parse_attr = |attr: &str| -> f64 {
        let key = format!("{attr}=\"");
        let (_, after_key) = line.split_once(&key).expect("SVG coordinate attribute");
        let (val, _) = after_key.split_once('"').expect("closing quote");
        val.parse::<f64>().expect("numeric SVG coordinate")
    };
    (parse_attr("x"), parse_attr("y"))
}

#[test]
fn cld_compiled_graph_exports_deterministic_editable_and_outlined_svg() {
    use curvebook_doc::PairwiseDisplayMode;

    let (doc, gs_cld) = cld_sample_document();
    let mut gs_ctl = gs_cld.clone();
    gs_ctl.spec.pairwise_display_mode = PairwiseDisplayMode::BracketsOnly;
    gs_ctl.spec.compact_letter_display = None;
    gs_ctl.spec.comparisons.clear();

    let mut gs_both = gs_cld.clone();
    gs_both.spec.pairwise_display_mode = PairwiseDisplayMode::BracketsAndCompactLetterDisplay;

    let scene_cld = compile_graph(&gs_cld, &doc).expect("compile cld scene");
    let scene_ctl = compile_graph(&gs_ctl, &doc).expect("compile control scene");
    let scene_both = compile_graph(&gs_both, &doc).expect("compile cld+bracket scene");

    for outline_text in [false, true] {
        let opts = SvgExportOptions { outline_text, ..SvgExportOptions::default() };
        let svg_a = render_svg(&scene_cld, &opts).expect("first cld svg");
        let svg_b = render_svg(&scene_cld, &opts).expect("second cld svg");
        assert_eq!(svg_a, svg_b, "CLD SVG must be byte-deterministic (outline={outline_text})");
        validate_svg_structure(&svg_a).expect("valid CLD SVG");

        let svg_ctl = render_svg(&scene_ctl, &opts).expect("control svg");
        validate_svg_structure(&svg_ctl).expect("valid control SVG");
        assert_ne!(svg_a, svg_ctl, "CLD letters must change SVG geometry/text (outline={outline_text})");

        if outline_text {
            assert!(!svg_a.contains("<text"), "outlined SVG must emit glyph paths, not <text>");
            assert!(svg_a.contains("<path d="));
        } else {
            assert!(svg_a.contains(">a</tspan>"), "missing CLD letter `a` in SVG:\n{svg_a}");
            assert!(svg_a.contains(">ab</tspan>"), "missing CLD letter `ab` in SVG:\n{svg_a}");
            assert!(svg_a.contains(">b</tspan>"), "missing CLD letter `b` in SVG:\n{svg_a}");
            assert!(!svg_a.contains(">sig</tspan>"), "CompactLetterDisplayOnly must suppress bracket label");
            assert!(!svg_ctl.contains(">ab</tspan>"), "control SVG must omit CLD letters");

            let (xb, _) = extract_svg_text_xy(&svg_a, "b");
            let (xab, _) = extract_svg_text_xy(&svg_a, "ab");
            let (xa, _) = extract_svg_text_xy(&svg_a, "a");
            assert!(xb < xab && xab < xa, "expected Ctrl('b') < Mid('ab') < High('a') horizontally: {xb}, {xab}, {xa}");

            let svg_both = render_svg(&scene_both, &opts).expect("cld+bracket svg");
            validate_svg_structure(&svg_both).expect("valid combined SVG");
            let (_, y_sig) = extract_svg_text_xy(&svg_both, "sig");
            let (_, y_ab) = extract_svg_text_xy(&svg_both, "ab");
            assert!(y_sig + 8.0 < y_ab, "bracket label y={y_sig} must clear CLD label y={y_ab} without overlap");
        }
    }
}

#[test]
fn svg_interop_emits_xlink_and_suppresses_degenerate_strokes_and_alpha() {
    let mut no_img_scene = ChartScene::new("no-img", "Vector Only", 160.0, 120.0, Some(Rgba8::WHITE));
    no_img_scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::line(PointPt::new(10.0, 20.0), PointPt::new(150.0, 20.0)),
        fill: None,
        stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.5)),
        clip: None,
    });
    let no_img_svg = render_svg(&no_img_scene, &SvgExportOptions::default()).expect("render vector-only svg");
    validate_svg_structure(&no_img_svg).expect("valid vector-only svg");
    assert!(!no_img_svg.contains("xmlns:xlink"), "SVG without <image> must not emit unused xmlns:xlink");

    let mut scene = no_img_scene;
    scene.sheet_id = String::from("img-and-degenerate");
    // 1. Degenerate zero-width dashed stroke (like hidden minor gridlines).
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::line(PointPt::new(10.0, 40.0), PointPt::new(150.0, 40.0)),
        fill: None,
        stroke: Some(StrokePaint { color: Rgba8::BLACK, width_pt: 0.0, dash: LineDashStyle::DashDot, cap: LineCap::Butt, join: LineJoin::Miter }),
        clip: None,
    });
    // 2. Zero-alpha fill + stroke should be omitted cleanly.
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::rect(RectPt::new(20.0, 50.0, 40.0, 20.0)),
        fill: Some(FillPaint::solid(Rgba8::rgba(255, 0, 0, 0))),
        stroke: Some(StrokePaint::solid(Rgba8::rgba(0, 0, 255, 0), 1.0)),
        clip: None,
    });
    // 3. Zero-alpha text should not emit a ghost <text> element.
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: parse_markup("Ghost Label"),
        anchor_pt: PointPt::new(20.0, 60.0),
        font_size_pt: 10.0,
        anchor: TextAnchor::Start,
        color: Rgba8::rgba(0, 0, 0, 0),
        rotation_deg: 0.0,
    }));
    // 4. Embedded raster image should emit xmlns:xlink + both xlink:href and href for Illustrator/Office/SVG2.
    scene.primitives.push(ScenePrimitive::RasterImage(SceneRasterImage {
        asset_id: String::from("img-1"),
        media_type: ImageMimeKind::Png,
        pixel_size: (2, 2),
        rgba: curvebook_doc::SharedVec::from_vec(vec![255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 0, 255]),
        bounds_pt: RectPt::new(20.0, 30.0, 60.0, 60.0),
        crop: CropInsetsPt::default(),
        rotation_deg: 0.0,
        clip: None,
        content_hash: Default::default(),
    }));

    for outline_text in [false, true] {
        let svg = render_svg(&scene, &SvgExportOptions { outline_text, ..SvgExportOptions::default() }).expect("render image interop svg");
        validate_svg_structure(&svg).expect("valid image interop svg");
        assert!(svg.contains("xmlns:xlink=\"http://www.w3.org/1999/xlink\""), "missing xmlns:xlink (outline={outline_text})");
        assert!(svg.contains("xlink:href=\"data:image/png;base64,"), "missing xlink:href data URI (outline={outline_text})");
        assert!(svg.contains(" href=\"data:image/png;base64,"), "missing SVG2 href data URI (outline={outline_text})");
        assert!(!svg.contains("stroke-width=\"0.000\""), "unexpected zero stroke-width in SVG:\n{svg}");
        assert!(!svg.contains("stroke-dasharray=\"0.000"), "unexpected zero stroke-dasharray in SVG:\n{svg}");
        assert!(!svg.contains("Ghost Label"), "0-alpha text must be skipped cleanly");
    }
}

#[test]
fn svg_editable_tspan_overrides_parent_opacity_and_skips_orphan_clip_paths() {
    use curvebook_text::{RichSpan, RichText};

    let mut scene = ChartScene::new("opacity-clip", "Opacity & Clip", 200.0, 120.0, Some(Rgba8::WHITE));
    // 1. Opaque <tspan> inside a 0-alpha parent <text> must explicitly reset fill-opacity="1.000".
    let mut rich = RichText::default();
    let mut visible_span = RichSpan::plain("VisibleSpan");
    visible_span.color = Some(Rgba8::rgba(255, 0, 0, 255));
    rich.spans.push(visible_span);
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich,
        anchor_pt: PointPt::new(20.0, 40.0),
        font_size_pt: 10.0,
        anchor: TextAnchor::Start,
        color: Rgba8::rgba(0, 0, 0, 0),
        rotation_deg: 0.0,
    }));

    // 2. Invisible clipped path must NOT register an orphan <clipPath> in <defs>.
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::line(PointPt::new(10.0, 80.0), PointPt::new(190.0, 80.0)),
        fill: None,
        stroke: Some(StrokePaint::solid(Rgba8::BLACK, 0.0)),
        clip: Some(RectPt::new(10.0, 10.0, 180.0, 100.0)),
    });

    let svg = render_svg(&scene, &SvgExportOptions { outline_text: false, ..SvgExportOptions::default() }).expect("render editable svg");
    validate_svg_structure(&svg).expect("valid svg");
    assert!(
        svg.contains("fill=\"#FF0000\" fill-opacity=\"1\">VisibleSpan</tspan>"),
        "opaque tspan inside 0-alpha text must reset fill-opacity:\n{svg}"
    );
    assert!(!svg.contains("<clipPath"), "skipped invisible path must not leave an orphan <clipPath>:\n{svg}");
}

fn raster_prim(asset_id: &str, pixel_size: (u32, u32), rgba: Vec<u8>, bounds_pt: RectPt) -> ScenePrimitive {
    ScenePrimitive::RasterImage(SceneRasterImage {
        asset_id: String::from(asset_id),
        media_type: ImageMimeKind::Png,
        pixel_size,
        rgba: curvebook_doc::SharedVec::from_vec(rgba),
        bounds_pt,
        crop: CropInsetsPt::default(),
        rotation_deg: 0.0,
        clip: None,
        content_hash: Default::default(),
    })
}

fn forge_trailing_4_bytes_for_crc32(buf: &mut [u8], target_crc: u32) {
    let n = buf.len();
    assert!(n >= 4);
    let mut table = [0u32; 256];
    for (i, slot) in table.iter_mut().enumerate() {
        let mut c = u32::try_from(i).expect("u8");
        for _ in 0..8 {
            c = if (c & 1) != 0 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
        }
        *slot = c;
    }
    let (mut s, mut idxs) = (target_crc ^ 0xFFFF_FFFF, [0u8; 4]);
    for slot in idxs.iter_mut().rev() {
        let idx = table.iter().position(|&v| (v >> 24) == (s >> 24)).expect("unique CRC32 top byte");
        *slot = u8::try_from(idx).expect("u8");
        s = (s ^ table[idx]) << 8;
    }
    let mut c = crc32fast::hash(&buf[..n - 4]) ^ 0xFFFF_FFFF;
    for (i, idx) in idxs.into_iter().enumerate() {
        buf[n - 4 + i] = ((c & 0xFF) as u8) ^ idx;
        c = (c >> 8) ^ table[usize::from(idx)];
    }
}

#[test]
fn svg_resource_caps_stamp_dedup_and_crc32_collision_guard() {
    let opts = SvgExportOptions::default();

    // 1. Oversized primitive count, single-path command count, and raster dimension all fail cleanly.
    let mut many_prims = ChartScene::new("svg-many", "Many", 100.0, 100.0, None);
    many_prims.primitives.resize(MAX_SVG_PRIMITIVES + 1, ScenePrimitive::PopClip);
    let mut huge_path = Path2D { commands: Vec::with_capacity(MAX_SVG_PATH_COMMANDS + 1) };
    huge_path.commands.push(PathCmd::MoveTo(PointPt::new(0.0, 0.0)));
    huge_path.commands.resize(MAX_SVG_PATH_COMMANDS + 1, PathCmd::LineTo(PointPt::new(1.0, 1.0)));
    let mut cmd_scene = ChartScene::new("svg-cmds", "Cmds", 100.0, 100.0, None);
    cmd_scene.primitives.push(ScenePrimitive::Path { path: huge_path, fill: None, stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.0)), clip: None });
    let mut dim_scene = ChartScene::new("svg-dim", "Dim", 100.0, 100.0, None);
    dim_scene.primitives.push(raster_prim("huge", (MAX_IMAGE_DIM_PX + 1, 1), Vec::new(), RectPt::new(0.0, 0.0, 10.0, 10.0)));
    for bad in [&many_prims, &cmd_scene, &dim_scene] {
        assert!(matches!(render_svg(bad, &opts), Err(SvgError::ResourceLimit { .. })), "expected ResourceLimit for {}", bad.sheet_id);
    }

    // 2. 40 repeated 32x32 stamps emit one Base64 PNG <symbol>/<image> in <defs> and 40 <use> stamps.
    let rgba: Vec<u8> = (0..32u8).flat_map(|y| (0..32u8).flat_map(move |x| [x.wrapping_mul(7), y.wrapping_mul(9), x ^ y, 255])).collect();
    let mut stamp_scene = ChartScene::new("svg-stamps", "Stamps", 400.0, 400.0, Some(Rgba8::WHITE));
    for i in 0..40u32 {
        stamp_scene.primitives.push(raster_prim("tile", (32, 32), rgba.clone(), RectPt::new(f64::from(i) * 8.0, 10.0, 20.0, 20.0)));
    }
    let svg = render_svg(&stamp_scene, &opts).expect("render 40 stamps");
    validate_svg_structure(&svg).expect("valid SVG with <defs>/<symbol>/<use>");
    assert_eq!(svg.matches("<symbol id=\"").count(), 1, "repeated image must be defined once in <defs>");
    assert!(svg.contains("-img-0\""), "expected prefixed image id");
    assert_eq!(svg.matches("<image ").count(), 1, "only one <image> definition expected");
    assert_eq!(svg.matches("<use ").count(), 40, "expected 40 compact <use> stamps");
    assert_eq!(svg.matches("data:image/png;base64,").count(), 2, "Base64 URI appears once each for xlink:href and href");

    // 3. Distinct images with forged identical CRC32 must NOT collide in the dedup cache.
    let img_a = vec![255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 0, 255];
    let mut img_b = vec![10, 20, 30, 255, 40, 50, 60, 255, 70, 80, 90, 255, 0, 0, 0, 0];
    forge_trailing_4_bytes_for_crc32(&mut img_b, crc32fast::hash(&img_a));
    assert_ne!(img_a, img_b);
    assert_eq!(crc32fast::hash(&img_a), crc32fast::hash(&img_b));
    let mut crc_scene = ChartScene::new("svg-crc-collide", "CRC Collision", 200.0, 100.0, Some(Rgba8::WHITE));
    for (x, buf) in [(10.0, img_a), (80.0, img_b)] {
        crc_scene.primitives.push(raster_prim("", (2, 2), buf, RectPt::new(x, 10.0, 40.0, 40.0)));
    }
    let crc_svg = render_svg(&crc_scene, &opts).expect("render colliding SVG images");
    validate_svg_structure(&crc_svg).expect("valid svg");
    let crc_prefix = crc_svg.split("<symbol id=\"").nth(1).and_then(|s| s.split("-img-0\"").next()).expect("prefixed img-0");
    assert_eq!(crc_svg.matches(&format!("<symbol id=\"{crc_prefix}-img-")).count(), 2, "distinct images with identical CRC32 must NOT collide");
    assert!(crc_svg.contains(&format!("xlink:href=\"#{crc_prefix}-img-0\"")) && crc_svg.contains(&format!("xlink:href=\"#{crc_prefix}-img-1\"")));
}

fn group_ids(svg: &str) -> Vec<&str> {
    svg.split("<g id=\"").skip(1).filter_map(|chunk| chunk.split('"').next()).collect()
}

/// `true` when `svg` holds a semantic group `name` scoped as `cb-<12 hex>-<name>`.
fn has_scoped_group(svg: &str, name: &str) -> bool {
    group_ids(svg).iter().filter_map(|id| id.strip_prefix("cb-")).any(|rest| {
        rest.split_at_checked(12).is_some_and(|(hex, tail)| hex.bytes().all(|b| b.is_ascii_hexdigit()) && tail.strip_prefix('-') == Some(name))
    })
}

#[test]
fn cb_082_svg_ids_are_per_document_unique_and_self_contained() {
    use std::collections::BTreeSet;

    fn extract_ids(svg: &str) -> BTreeSet<String> {
        let mut ids = BTreeSet::new();
        for chunk in svg.split("id=\"").skip(1) {
            if let Some(id) = chunk.split('"').next() {
                ids.insert(id.to_owned());
            }
        }
        ids
    }

    fn extract_refs(svg: &str) -> Vec<String> {
        let mut refs = Vec::new();
        for chunk in svg.split("url(#").skip(1) {
            if let Some(id) = chunk.split(')').next() {
                refs.push(id.to_owned());
            }
        }
        for chunk in svg.split("href=\"#").skip(1) {
            if let Some(id) = chunk.split('"').next() {
                refs.push(id.to_owned());
            }
        }
        refs
    }

    let make_scene = |sheet_id: &str, title: &str, color: Rgba8, clip: RectPt| {
        let mut s = ChartScene::new(sheet_id, title, 220.0, 140.0, Some(Rgba8::WHITE));
        s.push_group("axes");
        s.primitives.push(ScenePrimitive::PushClip { rect: clip });
        s.primitives.push(ScenePrimitive::Path {
            path: Path2D::rect(RectPt::new(15.0, 15.0, 80.0, 50.0)),
            fill: Some(FillPaint::solid(color)),
            stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.0)),
            clip: Some(RectPt::new(12.0, 12.0, 90.0, 60.0)),
        });
        s.primitives.push(ScenePrimitive::PopClip);
        let rgba = vec![color.r, color.g, color.b, 255, 255, 255, 255, 255, 0, 0, 0, 255, color.r, 0, color.b, 255];
        s.primitives.push(raster_prim("a1", (2, 2), rgba, RectPt::new(110.0, 20.0, 40.0, 40.0)));
        s.pop_group();
        s
    };

    let s1 = make_scene("g-one", "Figure One", Rgba8::rgb(20, 90, 200), RectPt::new(10.0, 10.0, 100.0, 80.0));
    let s2 = make_scene("g-two", "Figure Two", Rgba8::rgb(200, 70, 20), RectPt::new(10.0, 10.0, 100.0, 80.0));
    let opts = SvgExportOptions::default();
    let svg1 = render_svg(&s1, &opts).expect("svg1");
    let svg2 = render_svg(&s2, &opts).expect("svg2");
    validate_svg_structure(&svg1).expect("valid svg1");
    validate_svg_structure(&svg2).expect("valid svg2");

    let ids1 = extract_ids(&svg1);
    let ids2 = extract_ids(&svg2);
    assert!(ids1.len() >= 4 && ids2.len() >= 4, "expected clip, image and group IDs in both documents");
    // CB-2027: every ID, including semantic groups, must differ between figures on one page.
    assert!(has_scoped_group(&svg1, "axes") && has_scoped_group(&svg2, "axes"));
    assert!(ids1.is_disjoint(&ids2), "SVG element IDs must be disjoint across scenes: {ids1:?} vs {ids2:?}");
    for (label, svg, ids) in [("svg1", &svg1, &ids1), ("svg2", &svg2, &ids2)] {
        for r in extract_refs(svg) {
            assert!(ids.contains(&r), "{label} dangling reference #{r} not in {ids:?}");
        }
    }
}

#[test]
fn svg_clip_registry_dedups_negative_zero_rounding_and_scales_deterministically() {
    // 1. `-0.0` vs `+0.0` and precision-rounded clip coordinates must deduplicate identically.
    let mut dedup_scene = ChartScene::new("clip-dedup", "Clip Dedup", 200.0, 200.0, None);
    let equivalent_clips = [
        RectPt::new(-0.0, 0.0, 10.0, 20.0),
        RectPt::new(0.0, -0.0, 10.0, 20.0),
        RectPt::new(10.004, 20.004, 30.004, 40.004),
        RectPt::new(10.001, 20.001, 30.001, 40.001),
    ];
    for clip in equivalent_clips {
        dedup_scene.primitives.push(ScenePrimitive::Path {
            path: Path2D::line(PointPt::new(0.0, 0.0), PointPt::new(10.0, 10.0)),
            fill: None,
            stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.0)),
            clip: Some(clip),
        });
    }
    let opts_p2 = SvgExportOptions { precision: 2, ..SvgExportOptions::default() };
    let dedup_svg = render_svg(&dedup_scene, &opts_p2).expect("render dedup svg");
    validate_svg_structure(&dedup_svg).expect("valid dedup svg");
    assert_eq!(dedup_svg.matches("<clipPath ").count(), 2, "expected 2 deduplicated clipPaths:\n{dedup_svg}");
    // Consecutive identical-paint paths sharing each deduplicated clip are hoisted into 2 `<g clip-path="...">` wrappers covering all 4 `<path>`s.
    assert_eq!(dedup_svg.matches("clip-path=\"url(#").count(), 2, "expected 2 hoisted clip-path <g> wrappers:\n{dedup_svg}");
    assert_eq!(dedup_svg.matches("<path ").count(), 4, "all 4 clipped line paths must still be emitted:\n{dedup_svg}");

    // 2. 500 distinct clip rects referenced twice each emit 500 deterministic `<clipPath>` entries in order.
    let mut many_scene = ChartScene::new("clip-many", "Many Clips", 600.0, 600.0, None);
    for pass in 0..2 {
        for i in 0..500_usize {
            let x = (i as f64) * 1.1;
            let y = (i as f64) * 0.7;
            many_scene.primitives.push(ScenePrimitive::Path {
                path: Path2D::line(PointPt::new(x, y), PointPt::new(x + 5.0, y + 5.0)),
                fill: None,
                stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.0)),
                clip: Some(RectPt::new(x, y, 25.0 + f64::from(pass == 99), 15.0)),
            });
        }
    }
    let opts = SvgExportOptions::default();
    let svg_a = render_svg(&many_scene, &opts).expect("render many clips pass 1");
    let svg_b = render_svg(&many_scene, &opts).expect("render many clips pass 2");
    assert_eq!(svg_a, svg_b, "clip registry output must remain byte-deterministic");
    validate_svg_structure(&svg_a).expect("valid many-clips svg");
    assert_eq!(svg_a.matches("<clipPath ").count(), 500);
    let prefix = svg_a.split("<clipPath id=\"").nth(1).and_then(|s| s.split("-clip-0\"").next()).expect("clip-0 prefix");
    let first_pos = svg_a.find(&format!("id=\"{prefix}-clip-0\"")).expect("clip-0");
    let mid_pos = svg_a.find(&format!("id=\"{prefix}-clip-250\"")).expect("clip-250");
    let last_pos = svg_a.find(&format!("id=\"{prefix}-clip-499\"")).expect("clip-499");
    assert!(first_pos < mid_pos && mid_pos < last_pos, "clipPath <defs> order must match insertion order");
}

#[test]
fn issue_cb955_outlined_text_skips_transparent_and_enforces_budgets() {
    let make_scene = |text: &str, color: Rgba8| {
        let mut s = ChartScene::new("outline-budget", "Outline Budget", 320.0, 240.0, Some(Rgba8::WHITE));
        s.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: RichText::plain(text),
            anchor_pt: PointPt::new(10.0, 20.0),
            anchor: TextAnchor::Start,
            font_size_pt: 12.0,
            rotation_deg: 0.0,
            color,
        }));
        s
    };
    let opts = SvgExportOptions { outline_text: true, ..SvgExportOptions::default() };

    let svg = render_svg(&make_scene("Transparent", Rgba8::rgba(0, 0, 0, 0)), &opts).expect("transparent outlined text");
    assert!(!svg.contains("fill-rule=\"nonzero\""), "alpha-0 outlined text must not emit glyph <path> elements:\n{svg}");

    let visible = render_svg(&make_scene("Visible", Rgba8::BLACK), &opts).expect("opaque outlined text");
    assert!(visible.contains("<path d=\""));

    let huge = "B".repeat(400_000);
    let err = render_svg(&make_scene(&huge, Rgba8::BLACK), &opts).expect_err("oversized outlined text must hit a budget mid-primitive");
    assert!(matches!(err, SvgError::ResourceLimit { .. }), "{err:?}");
}

#[test]
fn xy_graph_with_fit_legend_and_error_bars_exports_semantic_svg_groups_and_unique_ids() {
    use std::collections::HashSet;

    use curvebook_chart::{compile_graph, compile_layout};
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, Cell, CurveSamplePoint, DataSheet, ErrorBarMetric, ErrorBarSpec, FittedCurveOverlay, GraphSheet,
        JournalWidthPreset, LayoutItem, LayoutSheet, LayoutSpec, LinearRegressionSpec, ProjectDocument, RegressionOverlaySpec, ResultSheet,
        ResultStatus, SheetId, SubcolumnMode, TableArchetype, XyTable,
    };

    let mut doc = ProjectDocument::new("Semantic SVG XY").expect("doc");
    let mut xy = XyTable::new(SubcolumnMode::RawReplicates(2), 1, 4).expect("xy");
    xy.data_sets[0].title = String::from("Treated");
    let rows: [(f64, [f64; 2]); 4] = [(0.0, [1.0, 1.4]), (2.0, [2.8, 3.4]), (5.0, [5.1, 5.9]), (10.0, [8.6, 9.4])];
    for (r, (x, ys)) in rows.iter().enumerate() {
        xy.set_x_cell(r, Cell::number(*x)).expect("set x");
        xy.data_sets[0].cells[r][0] = Cell::number(ys[0]);
        xy.data_sets[0].cells[r][1] = Cell::number(ys[1]);
    }
    let ds = DataSheet::new("xy-1", "Dose Response", TableArchetype::Xy(xy)).expect("ds");
    let data_id = ds.id.clone();
    doc.add_data_sheet(ds).expect("add xy");

    let analysis_spec = AnalysisSpec::new("fit-1", data_id.as_str(), AnalysisKind::LinearRegression(LinearRegressionSpec::default())).expect("spec");
    let mut res = ResultSheet::new(analysis_spec).expect("res");
    res.fitted_curves = vec![FittedCurveOverlay {
        data_set_index: 0,
        equation_id: String::from("linear"),
        converged: true,
        ambiguous: false,
        points: vec![
            CurveSamplePoint { x: 0.0, y: 1.2, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None },
            CurveSamplePoint { x: 5.0, y: 5.4, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None },
            CurveSamplePoint { x: 10.0, y: 9.0, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None },
        ],
    }]
    .into();
    res.status = ResultStatus::UpToDate;
    let res_id = res.id.clone();
    doc.add_result_sheet(res).expect("add result");

    let mut graph = GraphSheet::new_uninitialized_for_data("g-xy", &doc.data_sheets[0]).expect("graph");
    graph.initialized = true;
    graph.spec.title = String::from("Dose Response");
    graph.spec.legend.visible = true;
    graph.spec.series[0].y_error_bars = Some(ErrorBarSpec { metric: ErrorBarMetric::Sd, ..ErrorBarSpec::default() });
    graph.spec.series[0].regression_overlay = Some(RegressionOverlaySpec {
        result_sheet_id: res_id,
        sample_segments: 64,
        show_confidence_band: false,
        show_prediction_band: false,
        shaded_ribbon: false,
    });
    let graph_id = graph.id.clone();
    doc.add_graph_sheet(graph).expect("add graph");

    let scene = compile_graph(&doc.graph_sheets[0], &doc).expect("compile xy graph");
    let svg = render_svg(&scene, &SvgExportOptions::default()).expect("render xy svg");
    validate_svg_structure(&svg).expect("valid xy svg");

    // Verify all `id="..."` attributes in the SVG are strictly unique.
    let mut seen_ids = HashSet::new();
    for chunk in svg.split(" id=\"").skip(1) {
        let id = chunk.split('"').next().expect("closing quote");
        assert!(seen_ids.insert(id.to_owned()), "duplicate SVG id `{id}` in:\n{svg}");
    }
    assert!(has_scoped_group(&svg, "background"), "missing background group:\n{svg}");
    assert!(has_scoped_group(&svg, "axes"), "missing axes group:\n{svg}");
    assert!(has_scoped_group(&svg, "ticks"), "missing ticks group:\n{svg}");
    assert!(has_scoped_group(&svg, "titles"), "missing titles group:\n{svg}");
    assert!(group_ids(&svg).iter().any(|id| id.contains("-series-1")), "missing series group:\n{svg}");
    assert!(has_scoped_group(&svg, "error-bars"), "missing error-bars group:\n{svg}");
    assert!(has_scoped_group(&svg, "legend"), "missing legend group:\n{svg}");

    // Multi-panel layout must emit panel-1 / panel-2 groups and deduplicate repeated inner IDs.
    let mut layout_spec = LayoutSpec::from_preset(JournalWidthPreset::DoubleColumn174Mm);
    layout_spec.items = vec![
        LayoutItem::LiveGraph {
            id: String::from("p1"),
            graph_sheet_id: SheetId::new(graph_id.as_str()),
            bounds_pt: curvebook_doc::RectPt::new(10.0, 10.0, 220.0, 160.0),
            scale_percent: 100.0,
            badge_override: None,
        },
        LayoutItem::LiveGraph {
            id: String::from("p2"),
            graph_sheet_id: SheetId::new(graph_id.as_str()),
            bounds_pt: curvebook_doc::RectPt::new(240.0, 10.0, 220.0, 160.0),
            scale_percent: 100.0,
            badge_override: None,
        },
    ];
    let layout = LayoutSheet::new(SheetId::new("lay-1"), "Two Panels", layout_spec).expect("layout");
    let layout_scene = compile_layout(&layout, &doc).expect("compile layout");
    let layout_svg = render_svg(&layout_scene, &SvgExportOptions::default()).expect("render layout svg");
    validate_svg_structure(&layout_svg).expect("valid layout svg");

    let mut layout_ids = HashSet::new();
    for chunk in layout_svg.split(" id=\"").skip(1) {
        let id = chunk.split('"').next().expect("closing quote");
        assert!(layout_ids.insert(id.to_owned()), "duplicate layout SVG id `{id}`");
    }
    assert!(has_scoped_group(&layout_svg, "panel-1"), "missing panel-1 group");
    assert!(has_scoped_group(&layout_svg, "panel-2"), "missing panel-2 group");
    assert!(has_scoped_group(&layout_svg, "axes") && has_scoped_group(&layout_svg, "axes-2"), "expected deduplicated axes IDs across panels");
}

#[test]
fn selective_raster_layer_embeds_png_image_while_keeping_axes_text_and_curves_vector() {
    use curvebook_chart::{ChartScene, RasterLayer};
    use curvebook_doc::CurveSamplePoint;

    let mut scene = ChartScene::new("svg-sel", "Selective SVG", 252.0, 180.0, Some(Rgba8::WHITE));
    // Vector axis & fitted curve outside the raster layer.
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::line(PointPt::new(36.0, 148.0), PointPt::new(236.0, 148.0)),
        fill: None,
        stroke: Some(StrokePaint::solid(Rgba8::BLACK, 1.0)),
        clip: None,
    });
    let curve_pts: Vec<PointPt> = (0..10).map(|i| PointPt::new(40.0 + (i as f64) * 20.0, 140.0 - (i as f64) * 10.0)).collect();
    let mut curve_cmds = vec![curvebook_chart::PathCmd::MoveTo(curve_pts[0])];
    for &p in &curve_pts[1..] {
        curve_cmds.push(curvebook_chart::PathCmd::LineTo(p));
    }
    let _ = CurveSamplePoint { x: 0.0, y: 0.0, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None };
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D { commands: curve_cmds },
        fill: None,
        stroke: Some(StrokePaint::solid(Rgba8::rgb(0, 114, 178), 1.5)),
        clip: Some(RectPt::new(36.0, 20.0, 200.0, 128.0)),
    });
    // Dense scatter markers marked as a RasterLayer.
    let layer_start = scene.primitives.len();
    for i in 0..80_usize {
        let x = 42.0 + ((i % 20) as f64) * 9.0;
        let y = 30.0 + ((i / 20) as f64) * 25.0;
        scene.primitives.push(ScenePrimitive::Path {
            path: Path2D::rect(RectPt::new(x - 1.5, y - 1.5, 3.0, 3.0)),
            fill: Some(FillPaint::solid(Rgba8::rgb(213, 94, 0))),
            stroke: None,
            clip: Some(RectPt::new(36.0, 20.0, 200.0, 128.0)),
        });
    }
    let layer_end = scene.primitives.len();
    scene.raster_layers.push(RasterLayer::new(
        "xy-scatter-0",
        layer_start,
        layer_end,
        RectPt::new(36.0, 20.0, 200.0, 128.0),
        Some(RectPt::new(36.0, 20.0, 200.0, 128.0)),
        300,
    ));
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: RichText::plain("Concentration (uM)"),
        anchor_pt: PointPt::new(136.0, 170.0),
        anchor: TextAnchor::Middle,
        font_size_pt: 10.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));

    let svg_raster = render_svg(&scene, &SvgExportOptions::default()).expect("selective raster SVG");
    validate_svg_structure(&svg_raster).expect("valid selective raster SVG");
    assert!(svg_raster.contains("<image "), "expected embedded <image> PNG in SVG");
    assert!(svg_raster.contains("data:image/png;base64,"), "expected base64 PNG data URI");
    assert!(svg_raster.contains("<use "), "expected <use> referencing raster layer");
    assert!(svg_raster.contains("Concentration (uM)"), "expected vector axis label text");
    // Background + axis + fitted curve = 3 <path> elements (80 markers collapsed into 1 PNG image).
    assert_eq!(svg_raster.matches("<path ").count(), 3, "only bg, axis, and fitted curve should be vector <path>:\n{svg_raster}");

    // Disabling rasterize_layers emits pure vector paths and zero <image> elements.
    let svg_vec = render_svg(&scene, &SvgExportOptions { rasterize_layers: false, ..SvgExportOptions::default() }).expect("pure vector SVG");
    validate_svg_structure(&svg_vec).expect("valid pure vector SVG");
    assert!(!svg_vec.contains("<image "), "rasterize_layers=false must not emit <image>");
    assert_eq!(svg_vec.matches("<path ").count(), 83);

    // Higher DPI produces a larger embedded PNG payload than lower DPI.
    let svg_150 = render_svg(&scene, &SvgExportOptions { raster_layer_dpi: Some(150), ..SvgExportOptions::default() }).expect("150 dpi SVG");
    let svg_300 = render_svg(&scene, &SvgExportOptions { raster_layer_dpi: Some(300), ..SvgExportOptions::default() }).expect("300 dpi SVG");
    assert!(svg_300.len() > svg_150.len(), "300 DPI PNG layer should be larger than 150 DPI");

    let err = render_svg(&scene, &SvgExportOptions { raster_layer_dpi: Some(0), ..SvgExportOptions::default() }).expect_err("zero DPI must error");
    assert!(matches!(err, SvgError::InvalidScene { .. }));
}

#[test]
fn svg_transparent_bg_does_not_stall_layer_cursor_when_layer_starts_before_start_idx() {
    use curvebook_chart::RasterLayer;

    let mut scene = ChartScene::new("cb1262", "TransparentBgLayer", 120.0, 100.0, Some(Rgba8::WHITE));
    // Layer 0 covers only the background rect (0..1), which `transparent_bg` skips (`start_idx = 1`).
    scene.raster_layers.push(RasterLayer::new("bg-layer", 0, 1, RectPt::new(0.0, 0.0, 120.0, 100.0), None, 72));
    // Layer 1 covers 3 scatter markers (1..4).
    let s1 = scene.primitives.len();
    for x in [20.0, 40.0, 60.0] {
        scene.primitives.push(ScenePrimitive::Path {
            path: Path2D::rect(RectPt::new(x, 40.0, 4.0, 4.0)),
            fill: Some(FillPaint::solid(Rgba8::rgb(200, 30, 30))),
            stroke: None,
            clip: None,
        });
    }
    let e1 = scene.primitives.len();
    scene.raster_layers.push(RasterLayer::new("scatter-layer", s1, e1, RectPt::new(10.0, 10.0, 100.0, 80.0), None, 144));

    let svg = render_svg(&scene, &SvgExportOptions { transparent_bg: true, ..SvgExportOptions::default() }).expect("transparent_bg SVG");
    validate_svg_structure(&svg).expect("valid SVG");
    assert!(svg.contains("<image "), "subsequent raster layer must still be rasterized: {svg}");
    assert_eq!(svg.matches("<path ").count(), 0, "skipped bg + rasterized markers must emit 0 vector <path>s: {svg}");
}

#[test]
fn svg_ten_thousand_point_scatter_achieves_large_size_reduction_and_valid_refs() {
    use std::collections::HashSet;

    use curvebook_chart::emit_marker;
    use curvebook_palette::{MarkerFillMode, MarkerShape, MarkerStyle};

    let plot_clip = RectPt::new(40.0, 20.0, 420.0, 280.0);
    let mut scene = ChartScene::new("r42-4-10k-scatter", "10k Scatter", 500.0, 340.0, Some(Rgba8::WHITE));
    let marker = MarkerStyle {
        shape: MarkerShape::Circle,
        fill_mode: MarkerFillMode::Filled,
        size_pt: 5.0,
        fill_color: OKABE_ITO_BLUE,
        stroke_color: Rgba8::BLACK,
        stroke_width_pt: 0.75,
    };
    let n = 10_000_usize;
    for i in 0..n {
        let t = (i as f64) / (n as f64);
        let x = 45.0 + ((i * 73) % 410) as f64 + t * 0.9;
        let y = 25.0 + ((i * 137) % 270) as f64 + (t * 17.0).sin() * 0.4;
        emit_marker(&mut scene.primitives, PointPt::new(x, y), &marker, Some(plot_clip));
    }

    let opts = SvgExportOptions { rasterize_layers: false, ..SvgExportOptions::default() };
    let grouped_svg = render_svg(&scene, &opts).expect("render 10k grouped svg");
    validate_svg_structure(&grouped_svg).expect("valid 10k grouped svg");
    assert!(grouped_svg.contains("xmlns:xlink=\"http://www.w3.org/1999/xlink\""));
    assert!(!grouped_svg.contains("<symbol"), "marker defs must use <path>, not <symbol>");

    // Verify every id="..." is strictly unique and every #href / url(#...) resolves to a defined ID.
    let mut ids = HashSet::new();
    for chunk in grouped_svg.split(" id=\"").skip(1) {
        let id = chunk.split('"').next().expect("closing quote");
        assert!(ids.insert(id.to_owned()), "duplicate SVG id `{id}`");
    }
    for chunk in grouped_svg.split("href=\"#").skip(1) {
        let target = chunk.split('"').next().expect("closing quote");
        assert!(ids.contains(target), "dangling href #{target}");
    }
    for chunk in grouped_svg.split("url(#").skip(1) {
        let target = chunk.split(')').next().expect("closing paren");
        assert!(ids.contains(target), "dangling clip-path url(#{target})");
    }

    // Measure ungrouped equivalent by rendering one isolated marker path.
    let mut single_scene = ChartScene::new("r42-4-10k-single", "10k Single", 500.0, 340.0, Some(Rgba8::WHITE));
    emit_marker(&mut single_scene.primitives, PointPt::new(123.456, 178.901), &marker, Some(plot_clip));
    let single_svg = render_svg(&single_scene, &opts).expect("render single marker svg");
    let single_path_line_len = single_svg.lines().find(|l| l.contains("fill=\"#0072B2\"")).expect("marker path line").len() + 1;
    let est_ungrouped_bytes = single_path_line_len * n;

    let use_count = grouped_svg.matches("<use ").count();
    let def_count = grouped_svg.matches("<path id=\"").count();
    assert_eq!(use_count, n, "all 10,000 identical circles should reuse <defs> (got {use_count})");
    assert_eq!(def_count, 1, "10,000 identical circles should collapse into exactly 1 <defs> path (got {def_count})");

    let ratio = (est_ungrouped_bytes as f64) / (grouped_svg.len() as f64);
    assert!(
        ratio >= 3.5,
        "expected >= 3.5x SVG byte reduction on 10,000-point scatter (est ungrouped={est_ungrouped_bytes} B, grouped={} B, ratio={ratio:.2}x)",
        grouped_svg.len()
    );

    let compact_opts = SvgExportOptions { pretty: false, rasterize_layers: false, ..SvgExportOptions::default() };
    let compact_svg = render_svg(&scene, &compact_opts).expect("render 10k compact svg");
    validate_svg_structure(&compact_svg).expect("valid 10k compact svg");
    assert!(compact_svg.len() < grouped_svg.len(), "pretty=false must be even smaller than pretty=true");
}
