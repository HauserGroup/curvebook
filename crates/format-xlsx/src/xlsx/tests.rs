use curvebook_doc::TableArchetype;

use super::merge::{collect_overlapping_merge_anchors, expand_merged_cells_with_sparse_limit, find_fast_merge_cells_slice};
use super::styles::XlsxStyles;
use super::worksheet::{WorksheetParseConfig, WorksheetParser, excel_col_label, parse_worksheet_xml};
use super::*;
use curvebook_format_core::zip::ZipWriter;

fn build_xlsx_zip(entries: &[(&str, &str)]) -> Vec<u8> {
    let mut zw = ZipWriter::new();
    for (path, body) in entries {
        zw.add_file(path, body.as_bytes().to_vec()).expect("add zip entry");
    }
    zw.finish().expect("finish zip")
}

#[test]
fn parses_all_xlsx_cell_types_sparse_coords_and_rich_strings() {
    let rels_root = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>
</Relationships>"#;
    let workbook = r#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheets>
<sheet name="Assay Data" sheetId="1" r:id="rId1"/>
<sheet name="Summary" sheetId="2" r:id="rId2"/>
  </sheets>
</workbook>"#;
    let wb_rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
  <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="/xl/worksheets/sheet2.xml"/>
  <Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings" Target="sharedStrings.xml"/>
</Relationships>"#;
    let shared = r#"<?xml version="1.0" encoding="UTF-8"?>
<sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" count="4" uniqueCount="4">
  <si><t>Dose</t></si>
  <si><r><t xml:space="preserve">Response </t></r><r><rPr><b/></rPr><t>A</t></r><rPh><t>IGNORED</t></rPh></si>
  <si><t>Condition</t></si>
  <si><t>Ctrl</t></si>
</sst>"#;
    let sheet1 = r#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <sheetData>
<row r="1">
  <c r="A1" t="s"><v>0</v></c>
  <c r="B1" t="s"><v>1</v></c>
  <c r="C1" t="inlineStr"><is><t>Flag</t></is></c>
  <c r="D1" t="s"><v>2</v></c>
</row>
<row r="2">
  <c r="A2"><v>0.125</v></c>
  <c r="B2"><f>A2*10</f><v>1.25</v></c>
  <c r="C2" t="b"><v>1</v></c>
  <c r="D2" t="str"><f>"Tag"&amp;A2</f><v>Tag0.125</v></c>
</row>
<row r="5">
  <c r="A5" t="s"><v>3</v></c>
  <c r="B5" t="e"><v>#DIV/0!</v></c>
  <c r="C5"><v>99.5</v></c>
  <c r="D5" t="b"><v>0</v></c>
</row>
<row r="1048576">
  <c r="A1048576" s="1"/>
</row>
  </sheetData>
</worksheet>"#;
    let sheet2 = r#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <sheetData>
<row r="1"><c r="A1" t="inlineStr"><is><t>X</t></is></c><c r="B1" t="inlineStr"><is><t>Y</t></is></c></row>
<row r="2"><c r="A2"><v>1</v></c><c r="B2"><v>2</v></c></row>
  </sheetData>
</worksheet>"#;

    let bytes = build_xlsx_zip(&[
        ("_rels/.rels", rels_root),
        ("xl/workbook.xml", workbook),
        ("xl/_rels/workbook.xml.rels", wb_rels),
        ("xl/sharedStrings.xml", shared),
        ("xl/worksheets/sheet1.xml", sheet1),
        ("xl/worksheets/sheet2.xml", sheet2),
    ]);

    let listed = list_xlsx_sheets(&bytes).expect("list sheets");
    assert_eq!(listed.len(), 2);
    assert_eq!(listed.first().map(|s| s.name.as_str()), Some("Assay Data"));
    assert_eq!(listed.get(1).map(|s| s.name.as_str()), Some("Summary"));

    let report = import_xlsx_bytes(&bytes).expect("import all sheets");
    assert_eq!(report.document.data_sheets.len(), 2);
    assert!(report.warnings.iter().any(|w| w.message.contains("formula cell(s)")));
    assert!(report.warnings.iter().any(|w| w.message.contains("#DIV/0!")));

    let s1 = report.document.data_sheets.first().expect("sheet 1");
    assert_eq!(s1.title, "Assay Data");
    let TableArchetype::MultipleVariables(mv) = &s1.archetype else {
        panic!("expected MultipleVariables due to mixed text/bool columns, got {:?}", s1.archetype);
    };
    assert_eq!(mv.variables.len(), 4);
    assert_eq!(mv.variables.first().map(|v| v.title.as_str()), Some("Dose"));
    assert_eq!(mv.variables.get(1).map(|v| v.title.as_str()), Some("Response A"));
    assert_eq!(mv.variables.get(2).map(|v| v.title.as_str()), Some("Flag"));
    assert_eq!(mv.variables.get(3).map(|v| v.title.as_str()), Some("Condition"));
    // Row 5 in Excel -> index 4 total -> data row 3 (rows 1 and 2 skipped as sparse empty!)
    assert_eq!(mv.variables.first().and_then(|v| v.cells.first()), Some(&Cell::number(0.125)));
    assert_eq!(mv.variables.first().and_then(|v| v.cells.get(1)), Some(&Cell::empty()));
    assert_eq!(mv.variables.first().and_then(|v| v.cells.get(2)), Some(&Cell::empty()));
    assert_eq!(mv.variables.first().and_then(|v| v.cells.get(3)), Some(&Cell::text("Ctrl")));
    assert_eq!(mv.variables.get(1).and_then(|v| v.cells.first()), Some(&Cell::number(1.25)));
    assert_eq!(mv.variables.get(1).and_then(|v| v.cells.get(3)), Some(&Cell::text("#DIV/0!")));
    assert_eq!(mv.variables.get(2).and_then(|v| v.cells.first()), Some(&Cell::text("TRUE")));
    assert_eq!(mv.variables.get(2).and_then(|v| v.cells.get(3)), Some(&Cell::number(99.5)));
    assert_eq!(mv.variables.get(3).and_then(|v| v.cells.first()), Some(&Cell::text("Tag0.125")));
    assert_eq!(mv.variables.get(3).and_then(|v| v.cells.get(3)), Some(&Cell::text("FALSE")));

    // Single-sheet selection by name + by index
    let by_name = import_xlsx_bytes_with_options(
        &bytes,
        &XlsxImportOptions { sheet_names: Some(vec![String::from("Summary")]), ..XlsxImportOptions::default() },
    )
    .expect("import by sheet name");
    assert_eq!(by_name.document.data_sheets.len(), 1);
    assert_eq!(by_name.document.data_sheets.first().map(|s| s.title.as_str()), Some("Summary"));
}

