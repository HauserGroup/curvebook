#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Figure (PNG/SVG/PDF/TIFF/EMF) and tabular data export interoperability, bounds, and pending-fit warning tests.

mod export_interop_suite {
    use crate::common::{TempDir, col_sheet, ok_cmd};
    use curvebook_chart::{
        ChartScene, FillPaint, LineCap, LineJoin, Path2D, PathCmd, PointPt, PositionedText, RectPt, ScenePrimitive, SceneRasterImage, StrokePaint,
        TextAnchor, compile_graph, compile_layout,
    };
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, AxisScale, AxisSegment, AxisThreshold, BracketLabelMode, BracketStyle, BreakOrnament, Cell, ConfidenceLevel,
        ConnectingLineStyle, CropInsetsPt, CurveSamplePoint, DataSheet, DiagnosticPlotKind, EquationDisplayMode, FittedCurveOverlay, FramePreset,
        GraphAnnotation, GraphKind, GraphSheet, GraphicalDataObject, ImageBorderSpec, ImageMimeKind, JournalWidthPreset, LayoutItem, LayoutSheet,
        LayoutSpec, LineConnectionKind, MultipleVariablesTable, MultiplicityMethod, MultiplicitySpec, NonlinearFitSpec, OneWayAnovaSpec,
        OneWayMethod, PValueFormat, PairwiseBracketSpec, ProjectDocument, ProjectImageAsset, RectPt as DocRectPt, RegressionOverlaySpec, ResultSheet,
        SheetId, SubcolumnMode, TableArchetype, XyTable, content_addressed_asset_id,
    };
    use curvebook_engine::Session;
    use curvebook_palette::{LineDashStyle, MarkerStyle, OKABE_ITO_BLUE, OKABE_ITO_VERMILION, Rgba8};
    use curvebook_pdf::{PdfColorSpace, PdfExportOptions, PdfVersion, render_pdf, render_pdf_pages};
    use curvebook_render::{RenderTargetSpec, TiffCompression, encode_emf, encode_png, encode_raster_emf, encode_tiff, render_scene};
    use curvebook_svg::{SvgExportOptions, render_svg, validate_svg_structure};
    use curvebook_text::parse_markup;
    use image::{DynamicImage, ImageFormat, Rgb, RgbImage, Rgba, RgbaImage};
    use serde_json::json;
    use std::path::{Path, PathBuf};
    use std::{error::Error, fs, io::Cursor};

    type TestResult = Result<(), Box<dyn Error>>;

    fn encode_alpha_quadrant_png(w: u32, h: u32) -> Result<Vec<u8>, Box<dyn Error>> {
        let img = RgbaImage::from_fn(w, h, |x, y| match (x >= w / 2, y >= h / 2) {
            (false, false) => Rgba([220, 40, 40, 140]),
            (true, false) => Rgba([25, 160, 70, 255]),
            (false, true) => Rgba([30, 80, 220, 255]),
            (true, true) => Rgba([235, 185, 25, 180]),
        });
        let mut out = Vec::new();
        DynamicImage::ImageRgba8(img).write_to(&mut Cursor::new(&mut out), ImageFormat::Png)?;
        Ok(out)
    }

    fn encode_rgb_jpeg(w: u32, h: u32) -> Result<Vec<u8>, Box<dyn Error>> {
        #[allow(clippy::cast_possible_truncation)]
        let img = RgbImage::from_fn(w, h, |x, y| Rgb([((x * 255) / w.max(1)) as u8, 128, ((y * 255) / h.max(1)) as u8]));
        let mut out = Vec::new();
        DynamicImage::ImageRgb8(img).write_to(&mut Cursor::new(&mut out), ImageFormat::Jpeg)?;
        Ok(out)
    }

    struct InteropFixtures {
        doc: ProjectDocument,
        xy_broken_scene: ChartScene,
        brackets_scene: ChartScene,
        heatmap_scene: ChartScene,
        layout_scene: ChartScene,
        stress_scene: ChartScene,
    }

    fn build_stress_scene(png_bytes: &[u8]) -> Result<ChartScene, Box<dyn Error>> {
        let mut stress = ChartScene::new("scene-stress", "Vector & Typography Stress <Probe>", 420.0, 300.0, Some(Rgba8::WHITE));
        stress.primitives.push(ScenePrimitive::PushClip { rect: RectPt::new(16.0, 16.0, 180.0, 120.0) });
        stress.primitives.push(ScenePrimitive::PushClip { rect: RectPt::new(36.0, 30.0, 140.0, 90.0) });
        stress.primitives.push(ScenePrimitive::Path {
            path: Path2D::rect(RectPt::new(10.0, 10.0, 200.0, 130.0)),
            fill: Some(FillPaint::solid(OKABE_ITO_BLUE.with_alpha(95))),
            stroke: Some(StrokePaint {
                color: OKABE_ITO_VERMILION.with_alpha(190),
                width_pt: 2.0,
                dash: LineDashStyle::Dashed,
                cap: LineCap::Round,
                join: LineJoin::Bevel,
            }),
            clip: None,
        });
        stress.primitives.push(ScenePrimitive::Path {
            path: Path2D {
                commands: vec![
                    PathCmd::MoveTo(PointPt::new(20.0, 120.0)),
                    PathCmd::CubicTo { c1: PointPt::new(70.0, 10.0), c2: PointPt::new(130.0, 140.0), to: PointPt::new(190.0, 40.0) },
                ],
            },
            fill: None,
            stroke: Some(StrokePaint {
                color: Rgba8::rgba(20, 20, 20, 220),
                width_pt: 2.5,
                dash: LineDashStyle::Solid,
                cap: LineCap::Square,
                join: LineJoin::Round,
            }),
            clip: None,
        });
        stress.primitives.push(ScenePrimitive::PopClip);
        stress.primitives.push(ScenePrimitive::PopClip);

        let dashes = [
            LineDashStyle::Solid,
            LineDashStyle::Dashed,
            LineDashStyle::Dotted,
            LineDashStyle::DashDot,
            LineDashStyle::DashDotDot,
            LineDashStyle::LongDash,
        ];
        for (idx, dash) in dashes.into_iter().enumerate() {
            let y = 152.0 + (idx as f64) * 14.0;
            for (x0, x1, color, width_pt) in
                [(16.0, 196.0, Rgba8::rgba(25, 95, 165, 220), 1.6), (206.0, 260.0, Rgba8::rgba(190, 50, 25, 220), if idx == 5 { 0.0 } else { 0.25 })]
            {
                stress.primitives.push(ScenePrimitive::Path {
                    path: Path2D::line(PointPt::new(x0, y), PointPt::new(x1, y)),
                    fill: None,
                    stroke: Some(StrokePaint { color, width_pt, dash, cap: LineCap::Butt, join: LineJoin::Miter }),
                    clip: None,
                });
            }
        }

        let rgba_img = image::load_from_memory(png_bytes)?.to_rgba8();
        let (rw, rh) = rgba_img.dimensions();
        stress.primitives.push(ScenePrimitive::RasterImage(SceneRasterImage {
            asset_id: String::from("stress-png-rot"),
            media_type: ImageMimeKind::Png,
            pixel_size: (rw, rh),
            rgba: curvebook_doc::SharedVec::from_vec(rgba_img.into_raw()),
            bounds_pt: RectPt::new(280.0, 24.0, 96.0, 72.0),
            crop: CropInsetsPt { left_pt: 8.0, right_pt: 6.0, top_pt: 5.0, bottom_pt: 5.0 },
            rotation_deg: 22.5,
            clip: Some(RectPt::new(270.0, 14.0, 120.0, 100.0)),
            content_hash: Default::default(),
        }));
        stress.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: parse_markup(
                "<b>K<sub>m</sub></b> = 10<sup>-3</sup> µM · αβγΔσχΩ · ±≤≥∞×÷°Å\nLine 2: <i>e\u{0301}</i> &amp; <i>x\u{0302}</i> < \"1\"",
            ),
            anchor_pt: PointPt::new(210.0, 260.0),
            anchor: TextAnchor::Middle,
            font_size_pt: 10.0,
            rotation_deg: 0.0,
            color: Rgba8::rgba(20, 20, 20, 230),
        }));
        stress.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: parse_markup("Rotated 30°: μ<sub>eff</sub>"),
            anchor_pt: PointPt::new(330.0, 180.0),
            anchor: TextAnchor::End,
            font_size_pt: 9.5,
            rotation_deg: -30.0,
            color: OKABE_ITO_VERMILION,
        }));
        Ok(stress)
    }

    fn build_interop_fixtures() -> Result<InteropFixtures, Box<dyn Error>> {
        let mut doc = ProjectDocument::new("R17_2_ExportInterop")?;

        // 1. XY Broken Axis + Semi-Transparent Band + Rich Typography + Dash Thresholds + 2D Equation
        let mut xy = XyTable::new(SubcolumnMode::RawReplicates(2), 1, 8)?;
        for (r, (x, y)) in
            [(1.0, 12.0), (3.0, 22.0), (6.0, 48.0), (9.0, 74.0), (110.0, 88.0), (140.0, 93.0), (170.0, 96.0), (195.0, 98.0)].into_iter().enumerate()
        {
            xy.set_x_cell(r, Cell::number(x))?;
            xy.data_sets[0].cells[r][0] = Cell::number(y - 3.5);
            xy.data_sets[0].cells[r][1] = Cell::number(y + 3.5);
        }
        doc.add_data_sheet(DataSheet::new("d-xy", "Dose Kinetics", TableArchetype::Xy(xy))?)?;

        let fit_spec = AnalysisSpec::new("fit-xy", "d-xy", AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("michaelis_menten"))))?;
        let mut fit_res = ResultSheet::new(fit_spec)?;
        let curve_pts = (1..=200)
            .map(|i| {
                let x = f64::from(i);
                let y = 100.0 * x / (18.0 + x);
                CurveSamplePoint {
                    x,
                    y,
                    ci_lower: Some((y - 6.0).max(0.0)),
                    ci_upper: Some((y + 6.0).min(108.0)),
                    pred_lower: None,
                    pred_upper: None,
                }
            })
            .collect();
        fit_res.fitted_curves.push(FittedCurveOverlay {
            data_set_index: 0,
            equation_id: String::from("michaelis_menten"),
            converged: true,
            ambiguous: false,
            points: curve_pts,
        });
        doc.add_result_sheet(fit_res)?;

        let mut g_xy = GraphSheet::new_uninitialized_for_data("g-xy-broken", doc.data_sheet(&SheetId::new("d-xy")).ok_or("missing d-xy")?)?;
        g_xy.spec.title = String::from("<b>IC<sub>50</sub></b> = 10<sup>-6</sup> µM (α, β, ΔG, χ², ±0.05, °C, Å)");
        g_xy.spec.x_axis.title = String::from("[Agonist] (10<sup>-6</sup> M)");
        g_xy.spec.y_axis.title = String::from("<i>Response</i><sub>norm</sub> (%)");
        g_xy.spec.x_axis.break_ornament = BreakOrnament::DoubleSlash;
        g_xy.spec.x_axis.gap_width_pt = 12.0;
        let seg = |min, max, major_tick_interval| AxisSegment {
            min: Some(min),
            max: Some(max),
            scale: AxisScale::Linear,
            length_share: 0.5,
            major_tick_interval: Some(major_tick_interval),
            minor_ticks_per_interval: 0,
            ..AxisSegment::default()
        };
        g_xy.spec.x_axis.segments = vec![seg(0.0, 10.0, 5.0), seg(100.0, 200.0, 50.0)];
        g_xy.spec.y_axis.thresholds = vec![
            AxisThreshold {
                value: 50.0,
                shade_to: None,
                color: OKABE_ITO_VERMILION.with_alpha(200),
                dash_style: LineDashStyle::DashDot,
                stroke_width_pt: 1.0,
                label: Some(String::from("EC<sub>50</sub>")),
            },
            AxisThreshold {
                value: 85.0,
                shade_to: None,
                color: OKABE_ITO_BLUE.with_alpha(170),
                dash_style: LineDashStyle::Dotted,
                stroke_width_pt: 1.0,
                label: None,
            },
        ];
        g_xy.spec.series[0].gdo = GraphicalDataObject::ScatterAndLine {
            marker: Some(MarkerStyle::default()),
            line: Some(ConnectingLineStyle {
                kind: LineConnectionKind::PointToPoint,
                dash_style: LineDashStyle::Solid,
                stroke_width_pt: 1.2,
                color: OKABE_ITO_BLUE,
            }),
            area_fill: None,
            replicate_lines: curvebook_doc::ReplicateLineMode::default(),
        };
        g_xy.spec.series[0].regression_overlay = Some(RegressionOverlaySpec {
            result_sheet_id: SheetId::new("fit-xy"),
            sample_segments: 240,
            show_confidence_band: true,
            show_prediction_band: false,
            shaded_ribbon: true,
        });
        g_xy.spec.annotations.push(GraphAnnotation::TextBox {
            bounds_pt: DocRectPt::new(200.0, 145.0, 140.0, 32.0),
            markdown: String::from("<b>Fit:</b> Δ<i>G</i><sup>‡</sup> = −12.4 kJ·mol<sup>−1</sup>\np ≤ 0.001 (n = 8)"),
            bordered: true,
        });
        g_xy.spec.annotations.push(GraphAnnotation::ModelEquation {
            result_sheet_id: SheetId::new("fit-xy"),
            data_set_index: 0,
            mode: EquationDisplayMode::Symbolic,
            bounds_pt: DocRectPt::new(190.0, 96.0, 150.0, 38.0),
            font_size_pt: 9.0,
            bordered: true,
        });
        doc.add_graph_sheet(g_xy.clone())?;

        // 2. Column + Pairwise Significance Brackets
        let col_ds = col_sheet(
            "d-col",
            "Treatment Arms",
            &[
                ("Arm α1", &[10.0, 11.0, 10.5, 9.8, 10.2]),
                ("Arm α2", &[10.4, 10.9, 10.3, 10.1, 10.6]),
                ("Arm α3", &[18.2, 19.4, 17.9, 18.7, 19.0]),
                ("Arm α4", &[27.2, 28.6, 26.9, 28.0, 28.2]),
            ],
        );
        doc.add_data_sheet(col_ds.clone())?;

        let mut anova_spec = AnalysisSpec::new(
            "res-anova",
            "d-col",
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::OrdinaryAnova,
                compute_effect_sizes: true,
                multiplicity: MultiplicitySpec {
                    method: MultiplicityMethod::TukeyHsd,
                    threshold: 0.05,
                    report_confidence_intervals: true,
                    control_column: None,
                    selected_pairs: None,
                },
                ..OneWayAnovaSpec::default()
            }),
        )?;
        anova_spec.p_value_format = PValueFormat::Apa;
        anova_spec.confidence_level = ConfidenceLevel::DEFAULT_95;
        doc.add_result_sheet(curvebook_stats::run_analysis(&col_ds, &anova_spec)?)?;

        let mut g_col = GraphSheet::new_uninitialized_for_data("g-col-brackets", &col_ds)?;
        g_col.spec.title = String::from("Tukey HSD (p ≤ 0.001, μg/mL)");
        g_col.spec.frame_preset = FramePreset::OpenL;
        let bracket = |group_a, group_b, style, label_mode, hide_if_non_significant, stroke_width_pt| PairwiseBracketSpec {
            result_sheet_id: SheetId::new("res-anova"),
            group_a,
            group_b,
            style,
            label_mode,
            hide_if_non_significant,
            stroke_width_pt,
            font_size_pt: 8.5,
            bracket_step_pt: 14.0,
        };
        g_col.spec.comparisons = vec![
            bracket(0, 2, BracketStyle::Square, BracketLabelMode::NumericPOrQ, true, 1.0),
            bracket(2, 3, BracketStyle::HalfTick, BracketLabelMode::SummaryStars, true, 1.0),
            bracket(0, 3, BracketStyle::CurlyBrace, BracketLabelMode::Custom(String::from("Δμ ≥ 17 ***")), false, 1.1),
        ];
        doc.add_graph_sheet(g_col.clone())?;

        // 3. Diagnostic Heatmap
        let mut hm_mv = MultipleVariablesTable::new(4, 5)?;
        for c in 0..4 {
            hm_mv.variables[c].title = format!("Gene β{}", c + 1);
            for r in 0..5 {
                hm_mv.variables[c].cells[r] = Cell::number(((r * 4 + c) as f64) * 0.25 - 1.5);
            }
        }
        let hm_ds = DataSheet::new("d-hm", "Expression Matrix", TableArchetype::MultipleVariables(hm_mv))?;
        doc.add_data_sheet(hm_ds.clone())?;
        let mut g_hm = GraphSheet::new_uninitialized_for_data("g-heatmap", &hm_ds)?;
        g_hm.spec.title = String::from("Normalized Expression Heatmap (z-score)");
        g_hm.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::Heatmap);
        doc.add_graph_sheet(g_hm.clone())?;

        // 4. Embedded PNG + JPEG Assets & Multi-panel DoubleColumn174Mm Page Layout
        let (png_bytes, jpg_bytes) = (encode_alpha_quadrant_png(96, 72)?, encode_rgb_jpeg(80, 60)?);
        let (png_id, jpg_id) = (content_addressed_asset_id(&png_bytes), content_addressed_asset_id(&jpg_bytes));
        for (asset_id, media_type, pixel_size, bytes) in
            [(png_id.clone(), ImageMimeKind::Png, (96, 72), png_bytes.clone()), (jpg_id.clone(), ImageMimeKind::Jpeg, (80, 60), jpg_bytes)]
        {
            doc.upsert_image_asset(ProjectImageAsset { asset_id, media_type, pixel_size, bytes })?;
        }

        let mut layout_spec = LayoutSpec::from_preset(JournalWidthPreset::DoubleColumn174Mm);
        layout_spec.align_plot_origins = true;
        let live = |id: &str, graph: &GraphSheet, x, y| LayoutItem::LiveGraph {
            id: id.to_owned(),
            graph_sheet_id: graph.id.clone(),
            bounds_pt: DocRectPt::new(x, y, 226.0, 154.0),
            scale_percent: 100.0,
            badge_override: None,
        };
        layout_spec.items = vec![
            live("panel-a", &g_xy, 14.0, 12.0),
            live("panel-b", &g_col, 14.0, 174.0),
            live("panel-c", &g_hm, 252.0, 12.0),
            LayoutItem::EmbeddedImage {
                id: String::from("panel-d-png"),
                asset_id: png_id,
                bounds_pt: DocRectPt::new(252.0, 176.0, 96.0, 72.0),
                rotation_deg: 0.0,
                lock_aspect_ratio: true,
                crop: CropInsetsPt { left_pt: 4.0, right_pt: 4.0, top_pt: 3.0, bottom_pt: 3.0 },
                border: Some(ImageBorderSpec { width_pt: 1.2, color: OKABE_ITO_BLUE, dash: LineDashStyle::Dashed }),
                badge_override: Some(String::from("D")),
            },
            LayoutItem::EmbeddedImage {
                id: String::from("panel-e-jpg"),
                asset_id: jpg_id,
                bounds_pt: DocRectPt::new(364.0, 180.0, 88.0, 66.0),
                rotation_deg: 18.0,
                lock_aspect_ratio: true,
                crop: CropInsetsPt { left_pt: 5.0, right_pt: 5.0, top_pt: 4.0, bottom_pt: 4.0 },
                border: Some(ImageBorderSpec { width_pt: 1.0, color: OKABE_ITO_VERMILION, dash: LineDashStyle::Solid }),
                badge_override: Some(String::from("E")),
            },
            LayoutItem::TextCallout {
                id: String::from("panel-caption"),
                markdown: String::from("<b>Fig. 1</b> α<sub>0</sub> → β<sub>1</sub>; R<sup>2</sup> = 0.994 ± 0.002; p ≤ 0.001; ΔG° = −12.4"),
                bounds_pt: DocRectPt::new(252.0, 260.0, 226.0, 66.0),
                font_size_pt: 9.0,
            },
        ];
        let layout = LayoutSheet::new(SheetId::new("lay-multipanel"), "Multi-Panel Figure 1", layout_spec)?;
        doc.add_layout_sheet(layout.clone())?;

        Ok(InteropFixtures {
            xy_broken_scene: compile_graph(&g_xy, &doc)?,
            brackets_scene: compile_graph(&g_col, &doc)?,
            heatmap_scene: compile_graph(&g_hm, &doc)?,
            layout_scene: compile_layout(&layout, &doc)?,
            stress_scene: build_stress_scene(&png_bytes)?,
            doc,
        })
    }

    fn load_host_ttf() -> Option<Vec<u8>> {
        [
            "/System/Library/Fonts/Supplemental/Arial.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
        ]
        .iter()
        .find_map(|p| fs::read(p).ok())
    }

    fn write_if_dump(dir: Option<&Path>, name: &str, bytes: &[u8]) -> Result<(), Box<dyn Error>> {
        if let Some(root) = dir {
            fs::create_dir_all(root)?;
            fs::write(root.join(name), bytes)?;
        }
        Ok(())
    }

    fn u32_be(b: &[u8], off: usize, label: &str) -> Result<u32, String> {
        Ok(u32::from_be_bytes(b.get(off..off + 4).ok_or_else(|| format!("OOB {label}"))?.try_into().map_err(|_| label.to_owned())?))
    }

    fn u32_le(b: &[u8], off: usize, label: &str) -> Result<u32, String> {
        Ok(u32::from_le_bytes(b.get(off..off + 4).ok_or_else(|| format!("OOB {label}"))?.try_into().map_err(|_| label.to_owned())?))
    }

    fn u16_le(b: &[u8], off: usize, label: &str) -> Result<u16, String> {
        Ok(u16::from_le_bytes(b.get(off..off + 2).ok_or_else(|| format!("OOB {label}"))?.try_into().map_err(|_| label.to_owned())?))
    }

    fn parse_png_phys(bytes: &[u8]) -> Result<(u32, u32, u32, u32, u8), String> {
        if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Err(String::from("invalid PNG signature"));
        }
        let (mut pos, mut width, mut height, mut phys) = (8usize, 0u32, 0u32, None);
        while pos + 12 <= bytes.len() {
            let len = u32_be(bytes, pos, "chunk len")? as usize;
            let kind = &bytes[pos + 4..pos + 8];
            let data_start = pos + 8;
            let data_end = data_start.checked_add(len).ok_or_else(|| String::from("chunk overflow"))?;
            if data_end + 4 > bytes.len() {
                return Err(String::from("truncated PNG chunk"));
            }
            let data = &bytes[data_start..data_end];
            if kind == b"IHDR" && data.len() >= 8 {
                width = u32_be(data, 0, "IHDR w")?;
                height = u32_be(data, 4, "IHDR h")?;
            } else if kind == b"pHYs" && data.len() == 9 {
                phys = Some((u32_be(data, 0, "pHYs x")?, u32_be(data, 4, "pHYs y")?, data[8]));
            }
            pos = data_end + 4;
            if kind == b"IEND" {
                break;
            }
        }
        let (px, py, unit) = phys.ok_or_else(|| String::from("missing PNG pHYs chunk"))?;
        Ok((width, height, px, py, unit))
    }

    fn verify_tiff_ifd_metadata(bytes: &[u8], expected_dpi: u32, expected_comp: u16) -> Result<(), String> {
        if bytes.len() < 8 || &bytes[0..4] != b"II*\0" {
            return Err(String::from("invalid little-endian TIFF header"));
        }
        let ifd_off = u32_le(bytes, 4, "IFD offset")? as usize;
        let count = u16_le(bytes, ifd_off, "IFD count")? as usize;
        let (mut comp, mut res_unit, mut extra_samples, mut x_res, mut y_res) = (None, None, None, None, None);
        for i in 0..count {
            let e = ifd_off + 2 + i * 12;
            if e + 12 > bytes.len() {
                return Err(String::from("truncated TIFF IFD entry"));
            }
            let (tag, typ, val_or_off, inline_u16) =
                (u16_le(bytes, e, "tag")?, u16_le(bytes, e + 2, "type")?, u32_le(bytes, e + 8, "val")?, u16_le(bytes, e + 8, "u16")?);
            let rational = |off: usize| Ok::<_, String>((u32_le(bytes, off, "num")?, u32_le(bytes, off + 4, "den")?));
            match (tag, typ) {
                (259, 3) => comp = Some(inline_u16),
                (282, 5) => x_res = Some(rational(val_or_off as usize)?),
                (283, 5) => y_res = Some(rational(val_or_off as usize)?),
                (296, 3) => res_unit = Some(inline_u16),
                (338, 3) => extra_samples = Some(inline_u16),
                _ => {}
            }
        }
        if comp != Some(expected_comp) {
            return Err(format!("TIFF Compression={comp:?}, expected {expected_comp}"));
        }
        if res_unit != Some(2) {
            return Err(format!("TIFF ResolutionUnit={res_unit:?}, expected 2 (inches)"));
        }
        if extra_samples != Some(2) {
            return Err(format!("TIFF ExtraSamples={extra_samples:?}, expected 2 (unassociated alpha)"));
        }
        if x_res != Some((expected_dpi, 1)) || y_res != Some((expected_dpi, 1)) {
            return Err(format!("TIFF DPI=({x_res:?}, {y_res:?}), expected {expected_dpi}/1"));
        }
        Ok(())
    }

    fn verify_emf_interop_stream(bytes: &[u8], expect_extcreatepen: bool) -> Result<(), String> {
        if bytes.len() < 88 || !bytes.len().is_multiple_of(4) {
            return Err(format!("invalid EMF byte length {}", bytes.len()));
        }
        let sig = u32_le(bytes, 40, "EMF sig")?;
        if sig != 0x464D_4520 {
            return Err(format!("invalid EMF signature {sig:#x}"));
        }
        let (mut off, mut saw_ext_pen, mut saw_eof) = (0usize, false, false);
        while off + 8 <= bytes.len() {
            let i_type = u32_le(bytes, off, "EMF iType")?;
            let n_size = u32_le(bytes, off + 4, "EMF nSize")? as usize;
            if n_size < 8 || !n_size.is_multiple_of(4) || off + n_size > bytes.len() {
                return Err(format!("corrupt EMF record type={i_type} size={n_size}"));
            }
            saw_ext_pen |= i_type == 95;
            saw_eof |= i_type == 14;
            off += n_size;
        }
        if !saw_eof || off != bytes.len() {
            return Err(String::from("EMF missing terminating EMR_EOF or trailing bytes"));
        }
        if expect_extcreatepen && !saw_ext_pen {
            return Err(String::from("expected EMR_EXTCREATEPEN (type 95) in vector EMF"));
        }
        Ok(())
    }

    #[test]
    fn export_comprehensive_interop_suite_and_verify_structure() -> TestResult {
        let fixtures = build_interop_fixtures()?;
        let dump_dir = std::env::var_os("CURVEBOOK_R17_2_DUMP_DIR").map(PathBuf::from);
        let dump_ref = dump_dir.as_deref();
        let host_ttf = load_host_ttf();

        let scenes: [(&str, &ChartScene); 5] = [
            ("01_xy_broken", &fixtures.xy_broken_scene),
            ("02_col_brackets", &fixtures.brackets_scene),
            ("03_heatmap", &fixtures.heatmap_scene),
            ("04_layout_multipanel", &fixtures.layout_scene),
            ("05_vector_stress", &fixtures.stress_scene),
        ];

        for (slug, scene) in scenes {
            // 1. SVG variants
            let svg_editable = render_svg(scene, &SvgExportOptions::default())?;
            validate_svg_structure(&svg_editable)?;
            assert!(!svg_editable.contains("stroke-width=\"0.000\""), "{slug}.editable.svg emitted 0-width stroke");
            assert!(!svg_editable.contains("stroke-dasharray=\"0.000"), "{slug}.editable.svg emitted degenerate dasharray");
            if svg_editable.contains("<image") {
                assert!(svg_editable.contains("xmlns:xlink=\"http://www.w3.org/1999/xlink\""), "{slug}.editable.svg missing xmlns:xlink");
                assert!(svg_editable.contains("xlink:href=\"data:"), "{slug}.editable.svg missing xlink:href");
                assert!(svg_editable.contains(" href=\"data:"), "{slug}.editable.svg missing SVG2 href");
            }
            write_if_dump(dump_ref, &format!("{slug}.editable.svg"), svg_editable.as_bytes())?;

            for (suffix, opts, expect_text) in [
                ("outlined.svg", SvgExportOptions { outline_text: true, ..SvgExportOptions::default() }, false),
                ("embedfonts.svg", SvgExportOptions { embed_fonts: true, ..SvgExportOptions::default() }, true),
            ] {
                let svg = render_svg(scene, &opts)?;
                validate_svg_structure(&svg)?;
                assert_eq!(svg.contains("<text"), expect_text, "{slug}.{suffix} <text> check");
                assert!(!svg.contains("stroke-width=\"0.000\""), "{slug}.{suffix} emitted 0-width stroke");
                write_if_dump(dump_ref, &format!("{slug}.{suffix}"), svg.as_bytes())?;
            }

            // 2. PDF variants
            for (suffix, version, color_space, outline_text, prefix) in [
                ("pdf17_srgb.pdf", PdfVersion::Pdf17, PdfColorSpace::Srgb, false, Some(&b"%PDF-1.7"[..])),
                ("pdf14_srgb.pdf", PdfVersion::Pdf14, PdfColorSpace::Srgb, false, Some(&b"%PDF-1.4"[..])),
                ("pdf17_cmyk.pdf", PdfVersion::Pdf17, PdfColorSpace::Cmyk, false, None),
                ("pdf17_outlined.pdf", PdfVersion::Pdf17, PdfColorSpace::Srgb, true, None),
            ] {
                let pdf = render_pdf(
                    scene,
                    &PdfExportOptions {
                        title: Some(format!("CurveBook Interop {slug}")),
                        version,
                        color_space,
                        outline_text,
                        ..PdfExportOptions::default()
                    },
                )?;
                if let Some(p) = prefix {
                    assert!(pdf.starts_with(p));
                }
                if outline_text {
                    assert!(!String::from_utf8_lossy(&pdf).contains("/Font <<"), "{slug}.{suffix} Page /Resources leaked /Font dictionary");
                }
                write_if_dump(dump_ref, &format!("{slug}.{suffix}"), &pdf)?;
            }
            if let Some(ref ttf) = host_ttf {
                let pdf_ttf = render_pdf(
                    scene,
                    &PdfExportOptions {
                        title: Some(format!("CurveBook Interop {slug} TTF")),
                        embedded_truetype_font: Some(ttf.clone()),
                        ..PdfExportOptions::default()
                    },
                )?;
                write_if_dump(dump_ref, &format!("{slug}.pdf17_ttf.pdf"), &pdf_ttf)?;
            }

            // 3. EMF vector & raster
            let emf = encode_emf(scene)?;
            verify_emf_interop_stream(&emf, slug == "05_vector_stress")?;
            write_if_dump(dump_ref, &format!("{slug}.emf"), &emf)?;

            // 4. PNG & TIFF at 300 and 600 DPI
            for (dpi, expected_ppu) in [(300u16, 11_811u32), (600, 23_622)] {
                let raster = render_scene(scene, RenderTargetSpec::from_scene_dpi(scene, dpi)?)?;
                let png = encode_png(&raster)?;
                let (pw, ph, px, py, unit) = parse_png_phys(&png)?;
                assert!(pw > 0 && ph > 0 && unit == 1 && px == expected_ppu && py == expected_ppu, "{slug} PNG pHYs mismatch at {dpi} DPI");
                write_if_dump(dump_ref, &format!("{slug}_{dpi}dpi.png"), &png)?;

                if dpi == 300 {
                    let emf_ras = encode_raster_emf(&raster)?;
                    verify_emf_interop_stream(&emf_ras, false)?;
                    write_if_dump(dump_ref, &format!("{slug}_{dpi}dpi_raster.emf"), &emf_ras)?;
                    for (cname, comp, tag) in
                        [("deflate", TiffCompression::Deflate, 8u16), ("lzw", TiffCompression::Lzw, 5), ("none", TiffCompression::None, 1)]
                    {
                        let tiff = encode_tiff(&raster, comp)?;
                        verify_tiff_ifd_metadata(&tiff, 300, tag)?;
                        write_if_dump(dump_ref, &format!("{slug}_{dpi}dpi_{cname}.tiff"), &tiff)?;
                    }
                } else {
                    let tiff = encode_tiff(&raster, TiffCompression::Deflate)?;
                    verify_tiff_ifd_metadata(&tiff, 600, 8)?;
                    write_if_dump(dump_ref, &format!("{slug}_{dpi}dpi_deflate.tiff"), &tiff)?;
                }
            }
        }

        // 5. Multi-page PDF export combining graphs & layout
        let multipage_pdf = render_pdf_pages(
            &[fixtures.xy_broken_scene.clone(), fixtures.brackets_scene.clone(), fixtures.heatmap_scene.clone(), fixtures.layout_scene.clone()],
            &PdfExportOptions {
                title: Some(String::from("CurveBook Multi-Page Suite")),
                embedded_truetype_font: host_ttf,
                ..PdfExportOptions::default()
            },
        )?;
        assert!(multipage_pdf.starts_with(b"%PDF-1.7"));
        write_if_dump(dump_ref, "06_multipage_all.pdf", &multipage_pdf)?;

        // 6. Verify Engine export.* command execution produces valid SVG/PDF/PNG/TIFF artifacts cleanly.
        let tmp = if dump_ref.is_none() { Some(TempDir::try_new("r17-2-engine")?) } else { None };
        let engine_dir = dump_ref.unwrap_or_else(|| tmp.as_ref().unwrap().path());
        let mut session = Session::from_document(fixtures.doc.clone());

        let engine_svg = engine_dir.join("engine_layout_cmd.svg");
        ok_cmd(&mut session, "export.svg", json!({ "sheet_id": "lay-multipanel", "path": engine_svg.to_string_lossy() }));
        let engine_svg_str = fs::read_to_string(&engine_svg)?;
        validate_svg_structure(&engine_svg_str)?;
        assert!(engine_svg_str.contains("xmlns:xlink=\"http://www.w3.org/1999/xlink\"") && engine_svg_str.contains("xlink:href=\"data:"));

        let engine_pdf = engine_dir.join("engine_layout_cmd.pdf");
        ok_cmd(&mut session, "export.pdf", json!({ "sheet_id": "lay-multipanel", "path": engine_pdf.to_string_lossy() }));
        assert!(fs::read(&engine_pdf)?.starts_with(b"%PDF-1.7"));

        let engine_png = engine_dir.join("engine_layout_cmd.png");
        ok_cmd(&mut session, "export.png", json!({ "sheet_id": "lay-multipanel", "dpi": 300, "path": engine_png.to_string_lossy() }));
        let (_, _, px, py, unit) = parse_png_phys(&fs::read(&engine_png)?)?;
        assert_eq!((px, py, unit), (11_811, 11_811, 1));

        let engine_tiff = engine_dir.join("engine_layout_cmd.tiff");
        ok_cmd(&mut session, "export.tiff", json!({ "sheet_id": "lay-multipanel", "dpi": 300, "path": engine_tiff.to_string_lossy() }));
        verify_tiff_ifd_metadata(&fs::read(&engine_tiff)?, 300, 8)?;
        Ok(())
    }

    #[test]
    fn cb_188_xy_off_scale_broken_and_log_clipping_across_svg_pdf_emf_png() -> TestResult {
        let line_color = Rgba8::rgb(200, 30, 30);

        let verify_all_four_backends = |scene: &ChartScene, label: &str| -> Result<(String, RgbaImage), Box<dyn Error>> {
            // 1. SVG
            let svg = render_svg(scene, &SvgExportOptions::default())?;
            validate_svg_structure(&svg)?;
            assert!(!svg.contains("NaN") && !svg.contains("inf") && !svg.contains("e+"), "{label}: invalid SVG numbers");

            // 2. PDF
            let pdf = render_pdf(scene, &PdfExportOptions::default())?;
            assert!(pdf.starts_with(b"%PDF-"), "{label}: invalid PDF header");
            let pdf_lossy = String::from_utf8_lossy(&pdf);
            assert!(pdf_lossy.contains("%%EOF"), "{label}: missing PDF EOF");
            assert!(!pdf_lossy.contains("NaN") && !pdf_lossy.contains("inf"), "{label}: invalid PDF numbers");

            // 3. EMF
            let emf = encode_emf(scene)?;
            assert!(emf.len() >= 108, "{label}: EMF too short");
            assert_eq!(u32::from_le_bytes([emf[0], emf[1], emf[2], emf[3]]), 1, "{label}: EMF header record type");
            assert_eq!(&emf[40..44], b" EMF", "{label}: EMF signature");

            // 4. PNG
            let rendered = render_scene(scene, RenderTargetSpec::from_scene_dpi(scene, 150)?)?;
            let png = encode_png(&rendered)?;
            let img = image::load_from_memory(&png)?.to_rgba8();
            assert!(img.width() > 50 && img.height() > 50, "{label}: PNG dimensions");
            Ok((svg, img))
        };

        // Scenario A: Manual linear Y=[0, 10] with Y=[1, 15, 5, 8] (plus extreme 1e300 outlier check)
        let mut xy_lin = XyTable::new(SubcolumnMode::Single, 1, 4)?;
        for (r, (xv, yv)) in [(1.0, 1.0), (2.0, 15.0), (3.0, 5.0), (4.0, 8.0)].into_iter().enumerate() {
            xy_lin.x_cells[r][0] = Cell::number(xv);
            xy_lin.data_sets[0].cells[r][0] = Cell::number(yv);
        }
        let ds_lin = DataSheet::new("d-exp-lin", "Manual Range", TableArchetype::Xy(xy_lin))?;
        let mut gs_lin = GraphSheet::new_uninitialized_for_data("g-exp-lin", &ds_lin)?;
        gs_lin.spec.x_axis.segments[0].min = Some(0.0);
        gs_lin.spec.x_axis.segments[0].max = Some(5.0);
        gs_lin.spec.y_axis.segments[0].min = Some(0.0);
        gs_lin.spec.y_axis.segments[0].max = Some(10.0);
        gs_lin.spec.series[0].gdo = GraphicalDataObject::ScatterAndLine {
            marker: Some(MarkerStyle { fill_color: line_color, stroke_color: line_color, ..MarkerStyle::default() }),
            line: Some(ConnectingLineStyle {
                kind: LineConnectionKind::PointToPoint,
                dash_style: LineDashStyle::Solid,
                stroke_width_pt: 2.0,
                color: line_color,
            }),
            area_fill: None,
            replicate_lines: curvebook_doc::ReplicateLineMode::default(),
        };
        let mut doc_lin = ProjectDocument::default();
        doc_lin.add_data_sheet(ds_lin)?;
        doc_lin.add_graph_sheet(gs_lin.clone())?;
        let sc_lin = compile_graph(&gs_lin, &doc_lin)?;
        let (svg_lin, png_lin) = verify_all_four_backends(&sc_lin, "manual-linear")?;

        // Verify the clipped connecting line from (1, 1) -> (1.643, 10) actually renders red ink in the PNG
        // around midpoint x=1.32, y=5.5 (which was completely blank before CB-188).
        let scale = (png_lin.width() as f64) / sc_lin.width_pt;
        let r = sc_lin.plot_rect_pt;
        let mid_pt_x = r.x + (1.3214 / 5.0) * r.width;
        let mid_pt_y = r.bottom() - (5.5 / 10.0) * r.height;
        let px_cx = (mid_pt_x * scale).round() as i32;
        let px_cy = (mid_pt_y * scale).round() as i32;
        let mut found_red_ink = false;
        for dy in -4..=4 {
            for dx in -4..=4 {
                let x = (px_cx + dx).max(0).min((png_lin.width() - 1) as i32) as u32;
                let y = (px_cy + dy).max(0).min((png_lin.height() - 1) as i32) as u32;
                let p = png_lin.get_pixel(x, y);
                if p[0] > 160 && p[1] < 90 && p[2] < 90 {
                    found_red_ink = true;
                }
            }
        }
        assert!(found_red_ink, "rasterized PNG must contain clipped connecting line ink along 1->2 segment");
        assert!(svg_lin.to_ascii_lowercase().contains("#c81e1e") || svg_lin.contains("rgb(200,30,30)"), "SVG must contain series stroke color");

        // Verify engine `graph.preflightCheck` reports the hidden off-scale point.
        let mut session = Session::from_document(doc_lin);
        let pf = ok_cmd(&mut session, "graph.preflightCheck", json!({ "sheet_id": "g-exp-lin" }));
        assert!(pf.payload["issue_count"].as_u64().unwrap_or(0) >= 1, "preflight must report hidden point: {}", pf.payload);

        // Scenario B: Broken Y axis [0, 12] + [990, 1110] with Y=500 in gap
        let mut xy_brk = XyTable::new(SubcolumnMode::Single, 1, 5)?;
        for (r, (xv, yv)) in [(1.0, 2.0), (2.0, 5.0), (3.0, 500.0), (4.0, 8.0), (5.0, 1050.0)].into_iter().enumerate() {
            xy_brk.x_cells[r][0] = Cell::number(xv);
            xy_brk.data_sets[0].cells[r][0] = Cell::number(yv);
        }
        let ds_brk = DataSheet::new("d-exp-brk", "Broken Export", TableArchetype::Xy(xy_brk))?;
        let mut gs_brk = GraphSheet::new_uninitialized_for_data("g-exp-brk", &ds_brk)?;
        gs_brk.spec.y_axis.segments = vec![
            AxisSegment { min: Some(0.0), max: Some(12.0), ..AxisSegment::default() },
            AxisSegment { min: Some(990.0), max: Some(1110.0), ..AxisSegment::default() },
        ];
        gs_brk.spec.series[0].gdo = gs_lin.spec.series[0].gdo.clone();
        let mut doc_brk = ProjectDocument::default();
        doc_brk.add_data_sheet(ds_brk)?;
        doc_brk.add_graph_sheet(gs_brk.clone())?;
        let sc_brk = compile_graph(&gs_brk, &doc_brk)?;
        let _ = verify_all_four_backends(&sc_brk, "broken-axis")?;

        // Scenario C: Log10 Y axis [1, 100] with off-scale Y=1000, extreme Y=1e300, and non-positive Y=-5
        let mut xy_log = XyTable::new(SubcolumnMode::Single, 1, 5)?;
        for (r, (xv, yv)) in [(1.0, 10.0), (2.0, 1000.0), (3.0, 10.0), (4.0, -5.0), (5.0, 1e300)].into_iter().enumerate() {
            xy_log.x_cells[r][0] = Cell::number(xv);
            xy_log.data_sets[0].cells[r][0] = Cell::number(yv);
        }
        let ds_log = DataSheet::new("d-exp-log", "Log Export", TableArchetype::Xy(xy_log))?;
        let mut gs_log = GraphSheet::new_uninitialized_for_data("g-exp-log", &ds_log)?;
        gs_log.spec.y_axis.segments = vec![AxisSegment { min: Some(1.0), max: Some(100.0), scale: AxisScale::Log10, ..AxisSegment::default() }];
        gs_log.spec.series[0].gdo = gs_lin.spec.series[0].gdo.clone();
        let mut doc_log = ProjectDocument::default();
        doc_log.add_data_sheet(ds_log)?;
        doc_log.add_graph_sheet(gs_log.clone())?;
        let sc_log = compile_graph(&gs_log, &doc_log)?;
        let _ = verify_all_four_backends(&sc_log, "log-axis")?;

        Ok(())
    }
}

