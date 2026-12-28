//! Deterministic R32.3 parity fixtures and artifact generation.

use std::fs;
use std::path::Path;

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, AxisScale, AxisSegment, Cell, CiBound, ConnectingLineStyle, CurveSamplePoint, DataSheet, FittedCurveOverlay,
    GraphAnnotation, GraphSheet, GraphicalDataObject, JournalWidthPreset, LayoutItem, LayoutSheet, LayoutSpec, LineConnectionKind, NonlinearFitSpec,
    ProjectDocument, RectPt, RegressionOverlaySpec, ResultCell, ResultSheet, ResultStatus, ResultTab, ResultTabKind, SheetId, SizePt, SubcolumnMode,
    TableArchetype, XyTable,
};
use curvebook_engine::methods_report::ReportScope;
use curvebook_engine::services::{
    DocxExportRequest, ExportArtifactFormat, ExportArtifactRequest, ExportTarget, ExportedArtifact, PptxExportRequest, RasterSizingPolicy,
    export_document_artifact_with_typography,
};
use curvebook_format::{OoxmlVectorFormat, PptxSlideSize};
use curvebook_palette::{LineDashStyle, MarkerStyle, OKABE_ITO_BLUE, OKABE_ITO_VERMILION};
use curvebook_pdf::{PdfColorSpace, PdfExportOptions};
use curvebook_render::TiffCompression;
use curvebook_svg::SvgExportOptions;
use curvebook_text::ExportTypography;

use super::manifest::{Manifest, ManifestEntry, WarningRecord};
use super::sha256::sha256_hex;

/// All 31 scientific symbols covered by bundled Liberation Sans from `SYMBOL_FALLBACK_RANGES`.
pub const COVERED_SCI_SYMBOLS: &str = "° ± ² ³ · × ÷ Δ α β γ μ σ χ – — … ← ↑ → ↓ − ∙ ∞ ≈ ≠ ≤ ≥ ▲ ▼ ●";

