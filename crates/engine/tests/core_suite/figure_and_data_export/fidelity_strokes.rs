//! Stroke features that raster and vector exporters must preserve or disclose.

use crate::prelude::*;
use curvebook_chart::{ChartScene, LineJoin, Path2D, PathCmd, PointPt, ScenePrimitive, StrokePaint};
use curvebook_palette::{LineDashStyle, Rgba8};
use curvebook_pdf::{PdfExportOptions, render_pdf};
use curvebook_render::{RenderOptions, RenderTargetSpec, render_scene_with_options};

fn stroke_scene(start: PointPt, end: PointPt, width_pt: f64) -> ChartScene {
    let mut scene = ChartScene::new("stroke", "Stroke", 60.0, 60.0, Some(Rgba8::WHITE));
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::line(start, end),
        fill: None,
        stroke: Some(StrokePaint::solid(Rgba8::BLACK, width_pt)),
        clip: None,
    });
    scene
}

fn render_stroke(scene: &ChartScene) -> Vec<u8> {
    let target = RenderTargetSpec { width_px: 60, height_px: 60, dpi: 72 };
    render_scene_with_options(scene, target, RenderOptions { precise: true, supersample: true, ..RenderOptions::default() })
        .expect("render stroke")
        .rgba
}

#[test]
fn export_fidelity_axis_strokes_use_whole_final_pixels() {
    for center in [12.0, 12.25, 12.5, 12.75, 23.1] {
        for vertical in [false, true] {
            let (start, end) = if vertical {
                (PointPt::new(center, 0.0), PointPt::new(center, 60.0))
            } else {
                (PointPt::new(0.0, center), PointPt::new(60.0, center))
            };
            let rgba = render_stroke(&stroke_scene(start, end, 1.0));
            let ink: Vec<_> = (0..60).map(|p| rgba[4 * if vertical { 30 * 60 + p } else { p * 60 + 30 }]).filter(|&v| v < 253).collect();
            assert_eq!(ink.len(), 1, "one-point stroke split across pixels at {center} pt, vertical={vertical}: {ink:?}");
            assert!(ink[0] <= 2, "one-point stroke faded at {center} pt, vertical={vertical}: {ink:?}");
        }
    }
}

#[test]
fn export_fidelity_low_resolution_hairlines_remain_connected() {
    for (a, b) in [(5.3, 48.9), (50.0, 6.7), (21.5, 37.9)] {
        let rgba = render_stroke(&stroke_scene(PointPt::new(0.0, a), PointPt::new(60.0, b), 0.2));
        for x in 1..59 {
            let ink = (0..60).map(|y| 255_u32 - u32::from(rgba[(y * 60 + x) * 4])).sum::<u32>();
            assert!(ink >= 30, "hairline at 72 DPI lost ink in column {x} of {a}–{b} pt: {ink}/255");
        }
    }
}

#[test]
fn export_fidelity_pdf_sets_the_miter_limit_at_acute_joins() {
    for inset in [1.0, 2.0, 4.0] {
        let mut scene = ChartScene::new("join", "Join", 60.0, 60.0, None);
        let mut path = Path2D::line(PointPt::new(30.0 - inset, 50.0), PointPt::new(30.0, 10.0));
        path.commands.push(PathCmd::LineTo(PointPt::new(30.0 + inset, 50.0)));
        scene.primitives.push(ScenePrimitive::Path {
            path,
            fill: None,
            stroke: Some(StrokePaint { join: LineJoin::Miter, ..StrokePaint::solid(Rgba8::BLACK, 3.0) }),
            clip: None,
        });
        let bytes = render_pdf(&scene, &PdfExportOptions { compress_streams: false, ..PdfExportOptions::default() }).expect("render PDF");
        let text = String::from_utf8_lossy(&bytes);
        let limit = text.split_whitespace().collect::<Vec<_>>().windows(2).find(|pair| pair[1] == "M").and_then(|pair| pair[0].parse::<f64>().ok());
        assert_eq!(limit, Some(4.0), "PDF acute join at 2 × {inset} pt has incorrect miter limit");
    }
}

#[test]
fn export_fidelity_emf_discloses_stroke_transparency_loss() {
    for alpha in [64, 128, 192, 255] {
        let source = col_sheet("source", "Samples", &[("A", &[1.0, 2.0, 3.0])]);
        let mut graph = GraphSheet::new_uninitialized_for_data(SheetId::new("figure"), &source).expect("figure");
        graph.initialized = true;
        graph.spec.annotations.push(GraphAnnotation::LineOrArrow {
            start_pt: (25.0, 25.0),
            end_pt: (80.0, 25.0),
            arrowhead: false,
            dash: LineDashStyle::Solid,
            color: Rgba8::rgba(225, 0, 80, alpha),
            width_pt: Some(2.0),
        });
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(source).expect("add data");
        doc.add_graph_sheet(graph).expect("add figure");
        let mut session = Session::from_document(doc);
        for (command, params) in [
            ("graph.exportEmf", json!({ "sheet_id": "figure" })),
            ("export.docx", json!({ "figure_sheet_ids": ["figure"], "vector_format": "emf" })),
            ("export.pptx", json!({ "sheet_ids": ["figure"], "vector_format": "emf" })),
        ] {
            let out = ok_cmd(&mut session, command, params);
            let warned = out.warnings.iter().any(|w| w.contains("emf_translucent_fill_flattened"));
            assert_eq!(warned, alpha != 255, "{command} stroke alpha {alpha}: {:?}", out.warnings);
        }
    }
}
