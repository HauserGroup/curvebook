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
    assert!(svg.contains("width=\"200.00pt\" height=\"150.00pt\" viewBox=\"0 0 200.00 150.00\""));
    assert!(svg.contains("<title>Cubic &amp; Quad Curves</title>"));
    assert!(svg.contains("d=\"M10.00 20.00 C40.00 10.00 80.00 90.00 120.00 50.00 Q150.00 20.00 180.00 80.00 Z\""));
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
    assert!(svg.contains("transform=\"rotate(45.000, 150.000, 100.000)\""));
    assert!(svg.contains("font-weight=\"bold\""));
    assert!(svg.contains("font-style=\"italic\""));
    assert!(svg.contains("fill=\"#0072B2\""));
    assert!(svg.contains("µM α/β/γ/Δ/χ"));
    assert!(svg.contains("font-size=\"8.400\""), "sub/sup scale 0.7 * 12 = 8.400");
    assert!(svg.contains("dy=\"2.400\""), "subscript shifts down by 0.20 * 12 = 2.400");
    assert!(svg.contains("dy=\"-2.400\""), "baseline span after subscript restores baseline with dy=-2.400");
    assert!(svg.contains("dy=\"-4.200\""), "superscript shifts up by -0.35 * 12 = -4.200");
    assert!(svg.contains("dy=\"4.200\""), "baseline span after superscript restores baseline with dy=+4.200");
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
        assert!(svg.contains("<path d=\""), "outlined mode must emit <path> glyph outlines");
        assert!(svg.contains("fill=\"#0A141E\" fill-opacity=\"0.784\" fill-rule=\"nonzero\" stroke=\"none\""));
    }
    assert_ne!(svg_start, svg_end, "TextAnchor::End must shift glyph positions relative to Start");
    assert_ne!(svg_start, svg_rot, "90 deg rotation must transform glyph path coordinates");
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
        bracket_step_pt: 14.0,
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
        rgba: vec![255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 0, 255],
        bounds_pt: RectPt::new(20.0, 30.0, 60.0, 60.0),
        crop: CropInsetsPt::default(),
        rotation_deg: 0.0,
        clip: None,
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
        svg.contains("fill=\"#FF0000\" fill-opacity=\"1.000\">VisibleSpan</tspan>"),
        "opaque tspan inside 0-alpha text must reset fill-opacity:\n{svg}"
    );
    assert!(!svg.contains("<clipPath"), "skipped invisible path must not leave an orphan <clipPath>:\n{svg}");
}

fn raster_prim(asset_id: &str, pixel_size: (u32, u32), rgba: Vec<u8>, bounds_pt: RectPt) -> ScenePrimitive {
    ScenePrimitive::RasterImage(SceneRasterImage {
        asset_id: String::from(asset_id),
        media_type: ImageMimeKind::Png,
        pixel_size,
        rgba,
        bounds_pt,
        crop: CropInsetsPt::default(),
        rotation_deg: 0.0,
        clip: None,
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
    assert!(ids1.len() >= 3 && ids2.len() >= 3, "expected clip + image IDs in both documents");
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
    assert_eq!(dedup_svg.matches("clip-path=\"url(#").count(), 4);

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