fn build_xy_scientific_doc() -> Result<(ProjectDocument, SheetId), String> {
    let mut doc = ProjectDocument::new("R32_3_XyScientific").map_err(|e| e.to_string())?;
    let mut xy = XyTable::new(SubcolumnMode::RawReplicates(2), 1, 7).map_err(|e| e.to_string())?;
    let rows = [(0.01_f64, 1.2_f64), (0.1, 4.8), (1.0, 18.5), (10.0, 62.0), (100.0, 180.0), (500.0, 420.0), (1000.0, 780.0)];
    for (r, (x, y)) in rows.into_iter().enumerate() {
        xy.set_x_cell(r, Cell::number(x)).map_err(|e| e.to_string())?;
        if let Some(ds) = xy.data_sets.first_mut()
            && let Some(row) = ds.cells.get_mut(r)
        {
            if let Some(c0) = row.first_mut() {
                *c0 = Cell::number(y * 0.92);
            }
            if let Some(c1) = row.get_mut(1) {
                *c1 = Cell::number(y * 1.08);
            }
        }
    }
    doc.add_data_sheet(DataSheet::new("d-sci", "Agonist Kinetics", TableArchetype::Xy(xy)).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;

    let fit_spec = AnalysisSpec::new("fit-sci", "d-sci", AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("michaelis_menten"))))
        .map_err(|e| e.to_string())?;
    let mut fit_res = ResultSheet::new(fit_spec).map_err(|e| e.to_string())?;
    fit_res.status = ResultStatus::UpToDate;
    let curve_pts = (0..=80)
        .map(|i| {
            let x = 0.01 + (f64::from(i) / 80.0) * 999.99;
            let y = 1.0 + 820.0 * x / (120.0 + x);
            CurveSamplePoint { x, y, ci_lower: Some((y * 0.88).max(0.5)), ci_upper: Some(y * 1.12), pred_lower: None, pred_upper: None }
        })
        .collect();
    fit_res.fitted_curves.push(FittedCurveOverlay {
        data_set_index: 0,
        equation_id: String::from("michaelis_menten"),
        converged: true,
        ambiguous: false,
        points: curve_pts,
    });
    doc.add_result_sheet(fit_res).map_err(|e| e.to_string())?;

    let d_sci = doc.data_sheet(&SheetId::new("d-sci")).ok_or("missing d-sci")?;
    let mut graph = GraphSheet::new_uninitialized_for_data("g-xy-sci", d_sci).map_err(|e| e.to_string())?;
    graph.spec.title = String::from("<b>IC<sub>50</sub></b> = 10<sup>-6</sup> M · <i>R</i><sup>2</sup> = 0.994 · <b><i>α β γ Δ μ σ χ Ω</i></b>");
    graph.spec.x_axis.title = String::from("<b>[Ligand]</b> (10<sup>-6</sup> mol·L<sup>-1</sup>)");
    graph.spec.y_axis.title = String::from("<i>Response</i><sub>norm</sub> (log<sub>10</sub> RFU)");
    graph.spec.x_axis.tick_angle_deg = 45.0;
    graph.spec.y_axis.segments = vec![AxisSegment {
        min: Some(1.0),
        max: Some(1000.0),
        scale: AxisScale::Log10,
        length_share: 1.0,
        major_tick_interval: None,
        minor_ticks_per_interval: 0,
        ..AxisSegment::default()
    }];
    graph.spec.legend.visible = true;
    graph.spec.legend.bordered = true;
    if let Some(s0) = graph.spec.series.first_mut() {
        s0.legend_label = Some(String::from("<b>Agonist</b> (<i>n</i> = 2)"));
        s0.gdo = GraphicalDataObject::ScatterAndLine {
            marker: Some(MarkerStyle::default()),
            line: Some(ConnectingLineStyle {
                kind: LineConnectionKind::PointToPoint,
                dash_style: LineDashStyle::Solid,
                stroke_width_pt: 1.25,
                color: OKABE_ITO_BLUE,
            }),
            area_fill: None,
            replicate_lines: curvebook_doc::ReplicateLineMode::default(),
        };
        s0.regression_overlay = Some(RegressionOverlaySpec {
            result_sheet_id: SheetId::new("fit-sci"),
            sample_segments: 120,
            show_confidence_band: true,
            show_prediction_band: false,
            shaded_ribbon: true,
        });
    }
    graph.spec.annotations.push(GraphAnnotation::TextBox {
        bounds_pt: RectPt::new(145.0, 48.0, 210.0, 46.0),
        markdown: format!("<b>Symbols:</b> {COVERED_SCI_SYMBOLS}\n<i>Greek:</i> α β γ Δ μ σ χ Ω · <b><i>BoldItalic</i></b>"),
        bordered: true,
    });
    let gid = graph.id.clone();
    doc.add_graph_sheet(graph).map_err(|e| e.to_string())?;
    Ok((doc, gid))
}

struct MultipageLayoutFixture {
    doc: ProjectDocument,
    graph_id: SheetId,
    result_id: SheetId,
    layout_ids: Vec<SheetId>,
}