mod pending_fit_export {
    use crate::common::{ok_cmd, xy_sheet};
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, CurveSamplePoint, FittedCurveOverlay, GraphSheet, NonlinearFitSpec, ProjectDocument, RegressionOverlaySpec,
        ResultSheet, ResultStatus, SheetId,
    };
    use curvebook_engine::{CommandOutcome, Session};
    use serde_json::{Value, json};

    #[derive(Clone, Copy)]
    enum Overlay {
        Current,
        Pending,
        None,
    }

    fn doc(overlay: Overlay) -> ProjectDocument {
        let mut doc = ProjectDocument::new("Pending fit").unwrap();
        let ds = xy_sheet("d", "Dose response", "", &[1.0, 2.0, 3.0, 4.0], &[("", &[10.0, 21.0, 29.0, 41.0])]);
        doc.add_data_sheet(ds.clone()).unwrap();

        let mut res =
            ResultSheet::new(AnalysisSpec::new("fit", "d", AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("linear")))).unwrap())
                .unwrap();
        res.status = if matches!(overlay, Overlay::Pending) { ResultStatus::Dirty } else { ResultStatus::UpToDate };
        let pt = |x, y| CurveSamplePoint { x, y, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None };
        res.fitted_curves.push(FittedCurveOverlay {
            data_set_index: 0,
            equation_id: String::from("linear"),
            converged: true,
            ambiguous: false,
            points: vec![pt(1.0, 10.0), pt(4.0, 40.0)],
        });
        doc.add_result_sheet(res).unwrap();

        let mut graph = GraphSheet::new_uninitialized_for_data("g", &ds).unwrap();
        graph.spec.series[0].regression_overlay = (!matches!(overlay, Overlay::None)).then(|| RegressionOverlaySpec {
            result_sheet_id: SheetId::new("fit"),
            sample_segments: 50,
            show_confidence_band: false,
            show_prediction_band: false,
            shaded_ribbon: false,
        });
        doc.add_graph_sheet(graph).unwrap();
        doc
    }

    fn export(overlay: Overlay, command: &str, params: Value) -> CommandOutcome {
        ok_cmd(&mut Session::from_document(doc(overlay)), command, params)
    }

    fn warning_codes(outcome: &CommandOutcome) -> Vec<String> {
        outcome.payload["warnings"].as_array().unwrap().iter().map(|w| w["code"].as_str().unwrap().to_owned()).collect()
    }

    #[test]
    fn pending_fit_exports_the_figure_without_its_old_curve() {
        let svg = |overlay| export(overlay, "graph.exportSvg", json!({ "sheet_id": "g" })).payload["svg"].as_str().unwrap().to_owned();
        let (current, pending, without) = (svg(Overlay::Current), svg(Overlay::Pending), svg(Overlay::None));
        assert_ne!(current, without, "fixture must draw a fitted curve when the fit is up to date");
        assert_eq!(pending, without, "a pending fit must not contribute its cached curve to the exported figure");
    }

    #[test]
    fn every_figure_export_states_the_pending_fit_warning() {
        for (command, params) in [
            ("graph.exportSvg", json!({ "sheet_id": "g" })),
            ("export.svg", json!({ "sheet_id": "g" })),
            ("graph.exportPdf", json!({ "sheet_id": "g" })),
            ("graph.exportPng", json!({ "sheet_id": "g", "width_px": 200, "height_px": 150 })),
            ("export.tiff", json!({ "sheet_id": "g", "width_px": 200, "height_px": 150 })),
            ("graph.exportEmf", json!({ "sheet_id": "g" })),
        ] {
            let out = export(Overlay::Pending, command, params);
            let codes = warning_codes(&out);
            assert!(codes.iter().any(|c| c == "pending_regression_result"), "{command}: payload warnings {codes:?}");
            assert_eq!(out.payload["warnings_count"], json!(codes.len()), "{command}: warnings_count");
            assert!(
                out.warnings.iter().any(|w| w.starts_with("pending_regression_result: ") && w.contains("'fit'")),
                "{command}: {:?}",
                out.warnings
            );
            assert!(out.message.contains("warning(s)"), "{command}: message `{}`", out.message);
        }
    }

    #[test]
    fn current_fit_exports_without_warnings() {
        let out = export(Overlay::Current, "graph.exportSvg", json!({ "sheet_id": "g" }));
        assert!(warning_codes(&out).is_empty() && out.warnings.is_empty());
        assert_eq!(out.message, "exported SVG figure");
    }
}

