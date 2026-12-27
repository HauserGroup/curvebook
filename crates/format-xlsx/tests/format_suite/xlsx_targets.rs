//! OOXML structured Table, `<definedNames>`, typed-grid extraction, cached/uncached formula
//! diagnostics, and XXE/path-traversal hardening tests for `.xlsx` live linking.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::float_cmp, clippy::panic)]

use curvebook_doc::{CellValue, TableArchetype, TableKind, XlsxLinkTarget};
use curvebook_format_core::{FormatError, ZipWriter};
use curvebook_format_xlsx::{XlsxExtractOptions, XlsxImportOptions, extract_xlsx_typed_grid, import_xlsx_bytes_with_options, inspect_xlsx_targets};

fn build_zip(entries: &[(&str, &str)]) -> Vec<u8> {
    let mut writer = ZipWriter::new();
    for (name, text) in entries {
        writer.add_file(name, text.as_bytes().to_vec()).unwrap();
    }
    writer.finish().unwrap()
}

fn build_qpcr_workbook(include_totals_row: bool, uncached_formula_cell: bool) -> Vec<u8> {
    let rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>
</Relationships>"#;
    let wb = r#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheets>
    <sheet name="RawCt" sheetId="1" r:id="rId1"/>
    <sheet name="dCt Summary" sheetId="2" r:id="rId2"/>
  </sheets>
  <definedNames>
    <definedName name="dCt_Range">'dCt Summary'!$B$2:$D$5</definedName>
    <definedName name="LocalSubset" localSheetId="1">'dCt Summary'!$B$2:$C$4</definedName>
    <definedName name="_xlnm.Print_Area" localSheetId="1">'dCt Summary'!$A$1:$F$10</definedName>
    <definedName name="MultiArea">'dCt Summary'!$B$2:$B$4,'dCt Summary'!$D$2:$D$4</definedName>
    <definedName name="ConstantName">42</definedName>
  </definedNames>
</workbook>"#;
    let wb_rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
  <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet2.xml"/>
</Relationships>"#;
    let sheet1 = r#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <sheetData>
    <row r="1"><c r="A1" t="inlineStr"><is><t>Well</t></is></c><c r="B1" t="inlineStr"><is><t>Ct</t></is></c></row>
    <row r="2"><c r="A2" t="inlineStr"><is><t>A1</t></is></c><c r="B2"><v>21.4</v></c></row>
  </sheetData>
</worksheet>"#;
    let d3_cell = if uncached_formula_cell { r#"<c r="D3"><f>RawCt!B2-18.0</f></c>"# } else { r#"<c r="D3"><f>RawCt!B2-18.0</f><v>3.4</v></c>"# };
    let totals_xml = if include_totals_row {
        r#"<row r="6"><c r="B6" t="inlineStr"><is><t>Total</t></is></c><c r="C6"><f>AVERAGE(C3:C5)</f><v>2.5</v></c><c r="D6"><f>AVERAGE(D3:D5)</f><v>4.4</v></c></row>"#
    } else {
        ""
    };
    let table_ref = if include_totals_row { "B2:D6" } else { "B2:D5" };
    let totals_attr = if include_totals_row { r#" totalsRowCount="1""# } else { "" };

    let sheet2 = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheetData>
    <row r="1"><c r="A1" t="inlineStr"><is><t>Experiment 3</t></is></c></row>
    <row r="2">
      <c r="B2" t="inlineStr"><is><t>Sample</t></is></c>
      <c r="C2" t="inlineStr"><is><t>Control</t></is></c>
      <c r="D2" t="inlineStr"><is><t>Treated</t></is></c>
    </row>
    <row r="3">
      <c r="B3" t="inlineStr"><is><t>Rep1</t></is></c>
      <c r="C3"><v>1.5</v></c>
      {d3_cell}
    </row>
    <row r="4">
      <c r="B4" t="inlineStr"><is><t>Rep2</t></is></c>
      <c r="C4"><v>2.5</v></c>
      <c r="D4"><f>C4+2.0</f><v>4.5</v></c>
    </row>
    <row r="5">
      <c r="B5" t="inlineStr"><is><t>Rep3</t></is></c>
      <c r="C5"><v>3.5</v></c>
      <c r="D5"><f>C5+1.8</f><v>5.3</v></c>
    </row>
    {totals_xml}
  </sheetData>
  <tableParts count="1"><tablePart r:id="rIdT1"/></tableParts>
</worksheet>"#
    );
    let sheet2_rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rIdT1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/table" Target="../tables/table1.xml"/>
</Relationships>"#;
    let table1 = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<table xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" id="1" name="dCt_Summary" displayName="dCt_Summary" ref="{table_ref}" headerRowCount="1"{totals_attr}>
  <tableColumns count="3">
    <tableColumn id="1" name="Sample"/>
    <tableColumn id="2" name="Control"/>
    <tableColumn id="3" name="Treated"/>
  </tableColumns>
</table>"#
    );

    build_zip(&[
        ("_rels/.rels", rels),
        ("xl/workbook.xml", wb),
        ("xl/_rels/workbook.xml.rels", wb_rels),
        ("xl/worksheets/sheet1.xml", sheet1),
        ("xl/worksheets/sheet2.xml", &sheet2),
        ("xl/worksheets/_rels/sheet2.xml.rels", sheet2_rels),
        ("xl/tables/table1.xml", &table1),
    ])
}

