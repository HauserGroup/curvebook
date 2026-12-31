use std::collections::{BTreeMap, BTreeSet};

use curvebook_format_core::{FormatError, ZipArchive};
use curvebook_format_xlsx::{
    DocxDocumentInput, DocxExportOptions, DocxItem, DocxTable, DocxTextRun, OoxmlFigure, OoxmlFigureImage, PptxExportOptions, PptxSlide,
    PptxSlideSize, export_docx_bytes, export_pptx_bytes,
};
use proptest::prelude::*;
use quick_xml::Reader;
use quick_xml::events::Event;

const SAMPLE_PNG: &[u8] = b"\x89PNG\r\n\x1a\nfake-png-bytes";
const SAMPLE_SVG: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"100\" height=\"100\"/>";
const SAMPLE_EMF: &[u8] = b"\x01\x00\x00\x00fake-emf-bytes";

fn sample_figure(name: &str, width_pt: f64, height_pt: f64, image: OoxmlFigureImage) -> OoxmlFigure {
    OoxmlFigure { name: name.to_owned(), description: None, width_pt, height_pt, image }
}

fn png_svg_image() -> OoxmlFigureImage {
    OoxmlFigureImage::PngWithSvg { png_bytes: SAMPLE_PNG.to_vec(), svg_bytes: SAMPLE_SVG.to_vec() }
}

/// Parse an XML buffer strictly with `quick-xml` to verify well-formedness.
fn assert_well_formed_xml(part_name: &str, bytes: &[u8]) {
    let mut reader = Reader::from_reader(bytes);
    reader.config_mut().check_end_names = true;
    let mut buf = Vec::new();
    let mut depth: usize = 0;
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(_)) => depth += 1,
            Ok(Event::End(_)) => {
                assert!(depth > 0, "unexpected closing tag in `{part_name}`");
                depth -= 1;
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(err) => panic!("XML well-formedness error in `{part_name}`: {err}"),
        }
        buf.clear();
    }
    assert_eq!(depth, 0, "unclosed XML elements in `{part_name}`");
}

/// Resolve an OPC relationship target relative to the owning `.rels` part path.
fn resolve_rel_target(rels_path: &str, target: &str) -> String {
    if let Some(stripped) = target.strip_prefix('/') {
        return stripped.to_owned();
    }
    // `_rels/.rels` -> base is root (`""`)
    // `ppt/_rels/presentation.xml.rels` -> base is `ppt`
    // `ppt/slides/_rels/slide1.xml.rels` -> base is `ppt/slides`
    let base = rels_path.rsplit_once("/_rels/").map_or("", |(dir, _)| dir);
    let mut segments: Vec<&str> = if base.is_empty() { Vec::new() } else { base.split('/').collect() };
    for seg in target.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                assert!(segments.pop().is_some(), "relationship target `{target}` escapes root from `{rels_path}`");
            }
            other => segments.push(other),
        }
    }
    segments.join("/")
}

