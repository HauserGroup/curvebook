//! Inspect exported bytes and warnings through the same command boundary as automation.

use std::collections::BTreeSet;

use crate::prelude::*;
use curvebook_engine::cmd::helpers::decode_base64;
use curvebook_format::ZipArchive;

fn artifact(out: &CommandOutcome) -> Vec<u8> {
    decode_base64(out.payload["base64"].as_str().expect("inline export")).expect("valid base64")
}

fn ids(svg: &str) -> Vec<&str> {
    svg.split(" id=\"").skip(1).map(|rest| rest.split('"').next().expect("attribute value")).collect()
}

fn grouped_figures(rows: usize) -> Session {
    let mut table = GroupedTable::new(SubcolumnMode::RawReplicates(1), 2, rows).expect("grouped table");
    for (column, series) in table.data_sets.iter_mut().enumerate() {
        series.title = ["Alpha", "Beta"][column].into();
        for (row, cells) in series.cells.iter_mut().enumerate() {
            cells[0] = Cell::number((column * rows + row + 1) as f64);
        }
    }
    let source = DataSheet::new("source", "Series", TableArchetype::Grouped(table)).expect("data sheet");
    let mut doc = ProjectDocument::default();
    for (id, arrangement) in [("interleaved", GroupedArrangement::Interleaved), ("separated", GroupedArrangement::Separated)] {
        let mut graph = GraphSheet::new_uninitialized_for_data(SheetId::new(id), &source).expect("figure");
        graph.initialized = true;
        graph.spec.grouped_arrangement = arrangement;
        doc.add_graph_sheet(graph).expect("add figure");
    }
    doc.add_data_sheet(source).expect("add data");
    Session::from_document(doc)
}

#[test]
fn export_fidelity_svg_series_survive_row_count_changes() {
    for rows in 2..=5 {
        let mut session = grouped_figures(rows);
        for id in ["interleaved", "separated"] {
            let out = ok_cmd(&mut session, "graph.exportSvg", json!({ "sheet_id": id }));
            let svg = out.payload["svg"].as_str().expect("inline SVG");
            let groups: Vec<_> = ids(svg).into_iter().filter(|id| id.contains("series-")).collect();
            assert_eq!(groups.len(), 2, "{id}, {rows} rows: one group per named series, got {groups:?}");
            for label in ["alpha", "beta"] {
                assert_eq!(
                    groups.iter().filter(|id| id.ends_with(label)).count(),
                    1,
                    "{id}, {rows} rows: missing a series group for {label}: {groups:?}"
                );
            }
        }
    }
}

#[test]
fn export_fidelity_distinct_svg_figures_have_distinct_ids() {
    for rows in 2..=5 {
        let mut session = grouped_figures(rows);
        let mut all_ids = BTreeSet::new();
        for id in ["interleaved", "separated"] {
            let out = ok_cmd(&mut session, "graph.exportSvg", json!({ "sheet_id": id }));
            let svg = out.payload["svg"].as_str().expect("inline SVG");
            let element_ids = ids(svg);
            assert!(!element_ids.is_empty(), "{id}: SVG contains no identifiable elements");
            for element_id in element_ids {
                assert!(all_ids.insert(element_id.to_owned()), "{rows} rows: SVG figures share the ID {element_id:?}");
            }
        }
    }
}

fn raster_layouts() -> Session {
    let mut doc = ProjectDocument::default();
    for (id, width, height) in [("wide", 288.0, 144.0), ("square", 216.0, 216.0), ("portrait", 144.0, 216.0), ("rounded", 288.0, 119.0)] {
        let orientation = if width >= height { PageOrientation::Landscape } else { PageOrientation::Portrait };
        let spec = LayoutSpec { width, height, unit: PhysicalUnit::Points, orientation, ..LayoutSpec::default() };
        doc.add_layout_sheet(LayoutSheet::new(id, id, spec).expect("layout")).expect("add layout");
    }
    Session::from_document(doc)
}