mod export_bounds_and_policy {

    use crate::common::{TempWorkspace, assert_err_cases, col_sheet, run_cmds, session_with};
    use curvebook_doc::{DataSheet, ErrorCode};
    use curvebook_engine::services::{ExportArtifactFormat, ExportArtifactRequest, ExportTarget, RasterSizingPolicy, export_document_artifact};
    use curvebook_engine::{ExternalPathPolicy, Session};
    use curvebook_render::{MAX_CAPPED_RASTER_DIM_PX, MAX_RASTER_PIXELS};
    use serde_json::json;

    fn make_da02_col(id: &str, cols: usize, rows: usize) -> DataSheet {
        let data: Vec<(String, Vec<f64>)> =
            (0..cols).map(|c| (format!("G{c}"), (0..rows).map(|r| 10.0 + (c as f64) * 3.0 + (r as f64) * 0.5).collect())).collect();
        let refs: Vec<(&str, &[f64])> = data.iter().map(|(n, v)| (n.as_str(), v.as_slice())).collect();
        col_sheet(id, "Columns", &refs)
    }

    #[test]
    fn da02_04_capped_raster_export_bounds_and_zero_validation() {
        let mut session = Session::new();
        run_cmds(
            &mut session,
            &[
                ("sheet.createData", json!({ "sheet_id": "xy1", "title": "Dose", "kind": "xy", "rows": 3, "cols": 1, "auto_graph": true })),
                ("table.setXCells", json!({ "sheet_id": "xy1", "values": [1.0, 2.0, 3.0] })),
                ("table.setCells", json!({ "sheet_id": "xy1", "rows": [[1.0], [2.0], [3.0]] })),
            ],
        );
        let graph_id = session.document().graph_sheets[0].id.clone();

        let make_req = |w, h, dpi, default_dpi| ExportArtifactRequest {
            target: ExportTarget::Explicit(graph_id.clone()),
            format: ExportArtifactFormat::Png {
                width_px: w,
                height_px: h,
                dpi,
                sizing: RasterSizingPolicy::CapToLimits { default_dpi },
                transparent_bg: false,
                grayscale: false,
            },
        };
        for (w, h) in [(Some(10_000), Some(10_000)), (Some(20_000), Some(1_000)), (Some(12_000), None), (None, Some(12_000))] {
            let art = export_document_artifact(session.document(), &make_req(w, h, Some(300), 150), None, "test.da02_04").unwrap();
            let meta = art.raster.unwrap();
            assert!(
                art.bytes.starts_with(b"\x89PNG\r\n\x1a\n")
                    && meta.width_px <= MAX_CAPPED_RASTER_DIM_PX
                    && meta.height_px <= MAX_CAPPED_RASTER_DIM_PX
                    && u64::from(meta.width_px) * u64::from(meta.height_px) <= MAX_RASTER_PIXELS
            );
        }
        for (w, h, dpi, default_dpi) in
            [(Some(0), Some(200), Some(150), 150), (Some(200), Some(0), Some(150), 150), (None, None, Some(0), 150), (None, None, None, 0)]
        {
            assert_eq!(
                export_document_artifact(session.document(), &make_req(w, h, dpi, default_dpi), None, "test.da02_04.zero").unwrap_err().code,
                ErrorCode::BadInput
            );
        }
    }

