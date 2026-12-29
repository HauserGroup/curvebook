//! `.xlsx` workbook import hardening, uncached formula reporting, range/merge/window/split/
//! row-match filters, date epochs, and bounded diagnostics tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::float_cmp, clippy::panic)]

use std::error::Error;
use std::time::Instant;

use curvebook_doc::{
    Cell, CellCoord, ColumnEqualsFilter, ConstantValue, DocError, MAX_TITLE_BYTES, SheetId, SubcolumnMode, TableArchetype, TableKind,
};
use curvebook_format_core::{FormatError, ImportWarning, ImportWarningKind, ZipWriter};
use curvebook_format_xlsx::{XlsxImportOptions, import_xlsx_bytes, import_xlsx_bytes_with_options, list_xlsx_sheets};

type TestResult = Result<(), Box<dyn Error>>;

fn build_zip_str_entries(entries: &[(&str, &str)]) -> Vec<u8> {
    let mut writer = ZipWriter::new();
    for (name, text) in entries {
        writer.add_file(name, text.as_bytes().to_vec()).unwrap();
    }
    writer.finish().unwrap()
}

fn xlsx_single_sheet_zip(sheet_name: &str, rows_xml: &str) -> Vec<u8> {
    let rels = r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#;
    let wb = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="{sheet_name}" sheetId="1" r:id="rId1"/></sheets></workbook>"#
    );
    let wb_rels = r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#;
    let sheet = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>{rows_xml}</sheetData></worksheet>"#
    );
    build_zip_str_entries(&[
        ("_rels/.rels", rels),
        ("xl/workbook.xml", &wb),
        ("xl/_rels/workbook.xml.rels", wb_rels),
        ("xl/worksheets/sheet1.xml", &sheet),
    ])
}

fn xlsx_with_parts(shared_strings_xml: Option<&str>, worksheet_xml: &str) -> Vec<u8> {
    let rels = r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#;
    let wb = r#"<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Data" sheetId="1" r:id="rId1"/></sheets></workbook>"#;
    let sst_rel = if shared_strings_xml.is_some() {
        r#"<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings" Target="sharedStrings.xml"/>"#
    } else {
        ""
    };
    let wb_rels = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>{sst_rel}</Relationships>"#
    );
    let mut entries =
        vec![("_rels/.rels", rels), ("xl/workbook.xml", wb), ("xl/_rels/workbook.xml.rels", &wb_rels), ("xl/worksheets/sheet1.xml", worksheet_xml)];
    if let Some(sst) = shared_strings_xml {
        entries.push(("xl/sharedStrings.xml", sst));
    }
    build_zip_str_entries(&entries)
}

fn excel_col_name(mut n: usize) -> String {
    let mut out = Vec::new();
    while n > 0 {
        out.push((b'A' + ((n - 1) % 26) as u8) as char);
        n = (n - 1) / 26;
    }
    out.into_iter().rev().collect()
}

fn formula_workbook(rows: &str) -> Vec<u8> {
    let header = r#"<row r="1"><c r="A1" t="inlineStr"><is><t>Dose</t></is></c><c r="B1" t="inlineStr"><is><t>Response</t></is></c></row>"#;
    xlsx_single_sheet_zip("Assay", &format!("{header}{rows}"))
}

fn of_kind(warnings: &[ImportWarning], kind: ImportWarningKind) -> Vec<&ImportWarning> {
    warnings.iter().filter(|w| w.kind == kind).collect()
}

#[test]
fn xlsx_multi_sheet_selection_sparse_cells_and_merged_headers() {
    let bytes = build_zip_str_entries(&[
        (
            "_rels/.rels",
            r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#,
        ),
        (
            "xl/workbook.xml",
            r#"<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="DoseResponse" sheetId="1" r:id="rId1"/><sheet name="HiddenQC" sheetId="2" state="hidden" r:id="rId2"/><sheet name="Summary" sheetId="3" r:id="rId3"/></sheets></workbook>"#,
        ),
        (
            "xl/_rels/workbook.xml.rels",
            r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet2.xml"/><Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet3.xml"/></Relationships>"#,
        ),
        (
            "xl/sharedStrings.xml",
            r#"<?xml version="1.0" encoding="UTF-8"?><sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" count="4" uniqueCount="4"><si><t>Dose</t></si><si><t>Treatment</t></si><si><r><t xml:space="preserve">Rep </t></r><r><t>1</t></r></si><si><t>Rep 2</t></si></sst>"#,
        ),
        (
            "xl/worksheets/sheet1.xml",
            r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="s"><v>1</v></c></row><row r="2"><c r="B2" t="s"><v>2</v></c><c r="C2" t="s"><v>3</v></c></row><row r="3"><c r="A3"><v>0.1</v></c><c r="B3"><v>12.5</v></c><c r="C3"><f>B3*2</f><v>25</v></c></row><row r="5"><c r="A5"><v>1.0</v></c><c r="B5" t="inlineStr"><is><t>Note</t></is></c><c r="D5" t="b"><v>1</v></c></row><row r="6"><c r="B6" t="str"><f>"OK"</f><v>OK</v></c><c r="C6" t="e"><v>#DIV/0!</v></c></row></sheetData><mergeCells count="1"><mergeCell ref="B1:C1"/></mergeCells></worksheet>"#,
        ),
        (
            "xl/worksheets/sheet2.xml",
            r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>QC</t></is></c></row><row r="2"><c r="A2"><v>99.5</v></c></row></sheetData></worksheet>"#,
        ),
        (
            "xl/worksheets/sheet3.xml",
            r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>X</t></is></c><c r="B1" t="inlineStr"><is><t>Y</t></is></c></row><row r="2"><c r="A2"><v>1</v></c><c r="B2"><v>42</v></c></row></sheetData></worksheet>"#,
        ),
    ]);

    let listed = list_xlsx_sheets(&bytes).unwrap();
    assert_eq!((listed.len(), listed[1].state.as_deref()), (3, Some("hidden")));

    let default_titles: Vec<String> = import_xlsx_bytes(&bytes).unwrap().document.data_sheets.into_iter().map(|s| s.title).collect();
    assert_eq!(default_titles, vec!["DoseResponse", "Summary"]);

    let multi = import_xlsx_bytes_with_options(
        &bytes,
        &XlsxImportOptions { sheet_names: Some(vec![String::from("DoseResponse"), String::from("HiddenQC")]), header_rows: 2, ..Default::default() },
    )
    .unwrap();
    assert_eq!(multi.document.data_sheets.len(), 2);
    assert!(multi.warnings.iter().any(|w| w.message.contains("formula cell(s)")));
    assert!(multi.warnings.iter().any(|w| w.message.contains("#DIV/0!")));

    let TableArchetype::MultipleVariables(mv) = &multi.document.data_sheets[0].archetype else { panic!("expected MultipleVariables") };
    assert_eq!(
        [mv.variables[0].title.as_str(), mv.variables[1].title.as_str(), mv.variables[2].title.as_str()],
        ["Dose", "Treatment - Rep 1", "Treatment - Rep 2"]
    );
    for (col, row, expected) in [
        (0, 0, Cell::number(0.1)),
        (2, 0, Cell::number(25.0)),
        (0, 1, Cell::empty()),
        (1, 2, Cell::text("Note")),
        (3, 2, Cell::text("TRUE")),
        (1, 3, Cell::text("OK")),
        (2, 3, Cell::text("#DIV/0!")),
    ] {
        assert_eq!(mv.variables[col].cells[row], expected, "col={col} row={row}");
    }

    let by_idx = import_xlsx_bytes_with_options(&bytes, &XlsxImportOptions { sheet_indices: Some(vec![2]), ..Default::default() }).unwrap();
    assert_eq!((by_idx.document.data_sheets.len(), by_idx.document.data_sheets[0].title.as_str()), (1, "Summary"));
}