#[test]
fn merged_multi_row_headers_and_security_guards() {
    let workbook = r#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheets><sheet name="Merged" sheetId="1" r:id="rId1"/></sheets>
</workbook>"#;
    let wb_rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
</Relationships>"#;
    let sheet1 = r#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <sheetData>
<row r="1"><c r="A1" t="inlineStr"><is><t>Dose</t></is></c><c r="B1" t="inlineStr"><is><t>Drug A</t></is></c></row>
<row r="2"><c r="B2" t="inlineStr"><is><t>Rep 1</t></is></c><c r="C2" t="inlineStr"><is><t>Rep 2</t></is></c></row>
<row r="3"><c r="A3"><v>1</v></c><c r="B3"><v>10</v></c><c r="C3"><v>12</v></c></row>
  </sheetData>
  <mergeCells count="1"><mergeCell ref="B1:C1"/></mergeCells>
</worksheet>"#;

    let bytes = build_xlsx_zip(&[("xl/workbook.xml", workbook), ("xl/_rels/workbook.xml.rels", wb_rels), ("xl/worksheets/sheet1.xml", sheet1)]);
    let opts = XlsxImportOptions {
        header_rows: 2,
        table_kind: Some(TableKind::Xy),
        subcolumn_mode: SubcolumnMode::RawReplicates(2),
        ..XlsxImportOptions::default()
    };
    let report = import_xlsx_bytes_with_options(&bytes, &opts).expect("merged headers");
    let sheet = report.document.data_sheets.first().expect("sheet");
    let TableArchetype::Xy(xy) = &sheet.archetype else {
        panic!("expected XY table");
    };
    assert_eq!(xy.x_title, "Dose");
    assert_eq!(xy.data_sets.first().map(|d| d.title.as_str()), Some("Drug A - Rep 1"));
    assert_eq!(xy.data_sets.first().and_then(|d| d.cells.first()), Some(&vec![Cell::number(10.0), Cell::number(12.0)]));

    // Reject XXE DOCTYPE inside worksheet XML
    let evil_sheet = r#"<?xml version="1.0"?><!DOCTYPE foo [<!ENTITY xxe "boom">]><worksheet><sheetData/></worksheet>"#;
    let evil_bytes =
        build_xlsx_zip(&[("xl/workbook.xml", workbook), ("xl/_rels/workbook.xml.rels", wb_rels), ("xl/worksheets/sheet1.xml", evil_sheet)]);
    assert!(matches!(import_xlsx_bytes(&evil_bytes), Err(FormatError::XmlParse { .. })));

    // Reject path traversal in relationship Target
    let traversal_rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="../../etc/passwd"/>
</Relationships>"#;
    let traversal_bytes = build_xlsx_zip(&[("xl/workbook.xml", workbook), ("xl/_rels/workbook.xml.rels", traversal_rels)]);
    assert!(matches!(list_xlsx_sheets(&traversal_bytes), Err(FormatError::UnsafePath { .. })));
}

#[test]
fn xlsx_1904_localized_builtin_date_style_55_normalizes_consistently() {
    // CB-217: 1904 workbook with common built-in date style 14, localized CJK date style 55,
    // and time-only control style 18.
    let workbook = r#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <workbookPr date1904="1"/>
  <sheets><sheet name="Dates" sheetId="1" r:id="rId1"/></sheets>
</workbook>"#;
    let wb_rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
</Relationships>"#;
    let styles = r#"<?xml version="1.0" encoding="UTF-8"?>
<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <cellXfs count="4">
<xf numFmtId="0"/>
<xf numFmtId="14" applyNumberFormat="1"/>
<xf numFmtId="55" applyNumberFormat="1"/>
<xf numFmtId="18" applyNumberFormat="1"/>
  </cellXfs>
</styleSheet>"#;
    let wb_rels_with_styles = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
  <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>
</Relationships>"#;
    let sheet1 = r#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <sheetData>
<row r="1">
  <c r="A1" t="inlineStr"><is><t>StdDate</t></is></c>
  <c r="B1" t="inlineStr"><is><t>LocDate55</t></is></c>
  <c r="C1" t="inlineStr"><is><t>TimeOnly18</t></is></c>
</row>
<row r="2">
  <c r="A2" s="1"><v>43830</v></c>
  <c r="B2" s="2"><v>43830</v></c>
  <c r="C2" s="3"><v>0.5</v></c>
</row>
  </sheetData>
</worksheet>"#;
    let _ = wb_rels;
    let bytes = build_xlsx_zip(&[
        ("xl/workbook.xml", workbook),
        ("xl/_rels/workbook.xml.rels", wb_rels_with_styles),
        ("xl/styles.xml", styles),
        ("xl/worksheets/sheet1.xml", sheet1),
    ]);
    let report = import_xlsx_bytes(&bytes).expect("1904 workbook import");
    let sheet = report.document.data_sheets.first().expect("sheet");
    let TableArchetype::Xy(xy) = &sheet.archetype else {
        panic!("expected Xy table, got {:?}", sheet.archetype);
    };
    assert_eq!(xy.x_cells.first().and_then(|r| r.first()), Some(&Cell::number(45292.0)), "style 14 should shift +1462");
    assert_eq!(
        xy.data_sets.first().and_then(|d| d.cells.first()).and_then(|r| r.first()),
        Some(&Cell::number(45292.0)),
        "style 55 should shift +1462"
    );
    assert_eq!(
        xy.data_sets.get(1).and_then(|d| d.cells.first()).and_then(|r| r.first()),
        Some(&Cell::number(0.5)),
        "style 18 time-only must not shift"
    );
    assert!(
        report.warnings.iter().any(|w| w.message.contains("LocDate55") && w.message.contains("StdDate")),
        "expected date warning mentioning both date columns, got {:?}",
        report.warnings
    );
}