fn build_multipage_layout_doc() -> Result<MultipageLayoutFixture, String> {
    let (mut doc, g1_id) = build_xy_scientific_doc()?;
    let fit_id = SheetId::new("fit-sci");
    if let Some(fit_res) = doc.result_sheet_mut(&fit_id) {
        fit_res.tabs.push(ResultTab {
            id: String::from("fit-summary"),
            title: String::from("Best-Fit Values"),
            kind: ResultTabKind::ParametersAndConfidenceIntervals,
            column_headers: vec![String::from("Best-fit value"), String::from("Std. Error"), String::from("95% CI")],
            row_labels: vec![String::from("Vmax"), String::from("Km"), String::from("R squared"), String::from("Degrees of Freedom")],
            rows: vec![
                vec![
                    ResultCell::Number { value: 820.0, prefix: None, units: Some(String::from("RFU")) },
                    ResultCell::Number { value: 18.4, prefix: None, units: None },
                    ResultCell::ConfidenceInterval { lower: CiBound::Finite(779.5), upper: CiBound::Finite(860.5) },
                ],
                vec![
                    ResultCell::Number { value: 120.0, prefix: None, units: Some(String::from("uM")) },
                    ResultCell::Number { value: 9.2, prefix: None, units: None },
                    ResultCell::ConfidenceInterval { lower: CiBound::Finite(99.8), upper: CiBound::Finite(140.2) },
                ],
                vec![ResultCell::Number { value: 0.9942, prefix: None, units: None }, ResultCell::Empty, ResultCell::Empty],
                vec![ResultCell::Integer(12), ResultCell::Empty, ResultCell::Empty],
            ],
            footnotes: vec![String::from("Michaelis-Menten nonlinear least-squares summary for OOXML interoperability verification.")],
        });
    }

    let mut xy2 = XyTable::new(SubcolumnMode::Single, 1, 5).map_err(|e| e.to_string())?;
    for (r, (x, y)) in [(0.0, 5.0), (2.0, 18.0), (4.0, 42.0), (6.0, 71.0), (8.0, 94.0)].into_iter().enumerate() {
        xy2.set_x_cell(r, Cell::number(x)).map_err(|e| e.to_string())?;
        if let Some(ds) = xy2.data_sets.first_mut()
            && let Some(row) = ds.cells.get_mut(r)
            && let Some(c0) = row.first_mut()
        {
            *c0 = Cell::number(y);
        }
    }
    doc.add_data_sheet(DataSheet::new("d-panel-b", "Time Course", TableArchetype::Xy(xy2)).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let d_b = doc.data_sheet(&SheetId::new("d-panel-b")).ok_or("missing d-panel-b")?;
    let mut g2 = GraphSheet::new_uninitialized_for_data("g-panel-b", d_b).map_err(|e| e.to_string())?;
    g2.spec.title = String::from("<b>Time Course</b> (<i>τ</i> = 3.2 s)");
    g2.spec.x_axis.title = String::from("Time (s)");
    g2.spec.y_axis.title = String::from("Signal (μV)");
    if let Some(s0) = g2.spec.series.first_mut() {
        s0.gdo = GraphicalDataObject::ScatterAndLine {
            marker: Some(MarkerStyle::default()),
            line: Some(ConnectingLineStyle {
                kind: LineConnectionKind::PointToPoint,
                dash_style: LineDashStyle::Dashed,
                stroke_width_pt: 1.4,
                color: OKABE_ITO_VERMILION,
            }),
            area_fill: None,
            replicate_lines: curvebook_doc::ReplicateLineMode::default(),
        };
    }
    let g2_id = g2.id.clone();
    doc.add_graph_sheet(g2).map_err(|e| e.to_string())?;

    let mut page1_spec = LayoutSpec::from_preset(JournalWidthPreset::DoubleColumn174Mm);
    page1_spec
        .add_item(LayoutItem::LiveGraph {
            id: String::from("p1-panel-a"),
            graph_sheet_id: g1_id.clone(),
            bounds_pt: RectPt::new(18.0, 20.0, 220.0, 175.0),
            scale_percent: 100.0,
            badge_override: Some(String::from("A")),
        })
        .map_err(|e| e.to_string())?;
    page1_spec
        .add_item(LayoutItem::LiveGraph {
            id: String::from("p1-panel-b"),
            graph_sheet_id: g2_id.clone(),
            bounds_pt: RectPt::new(252.0, 20.0, 220.0, 175.0),
            scale_percent: 100.0,
            badge_override: Some(String::from("B")),
        })
        .map_err(|e| e.to_string())?;
    page1_spec
        .add_item(LayoutItem::TextCallout {
            id: String::from("p1-caption"),
            bounds_pt: RectPt::new(18.0, 205.0, 454.0, 44.0),
            markdown: String::from(
                "<b>Figure 1 (Page 1).</b> Wrapped <i>rich-text</i> caption with <b><i>mixed styles</i></b>, IC<sub>50</sub> = 10<sup>-6</sup> M, and α ± σ ≤ 0.05 across nested panels A and B.",
            ),
            font_size_pt: 9.0,
        })
        .map_err(|e| e.to_string())?;
    let l1 = LayoutSheet::new("layout-p1", "Layout Page 1", page1_spec).map_err(|e| e.to_string())?;
    let l1_id = l1.id.clone();
    doc.add_layout_sheet(l1).map_err(|e| e.to_string())?;

    let mut page2_spec = LayoutSpec::from_preset(JournalWidthPreset::DoubleColumn174Mm);
    page2_spec
        .add_item(LayoutItem::LiveGraph {
            id: String::from("p2-panel-c"),
            graph_sheet_id: g2_id,
            bounds_pt: RectPt::new(18.0, 20.0, 220.0, 175.0),
            scale_percent: 100.0,
            badge_override: Some(String::from("C")),
        })
        .map_err(|e| e.to_string())?;
    page2_spec
        .add_item(LayoutItem::LiveGraph {
            id: String::from("p2-panel-d"),
            graph_sheet_id: g1_id.clone(),
            bounds_pt: RectPt::new(252.0, 20.0, 220.0, 175.0),
            scale_percent: 100.0,
            badge_override: Some(String::from("D")),
        })
        .map_err(|e| e.to_string())?;
    page2_spec
        .add_item(LayoutItem::TextCallout {
            id: String::from("p2-caption"),
            bounds_pt: RectPt::new(18.0, 205.0, 454.0, 44.0),
            markdown: String::from(
                "<b>Figure 1 (Page 2).</b> Continuation panel with <i>R</i><sup>2</sup> ≥ 0.99, Δ<i>G</i> = −12.4 kJ·mol<sup>−1</sup>, and wrapped <b><i>bold-italic</i></b> summary notes.",
            ),
            font_size_pt: 9.0,
        })
        .map_err(|e| e.to_string())?;
    let l2 = LayoutSheet::new("layout-p2", "Layout Page 2", page2_spec).map_err(|e| e.to_string())?;
    let l2_id = l2.id.clone();
    doc.add_layout_sheet(l2).map_err(|e| e.to_string())?;

    Ok(MultipageLayoutFixture { doc, graph_id: g1_id, result_id: fit_id, layout_ids: vec![l1_id, l2_id] })
}

fn build_fallback_repertoire_doc() -> Result<(ProjectDocument, SheetId), String> {
    let mut doc = ProjectDocument::new("R32_3_FallbackRepertoire").map_err(|e| e.to_string())?;
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 4).map_err(|e| e.to_string())?;
    for (r, (x, y)) in [(1.0, 10.0), (2.0, 30.0), (3.0, 60.0), (4.0, 85.0)].into_iter().enumerate() {
        xy.set_x_cell(r, Cell::number(x)).map_err(|e| e.to_string())?;
        if let Some(ds) = xy.data_sets.first_mut()
            && let Some(row) = ds.cells.get_mut(r)
            && let Some(c0) = row.first_mut()
        {
            *c0 = Cell::number(y);
        }
    }
    doc.add_data_sheet(DataSheet::new("d-fb", "Fallback Data", TableArchetype::Xy(xy)).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let d_fb = doc.data_sheet(&SheetId::new("d-fb")).ok_or("missing d-fb")?;
    let mut graph = GraphSheet::new_uninitialized_for_data("g-fallback", d_fb).map_err(|e| e.to_string())?;
    graph.spec.canvas_size_pt = SizePt::new(480.0, 280.0);
    graph.spec.title = String::from("Covered: μ ± α ≤ Δ° · Uncovered: ✓ ✗ 濃度 تركيز ריכוז");
    graph.spec.x_axis.title = String::from("Dose (μM) · 濃度");
    graph.spec.y_axis.title = String::from("Check ✓ / ✗ · ±5%");
    graph.spec.annotations.push(GraphAnnotation::TextBox {
        bounds_pt: RectPt::new(140.0, 70.0, 190.0, 34.0),
        markdown: String::from("<b>Repertoire:</b> α β γ Δ μ σ χ · ✓ ✗ · 濃度 · تركيز · ריכוז"),
        bordered: true,
    });
    let gid = graph.id.clone();
    doc.add_graph_sheet(graph).map_err(|e| e.to_string())?;
    Ok((doc, gid))
}

fn record_artifact(
    out_dir: &Path,
    fixture: &str,
    mode: &str,
    filename: &str,
    artifact: &ExportedArtifact,
    forbid_fallback_warnings: bool,
    entries: &mut Vec<ManifestEntry>,
) -> Result<(), String> {
    let rel = format!("{fixture}/{filename}");
    let full = out_dir.join(fixture).join(filename);
    if let Some(parent) = full.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("failed to create {}: {e}", parent.display()))?;
    }
    fs::write(&full, &artifact.bytes).map_err(|e| format!("failed to write {}: {e}", full.display()))?;

    let warnings: Vec<WarningRecord> = artifact.warnings.iter().map(|w| WarningRecord { code: w.code.clone(), message: w.message.clone() }).collect();

    if forbid_fallback_warnings {
        let fallback_warns: Vec<&WarningRecord> =
            warnings.iter().filter(|w| w.code.starts_with("font_fallback_") || w.code == "missing_export_font").collect();
        if !fallback_warns.is_empty() {
            return Err(format!("fixture '{fixture}' mode '{mode}' emitted unexpected export fallback warning(s): {fallback_warns:?}"));
        }
    }

    entries.push(ManifestEntry {
        fixture: fixture.to_owned(),
        mode: mode.to_owned(),
        relative_path: rel,
        sha256: sha256_hex(&artifact.bytes),
        size_bytes: artifact.bytes.len() as u64,
        page_count: artifact.page_count,
        warnings,
    });
    Ok(())
}