/// Verify universal OPC invariants on any generated `.pptx` or `.docx` byte buffer:
/// 1. Opens cleanly with `ZipArchive::from_bytes`.
/// 2. Every `.xml` and `.rels` entry is well-formed XML 1.0.
/// 3. `[Content_Types].xml` covers every non-`[Content_Types].xml` part.
/// 4. Every `.rels` file has unique `Id`s and every `Target` resolves to an existing ZIP entry.
fn verify_opc_package(bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let archive = ZipArchive::from_bytes(bytes).expect("ZIP archive should open cleanly");
    let mut entries = BTreeMap::new();
    for (path, data) in archive.iter() {
        entries.insert(path.to_owned(), data.to_vec());
    }

    assert!(entries.contains_key("[Content_Types].xml"), "missing [Content_Types].xml");
    assert!(entries.contains_key("_rels/.rels"), "missing _rels/.rels");
    assert!(entries.contains_key("docProps/core.xml"), "missing docProps/core.xml");
    assert!(entries.contains_key("docProps/app.xml"), "missing docProps/app.xml");

    for (path, data) in &entries {
        if path.ends_with(".xml") || path.ends_with(".rels") {
            assert_well_formed_xml(path, data);
        }
    }

    // Parse [Content_Types].xml and verify every part is covered.
    let mut defaults = BTreeSet::new();
    let mut overrides = BTreeSet::new();
    {
        let mut reader = Reader::from_reader(entries["[Content_Types].xml"].as_slice());
        let mut buf = Vec::new();
        loop {
            match reader.read_event_into(&mut buf).unwrap() {
                Event::Empty(e) | Event::Start(e) => match e.name().as_ref() {
                    "Default" => {
                        for attr in e.attributes().flatten() {
                            if attr.key.as_ref() == "Extension" {
                                defaults.insert(attr.value.into_owned().to_ascii_lowercase());
                            }
                        }
                    }
                    "Override" => {
                        for attr in e.attributes().flatten() {
                            if attr.key.as_ref() == "PartName" {
                                overrides.insert(attr.value.into_owned());
                            }
                        }
                    }
                    _ => {}
                },
                Event::Eof => break,
                _ => {}
            }
            buf.clear();
        }
    }

    for path in entries.keys() {
        if path == "[Content_Types].xml" {
            continue;
        }
        let part_name = format!("/{path}");
        let ext = path.rsplit_once('.').map_or("", |(_, e)| e).to_ascii_lowercase();
        assert!(overrides.contains(&part_name) || defaults.contains(&ext), "part `{path}` is not covered by [Content_Types].xml");
    }

    // Verify every .rels file has unique IDs and valid targets.
    for (path, data) in &entries {
        if !path.ends_with(".rels") {
            continue;
        }
        let mut seen_ids = BTreeSet::new();
        let mut reader = Reader::from_reader(data.as_slice());
        let mut buf = Vec::new();
        loop {
            match reader.read_event_into(&mut buf).unwrap() {
                Event::Empty(e) | Event::Start(e) if e.name().as_ref() == "Relationship" => {
                    let mut id = String::new();
                    let mut target = String::new();
                    let mut rel_type = String::new();
                    for attr in e.attributes().flatten() {
                        match attr.key.as_ref() {
                            "Id" => id = attr.value.into_owned(),
                            "Target" => target = attr.value.into_owned(),
                            "Type" => rel_type = attr.value.into_owned(),
                            _ => {}
                        }
                    }
                    assert!(!id.is_empty(), "empty Relationship Id in `{path}`");
                    assert!(!rel_type.is_empty(), "empty Relationship Type in `{path}`");
                    assert!(seen_ids.insert(id.clone()), "duplicate Relationship Id `{id}` in `{path}`");
                    let resolved = resolve_rel_target(path, &target);
                    assert!(entries.contains_key(&resolved), "broken relationship in `{path}`: target `{target}` resolved to missing `{resolved}`");
                }
                Event::Eof => break,
                _ => {}
            }
            buf.clear();
        }
    }

    entries
}