#[test]
fn bounded_diagnostic_counter_caps_samples_for_one_million_events() {
    let mut counter = BoundedDiagnosticCounter::<1>::default();
    let mut cumulative_text_bytes = 0_usize;
    let mut built_samples = 0_usize;

    for idx in 0..1_000_000_usize {
        counter
            .record(&mut cumulative_text_bytes, || {
                built_samples += 1;
                format!("B{idx}=#DIV/0!")
            })
            .expect("record diagnostic");
    }

    assert_eq!(counter.count(), 1_000_000);
    assert!(!counter.is_empty());
    assert_eq!(counter.samples().len(), 1);
    assert_eq!(counter.first(), Some("B0=#DIV/0!"));
    assert_eq!(built_samples, 1);
    assert_eq!(cumulative_text_bytes, "B0=#DIV/0!".len());
}

#[test]
fn bounded_diagnostic_counter_enforces_text_budget_and_skips_past_cap() {
    let mut counter = BoundedDiagnosticCounter::<2>::default();
    let mut cumulative_text_bytes = MAX_IMPORT_TEXT_BYTES - 5;

    counter.record(&mut cumulative_text_bytes, || String::from("A1=OK")).expect("first sample fits budget");
    assert_eq!(cumulative_text_bytes, MAX_IMPORT_TEXT_BYTES);
    assert_eq!(counter.samples(), ["A1=OK"]);

    let err = counter.record(&mut cumulative_text_bytes, || String::from("B2=ERR")).expect_err("second sample exceeds budget");
    assert!(matches!(err, FormatError::ZipBomb { .. }));
    assert_eq!(cumulative_text_bytes, MAX_IMPORT_TEXT_BYTES);
    assert_eq!(counter.samples(), ["A1=OK"]);

    let mut capped = BoundedDiagnosticCounter::<1>::default();
    let mut exact_budget = MAX_IMPORT_TEXT_BYTES - 2;
    capped.record(&mut exact_budget, || String::from("A1")).expect("first sample fills budget");
    assert_eq!(exact_budget, MAX_IMPORT_TEXT_BYTES);

    let mut callback_called = false;
    capped
        .record(&mut exact_budget, || {
            callback_called = true;
            String::from("B2")
        })
        .expect("events past MAX_SAMPLES charge zero additional bytes");
    assert!(!callback_called);
    assert_eq!(exact_budget, MAX_IMPORT_TEXT_BYTES);
    assert_eq!(capped.count(), 2);
    assert_eq!(capped.first(), Some("A1"));
}

#[test]
fn bounded_diagnostic_counter_truncates_oversized_utf8_samples() {
    let mut counter = BoundedDiagnosticCounter::<1>::default();
    let mut cumulative_text_bytes = 0_usize;
    let oversized = "€".repeat(200); // 600 UTF-8 bytes (3 bytes per char)

    counter.record(&mut cumulative_text_bytes, || oversized).expect("record oversized sample");

    let sample = counter.first().expect("retained sample");
    assert!(sample.len() <= MAX_DIAGNOSTIC_SAMPLE_BYTES);
    assert_eq!(sample, "€".repeat(MAX_DIAGNOSTIC_SAMPLE_BYTES / 3));
    assert_eq!(cumulative_text_bytes, sample.len());
}