fn generate_xy_scientific(
    out_dir: &Path,
    typography: &ExportTypography,
    forbid_fallback_warnings: bool,
    entries: &mut Vec<ManifestEntry>,
) -> Result<(), String> {
    let (doc, gid) = build_xy_scientific_doc()?;
    let target = ExportTarget::Explicit(gid.clone());

    let jobs: Vec<(&str, &str, ExportArtifactRequest)> = vec![
        (
            "pdf",
            "figure.pdf",
            ExportArtifactRequest {
                target: target.clone(),
                format: ExportArtifactFormat::Pdf {
                    options: PdfExportOptions {
                        color_space: PdfColorSpace::Srgb,
                        compress_streams: true,
                        title: Some(String::from("xy_scientific")),
                        outline_text: false,
                        ..PdfExportOptions::default()
                    },
                    all_graphs: false,
                    sheet_ids: None,
                },
                strict: false,
            },
        ),
        (
            "svg_outlined",
            "figure_outlined.svg",
            ExportArtifactRequest {
                target: target.clone(),
                format: ExportArtifactFormat::Svg {
                    options: SvgExportOptions { outline_text: true, embed_fonts: false, ..SvgExportOptions::default() },
                },
                strict: false,
            },
        ),
        (
            "svg_embedded",
            "figure_embedded.svg",
            ExportArtifactRequest {
                target: target.clone(),
                format: ExportArtifactFormat::Svg {
                    options: SvgExportOptions { outline_text: false, embed_fonts: true, ..SvgExportOptions::default() },
                },
                strict: false,
            },
        ),
        (
            "svg_editable",
            "figure_editable.svg",
            ExportArtifactRequest {
                target: target.clone(),
                format: ExportArtifactFormat::Svg {
                    options: SvgExportOptions { outline_text: false, embed_fonts: false, ..SvgExportOptions::default() },
                },
                strict: false,
            },
        ),
        (
            "png",
            "figure.png",
            ExportArtifactRequest {
                target: target.clone(),
                format: ExportArtifactFormat::Png {
                    width_px: None,
                    height_px: None,
                    dpi: Some(150),
                    sizing: RasterSizingPolicy::StrictLimits,
                    transparent_bg: false,
                    grayscale: false,
                },
                strict: false,
            },
        ),
        (
            "tiff",
            "figure.tiff",
            ExportArtifactRequest {
                target: target.clone(),
                format: ExportArtifactFormat::Tiff {
                    width_px: None,
                    height_px: None,
                    dpi: Some(150),
                    compression: TiffCompression::Deflate,
                    sizing: RasterSizingPolicy::StrictLimits,
                    transparent_bg: false,
                    grayscale: false,
                },
                strict: false,
            },
        ),
        (
            "jpeg",
            "figure.jpg",
            ExportArtifactRequest {
                target: target.clone(),
                format: ExportArtifactFormat::Jpg {
                    width_px: None,
                    height_px: None,
                    dpi: Some(150),
                    quality: 92,
                    sizing: RasterSizingPolicy::StrictLimits,
                    grayscale: false,
                },
                strict: false,
            },
        ),
        (
            "emf",
            "figure.emf",
            ExportArtifactRequest { target: target.clone(), format: ExportArtifactFormat::Emf { require_kind: None }, strict: false },
        ),
        (
            "pptx_svg",
            "figure_svg.pptx",
            ExportArtifactRequest {
                target: target.clone(),
                format: ExportArtifactFormat::Pptx(PptxExportRequest {
                    sheet_ids: vec![gid.clone()],
                    slide_size: PptxSlideSize::Widescreen16x9,
                    include_titles: true,
                    vector_format: OoxmlVectorFormat::PngWithSvg,
                    outline_text: true,
                    dpi: 150,
                    title: Some(String::from("xy_scientific")),
                }),
                strict: false,
            },
        ),
        (
            "pptx_emf",
            "figure_emf.pptx",
            ExportArtifactRequest {
                target: target.clone(),
                format: ExportArtifactFormat::Pptx(PptxExportRequest {
                    sheet_ids: vec![gid.clone()],
                    slide_size: PptxSlideSize::Widescreen16x9,
                    include_titles: true,
                    vector_format: OoxmlVectorFormat::Emf,
                    outline_text: true,
                    dpi: 150,
                    title: Some(String::from("xy_scientific")),
                }),
                strict: false,
            },
        ),
        (
            "docx_svg",
            "figure_svg.docx",
            ExportArtifactRequest {
                target: target.clone(),
                format: ExportArtifactFormat::Docx(DocxExportRequest {
                    figure_sheet_ids: vec![gid.clone()],
                    result_sheet_ids: Vec::new(),
                    include_methods: false,
                    methods_scope: ReportScope::Methods,
                    title: Some(String::from("xy_scientific")),
                    vector_format: OoxmlVectorFormat::PngWithSvg,
                    outline_text: true,
                    dpi: 150,
                }),
                strict: false,
            },
        ),
        (
            "docx_emf",
            "figure_emf.docx",
            ExportArtifactRequest {
                target,
                format: ExportArtifactFormat::Docx(DocxExportRequest {
                    figure_sheet_ids: vec![gid],
                    result_sheet_ids: Vec::new(),
                    include_methods: false,
                    methods_scope: ReportScope::Methods,
                    title: Some(String::from("xy_scientific")),
                    vector_format: OoxmlVectorFormat::Emf,
                    outline_text: true,
                    dpi: 150,
                }),
                strict: false,
            },
        ),
    ];

    for (mode, filename, req) in jobs {
        let art = export_document_artifact_with_typography(&doc, &req, typography, None, "export_parity")
            .map_err(|e| format!("failed generating xy_scientific/{filename}: {e}"))?;
        record_artifact(out_dir, "xy_scientific", mode, filename, &art, forbid_fallback_warnings, entries)?;
    }
    Ok(())
}