#[test]
fn inspect_xlsx_targets_enumerates_tables_defined_names_and_sheets() {
    let bytes = build_qpcr_workbook(true, false);
    let targets = inspect_xlsx_targets(&bytes).expect("inspect targets");
    assert_eq!(targets.sheets.len(), 2);
    assert_eq!(targets.sheets[0].name, "RawCt");
    assert_eq!(targets.sheets[1].name, "dCt Summary");

    assert_eq!(targets.tables.len(), 1);
    let tbl = &targets.tables[0];
    assert_eq!(tbl.name, "dCt_Summary");
    assert_eq!(tbl.display_name, "dCt_Summary");
    assert_eq!(tbl.sheet_name, "dCt Summary");
    assert_eq!(tbl.sheet_index, 1);
    assert_eq!(tbl.ref_range, "B2:D6");
    assert_eq!(tbl.header_row_count, 1);
    assert_eq!(tbl.totals_row_count, 1);

    // `_xlnm.Print_Area`, multi-area unions, and non-range constants are excluded cleanly.
    assert_eq!(targets.defined_names.len(), 2);
    let global = targets.defined_names.iter().find(|n| n.name == "dCt_Range").expect("global defined name");
    assert_eq!(global.sheet_name, "dCt Summary");
    assert_eq!(global.ref_range, "B2:D5");
    assert_eq!(global.local_sheet_id, None);

    let local = targets.defined_names.iter().find(|n| n.name == "LocalSubset").expect("sheet-scoped defined name");
    assert_eq!(local.sheet_name, "dCt Summary");
    assert_eq!(local.ref_range, "B2:C4");
    assert_eq!(local.local_sheet_id, Some(1));
}

#[test]
fn extract_xlsx_typed_grid_resolves_table_with_and_without_totals_row() {
    let bytes = build_qpcr_workbook(true, false);

    // Default (`include_totals_row: false`) trims the Excel table's totals row.
    let no_totals = extract_xlsx_typed_grid(
        &bytes,
        &XlsxLinkTarget::Table { table_name: String::from("dCt_Summary"), include_totals_row: false },
        &XlsxExtractOptions { skip_rows: 0, header_rows: 1, has_row_titles: true, fill_merged_cells: false, include_header_row: false },
    )
    .expect("extract table without totals");
    assert_eq!(no_totals.resolved_range, "dCt Summary!B2:D5");
    assert_eq!(no_totals.headers, vec!["Control", "Treated"]);
    assert_eq!(no_totals.row_titles, vec!["Rep1", "Rep2", "Rep3"]);
    assert_eq!(no_totals.rows.len(), 3);
    assert_eq!(no_totals.rows[0][0].value, CellValue::Number(1.5));
    assert_eq!(no_totals.rows[0][1].value, CellValue::Number(3.4));
    assert_eq!(no_totals.cached_formula_cells, 3);
    assert_eq!(no_totals.uncached_formula_cells, 0);

    // `include_totals_row: true` retains the totals row.
    let with_totals = extract_xlsx_typed_grid(
        &bytes,
        &XlsxLinkTarget::Table { table_name: String::from("dCt_Summary"), include_totals_row: true },
        &XlsxExtractOptions { skip_rows: 0, header_rows: 1, has_row_titles: true, fill_merged_cells: false, include_header_row: false },
    )
    .expect("extract table with totals");
    assert_eq!(with_totals.resolved_range, "dCt Summary!B2:D6");
    assert_eq!(with_totals.rows.len(), 4);
    assert_eq!(with_totals.row_titles[3], "Total");
    assert_eq!(with_totals.cached_formula_cells, 5);
}

#[test]
fn extract_xlsx_typed_grid_resolves_workbook_and_sheet_scoped_defined_names() {
    let bytes = build_qpcr_workbook(false, false);

    let global = extract_xlsx_typed_grid(
        &bytes,
        &XlsxLinkTarget::DefinedName { name: String::from("dCt_Range"), scope_sheet: None },
        &XlsxExtractOptions { skip_rows: 0, header_rows: 1, has_row_titles: true, fill_merged_cells: false, include_header_row: false },
    )
    .expect("extract global defined name");
    assert_eq!(global.resolved_range, "dCt Summary!B2:D5");
    assert_eq!(global.headers, vec!["Control", "Treated"]);
    assert_eq!(global.rows.len(), 3);

    let scoped = extract_xlsx_typed_grid(
        &bytes,
        &XlsxLinkTarget::DefinedName { name: String::from("LocalSubset"), scope_sheet: Some(String::from("dCt Summary")) },
        &XlsxExtractOptions { skip_rows: 0, header_rows: 1, has_row_titles: true, fill_merged_cells: false, include_header_row: false },
    )
    .expect("extract sheet-scoped defined name");
    assert_eq!(scoped.resolved_range, "dCt Summary!B2:C4");
    assert_eq!(scoped.headers, vec!["Control"]);
    assert_eq!(scoped.rows.len(), 2);
}