fn collect_attr_u32s(xml_bytes: &[u8], tag_name: &str, attr_name: &str) -> Vec<u32> {
    let mut out = Vec::new();
    let mut reader = Reader::from_reader(xml_bytes);
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf).unwrap() {
            Event::Empty(e) | Event::Start(e) if e.name().as_ref() == tag_name => {
                for attr in e.attributes().flatten() {
                    if attr.key.as_ref() == attr_name {
                        let s = attr.value.into_owned();
                        out.push(s.parse::<u32>().expect("ID attribute should be a u32"));
                    }
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    out
}

#[test]
fn pptx_export_valid_package_all_modes_and_determinism() {
    let slides = vec![
        PptxSlide { title: Some(String::from("Dose-Response IC50 & <Hill>")), figure: sample_figure("Dose-Response", 432.0, 288.0, png_svg_image()) },
        PptxSlide { title: None, figure: sample_figure("Survival Curve", 360.0, 360.0, OoxmlFigureImage::Emf { emf_bytes: SAMPLE_EMF.to_vec() }) },
        PptxSlide {
            title: Some(String::from("Raster Snapshot")),
            figure: sample_figure("Raster", 500.0, 300.0, OoxmlFigureImage::PngOnly { png_bytes: SAMPLE_PNG.to_vec() }),
        },
    ];
    let opts = PptxExportOptions {
        slide_size: PptxSlideSize::Widescreen16x9,
        title: Some(String::from("Lab Meeting Deck")),
        ..PptxExportOptions::default()
    };

    let bytes1 = export_pptx_bytes(&slides, &opts).unwrap();
    let bytes2 = export_pptx_bytes(&slides, &opts).unwrap();
    assert_eq!(bytes1, bytes2, "PPTX output must be byte-identical across runs");

    let entries = verify_opc_package(&bytes1);
    for required in [
        "ppt/presentation.xml",
        "ppt/_rels/presentation.xml.rels",
        "ppt/slideMasters/slideMaster1.xml",
        "ppt/slideMasters/_rels/slideMaster1.xml.rels",
        "ppt/slideLayouts/slideLayout1.xml",
        "ppt/slideLayouts/_rels/slideLayout1.xml.rels",
        "ppt/theme/theme1.xml",
        "ppt/presProps.xml",
        "ppt/viewProps.xml",
        "ppt/tableStyles.xml",
        "ppt/slides/slide1.xml",
        "ppt/slides/_rels/slide1.xml.rels",
        "ppt/slides/slide2.xml",
        "ppt/slides/_rels/slide2.xml.rels",
        "ppt/slides/slide3.xml",
        "ppt/slides/_rels/slide3.xml.rels",
    ] {
        assert!(entries.contains_key(required), "missing required PPTX part `{required}`");
    }

    // Verify unique sldId >= 256.
    let sld_ids = collect_attr_u32s(&entries["ppt/presentation.xml"], "p:sldId", "id");
    assert_eq!(sld_ids, vec![256, 257, 258]);

    // Verify 16:9 dimensions.
    let pres_str = std::str::from_utf8(&entries["ppt/presentation.xml"]).unwrap();
    assert!(pres_str.contains(r#"cx="12192000" cy="6858000""#));

    // Verify theme contains all three required schemes.
    let theme_str = std::str::from_utf8(&entries["ppt/theme/theme1.xml"]).unwrap();
    assert!(theme_str.contains("<a:clrScheme"));
    assert!(theme_str.contains("<a:fontScheme"));
    assert!(theme_str.contains("<a:fmtScheme"));

    // Verify slide 1 has unique positive cNvPr IDs and asvg:svgBlip extension.
    let slide1_ids = collect_attr_u32s(&entries["ppt/slides/slide1.xml"], "p:cNvPr", "id");
    let slide1_unique: BTreeSet<u32> = slide1_ids.iter().copied().collect();
    assert_eq!(slide1_ids.len(), slide1_unique.len());
    assert!(slide1_ids.iter().all(|&id| id >= 1));
    assert_eq!(slide1_ids.len(), 3, "group + title + picture");

    let slide1_str = std::str::from_utf8(&entries["ppt/slides/slide1.xml"]).unwrap();
    assert!(slide1_str.contains("{96DAC541-7B7A-43D3-8B79-37D633B846F1}"));
    assert!(slide1_str.contains("http://schemas.microsoft.com/office/drawing/2016/SVG/main"));
    assert!(slide1_str.contains("Dose-Response IC50 &amp; &lt;Hill&gt;"));

    // Verify 4:3 slide size option.
    let opts_4x3 = PptxExportOptions { slide_size: PptxSlideSize::Standard4x3, ..PptxExportOptions::default() };
    let bytes_4x3 = export_pptx_bytes(&slides[..1], &opts_4x3).unwrap();
    let entries_4x3 = verify_opc_package(&bytes_4x3);
    let pres_4x3 = std::str::from_utf8(&entries_4x3["ppt/presentation.xml"]).unwrap();
    assert!(pres_4x3.contains(r#"cx="9144000" cy="6858000" type="screen4x3""#));
}

#[test]
fn docx_export_valid_package_figures_tables_methods_and_determinism() {
    let input = DocxDocumentInput {
        title: Some(String::from("Experiment 42 Manuscript Export")),
        items: vec![
            DocxItem::Figure {
                caption: Some(String::from("Inhibition curve (n = 6).")),
                // Wide 12 in x 8 in figure -> clamped down to 6.5 in width (5943600 x 3962400 EMU).
                figure: sample_figure("Inhibition", 864.0, 576.0, png_svg_image()),
            },
            DocxItem::Figure {
                caption: None,
                // Small 3 in x 2 in figure -> keeps native 2743200 x 1828800 EMU.
                figure: sample_figure("Bar Summary", 216.0, 144.0, OoxmlFigureImage::PngOnly { png_bytes: SAMPLE_PNG.to_vec() }),
            },
            DocxItem::ResultTable {
                title: String::from("Unpaired t test"),
                tabs: vec![DocxTable {
                    subtitle: Some(String::from("Summary")),
                    headers: vec![String::from("Metric"), String::from("Value")],
                    rows: vec![vec![String::from("P value"), String::from("0.0012")], vec![String::from("Mean diff"), String::from("4.50 ± 0.82")]],
                }],
            },
            DocxItem::Heading { level: 2, text: String::from("Statistical Methods") },
            DocxItem::Paragraph {
                runs: vec![
                    DocxTextRun::Plain(String::from("Data were analyzed with ")),
                    DocxTextRun::Bold(String::from("Welch's t-test")),
                    DocxTextRun::Plain(String::from(" at ")),
                    DocxTextRun::Italic(String::from("alpha")),
                    DocxTextRun::Plain(String::from(" = ")),
                    DocxTextRun::Code(String::from("0.05")),
                    DocxTextRun::Plain(String::from(".")),
                ],
            },
            DocxItem::BulletList {
                items: vec![
                    vec![DocxTextRun::Plain(String::from("Two-tailed p-value reported."))],
                    vec![DocxTextRun::Plain(String::from("No outliers excluded."))],
                ],
            },
        ],
    };

    let opts = DocxExportOptions::default();
    let bytes1 = export_docx_bytes(&input, &opts).unwrap();
    let bytes2 = export_docx_bytes(&input, &opts).unwrap();
    assert_eq!(bytes1, bytes2, "DOCX output must be byte-identical across runs");

    let entries = verify_opc_package(&bytes1);
    for required in ["word/document.xml", "word/_rels/document.xml.rels", "word/styles.xml"] {
        assert!(entries.contains_key(required), "missing required DOCX part `{required}`");
    }

    let doc_xml = &entries["word/document.xml"];
    let doc_pr_ids = collect_attr_u32s(doc_xml, "wp:docPr", "id");
    assert_eq!(doc_pr_ids, vec![1, 2], "wp:docPr IDs must be strictly unique and positive across document");

    let doc_str = std::str::from_utf8(doc_xml).unwrap();
    assert!(doc_str.contains("Figure 1."));
    assert!(doc_str.contains("Figure 2."));
    assert!(doc_str.contains(r#"cx="5943600" cy="3962400""#), "oversized figure should clamp to 6.5 in width");
    assert!(doc_str.contains(r#"cx="2743200" cy="1828800""#), "small figure should keep native size");
    assert!(doc_str.contains("{96DAC541-7B7A-43D3-8B79-37D633B846F1}"));
    assert!(doc_str.contains(r#"<w:tblW w:w="9360" w:type="dxa"/>"#));
    assert!(doc_str.contains(r#"<w:tblLayout w:type="fixed"/>"#));
    assert!(doc_str.contains("<w:tblGrid><w:gridCol "));
    assert!(doc_str.contains("<w:tblHeader/>"));
    assert!(doc_str.contains("<w:cantSplit/>"));

    // Verify gridCol widths sum to exactly 9360 dxa and every <w:tc> has <w:tcW>.
    let grid_widths = collect_attr_u32s(doc_xml, "w:gridCol", "w:w");
    assert_eq!(grid_widths.len(), 2);
    assert_eq!(grid_widths.iter().sum::<u32>(), 9_360);
    let tc_widths = collect_attr_u32s(doc_xml, "w:tcW", "w:w");
    assert_eq!(tc_widths.len(), 6, "3 rows x 2 cols must each emit <w:tcW>");
    assert!(doc_str.contains(r#"<w:jc w:val="right"/>"#), "numeric column should be right-aligned");
    assert!(doc_str.contains(r#"<w:sz w:val="18"/>"#), "5-or-fewer-column table should use 9pt cell font");

    // Verify CT_TcPrInner sequence order on header cell: w:tcW -> w:tcBorders -> w:shd -> w:vAlign.
    let first_tc_pr = doc_str.find("<w:tcPr>").unwrap();
    let first_tc_pr_end = first_tc_pr + doc_str.get(first_tc_pr..).unwrap().find("</w:tcPr>").unwrap();
    let hdr_tc_pr = doc_str.get(first_tc_pr..first_tc_pr_end).unwrap();
    let tc_w_pos = hdr_tc_pr.find("<w:tcW ").unwrap();
    let tc_borders_pos = hdr_tc_pr.find("<w:tcBorders>").unwrap();
    let tc_shd_pos = hdr_tc_pr.find("<w:shd ").unwrap();
    let tc_valign_pos = hdr_tc_pr.find("<w:vAlign ").unwrap();
    assert!(tc_w_pos < tc_borders_pos && tc_borders_pos < tc_shd_pos && tc_shd_pos < tc_valign_pos);

    // Verify wml.xsd xsd:sequence ordering for CT_TblPrBase, CT_TblBorders, CT_TblCellMar, and CT_PPrBase.
    let tbl_w_pos = doc_str.find("<w:tblW ").unwrap();
    let tbl_borders_pos = doc_str.find("<w:tblBorders>").unwrap();
    let tbl_layout_pos = doc_str.find("<w:tblLayout ").unwrap();
    let tbl_cell_mar_pos = doc_str.find("<w:tblCellMar>").unwrap();
    let tbl_grid_pos = doc_str.find("<w:tblGrid>").unwrap();
    assert!(tbl_w_pos < tbl_borders_pos && tbl_borders_pos < tbl_layout_pos && tbl_layout_pos < tbl_cell_mar_pos);
    assert!(tbl_cell_mar_pos < tbl_grid_pos);

    let borders_slice = doc_str.get(tbl_borders_pos..tbl_layout_pos).unwrap();
    let b_top = borders_slice.find("<w:top ").unwrap();
    let b_left = borders_slice.find("<w:left ").unwrap();
    let b_bottom = borders_slice.find("<w:bottom ").unwrap();
    let b_right = borders_slice.find("<w:right ").unwrap();
    let b_in_h = borders_slice.find("<w:insideH ").unwrap();
    let b_in_v = borders_slice.find("<w:insideV ").unwrap();
    assert!(b_top < b_left && b_left < b_bottom && b_bottom < b_right && b_right < b_in_h && b_in_h < b_in_v);

    let mar_slice = doc_str.get(tbl_cell_mar_pos..tbl_grid_pos).unwrap();
    let m_top = mar_slice.find("<w:top ").unwrap();
    let m_left = mar_slice.find("<w:left ").unwrap();
    let m_bottom = mar_slice.find("<w:bottom ").unwrap();
    let m_right = mar_slice.find("<w:right ").unwrap();
    assert!(m_top < m_left && m_left < m_bottom && m_bottom < m_right);

    let styles_str = std::str::from_utf8(&entries["word/styles.xml"]).unwrap();
    let h1_pos = styles_str.find(r#"w:styleId="Heading1""#).unwrap();
    let h1_slice = styles_str.get(h1_pos..).unwrap();
    let keep_next_pos = h1_slice.find("<w:keepNext/>").unwrap();
    let spacing_pos = h1_slice.find("<w:spacing ").unwrap();
    assert!(keep_next_pos < spacing_pos, "w:keepNext must precede w:spacing in CT_PPrBase");
}

#[test]
fn docx_wide_table_fixed_layout_proportional_widths_and_compact_font() {
    let wide_input = DocxDocumentInput {
        title: None,
        items: vec![DocxItem::ResultTable {
            title: String::from("Multiple Comparisons"),
            tabs: vec![DocxTable {
                subtitle: None,
                headers: vec![
                    String::new(),
                    String::from("Mean Diff."),
                    String::from("SE of Diff."),
                    String::from("Statistic"),
                    String::from("df"),
                    String::from("95% CI"),
                    String::from("Adjusted P Value"),
                    String::from("Summary"),
                ],
                rows: vec![vec![
                    String::from("Vehicle vs. Compound A (1 uM)"),
                    String::from("48.93"),
                    String::from("1.121"),
                    String::from("43.64"),
                    String::from("15"),
                    String::from("[46.15, 51.72]"),
                    String::from("< 0.0001 (****)"),
                    String::from("****"),
                ]],
            }],
        }],
    };
    let wide_bytes = export_docx_bytes(&wide_input, &DocxExportOptions::default()).unwrap();
    let wide_entries = verify_opc_package(&wide_bytes);
    let wide_xml = &wide_entries["word/document.xml"];
    let wide_widths = collect_attr_u32s(wide_xml, "w:gridCol", "w:w");
    assert_eq!(wide_widths.len(), 8);
    assert_eq!(wide_widths.iter().sum::<u32>(), 9_360);
    assert!(wide_widths.iter().all(|&w| w >= 720), "every column should meet 720 dxa floor: {wide_widths:?}");
    assert!(wide_widths[0] > wide_widths[4], "label column should be wider than short df column: {wide_widths:?}");
    let wide_str = std::str::from_utf8(wide_xml).unwrap();
    assert!(wide_str.contains(r#"<w:tblLayout w:type="fixed"/>"#));
    assert!(wide_str.contains(r#"<w:sz w:val="16"/>"#), "6+ column table should use compact 8pt cell font");
}

#[test]
fn ooxml_rejects_empty_invalid_and_oversized_inputs() {
    let empty_pptx = export_pptx_bytes(&[], &PptxExportOptions::default());
    assert!(matches!(empty_pptx, Err(FormatError::ExportRefused { .. })));

    let empty_docx = export_docx_bytes(&DocxDocumentInput { title: None, items: Vec::new() }, &DocxExportOptions::default());
    assert!(matches!(empty_docx, Err(FormatError::ExportRefused { .. })));

    let nan_slide = PptxSlide { title: None, figure: sample_figure("Bad", f64::NAN, 100.0, png_svg_image()) };
    assert!(matches!(export_pptx_bytes(&[nan_slide], &PptxExportOptions::default()), Err(FormatError::NonFiniteFloat { .. })));

    let zero_slide = PptxSlide { title: None, figure: sample_figure("Zero", 0.0, 100.0, png_svg_image()) };
    assert!(matches!(export_pptx_bytes(&[zero_slide], &PptxExportOptions::default()), Err(FormatError::ExportRefused { .. })));

    let empty_png_slide =
        PptxSlide { title: None, figure: sample_figure("Empty", 100.0, 100.0, OoxmlFigureImage::PngOnly { png_bytes: Vec::new() }) };
    assert!(matches!(export_pptx_bytes(&[empty_png_slide], &PptxExportOptions::default()), Err(FormatError::ExportRefused { .. })));

    let valid_slide = PptxSlide { title: Some(String::from("Tight Budget")), figure: sample_figure("Fig", 200.0, 150.0, png_svg_image()) };
    let tight_opts = PptxExportOptions { max_output_bytes: 512, ..PptxExportOptions::default() };
    assert!(matches!(export_pptx_bytes(&[valid_slide], &tight_opts), Err(FormatError::ExportRefused { .. })));

    let tight_docx = DocxExportOptions { max_output_bytes: 256, ..DocxExportOptions::default() };
    let doc_input =
        DocxDocumentInput { title: Some(String::from("Tight")), items: vec![DocxItem::Heading { level: 1, text: String::from("Intro") }] };
    assert!(matches!(export_docx_bytes(&doc_input, &tight_docx), Err(FormatError::ExportRefused { .. })));

    // CB-264: tables exceeding CONTENT_WIDTH_TWIPS (9,360) columns must fail cleanly with ExportRefused instead of hanging.
    let too_wide_docx = DocxDocumentInput {
        title: None,
        items: vec![DocxItem::ResultTable {
            title: String::from("Too Wide"),
            tabs: vec![DocxTable { subtitle: None, headers: vec![String::from("c"); 9_361], rows: Vec::new() }],
        }],
    };
    let wide_err = export_docx_bytes(&too_wide_docx, &DocxExportOptions::default()).unwrap_err();
    assert!(
        matches!(wide_err, FormatError::ExportRefused { ref reason } if reason.contains("9361") && reason.contains("9360")),
        "expected ExportRefused for 9,361-column DOCX table, got {wide_err:?}"
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn prop_hostile_strings_produce_valid_pptx_and_docx(
        title in "[\\x00-\\x7f\\u{00a0}-\\u{024f}\\u{03b1}-\\u{03c9}\\u{4e00}-\\u{4e20}&<>\"'\\]]{0,48}",
        cell in "[\\x00-\\x7f\\u{03b1}-\\u{03c9}&<>\"'\\]]{0,48}",
    ) {
        let slide = PptxSlide {
            title: Some(title.clone()),
            figure: sample_figure(&title, 300.0, 200.0, png_svg_image()),
        };
        let pptx_bytes = export_pptx_bytes(&[slide], &PptxExportOptions {
            title: Some(title.clone()),
            ..PptxExportOptions::default()
        }).unwrap();
        let _ = verify_opc_package(&pptx_bytes);

        let doc_input = DocxDocumentInput {
            title: Some(title.clone()),
            items: vec![
                DocxItem::Figure {
                    caption: Some(cell.clone()),
                    figure: sample_figure(&title, 300.0, 200.0, png_svg_image()),
                },
                DocxItem::ResultTable {
                    title: title.clone(),
                    tabs: vec![DocxTable {
                        subtitle: Some(cell.clone()),
                        headers: vec![title.clone(), cell.clone()],
                        rows: vec![vec![cell.clone(), title.clone()]],
                    }],
                },
                DocxItem::Heading { level: 2, text: title.clone() },
                DocxItem::Paragraph {
                    runs: vec![
                        DocxTextRun::Plain(title.clone()),
                        DocxTextRun::Bold(cell.clone()),
                        DocxTextRun::Italic(title.clone()),
                        DocxTextRun::Code(cell.clone()),
                    ],
                },
                DocxItem::BulletList { items: vec![vec![DocxTextRun::Plain(cell)]] },
            ],
        };
        let docx_bytes = export_docx_bytes(&doc_input, &DocxExportOptions::default()).unwrap();
        let _ = verify_opc_package(&docx_bytes);
    }
}

#[test]
fn docx_export_emits_br_and_tab_for_newlines_and_tabs_in_runs_and_cells() {
    let doc_input = DocxDocumentInput {
        title: None,
        items: vec![
            DocxItem::Paragraph { runs: vec![DocxTextRun::Plain(String::from("line1\nline2\r\nline3\tcol2"))] },
            DocxItem::ResultTable {
                title: String::from("Table"),
                tabs: vec![DocxTable {
                    subtitle: None,
                    headers: vec![String::from("H1\nSub")],
                    rows: vec![vec![String::from("val1\tval2\r\nval3")]],
                }],
            },
        ],
    };
    let docx_bytes = export_docx_bytes(&doc_input, &DocxExportOptions::default()).unwrap();
    let entries = verify_opc_package(&docx_bytes);
    let doc_xml = std::str::from_utf8(entries.get("word/document.xml").expect("word/document.xml")).unwrap();
    assert!(doc_xml.contains("<w:t xml:space=\"preserve\">line1</w:t><w:br/><w:t xml:space=\"preserve\">line2</w:t><w:br/><w:t xml:space=\"preserve\">line3</w:t><w:tab/><w:t xml:space=\"preserve\">col2</w:t>"), "document.xml: {doc_xml}");
    assert!(doc_xml.contains("<w:t xml:space=\"preserve\">H1</w:t><w:br/><w:t xml:space=\"preserve\">Sub</w:t>"), "document.xml: {doc_xml}");
    assert!(
        doc_xml.contains(
            "<w:t xml:space=\"preserve\">val1</w:t><w:tab/><w:t xml:space=\"preserve\">val2</w:t><w:br/><w:t xml:space=\"preserve\">val3</w:t>"
        ),
        "document.xml: {doc_xml}"
    );
}

#[test]
fn docx_export_splits_tables_wider_than_63_columns_into_word_valid_chunks() {
    let headers: Vec<String> = (0..80).map(|i| if i == 0 { String::from("Var") } else { format!("C{i}") }).collect();
    let row: Vec<String> = (0..80).map(|i| if i == 0 { String::from("Row1") } else { format!("{i}") }).collect();
    let doc_input = DocxDocumentInput {
        title: Some(String::from("Wide Matrix")),
        items: vec![DocxItem::ResultTable { title: String::from("Correlation"), tabs: vec![DocxTable { subtitle: None, headers, rows: vec![row] }] }],
    };
    let bytes = export_docx_bytes(&doc_input, &DocxExportOptions::default()).unwrap();
    let entries = verify_opc_package(&bytes);
    let doc_xml = std::str::from_utf8(entries.get("word/document.xml").expect("word/document.xml")).unwrap();
    let tbl_grids: Vec<&str> = doc_xml.split("<w:tblGrid>").skip(1).collect();
    assert_eq!(tbl_grids.len(), 2, "80-column table must split into 2 <=63-column tables");
    for (idx, part) in tbl_grids.iter().enumerate() {
        let (grid_xml, _) = part.split_once("</w:tblGrid>").expect("closing tblGrid");
        let grid_cols = grid_xml.matches("<w:gridCol ").count();
        assert!(grid_cols <= 63, "chunk {idx} has {grid_cols} columns > Word's 63-column limit");
    }
    assert!(doc_xml.contains("Columns 1–63 of 80"));
    assert!(doc_xml.contains("Columns 64–80 of 80"));
    // Row label column 0 ("Row1") must repeat on the second chunk.
    assert_eq!(doc_xml.matches(">Row1<").count(), 2);
}