#[test]
fn export_fidelity_raster_pixel_width_preserves_print_size_without_dpi() {
    let mut session = raster_layouts();
    for (id, width_in) in [("wide", 4), ("square", 3), ("portrait", 2)] {
        for dpi in [90_u32, 144, 300] {
            let width_px = width_in * dpi;
            let out = ok_cmd(&mut session, "export.png", json!({ "sheet_id": id, "width_px": width_px }));
            let (width, _, x_ppm, y_ppm, unit) = super::export_interop_suite::parse_png_phys(&artifact(&out)).expect("PNG dimensions and resolution");
            let ppm = (f64::from(dpi) / 0.0254).round() as u32;
            assert_eq!((width, x_ppm, y_ppm, unit), (width_px, ppm, ppm, 1), "{id}: {width_px} pixels should print at {width_in} inches");
        }
    }
}

#[test]
fn export_fidelity_single_pixel_axis_infers_dpi_before_rounding_the_other() {
    let mut session = raster_layouts();
    for (axis, pixels, dpi) in [("width_px", 96, 24), ("height_px", 40, 24), ("width_px", 140, 35)] {
        for command in ["export.png", "export.tiff", "export.jpg"] {
            let out = ok_cmd(&mut session, command, json!({ "sheet_id": "rounded", (axis): pixels }));
            assert_eq!(out.payload[axis], json!(pixels), "{command}: requested axis");
            assert_eq!(out.payload["dpi"], json!(dpi), "{command}: inferred DPI for {axis}={pixels}");
        }
    }
}

fn results_with_footnotes() -> Session {
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(col_sheet("source", "Data", &[("Dose", &[1.0, 2.0, 3.0])])).expect("add data");
    let spec = AnalysisSpec::new("result", "source", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).expect("analysis");
    let mut result = ResultSheet::new(spec).expect("result");
    result.provenance =
        ResultProvenance::Imported { source_format: "external".into(), original_kind_label: "Summary".into(), reason: "Saved snapshot".into() };
    result.status = ResultStatus::ImportedStale;
    for (idx, value) in [12_345.625, -23_456.125, 45_678.937_5].into_iter().enumerate() {
        result.tabs.push(ResultTab {
            id: format!("tab-{idx}"),
            title: format!("Estimate {idx}"),
            kind: ResultTabKind::MainSummary,
            column_headers: vec!["Response".into()],
            row_labels: vec!["Mean".into()],
            rows: vec![vec![ResultCell::Number { value, prefix: None, units: None }]],
            footnotes: vec![format!("Qualification {idx}: retained observations only")],
        });
    }
    doc.add_result_sheet(result).expect("add result");
    Session::from_document(doc)
}

fn word_xml(session: &mut Session) -> String {
    let out = ok_cmd(session, "export.docx", json!({ "result_sheet_ids": ["result"] }));
    let zip = ZipArchive::from_bytes(&artifact(&out)).expect("valid DOCX container");
    String::from_utf8(zip.get("word/document.xml").expect("main document").to_vec()).expect("UTF-8 document")
}

#[test]
fn export_fidelity_word_keeps_footnotes_by_their_result_tables() {
    let xml = word_xml(&mut results_with_footnotes());
    let tables: Vec<_> = xml.match_indices("<w:tbl>").map(|(index, _)| index).collect();
    assert_eq!(tables.len(), 3, "expected three result tables");
    for (idx, &table) in tables.iter().enumerate() {
        let end = tables.get(idx + 1).copied().unwrap_or(xml.len());
        let note = format!("Qualification {idx}: retained observations only");
        assert!(xml.get(table..end).expect("result table in XML").contains(&note), "Word dropped or moved {note:?}");
    }
}

#[test]
fn export_fidelity_word_retains_result_integer_and_fractional_digits() {
    let xml = word_xml(&mut results_with_footnotes());
    for v in ["12345.625", "-23456.125", "45678.9375"] {
        assert!(xml.contains(&format!(">{v}<")), "Word result lost digits of {v}");
    }
}

#[test]
fn export_fidelity_pending_results_warn_in_tabular_exports() {
    let source = results_with_footnotes();
    let mut doc = source.document().clone();
    let result = doc.result_sheet_mut(&SheetId::new("result")).expect("result sheet");
    result.provenance = ResultProvenance::Computed;
    result.status = ResultStatus::Dirty;
    let mut session = Session::from_document(doc);
    for (command, params) in [
        ("table.exportCsv", json!({ "sheet_id": "result" })),
        ("analysis.exportCsv", json!({ "sheet_id": "result" })),
        ("analysis.exportCsv", json!({ "sheet_id": "result", "delimiter": "\t", "tab_id": "tab-0" })),
        ("analysis.exportJson", json!({ "sheet_id": "result" })),
    ] {
        let out = ok_cmd(&mut session, command, params);
        assert!(
            out.warnings.iter().any(|message| message.contains("pending_result_sheet")),
            "{command} exported a pending result without its warning: {:?}",
            out.warnings
        );
    }
}