fn generate_multipage_layout(
    out_dir: &Path,
    typography: &ExportTypography,
    forbid_fallback_warnings: bool,
    entries: &mut Vec<ManifestEntry>,
) -> Result<(), String> {
    let MultipageLayoutFixture { doc, graph_id, result_id, layout_ids } = build_multipage_layout_doc()?;
    let mut slide_ids = Vec::with_capacity(layout_ids.len().saturating_add(1));
    slide_ids.push(graph_id.clone());
    slide_ids.extend(layout_ids.iter().cloned());

    let mut docx_figure_ids = vec![graph_id.clone()];
    if let Some(first_layout) = layout_ids.first() {
        docx_figure_ids.push(first_layout.clone());
    }

    let jobs: Vec<(&str, &str, ExportArtifactRequest)> = vec![
        (
            "pdf",
            "layout.pdf",
            ExportArtifactRequest {
                target: ExportTarget::AutoOrExplicit(None),
                format: ExportArtifactFormat::Pdf {
                    options: PdfExportOptions {
                        color_space: PdfColorSpace::Srgb,
                        compress_streams: true,
                        title: Some(String::from("multipage_layout")),
                        outline_text: false,
                        ..PdfExportOptions::default()
                    },
                    all_graphs: false,
                    sheet_ids: Some(layout_ids),
                },
                strict: false,
            },
        ),
        (
            "pptx_svg",
            "report_svg.pptx",
            ExportArtifactRequest {
                target: ExportTarget::Explicit(graph_id.clone()),
                format: ExportArtifactFormat::Pptx(PptxExportRequest {
                    sheet_ids: slide_ids.clone(),
                    slide_size: PptxSlideSize::Widescreen16x9,
                    include_titles: true,
                    vector_format: OoxmlVectorFormat::PngWithSvg,
                    outline_text: true,
                    dpi: 150,
                    title: Some(String::from("multipage_layout")),
                }),
                strict: false,
            },
        ),
        (
            "pptx_emf",
            "report_emf.pptx",
            ExportArtifactRequest {
                target: ExportTarget::Explicit(graph_id.clone()),
                format: ExportArtifactFormat::Pptx(PptxExportRequest {
                    sheet_ids: slide_ids,
                    slide_size: PptxSlideSize::Widescreen16x9,
                    include_titles: true,
                    vector_format: OoxmlVectorFormat::Emf,
                    outline_text: true,
                    dpi: 150,
                    title: Some(String::from("multipage_layout")),
                }),
                strict: false,
            },
        ),
        (
            "docx_svg",
            "report_svg.docx",
            ExportArtifactRequest {
                target: ExportTarget::Explicit(graph_id.clone()),
                format: ExportArtifactFormat::Docx(DocxExportRequest {
                    figure_sheet_ids: docx_figure_ids.clone(),
                    result_sheet_ids: vec![result_id.clone()],
                    include_methods: true,
                    methods_scope: ReportScope::Methods,
                    title: Some(String::from("multipage_layout")),
                    vector_format: OoxmlVectorFormat::PngWithSvg,
                    outline_text: true,
                    dpi: 150,
                }),
                strict: false,
            },
        ),
        (
            "docx_emf",
            "report_emf.docx",
            ExportArtifactRequest {
                target: ExportTarget::Explicit(graph_id),
                format: ExportArtifactFormat::Docx(DocxExportRequest {
                    figure_sheet_ids: docx_figure_ids,
                    result_sheet_ids: vec![result_id],
                    include_methods: true,
                    methods_scope: ReportScope::Methods,
                    title: Some(String::from("multipage_layout")),
                    vector_format: OoxmlVectorFormat::Emf,
                    outline_text: true,
                    dpi: 150,
                }),
                strict: false,
            },
        ),
    ];

    for (mode, filename, req) in jobs {
        let art = export_document_artifact_with_typography(&doc, &req, typography, None, "export_parity")
            .map_err(|e| format!("failed generating multipage_layout/{filename}: {e}"))?;
        record_artifact(out_dir, "multipage_layout", mode, filename, &art, forbid_fallback_warnings, entries)?;
    }
    Ok(())
}