#[test]
fn sparse_map_budget_rejects_before_exceeding_cap_and_allows_boundary_overwrites() {
    let cap = 8_usize;
    let max_bytes = cap * ESTIMATED_SPARSE_CELL_BYTES;
    let mut ws = ParsedWorksheet::default();

    for i in 0..cap {
        assert!(ws.insert_sparse_cell((i, 0), Cell::number(i as f64), max_bytes).expect("cell within budget"));
    }
    assert_eq!(ws.cells.len(), cap);
    assert_eq!(ws.sparse_map_bytes, max_bytes);

    // Overwriting existing coordinates must not double-charge or reject at the boundary.
    for i in 0..cap {
        assert!(!ws.insert_sparse_cell((i, 0), Cell::number((i + 100) as f64), max_bytes).expect("duplicate coord overwrite"));
    }
    assert_eq!(ws.cells.len(), cap);
    assert_eq!(ws.sparse_map_bytes, max_bytes);

    // Inserting one more unique coordinate must fail BEFORE growing `ws.cells`.
    let err = ws.insert_sparse_cell((cap, 0), Cell::number(999.0), max_bytes).expect_err("must reject over budget");
    assert!(matches!(err, FormatError::Doc(DocError::TooManyCells { count, max }) if count == cap + 1 && max == cap), "unexpected error: {err:?}");
    assert_eq!(ws.cells.len(), cap, "HashMap must not grow past sparse cap");
    assert_eq!(ws.sparse_map_bytes, max_bytes);

    // End-to-end XML parse with exact boundary + duplicate overwrites (including date-styled duplicates).
    let styles = XlsxStyles { xf_date_kinds: vec![None, Some(XlsxDateFormatKind::DateOrDateTime)], ..XlsxStyles::default() };
    let mut xml_ok = String::from(r#"<?xml version="1.0"?><worksheet><sheetData>"#);
    for r in 1..=cap {
        xml_ok.push_str(&format!(r#"<row r="{r}"><c r="A{r}" s="1"><v>{r}</v></c></row>"#));
    }
    // Duplicate coordinate overwrite of A1..A3 at the exact limit.
    xml_ok.push_str(r#"<row r="1"><c r="A1" s="1"><v>42</v></c></row>"#);
    xml_ok.push_str(r#"<row r="2"><c r="A2" s="1"><v>43</v></c></row>"#);
    xml_ok.push_str("</sheetData></worksheet>");
    let mut text_bytes = 0_usize;
    let parsed_ok = parse_worksheet_xml(
        &xml_ok,
        &WorksheetParseConfig {
            sheet_name: "Boundary",
            shared_strings: &SharedStrings::default(),
            styles: &styles,
            date_1904: false,
            parsed_range: None,
            anchor_range: None,
            max_sparse_bytes: max_bytes,
        },
        &mut text_bytes,
    )
    .expect("exact boundary with duplicates must succeed");
    assert_eq!(parsed_ok.cells.len(), cap);
    assert_eq!(parsed_ok.sparse_map_bytes, max_bytes);
    assert_eq!(parsed_ok.cells.get(&(0, 0)), Some(&Cell::number(42.0)));
    assert_eq!(parsed_ok.date_time_cells.len(), cap, "duplicate date coords must not double-push");

    // Adding one more unique cell exceeds the sparse budget and rejects.
    let mut xml_over = String::from(r#"<?xml version="1.0"?><worksheet><sheetData>"#);
    for r in 1..=(cap + 5) {
        xml_over.push_str(&format!(r#"<row r="{r}"><c r="A{r}"><v>{r}</v></c></row>"#));
    }
    xml_over.push_str("</sheetData></worksheet>");
    let mut text_bytes_over = 0_usize;
    let err_xml = parse_worksheet_xml(
        &xml_over,
        &WorksheetParseConfig {
            sheet_name: "Hostile",
            shared_strings: &SharedStrings::default(),
            styles: &styles,
            date_1904: false,
            parsed_range: None,
            anchor_range: None,
            max_sparse_bytes: max_bytes,
        },
        &mut text_bytes_over,
    )
    .expect_err("hostile worksheet exceeding sparse cap must fail");
    assert!(
        matches!(err_xml, FormatError::Doc(DocError::TooManyCells { count, max }) if count == cap + 1 && max == cap),
        "unexpected XML error: {err_xml:?}"
    );

    // Merge expansion must also respect the sparse-map budget before inserting.
    let merge_xml = r#"<?xml version="1.0"?><worksheet><sheetData><row r="1"><c r="A1"><v>1</v></c></row></sheetData><mergeCells count="1"><mergeCell ref="A1:A20"/></mergeCells></worksheet>"#;
    let mut merge_text = 0_usize;
    let empty_styles = XlsxStyles::default();
    let mut parsed_merge = parse_worksheet_xml(
        merge_xml,
        &WorksheetParseConfig {
            sheet_name: "Merge",
            shared_strings: &SharedStrings::default(),
            styles: &empty_styles,
            date_1904: false,
            parsed_range: None,
            anchor_range: None,
            max_sparse_bytes: max_bytes,
        },
        &mut merge_text,
    )
    .expect("anchor parses within budget");
    let merge_err = expand_merged_cells_with_sparse_limit(&mut parsed_merge, None, 0, max_bytes, &mut merge_text)
        .expect_err("merge expansion exceeding sparse budget must fail");
    assert!(
        matches!(merge_err, FormatError::Doc(DocError::TooManyCells { count, max }) if count == cap + 1 && max == cap),
        "unexpected merge expansion error: {merge_err:?}"
    );
    assert_eq!(parsed_merge.cells.len(), cap);
}

#[test]
fn small_cell_range_drops_out_of_range_cells_and_preserves_overlapping_merge_anchor() {
    let mut ws_xml = String::from(
        r#"<?xml version="1.0"?><worksheet><sheetData>
<row r="1"><c r="A1"><v>1</v></c><c r="B1"><v>2</v></c></row>
<row r="2"><c r="A2"><v>3</v></c><c r="B2"><v>4</v></c></row>
<row r="6"><c r="A6" t="inlineStr"><is><t>Anchor</t></is></c></row>"#,
    );
    // 20,000 out-of-range numeric cells (rows 10..=2009, cols 0..10).
    for r in 10..2010 {
        ws_xml.push_str(&format!(r#"<row r="{r}">"#));
        for c in 0..10 {
            let col_lbl = excel_col_label(c);
            ws_xml.push_str(&format!(r#"<c r="{col_lbl}{r}"><v>{c}</v></c>"#));
        }
        ws_xml.push_str("</row>");
    }
    ws_xml.push_str(r#"</sheetData><mergeCells count="2"><mergeCell ref="A6:B6"/><mergeCell ref="C20:D21"/></mergeCells></worksheet>"#);

    let mr_a1_b2 = parse_a1_cell_range("A1:B2").expect("A1:B2");
    let empty_styles = XlsxStyles::default();
    let mut text_bytes = 0_usize;
    let parsed_small = parse_worksheet_xml(
        &ws_xml,
        &WorksheetParseConfig {
            sheet_name: "Big",
            shared_strings: &SharedStrings::default(),
            styles: &empty_styles,
            date_1904: false,
            parsed_range: Some(mr_a1_b2),
            anchor_range: None,
            max_sparse_bytes: 4 * ESTIMATED_SPARSE_CELL_BYTES,
        },
        &mut text_bytes,
    )
    .expect("20k out-of-range cells must not be materialized");
    assert_eq!(parsed_small.cells.len(), 4);

    // Range B6:C7 overlaps merge A6:B6 whose anchor A6 is outside the range.
    let mr_b6_c7 = parse_a1_cell_range("B6:C7").expect("B6:C7");
    let mut tb_no_fill = 0_usize;
    let parsed_no_fill = parse_worksheet_xml(
        &ws_xml,
        &WorksheetParseConfig {
            sheet_name: "Big",
            shared_strings: &SharedStrings::default(),
            styles: &empty_styles,
            date_1904: false,
            parsed_range: Some(mr_b6_c7),
            anchor_range: None,
            max_sparse_bytes: 4 * ESTIMATED_SPARSE_CELL_BYTES,
        },
        &mut tb_no_fill,
    )
    .expect("no-fill range");
    assert_eq!(parsed_no_fill.cells.len(), 0, "anchor A6 must not be materialized when fill_merged_cells is false");

    let mut tb_fill = 0_usize;
    let mut parsed_fill = parse_worksheet_xml(
        &ws_xml,
        &WorksheetParseConfig {
            sheet_name: "Big",
            shared_strings: &SharedStrings::default(),
            styles: &empty_styles,
            date_1904: false,
            parsed_range: Some(mr_b6_c7),
            anchor_range: Some(mr_b6_c7),
            max_sparse_bytes: 4 * ESTIMATED_SPARSE_CELL_BYTES,
        },
        &mut tb_fill,
    )
    .expect("fill range");
    assert_eq!(parsed_fill.cells.len(), 1, "only overlapping merge anchor A6 should be materialized");
    assert_eq!(parsed_fill.cells.get(&(5, 0)), Some(&Cell::text("Anchor")));
    expand_merged_cells(&mut parsed_fill, Some(mr_b6_c7), 0, &mut tb_fill).expect("expand overlapping merge");
    assert_eq!(parsed_fill.cells.get(&(5, 1)), Some(&Cell::text("Anchor")));
}

#[test]
fn merge_cells_fast_slice_hits_clean_xml10_and_falls_back_on_comments_cdata_pi_or_multi_blocks() {
    let mr = parse_a1_cell_range("B1:D4").expect("B1:D4");

    // 1. Clean XML 1.0 with declaration and large sheetData uses the fast path.
    let clean = r#"<?xml version="1.0" encoding="UTF-8"?><worksheet><sheetData><row r="1"><c r="A1"><v>1</v></c></row></sheetData><mergeCells count="2"><mergeCell ref="A1:D1"/><mergeCell ref="E5:F6"/></mergeCells></worksheet>"#;
    let (off, slice) = find_fast_merge_cells_slice(clean).expect("clean XML should take fast path");
    assert!(slice.starts_with("<mergeCells") && slice.ends_with("</mergeCells>"));
    assert_eq!(clean.get(off..off + slice.len()), Some(slice));
    assert_eq!(collect_overlapping_merge_anchors(clean, mr).expect("clean anchors"), HashSet::from([(0, 0)]));

    // 2. Namespace-prefixed <x:mergeCells> uses the fast path.
    let prefixed =
        r#"<?xml version="1.0"?><x:worksheet><x:sheetData/><x:mergeCells count="1"><x:mergeCell ref="A1:C1"/></x:mergeCells></x:worksheet>"#;
    let (_, p_slice) = find_fast_merge_cells_slice(prefixed).expect("prefixed XML should take fast path");
    assert!(p_slice.starts_with("<x:mergeCells") && p_slice.ends_with("</x:mergeCells>"));
    assert_eq!(collect_overlapping_merge_anchors(prefixed, mr).expect("prefixed anchors"), HashSet::from([(0, 0)]));

    // 3. Self-closing <mergeCells/> uses the fast path and returns empty anchors.
    let self_closing = r#"<worksheet><sheetData/><mergeCells count="0"/></worksheet>"#;
    assert!(find_fast_merge_cells_slice(self_closing).is_some());
    assert!(collect_overlapping_merge_anchors(self_closing, mr).expect("empty anchors").is_empty());

    // 4. Comments, CDATA, post-prolog PI, and multiple <mergeCells> blocks safely fall back to full quick_xml scan.
    let with_comment = r#"<?xml version="1.0"?><worksheet><!-- <mergeCells><mergeCell ref="Z9:Z10"/></mergeCells> --><sheetData/><mergeCells count="1"><mergeCell ref="A1:D1"/></mergeCells></worksheet>"#;
    assert!(find_fast_merge_cells_slice(with_comment).is_none());
    assert_eq!(collect_overlapping_merge_anchors(with_comment, mr).expect("comment fallback"), HashSet::from([(0, 0)]));

    let with_cdata = r#"<worksheet><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t><![CDATA[<mergeCells>fake</mergeCells>]]></t></is></c></row></sheetData><mergeCells count="1"><mergeCell ref="A1:D1"/></mergeCells></worksheet>"#;
    assert!(find_fast_merge_cells_slice(with_cdata).is_none());
    assert_eq!(collect_overlapping_merge_anchors(with_cdata, mr).expect("cdata fallback"), HashSet::from([(0, 0)]));

    let with_pi =
        r#"<?xml version="1.0"?><worksheet><?custom pi?><sheetData/><mergeCells count="1"><mergeCell ref="A1:D1"/></mergeCells></worksheet>"#;
    assert!(find_fast_merge_cells_slice(with_pi).is_none());
    assert_eq!(collect_overlapping_merge_anchors(with_pi, mr).expect("pi fallback"), HashSet::from([(0, 0)]));

    let multi_blocks =
        r#"<worksheet><sheetData/><mergeCells><mergeCell ref="A1:B1"/></mergeCells><mergeCells><mergeCell ref="A2:C2"/></mergeCells></worksheet>"#;
    assert!(find_fast_merge_cells_slice(multi_blocks).is_none());
    assert_eq!(collect_overlapping_merge_anchors(multi_blocks, mr).expect("multi-block fallback"), HashSet::from([(0, 0), (1, 0)]));
}

#[test]
fn xlsx_worksheet_ignores_out_of_range_payload_and_enforces_incremental_text_budget() {
    let styles = XlsxStyles::default();
    let mr = Some(MergeRange { r1: 0, c1: 0, r2: 0, c2: 0 });
    let big = "x".repeat(128);
    // Out-of-range cell B1 has a payload larger than remaining budget; it must be ignored without error.
    let xml_oor = format!(
        r#"<worksheet><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>ok</t></is></c><c r="B1" t="inlineStr"><is><t>{big}</t></is></c></row></sheetData></worksheet>"#
    );
    let mut used = MAX_IMPORT_TEXT_BYTES - 16;
    let cfg = WorksheetParseConfig {
        sheet_name: "S1",
        shared_strings: &SharedStrings::default(),
        styles: &styles,
        date_1904: false,
        parsed_range: mr,
        anchor_range: None,
        max_sparse_bytes: 64 * 1024,
    };
    let ws = WorksheetParser::parse(&xml_oor, &cfg, &mut used).expect("out-of-range ignored");
    assert_eq!(ws.cells.len(), 1);

    // In-range cell A1 exceeding remaining MAX_IMPORT_TEXT_BYTES must fail immediately during streaming capture.
    let xml_in = format!(r#"<worksheet><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>{big}</t></is></c></row></sheetData></worksheet>"#);
    let mut used2 = MAX_IMPORT_TEXT_BYTES - 16;
    assert!(matches!(WorksheetParser::parse(&xml_in, &cfg, &mut used2), Err(FormatError::ZipBomb { .. })));
}

#[test]
fn xlsx_nested_colon_grouping_and_subcolumn_suffix_stripping_match_csv() {
    let headers = vec![String::from("Control:Rep1"), String::from("Control:Rep2"), String::from("Drug:Rep1"), String::from("Drug:Rep2")];
    let rows = vec![vec![Cell::number(1.0), Cell::number(2.0), Cell::number(3.0), Cell::number(4.0)]];
    let nested_ds = assemble_datasheet(
        SheetId::new("n1"),
        String::from("Nested"),
        AssembleDatasheetSpec {
            target_kind: TableKind::Nested,
            subcolumn_mode: SubcolumnMode::RawReplicates(2),
            has_row_titles: false,
            raw_col_count: 4,
        },
        &headers,
        rows.clone(),
    )
    .expect("assemble nested");
    let TableArchetype::Nested(nested) = &nested_ds.archetype else { panic!("expected Nested") };
    assert_eq!(nested.groups.len(), 2);
    assert_eq!(nested.groups[0].title, "Control");
    assert_eq!(nested.groups[1].title, "Drug");

    let grp_ds = assemble_datasheet(
        SheetId::new("g1"),
        String::from("Grouped"),
        AssembleDatasheetSpec {
            target_kind: TableKind::Grouped,
            subcolumn_mode: SubcolumnMode::RawReplicates(2),
            has_row_titles: false,
            raw_col_count: 4,
        },
        &headers,
        rows,
    )
    .expect("assemble grouped");
    let TableArchetype::Grouped(grp) = &grp_ds.archetype else { panic!("expected Grouped") };
    assert_eq!(grp.data_sets[0].title, "Control");
    assert_eq!(grp.data_sets[1].title, "Drug");
}

#[test]
fn xlsx_all_hidden_sheets_fallback_emits_no_skipped_hidden_warnings() {
    use curvebook_format_core::error::ImportWarningKind;
    use curvebook_format_core::test_support::build_zip_str_entries;

    let rels = r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#;
    let wb = r#"<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="HiddenA" sheetId="1" state="hidden" r:id="rId1"/><sheet name="HiddenB" sheetId="2" state="veryHidden" r:id="rId2"/></sheets></workbook>"#;
    let wb_rels = r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet2.xml"/></Relationships>"#;
    let ws = r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Val</t></is></c></row><row r="2"><c r="A2"><v>1</v></c></row></sheetData></worksheet>"#;
    let bytes = build_zip_str_entries(&[
        ("_rels/.rels", rels),
        ("xl/workbook.xml", wb),
        ("xl/_rels/workbook.xml.rels", wb_rels),
        ("xl/worksheets/sheet1.xml", ws),
        ("xl/worksheets/sheet2.xml", ws),
    ]);
    let report = super::import_xlsx_bytes(&bytes).expect("all-hidden fallback imports all sheets");
    assert_eq!(report.document.data_sheets.len(), 2);
    assert!(
        !report.warnings.iter().any(|w| w.kind == ImportWarningKind::IgnoredSection && w.message.contains("skipped hidden worksheet")),
        "unexpected skipped-hidden warnings on all-hidden fallback: {:?}",
        report.warnings
    );
}

#[test]
fn xlsx_skipped_preamble_merge_does_not_widen_table_and_merged_date_propagates_warning() {
    use curvebook_format_core::error::ImportWarningKind;
    use curvebook_format_core::test_support::build_zip_str_entries;

    let rels = r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#;
    let wb = r#"<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Data" sheetId="1" r:id="rId1"/></sheets></workbook>"#;
    let wb_rels = r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>"#;
    let styles = r#"<?xml version="1.0" encoding="UTF-8"?><styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><cellXfs count="2"><xf numFmtId="0"/><xf numFmtId="14" applyNumberFormat="1"/></cellXfs></styleSheet>"#;
    // Row 1 is a skipped preamble banner merged across A1:H1.
    // Row 2 is headers (Start, End), Row 3 has a date-formatted cell merged across A3:B3.
    let ws = r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Assay: Banner</t></is></c></row><row r="2"><c r="A2" t="inlineStr"><is><t>Start</t></is></c><c r="B2" t="inlineStr"><is><t>End</t></is></c></row><row r="3"><c r="A3" s="1"><v>45000</v></c></row></sheetData><mergeCells count="2"><mergeCell ref="A1:H1"/><mergeCell ref="A3:B3"/></mergeCells></worksheet>"#;
    let bytes = build_zip_str_entries(&[
        ("_rels/.rels", rels),
        ("xl/workbook.xml", wb),
        ("xl/_rels/workbook.xml.rels", wb_rels),
        ("xl/styles.xml", styles),
        ("xl/worksheets/sheet1.xml", ws),
    ]);
    let opts = super::XlsxImportOptions {
        skip_rows: 1,
        fill_merged_cells: true,
        table_kind: Some(TableKind::Column),
        ..super::XlsxImportOptions::default()
    };
    let report = super::import_xlsx_bytes_with_options(&bytes, &opts).expect("import with skipped banner");
    let ds = report.document.data_sheets.first().expect("sheet");
    let TableArchetype::Column(col) = &ds.archetype else { panic!("expected Column") };
    assert_eq!(col.data_sets.len(), 2, "skipped preamble banner A1:H1 must not fabricate 6 phantom trailing columns");
    let dt_warn = report
        .warnings
        .iter()
        .find(|w| w.kind == ImportWarningKind::CoercedValue && w.message.contains("Excel date/time column"))
        .expect("date warning must be emitted");
    assert!(
        dt_warn.message.contains("Start") && dt_warn.message.contains("End"),
        "expanded merged date column `End` must appear in date warning: {}",
        dt_warn.message
    );
}

#[test]
fn xlsx_iso_date_t_d_cells_on_1904_workbook_emit_iso_text_warning_not_serial_shift() {
    use curvebook_format_core::error::ImportWarningKind;
    use curvebook_format_core::test_support::build_zip_str_entries;

    let rels = r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#;
    let wb = r#"<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><workbookPr date1904="1"/><sheets><sheet name="Dates" sheetId="1" r:id="rId1"/></sheets></workbook>"#;
    let wb_rels = r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#;
    let ws = r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Stamp</t></is></c></row><row r="2"><c r="A2" t="d"><v>2026-04-15</v></c></row></sheetData></worksheet>"#;
    let bytes = build_zip_str_entries(&[
        ("_rels/.rels", rels),
        ("xl/workbook.xml", wb),
        ("xl/_rels/workbook.xml.rels", wb_rels),
        ("xl/worksheets/sheet1.xml", ws),
    ]);
    let report = super::import_xlsx_bytes(&bytes).expect("import iso dates");
    let iso_warn = report
        .warnings
        .iter()
        .find(|w| w.kind == ImportWarningKind::CoercedValue && w.message.contains("ISO-8601"))
        .expect("expected ISO-8601 text date warning");
    assert!(iso_warn.message.contains("Stamp"), "warning: {}", iso_warn.message);
    assert!(
        !report.warnings.iter().any(|w| w.message.contains("1462") || w.message.contains("numeric day/fraction serials")),
        "ISO-8601 t=\"d\" text cells must not emit numeric serial or +1462 shift warnings: {:?}",
        report.warnings
    );
}

#[test]
fn xlsx_skip_rows_header_merges_do_not_warn_and_dollar_refs_and_custom_numfmt_overrides_work() {
    use curvebook_format_core::test_support::build_zip_str_entries;

    // parse_cell_ref accepts standard Excel `$`-anchored absolute A1 references and rejects malformed ones.
    assert_eq!(super::worksheet::parse_cell_ref("$B$4", 0).unwrap(), (1, Some(3)));
    assert_eq!(super::worksheet::parse_cell_ref("$B4", 0).unwrap(), (1, Some(3)));
    assert_eq!(super::worksheet::parse_cell_ref("B$4", 0).unwrap(), (1, Some(3)));
    assert_eq!(super::worksheet::parse_cell_ref("$B", 0).unwrap(), (1, None));
    assert!(super::worksheet::parse_cell_ref("$$B4", 0).is_err());
    assert!(super::worksheet::parse_cell_ref("B$$4", 0).is_err());
    assert!(super::worksheet::parse_cell_ref("B$", 0).is_err());

    // `*` fill escape must not scan fill character as date token.
    assert_eq!(super::styles::classify_custom_date_format("#,##0.00*y"), None);
    assert_eq!(super::styles::classify_custom_date_format("0.00*m"), None);

    // + + end-to-end:
    // - Row 1 has a merged title banner (`$A$1:$B$1`) skipped by `skip_rows: 1`.
    // - Row 2 has a merged header (`$A$2:$B$2`), followed by numeric data in Row 3.
    // - Style 1 overrides built-in date numFmtId 14 with numeric formatCode `"0.00*d"` -> must NOT be classified as date!
    let rels = r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#;
    let wb = r#"<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Data" sheetId="1" r:id="rId1"/></sheets></workbook>"#;
    let wb_rels = r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>"#;
    let styles = r#"<?xml version="1.0" encoding="UTF-8"?><styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><numFmts count="1"><numFmt numFmtId="14" formatCode="0.00*d"/></numFmts><cellXfs count="2"><xf numFmtId="0"/><xf numFmtId="14" applyNumberFormat="1"/></cellXfs></styleSheet>"#;
    let ws = r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Banner</t></is></c></row><row r="2"><c r="A2" t="inlineStr"><is><t>X</t></is></c><c r="B2" t="inlineStr"><is><t>Y</t></is></c></row><row r="3"><c r="A3" s="1"><v>45000</v></c><c r="B3" s="1"><v>12.5</v></c></row></sheetData><mergeCells count="1"><mergeCell ref="$A$1:$B$1"/></mergeCells></worksheet>"#;
    let bytes = build_zip_str_entries(&[
        ("_rels/.rels", rels),
        ("xl/workbook.xml", wb),
        ("xl/_rels/workbook.xml.rels", wb_rels),
        ("xl/styles.xml", styles),
        ("xl/worksheets/sheet1.xml", ws),
    ]);
    let opts = super::XlsxImportOptions {
        skip_rows: 1,
        header_rows: 1,
        cell_range: Some(String::from("$A$1:$B$3")),
        table_kind: Some(TableKind::Column),
        ..super::XlsxImportOptions::default()
    };
    let report = super::import_xlsx_bytes_with_options(&bytes, &opts).expect("import with $ cell_range and skip_rows");
    assert!(
        !report.warnings.iter().any(|w| w.message.contains("merged range(s) in data rows")),
        "skipped preamble merge must not trigger data-row merge warning: {:?}",
        report.warnings
    );
    assert!(
        !report.warnings.iter().any(|w| w.message.contains("Excel date/time column")),
        "explicit numeric override for numFmtId 14 must not be classified as date: {:?}",
        report.warnings
    );
}

#[test]
fn xlsx_zero_pad_multi_section_format_classification_and_formatting() {
    use super::styles::{ZeroPadSpec, classify_zero_pad_format, format_zero_padded_integer};
    use curvebook_doc::{Cell, VariableRole};
    use curvebook_format_core::test_support::build_zip_str_entries;

    // 1-section pure zero-pad applies to positive, negative (prefixed `-`), and zero.
    let s1 = classify_zero_pad_format("0000").expect("0000");
    assert_eq!(s1, ZeroPadSpec { pos: Some(4), neg: Some(4), zero: Some(4) });
    assert_eq!(format_zero_padded_integer(7.0, s1).as_deref(), Some("0007"));
    assert_eq!(format_zero_padded_integer(-7.0, s1).as_deref(), Some("-0007"));
    assert_eq!(format_zero_padded_integer(0.0, s1).as_deref(), Some("0000"));
    assert_eq!(format_zero_padded_integer(12345.0, s1), None);
    assert_eq!(format_zero_padded_integer(0.5, s1), None);

    // 2-section formats: section 1 controls positive & zero; section 2 controls negative ONLY if `-00..`.
    let pos_only_dec = classify_zero_pad_format("0000;0.00").expect("0000;0.00");
    assert_eq!(pos_only_dec, ZeroPadSpec { pos: Some(4), neg: None, zero: Some(4) });
    assert_eq!(format_zero_padded_integer(7.0, pos_only_dec).as_deref(), Some("0007"));
    assert_eq!(format_zero_padded_integer(-7.0, pos_only_dec), None);
    assert_eq!(format_zero_padded_integer(0.0, pos_only_dec).as_deref(), Some("0000"));

    // Negative section without leading `-` (`0000;0000`), accounting parens, or literal text must NOT fabricate `-0007`.
    for code in ["0000;0000", "0000;(0000)", "0000;\"N/A\""] {
        let spec = classify_zero_pad_format(code).unwrap_or_else(|| panic!("expected pos/zero spec for {code}"));
        assert_eq!(spec, ZeroPadSpec { pos: Some(4), neg: None, zero: Some(4) }, "{code}");
        assert_eq!(format_zero_padded_integer(-7.0, spec), None, "{code} must not fabricate -0007");
    }

    // 3-section and 4-section formats distinguish positive, negative, and zero sections independently.
    let s3_plain_zero = classify_zero_pad_format("0000;-0000;0").expect("0000;-0000;0");
    assert_eq!(s3_plain_zero, ZeroPadSpec { pos: Some(4), neg: Some(4), zero: None });
    assert_eq!(format_zero_padded_integer(7.0, s3_plain_zero).as_deref(), Some("0007"));
    assert_eq!(format_zero_padded_integer(-7.0, s3_plain_zero).as_deref(), Some("-0007"));
    assert_eq!(format_zero_padded_integer(0.0, s3_plain_zero), None);

    let s3_blank = classify_zero_pad_format("0000;;").expect("0000;;");
    assert_eq!(s3_blank, ZeroPadSpec { pos: Some(4), neg: None, zero: None });
    assert_eq!(format_zero_padded_integer(7.0, s3_blank).as_deref(), Some("0007"));
    assert_eq!(format_zero_padded_integer(-7.0, s3_blank), None);
    assert_eq!(format_zero_padded_integer(0.0, s3_blank), None);

    let s4 = classify_zero_pad_format("0000;-0000;0000;@").expect("0000;-0000;0000;@");
    assert_eq!(s4, ZeroPadSpec { pos: Some(4), neg: Some(4), zero: Some(4) });
    assert_eq!(format_zero_padded_integer(0.0, s4).as_deref(), Some("0000"));

    // Color/condition brackets, decimals, single `0`, and >4 sections are rejected cleanly.
    for rejected in ["[Red]0000", "[>10]0000;0000", "00.00", "0", "0;0;0;0;0", "\"0000\""] {
        assert_eq!(classify_zero_pad_format(rejected), None, "{rejected} must not classify as pure zero-pad");
    }

    // End-to-end XLSX MV import: `"0000;0.00"` pads positive `7` to `"0007"`, while `-7` under `"0000;0.00"`
    // stays numeric (`-7.0`) rather than fabricating `"-0007"`.
    let rels = r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#;
    let wb = r#"<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="S" sheetId="1" r:id="rId1"/></sheets></workbook>"#;
    let wb_rels = r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>"#;
    let styles = r#"<?xml version="1.0" encoding="UTF-8"?><styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><numFmts count="1"><numFmt numFmtId="164" formatCode="0000;0.00"/></numFmts><cellXfs count="2"><xf numFmtId="0"/><xf numFmtId="164" applyNumberFormat="1"/></cellXfs></styleSheet>"#;
    let ws = r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>PosOnly</t></is></c><c r="B1" t="inlineStr"><is><t>NegOnly</t></is></c></row><row r="2"><c r="A2" s="1"><v>7</v></c><c r="B2" s="1"><v>-7</v></c></row></sheetData></worksheet>"#;
    let bytes = build_zip_str_entries(&[
        ("_rels/.rels", rels),
        ("xl/workbook.xml", wb),
        ("xl/_rels/workbook.xml.rels", wb_rels),
        ("xl/styles.xml", styles),
        ("xl/worksheets/sheet1.xml", ws),
    ]);
    let opts = super::XlsxImportOptions { table_kind: Some(TableKind::MultipleVariables), ..super::XlsxImportOptions::default() };
    let rep = super::import_xlsx_bytes_with_options(&bytes, &opts).expect("multi-section mv import");
    let TableArchetype::MultipleVariables(mv) = &rep.document.data_sheets[0].archetype else { panic!("expected MV") };
    assert_eq!(mv.variables[0].role, VariableRole::Categorical);
    assert_eq!(mv.variables[0].cells[0], Cell::text("0007"));
    assert_eq!(mv.variables[1].role, VariableRole::Continuous);
    assert_eq!(mv.variables[1].cells[0], Cell::number(-7.0));
}

#[test]
fn xlsx_overlong_leading_zero_header_truncates_to_max_title_bytes() {
    use curvebook_doc::MAX_TITLE_BYTES;
    use curvebook_format_core::test_support::build_zip_str_entries;

    let long_id = format!("{}1", "0".repeat(MAX_TITLE_BYTES + 40));
    let rels = r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#;
    let wb = r#"<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="S" sheetId="1" r:id="rId1"/></sheets></workbook>"#;
    let wb_rels = r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#;
    let ws = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1"><v>{long_id}</v></c></row><row r="2"><c r="A2"><v>1</v></c><c r="B2"><v>2</v></c></row></sheetData><mergeCells count="1"><mergeCell ref="A1:B1"/></mergeCells></worksheet>"#
    );
    let bytes = build_zip_str_entries(&[
        ("_rels/.rels", rels),
        ("xl/workbook.xml", wb),
        ("xl/_rels/workbook.xml.rels", wb_rels),
        ("xl/worksheets/sheet1.xml", &ws),
    ]);
    let opts = super::XlsxImportOptions {
        header_rows: 1,
        fill_merged_cells: true,
        table_kind: Some(TableKind::MultipleVariables),
        ..super::XlsxImportOptions::default()
    };
    let rep = super::import_xlsx_bytes_with_options(&bytes, &opts).expect("overlong leading-zero header must truncate, not fail");
    let TableArchetype::MultipleVariables(mv) = &rep.document.data_sheets[0].archetype else { panic!("expected MV") };
    assert_eq!(mv.variables.len(), 2);
    for var in &mv.variables {
        assert!(var.title.len() <= MAX_TITLE_BYTES, "header length {} exceeds MAX_TITLE_BYTES", var.title.len());
        assert!(var.title.starts_with("0000"), "leading zeros must remain intact on truncated header: {}", var.title);
    }
}