fn exclusion_source() -> (Session, Vec<Cell>) {
    let labels = ["control", "treatment, 1", "literal*", "naïve", "[excluded]:literal"];
    let samples: Vec<_> = labels
        .into_iter()
        .flat_map(|label| {
            let active = Cell::text(label);
            let mut excluded = active.clone();
            excluded.excluded = true;
            [active, excluded]
        })
        .collect();
    let anchors: Vec<_> = (0..samples.len()).map(|row| Cell::number((row + 1) as f64)).collect();
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(mv_sheet(
        "source",
        "Samples",
        &[],
        &[("Index", Some(VariableRole::Continuous), &anchors), ("Cohort", Some(VariableRole::Categorical), &samples)],
    ))
    .expect("add data");
    (Session::from_document(doc), samples)
}

#[test]
fn export_fidelity_marked_text_exclusions_survive_delimited_round_trip() {
    for delimiter in [",", "\t", ";"] {
        let (mut session, source) = exclusion_source();
        let exported = ok_cmd(&mut session, "table.exportCsv", json!({ "sheet_id": "source", "delimiter": delimiter }));
        ok_cmd(
            &mut session,
            "table.importCsv",
            json!({
                "sheet_id": "reopened", "archetype": "multiple_variables", "delimiter": delimiter,
                "has_header": true, "csv": exported.payload["csv"],
            }),
        );
        let reopened = &session.document().data_sheet(&SheetId::new("reopened")).expect("reopened sheet").archetype;
        for (row, expected) in source.iter().enumerate() {
            assert_eq!(reopened.data_cell(CellCoord::new(row, 1, 0)), Some(expected), "delimiter {delimiter:?}, row {row}: {expected:?}");
        }
    }
}

#[test]
fn export_fidelity_delimited_lossy_policies_disclose_exclusions_and_honor_header() {
    for mode in ["blank", "plain_value"] {
        for delimiter in [",", "\t", ";"] {
            for include_header in [false, true] {
                let (mut session, source) = exclusion_source();
                let exported = ok_cmd(
                    &mut session,
                    "table.exportCsv",
                    json!({
                        "sheet_id": "source", "delimiter": delimiter, "excluded_mode": mode, "include_column_titles": include_header
                    }),
                );
                assert_eq!(exported.payload["excluded_cells_count"], json!(5), "{mode}: loss count");
                assert!(exported.warnings.iter().any(|w| w.contains("excluded_flags_dropped") && w.contains("5 excluded") && w.contains(mode)));
                let csv = exported.payload["csv"].as_str().expect("inline CSV");
                assert_eq!(csv.lines().next().is_some_and(|line| line.ends_with("Cohort")), include_header, "{mode}: {csv}");
                let options = curvebook_format::CsvOptions { delimiter: delimiter.chars().next().unwrap(), ..curvebook_format::CsvOptions::csv() };
                let parsed = curvebook_format::parse_delimited_records(csv, &options).expect("delimited bytes parse");
                let written = &parsed[usize::from(include_header)..];
                assert_eq!(written.len(), source.len(), "{mode}: row count");
                for (row, (fields, expected)) in written.iter().zip(source).enumerate() {
                    let CellValue::Text(label) = expected.value else { panic!("fixture contains only text") };
                    let value = if expected.excluded && mode == "blank" { "" } else { &label };
                    assert_eq!(fields, &[(row + 1).to_string(), value.to_owned()], "{mode}, row {row}: raw delimited fields");
                }
            }
        }
    }
}