fn generate_fallback_repertoire(out_dir: &Path, typography: &ExportTypography, entries: &mut Vec<ManifestEntry>) -> Result<(), String> {
    let (doc, gid) = build_fallback_repertoire_doc()?;
    let target = ExportTarget::Explicit(gid);

    let pdf_req = ExportArtifactRequest {
        target: target.clone(),
        format: ExportArtifactFormat::Pdf {
            options: PdfExportOptions {
                color_space: PdfColorSpace::Srgb,
                compress_streams: true,
                title: Some(String::from("fallback_repertoire")),
                outline_text: false,
                ..PdfExportOptions::default()
            },
            all_graphs: false,
            sheet_ids: None,
        },
        strict: false,
    };
    let pdf_art = export_document_artifact_with_typography(&doc, &pdf_req, typography, None, "export_parity")
        .map_err(|e| format!("failed generating fallback_repertoire/figure.pdf: {e}"))?;
    record_artifact(out_dir, "fallback_repertoire", "pdf", "figure.pdf", &pdf_art, false, entries)?;

    let svg_req = ExportArtifactRequest {
        target,
        format: ExportArtifactFormat::Svg { options: SvgExportOptions { outline_text: true, embed_fonts: false, ..SvgExportOptions::default() } },
        strict: false,
    };
    let svg_art = export_document_artifact_with_typography(&doc, &svg_req, typography, None, "export_parity")
        .map_err(|e| format!("failed generating fallback_repertoire/figure_outlined.svg: {e}"))?;
    record_artifact(out_dir, "fallback_repertoire", "svg_outlined", "figure_outlined.svg", &svg_art, false, entries)?;
    Ok(())
}