#[test]
fn xlsx_bounds_amplification_merges_truncation_and_index_overflow() {
    // Shared-string & merged-header amplification, multi-sheet workbook budget, and whitespace overlapping merges -> ZipBomb.
    let sst_big = format!(r#"<?xml version="1.0"?><sst><si><t>{}</t></si></sst>"#, "A".repeat(1_048_576));
    let rows_80: String = (1..=80).map(|r| format!(r#"<row r="{r}"><c r="A{r}" t="s"><v>0</v></c></row>"#)).collect();
    let ws_80 = format!(r#"<?xml version="1.0"?><worksheet><sheetData>{rows_80}</sheetData></worksheet>"#);
    assert!(matches!(import_xlsx_bytes(&xlsx_with_parts(Some(&sst_big), &ws_80)), Err(FormatError::ZipBomb { .. })));

    let big_hdr_ws = format!(
        r#"<?xml version="1.0"?><worksheet><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>{}</t></is></c><c r="ACYJ1"><v>1</v></c></row></sheetData><mergeCells count="1"><mergeCell ref="A1:ACYJ1"/></mergeCells></worksheet>"#,
        "H".repeat(100_000)
    );
    assert!(matches!(import_xlsx_bytes(&xlsx_with_parts(None, &big_hdr_ws)), Err(FormatError::ZipBomb { .. })));

    let ok_hdr_ws = format!(
        r#"<?xml version="1.0"?><worksheet><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>{}</t></is></c></row><row r="2"><c r="A2"><v>1</v></c><c r="B2"><v>2</v></c><c r="C2"><v>3</v></c></row></sheetData><mergeCells count="1"><mergeCell ref="A1:C1"/></mergeCells></worksheet>"#,
        "B".repeat(MAX_TITLE_BYTES + 500)
    );
    let TableArchetype::Xy(ref xy) = import_xlsx_bytes(&xlsx_with_parts(None, &ok_hdr_ws)).unwrap().document.data_sheets[0].archetype else {
        panic!("expected Xy")
    };
    assert!(xy.x_title.len() <= MAX_TITLE_BYTES && xy.data_sets[0].title.len() <= MAX_TITLE_BYTES);

    // 10k duplicate mergeCells stay fast; distinct overlapping header merges fail with ZipBomb.
    let dup_ws = format!(
        r#"<?xml version="1.0"?><worksheet><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>H</t></is></c><c r="D1"><v>1</v></c></row><row r="2"><c r="A2"><v>10</v></c><c r="B2"><v>20</v></c><c r="C2"><v>30</v></c><c r="D2"><v>40</v></c></row></sheetData><mergeCells>{}</mergeCells></worksheet>"#,
        r#"<mergeCell ref="A1:D1"/>"#.repeat(10_000)
    );
    let t0 = Instant::now();
    assert_eq!(import_xlsx_bytes(&xlsx_with_parts(None, &dup_ws)).unwrap().document.data_sheets.len(), 1);
    assert!(t0.elapsed().as_secs() < 2);

    let overlap_ws = r#"<?xml version="1.0"?><worksheet><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>H</t></is></c><c r="Z1"><v>1</v></c></row></sheetData><mergeCells><mergeCell ref="A1:Z1"/><mergeCell ref="A1:Y1"/></mergeCells></worksheet>"#;
    assert!(matches!(import_xlsx_bytes(&xlsx_with_parts(None, overlap_ws)), Err(FormatError::ZipBomb { .. })));

    // 100-sheet shared-string amplification exceeds workbook-wide budget.
    let sheet_tags: String = (1..=100).map(|i| format!(r#"<sheet name="S{i}" sheetId="{i}" r:id="rId1"/>"#)).collect();
    let multi_wb = format!(
        r#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets>{sheet_tags}</sheets></workbook>"#
    );
    let rels = r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#;
    let wb_rels = r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings" Target="sharedStrings.xml"/></Relationships>"#;
    let tiny_ws = r#"<?xml version="1.0"?><worksheet><sheetData><row r="1"><c r="A1" t="s"><v>0</v></c></row></sheetData></worksheet>"#;
    let multi_bytes = build_zip_str_entries(&[
        ("_rels/.rels", rels),
        ("xl/workbook.xml", &multi_wb),
        ("xl/_rels/workbook.xml.rels", wb_rels),
        ("xl/sharedStrings.xml", &sst_big),
        ("xl/worksheets/sheet1.xml", tiny_ws),
    ]);
    assert!(matches!(import_xlsx_bytes(&multi_bytes), Err(FormatError::ZipBomb { .. })));

    // 2 MiB whitespace anchor + 1,000 overlapping merges fail fast.
    let merges_1k: String = (2..=1_001).map(|c| format!(r#"<mergeCell ref="A1:{}1"/>"#, excel_col_name(c))).collect();
    let ws_spaces = format!(
        r#"<?xml version="1.0"?><worksheet><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>{}</t></is></c><c r="{}1"><v>1</v></c></row></sheetData><mergeCells>{merges_1k}</mergeCells></worksheet>"#,
        " ".repeat(2_097_152),
        excel_col_name(1_001)
    );
    let t1 = Instant::now();
    assert!(matches!(import_xlsx_bytes(&xlsx_with_parts(None, &ws_spaces)), Err(FormatError::ZipBomb { .. })));
    assert!(t1.elapsed().as_secs() < 2);

    // Truncated/unclosed/empty XML rejected; self-closing <sst/>/<worksheet/> accepted.
    for (sst, ws) in [
        (None, r#"<?xml version="1.0"?><worksheet><sheetData><row r="1"><c r="A1"><v>1</v></c></row><row r="2"><c r="A2"><v>2"#),
        (None, r#"<?xml version="1.0"?><worksheet><sheetData><row r="1"><c r="A1"><v>1</v></c></row></sheetData>"#),
        (Some(r#"<?xml version="1.0"?><sst><si><t>Hello</t></si><si><t>Trunc"#), tiny_ws),
        (None, ""),
    ] {
        assert!(matches!(import_xlsx_bytes(&xlsx_with_parts(sst, ws)), Err(FormatError::XmlParse { .. })));
    }
    assert!(import_xlsx_bytes(&xlsx_with_parts(Some(r#"<?xml version="1.0"?><sst/>"#), r#"<?xml version="1.0"?><worksheet/>"#)).is_ok());

    // Max row/col indices never wrap/panic.
    for rows_xml in [
        r#"<row r="18446744073709551615"/><row><c><v>1</v></c></row>"#,
        r#"<row r="4294967295"/><row><c><v>1</v></c></row>"#,
        r#"<row r="1"><c r="GKGWBYLWRXTLPO1"/><c><v>1</v></c></row>"#,
        r#"<row r="1"><c r="MWLQKWU1"/><c><v>1</v></c></row>"#,
    ] {
        match import_xlsx_bytes(&xlsx_single_sheet_zip("Overflow", rows_xml)).unwrap_err() {
            FormatError::Doc(DocError::TooManyRows { count, .. }) | FormatError::Doc(DocError::TooManyDataSets { count, .. }) => assert!(count > 0),
            other => panic!("expected TooManyRows/TooManyDataSets for `{rows_xml}`, got {other:?}"),
        }
    }
}

#[test]
fn xlsx_subcolumn_normalization_and_presummarized_design_hint() {
    use curvebook_doc::ColumnDesignHint;

    let simple = xlsx_single_sheet_zip(
        "Sheet1",
        r#"<row r="1"><c r="A1" t="inlineStr"><is><t>Ctrl</t></is></c><c r="B1" t="inlineStr"><is><t>Drug</t></is></c></row><row r="2"><c r="A2"><v>10</v></c><c r="B2"><v>20</v></c></row>"#,
    );
    let TableArchetype::Grouped(ref grp) =
        import_xlsx_bytes_with_options(&simple, &XlsxImportOptions { table_kind: Some(TableKind::Grouped), ..Default::default() })
            .unwrap()
            .document
            .data_sheets[0]
            .archetype
    else {
        panic!("expected Grouped")
    };
    assert_eq!((grp.subcolumn_mode, grp.data_sets.len()), (SubcolumnMode::RawReplicates(1), 2));

    let TableArchetype::Nested(ref nested) =
        import_xlsx_bytes_with_options(&simple, &XlsxImportOptions { table_kind: Some(TableKind::Nested), ..Default::default() })
            .unwrap()
            .document
            .data_sheets[0]
            .archetype
    else {
        panic!("expected Nested")
    };
    assert_eq!((nested.groups.len(), nested.groups[0].biological_unit_count()), (2, 1));
    assert!(matches!(
        import_xlsx_bytes_with_options(
            &simple,
            &XlsxImportOptions { table_kind: Some(TableKind::Nested), subcolumn_mode: SubcolumnMode::MeanSdN, ..Default::default() }
        ),
        Err(FormatError::Doc(DocError::IncompatibleSubcolumnMode { archetype: TableKind::Nested, .. }))
    ));

    let summary = xlsx_single_sheet_zip(
        "SummaryCol",
        r#"<row r="1"><c r="A1" t="inlineStr"><is><t>Ctrl:Mean</t></is></c><c r="B1" t="inlineStr"><is><t>Ctrl:SD</t></is></c><c r="C1" t="inlineStr"><is><t>Ctrl:N</t></is></c></row><row r="2"><c r="A2"><v>10.5</v></c><c r="B2"><v>1.2</v></c><c r="C2"><v>6</v></c></row>"#,
    );
    for (mode, expected) in [
        (SubcolumnMode::MeanSdN, ColumnDesignHint::PrecomputedError),
        (SubcolumnMode::MeanSemN, ColumnDesignHint::PrecomputedError),
        (SubcolumnMode::MeanCvN, ColumnDesignHint::PrecomputedError),
        (SubcolumnMode::Single, ColumnDesignHint::UnpairedReplicates),
    ] {
        let rep = import_xlsx_bytes_with_options(
            &summary,
            &XlsxImportOptions { table_kind: Some(TableKind::Column), subcolumn_mode: mode, ..Default::default() },
        )
        .unwrap();
        let TableArchetype::Column(ref col) = rep.document.data_sheets[0].archetype else { panic!("expected Column") };
        assert_eq!(col.design_hint, expected, "{mode:?}");
    }
}

#[test]
fn cached_and_uncached_formulas_are_reported_separately() {
    let rows = r#"
    <row r="2"><c r="A2"><v>1</v></c><c r="B2"><f>A2*10</f><v>10</v></c></row>
    <row r="3"><c r="A3"><v>2</v></c><c r="B3"><f>A3*10</f></c></row>
    <row r="4"><c r="A4"><v>3</v></c><c r="B4"><f t="shared" si="0"/></c></row>
    <row r="5"><c r="A5"><v>4</v></c><c r="B5"><f>A5*10</f><v>40</v></c></row>"#;
    let report = import_xlsx_bytes(&formula_workbook(rows)).unwrap();

    assert!(
        of_kind(&report.warnings, ImportWarningKind::CoercedValue)
            .iter()
            .any(|w| w.message == "worksheet `Assay` contained 2 formula cell(s); imported their stored results"),
        "cached formula warning: {:?}",
        report.warnings
    );

    let missing = of_kind(&report.warnings, ImportWarningKind::MissingCachedValue);
    assert_eq!((missing.len(), missing[0].source.as_str()), (1, "Assay"));
    let msg = &missing[0].message;
    assert!(
        msg.contains("2 formula cell(s) without a stored result (first: B3, B4)")
            && msg.contains("imported as empty cells")
            && msg.contains("recalculate"),
        "{msg}"
    );
}

#[test]
fn all_cached_formulas_produce_no_missing_value_warning() {
    let rows = r#"<row r="2"><c r="A2"><v>1</v></c><c r="B2"><f>A2*10</f><v>10</v></c></row>"#;
    let report = import_xlsx_bytes(&formula_workbook(rows)).unwrap();
    assert!(of_kind(&report.warnings, ImportWarningKind::MissingCachedValue).is_empty(), "{:?}", report.warnings);
}

#[test]
fn many_uncached_formulas_list_a_bounded_set_of_examples() {
    let rows: String = (2..=9).map(|r| format!(r#"<row r="{r}"><c r="A{r}"><v>{r}</v></c><c r="B{r}"><f>A{r}*10</f></c></row>"#)).collect();
    let report = import_xlsx_bytes(&formula_workbook(&rows)).unwrap();
    assert!(of_kind(&report.warnings, ImportWarningKind::CoercedValue).iter().all(|w| !w.message.contains("formula")), "{:?}", report.warnings);
    let missing = of_kind(&report.warnings, ImportWarningKind::MissingCachedValue);
    assert_eq!(missing.len(), 1);
    assert!(missing[0].message.contains("8 formula cell(s) without a stored result (first: B2, B3, B4, B5, B6, ...)"), "{}", missing[0].message);
}

#[test]
fn four_formula_workbook_with_empty_numeric_caches_reports_missing_cached_values() {
    // Four numeric formulas whose cached `<v>` entries are all empty/blank (or omitted):
    // B2 uses `<v></v>`, B3 uses `<v/>`, B4 uses `<v>   </v>`, and B5 omits `<v>`.
    let rows = r#"
    <row r="2"><c r="A2"><v>1</v></c><c r="B2"><f>A2*10</f><v></v></c></row>
    <row r="3"><c r="A3"><v>2</v></c><c r="B3"><f>A3*10</f><v/></c></row>
    <row r="4"><c r="A4"><v>3</v></c><c r="B4"><f>A4*10</f><v>   </v></c></row>
    <row r="5"><c r="A5"><v>4</v></c><c r="B5"><f>A5*10</f></c></row>"#;
    let report = import_xlsx_bytes(&formula_workbook(rows)).unwrap();

    // None of the four formulas had a usable cached value, so no "imported their stored results" warning may fire.
    assert!(
        of_kind(&report.warnings, ImportWarningKind::CoercedValue).iter().all(|w| !w.message.contains("formula")),
        "empty numeric caches must not be counted as cached formula cells: {:?}",
        report.warnings
    );

    let missing = of_kind(&report.warnings, ImportWarningKind::MissingCachedValue);
    assert_eq!(missing.len(), 1, "{:?}", report.warnings);
    assert_eq!(missing[0].source, "Assay");
    assert!(missing[0].message.contains("4 formula cell(s) without a stored result (first: B2, B3, B4, B5)"), "{}", missing[0].message);

    // Also verify blank non-string typed caches (`t="b"`, `t="e"`, `t="d"`, `t="s"`) report MissingCachedValue,
    // while explicit empty formula strings (`t="str"` with `<v></v>` or `<v/>`) count as stored string results.
    let typed_rows = r#"
    <row r="2"><c r="A2"><v>1</v></c><c r="B2" t="b"><f>A2&gt;0</f><v></v></c></row>
    <row r="3"><c r="A3"><v>2</v></c><c r="B3" t="e"><f>1/0</f><v/></c></row>
    <row r="4"><c r="A4"><v>3</v></c><c r="B4" t="d"><f>TODAY()</f><v>  </v></c></row>
    <row r="5"><c r="A5"><v>4</v></c><c r="B5" t="s"><f>A5</f><v></v></c></row>
    <row r="6"><c r="A6"><v>5</v></c><c r="B6" t="str"><f>IF(A6&gt;0,"","x")</f><v></v></c></row>
    <row r="7"><c r="A7"><v>6</v></c><c r="B7" t="str"><f>IF(A7&gt;0,"","y")</f><v/></c></row>"#;
    let typed_report = import_xlsx_bytes(&formula_workbook(typed_rows)).unwrap();
    let typed_missing = of_kind(&typed_report.warnings, ImportWarningKind::MissingCachedValue);
    assert_eq!(typed_missing.len(), 1, "{:?}", typed_report.warnings);
    assert!(typed_missing[0].message.contains("4 formula cell(s) without a stored result (first: B2, B3, B4, B5)"), "{}", typed_missing[0].message);
    assert!(
        of_kind(&typed_report.warnings, ImportWarningKind::CoercedValue)
            .iter()
            .any(|w| w.message == "worksheet `Assay` contained 2 formula cell(s); imported their stored results"),
        "{:?}",
        typed_report.warnings
    );
}

#[test]
fn xlsx_cell_range_single_sheet_exact_dims_and_exact_merge_fill() -> TestResult {
    let workbook = r#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheets>
    <sheet name="Layout" sheetId="1" r:id="rId1"/>
    <sheet name="Kinetic" sheetId="2" r:id="rId2"/>
  </sheets>
</workbook>"#;
    let wb_rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
  <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet2.xml"/>
</Relationships>"#;
    // Plate layout in B4:M11 (8 rows x 12 cols):
    // - Row 4: B4:C4 merged ("Compound 1"), D4:D5 merged ("Buffer"), E4 unmerged empty, L4 = "Ref", M4 empty
    // - Row 6: A6:B6 merged ("BorderComp") anchored outside B4:M11 so expanding merges BEFORE cropping fills B6
    // - Row 11 (H1..H12) and Column M (A12..H12) intentionally empty to verify exact 8x12 preservation
    let layout_sheet = r#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <sheetData>
    <row r="3"><c r="B3" t="inlineStr"><is><t>Col 1</t></is></c></row>
    <row r="4">
      <c r="A4" t="inlineStr"><is><t>A</t></is></c>
      <c r="B4" t="inlineStr"><is><t>Compound 1</t></is></c>
      <c r="D4" t="inlineStr"><is><t>Buffer</t></is></c>
      <c r="L4" t="inlineStr"><is><t>Ref</t></is></c>
    </row>
    <row r="6">
      <c r="A6" t="inlineStr"><is><t>BorderComp</t></is></c>
    </row>
  </sheetData>
  <mergeCells count="3">
    <mergeCell ref="B4:C4"/>
    <mergeCell ref="D4:D5"/>
    <mergeCell ref="A6:B6"/>
  </mergeCells>
</worksheet>"#;
    let kinetic_sheet = r#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <sheetData>
    <row r="1"><c r="A1" t="inlineStr"><is><t>Time</t></is></c><c r="B1" t="inlineStr"><is><t>A01</t></is></c></row>
    <row r="2"><c r="A2"><v>0</v></c><c r="B2"><v>10</v></c></row>
  </sheetData>
</worksheet>"#;

    let bytes = build_zip_str_entries(&[
        ("xl/workbook.xml", workbook),
        ("xl/_rels/workbook.xml.rels", wb_rels),
        ("xl/worksheets/sheet1.xml", layout_sheet),
        ("xl/worksheets/sheet2.xml", kinetic_sheet),
    ]);

    // Multi-sheet default selection with `cell_range` must fail.
    let multi_default_err = import_xlsx_bytes_with_options(
        &bytes,
        &XlsxImportOptions { cell_range: Some(String::from("B4:M11")), has_header: false, ..XlsxImportOptions::default() },
    );
    assert!(matches!(multi_default_err, Err(FormatError::InvalidPipeline { .. })));

    // Explicit multi-sheet selection with `cell_range` must also fail.
    let multi_explicit_err = import_xlsx_bytes_with_options(
        &bytes,
        &XlsxImportOptions {
            sheet_names: Some(vec![String::from("Layout"), String::from("Kinetic")]),
            cell_range: Some(String::from("B4:M11")),
            has_header: false,
            ..XlsxImportOptions::default()
        },
    );
    assert!(matches!(multi_explicit_err, Err(FormatError::InvalidPipeline { .. })));

    // Single-sheet selection with `fill_merged_cells: false` keeps exact 8x12 dims and does NOT expand merges.
    let no_fill = import_xlsx_bytes_with_options(
        &bytes,
        &XlsxImportOptions {
            sheet_names: Some(vec![String::from("Layout")]),
            cell_range: Some(String::from("B4:M11")),
            has_header: false,
            fill_merged_cells: false,
            ..XlsxImportOptions::default()
        },
    )?;
    assert_eq!(no_fill.document.data_sheets.len(), 1);
    assert!(no_fill.warnings.iter().any(|w| w.kind == ImportWarningKind::IgnoredSection && w.message.contains("merged range")));
    let ds_no_fill = no_fill.document.data_sheets.first().ok_or("missing no-fill sheet")?;
    assert_eq!(ds_no_fill.archetype.row_count(), 8);
    assert_eq!(ds_no_fill.archetype.column_count(), 12);
    assert_eq!(ds_no_fill.cell(CellCoord::new(0, 0, 0)), Some(&Cell::text("Compound 1")));
    assert_eq!(ds_no_fill.cell(CellCoord::new(0, 1, 0)), Some(&Cell::empty()));
    assert_eq!(ds_no_fill.cell(CellCoord::new(1, 2, 0)), Some(&Cell::empty()));
    assert_eq!(ds_no_fill.cell(CellCoord::new(2, 0, 0)), Some(&Cell::empty()));
    assert_eq!(ds_no_fill.cell(CellCoord::new(7, 11, 0)), Some(&Cell::empty()));

    // Single-sheet selection with `fill_merged_cells: true` expands exact XML merges before cropping and keeps unmerged empty cells empty.
    let filled = import_xlsx_bytes_with_options(
        &bytes,
        &XlsxImportOptions {
            sheet_indices: Some(vec![0]),
            cell_range: Some(String::from("B4:M11")),
            has_header: false,
            fill_merged_cells: true,
            ..XlsxImportOptions::default()
        },
    )?;
    assert_eq!(filled.document.data_sheets.len(), 1);
    assert!(filled.warnings.iter().any(|w| w.kind == ImportWarningKind::CoercedValue && w.message.contains("expanded")));
    let ds_filled = filled.document.data_sheets.first().ok_or("missing filled sheet")?;
    assert_eq!(ds_filled.archetype.row_count(), 8);
    assert_eq!(ds_filled.archetype.column_count(), 12);
    assert_eq!(ds_filled.cell(CellCoord::new(0, 0, 0)), Some(&Cell::text("Compound 1")));
    assert_eq!(ds_filled.cell(CellCoord::new(0, 1, 0)), Some(&Cell::text("Compound 1")));
    assert_eq!(ds_filled.cell(CellCoord::new(0, 2, 0)), Some(&Cell::text("Buffer")));
    assert_eq!(ds_filled.cell(CellCoord::new(1, 2, 0)), Some(&Cell::text("Buffer")));
    assert_eq!(ds_filled.cell(CellCoord::new(2, 0, 0)), Some(&Cell::text("BorderComp")));
    assert_eq!(ds_filled.cell(CellCoord::new(0, 3, 0)), Some(&Cell::empty())); // unmerged E4 stays empty
    assert_eq!(ds_filled.cell(CellCoord::new(0, 10, 0)), Some(&Cell::text("Ref"))); // L4
    assert_eq!(ds_filled.cell(CellCoord::new(0, 11, 0)), Some(&Cell::empty())); // trailing empty M4
    assert_eq!(ds_filled.cell(CellCoord::new(7, 11, 0)), Some(&Cell::empty())); // trailing empty M11
    Ok(())
}

#[test]
fn xlsx_skip_rows_shared_preamble_split_by_column_and_row_match() -> TestResult {
    let workbook = r#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheets><sheet name="Kinetic Plate" sheetId="1" r:id="rId1"/></sheets>
</workbook>"#;
    let wb_rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
</Relationships>"#;
    // Rows 1..=4: preamble (KV single-cell, numeric KV, 2-cell KV, plain-text note)
    // Row 5: header (Channel, Time, A01, A02)
    // Rows 6..=17: stacked + interleaved blocks, leading-space block label, slug collision labels,
    // blank separator row, whitespace-only separator row, non-blank row with empty discriminator, and mixed-text block.
    let sheet1 = r#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <sheetData>
    <row r="1"><c r="A1" t="inlineStr"><is><t>Assay: Dual Emission</t></is></c></row>
    <row r="2"><c r="A2" t="inlineStr"><is><t>Temperature: 37.5</t></is></c></row>
    <row r="3"><c r="A3" t="inlineStr"><is><t>Note:</t></is></c><c r="B3" t="inlineStr"><is><t>Kinetic plate read</t></is></c></row>
    <row r="4"><c r="A4" t="inlineStr"><is><t>Unstructured preamble summary line</t></is></c></row>
    <row r="5">
      <c r="A5" t="inlineStr"><is><t>Channel</t></is></c>
      <c r="B5" t="inlineStr"><is><t>Time</t></is></c>
      <c r="C5" t="inlineStr"><is><t>A01</t></is></c>
      <c r="D5" t="inlineStr"><is><t>A02</t></is></c>
    </row>
    <row r="6">
      <c r="A6" t="inlineStr"><is><t>  Em 460  </t></is></c>
      <c r="B6"><v>0</v></c><c r="C6"><v>100</v></c><c r="D6"><v>200</v></c>
    </row>
    <row r="7">
      <c r="A7" t="inlineStr"><is><t>Em 530</t></is></c>
      <c r="B7"><v>0</v></c><c r="C7"><v>50</v></c><c r="D7"><v>80</v></c>
    </row>
    <row r="8">
      <c r="A8" t="inlineStr"><is><t>Em 460</t></is></c>
      <c r="B8"><v>10</v></c><c r="C8"><v>140</v></c><c r="D8"><v>260</v></c>
    </row>
    <row r="9">
      <c r="A9" t="inlineStr"><is><t>   </t></is></c>
    </row>
    <row r="11">
      <c r="B11"><v>99</v></c><c r="C11"><v>1</v></c>
    </row>
    <row r="12">
      <c r="A12" t="inlineStr"><is><t>Em 530</t></is></c>
      <c r="B12"><v>10</v></c><c r="C12"><v>60</v></c><c r="D12"><v>95</v></c>
    </row>
    <row r="13">
      <c r="A13" t="inlineStr"><is><t>Em-460</t></is></c>
      <c r="B13"><v>0</v></c><c r="C13"><v>300</v></c><c r="D13"><v>400</v></c>
    </row>
    <row r="14">
      <c r="A14" t="inlineStr"><is><t>Em/460</t></is></c>
      <c r="B14"><v>0</v></c><c r="C14" t="inlineStr"><is><t>Flagged</t></is></c><c r="D14"><v>500</v></c>
    </row>
  </sheetData>
</worksheet>"#;

    let bytes =
        build_zip_str_entries(&[("xl/workbook.xml", workbook), ("xl/_rels/workbook.xml.rels", wb_rels), ("xl/worksheets/sheet1.xml", sheet1)]);

    // Mutual exclusivity between `split_by_column` and `row_match`.
    let conflict_err = import_xlsx_bytes_with_options(
        &bytes,
        &XlsxImportOptions {
            skip_rows: 4,
            split_by_column: Some(0),
            row_match: Some(ColumnEqualsFilter::new(0, "Em 460")),
            ..XlsxImportOptions::default()
        },
    );
    assert!(matches!(conflict_err, Err(FormatError::InvalidPipeline { .. })));

    // Split + shared InfoSheet preamble extraction.
    let split_rep = import_xlsx_bytes_with_options(
        &bytes,
        &XlsxImportOptions { skip_rows: 4, extract_preamble_info: true, split_by_column: Some(0), ..XlsxImportOptions::default() },
    )?;

    // Warning emitted for the 1 non-empty row (row 11) with an empty discriminator, while blank/whitespace rows 9 & 10 are skipped silently.
    assert!(split_rep.warnings.iter().any(|w| w.kind == ImportWarningKind::IgnoredSection && w.message.contains("skipped 1 non-empty row(s)")));

    // Exactly ONE shared InfoSheet linked to all 4 emitted DataSheets.
    assert_eq!(split_rep.document.info_sheets.len(), 1);
    let info = split_rep.document.info_sheets.first().ok_or("missing shared InfoSheet")?;
    assert_eq!(info.get_constant("Assay").map(|c| &c.value), Some(&ConstantValue::Text(String::from("Dual Emission"))));
    assert_eq!(info.get_constant("Temperature").and_then(|c| c.value.as_finite_f64()), Some(37.5));
    assert_eq!(info.get_constant("Note").map(|c| &c.value), Some(&ConstantValue::Text(String::from("Kinetic plate read"))));
    assert!(info.notes_markdown.contains("Unstructured preamble summary line"));

    assert_eq!(split_rep.document.data_sheets.len(), 4);
    let ids: Vec<&str> = split_rep.document.data_sheets.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, vec!["kinetic-plate_em_460", "kinetic-plate_em_530", "kinetic-plate_em_460_2", "kinetic-plate_em_460_3"]);
    let titles: Vec<&str> = split_rep.document.data_sheets.iter().map(|s| s.title.as_str()).collect();
    assert_eq!(titles, vec!["Kinetic Plate — Em 460", "Kinetic Plate — Em 530", "Kinetic Plate — Em-460", "Kinetic Plate — Em/460"]);

    let expected_linked: Vec<SheetId> = split_rep.document.data_sheets.iter().map(|s| s.id.clone()).collect();
    assert_eq!(info.linked_data_sheets, expected_linked);
    for ds in &split_rep.document.data_sheets {
        assert_eq!(ds.info_sheet_id.as_ref(), Some(&info.id));
    }

    // Block 0 (`Em 460`): interleaved rows 6 and 8 merged in order, discriminator dropped, inferred as Xy.
    let b0 = split_rep.document.data_sheets.first().ok_or("missing block 0")?;
    let TableArchetype::Xy(xy0) = &b0.archetype else {
        return Err("expected block 0 to infer Xy".into());
    };
    assert_eq!(xy0.x_title, "Time");
    assert_eq!(xy0.row_count(), 2);
    assert_eq!(xy0.x_value_at(0), Some(0.0));
    assert_eq!(xy0.x_value_at(1), Some(10.0));
    assert_eq!(xy0.data_sets.first().and_then(|d| d.cell(0, 0)), Some(&Cell::number(100.0)));
    assert_eq!(xy0.data_sets.first().and_then(|d| d.cell(1, 0)), Some(&Cell::number(140.0)));

    // Block 3 (`Em/460`): contains text cell `"Flagged"`, inferred independently as MultipleVariables.
    let b3 = split_rep.document.data_sheets.get(3).ok_or("missing block 3")?;
    assert!(matches!(b3.archetype, TableArchetype::MultipleVariables(_)));

    // `row_match` with `drop_column: true` vs `drop_column: false`.
    let matched_drop = import_xlsx_bytes_with_options(
        &bytes,
        &XlsxImportOptions {
            skip_rows: 4,
            row_match: Some(ColumnEqualsFilter { column: 0, equals: String::from("Em 530"), drop_column: true }),
            ..XlsxImportOptions::default()
        },
    )?;
    let md0 = matched_drop.document.data_sheets.first().ok_or("missing row_match drop sheet")?;
    let TableArchetype::Xy(xy_md) = &md0.archetype else {
        return Err("expected row_match drop_column=true to infer Xy".into());
    };
    assert_eq!(xy_md.row_count(), 2);
    assert_eq!(xy_md.data_sets.len(), 2);
    assert_eq!(xy_md.data_sets.first().and_then(|d| d.cell(1, 0)), Some(&Cell::number(60.0)));

    let matched_keep = import_xlsx_bytes_with_options(
        &bytes,
        &XlsxImportOptions {
            skip_rows: 4,
            row_match: Some(ColumnEqualsFilter { column: 0, equals: String::from("Em 530"), drop_column: false }),
            ..XlsxImportOptions::default()
        },
    )?;
    let mk0 = matched_keep.document.data_sheets.first().ok_or("missing row_match keep sheet")?;
    let TableArchetype::MultipleVariables(mv_mk) = &mk0.archetype else {
        return Err("expected row_match drop_column=false to retain text discriminator column".into());
    };
    assert_eq!(mv_mk.variables.len(), 4);
    assert_eq!(mv_mk.row_count(), 2);
    assert_eq!(mv_mk.variables.first().and_then(|v| v.cells.first()), Some(&Cell::text("Em 530")));
    Ok(())
}

#[test]
fn cb_088_and_cb_143_xlsx_date_systems_and_stray_far_cells() {
    fn build_custom_xlsx(workbook_pr: &str, styles_xml: Option<&str>, ws_xml: &str) -> Vec<u8> {
        let rels = r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#;
        let wb = format!(
            r#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">{workbook_pr}<sheets><sheet name="Data" sheetId="1" r:id="rId1"/></sheets></workbook>"#
        );
        let styles_rel = if styles_xml.is_some() {
            r#"<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>"#
        } else {
            ""
        };
        let wb_rels = format!(
            r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>{styles_rel}</Relationships>"#
        );
        let mut entries: Vec<(&str, &str)> =
            vec![("_rels/.rels", rels), ("xl/workbook.xml", &wb), ("xl/_rels/workbook.xml.rels", &wb_rels), ("xl/worksheets/sheet1.xml", ws_xml)];
        if let Some(st) = styles_xml {
            entries.push(("xl/styles.xml", st));
        }
        build_zip_str_entries(&entries)
    }

    // CB-088: 1900 vs 1904 date/time workbooks produce consistent numeric serials + warning naming columns & epoch.
    let styles = r#"<?xml version="1.0"?><styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><numFmts count="1"><numFmt numFmtId="164" formatCode="yyyy-mm-dd hh:mm"/></numFmts><cellXfs count="4"><xf numFmtId="0"/><xf numFmtId="14" applyNumberFormat="1"/><xf numFmtId="20" applyNumberFormat="1"/><xf numFmtId="164" applyNumberFormat="1"/></cellXfs></styleSheet>"#;
    let ws_1900 = r#"<?xml version="1.0"?><worksheet><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Date</t></is></c><c r="B1" t="inlineStr"><is><t>Time</t></is></c></row><row r="2"><c r="A2" s="1"><v>45292</v></c><c r="B2" s="2"><v>0.354166666666667</v></c></row><row r="3"><c r="A3" s="3"><v>45293</v></c><c r="B3" s="2"><v>0.375</v></c></row></sheetData></worksheet>"#;
    let ws_1904 = r#"<?xml version="1.0"?><worksheet><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Date</t></is></c><c r="B1" t="inlineStr"><is><t>Time</t></is></c></row><row r="2"><c r="A2" s="1"><v>43830</v></c><c r="B2" s="2"><v>0.354166666666667</v></c></row><row r="3"><c r="A3" s="3"><v>43831</v></c><c r="B3" s="2"><v>0.375</v></c></row></sheetData></worksheet>"#;

    let rep_1900 = import_xlsx_bytes(&build_custom_xlsx("", Some(styles), ws_1900)).unwrap();
    let rep_1904 = import_xlsx_bytes(&build_custom_xlsx(r#"<workbookPr date1904="1"/>"#, Some(styles), ws_1904)).unwrap();
    assert_eq!(rep_1900.document.data_sheets[0].archetype, rep_1904.document.data_sheets[0].archetype);
    assert!(rep_1900.warnings.iter().any(|w| w.message.contains("Date") && w.message.contains("Time") && w.message.contains("1900")));
    assert!(rep_1904.warnings.iter().any(|w| w.message.contains("Date") && w.message.contains("Time") && w.message.contains("1904")));

    // CB-143: A1048576 / XFD4 fail without range (naming sheet + cell) and succeed with cell_range; Z5000 warns naming Z5000.
    let base_rows = r#"<row r="1"><c r="A1" t="inlineStr"><is><t>A</t></is></c><c r="B1" t="inlineStr"><is><t>B</t></is></c><c r="C1" t="inlineStr"><is><t>C</t></is></c><c r="D1" t="inlineStr"><is><t>D</t></is></c></row><row r="2"><c r="A2"><v>1</v></c><c r="B2"><v>2</v></c><c r="C2"><v>3</v></c><c r="D2"><v>4</v></c></row><row r="3"><c r="A3"><v>5</v></c><c r="B3"><v>6</v></c><c r="C3"><v>7</v></c><c r="D3"><v>8</v></c></row>"#;
    let a1048576_xlsx = build_custom_xlsx(
        "",
        None,
        &format!(
            r#"<?xml version="1.0"?><worksheet><sheetData>{base_rows}<row r="1048576"><c r="A1048576"><v>99</v></c></row></sheetData></worksheet>"#
        ),
    );
    let err_far_row = import_xlsx_bytes(&a1048576_xlsx).unwrap_err();
    let err_msg = err_far_row.to_string();
    assert!(err_msg.contains("Data") && err_msg.contains("A1048576"), "expected sheet + cell name in error: {err_msg}");
    let ranged =
        import_xlsx_bytes_with_options(&a1048576_xlsx, &XlsxImportOptions { cell_range: Some(String::from("A1:D3")), ..Default::default() }).unwrap();
    assert_eq!(ranged.document.data_sheets[0].archetype.row_count(), 2);

    let z5000_xlsx = build_custom_xlsx(
        "",
        None,
        &format!(r#"<?xml version="1.0"?><worksheet><sheetData>{base_rows}<row r="5000"><c r="Z5000"><v>99</v></c></row></sheetData></worksheet>"#),
    );
    let z5000_rep = import_xlsx_bytes(&z5000_xlsx).unwrap();
    assert!(z5000_rep.warnings.iter().any(|w| w.message.contains("Z5000")), "expected Z5000 warning: {:?}", z5000_rep.warnings);
}

#[test]
fn xlsx_bounded_diagnostics_reports_exact_counts_and_first_samples_for_thousands_of_cells() {
    use std::fmt::Write as _;

    const DATA_ROWS: usize = 2_000;
    let mut rows = String::with_capacity(DATA_ROWS * 120);
    rows.push_str(
        r#"<row r="1"><c r="A1" t="inlineStr"><is><t>Err</t></is></c><c r="B1" t="inlineStr"><is><t>Num</t></is></c><c r="C1" t="inlineStr"><is><t>Bool</t></is></c></row>"#,
    );
    for idx in 0..DATA_ROWS {
        let r = idx + 2;
        let err_val = if idx == 0 { "#DIV/0!" } else { "#VALUE!" };
        let num_val = if idx == 0 { "not_a_number" } else { "NaN" };
        let _ = write!(
            rows,
            r#"<row r="{r}"><c r="A{r}" t="e"><v>{err_val}</v></c><c r="B{r}"><v>{num_val}</v></c><c r="C{r}" t="b"><v>maybe</v></c></row>"#
        );
    }

    let bytes = xlsx_single_sheet_zip("Data", &rows);
    let report = import_xlsx_bytes(&bytes).expect("import workbook with thousands of diagnostic cells");

    let expected_error_warning = format!("worksheet `Data` contained {DATA_ROWS} error cell(s) (first: A2=#DIV/0!)");
    let expected_coerced_warning = format!("worksheet `Data` had {} non-finite/non-numeric value(s) kept as text (first: B2)", DATA_ROWS * 2);

    assert!(
        report.warnings.iter().any(|w| w.kind == ImportWarningKind::CoercedValue && w.message == expected_error_warning),
        "expected exact error-cell warning `{expected_error_warning}`, got {:?}",
        report.warnings
    );
    assert!(
        report.warnings.iter().any(|w| w.kind == ImportWarningKind::CoercedValue && w.message == expected_coerced_warning),
        "expected exact coerced-value warning `{expected_coerced_warning}`, got {:?}",
        report.warnings
    );
}

#[test]
fn xlsx_small_cell_range_ignores_twenty_thousand_out_of_range_cells() -> TestResult {
    let workbook = r#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheets><sheet name="Dense" sheetId="1" r:id="rId1"/></sheets>
</workbook>"#;
    let wb_rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
</Relationships>"#;

    let mut ws = String::from(
        r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>
<row r="1"><c r="A1" t="inlineStr"><is><t>X</t></is></c><c r="B1" t="inlineStr"><is><t>Y</t></is></c></row>
<row r="2"><c r="A2"><v>1.5</v></c><c r="B2"><v>2.5</v></c></row>
<row r="6"><c r="A6" t="inlineStr"><is><t>BorderComp</t></is></c></row>"#,
    );
    for r in 10..2010 {
        ws.push_str(&format!(r#"<row r="{r}">"#));
        for (c_idx, col) in ["A", "B", "C", "D", "E", "F", "G", "H", "I", "J"].iter().enumerate() {
            ws.push_str(&format!(r#"<c r="{col}{r}"><v>{c_idx}</v></c>"#));
        }
        ws.push_str("</row>");
    }
    ws.push_str(r#"</sheetData><mergeCells count="1"><mergeCell ref="A6:B6"/></mergeCells></worksheet>"#);

    let bytes = build_zip_str_entries(&[("xl/workbook.xml", workbook), ("xl/_rels/workbook.xml.rels", wb_rels), ("xl/worksheets/sheet1.xml", &ws)]);

    let rep = import_xlsx_bytes_with_options(
        &bytes,
        &XlsxImportOptions { cell_range: Some(String::from("A1:B2")), has_header: true, ..XlsxImportOptions::default() },
    )?;
    let ds = rep.document.data_sheets.first().ok_or("missing sheet")?;
    let TableArchetype::Xy(xy) = &ds.archetype else {
        return Err(format!("expected Xy table, got {:?}", ds.archetype).into());
    };
    assert_eq!(xy.x_title, "X");
    assert_eq!(xy.x_cells.first().and_then(|r| r.first()), Some(&Cell::number(1.5)));
    assert_eq!(xy.data_sets.len(), 1);
    assert_eq!(xy.data_sets.first().map(|d| d.title.as_str()), Some("Y"));
    assert_eq!(xy.data_sets.first().and_then(|d| d.cells.first()).and_then(|r| r.first()), Some(&Cell::number(2.5)));

    let rep_merge = import_xlsx_bytes_with_options(
        &bytes,
        &XlsxImportOptions { cell_range: Some(String::from("B6:C6")), has_header: false, fill_merged_cells: true, ..XlsxImportOptions::default() },
    )?;
    let ds_merge = rep_merge.document.data_sheets.first().ok_or("missing merge sheet")?;
    assert_eq!(ds_merge.archetype.row_count(), 1);
    assert_eq!(ds_merge.archetype.column_count(), 2);
    assert_eq!(ds_merge.cell(CellCoord::new(0, 0, 0)), Some(&Cell::text("BorderComp")));
    assert_eq!(ds_merge.cell(CellCoord::new(0, 1, 0)), Some(&Cell::empty()));
    Ok(())
}

#[test]
fn xlsx_cell_range_preserves_merged_header_anchor_without_fill_merged_cells_and_sorts_stray_warnings() -> TestResult {
    let build_single_ws_xlsx = |ws_xml: &str| {
        let workbook = r#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheets><sheet name="Data" sheetId="1" r:id="rId1"/></sheets>
</workbook>"#;
        let wb_rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
</Relationships>"#;
        build_zip_str_entries(&[("xl/workbook.xml", workbook), ("xl/_rels/workbook.xml.rels", wb_rels), ("xl/worksheets/sheet1.xml", ws_xml)])
    };

    // CB-265: Merged header A1:D1 with cell_range="B1:D3" and default fill_merged_cells=false must still
    // materialize anchor A1 for header expansion while NOT expanding body merge A3:B3.
    let ws_header_merge = r#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <sheetData>
    <row r="1"><c r="A1" t="inlineStr"><is><t>MergedGroup</t></is></c></row>
    <row r="2"><c r="B2"><v>10</v></c><c r="C2"><v>20</v></c><c r="D2"><v>30</v></c></row>
    <row r="3"><c r="A3" t="inlineStr"><is><t>BodyAnchor</t></is></c><c r="C3"><v>40</v></c><c r="D3"><v>50</v></c></row>
  </sheetData>
  <mergeCells count="2">
    <mergeCell ref="A1:D1"/>
    <mergeCell ref="A3:B3"/>
  </mergeCells>
</worksheet>"#;
    let xlsx_hdr = build_single_ws_xlsx(ws_header_merge);
    let rep = import_xlsx_bytes_with_options(
        &xlsx_hdr,
        &XlsxImportOptions {
            cell_range: Some(String::from("B1:D3")),
            has_header: true,
            header_rows: 1,
            fill_merged_cells: false,
            table_kind: Some(TableKind::Column),
            ..XlsxImportOptions::default()
        },
    )?;
    let ds = rep.document.data_sheets.first().ok_or("missing sheet")?;
    let TableArchetype::Column(col) = &ds.archetype else {
        return Err(format!("expected Column table, got {:?}", ds.archetype).into());
    };
    assert_eq!(col.data_sets.len(), 3);
    assert!(
        col.data_sets.iter().all(|c| c.title == "MergedGroup"),
        "all 3 ranged columns must inherit merged header anchor A1 even when fill_merged_cells=false: {:?}",
        col.data_sets.iter().map(|c| &c.title).collect::<Vec<_>>()
    );
    // Body merge A3:B3 must NOT be filled when fill_merged_cells=false (B3 stays empty).
    assert_eq!(ds.cell(CellCoord::new(0, 0, 0)), Some(&Cell::number(10.0)));
    assert_eq!(ds.cell(CellCoord::new(1, 0, 0)), Some(&Cell::empty()));
    assert_eq!(ds.cell(CellCoord::new(1, 1, 0)), Some(&Cell::number(40.0)));

    // CB-265 high-row nuance: merged header anchor above MAX_ROWS (1,000,005 < MAX_XLSX_SPARSE_ROW)
    // must still materialize for ranged imports when fill_merged_cells=false.
    let ws_high_row = r#"<?xml version="1.0" encoding="UTF-8"?>
<x:worksheet xmlns:x="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <x:sheetData>
    <x:row r="1000005"><x:c r="A1000005" t="inlineStr"><x:is><x:t>HighRowHdr</x:t></x:is></x:c></x:row>
    <x:row r="1000006"><x:c r="B1000006"><x:v>7.5</x:v></x:c><x:c r="C1000006"><x:v>8.5</x:v></x:c></x:row>
  </x:sheetData>
  <x:mergeCells count="1"><x:mergeCell ref="A1000005:C1000005"/></x:mergeCells>
</x:worksheet>"#;
    let xlsx_high = build_single_ws_xlsx(ws_high_row);
    let rep_high = import_xlsx_bytes_with_options(
        &xlsx_high,
        &XlsxImportOptions {
            cell_range: Some(String::from("B1000005:C1000006")),
            has_header: true,
            header_rows: 1,
            fill_merged_cells: false,
            table_kind: Some(TableKind::Column),
            ..XlsxImportOptions::default()
        },
    )?;
    let ds_high = rep_high.document.data_sheets.first().ok_or("missing high-row sheet")?;
    let TableArchetype::Column(col_high) = &ds_high.archetype else {
        return Err(format!("expected Column table, got {:?}", ds_high.archetype).into());
    };
    assert_eq!(col_high.data_sets.iter().map(|c| c.title.as_str()).collect::<Vec<_>>(), vec!["HighRowHdr", "HighRowHdr"]);
    assert_eq!(ds_high.cell(CellCoord::new(0, 0, 0)), Some(&Cell::number(7.5)));

    // CB-332: Deterministic sorted stray-cell warning ordering under HashMap + lazy R{row}C{col} coord_label
    // when cell elements omit the `r` attribute.
    let ws_stray = r#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <sheetData>
    <row r="1"><c t="inlineStr"><is><t>A</t></is></c><c t="inlineStr"><is><t>B</t></is></c><c t="inlineStr"><is><t>C</t></is></c></row>
    <row r="2"><c t="e"><v>#DIV/0!</v></c><c><v>1</v></c><c><v>2</v></c></row>
    <row r="3"><c><v>3</v></c><c><v>4</v></c><c><v>5</v></c></row>
    <row r="6000"><c r="Y6000"><v>9</v></c></row>
    <row r="5000"><c r="Z5000"><v>8</v></c><c r="AA5000"><v>7</v></c></row>
  </sheetData>
</worksheet>"#;
    let xlsx_stray = build_single_ws_xlsx(ws_stray);
    let rep_stray = import_xlsx_bytes(&xlsx_stray)?;
    assert!(
        rep_stray.warnings.iter().any(|w| w.message.contains("first: R2C1=#DIV/0!")),
        "omitted `r` attribute must still lazily format R2C1 for diagnostics: {:?}",
        rep_stray.warnings
    );
    assert!(
        rep_stray.warnings.iter().any(|w| w.message.contains("isolated distant cell(s): Z5000, AA5000, Y6000")),
        "stray far cells must be deterministically sorted by (row, col): {:?}",
        rep_stray.warnings
    );

    // CB-934: Control characters in sheet titles are sanitized without emitting a false TruncatedTitle warning.
    let ws_ctrl = r#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <sheetData>
    <row r="1"><c t="inlineStr"><is><t>A</t></is></c><c t="inlineStr"><is><t>B</t></is></c></row>
    <row r="2"><c><v>1</v></c><c><v>2</v></c></row>
  </sheetData>
</worksheet>"#;
    let mut ctrl_zip = ZipWriter::new();
    ctrl_zip.add_file(
        "xl/workbook.xml",
        br#"<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Sheet&#10;1" sheetId="1" r:id="rId1"/></sheets></workbook>"#.to_vec(),
    )?;
    ctrl_zip.add_file(
        "xl/_rels/workbook.xml.rels",
        br#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#.to_vec(),
    )?;
    ctrl_zip.add_file("xl/worksheets/sheet1.xml", ws_ctrl.as_bytes().to_vec())?;
    let ctrl_xlsx = ctrl_zip.finish()?;
    let rep_ctrl = import_xlsx_bytes(&ctrl_xlsx)?;
    assert_eq!(rep_ctrl.document.data_sheets[0].title, "Sheet 1");
    assert!(
        !rep_ctrl.warnings.iter().any(|w| w.kind == ImportWarningKind::TruncatedTitle),
        "control-character sanitization must not emit TruncatedTitle: {:?}",
        rep_ctrl.warnings
    );
    Ok(())
}

#[test]
fn xlsx_cell_range_above_max_rows_allows_intersecting_merged_cells() -> Result<(), Box<dyn std::error::Error>> {
    let workbook = r#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheets><sheet name="Data" sheetId="1" r:id="rId1"/></sheets>
</workbook>"#;
    let wb_rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
</Relationships>"#;
    let ws_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <sheetData>
    <row r="1000001"><c r="A1000001" t="inlineStr"><is><t>MergedHdr</t></is></c></row>
    <row r="1000002"><c r="A1000002"><v>11.5</v></c><c r="B1000002"><v>22.5</v></c></row>
    <row r="1000003"><c r="A1000003"><v>33.5</v></c><c r="B1000003"><v>44.5</v></c></row>
  </sheetData>
  <mergeCells count="1"><mergeCell ref="A1000001:B1000001"/></mergeCells>
</worksheet>"#;
    let xlsx = build_zip_str_entries(&[("xl/workbook.xml", workbook), ("xl/_rels/workbook.xml.rels", wb_rels), ("xl/worksheets/sheet1.xml", ws_xml)]);
    let opts = XlsxImportOptions {
        cell_range: Some(String::from("A1000001:B1000003")),
        fill_merged_cells: true,
        table_kind: Some(TableKind::Column),
        ..XlsxImportOptions::default()
    };
    let rep = import_xlsx_bytes_with_options(&xlsx, &opts)?;
    let ds = rep.document.data_sheets.first().ok_or("missing high-row merged sheet")?;
    let TableArchetype::Column(col) = &ds.archetype else {
        return Err(format!("expected Column table, got {:?}", ds.archetype).into());
    };
    assert_eq!(col.data_sets.iter().map(|c| c.title.as_str()).collect::<Vec<_>>(), vec!["MergedHdr", "MergedHdr"]);
    assert_eq!(ds.cell(CellCoord::new(0, 0, 0)), Some(&Cell::number(11.5)));
    assert_eq!(ds.cell(CellCoord::new(1, 1, 0)), Some(&Cell::number(44.5)));
    Ok(())
}

#[test]
fn xlsx_colon_titles_date_headers_hidden_rows_and_error_cell_kind_inference() -> TestResult {
    let build_xlsx = |styles_xml: Option<&str>, ws_xml: &str| {
        let workbook = r#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheets><sheet name="Data" sheetId="1" r:id="rId1"/></sheets>
</workbook>"#;
        let wb_rels = if styles_xml.is_some() {
            r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
  <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>
</Relationships>"#
        } else {
            r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
</Relationships>"#
        };
        let mut entries = vec![("xl/workbook.xml", workbook), ("xl/_rels/workbook.xml.rels", wb_rels), ("xl/worksheets/sheet1.xml", ws_xml)];
        if let Some(s) = styles_xml {
            entries.push(("xl/styles.xml", s));
        }
        build_zip_str_entries(&entries)
    };

    // CB-1772: Colon-bearing titles ("Dilution 1:10", "Dilution 1:100") stay distinct while ":Y1" strips.
    let ws_colon = r#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <sheetData>
    <row r="1">
      <c r="A1" t="inlineStr"><is><t>Dilution 1:10</t></is></c>
      <c r="B1" t="inlineStr"><is><t>Dilution 1:10</t></is></c>
      <c r="C1" t="inlineStr"><is><t>Dilution 1:100</t></is></c>
      <c r="D1" t="inlineStr"><is><t>Dilution 1:100</t></is></c>
      <c r="E1" t="inlineStr"><is><t>Treated:Y1</t></is></c>
      <c r="F1" t="inlineStr"><is><t>Treated:Y2</t></is></c>
    </row>
    <row r="2"><c r="A2"><v>1</v></c><c r="B2"><v>2</v></c><c r="C2"><v>3</v></c><c r="D2"><v>4</v></c><c r="E2"><v>5</v></c><c r="F2"><v>6</v></c></row>
  </sheetData>
</worksheet>"#;
    let rep_colon = import_xlsx_bytes_with_options(
        &build_xlsx(None, ws_colon),
        &XlsxImportOptions { table_kind: Some(TableKind::Grouped), subcolumn_mode: SubcolumnMode::RawReplicates(2), ..XlsxImportOptions::default() },
    )?;
    let TableArchetype::Grouped(grp) = &rep_colon.document.data_sheets[0].archetype else {
        return Err("expected Grouped".into());
    };
    let titles: Vec<&str> = grp.data_sets.iter().map(|c| c.title.as_str()).collect();
    assert_eq!(titles, vec!["Dilution 1:10", "Dilution 1:100", "Treated"]);

    // CB-1773: TimeOnly header formats as HH:MM and DateOrDateTime header emits warning.
    let styles = r#"<?xml version="1.0" encoding="UTF-8"?>
<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <cellXfs count="3">
    <xf numFmtId="0"/>
    <xf numFmtId="14" applyNumberFormat="1"/>
    <xf numFmtId="20" applyNumberFormat="1"/>
  </cellXfs>
</styleSheet>"#;
    let ws_dates = r#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <sheetData>
    <row r="1"><c r="A1" s="1"><v>45352</v></c><c r="B1" s="2"><v>0.354166666666667</v></c></row>
    <row r="2"><c r="A2"><v>1</v></c><c r="B2"><v>2</v></c></row>
  </sheetData>
</worksheet>"#;
    let rep_dates = import_xlsx_bytes_with_options(
        &build_xlsx(Some(styles), ws_dates),
        &XlsxImportOptions { table_kind: Some(TableKind::Column), ..XlsxImportOptions::default() },
    )?;
    let TableArchetype::Column(col_d) = &rep_dates.document.data_sheets[0].archetype else {
        return Err("expected Column".into());
    };
    assert_eq!(col_d.data_sets[1].title, "08:30");
    assert!(
        rep_dates.warnings.iter().any(|w| w.message.contains("date-formatted header") && w.message.contains("45352")),
        "expected warning for date-formatted header cell, got {:?}",
        rep_dates.warnings
    );

    // CB-1774 (hidden row imported with warning) + CB-1775 (error cell does not flip XY inference to MultipleVariables).
    let ws_hidden_err = r#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <sheetData>
    <row r="1"><c r="A1" t="inlineStr"><is><t>Dose</t></is></c><c r="B1" t="inlineStr"><is><t>Resp</t></is></c></row>
    <row r="2"><c r="A2"><v>1</v></c><c r="B2" t="e"><v>#DIV/0!</v></c></row>
    <row r="3" hidden="1"><c r="A3"><v>2</v></c><c r="B3"><v>999</v></c></row>
  </sheetData>
</worksheet>"#;
    let rep_he = import_xlsx_bytes(&build_xlsx(None, ws_hidden_err))?;
    let TableArchetype::Xy(xy_he) = &rep_he.document.data_sheets[0].archetype else {
        return Err(format!(
            "single #DIV/0! error cell must not change XY inference to MultipleVariables: {:?}",
            rep_he.document.data_sheets[0].archetype
        )
        .into());
    };
    assert_eq!(xy_he.x_cells[1][0], Cell::number(2.0));
    assert_eq!(xy_he.data_sets[0].cell(1, 0), Some(&Cell::number(999.0)));
    assert!(rep_he.warnings.iter().any(|w| w.message.contains("1 hidden row(s)")), "expected hidden-row warning, got {:?}", rep_he.warnings);
    Ok(())
}

#[test]
fn superscript_and_subscript_digits_stay_text_instead_of_joining_the_number() {
    const SST: &str = r#"<?xml version="1.0" encoding="UTF-8"?><sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><si><t>A</t></si><si><t>B</t></si><si><r><t>10</t></r><r><rPr><vertAlign val="superscript"/></rPr><t>3</t></r></si><si><r><t>5,2</t></r><r><rPr><vertAlign val="subscript"></vertAlign></rPr><t>2</t></r></si><si><r><t>H</t></r><r><rPr><vertAlign val="subscript"/></rPr><t>2</t></r><r><t>O</t></r></si><si><r><t>10</t></r><r><rPr><b/><vertAlign val="baseline"/></rPr><t>3</t></r><r><rPr><vertAlign val="superscript"/></rPr><t xml:space="preserve"> </t></r></si></sst>"#;
    const SHEET: &str = r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="s"><v>1</v></c></row><row r="2"><c r="A2" t="s"><v>2</v></c><c r="B2" t="s"><v>3</v></c></row><row r="3"><c r="A3" t="s"><v>4</v></c><c r="B3" t="inlineStr"><is><r><t>5.2</t></r><r><rPr><vertAlign val="superscript"/></rPr><t>*</t></r></is></c></row><row r="4"><c r="A4" t="s"><v>5</v></c><c r="B4" t="inlineStr"><is><t>7</t></is></c></row></sheetData></worksheet>"#;
    let report = import_xlsx_bytes(&xlsx_with_parts(Some(SST), SHEET)).unwrap();
    let ds = &report.document.data_sheets[0];
    let cell = |row, col| ds.archetype.data_cell(CellCoord::new(row, col, 0)).cloned().unwrap();
    assert_eq!(cell(0, 0), Cell::text("10<sup>3</sup>"));
    assert_eq!(cell(0, 1), Cell::text("5,2<sub>2</sub>"));
    assert_eq!(cell(1, 1), Cell::text("5.2<sup>*</sup>"));
    // Text that cannot be mistaken for a number, and runs without script formatting, are unchanged.
    assert_eq!(cell(1, 0), Cell::text("H2O"));
    assert_eq!(cell(2, 0), Cell::text("103 "));
    assert_eq!(cell(2, 1), Cell::text("7"));
    let messages: Vec<&str> = of_kind(&report.warnings, ImportWarningKind::CoercedValue).iter().map(|w| w.message.as_str()).collect();
    assert_eq!(
        messages,
        [
            "worksheet `Data` kept 3 cell(s) with superscript/subscript formatting as text instead of parsing concatenated digits as a number (first: A2)"
        ]
    );
}

#[test]
fn xlsx_untyped_mv_preserves_leading_zero_ids_and_keeps_zeros_numeric() {
    let styles = r#"<?xml version="1.0" encoding="UTF-8"?>
<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <numFmts count="2">
    <numFmt numFmtId="164" formatCode="00000"/>
    <numFmt numFmtId="165" formatCode="0"/>
  </numFmts>
  <cellXfs count="3">
    <xf numFmtId="0"/>
    <xf numFmtId="164" applyNumberFormat="1"/>
    <xf numFmtId="165" applyNumberFormat="1"/>
  </cellXfs>
</styleSheet>"#;
    let sheet = r#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <sheetData>
    <row r="1">
      <c r="A1" t="inlineStr"><is><t>RawID</t></is></c>
      <c r="B1" t="inlineStr"><is><t>PaddedID</t></is></c>
      <c r="C1" t="inlineStr"><is><t>StrID</t></is></c>
      <c r="D1" t="inlineStr"><is><t>Zeros</t></is></c>
    </row>
    <row r="2">
      <c r="A2"><v>00123</v></c>
      <c r="B2" s="1"><v>7</v></c>
      <c r="C2" t="inlineStr"><is><t>0042</t></is></c>
      <c r="D2" s="2"><v>0</v></c>
    </row>
    <row r="3">
      <c r="A3"><v>-0007</v></c>
      <c r="B3" s="1"><v>42</v></c>
      <c r="C3" t="inlineStr"><is><t>0042*</t></is></c>
      <c r="D3"><v>0.5</v></c>
    </row>
    <row r="4">
      <c r="A4"><v>+0042</v></c>
      <c r="B4" s="1"><v>0</v></c>
      <c r="C4" t="inlineStr"><is><t>00123</t></is></c>
      <c r="D4"><v>0e3</v></c>
    </row>
  </sheetData>
</worksheet>"#;
    let rels = r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#;
    let wb = r#"<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Data" sheetId="1" r:id="rId1"/></sheets></workbook>"#;
    let wb_rels = r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>"#;
    let bytes = build_zip_str_entries(&[
        ("_rels/.rels", rels),
        ("xl/workbook.xml", wb),
        ("xl/_rels/workbook.xml.rels", wb_rels),
        ("xl/styles.xml", styles),
        ("xl/worksheets/sheet1.xml", sheet),
    ]);

    // 1. Auto-inferred archetype detects leading-zero IDs -> MultipleVariables with Categorical ID cols and Continuous Zeros.
    let auto_rep = import_xlsx_bytes(&bytes).unwrap();
    let TableArchetype::MultipleVariables(mv) = &auto_rep.document.data_sheets[0].archetype else {
        panic!("expected MultipleVariables, got {:?}", auto_rep.document.data_sheets[0].archetype.kind());
    };
    assert_eq!(mv.variables[0].role, curvebook_doc::VariableRole::Categorical);
    assert_eq!(mv.variables[0].cells.iter().cloned().collect::<Vec<_>>(), vec![Cell::text("00123"), Cell::text("-0007"), Cell::text("+0042")]);
    assert_eq!(mv.variables[1].role, curvebook_doc::VariableRole::Categorical);
    assert_eq!(mv.variables[1].cells.iter().cloned().collect::<Vec<_>>(), vec![Cell::text("00007"), Cell::text("00042"), Cell::text("00000")]);
    assert_eq!(mv.variables[2].role, curvebook_doc::VariableRole::Categorical);
    assert_eq!(mv.variables[2].cells.iter().cloned().collect::<Vec<_>>(), vec![Cell::text("0042"), Cell::text("0042*"), Cell::text("00123")]);
    assert_eq!(mv.variables[3].role, curvebook_doc::VariableRole::Continuous);
    assert_eq!(mv.variables[3].cells.iter().cloned().collect::<Vec<_>>(), vec![Cell::number(0.0), Cell::number(0.5), Cell::number(0.0)]);

    // 2. Explicit numeric archetype (`Column`) still keeps numeric XML values as Number.
    let col_rep = import_xlsx_bytes_with_options(&bytes, &XlsxImportOptions { table_kind: Some(TableKind::Column), ..Default::default() }).unwrap();
    let TableArchetype::Column(col) = &col_rep.document.data_sheets[0].archetype else { panic!("expected Column") };
    assert_eq!(col.data_sets[0].cell(0, 0), Some(&Cell::number(123.0)));
    assert_eq!(col.data_sets[1].cell(0, 0), Some(&Cell::number(7.0)));

    // 3. `extract_xlsx_typed_grid` carries `leading_zero_rows` aligned with `rows` for live-link parity.
    let grid = curvebook_format_xlsx::extract_xlsx_typed_grid(
        &bytes,
        &curvebook_doc::XlsxLinkTarget::WorksheetRange { sheet_name: String::from("Data"), cell_range: None },
        &curvebook_format_xlsx::XlsxExtractOptions::default(),
    )
    .unwrap();
    assert_eq!(grid.leading_zero_rows.len(), grid.rows.len());
    assert_eq!(grid.leading_zero_rows[1][0].as_deref(), Some("00123"));
    assert_eq!(grid.leading_zero_rows[1][1].as_deref(), Some("00007"));
    assert_eq!(grid.leading_zero_rows[1][3].as_deref(), None);
}