fn publication_layout() -> Session {
    let mut doc = ProjectDocument::default();
    let spec = LayoutSpec {
        width: 576.0,
        height: 432.0,
        unit: PhysicalUnit::Points,
        items: vec![LayoutItem::TextCallout {
            id: "callout".into(),
            markdown: "Dose response".into(),
            bounds_pt: RectPt::new(120.0, 170.0, 220.0, 60.0),
            font_size_pt: 14.0,
        }],
        ..LayoutSpec::default()
    };
    doc.add_layout_sheet(LayoutSheet::new("publication", "Publication", spec).expect("layout")).expect("add layout");
    Session::from_document(doc)
}

fn svg_dimensions(svg: &str) -> (f64, f64) {
    let root = curvebook_format::parse_xml(svg).expect("valid SVG XML");
    let points = |name| root.attr(name).expect("SVG dimension").strip_suffix("pt").expect("point units").parse().expect("point value");
    (points("width"), points("height"))
}

fn pdf_dimensions(bytes: &[u8]) -> (f64, f64) {
    let pdf = String::from_utf8_lossy(bytes);
    let bounds = pdf.split_once("/MediaBox").expect("PDF page box").1;
    let bounds = bounds.trim_start().strip_prefix('[').expect("page box array").split_once(']').expect("end of page box").0;
    let points: Vec<f64> = bounds.split_whitespace().map(|s| s.parse().expect("point value")).collect();
    (points[2] - points[0], points[3] - points[1])
}

#[test]
fn export_fidelity_publication_crop_dimensions_and_raster_metadata_match() {
    let mut session = publication_layout();
    let before = serde_json::to_value(session.document()).expect("source project");
    for width_mm in [50.0_f64, 89.0, 120.0] {
        let width_pt = width_mm / 25.4 * 72.0;
        for margin in [2, 6, 12] {
            let params = json!({
                "sheet_id": "publication", "crop_to_content": true, "crop_margin_pt": margin, "target_width_pt": width_pt,
            });
            let svg = ok_cmd(&mut session, "export.svg", params.clone());
            let svg = svg.payload["svg"].as_str().expect("inline SVG");
            assert!(svg.contains("Dose response"), "crop dropped callout text");
            let (svg_width, svg_height) = svg_dimensions(svg);
            let pdf = ok_cmd(&mut session, "export.pdf", params);
            let (pdf_width, pdf_height) = pdf_dimensions(&artifact(&pdf));
            assert!((svg_width - width_pt).abs() <= 0.001 && (pdf_width - width_pt).abs() <= 0.001, "physical width at {width_mm} mm");
            assert!((svg_height - pdf_height).abs() <= 0.001, "SVG and PDF crop height differ at {width_mm} mm, {margin} pt margin");

            let dpi = 144_u32;
            let width_px = (width_mm / 25.4 * f64::from(dpi)).round() as u32;
            let height_px = (f64::from(width_px) * svg_height / svg_width).round() as u32;
            for command in ["export.png", "export.tiff", "export.jpg"] {
                let out = ok_cmd(
                    &mut session,
                    command,
                    json!({
                        "sheet_id": "publication", "width_px": width_px, "dpi": dpi, "grayscale": true,
                        "crop_to_content": true, "crop_margin_pt": margin,
                    }),
                );
                let bytes = artifact(&out);
                let image = image::load_from_memory(&bytes).expect("reopen raster artifact");
                assert_eq!((image.width(), image.height()), (width_px, height_px), "{command}, {width_mm} mm, {margin} pt margin");
                match command {
                    "export.png" => {
                        let (_, _, x, y, unit) = super::export_interop_suite::parse_png_phys(&bytes).expect("pHYs metadata");
                        let ppm = (f64::from(dpi) / 0.0254).round() as u32;
                        assert_eq!((x, y, unit), (ppm, ppm, 1));
                        assert_eq!(image.color(), image::ColorType::L8, "monochrome PNG must have one channel");
                    }
                    "export.tiff" => super::export_interop_suite::verify_tiff_ifd_metadata(&bytes, dpi, 8).expect("TIFF resolution and compression"),
                    "export.jpg" => {
                        let density = (dpi as u16).to_be_bytes();
                        assert_eq!(bytes.get(6..11), Some(b"JFIF\0".as_slice()));
                        assert_eq!(bytes[13..18], [1, density[0], density[1], density[0], density[1]], "JPEG density");
                    }
                    _ => panic!("unexpected raster command {command}"),
                }
            }
        }
    }
    assert_eq!(serde_json::to_value(session.document()).expect("source project after exports"), before);
}