pub fn run_generate(out_dir: &Path, allow_font_free: bool) -> Result<Manifest, String> {
    let bundled_only = ExportTypography::bundled_only();
    let has_bundled = bundled_only.has_primary_face();
    if !has_bundled && !allow_font_free {
        return Err(String::from(
            "ExportTypography::bundled_only() has no primary face (Liberation Sans export fonts are not staged/bundled). Stage fonts with `./packaging/fonts/stage-export-fonts.sh` and set `CURVEBOOK_FONTS_DIR` + `CURVEBOOK_FONTS_REQUIRED=1` at build time, or pass `--allow-font-free` for font-free smoke runs.",
        ));
    }

    fs::create_dir_all(out_dir).map_err(|e| format!("failed to create output directory {}: {e}", out_dir.display()))?;

    let typography = ExportTypography::global_default();
    let forbid_fallback = has_bundled;
    let mut entries = Vec::new();

    generate_xy_scientific(out_dir, typography, forbid_fallback, &mut entries)?;
    generate_multipage_layout(out_dir, typography, forbid_fallback, &mut entries)?;
    generate_fallback_repertoire(out_dir, typography, &mut entries)?;

    let manifest =
        Manifest { os: String::from(std::env::consts::OS), arch: String::from(std::env::consts::ARCH), has_bundled_fonts: has_bundled, entries };

    let manifest_json = serde_json::to_string_pretty(&manifest).map_err(|e| format!("failed to serialize manifest.json: {e}"))?;
    let manifest_path = out_dir.join("manifest.json");
    fs::write(&manifest_path, manifest_json).map_err(|e| format!("failed to write {}: {e}", manifest_path.display()))?;

    Ok(manifest)
}