#[test]
fn extract_xlsx_typed_grid_tracks_uncached_formula_cells() {
    let bytes = build_qpcr_workbook(false, true);
    let grid = extract_xlsx_typed_grid(
        &bytes,
        &XlsxLinkTarget::Table { table_name: String::from("dCt_Summary"), include_totals_row: false },
        &XlsxExtractOptions { skip_rows: 0, header_rows: 1, has_row_titles: true, fill_merged_cells: false, include_header_row: false },
    )
    .expect("extract with uncached formula");
    assert_eq!(grid.uncached_formula_cells, 1);
    assert_eq!(grid.cached_formula_cells, 2);
    assert!(grid.uncached_formula_examples.iter().any(|s| s.contains("D3")), "expected D3 in {:?}", grid.uncached_formula_examples);

    // The import report carries the same counts, so a preview needs no second extraction.
    let opts = XlsxImportOptions { table_name: Some(String::from("dCt_Summary")), ..XlsxImportOptions::default() };
    let counts = import_xlsx_bytes_with_options(&bytes, &opts).expect("import").formula_cells;
    assert_eq!((counts.cached, counts.uncached, counts.uncached_examples), (2, 1, grid.uncached_formula_examples));
}

#[test]
fn inspect_xlsx_targets_rejects_xxe_and_path_traversal_table_rels() {
    let rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>
</Relationships>"#;
    let wb = r#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheets><sheet name="S1" sheetId="1" r:id="rId1"/></sheets>
</workbook>"#;
    let wb_rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
</Relationships>"#;
    let sheet1 = r#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData/></worksheet>"#;

    // 1. XXE <!DOCTYPE> inside table XML must fail cleanly with typed FormatError.
    let sheet1_rels_xxe = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rIdT1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/table" Target="../tables/table1.xml"/>
</Relationships>"#;
    let xxe_table = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE foo [<!ENTITY xxe SYSTEM "file:///etc/passwd">]>
<table xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" id="1" name="Evil" displayName="Evil" ref="A1:B2"/>"#;
    let xxe_bytes = build_zip(&[
        ("_rels/.rels", rels),
        ("xl/workbook.xml", wb),
        ("xl/_rels/workbook.xml.rels", wb_rels),
        ("xl/worksheets/sheet1.xml", sheet1),
        ("xl/worksheets/_rels/sheet1.xml.rels", sheet1_rels_xxe),
        ("xl/tables/table1.xml", xxe_table),
    ]);
    assert!(matches!(inspect_xlsx_targets(&xxe_bytes), Err(FormatError::XmlParse { .. })));

    // 2. Path-traversal relationship target escaping package root must not resolve.
    let sheet1_rels_escape = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rIdT1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/table" Target="../../../../etc/passwd"/>
</Relationships>"#;
    let escape_bytes = build_zip(&[
        ("_rels/.rels", rels),
        ("xl/workbook.xml", wb),
        ("xl/_rels/workbook.xml.rels", wb_rels),
        ("xl/worksheets/sheet1.xml", sheet1),
        ("xl/worksheets/_rels/sheet1.xml.rels", sheet1_rels_escape),
    ]);
    assert!(matches!(inspect_xlsx_targets(&escape_bytes), Err(FormatError::UnsafePath { .. })));
}

#[test]
fn import_xlsx_bytes_with_options_supports_table_and_defined_name_and_rejects_conflicts() {
    let bytes = build_qpcr_workbook(true, false);

    let from_table = import_xlsx_bytes_with_options(
        &bytes,
        &XlsxImportOptions {
            table_name: Some(String::from("dCt_Summary")),
            table_kind: Some(TableKind::Column),
            has_row_titles: true,
            ..XlsxImportOptions::default()
        },
    )
    .expect("import by Excel table name");
    assert_eq!(from_table.document.data_sheets.len(), 1);
    let ds = &from_table.document.data_sheets[0];
    assert_eq!(ds.archetype.row_count(), 3);
    assert_eq!(ds.archetype.column_count(), 2);
    if let TableArchetype::Column(col) = &ds.archetype {
        assert_eq!(col.data_sets[0].title, "Control");
        assert_eq!(col.data_sets[1].title, "Treated");
    }

    let from_name = import_xlsx_bytes_with_options(
        &bytes,
        &XlsxImportOptions { defined_name: Some(String::from("dCt_Range")), has_row_titles: true, ..XlsxImportOptions::default() },
    )
    .expect("import by defined name");
    assert_eq!(from_name.document.data_sheets[0].archetype.row_count(), 3);

    // Mutually exclusive selectors must fail cleanly with FormatError::InvalidPipeline.
    let conflict = import_xlsx_bytes_with_options(
        &bytes,
        &XlsxImportOptions { table_name: Some(String::from("dCt_Summary")), cell_range: Some(String::from("B2:D5")), ..XlsxImportOptions::default() },
    );
    assert!(matches!(conflict, Err(FormatError::InvalidPipeline { .. })));
}