#[test]
fn export_fidelity_strict_word_permits_provenance_notice_but_refuses_stale_result() {
    let source = results_with_footnotes();
    for status in [ResultStatus::Imported, ResultStatus::ImportedStale] {
        let mut doc = source.document().clone();
        doc.result_sheet_mut(&SheetId::new("result")).expect("result sheet").status = status.clone();
        let mut session = Session::from_document(doc);
        let non_strict = ok_cmd(&mut session, "export.docx", json!({ "result_sheet_ids": ["result"] }));
        assert!(
            non_strict.warnings.iter().any(|message| message.contains("imported_result_provenance")),
            "the fixture must emit an import provenance notice"
        );
        let strict = session.execute("export.docx", json!({ "result_sheet_ids": ["result"], "strict": true }));
        if status == ResultStatus::Imported {
            assert!(strict.is_ok(), "strict DOCX refused a current imported result with a provenance notice: {strict:?}");
        } else {
            let error = strict.expect_err("strict DOCX must refuse stale data");
            assert_eq!(error.code, ErrorCode::Conflict);
            assert!(error.to_string().contains("imported_result_provenance"));
        }
    }
}

#[test]
fn export_fidelity_result_csv_header_toggle_preserves_all_data_rows() {
    for delimiter in [",", "\t", ";"] {
        let mut session = results_with_footnotes();
        let export = |session: &mut Session, include_column_titles| {
            let out = ok_cmd(
                session,
                "table.exportCsv",
                json!({ "sheet_id": "result", "delimiter": delimiter, "include_column_titles": include_column_titles }),
            );
            out.payload["csv"].as_str().expect("inline result CSV").to_owned()
        };
        let with_header = export(&mut session, true);
        let without_header = export(&mut session, false);
        let (header, rows) = with_header.split_once('\n').expect("header and data rows");
        assert!(header.starts_with("result_id"), "{header:?}");
        assert!(rows.contains("12345.625") && rows.contains("Qualification 2"), "source result rows and notes");
        assert!(
            without_header == rows,
            "result CSV with {delimiter:?} delimiter still starts with {:?} after disabling headers",
            without_header.lines().next()
        );
    }
}

#[test]
fn export_fidelity_svg_embedded_font_keeps_shaping_tables() {
    use curvebook_chart::{ChartScene, PointPt, PositionedText, ScenePrimitive, TextAnchor};
    use curvebook_palette::Rgba8;
    use curvebook_svg::{SvgExportOptions, render_svg_with_typography};
    use curvebook_text::{ExportTypography, parse_markup};

    let font = curvebook_testkit::sfnt::outlined_kern_and_tnum_sfnt();
    let typography = ExportTypography::from_export_faces(&[("ShapingFixture-Regular.ttf", &font)]).without_fallbacks();
    let options = SvgExportOptions { embed_fonts: true, outline_text: false, ..SvgExportOptions::default() };
    let mut scene = ChartScene::new("text", "Shaped text", 144.0, 72.0, None);
    scene.primitives.push(ScenePrimitive::Text(PositionedText {
        rich: parse_markup("AV1"),
        anchor_pt: PointPt::new(12.0, 30.0),
        anchor: TextAnchor::Start,
        font_size_pt: 12.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));

    let svg = render_svg_with_typography(&scene, &options, &typography, None).expect("SVG with editable embedded font");
    assert!(svg.contains("<text") && svg.contains("AV1"), "the embedded font must render editable text");
    let (_, uri) = svg.split_once("data:font/ttf;base64,").expect("embedded font data URI");
    let (encoded, _) = uri.split_once('"').expect("quoted embedded font data");
    let embedded = curvebook_platform::base64::decode(encoded).expect("decode embedded SFNT");
    let table_count = usize::from(u16::from_be_bytes(embedded[4..6].try_into().expect("SFNT table count")));
    let tables: Vec<&[u8]> = embedded[12..][..16 * table_count].chunks_exact(16).map(|record| &record[..4]).collect();
    for tag in [b"GPOS", b"GSUB"] {
        assert!(tables.contains(&tag.as_slice()), "SVG's embedded font dropped its {} shaping table", std::str::from_utf8(tag).unwrap());
    }
}