    #[test]
    fn da02_07_analysis_exports_enforce_path_policy() {
        let tmp = TempWorkspace::new("da02-export-policy");
        let mut session = session_with("DA-02-07", vec![make_da02_col("col2", 2, 5)])
            .with_path_policy(ExternalPathPolicy::workdir(&tmp.workdir).expect("workdir policy"));
        run_cmds(
            &mut session,
            &[
                ("stats.run", json!({ "sheet_id": "res1", "source_sheet_id": "col2", "kind": "descriptive" })),
                ("analysis.exportJson", json!({ "sheet_id": "res1", "path": "out.json" })),
                ("analysis.exportCsv", json!({ "sheet_id": "res1", "path": "out.csv" })),
                ("result.generateReport", json!({ "result_sheet_id": "res1", "path": "report.md" })),
            ],
        );
        assert!(tmp.workdir.join("out.json").is_file() && tmp.workdir.join("out.csv").is_file() && tmp.workdir.join("report.md").is_file());

        let (out_json, out_csv, out_md) = (tmp.outside.join("escape.json"), tmp.outside.join("escape.csv"), tmp.outside.join("escape.md"));
        assert_err_cases(
            &mut session,
            &[
                ("analysis.exportJson", json!({ "sheet_id": "res1", "path": out_json.to_str().unwrap() }), ErrorCode::PathEscape),
                ("analysis.exportCsv", json!({ "sheet_id": "res1", "path": "../outside/escape.csv" }), ErrorCode::PathEscape),
                ("result.generateReport", json!({ "result_sheet_id": "res1", "path": out_md.to_str().unwrap() }), ErrorCode::PathEscape),
            ],
        );
        assert!(!out_json.exists() && !out_csv.exists() && !out_md.exists());
    }
}

mod failed_result_csv_export {

    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, Cell, DataSheet, DescriptiveSpec, ErrorCode, ProjectDocument, ResultCell, ResultSheet, ResultStatus, ResultTab,
        ResultTabKind, SubcolumnMode, TableArchetype, XColumnMode, XyTable,
    };
    use curvebook_engine::Session;
    use std::error::Error;

    use crate::common::assert_bad_inputs;
    use serde_json::json;

    type TestResult = Result<(), Box<dyn Error>>;

    fn seed_xy_sheet(id: &str, title: &str, data_sets: usize, y_sub: SubcolumnMode, rows: usize) -> Result<DataSheet, Box<dyn Error>> {
        let mut xy = XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }, y_sub, data_sets, rows)?;
        let subs = y_sub.subcolumn_count();
        for r in 0..rows {
            xy.x_cells[r][0] = Cell::number((r + 1) as f64);
            for c in 0..data_sets {
                for s in 0..subs {
                    xy.data_sets[c].cells[r][s] = Cell::number(((c + 1) * 10 + r) as f64 + s as f64 * 0.1);
                }
            }
        }
        Ok(DataSheet::new(id, title, TableArchetype::Xy(xy))?)
    }

    #[test]
    fn fa_sec04_04_failed_result_sheet_csv_export_returns_error() -> TestResult {
        let mut doc = ProjectDocument::new("SEC04-04")?;
        doc.add_data_sheet(seed_xy_sheet("xy1", "XY", 1, SubcolumnMode::Single, 3)?)?;
        let mut failed_sheet = ResultSheet::new(AnalysisSpec::new("res-failed", "xy1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default()))?)?;
        failed_sheet.tabs = vec![ResultTab {
            id: String::from("summary"),
            title: String::from("Summary"),
            kind: ResultTabKind::MainSummary,
            column_headers: vec![String::from("Metric")],
            row_labels: vec![String::from("Mean")],
            rows: vec![vec![ResultCell::Empty]],
            footnotes: Vec::new(),
        }]
        .into();
        failed_sheet.status = ResultStatus::Failed { code: ErrorCode::InsufficientData, message: String::from("not enough data") };
        doc.add_result_sheet(failed_sheet)?;
        let mut session = Session::from_document(doc);
        assert_bad_inputs(
            &mut session,
            &[
                ("table.exportCsv", json!({ "sheet_id": "res-failed" })),
                ("analysis.exportCsv", json!({ "sheet_id": "res-failed" })),
                ("analysis.exportCsv", json!({ "sheet_id": "res-failed", "tab_id": "summary" })),
            ],
        );
        Ok(())
    }
}

mod generated_sequence_csv_and_sidecars {
    use std::fs;

    use curvebook_doc::{Cell, DataSheet, SequenceProgression, SubcolumnMode, TableArchetype, XColumnMode, XyTable};

    use curvebook_format::{CsvOptions, ZipArchive, export_datasheet_to_csv, parse_delimited_records, save_project_bytes, save_project_unpacked_dir};

    use crate::common::{TempDir, ok_cmd, session_with};
    use serde_json::json;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn fa_x2_07_generated_sequence_csv_export_and_archive_sidecars_emit_x_and_exclusions() -> TestResult {
        let mut xy = XyTable::new_with_x_mode(
            XColumnMode::GeneratedSequence { start: 1.0, step: 2.0, progression: SequenceProgression::Arithmetic },
            SubcolumnMode::Single,
            1,
            3,
        )?;
        xy.x_title = String::from("Time (min)");
        xy.data_sets[0].title = String::from("Signal");
        xy.data_sets[0].cells = vec![vec![Cell::number(10.0)], vec![Cell::number(20.0)], vec![Cell::number(30.0)]].into();
        let mut sheet = DataSheet::new("xy-gen", "Generated X", TableArchetype::Xy(xy))?;
        sheet.set_x_or_time_excluded(1, 0, true)?;

        let csv_out = export_datasheet_to_csv(&sheet, &CsvOptions::csv())?;
        assert_eq!(
            parse_delimited_records(&csv_out, &CsvOptions::csv())?,
            vec![vec!["Time (min)", "Signal"], vec!["1", "10"], vec!["3*", "20"], vec!["5", "30"]]
        );

        let mut session = session_with("FA-X2-07 GenSeq Export", vec![sheet]);
        let bytes = save_project_bytes(session.document())?;
        let archive = ZipArchive::from_bytes(&bytes)?;
        let (_, zip_bytes) = archive.iter().find(|(n, _)| n.starts_with("sheets/") && n.ends_with(".csv")).ok_or("zip csv")?;
        assert_eq!(std::str::from_utf8(zip_bytes)?, csv_out);

        let guard = TempDir::try_new("genseq")?;
        let unpacked_dir = guard.child("project.curvebook.d");
        save_project_unpacked_dir(session.document(), &unpacked_dir)?;
        let entry = fs::read_dir(unpacked_dir.join("sheets"))?.next().ok_or("sidecar")??;
        assert_eq!(fs::read_to_string(entry.path())?, csv_out);
        assert_eq!(ok_cmd(&mut session, "table.exportCsv", json!({ "sheet_id": "xy-gen" })).payload["csv"].as_str(), Some(csv_out.as_str()));
        Ok(())
    }
}

mod ooxml_word_and_powerpoint_export {
    use std::fs;

    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, Cell, CiBound, CurveSamplePoint, DataSheet, DescriptiveSpec, ErrorCode, FittedCurveOverlay, GraphSheet,
        LayoutItem, LayoutSheet, LayoutSpec, NonlinearFitSpec, ProjectDocument, RectPt, RegressionOverlaySpec, ResultCell, ResultProvenance,
        ResultSheet, ResultStatus, ResultTab, ResultTabKind, SheetId, SubcolumnMode, TableArchetype, XyTable,
    };
    use curvebook_engine::cmd::helpers::decode_base64;
    use curvebook_engine::{ExternalPathPolicy, Session};
    use curvebook_format::ZipArchive;
    use serde_json::json;

    use crate::common::{TempWorkspace, assert_err_cases, ok_cmd};

    fn build_ooxml_test_doc() -> ProjectDocument {
        let mut doc = ProjectDocument::new("OOXML Study").expect("new doc");
        let mut xy = XyTable::new(SubcolumnMode::Single, 1, 3).expect("xy");
        xy.x_title = String::from("Dose");
        xy.data_sets[0].title = String::from("Response");
        for (idx, (x, y)) in [(1.0, 2.5), (2.0, 5.0), (3.0, 7.5)].into_iter().enumerate() {
            xy.x_cells[idx][0] = Cell::number(x);
            xy.data_sets[0].cells[idx][0] = Cell::number(y);
        }
        let ds = DataSheet::new("d1", "Dose Data", TableArchetype::Xy(xy)).expect("ds");
        let mut graph = GraphSheet::new_uninitialized_for_data(SheetId::new("g1"), &ds).expect("graph");
        graph.title = String::from("Dose Response Plot");
        graph.initialized = true;
        doc.add_data_sheet(ds).expect("add ds");
        doc.add_graph_sheet(graph).expect("add graph");

        let mut layout_spec = LayoutSpec::default();
        layout_spec.items.push(LayoutItem::LiveGraph {
            id: String::from("panel-1"),
            graph_sheet_id: SheetId::new("g1"),
            bounds_pt: RectPt::new(24.0, 24.0, 220.0, 160.0),
            scale_percent: 100.0,
            badge_override: None,
        });
        let layout = LayoutSheet::new("l1", "Composite Layout", layout_spec).expect("layout");
        doc.add_layout_sheet(layout).expect("add layout");

        let mut session = Session::from_document(doc);
        ok_cmd(&mut session, "stats.run", json!({ "sheet_id": "r1", "source_sheet_id": "d1", "kind": "descriptive" }));
        session.document().clone()
    }

    #[test]
    fn export_pptx_multi_slide_modes_determinism_warnings_and_errors() {
        let mut doc = build_ooxml_test_doc();
        let tmp = TempWorkspace::new("ooxml-pptx");

        // Add a dirty fit overlay to verify chart warning propagation.
        let fit_spec =
            AnalysisSpec::new("fit_dirty", "d1", AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("linear")))).expect("spec");
        let mut dirty_fit = ResultSheet::new(fit_spec).expect("res");
        dirty_fit.status = ResultStatus::Dirty;
        dirty_fit.fitted_curves.push(FittedCurveOverlay {
            data_set_index: 0,
            equation_id: String::from("linear"),
            converged: true,
            ambiguous: false,
            points: vec![
                CurveSamplePoint { x: 1.0, y: 2.5, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None },
                CurveSamplePoint { x: 3.0, y: 7.5, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None },
            ],
        });
        doc.add_result_sheet(dirty_fit).expect("add dirty fit");
        doc.graph_sheet_mut(&SheetId::new("g1")).expect("g1").spec.series[0].regression_overlay = Some(RegressionOverlaySpec {
            result_sheet_id: SheetId::new("fit_dirty"),
            sample_segments: 10,
            show_confidence_band: false,
            show_prediction_band: false,
            shaded_ribbon: false,
        });

        let mut session = Session::from_document(doc).with_path_policy(ExternalPathPolicy::workdir(&tmp.workdir).expect("workdir"));

        // 1. Default inline SVG+PNG multi-slide export + determinism check.
        let out1 = ok_cmd(&mut session, "export.pptx", json!({ "sheet_ids": ["g1", "l1"], "dpi": 144 }));
        let out2 = ok_cmd(&mut session, "export.pptx", json!({ "sheet_ids": ["g1", "l1"], "dpi": 144 }));
        assert_eq!(out1.payload["slide_count"], json!(2));
        assert_eq!(out1.payload["slide_size"], json!("16:9"));
        assert_eq!(out1.payload["vector_format"], json!("svg"));
        assert!(!out1.warnings.is_empty(), "expected pending fit warning to propagate");
        assert!(out1.payload["warnings_count"].as_u64().unwrap_or(0) >= 1);

        let bytes1 = decode_base64(out1.payload["base64"].as_str().expect("base64")).expect("decode");
        let bytes2 = decode_base64(out2.payload["base64"].as_str().expect("base64")).expect("decode");
        assert_eq!(bytes1, bytes2, "export.pptx must be deterministic across runs");

        let zip = ZipArchive::from_bytes(&bytes1).expect("valid pptx zip");
        assert!(zip.get("[Content_Types].xml").is_some());
        assert!(zip.get("ppt/presentation.xml").is_some());
        assert!(zip.get("ppt/slides/slide1.xml").is_some());
        assert!(zip.get("ppt/slides/slide2.xml").is_some());
        assert!(zip.iter().any(|(name, _)| name.starts_with("ppt/media/") && name.ends_with(".png")));
        assert!(zip.iter().any(|(name, _)| name.starts_with("ppt/media/") && name.ends_with(".svg")));

        // 2. EMF and PNG-only modes + 4:3 + atomic disk write.
        let emf_out = ok_cmd(
            &mut session,
            "export.pptx",
            json!({ "sheet_ids": ["g1"], "slide_size": "4:3", "include_titles": false, "vector_format": "emf", "path": "deck_emf.pptx" }),
        );
        assert!(emf_out.payload.get("base64").is_none(), "file write should omit inline base64");
        let emf_file = tmp.workdir.join("deck_emf.pptx");
        assert!(emf_file.is_file());
        let emf_zip = ZipArchive::from_bytes(&fs::read(&emf_file).expect("read")).expect("valid emf pptx");
        assert!(emf_zip.iter().any(|(name, _)| name.starts_with("ppt/media/") && name.ends_with(".emf")));

        let png_out = ok_cmd(&mut session, "export.pptx", json!({ "sheet_ids": ["g1"], "vector_format": "png", "dpi": 144 }));
        let png_zip = ZipArchive::from_bytes(&decode_base64(png_out.payload["base64"].as_str().expect("b64")).expect("dec")).expect("zip");
        assert!(png_zip.iter().any(|(name, _)| name.starts_with("ppt/media/") && name.ends_with(".png")));
        assert!(!png_zip.iter().any(|(name, _)| name.starts_with("ppt/media/") && name.ends_with(".svg")));

        // 3. Error handling: empty selection, wrong sheet kind, missing sheet, invalid options, path escape.
        let escape_path = tmp.outside.join("escape.pptx");
        assert_err_cases(
            &mut session,
            &[
                ("export.pptx", json!({ "sheet_ids": [] }), ErrorCode::BadInput),
                ("export.pptx", json!({ "sheet_ids": ["d1"] }), ErrorCode::BadInput),
                ("export.pptx", json!({ "sheet_ids": ["r1"] }), ErrorCode::BadInput),
                ("export.pptx", json!({ "sheet_ids": ["missing"] }), ErrorCode::NotFound),
                ("export.pptx", json!({ "sheet_ids": ["g1"], "slide_size": "21:9" }), ErrorCode::BadInput),
                ("export.pptx", json!({ "sheet_ids": ["g1"], "vector_format": "webp" }), ErrorCode::BadInput),
                ("export.pptx", json!({ "sheet_ids": ["g1"], "dpi": 10 }), ErrorCode::BadInput),
                ("export.pptx", json!({ "sheet_ids": ["g1"], "path": escape_path.to_string_lossy() }), ErrorCode::PathEscape),
            ],
        );
        assert!(!escape_path.exists());
    }

    #[test]
    fn export_docx_figures_tables_methods_warnings_refusals_and_determinism() {
        let mut doc = build_ooxml_test_doc();
        let tmp = TempWorkspace::new("ooxml-docx");

        // Add a failed result sheet and a stale imported result sheet.
        let mut failed =
            ResultSheet::new(AnalysisSpec::new("r_fail", "d1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).expect("spec"))
                .expect("res");
        failed.status = ResultStatus::Failed { code: ErrorCode::InsufficientData, message: String::from("too few points") };
        doc.add_result_sheet(failed).expect("add failed");

        let mut imported =
            ResultSheet::new(AnalysisSpec::new("r_imp", "d1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).expect("spec"))
                .expect("res");
        imported.provenance = ResultProvenance::Imported {
            source_format: String::from("pzfx"),
            original_kind_label: String::from("Summary"),
            reason: String::from("Imported snapshot"),
        };
        imported.status = ResultStatus::ImportedStale;
        imported.tabs.push(ResultTab {
            id: String::from("t1"),
            title: String::from("Imported Summary"),
            kind: ResultTabKind::MainSummary,
            column_headers: vec![String::from("Estimate"), String::from("95% CI"), String::from("P value"), String::from("N")],
            row_labels: vec![String::from("Effect")],
            rows: vec![vec![
                ResultCell::Number { value: 1.579_066_217_161_583_5, prefix: None, units: None },
                ResultCell::ConfidenceInterval { lower: CiBound::Finite(-3.758_378_769_200_979_4), upper: CiBound::Finite(4.433_982_213_109_759_5) },
                ResultCell::PValue { raw: 0.000_012_34, formatted: String::from("< 0.0001"), stars: String::from("****") },
                ResultCell::Integer(15),
            ]],
            footnotes: vec![],
        });
        doc.add_result_sheet(imported).expect("add imported");

        let mut session = Session::from_document(doc).with_path_policy(ExternalPathPolicy::workdir(&tmp.workdir).expect("workdir"));

        // 1. Full combined export (figure + result table + methods report) + determinism.
        let params = json!({
            "figure_sheet_ids": ["g1"],
            "result_sheet_ids": ["r1"],
            "include_methods": true,
            "methods_scope": "methods",
            "title": "Study Manuscript",
            "dpi": 144
        });
        let out1 = ok_cmd(&mut session, "export.docx", params.clone());
        let out2 = ok_cmd(&mut session, "export.docx", params);
        let bytes1 = decode_base64(out1.payload["base64"].as_str().expect("base64")).expect("decode");
        let bytes2 = decode_base64(out2.payload["base64"].as_str().expect("base64")).expect("decode");
        assert_eq!(bytes1, bytes2, "export.docx must be deterministic across runs");

        let zip = ZipArchive::from_bytes(&bytes1).expect("valid docx zip");
        assert!(zip.get("[Content_Types].xml").is_some());
        assert!(zip.get("word/styles.xml").is_some());
        let doc_xml = std::str::from_utf8(zip.get("word/document.xml").expect("document.xml")).expect("utf8");
        assert!(doc_xml.contains("Study Manuscript"), "missing document title");
        assert!(doc_xml.contains("Dose Response Plot"), "missing figure caption");
        assert!(doc_xml.contains("<w:tbl>"), "missing native Word table");
        assert!(doc_xml.contains("Statistical Methods"), "missing methods heading");

        // 2. Imported stale result sheet propagates warning, formats numbers cleanly, avoids duplicate
        //    FullReport tables when result_sheet_ids overlaps, and writes atomically.
        let stale_out = ok_cmd(
            &mut session,
            "export.docx",
            json!({ "result_sheet_ids": ["r_imp"], "include_methods": true, "methods_scope": "full", "path": "stale_report.docx" }),
        );
        assert!(stale_out.payload.get("base64").is_none());
        let stale_path = tmp.workdir.join("stale_report.docx");
        assert!(stale_path.is_file());
        assert!(
            stale_out.warnings.iter().any(|w| w.contains("imported_result_provenance")),
            "expected imported_result_provenance warning, got {:?}",
            stale_out.warnings
        );
        let stale_zip = ZipArchive::from_bytes(&fs::read(&stale_path).expect("read stale docx")).expect("valid stale docx zip");
        let stale_xml = std::str::from_utf8(stale_zip.get("word/document.xml").expect("document.xml")).expect("utf8");
        assert_eq!(stale_xml.matches("<w:tbl>").count(), 1, "FullReport must not duplicate tables already exported via result_sheet_ids");
        assert!(stale_xml.contains("1.579"), "expected 4-sig-fig formatted estimate");
        assert!(!stale_xml.contains("1.5790662171615835"), "raw 17-digit float must not leak into Word tables");
        assert!(stale_xml.contains("[-3.758, 4.434]"), "expected cleanly formatted confidence interval");
        assert!(stale_xml.contains("&lt; 0.0001 (****)"), "expected formatted p-value with stars");
        assert!(stale_xml.contains(">15<"), "expected exact integer formatting");

        // When result_sheet_ids is empty, FullReport still emits its summary tables.
        let methods_only_out = ok_cmd(&mut session, "export.docx", json!({ "include_methods": true, "methods_scope": "full" }));
        let methods_only_zip = ZipArchive::from_bytes(&decode_base64(methods_only_out.payload["base64"].as_str().expect("b64")).expect("dec"))
            .expect("valid methods-only docx zip");
        let methods_only_xml = std::str::from_utf8(methods_only_zip.get("word/document.xml").expect("document.xml")).expect("utf8");
        assert!(methods_only_xml.contains("<w:tbl>"), "FullReport with empty result_sheet_ids must emit result tables");

        // 3. Error cases: empty selection, failed result refusal, wrong sheet kinds, path escape.
        let escape_path = tmp.outside.join("escape.docx");
        assert_err_cases(
            &mut session,
            &[
                ("export.docx", json!({}), ErrorCode::BadInput),
                ("export.docx", json!({ "result_sheet_ids": ["r_fail"] }), ErrorCode::BadInput),
                ("export.docx", json!({ "figure_sheet_ids": ["r1"] }), ErrorCode::BadInput),
                ("export.docx", json!({ "result_sheet_ids": ["g1"] }), ErrorCode::BadInput),
                ("export.docx", json!({ "figure_sheet_ids": ["missing"] }), ErrorCode::NotFound),
                ("export.docx", json!({ "result_sheet_ids": ["missing"] }), ErrorCode::NotFound),
                ("export.docx", json!({ "figure_sheet_ids": ["g1"], "path": escape_path.to_string_lossy() }), ErrorCode::PathEscape),
            ],
        );
        assert!(!escape_path.exists());
    }

    #[test]
    fn figure_and_ooxml_exports_default_return_bytes_and_enforce_mcp_inline_budget_before_disk_write() {
        use std::sync::atomic::AtomicBool;

        use curvebook_engine::Caller;
        use curvebook_engine::cmd::helpers::MAX_MCP_INLINE_RETURN_BYTES;

        let doc = build_ooxml_test_doc();
        let tmp = TempWorkspace::new("export-inline-budget");
        let mut session = Session::from_document(doc).with_path_policy(ExternalPathPolicy::workdir(&tmp.workdir).expect("workdir"));
        let cancel = AtomicBool::new(false);

        // 1. Passing `path` without `return_bytes` writes disk and omits inline payload across all figure/OOXML exports.
        for (cmd_id, params, inline_key, fname) in [
            ("export.svg", json!({ "sheet_id": "g1", "path": "fig.svg" }), "svg", "fig.svg"),
            ("graph.exportSvg", json!({ "sheet_id": "g1", "path": "gfig.svg" }), "svg", "gfig.svg"),
            ("export.pdf", json!({ "sheet_id": "g1", "path": "fig.pdf" }), "base64", "fig.pdf"),
            ("graph.exportPdf", json!({ "sheet_id": "g1", "path": "gfig.pdf" }), "base64", "gfig.pdf"),
            ("export.png", json!({ "sheet_id": "g1", "width_px": 64, "height_px": 48, "dpi": 72, "path": "fig.png" }), "base64", "fig.png"),
            ("graph.exportPng", json!({ "sheet_id": "g1", "width_px": 64, "height_px": 48, "dpi": 72, "path": "gfig.png" }), "base64", "gfig.png"),
            ("export.tiff", json!({ "sheet_id": "g1", "width_px": 64, "height_px": 48, "dpi": 72, "path": "fig.tiff" }), "base64", "fig.tiff"),
            ("export.jpg", json!({ "sheet_id": "g1", "width_px": 64, "height_px": 48, "dpi": 72, "path": "fig.jpg" }), "base64", "fig.jpg"),
            ("graph.exportEmf", json!({ "sheet_id": "g1", "path": "fig.emf" }), "base64", "fig.emf"),
            ("layout.exportEmf", json!({ "sheet_id": "l1", "path": "lay.emf" }), "base64", "lay.emf"),
            ("export.pptx", json!({ "sheet_ids": ["g1"], "dpi": 72, "path": "deck.pptx" }), "base64", "deck.pptx"),
            ("export.docx", json!({ "figure_sheet_ids": ["g1"], "dpi": 72, "path": "report.docx" }), "base64", "report.docx"),
        ] {
            let out = ok_cmd(&mut session, cmd_id, params);
            assert!(out.payload.get(inline_key).is_none(), "{cmd_id} with path must default return_bytes=false");
            assert!(out.payload["byte_len"].as_u64().unwrap_or(0) > 0, "{cmd_id} must still report byte_len");
            assert!(tmp.workdir.join(fname).is_file(), "{cmd_id} must write disk file");
        }

        // Explicit `return_bytes: true` with `path` includes inline payload matching disk bytes.
        let pptx_inline =
            ok_cmd(&mut session, "export.pptx", json!({ "sheet_ids": ["g1"], "dpi": 72, "path": "deck_inline.pptx", "return_bytes": true }));
        let pptx_bytes = decode_base64(pptx_inline.payload["base64"].as_str().expect("inline pptx base64")).expect("decode");
        assert_eq!(pptx_bytes, fs::read(tmp.workdir.join("deck_inline.pptx")).expect("read deck_inline"));

        // Explicit `return_bytes: false` without `path` omits inline payload.
        let svg_no_inline = ok_cmd(&mut session, "export.svg", json!({ "sheet_id": "g1", "return_bytes": false }));
        assert!(svg_no_inline.payload.get("svg").is_none());
        assert!(svg_no_inline.payload["byte_len"].as_u64().unwrap_or(0) > 0);

        // 2. Oversized uncompressed TIFF (1600x1200x4 = ~7.68 MiB > 6 MiB MAX_MCP_INLINE_RETURN_BYTES):
        // Caller::Mcp with path + return_bytes: true must fail with ResourceLimit BEFORE writing disk.
        let blocked_path = tmp.workdir.join("mcp_blocked.tiff");
        let mcp_err = session
            .execute_with_caller(
                "export.tiff",
                json!({
                    "sheet_id": "g1",
                    "width_px": 1600,
                    "height_px": 1200,
                    "dpi": 72,
                    "compression": "none",
                    "path": "mcp_blocked.tiff",
                    "return_bytes": true
                }),
                Caller::Mcp,
                &cancel,
            )
            .expect_err("MCP oversized inline TIFF export must fail");
        assert_eq!(mcp_err.code, ErrorCode::ResourceLimit);
        assert!(!blocked_path.exists(), "oversized MCP export must fail BEFORE writing disk file");

        // Caller::Mcp without path (default return_bytes=true) also fails with ResourceLimit.
        let mcp_inline_err = session
            .execute_with_caller(
                "export.tiff",
                json!({ "sheet_id": "g1", "width_px": 1600, "height_px": 1200, "dpi": 72, "compression": "none" }),
                Caller::Mcp,
                &cancel,
            )
            .expect_err("MCP default-inline oversized TIFF must fail");
        assert_eq!(mcp_inline_err.code, ErrorCode::ResourceLimit);

        // Caller::Mcp with path and default return_bytes=false writes disk cleanly.
        let mcp_disk_ok = session
            .execute_with_caller(
                "export.tiff",
                json!({ "sheet_id": "g1", "width_px": 1600, "height_px": 1200, "dpi": 72, "compression": "none", "path": "mcp_disk.tiff" }),
                Caller::Mcp,
                &cancel,
            )
            .expect("MCP disk-only oversized TIFF must succeed");
        assert!(mcp_disk_ok.payload.get("base64").is_none());
        let written_len = mcp_disk_ok.payload["byte_len"].as_u64().expect("byte_len") as usize;
        assert!(written_len > MAX_MCP_INLINE_RETURN_BYTES);
        assert!(tmp.workdir.join("mcp_disk.tiff").is_file());

        // Caller::Ui with path + return_bytes: true is exempt from MCP inline budget.
        let ui_ok = session
            .execute_with_caller(
                "export.tiff",
                json!({
                    "sheet_id": "g1",
                    "width_px": 1600,
                    "height_px": 1200,
                    "dpi": 72,
                    "compression": "none",
                    "path": "ui_inline.tiff",
                    "return_bytes": true
                }),
                Caller::Ui,
                &cancel,
            )
            .expect("UI caller may request inline bytes above MCP ceiling");
        assert!(ui_ok.payload["base64"].as_str().is_some_and(|s| !s.is_empty()));
    }

    #[test]
    fn ooxml_pptx_and_docx_enforce_slide_figure_table_and_primitive_budgets_with_scene_cache() {
        use curvebook_pdf::MAX_PDF_PAGES;

        let mut doc = build_ooxml_test_doc();
        let mut session = Session::from_document(doc.clone());

        // 1. Slide, figure, and result table caps (> 64) reject cleanly with ResourceLimit.
        let too_many_figs = vec!["g1"; MAX_PDF_PAGES + 1];
        let too_many_results = vec!["r1"; MAX_PDF_PAGES + 1];
        assert_err_cases(
            &mut session,
            &[
                ("export.pptx", json!({ "sheet_ids": too_many_figs, "dpi": 72 }), ErrorCode::ResourceLimit),
                ("export.docx", json!({ "figure_sheet_ids": too_many_figs, "dpi": 72 }), ErrorCode::ResourceLimit),
                ("export.docx", json!({ "result_sheet_ids": too_many_results, "dpi": 72 }), ErrorCode::ResourceLimit),
            ],
        );

        // Implicit include_methods fan-out over > 64 result sheets also rejects with ResourceLimit.
        for idx in 2..=(MAX_PDF_PAGES + 1) {
            let mut r = ResultSheet::new(
                AnalysisSpec::new(format!("r_{idx}"), "d1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).expect("spec"),
            )
            .expect("res");
            r.status = ResultStatus::UpToDate;
            doc.add_result_sheet(r).expect("add result sheet");
        }
        let mut many_res_session = Session::from_document(doc);
        assert_err_cases(
            &mut many_res_session,
            &[("export.docx", json!({ "include_methods": true, "methods_scope": "full" }), ErrorCode::ResourceLimit)],
        );

        // 2. Repeated sheet_ids reuse cached compiled scenes & rendered figures deterministically.
        let repeated_ids = vec!["g1"; 16];
        let pptx_a = ok_cmd(&mut session, "export.pptx", json!({ "sheet_ids": repeated_ids, "vector_format": "png", "dpi": 72 }));
        let pptx_b = ok_cmd(&mut session, "export.pptx", json!({ "sheet_ids": repeated_ids, "vector_format": "png", "dpi": 72 }));
        assert_eq!(pptx_a.payload["slide_count"], json!(16));
        assert_eq!(pptx_a.payload["base64"], pptx_b.payload["base64"]);

        let docx_a = ok_cmd(&mut session, "export.docx", json!({ "figure_sheet_ids": repeated_ids, "vector_format": "png", "dpi": 72 }));
        let docx_b = ok_cmd(&mut session, "export.docx", json!({ "figure_sheet_ids": repeated_ids, "vector_format": "png", "dpi": 72 }));
        assert_eq!(docx_a.payload["base64"], docx_b.payload["base64"]);

        // 3. Cumulative primitive budget rejects dense repeated figures BEFORE rasterizing.
        let mut dense_xy = XyTable::new(SubcolumnMode::Single, 1, 9_000).expect("dense xy");
        for r in 0..9_000 {
            dense_xy.x_cells[r][0] = Cell::number(r as f64);
            dense_xy.data_sets[0].cells[r][0] = Cell::number((r as f64) * 0.5);
        }
        let dense_ds = DataSheet::new("d-dense", "Dense", TableArchetype::Xy(dense_xy)).expect("dense ds");
        let mut dense_graph = GraphSheet::new_uninitialized_for_data("g-dense", &dense_ds).expect("dense graph");
        dense_graph.initialized = true;
        let mut dense_doc = ProjectDocument::new("Dense OOXML Budget").expect("dense doc");
        dense_doc.add_data_sheet(dense_ds).expect("add dense ds");
        dense_doc.add_graph_sheet(dense_graph).expect("add dense graph");
        let mut dense_session = Session::from_document(dense_doc);
        let dense_64 = vec!["g-dense"; MAX_PDF_PAGES];
        assert_err_cases(
            &mut dense_session,
            &[
                ("export.pptx", json!({ "sheet_ids": dense_64, "vector_format": "png", "dpi": 72 }), ErrorCode::ResourceLimit),
                ("export.docx", json!({ "figure_sheet_ids": dense_64, "vector_format": "png", "dpi": 72 }), ErrorCode::ResourceLimit),
            ],
        );
    }
}

mod export_typography_e2e {
    use curvebook_chart::ScenePrimitive;
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, Cell, DataSheet, EquationDisplayMode, GraphAnnotation, GraphSheet, LayoutItem, LayoutSheet, LayoutSpec,
        LinearRegressionSpec, ProjectDocument, RectPt, ResultScalarEntry, ResultSheet, ResultStatus, SheetId, SizePt, SubcolumnMode, TableArchetype,
        XyTable,
    };
    use curvebook_engine::services::{
        ExportArtifactFormat, ExportArtifactRequest, ExportTarget, RasterSizingPolicy, compile_visual_scene_for_sheet_with_typography,
        export_document_artifact, export_document_artifact_with_typography,
    };
    use curvebook_math::AxisScale;
    use curvebook_pdf::PdfExportOptions;
    use curvebook_svg::SvgExportOptions;
    use curvebook_text::{ExportTypography, SystemFontSet};

    fn push_u16(buf: &mut Vec<u8>, v: u16) {
        buf.extend_from_slice(&v.to_be_bytes());
    }

    fn push_i16(buf: &mut Vec<u8>, v: i16) {
        buf.extend_from_slice(&v.to_be_bytes());
    }

    fn push_u32(buf: &mut Vec<u8>, v: u32) {
        buf.extend_from_slice(&v.to_be_bytes());
    }

    /// Build a minimal valid TrueType (`glyf`) SFNT font at `1000` unitsPerEm covering the sorted
    /// BMP code points in `codepoints` with uniform `advance_units` width.
    fn build_synthetic_sfnt(family: &str, postscript: &str, codepoints: &[u16], advance_units: u16) -> Vec<u8> {
        let mut cps: Vec<u16> = codepoints.to_vec();
        cps.sort_unstable();
        cps.dedup();
        let count = cps.len();
        let num_glyphs = u16::try_from(count + 1).expect("glyph count fits u16");

        let mut hmtx = Vec::with_capacity(usize::from(num_glyphs) * 4);
        push_u16(&mut hmtx, advance_units);
        push_i16(&mut hmtx, 0);
        for _ in 0..count {
            push_u16(&mut hmtx, advance_units);
            push_i16(&mut hmtx, 10);
        }

        let mut glyf = Vec::new();
        let mut loca = Vec::with_capacity((usize::from(num_glyphs) + 1) * 2);
        push_u16(&mut loca, 0); // GID 0 (.notdef) empty
        for _ in 0..count {
            push_u16(&mut loca, u16::try_from(glyf.len() / 2).expect("short loca offset"));
            for v in [1i16, 10, 0, 400, 700] {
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
        push_u16(&mut loca, u16::try_from(glyf.len() / 2).expect("short loca end"));

        // Build contiguous cmap format 4 segments from sorted codepoints -> GIDs 1..=count.
        let mut segments: Vec<(u16, u16, i16, u16)> = Vec::new();
        let mut idx = 0usize;
        while idx < cps.len() {
            let start = cps[idx];
            let start_gid = idx + 1;
            let mut end = start;
            while idx + 1 < cps.len() && cps[idx + 1] == end.saturating_add(1) {
                idx += 1;
                end = cps[idx];
            }
            let delta = i16::from_ne_bytes(u16::try_from((start_gid as i32 - i32::from(start)).rem_euclid(65_536)).expect("delta").to_ne_bytes());
            segments.push((start, end, delta, 0));
            idx += 1;
        }
        segments.push((0xFFFF, 0xFFFF, 1, 0));

        let seg_count = u16::try_from(segments.len()).expect("seg_count");
        let sub_len = u16::try_from(16 + segments.len() * 8).expect("cmap4 len");
        let mut cmap4 = Vec::new();
        for v in [4u16, sub_len, 0, seg_count * 2, 0, 0, 0] {
            push_u16(&mut cmap4, v);
        }
        for &(_, end, _, _) in &segments {
            push_u16(&mut cmap4, end);
        }
        push_u16(&mut cmap4, 0);
        for &(start, _, _, _) in &segments {
            push_u16(&mut cmap4, start);
        }
        for &(_, _, d, _) in &segments {
            push_i16(&mut cmap4, d);
        }
        for &(_, _, _, range_off) in &segments {
            push_u16(&mut cmap4, range_off);
        }
        let mut cmap = Vec::new();
        push_u16(&mut cmap, 0);
        push_u16(&mut cmap, 1);
        push_u16(&mut cmap, 3);
        push_u16(&mut cmap, 1);
        push_u32(&mut cmap, 12);
        cmap.extend_from_slice(&cmap4);

        let mut head = vec![0u8; 54];
        head[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
        head[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes());
        head[18..20].copy_from_slice(&1000u16.to_be_bytes());

        let mut hhea = vec![0u8; 36];
        hhea[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
        hhea[4..6].copy_from_slice(&800i16.to_be_bytes());
        hhea[6..8].copy_from_slice(&(-200i16).to_be_bytes());
        hhea[8..10].copy_from_slice(&90i16.to_be_bytes());
        hhea[34..36].copy_from_slice(&num_glyphs.to_be_bytes());

        let mut maxp = vec![0u8; 32];
        maxp[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
        maxp[4..6].copy_from_slice(&num_glyphs.to_be_bytes());
        maxp[6..8].copy_from_slice(&3u16.to_be_bytes());
        maxp[8..10].copy_from_slice(&1u16.to_be_bytes());

        let mut post = vec![0u8; 32];
        post[0..4].copy_from_slice(&0x0003_0000u32.to_be_bytes());

        let mut str_buf = Vec::new();
        for u in family.encode_utf16() {
            push_u16(&mut str_buf, u);
        }
        let fam_len = u16::try_from(str_buf.len()).expect("fam_len");
        for u in postscript.encode_utf16() {
            push_u16(&mut str_buf, u);
        }
        let ps_len = u16::try_from(str_buf.len()).expect("ps_len") - fam_len;
        let mut name = Vec::new();
        push_u16(&mut name, 0);
        push_u16(&mut name, 2);
        push_u16(&mut name, 6 + 2 * 12);
        for (name_id, len, off) in [(1u16, fam_len, 0u16), (6u16, ps_len, fam_len)] {
            for v in [3u16, 1, 0x0409, name_id, len, off] {
                push_u16(&mut name, v);
            }
        }
        name.extend_from_slice(&str_buf);

        let mut tables = vec![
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

        let dir_size = 12 + tables.len() * 16;
        let mut font = Vec::new();
        push_u32(&mut font, 0x0001_0000);
        push_u16(&mut font, u16::try_from(tables.len()).expect("table count"));
        push_u16(&mut font, 128);
        push_u16(&mut font, 3);
        push_u16(&mut font, 0);

        let mut offset = dir_size;
        for (tag, data) in &tables {
            font.extend_from_slice(tag);
            push_u32(&mut font, 0);
            push_u32(&mut font, u32::try_from(offset).expect("table offset"));
            push_u32(&mut font, u32::try_from(data.len()).expect("table len"));
            offset += (data.len() + 3) & !3;
        }
        for (_, data) in &tables {
            font.extend_from_slice(data);
            while !font.len().is_multiple_of(4) {
                font.push(0);
            }
        }
        font
    }

    fn build_layout_and_graph_doc() -> (ProjectDocument, SheetId, SheetId) {
        let mut xy = XyTable::new(SubcolumnMode::Single, 2, 6).expect("xy table");
        xy.data_sets[0].title = String::from("Wild Type Response Cohort Alpha");
        xy.data_sets[1].title = String::from("Mutant Inhibitor Treatment Cohort Beta");
        let xs = [1.0, 100.0, 10_000.0, 100_000.0, 1_000_000.0, 50_000_000.0];
        let ys_a = [1000.0, 12000.0, 35000.0, 62000.0, 88000.0, 120000.0];
        let ys_b = [2000.0, 18000.0, 44000.0, 71000.0, 95000.0, 130000.0];
        for i in 0..xs.len() {
            xy.set_x_cell(i, Cell::number(xs[i])).expect("set x");
            xy.data_sets[0].cells[i][0] = Cell::number(ys_a[i]);
            xy.data_sets[1].cells[i][0] = Cell::number(ys_b[i]);
        }

        let data_id = SheetId::new("data-e2e-typo");
        let data = DataSheet::new(data_id.clone(), "Typography Data", TableArchetype::Xy(xy)).expect("datasheet");

        let res_id = SheetId::new("res-e2e-linreg");
        let spec =
            AnalysisSpec::new(res_id.clone(), data_id, AnalysisKind::LinearRegression(LinearRegressionSpec::default())).expect("analysis spec");
        let mut res = ResultSheet::new(spec).expect("result sheet");
        res.status = ResultStatus::UpToDate;
        res.scalars = vec![
            ResultScalarEntry { key: String::from("Slope"), data_set_index: Some(0), value: 42.125, units: None },
            ResultScalarEntry { key: String::from("Y-intercept"), data_set_index: Some(0), value: 1234.5, units: None },
            ResultScalarEntry { key: String::from("R2"), data_set_index: Some(0), value: 0.9912, units: None },
        ];

        let graph_id = SheetId::new("graph-e2e-typo");
        let mut graph = GraphSheet::new_uninitialized_for_data(graph_id.clone(), &data).expect("graph");
        graph.initialized = true;
        graph.spec.canvas_size_pt = SizePt::new(340.0, 240.0);
        graph.spec.x_axis.segments[0].scale = AxisScale::Ln;
        graph.spec.x_axis.title = String::from("Concentration");
        graph.spec.y_axis.title = String::from("Signal Intensity");
        graph.spec.legend.visible = true;
        graph.spec.annotations.push(GraphAnnotation::ModelEquation {
            result_sheet_id: res_id,
            data_set_index: 0,
            mode: EquationDisplayMode::Substituted,
            bounds_pt: RectPt::new(90.0, 34.0, 96.0, 60.0),
            font_size_pt: 9.0,
            bordered: true,
        });

        let layout_id = SheetId::new("layout-e2e-typo");
        let mut layout_spec = LayoutSpec::default();
        layout_spec.items.push(LayoutItem::LiveGraph {
            id: String::from("panel-1"),
            graph_sheet_id: graph_id.clone(),
            bounds_pt: RectPt::new(24.0, 24.0, 340.0, 240.0),
            scale_percent: 100.0,
            badge_override: Some(String::from("A")),
        });
        let layout = LayoutSheet::new(layout_id.clone(), "Nested Typography Layout", layout_spec).expect("layout");

        let mut doc = ProjectDocument::new("Export Typography E2E").expect("doc");
        doc.add_data_sheet(data).expect("add data");
        doc.add_result_sheet(res).expect("add res");
        doc.add_graph_sheet(graph).expect("add graph");
        doc.add_layout_sheet(layout).expect("add layout");
        (doc, graph_id, layout_id)
    }

    #[test]
    fn custom_ttf_font_changes_layout_and_draws_consistently_across_nested_layout_and_multipage_pdf() {
        let (doc, graph_id, layout_id) = build_layout_and_graph_doc();
        let ascii: Vec<u16> = (0x0020u16..=0x007Eu16).collect();
        let narrow_ttf = build_synthetic_sfnt("SyntheticNarrow", "SyntheticNarrow-Regular", &ascii, 220);
        let wide_ttf = build_synthetic_sfnt("SyntheticWide", "SyntheticWide-Regular", &ascii, 1600);

        let narrow_typo = ExportTypography::with_custom_ttf(&narrow_ttf).expect("narrow typography").without_fallbacks();
        let wide_typo = ExportTypography::with_custom_ttf(&wide_ttf).expect("wide typography").without_fallbacks();

        // 1. Verify scene compilation for both the standalone graph and nested layout changes
        //    tick placement / wrapping geometry under narrow vs wide custom TTF metrics.
        for sid in [&graph_id, &layout_id] {
            let narrow_scene = compile_visual_scene_for_sheet_with_typography(&doc, sid, &narrow_typo).expect("compile narrow");
            let wide_scene = compile_visual_scene_for_sheet_with_typography(&doc, sid, &wide_typo).expect("compile wide");
            let text_count = |scene: &curvebook_chart::ChartScene| scene.primitives.iter().filter(|p| matches!(p, ScenePrimitive::Text(_))).count();
            assert_ne!(narrow_scene.primitives, wide_scene.primitives, "sheet `{sid}` compiled geometry must change when custom TTF metrics change");
            assert_ne!(
                text_count(&narrow_scene),
                text_count(&wide_scene),
                "sheet `{sid}` tick thinning / equation wrapping count must respond to custom TTF widths"
            );
        }

        // 2. Export a 2-page PDF (standalone graph + nested layout) through `export_document_artifact`
        //    with `embedded_truetype_font` set, proving `ExportTypography` is resolved once before
        //    scene compilation and threaded identically into both pages and PDF font widths.
        let make_multipage_req = |ttf: Vec<u8>| ExportArtifactRequest {
            target: ExportTarget::AutoOrExplicit(None),
            format: ExportArtifactFormat::Pdf {
                options: PdfExportOptions { embedded_truetype_font: Some(ttf), compress_streams: false, ..PdfExportOptions::default() },
                all_graphs: false,
                sheet_ids: Some(vec![graph_id.clone(), layout_id.clone()]),
            },
        };
        let narrow_pdf = export_document_artifact(&doc, &make_multipage_req(narrow_ttf), None, "export.pdf").expect("narrow multipage pdf");
        let wide_pdf = export_document_artifact(&doc, &make_multipage_req(wide_ttf.clone()), None, "export.pdf").expect("wide multipage pdf");

        assert_eq!(narrow_pdf.page_count, 2);
        assert_eq!(wide_pdf.page_count, 2);
        assert!(narrow_pdf.bytes.starts_with(b"%PDF-"));
        assert!(wide_pdf.bytes.starts_with(b"%PDF-"));
        assert_ne!(narrow_pdf.bytes, wide_pdf.bytes, "narrow vs wide custom TTF must produce distinct multipage PDFs");

        let narrow_str = String::from_utf8_lossy(&narrow_pdf.bytes);
        let wide_str = String::from_utf8_lossy(&wide_pdf.bytes);
        assert!(narrow_str.contains("/Subtype /Type0") && narrow_str.contains("/Subtype /CIDFontType2") && narrow_str.contains("/FontFile2"));
        assert!(wide_str.contains("/Subtype /Type0") && wide_str.contains("/Subtype /CIDFontType2") && wide_str.contains("/FontFile2"));
        assert!(narrow_str.contains("/DW 220 /W [") && narrow_str.contains("[220"), "narrow PDF must embed 220-unit CID glyph widths");
        assert!(wide_str.contains("/DW 1600 /W [") && wide_str.contains("[1600"), "wide PDF must embed 1600-unit CID glyph widths");

        // 3. Single-page nested layout export via `export_document_artifact` also embeds custom widths.
        let layout_only_req = ExportArtifactRequest {
            target: ExportTarget::Explicit(layout_id),
            format: ExportArtifactFormat::Pdf {
                options: PdfExportOptions { embedded_truetype_font: Some(wide_ttf), compress_streams: false, ..PdfExportOptions::default() },
                all_graphs: false,
                sheet_ids: None,
            },
        };
        let layout_pdf = export_document_artifact(&doc, &layout_only_req, None, "layout.exportPdf").expect("layout pdf");
        let layout_str = String::from_utf8_lossy(&layout_pdf.bytes);
        assert_eq!(layout_pdf.page_count, 1);
        assert!(layout_str.contains("/FontFile2") && layout_str.contains("/DW 1600 /W ["));
    }

    #[test]
    fn fallback_fixture_covers_scientific_symbols_and_records_warnings_for_uncovered_check_cjk_rtl() {
        let mut xy = XyTable::new(SubcolumnMode::Single, 1, 3).expect("xy");
        for (r, (x, y)) in [(1.0, 2.0), (2.0, 4.0), (3.0, 6.0)].into_iter().enumerate() {
            xy.set_x_cell(r, Cell::number(x)).expect("x");
            xy.data_sets[0].cells[r][0] = Cell::number(y);
        }
        let data_id = SheetId::new("data-fb");
        let data = DataSheet::new(data_id, "Fallback Data", TableArchetype::Xy(xy)).expect("ds");
        let graph_id = SheetId::new("graph-fb");
        let mut graph = GraphSheet::new_uninitialized_for_data(graph_id.clone(), &data).expect("graph");
        graph.initialized = true;
        // Covered scientific symbols + uncovered checkmark, CJK, and RTL Arabic.
        graph.spec.title = String::from("IC50 = 12.5 μM ± 0.4 ✓ 中文 العربية");
        graph.spec.x_axis.title = String::from("α = 0.05, p ≤ 0.01, ΔT = 25°C");
        graph.spec.y_axis.title = String::from("Response");

        let mut doc = ProjectDocument::new("Fallback Fixture").expect("doc");
        doc.add_data_sheet(data).expect("add ds");
        doc.add_graph_sheet(graph).expect("add graph");

        // Primary face covers ASCII + scientific symbols (μ, ±, α, ≤, Δ, °), NOT ✓, CJK, or RTL.
        let mut primary_cps: Vec<u16> = (0x0020u16..=0x007Eu16).collect();
        primary_cps.extend_from_slice(&[0x00B0, 0x00B1, 0x0394, 0x03B1, 0x03BC, 0x2264]);
        let primary_ttf = build_synthetic_sfnt("PrimarySci", "PrimarySci-Regular", &primary_cps, 550);

        // Runtime dir fallback covers checkmark ✓ (U+2713).
        let runtime_ttf = build_synthetic_sfnt("RuntimeFallback", "RuntimeFallback-Regular", &[0x2713], 600);
        // Host fallback covers CJK "中文" and RTL Arabic "العربية".
        let host_cps: Vec<u16> = "中文العربية".encode_utf16().collect();
        let host_ttf = build_synthetic_sfnt("HostCjkRtl", "HostCjkRtl-Regular", &host_cps, 700);

        let typography = ExportTypography::from_export_faces(&[("PrimarySci-Regular.ttf", &primary_ttf)]).with_fallbacks(
            SystemFontSet::from_sfnt_bytes(&[("RuntimeFallback-Regular.ttf", &runtime_ttf)]),
            SystemFontSet::from_sfnt_bytes(&[("HostCjkRtl-Regular.ttf", &host_ttf)]),
        );

        // 1. Outlined SVG export records runtime + host fallback warnings, omits covered sci symbols
        //    from fallback warnings, and emits non-empty glyph outline paths for CJK/RTL text.
        let svg_req = ExportArtifactRequest {
            target: ExportTarget::Explicit(graph_id.clone()),
            format: ExportArtifactFormat::Svg { options: SvgExportOptions { outline_text: true, ..SvgExportOptions::default() } },
        };
        let svg_art = export_document_artifact_with_typography(&doc, &svg_req, &typography, None, "export.svg").expect("svg export");
        let svg_text = String::from_utf8(svg_art.bytes).expect("utf8 svg");
        assert!(svg_text.contains("<path ") && svg_text.contains("d=\"M"), "outlined SVG must preserve CJK/RTL glyph paths");
        assert!(
            svg_art
                .warnings
                .iter()
                .any(|w| w.code == "font_fallback_runtime_dir" && w.message.contains("RuntimeFallback-Regular.ttf") && w.message.contains('✓')),
            "expected runtime fallback warning for ✓: {:?}",
            svg_art.warnings
        );
        assert!(
            svg_art
                .warnings
                .iter()
                .any(|w| w.code == "font_fallback_host_system" && w.message.contains("HostCjkRtl-Regular.ttf") && w.message.contains('中')),
            "expected host fallback warning for CJK/RTL: {:?}",
            svg_art.warnings
        );
        for covered in ['μ', '±', 'α', '≤', 'Δ', '°'] {
            assert!(
                !svg_art.warnings.iter().any(|w| w.code.starts_with("font_fallback_") && w.message.contains(covered)),
                "covered scientific symbol '{covered}' must not trigger fallback warning: {:?}",
                svg_art.warnings
            );
        }

        // 2. PDF export (non-outlined) outlines non-WinAnsi ✓/CJK/RTL and records the same fallback warnings.
        let pdf_req = ExportArtifactRequest {
            target: ExportTarget::Explicit(graph_id.clone()),
            format: ExportArtifactFormat::Pdf {
                options: PdfExportOptions { compress_streams: false, ..PdfExportOptions::default() },
                all_graphs: false,
                sheet_ids: None,
            },
        };
        let pdf_art = export_document_artifact_with_typography(&doc, &pdf_req, &typography, None, "export.pdf").expect("pdf export");
        assert!(pdf_art.bytes.starts_with(b"%PDF-"));
        assert!(
            pdf_art.warnings.iter().any(|w| w.code == "font_fallback_runtime_dir"),
            "PDF must record runtime fallback warning: {:?}",
            pdf_art.warnings
        );
        assert!(
            pdf_art.warnings.iter().any(|w| w.code == "font_fallback_host_system"),
            "PDF must record host fallback warning for CJK/RTL: {:?}",
            pdf_art.warnings
        );

        // 3. PNG raster export also records runtime + host fallback warnings and renders non-empty PNG.
        let png_req = ExportArtifactRequest {
            target: ExportTarget::Explicit(graph_id.clone()),
            format: ExportArtifactFormat::Png {
                width_px: Some(240),
                height_px: Some(180),
                dpi: None,
                sizing: RasterSizingPolicy::StrictLimits,
                transparent_bg: false,
                grayscale: false,
            },
        };
        let png_art = export_document_artifact_with_typography(&doc, &png_req, &typography, None, "export.png").expect("png export");
        assert!(png_art.bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert!(png_art.warnings.iter().any(|w| w.code == "font_fallback_runtime_dir"));
        assert!(png_art.warnings.iter().any(|w| w.code == "font_fallback_host_system"));

        // 4. Missing primary export font records `missing_export_font` warning when outlining/rasterizing.
        let empty_typo = ExportTypography::from_export_faces(&[]).without_fallbacks();
        let missing_png = export_document_artifact_with_typography(&doc, &png_req, &empty_typo, None, "export.png").expect("font-free png");
        assert!(
            missing_png.warnings.iter().any(|w| w.code == "missing_export_font"),
            "expected missing_export_font warning when primary export face is absent: {:?}",
            missing_png.warnings
        );
    }
}

#[path = "../../examples/export_parity/main.rs"]
#[allow(dead_code)]
mod export_parity_cli;

mod export_parity_regression {
    use std::fs;
    use std::io::Cursor;
    use std::path::Path;

    use crate::common::TempDir;
    use crate::figure_and_data_export::export_parity_cli::{
        compare_pdf::compare_pdf_files, fixtures::run_generate, manifest::ComparisonMetrics, run_compare_with_report,
    };
    use curvebook_chart::{ChartScene, PointPt, PositionedText, ScenePrimitive, TextAnchor};
    use curvebook_palette::Rgba8;
    use curvebook_pdf::{PdfExportOptions, render_pdf_with_typography};
    use curvebook_text::{ExportTypography, build_minimal_truetype_font, parse_markup};
    use flate2::{Compression, write::ZlibEncoder};
    use image::ImageFormat;
    use std::io::Write;

    fn copy_dir_recursive(src: &Path, dst: &Path) {
        fs::create_dir_all(dst).expect("create dst dir");
        for entry in fs::read_dir(src).expect("read src dir") {
            let entry = entry.expect("dir entry");
            let from = entry.path();
            let to = dst.join(entry.file_name());
            if from.is_dir() {
                copy_dir_recursive(&from, &to);
            } else {
                fs::copy(&from, &to).expect("copy file");
            }
        }
    }

    fn bump_first_svg_path_coord(svg: &str, delta: f64) -> String {
        let marker = "d=\"M";
        let idx = svg.find(marker).expect("svg must contain path d=\"M");
        let mut num_start = idx + marker.len();
        let bytes = svg.as_bytes();
        while bytes.get(num_start).is_some_and(u8::is_ascii_whitespace) {
            num_start += 1;
        }
        let rest = svg.get(num_start..).expect("num_start in bounds");
        let num_len = rest.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-')).unwrap_or(rest.len());
        let orig: f64 = rest.get(..num_len).expect("num slice").parse().expect("parse svg path x");
        let mutated = format!("{:.3}", orig + delta);
        let prefix = svg.get(..num_start).expect("prefix slice");
        let suffix = rest.get(num_len..).expect("suffix slice");
        format!("{prefix}{mutated}{suffix}")
    }

    #[test]
    fn export_parity_self_compare_and_mutations_fail_with_context() {
        let tmp = TempDir::new("export-parity-reg");
        let base_dir = tmp.path().join("base");
        let report_path = tmp.path().join("report.json");
        let summary_path = tmp.path().join("summary.md");

        // 1. Self-comparison passes (works in both bundled-fonts and font-free test runs).
        let manifest = run_generate(&base_dir, true).expect("generate parity fixtures");
        assert_eq!(manifest.entries.len(), 15, "expected 15 parity fixture/mode entries");

        let self_report =
            run_compare_with_report(&base_dir, &base_dir, "test-self", false, Some(&report_path), Some(&summary_path)).expect("self-compare");
        assert!(self_report.passed, "self-comparison must pass: {self_report:?}");
        assert_eq!(self_report.passed_entries, 15);
        assert_eq!(self_report.byte_exact_entries, 15);
        assert!(report_path.is_file(), "JSON report must be written");
        assert!(summary_path.is_file(), "Markdown summary must be written");

        // 2. Mutated SVG coordinate fails with fixture, mode, os_label, and first difference.
        let cand_coord = tmp.path().join("cand-coord");
        copy_dir_recursive(&base_dir, &cand_coord);
        let svg_path = cand_coord.join("xy_scientific/figure_outlined.svg");
        let svg_raw = fs::read_to_string(&svg_path).expect("read svg");
        let svg_mut = bump_first_svg_path_coord(&svg_raw, 2.5);
        fs::write(&svg_path, svg_mut).expect("write mutated svg");

        let coord_report = run_compare_with_report(&base_dir, &cand_coord, "test-coord", false, None, None).expect("compare coord");
        assert!(!coord_report.passed, "mutated SVG coordinate must fail");
        let svg_entry = coord_report.entries.iter().find(|e| e.fixture == "xy_scientific" && e.mode == "svg_outlined").expect("svg_outlined entry");
        assert!(!svg_entry.passed);
        let svg_diff = svg_entry.first_diff.as_deref().unwrap_or("");
        assert!(
            svg_diff.contains("xy_scientific") && svg_diff.contains("svg_outlined") && svg_diff.contains("coordinate"),
            "unexpected svg coordinate diff message: {svg_diff}"
        );

        // 3. Mutated PNG pixel fails with fixture, mode, os_label, and first difference.
        let cand_px = tmp.path().join("cand-pixel");
        copy_dir_recursive(&base_dir, &cand_px);
        let png_path = cand_px.join("xy_scientific/figure.png");
        let mut rgba = image::open(&png_path).expect("open png").to_rgba8();
        let p0 = rgba.get_pixel_mut(0, 0);
        p0.0[0] = p0.0[0].wrapping_add(20);
        let mut encoded = Vec::new();
        image::DynamicImage::ImageRgba8(rgba).write_to(&mut Cursor::new(&mut encoded), ImageFormat::Png).expect("encode mutated png");
        fs::write(&png_path, encoded).expect("write mutated png");

        let px_report = run_compare_with_report(&base_dir, &cand_px, "test-pixel", false, None, None).expect("compare pixel");
        assert!(!px_report.passed, "mutated PNG pixel must fail");
        let png_entry = px_report.entries.iter().find(|e| e.fixture == "xy_scientific" && e.mode == "png").expect("png entry");
        assert!(!png_entry.passed);
        let png_diff = png_entry.first_diff.as_deref().unwrap_or("");
        assert!(
            png_diff.contains("xy_scientific") && png_diff.contains("png") && png_diff.contains("pixel"),
            "unexpected png pixel diff message: {png_diff}"
        );

        // 4. Mutated PDF embedded font hash (/FontFile2) and mutated glyph CID (<XXXX>) both fail cleanly.
        let ttf = build_minimal_truetype_font();
        let typo = ExportTypography::from_export_faces(&[("ParityTest-Regular.ttf", &ttf)]).without_fallbacks();
        let mut scene = ChartScene::new("pdf-mut", "PDF Mutation Probe", 200.0, 100.0, Some(Rgba8::WHITE));
        scene.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: parse_markup("ABC 123"),
            anchor_pt: PointPt::new(20.0, 50.0),
            anchor: TextAnchor::Start,
            font_size_pt: 12.0,
            rotation_deg: 0.0,
            color: Rgba8::BLACK,
        }));
        let pdf_opts = PdfExportOptions { compress_streams: false, ..PdfExportOptions::default() };
        let pdf_bytes = render_pdf_with_typography(&scene, &pdf_opts, &typo, None).expect("render embedded-font pdf");
        let base_pdf_path = tmp.path().join("probe_base.pdf");
        fs::write(&base_pdf_path, &pdf_bytes).expect("write probe base pdf");

        // 4a. Mutate /FontFile2 compressed stream bytes (re-zlib a modified payload).
        let mut font_mut_bytes = pdf_bytes.clone();
        let ff2_marker = b"/Length1 ";
        let ff2_pos = font_mut_bytes.windows(ff2_marker.len()).position(|w| w == ff2_marker).expect("probe pdf must contain /FontFile2 /Length1");
        let stream_kw = b"stream\n";
        let s_rel = font_mut_bytes[ff2_pos..].windows(stream_kw.len()).position(|w| w == stream_kw).expect("FontFile2 stream start");
        let s_start = ff2_pos + s_rel + stream_kw.len();
        let endstream_kw = b"\nendstream";
        let e_rel = font_mut_bytes[s_start..].windows(endstream_kw.len()).position(|w| w == endstream_kw).expect("FontFile2 endstream");
        let s_end = s_start + e_rel;
        let mut altered_ttf = ttf.clone();
        if let Some(last) = altered_ttf.last_mut() {
            *last ^= 0x55;
        }
        let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
        enc.write_all(&altered_ttf).expect("zlib write");
        let altered_zlib = enc.finish().expect("zlib finish");
        font_mut_bytes.splice(s_start..s_end, altered_zlib);
        let font_mut_path = tmp.path().join("probe_font_mut.pdf");
        fs::write(&font_mut_path, &font_mut_bytes).expect("write font-mutated pdf");

        let mut metrics = ComparisonMetrics::default();
        let font_err = compare_pdf_files("xy_scientific", &base_pdf_path, &font_mut_path, &[], &[], false, &mut metrics)
            .expect_err("mutated /FontFile2 hash must fail");
        assert!(font_err.contains("/FontFile2 SHA-256"), "expected /FontFile2 SHA-256 error, got: {font_err}");

        // 4b. Mutate a glyph CID hex sequence `<0001...>` -> `<0002...>` in the uncompressed content stream.
        let mut cid_mut_bytes = pdf_bytes;
        let bt_pos = cid_mut_bytes.windows(2).position(|w| w == b"BT").expect("probe pdf must contain BT text block");
        let cid_needle = b"<0001";
        let cid_rel =
            cid_mut_bytes[bt_pos..].windows(cid_needle.len()).position(|w| w == cid_needle).expect("probe pdf must contain <0001 CID hex string");
        let cid_pos = bt_pos + cid_rel;
        cid_mut_bytes[cid_pos..cid_pos + cid_needle.len()].copy_from_slice(b"<0002");
        let cid_mut_path = tmp.path().join("probe_cid_mut.pdf");
        fs::write(&cid_mut_path, &cid_mut_bytes).expect("write cid-mutated pdf");

        let mut cid_metrics = ComparisonMetrics::default();
        let cid_err = compare_pdf_files("xy_scientific", &base_pdf_path, &cid_mut_path, &[], &[], false, &mut cid_metrics)
            .expect_err("mutated glyph CID must fail");
        assert!(cid_err.contains("glyph CID differs"), "expected glyph CID error, got: {cid_err}");
    }

    #[test]
    fn table_export_csv_enforces_mcp_inline_budget_and_return_bytes() {
        use curvebook_doc::ErrorCode;
        use curvebook_engine::{Caller, Session};
        use serde_json::json;
        use std::sync::atomic::AtomicBool;

        let big_cell = "A".repeat(10_000);
        let mut csv = String::from("T\n");
        for _ in 0..700 {
            csv.push_str(&big_cell);
            csv.push('\n');
        }
        let mut session = Session::new();
        session
            .execute("table.importCsv", json!({ "sheet_id": "big", "csv": csv, "archetype": "column", "has_header": true }))
            .expect("import big csv");
        let cancelled = AtomicBool::new(false);

        let mcp_err = session
            .execute_with_caller("table.exportCsv", json!({ "sheet_id": "big" }), Caller::Mcp, &cancelled)
            .expect_err("MCP inline CSV above the inline budget must fail");
        assert_eq!(mcp_err.code, ErrorCode::ResourceLimit);

        let out_csv = std::env::temp_dir().join(format!("cb-export-csv-{}.csv", std::process::id()));
        let file_out = session
            .execute_with_caller("table.exportCsv", json!({ "sheet_id": "big", "path": out_csv.to_string_lossy() }), Caller::Mcp, &cancelled)
            .expect("file-only CSV export must default return_bytes to false");
        assert!(file_out.payload.get("csv").is_none());
        assert!(out_csv.exists());
        let _ = std::fs::remove_file(&out_csv);
    }
}
