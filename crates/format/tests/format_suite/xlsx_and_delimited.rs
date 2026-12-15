//! `.xlsx` workbook and delimited-text (`.csv`/`.tsv`) import/export hardening, uncached formula
//! reporting, range/merge/window/split/row-match filters, formula-injection neutralization, and
//! quote-aware round-trip tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::float_cmp, clippy::panic)]

use std::error::Error;
use std::path::Path;
use std::time::Instant;

use crate::common::{build_archive_zip, build_zip_str_entries, col_sheet, make_result_sheet, param_rule, xlsx_single_sheet_zip};
use curvebook_doc::{
    AnalysisKind, CURRENT_SCHEMA_VERSION, Cell, CellCoord, CellValue, ChecklistItem, ChecklistStatus, ColumnDesignHint, ColumnEqualsFilter,
    ColumnTable, ConstantValue, CurveSamplePoint, DataSheet, DocError, ErrorCode, FittedCurveOverlay, ImportFilterSpec, LinearRegressionSpec,
    MAX_TITLE_BYTES, NonlinearFitSpec, NormalizeAnchor, OneWayAnovaSpec, PairwiseComparisonRecord, ParameterScope, PartsOfWholeTable,
    ProjectDocument, ResultCell, ResultScalarEntry, ResultStatus, ResultTab, ResultTabKind, SheetId, SubcolumnMode, TableArchetype, TableKind,
    TransformAnalysisSpec, XColumnMode, XyTable,
};
use curvebook_format::{
    CsvOptions, ExportOptions, ExportSource, FormatError, FormatKind, FormatRegistry, ImportWarning, ImportWarningKind, XlsxImportOptions,
    decode_delimited_text_bytes, ensure_result_sheet_csv_exportable, export_datasheet_to_csv, export_result_sheet_json, export_result_sheet_tidy_csv,
    export_result_tab_csv, import_csv_sheets_with_filter, import_csv_to_datasheet, import_xlsx_bytes, import_xlsx_bytes_with_options,
    list_xlsx_sheets, open_project_bytes, parse_delimited_records, save_project_bytes, try_export_result_sheet_tidy_csv, try_export_result_tab_csv,
};

type TestResult = Result<(), Box<dyn Error>>;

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
fn xlsx_registry_multi_sheet_selection_sparse_cells_and_merged_headers() {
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

    let reg = FormatRegistry::default_registry();
    let importer = reg.importer_for_path(Path::new("plate_run.xlsx")).unwrap();
    assert_eq!((importer.descriptor().id, importer.descriptor().kind), ("xlsx", FormatKind::ForeignProject));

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
fn delimited_hardening_covers_utf16_boms_thousands_locales_multiline_headers_and_ragged_rows() {
    let encode_utf16 = |s: &str, le: bool| -> Vec<u8> {
        let mut buf = if le { vec![0xFF, 0xFE] } else { vec![0xFE, 0xFF] };
        for u in s.encode_utf16() {
            buf.extend_from_slice(&if le { u.to_le_bytes() } else { u.to_be_bytes() });
        }
        buf
    };

    let src = "Conc (µM)\tResp\n\"Line 1\nLine 2\"\t12,34\n10\n";
    let mut utf8_bom = vec![0xEF, 0xBB, 0xBF];
    utf8_bom.extend_from_slice(src.as_bytes());
    for (label, bytes) in [("utf8", utf8_bom), ("utf16le", encode_utf16(src, true)), ("utf16be", encode_utf16(src, false))] {
        assert_eq!(decode_delimited_text_bytes(&bytes, label).unwrap(), src, "{label}");
    }

    let messy_eu_tsv = "Group A\t\tGroup B\nRep 1\tRep 2\tRep 1\n1.234,56\t2.345,67\t3,5*\n\"row 2\ncontinuation\"\t4,25\n";
    let decoded_messy = decode_delimited_text_bytes(&encode_utf16(messy_eu_tsv, true), "tsv").unwrap();
    let eu_ds = import_csv_to_datasheet(
        "eu-tsv",
        "EU Assay",
        &decoded_messy,
        TableKind::Column,
        SubcolumnMode::Single,
        &CsvOptions { header_rows: 2, ..CsvOptions::detect_tsv(&decoded_messy) },
    )
    .unwrap();
    let TableArchetype::Column(col) = &eu_ds.archetype else { panic!("expected Column") };
    assert_eq!(col.data_sets.iter().map(|d| d.title.as_str()).collect::<Vec<_>>(), vec!["Group A - Rep 1", "Group A - Rep 2", "Group B - Rep 1"]);
    assert_eq!(
        [&col.data_sets[0].cells[0][0], &col.data_sets[1].cells[0][0], &col.data_sets[2].cells[0][0]],
        [&Cell::number(1234.56), &Cell::number(2345.67), &Cell { value: CellValue::Number(3.5), excluded: true }]
    );
    assert_eq!(
        [&col.data_sets[0].cells[1][0], &col.data_sets[1].cells[1][0], &col.data_sets[2].cells[1][0]],
        [&Cell::text("row 2\ncontinuation"), &Cell::number(4.25), &Cell::empty()]
    );

    let us_tsv = "Dose\tSignal\n1,234.56\t2,500.75\n";
    let TableArchetype::Xy(xy) =
        import_csv_to_datasheet("us-tsv", "US Thousands", us_tsv, TableKind::Xy, SubcolumnMode::Single, &CsvOptions::detect_tsv(us_tsv))
            .unwrap()
            .archetype
    else {
        panic!("expected XY");
    };
    assert_eq!((&xy.x_cells[0][0], &xy.data_sets[0].cells[0][0]), (&Cell::number(1234.56), &Cell::number(2500.75)));

    let detect_cases: [(&str, &str, char, char, Option<char>); 5] = [
        ("eu_tab", "1,5\t2,5*\n3,5\t4,5", '\t', ',', None),
        ("eu_semi", "1,5;2,5\r3,5;4,5", ';', ',', None),
        ("us_semi", "1,234.56;7,890.12\n2,345.67;8,901.23", ';', '.', Some(',')),
        ("quoted_tab_csv", "\"note\t1\",2,3\n\"note\t2\",4,5", ',', '.', None),
        ("plain_int_csv", "1,2\n3,4", ',', '.', None),
    ];
    for (label, text, delim, dec, thou) in detect_cases {
        let got = CsvOptions::detect(text);
        assert_eq!((got.delimiter, got.decimal_separator), (delim, dec), "{label}");
        if thou.is_some() {
            assert_eq!(got.thousands_separator, thou, "{label}");
        }
    }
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
fn csv_preamble_european_decimal_windowing_row_match_and_split() -> TestResult {
    // 1. Comma-delimited CSV with trailing-comma padded preamble lines + stacked & interleaved blocks + slug collisions.
    let raw_csv = concat!(
        "Operator: Analyst 1,,,,\n",
        "Gain: 1250,,,,\n",
        "Free-form run note,,,,\n",
        "Channel,Time,A01,A02,Extra\n",
        "  Ch 1 ,0,10,20,999\n",
        "Ch 2,0,5,6,999\n",
        ",,,,\n",
        "Ch 1,10,15,25,999\n",
        ",15,1,2,999\n",
        "Ch-1,0,30,40,999\n",
        "Ch/1,0,50,60,999\n",
        "Ch 2,10,7,8,999\n",
    );

    let filter = ImportFilterSpec { row_window: Some((3, 50)), col_window: Some((0, 3)), ..ImportFilterSpec::default() };

    // Mutually exclusive `split_by_column` and `filter.row_match`.
    let bad_filter = ImportFilterSpec { row_match: Some(ColumnEqualsFilter::new(0, "Ch 1")), ..filter.clone() };
    let conflict = import_csv_sheets_with_filter(
        "run1",
        "Kinetic CSV",
        raw_csv,
        TableKind::Xy,
        SubcolumnMode::Single,
        &CsvOptions::csv(),
        &bad_filter,
        Some(0),
        true,
    );
    assert!(matches!(conflict, Err(FormatError::InvalidPipeline { .. })));

    let res = import_csv_sheets_with_filter(
        "run1",
        "Kinetic CSV",
        raw_csv,
        TableKind::Xy,
        SubcolumnMode::Single,
        &CsvOptions::csv(),
        &filter,
        Some(0),
        true,
    )?;

    assert!(res.warnings.iter().any(|w| w.kind == ImportWarningKind::IgnoredSection && w.message.contains("skipped 1 non-empty row(s)")));
    let info = res.info_sheet.as_ref().ok_or("missing shared CSV InfoSheet")?;
    assert_eq!(info.get_constant("Operator").map(|c| &c.value), Some(&ConstantValue::Text(String::from("Analyst 1"))));
    assert_eq!(info.get_constant("Gain").and_then(|c| c.value.as_finite_f64()), Some(1250.0));
    assert!(info.notes_markdown.contains("Free-form run note"));

    let split_ids: Vec<&str> = res.sheets.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(split_ids, vec!["run1_ch_1", "run1_ch_2", "run1_ch_1_2", "run1_ch_1_3"]);
    let expected_linked: Vec<SheetId> = res.sheets.iter().map(|s| s.id.clone()).collect();
    assert_eq!(info.linked_data_sheets, expected_linked);
    for ds in &res.sheets {
        assert_eq!(ds.info_sheet_id.as_ref(), Some(&info.id));
    }

    let ch1 = res.sheets.first().ok_or("missing Ch 1 sheet")?;
    let TableArchetype::Xy(xy_ch1) = &ch1.archetype else {
        return Err("expected Xy sheet for Ch 1".into());
    };
    assert_eq!(xy_ch1.x_title, "Time");
    assert_eq!(xy_ch1.data_sets.len(), 2); // `Extra` excluded by `col_window: (0, 3)` and `Channel` dropped
    assert_eq!(xy_ch1.row_count(), 2);
    assert_eq!(xy_ch1.x_value_at(1), Some(10.0));
    assert_eq!(xy_ch1.data_sets.first().and_then(|d| d.cell(1, 0)), Some(&Cell::number(15.0)));

    // 2. European CSV (`;` delimiter, `,` decimal separator) locale-aware preamble + decimation + `row_match`.
    let eu_csv = concat!(
        "Temperature: 37,5;;;\n",
        "Offset:;1,25;;\n",
        "12:30;;;\n",
        "Channel;Time;A01;A02\n",
        "Ch1;0,0;10,5;20,5*\n",
        "Ch1;5,0;11,5;21,5\n",
        "Ch1;10,0;12,5;22,5\n",
        "Ch2;0,0;30,5;40,5\n",
    );
    let eu_filter = ImportFilterSpec {
        row_window: Some((3, 20)),
        decimate_every_k: Some(2),
        row_match: Some(ColumnEqualsFilter { column: 0, equals: String::from("Ch1"), drop_column: true }),
        ..ImportFilterSpec::default()
    };
    let eu_res = import_csv_sheets_with_filter(
        "eu1",
        "EU Run",
        eu_csv,
        TableKind::Xy,
        SubcolumnMode::Single,
        &CsvOptions::european_csv(),
        &eu_filter,
        None,
        true,
    )?;
    let eu_info = eu_res.info_sheet.as_ref().ok_or("missing EU InfoSheet")?;
    assert_eq!(eu_info.get_constant("Temperature").and_then(|c| c.value.as_finite_f64()), Some(37.5));
    assert_eq!(eu_info.get_constant("Offset").and_then(|c| c.value.as_finite_f64()), Some(1.25));
    assert!(eu_info.get_constant("12").is_none());
    assert!(eu_info.notes_markdown.contains("12:30"));

    let eu_sheet = eu_res.sheets.first().ok_or("missing EU sheet")?;
    let TableArchetype::Xy(xy_eu) = &eu_sheet.archetype else {
        return Err("expected Xy sheet for EU run".into());
    };
    // Decimation keeps indices 0 and 2 (Time 0.0 and 10.0) of Ch1 rows.
    assert_eq!(xy_eu.row_count(), 2);
    assert_eq!(xy_eu.x_value_at(0), Some(0.0));
    assert_eq!(xy_eu.x_value_at(1), Some(10.0));
    assert_eq!(xy_eu.data_sets.first().and_then(|d| d.cell(0, 0)), Some(&Cell::number(10.5)));
    assert_eq!(xy_eu.data_sets.get(1).and_then(|d| d.cell(0, 0)), Some(&Cell { value: CellValue::Number(20.5), excluded: true }));
    Ok(())
}

#[test]
fn csv_interleaved_decimate_every_k_runs_within_split_and_row_match() -> TestResult {
    let interleaved = concat!(
        "Channel,Time,A01\n",
        "Ch1,0,10\n",
        "Ch2,0,100\n",
        "Ch1,5,15\n",
        "Ch2,5,150\n",
        "Ch1,10,20\n",
        "Ch2,10,200\n",
        "Ch1,15,25\n",
        "Ch2,15,250\n",
    );

    // 1. `split_by_column` + `decimate_every_k: Some(2)` keeps BOTH channels and decimates within each block.
    let split_dec = import_csv_sheets_with_filter(
        "dec-split",
        "Interleaved Split",
        interleaved,
        TableKind::Xy,
        SubcolumnMode::Single,
        &CsvOptions::csv(),
        &ImportFilterSpec { decimate_every_k: Some(2), ..ImportFilterSpec::default() },
        Some(0),
        false,
    )?;
    assert_eq!(split_dec.sheets.len(), 2);
    let ch1 = split_dec.sheets.first().ok_or("missing Ch1")?;
    let ch2 = split_dec.sheets.get(1).ok_or("missing Ch2")?;
    let (TableArchetype::Xy(xy1), TableArchetype::Xy(xy2)) = (&ch1.archetype, &ch2.archetype) else {
        return Err("expected Xy sheets for interleaved split".into());
    };
    assert_eq!(xy1.row_count(), 2);
    assert_eq!(xy1.x_value_at(0), Some(0.0));
    assert_eq!(xy1.x_value_at(1), Some(10.0));
    assert_eq!(xy1.data_sets.first().and_then(|d| d.cell(1, 0)), Some(&Cell::number(20.0)));
    assert_eq!(xy2.row_count(), 2);
    assert_eq!(xy2.x_value_at(0), Some(0.0));
    assert_eq!(xy2.x_value_at(1), Some(10.0));
    assert_eq!(xy2.data_sets.first().and_then(|d| d.cell(1, 0)), Some(&Cell::number(200.0)));

    // 2. `row_match` on odd-indexed channel (`Ch2`) + `decimate_every_k: Some(2)` decimates matched rows rather than wiping Ch2.
    let match_dec = import_csv_sheets_with_filter(
        "dec-match",
        "Interleaved Match",
        interleaved,
        TableKind::Xy,
        SubcolumnMode::Single,
        &CsvOptions::csv(),
        &ImportFilterSpec {
            decimate_every_k: Some(2),
            row_match: Some(ColumnEqualsFilter { column: 0, equals: String::from("Ch2"), drop_column: true }),
            ..ImportFilterSpec::default()
        },
        None,
        false,
    )?;
    let matched_sheet = match_dec.sheets.first().ok_or("missing matched Ch2 sheet")?;
    let TableArchetype::Xy(xy_m) = &matched_sheet.archetype else {
        return Err("expected Xy sheet for matched Ch2".into());
    };
    assert_eq!(xy_m.row_count(), 2);
    assert_eq!(xy_m.x_value_at(0), Some(0.0));
    assert_eq!(xy_m.x_value_at(1), Some(10.0));
    assert_eq!(xy_m.data_sets.first().and_then(|d| d.cell(0, 0)), Some(&Cell::number(100.0)));
    assert_eq!(xy_m.data_sets.first().and_then(|d| d.cell(1, 0)), Some(&Cell::number(200.0)));
    Ok(())
}

#[test]
fn audit_72_csv_formula_injection_neutralized_while_numbers_untouched() {
    let rows = [
        ("=Row0", "'=Row0", "=SUM(A1)", "'=SUM(A1)"),
        ("+Row1", "'+Row1", "+1+1", "'+1+1"),
        ("-Row2", "'-Row2", "-cmd", "'-cmd"),
        ("@Row3", "'@Row3", "@A1", "'@A1"),
        ("\tRow4", "'\tRow4", "\tcmd", "'\tcmd"),
        ("\rRow5", "'\rRow5", "\rcmd", "'\rcmd"),
        ("SafeRow6", "SafeRow6", "-1.5", "'-1.5"),
        ("SafeRow7", "SafeRow7", "ok", "ok"),
    ];
    let mut tbl = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, rows.len()).unwrap();
    tbl.row_titles_expanded = true;
    tbl.row_titles = rows.iter().map(|(r, ..)| String::from(*r)).collect();
    tbl.data_sets[0].title = String::from("=ColTitle");
    tbl.data_sets[1].title = String::from("NumericCol");
    for (i, &(_, _, txt, _)) in rows.iter().enumerate() {
        tbl.data_sets[0].cells[i][0] = Cell::text(txt);
    }
    tbl.data_sets[1].cells[0][0] = Cell::number(-1.5);
    tbl.data_sets[1].cells[1][0] = Cell::excluded_number(-2.5);

    let opts = CsvOptions::csv();
    let exported = export_datasheet_to_csv(&DataSheet::new("formula-ds", "Formula Sheet", TableArchetype::Column(tbl)).unwrap(), &opts).unwrap();
    let parsed = parse_delimited_records(&exported, &opts).unwrap();
    assert_eq!(parsed[0], vec!["Row Title", "'=ColTitle", "NumericCol"]);
    for (i, &(_, exp_r, _, exp_t)) in rows.iter().enumerate() {
        assert_eq!((parsed[i + 1][0].as_str(), parsed[i + 1][1].as_str()), (exp_r, exp_t), "row {i}");
    }
    assert_eq!((parsed[1][2].as_str(), parsed[2][2].as_str()), ("-1.5", "-2.5*"));

    let re = import_csv_to_datasheet(
        "formula-ds-re",
        "Formula Sheet",
        &exported,
        TableKind::Column,
        SubcolumnMode::Single,
        &CsvOptions { has_row_titles: true, ..opts.clone() },
    )
    .unwrap();
    let TableArchetype::Column(ref re_col) = re.archetype else { panic!("expected Column") };
    assert_eq!((&re_col.data_sets[1].cells[0][0], &re_col.data_sets[1].cells[1][0]), (&Cell::number(-1.5), &Cell::excluded_number(-2.5)));
    assert_eq!(re_col.data_sets[0].title, "=ColTitle");
    assert_eq!(re_col.row_titles[0], "=Row0");
    assert_eq!((&re_col.data_sets[0].cells[0][0], &re_col.data_sets[0].cells[1][0]), (&Cell::text("=SUM(A1)"), &Cell::text("+1+1")));
    assert_eq!((&re_col.data_sets[0].cells[2][0], &re_col.data_sets[0].cells[3][0]), (&Cell::text("-cmd"), &Cell::text("@A1")));
    assert_eq!((&re_col.data_sets[0].cells[4][0], &re_col.data_sets[0].cells[5][0]), (&Cell::text("\tcmd"), &Cell::text("\rcmd")));

    let mut pow = PartsOfWholeTable::new(1, 2).unwrap();
    pow.slice_labels = vec![String::from("=SliceA"), String::from("-SliceB")];
    pow.data_sets[0].cells = vec![vec![Cell::number(40.0)], vec![Cell::number(60.0)]].into();
    let pow_rows = parse_delimited_records(
        &export_datasheet_to_csv(&DataSheet::new("pow", "PoW", TableArchetype::PartsOfWhole(pow)).unwrap(), &opts).unwrap(),
        &opts,
    )
    .unwrap();
    assert_eq!((pow_rows[1][0].as_str(), pow_rows[2][0].as_str()), ("'=SliceA", "'-SliceB"));
}

#[test]
fn audit_72_result_sheet_csv_formula_injection_neutralized_while_numbers_untouched() {
    let opts = CsvOptions::csv();
    let mut res = crate::common::result_sheet_with_kind("=res-id", "data-1", AnalysisKind::OneWayAnova(OneWayAnovaSpec::default()));
    res.analysis.custom_title = Some(String::from("+BadTitle"));
    res.status = ResultStatus::UpToDate;
    res.scalars.push(ResultScalarEntry { key: String::from("@Key"), data_set_index: Some(0), value: -3.25, units: Some(String::from("=uM")) });
    res.tabs.push(ResultTab {
        id: String::from("-tab"),
        title: String::from("\tTabTitle"),
        kind: ResultTabKind::AnovaTable,
        column_headers: vec![String::from("=H1"), String::from("+H2"), String::from("-H3")],
        row_labels: vec![String::from("@R1")],
        rows: vec![vec![
            ResultCell::Number { value: -1.5, prefix: None, units: None },
            ResultCell::Text(String::from("=HYPERLINK(\"http://evil\")")),
            ResultCell::PValue { raw: 0.001, formatted: String::from("+0.001"), stars: String::from("-star") },
        ]],
        footnotes: vec![],
    });
    res.pairwise_comparisons.push(PairwiseComparisonRecord {
        group_a: 0,
        group_b: 1,
        label_a: String::from("=A"),
        label_b: String::from("B"),
        estimate_diff: Some(-4.5),
        raw_p_or_q: 0.01,
        is_fdr_q: false,
        significant: true,
    });
    res.fitted_curves.push(FittedCurveOverlay {
        data_set_index: 0,
        equation_id: String::from("@eq"),
        converged: true,
        ambiguous: false,
        points: vec![CurveSamplePoint { x: -2.0, y: -3.0, ci_lower: Some(-4.5), ci_upper: Some(1.5), pred_lower: None, pred_upper: None }],
    });
    res.checklist.push(ChecklistItem {
        assumption: String::from("-Assumption"),
        status: ChecklistStatus::Pass,
        diagnostic_metric: Some(String::from("=metric")),
        explanation: String::from("\texplanation"),
        remediation: None,
    });

    let tab_rows = parse_delimited_records(&export_result_tab_csv(&res.tabs[0], &opts), &opts).unwrap();
    assert_eq!(tab_rows, vec![vec!["Row", "'=H1", "'+H2", "'-H3"], vec!["'@R1", "-1.5", "'=HYPERLINK(\"http://evil\")", "'+0.001 (-star)"]]);

    let tidy_rows = parse_delimited_records(&export_result_sheet_tidy_csv(&res, &opts), &opts).unwrap();
    assert!(tidy_rows.iter().any(|r| r[2] == "tab_cell" && r[0] == "'=res-id" && r[1] == "'+BadTitle" && r[8] == "-1.5" && r[9] == "-1.5"));
    assert!(tidy_rows.iter().any(|r| r[2] == "scalar" && r[6] == "'@Key" && r[8] == "-3.25" && r[11] == "'=uM"));
    assert!(tidy_rows.iter().any(|r| r[2] == "pairwise_comparison" && r[6] == "'=A vs B" && r[9] == "-4.5"));
    assert!(tidy_rows.iter().any(|r| r[2] == "curve_point" && r[3] == "'@eq" && r[6] == "-2" && r[9] == "-3" && r[14] == "-4.5"));
    assert!(tidy_rows.iter().any(|r| r[2] == "checklist" && r[6] == "'-Assumption" && r[8] == "'\texplanation" && r[18] == "'=metric"));
}

#[test]
fn audit_73_quote_aware_csv_round_trip_and_colon_subcolumn_headers() {
    let mut xy = XyTable::new_with_x_mode(XColumnMode::default(), SubcolumnMode::MeanSdN, 1, 2).unwrap();
    xy.data_sets[0].title = String::from("Drug: high");
    xy.x_cells = vec![vec![Cell::number(1.0)], vec![Cell::number(2.0)]].into();
    xy.data_sets[0].cells =
        vec![vec![Cell::number(10.0), Cell::number(1.0), Cell::number(3.0)], vec![Cell::number(20.0), Cell::number(2.0), Cell::number(3.0)]].into();

    let opts = CsvOptions::csv();
    let xy_csv = export_datasheet_to_csv(&DataSheet::new("xy-colon", "Colon Test", TableArchetype::Xy(xy)).unwrap(), &opts).unwrap();
    assert!(xy_csv.lines().next().unwrap().contains("Drug: high:Mean,Drug: high:SD,Drug: high:N"));
    let TableArchetype::Xy(ref re_xy) =
        import_csv_to_datasheet("xy-colon-re", "Colon Test", &xy_csv, TableKind::Xy, SubcolumnMode::MeanSdN, &opts).unwrap().archetype
    else {
        panic!("expected XY")
    };
    assert_eq!(re_xy.data_sets[0].title, "Drug: high");

    let cases = [
        (Cell::text("NA"), "\"NA\""),
        (Cell::text("."), "\".\""),
        (Cell::text("NULL"), "\"NULL\""),
        (Cell::text("NaN"), "\"NaN\""),
        (Cell::text("abc*"), "\"abc*\""),
        (Cell::text("*abc"), "\"*abc\""),
        (Cell::text("*"), "\"*\""),
        (Cell::text("007"), "\"007\""),
        (Cell::text("1e3"), "\"1e3\""),
        (Cell::text("  lead_and_trail  "), "\"  lead_and_trail  \""),
        (Cell::text(""), "\"\""),
        (Cell::empty(), ""),
        (Cell { value: CellValue::Empty, excluded: true }, "*"),
        (Cell::number(-1.5), "-1.5"),
        (Cell::excluded_number(3.5), "3.5*"),
    ];
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, cases.len()).unwrap();
    col.data_sets[0].title = String::from("  Padded Title  ");
    col.data_sets[0].cells = cases.iter().map(|(c, _)| vec![c.clone()]).collect();
    let csv_out = export_datasheet_to_csv(&DataSheet::new("quote-rt", "Quote Round-Trip", TableArchetype::Column(col)).unwrap(), &opts).unwrap();
    let lines: Vec<&str> = csv_out.lines().collect();
    assert_eq!(lines[0], "\"  Padded Title  \"");
    for (r, (_, expected_line)) in cases.iter().enumerate() {
        assert_eq!(lines[r + 1], *expected_line, "row {r}");
    }

    let rt = import_csv_to_datasheet("quote-rt-re", "Quote Round-Trip", &csv_out, TableKind::Column, SubcolumnMode::Single, &opts).unwrap();
    let TableArchetype::Column(ref rt_col) = rt.archetype else { panic!("expected Column") };
    assert_eq!(rt_col.data_sets[0].title, "  Padded Title  ");
    // RFC-4180 quotes are transport quoting, so whole-field numeric tokens ("007", "1e3") parse as numbers while sentinels/strings remain text.
    let expected_reimported = vec![
        Cell::text("NA"),
        Cell::text("."),
        Cell::text("NULL"),
        Cell::text("NaN"),
        Cell::text("abc*"),
        Cell::text("*abc"),
        Cell::text("*"),
        Cell::number(7.0),
        Cell::number(1000.0),
        Cell::text("  lead_and_trail  "),
        Cell::text(""),
        Cell::empty(),
        Cell { value: CellValue::Empty, excluded: true },
        Cell::number(-1.5),
        Cell::excluded_number(3.5),
    ];
    assert_eq!(rt_col.data_sets[0].cells.iter().map(|r| r[0].clone()).collect::<Vec<_>>(), expected_reimported);

    let euro_opts = CsvOptions::european_csv();
    let mut euro = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).unwrap();
    euro.data_sets[0].title = String::from("Euro");
    euro.data_sets[0].cells = vec![vec![Cell::number(1.5)], vec![Cell::text("1,5")]].into();
    let euro_csv = export_datasheet_to_csv(&DataSheet::new("euro", "Euro", TableArchetype::Column(euro)).unwrap(), &euro_opts).unwrap();
    assert_eq!(euro_csv, "Euro\n1,5\n\"1,5\"");
    let TableArchetype::Column(ref re_euro) =
        import_csv_to_datasheet("euro-re", "Euro", &euro_csv, TableKind::Column, SubcolumnMode::Single, &euro_opts).unwrap().archetype
    else {
        panic!("expected Column")
    };
    assert_eq!(re_euro.data_sets[0].cells, vec![vec![Cell::number(1.5)], vec![Cell::number(1.5)]]);

    let mut doc = ProjectDocument::new("RT").unwrap();
    doc.add_data_sheet(rt).unwrap();
    assert!(!save_project_bytes(&doc).unwrap().is_empty());
}

#[test]
fn r1_s05_05_column_raw_replicates_rejected_on_load_and_csv_import() {
    let mut bad_col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).unwrap();
    bad_col.subcolumn_mode = SubcolumnMode::RawReplicates(3);
    bad_col.data_sets[0].cells = vec![vec![Cell::number(1.0), Cell::number(2.0), Cell::number(3.0)]; 2].into();
    assert!(matches!(
        DataSheet::new("col-1", "C", TableArchetype::Column(bad_col)),
        Err(DocError::IncompatibleSubcolumnMode { archetype: TableKind::Column, .. })
    ));

    let mut doc = ProjectDocument::new("Col Reject").unwrap();
    doc.add_data_sheet(col_sheet("col-1", 1, 2)).unwrap();
    let mut v = serde_json::to_value(&doc).unwrap();
    v["data_sheets"][0]["archetype"]["Column"]["subcolumn_mode"] = serde_json::json!({ "RawReplicates": 3 });
    let zip = build_archive_zip(&serde_json::to_vec(&v).unwrap(), CURRENT_SCHEMA_VERSION, "Project", "Audit Test");
    assert!(matches!(open_project_bytes(&zip), Err(FormatError::Json(_))));

    let csv_res = import_csv_to_datasheet("c1", "Bad", "A,B\n1,2\n", TableKind::Column, SubcolumnMode::RawReplicates(2), &CsvOptions::default());
    assert!(matches!(csv_res, Err(FormatError::Doc(DocError::IncompatibleSubcolumnMode { archetype: TableKind::Column, .. }))));
}

#[test]
fn r1_x1_02_wide_comma_bomb_csv_rejected_before_allocation() {
    for (label, payload) in [("single_row_600k", ",".repeat(600_000)), ("cumulative_50k_x_30", format!("{}\n", ",".repeat(50_000)).repeat(30))] {
        assert!(parse_delimited_records(&payload, &CsvOptions::default()).is_err(), "{label}");
    }
    let multi_row_bomb = format!("{}\n", ",".repeat(2_000)).repeat(200);
    assert!(import_csv_to_datasheet("bomb", "Bomb", &multi_row_bomb, TableKind::Xy, SubcolumnMode::Single, &CsvOptions::default()).is_err());
    assert_eq!(
        import_csv_to_datasheet("ok", "OK", "X,Y\n1,2\n3,4\n", TableKind::Xy, SubcolumnMode::Single, &CsvOptions::default())
            .unwrap()
            .archetype
            .row_count(),
        2
    );
}

#[test]
fn fa_sec04_04_result_csv_reexports_and_registry_refuse_failed_status() {
    let mut doc = ProjectDocument::new("Failed Export Check").unwrap();
    doc.add_data_sheet(col_sheet("d1", 2, 3)).unwrap();
    let failed = make_result_sheet(
        "r_fail",
        "d1",
        ResultStatus::Failed { code: ErrorCode::InsufficientData, message: String::from("at least 2 valid groups are required") },
    );
    doc.add_result_sheet(failed.clone()).unwrap();
    doc.active_sheet_id = Some(SheetId::from("r_fail"));

    assert!(matches!(ensure_result_sheet_csv_exportable(&failed), Err(FormatError::ExportRefused { .. })));
    let err_tab = try_export_result_tab_csv(&failed, &failed.tabs[0], &CsvOptions::csv()).unwrap_err();
    let err_tidy = try_export_result_sheet_tidy_csv(&failed, &CsvOptions::csv()).unwrap_err();
    assert!(matches!(err_tab, FormatError::ExportRefused { .. }) && err_tab.to_string().contains("r_fail"));
    assert!(!err_tab.to_string().contains("invalid import pipeline"));
    assert!(matches!(err_tidy, FormatError::ExportRefused { .. }));
    let msg = err_tidy.to_string();
    assert!(msg.contains("r_fail") && msg.contains("insufficient_data") && msg.contains("at least 2 valid groups are required"), "{msg}");

    let mut rs_only_doc = ProjectDocument::new("Failed Only").unwrap();
    rs_only_doc.result_sheets.push(failed.clone());
    let reg = FormatRegistry::default_registry();
    let explicit_opts = ExportOptions { sheet_id: Some(String::from("r_fail")), ..ExportOptions::default() };
    for fmt in ["csv", "tsv"] {
        let exp = reg.exporter_by_format(fmt).unwrap();
        for (src, opts) in [
            (ExportSource::ResultSheet(&failed), ExportOptions::default()),
            (ExportSource::Document(&doc), explicit_opts.clone()),
            (ExportSource::Document(&rs_only_doc), ExportOptions::default()),
        ] {
            assert!(matches!(exp.export_bytes(src, &opts), Err(FormatError::ExportRefused { .. })), "{fmt}");
        }
    }

    for (idx, status) in [ResultStatus::UpToDate, ResultStatus::Dirty].into_iter().enumerate() {
        let ok_rs = make_result_sheet(&format!("r_ok_{idx}"), "d1", status);
        ensure_result_sheet_csv_exportable(&ok_rs).unwrap();
        let tab_csv = try_export_result_tab_csv(&ok_rs, &ok_rs.tabs[0], &CsvOptions::csv()).unwrap();
        let tidy_csv = try_export_result_sheet_tidy_csv(&ok_rs, &CsvOptions::csv()).unwrap();
        assert!(tab_csv.contains("Alpha,3.25"));
        assert!(["summary", "Summary", "Mean", "Alpha", "3.25"].iter().all(|tok| tidy_csv.contains(tok)));
        assert_eq!(export_result_tab_csv(&ok_rs.tabs[0], &CsvOptions::csv()), tab_csv);
        assert_eq!(export_result_sheet_tidy_csv(&ok_rs, &CsvOptions::csv()), tidy_csv);

        let mut ok_doc = ProjectDocument::new("Valid Export Check").unwrap();
        ok_doc.add_data_sheet(col_sheet("d1", 2, 3)).unwrap();
        ok_doc.add_result_sheet(ok_rs.clone()).unwrap();
        for fmt in ["csv", "tsv"] {
            let exp = reg.exporter_by_format(fmt).unwrap();
            assert!(exp.export_bytes(ExportSource::ResultSheet(&ok_rs), &ExportOptions::default()).is_ok());
            assert!(exp.export_bytes(ExportSource::Document(&ok_doc), &ExportOptions::default()).is_ok());
        }
    }
}

#[test]
fn fa_sec04_09_excluded_text_cells_round_trip_losslessly_in_valid_csv() {
    let cases = [
        ("ctrl", "ctrl"),
        ("0012", "0012"),
        ("1.5", "1.5"),
        ("-42", "-42"),
        ("NA", "NA"),
        ("NaN", "NaN"),
        ("NULL", "NULL"),
        (".", "."),
        (" a ", " a "),
        ("", ""),
        ("a,b", "a,b"),
        ("line1\nline2", "line1\nline2"),
        ("say \"hi\"", "say \"hi\""),
        ("a*", "a*"),
        ("*a", "*a"),
        ("*", "*"),
        ("\"", "\""),
        ("=cmd", "=cmd"),
        ("1,5", "1,5"),
    ];
    let mut tbl = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, cases.len()).unwrap();
    for (i, t) in ["ExcludedText", "ExcludedNumber", "NormalText"].iter().enumerate() {
        tbl.data_sets[i].title = String::from(*t);
    }
    for (r, &(txt, _)) in cases.iter().enumerate() {
        tbl.data_sets[0].cells[r][0] = Cell::excluded_text(txt);
        tbl.data_sets[1].cells[r][0] = Cell::excluded_number((r as f64) + 1.5);
        tbl.data_sets[2].cells[r][0] = Cell::text(txt);
    }
    let sheet = DataSheet::new("d_ex", "Excluded", TableArchetype::Column(tbl)).unwrap();

    for (label, opts) in [("us_csv", CsvOptions::csv()), ("eu_semicolon", CsvOptions { delimiter: ';', decimal_separator: ',', ..CsvOptions::csv() })]
    {
        let exported = export_datasheet_to_csv(&sheet, &opts).unwrap();
        parse_delimited_records(&exported, &opts).unwrap_or_else(|e| panic!("{label} invalid CSV: {e}\n{exported}"));
        let re = import_csv_to_datasheet("d_re", "Re", &exported, TableKind::Column, SubcolumnMode::Single, &CsvOptions { header_rows: 1, ..opts })
            .unwrap();
        for (r, &(orig, expected)) in cases.iter().enumerate() {
            assert_eq!(re.cell(CellCoord::new(r, 0, 0)), Some(&Cell::excluded_text(expected)), "{label} excl text row {r}");
            assert_eq!(re.cell(CellCoord::new(r, 1, 0)), Some(&Cell::excluded_number((r as f64) + 1.5)), "{label} excl num row {r}");
            let exp_normal = if orig.starts_with(['=', '+', '-', '@', '\t', '\r']) {
                Cell::text(expected)
            } else if let Some(num) = curvebook_doc::parse_import_number(expected, opts.decimal_separator, opts.thousands_separator) {
                Cell::number(num)
            } else {
                Cell::text(expected)
            };
            assert_eq!(re.cell(CellCoord::new(r, 2, 0)), Some(&exp_normal), "{label} normal text row {r}");
        }
    }
}

#[test]
fn cb_087_and_cb_119_csv_genotype_labels_analysis_export_and_decimal_comma_p_values() {
    use curvebook_format::{
        export_datasheet_to_csv_with_neutralization, export_result_sheet_tidy_csv_for_analysis, try_export_result_sheet_tidy_csv_with_warnings,
    };

    let labels = ["+/+", "+/-", "-/-", "-RT", "+ control", "-ve", "=HYPERLINK(\"x\")", "@SUM(1+1)"];
    let mut mv = curvebook_doc::MultipleVariablesTable::new(2, labels.len()).unwrap();
    mv.variables[0].title = String::from("Genotype");
    mv.variables[1].title = String::from("DeltaCt");
    for (r, label) in labels.iter().enumerate() {
        mv.variables[0].cells[r] = Cell::text(*label);
        mv.variables[1].cells[r] = Cell::number(-3.0 + (r as f64));
    }
    let ds = DataSheet::new("mv_geno", "Genotypes", TableArchetype::MultipleVariables(mv)).unwrap();
    let csv_opts = CsvOptions::csv();

    // Spreadsheet-safe export quotes formula-like labels; CurveBook CSV import removes the single leading guard apostrophe.
    let guarded = export_datasheet_to_csv(&ds, &csv_opts).unwrap();
    assert!(guarded.contains("'+/+") && guarded.contains("'-/-") && guarded.contains("'-RT"));
    assert!(guarded.contains(",-3\n"), "numeric -3 must remain unguarded: {guarded}");
    let re = import_csv_to_datasheet("mv_geno_re", "Genotypes", &guarded, TableKind::MultipleVariables, SubcolumnMode::Single, &csv_opts).unwrap();
    let TableArchetype::MultipleVariables(ref re_mv) = re.archetype else { panic!("expected MV") };
    for (r, label) in labels.iter().enumerate() {
        assert_eq!(re_mv.variables[0].cells[r], Cell::text(*label), "row {r} must round-trip cleanly");
        assert_eq!(re_mv.variables[1].cells[r], Cell::number(-3.0 + (r as f64)));
    }

    // Opting out of neutralization exports exact raw labels with zero guard apostrophe.
    let unguarded = export_datasheet_to_csv_with_neutralization(&ds, &csv_opts, false).unwrap();
    assert!(!unguarded.contains("'+/+") && !unguarded.contains("'-/-") && unguarded.contains("+/+,-3\n"));

    // CB-087 + CB-119 on ResultSheet CSV exports.
    let mut res = crate::common::result_sheet_with_kind("r_cb", "data-1", AnalysisKind::OneWayAnova(OneWayAnovaSpec::default()));
    res.analysis.custom_title = Some(String::from("+/+ vs -/-"));
    res.status = ResultStatus::UpToDate;
    res.tabs.push(ResultTab {
        id: String::from("summary"),
        title: String::from("Summary"),
        kind: ResultTabKind::AnovaTable,
        column_headers: vec![String::from("+/+"), String::from("-/-")],
        row_labels: vec![String::from("-RT")],
        rows: vec![vec![
            ResultCell::Number { value: 0.9198, prefix: None, units: None },
            ResultCell::PValue { raw: 0.3774, formatted: String::from("0.3774"), stars: String::from("ns") },
        ]],
        footnotes: vec![],
    });
    let for_analysis = export_result_sheet_tidy_csv_for_analysis(&res, &csv_opts);
    assert!(for_analysis.contains("+/+ vs -/-") && !for_analysis.contains("'+/+ vs -/-"));

    let eu_opts = CsvOptions::european_csv();
    let (eu_tidy, _) = try_export_result_sheet_tidy_csv_with_warnings(&res, &eu_opts).unwrap();
    assert!(eu_tidy.contains("0,9198") && eu_tidy.contains("0,3774 (ns)"), "expected decimal comma P-value: {eu_tidy}");
    assert!(!eu_tidy.contains("0.3774"), "decimal point leaked into decimal-comma P-value export: {eu_tidy}");
}

#[test]
fn fa_sec04_10_export_result_sheet_json_rejects_non_finite_analysis_floats() {
    let mut nl_spec = NonlinearFitSpec::new("one_site_binding");
    nl_spec.parameter_rules.push(param_rule("Bmax", ParameterScope::Constant(f64::NEG_INFINITY)));
    let bad_kinds = [
        ("r_lin", AnalysisKind::LinearRegression(LinearRegressionSpec { plot_x_min: Some(f64::NAN), ..Default::default() })),
        (
            "r_norm",
            AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
                zero_anchor: NormalizeAnchor::FixedValue(f64::INFINITY),
                hundred_anchor: NormalizeAnchor::ColumnMax,
                output_percent: true,
                per_data_set: true,
            }),
        ),
        ("r_nl", AnalysisKind::NonlinearRegression(Box::new(nl_spec))),
    ];

    let reg = FormatRegistry::default_registry();
    let json_exporter = reg.exporter_by_format("json").unwrap();
    for (id, kind) in bad_kinds {
        let mut bad = make_result_sheet(id, "d1", ResultStatus::UpToDate);
        bad.analysis.kind = kind;
        assert!(matches!(export_result_sheet_json(&bad, false), Err(FormatError::NonFiniteFloat { .. })), "direct {id}");
        assert!(
            matches!(json_exporter.export_bytes(ExportSource::ResultSheet(&bad), &ExportOptions::default()), Err(FormatError::NonFiniteFloat { .. })),
            "registry {id}"
        );
    }
    assert!(export_result_sheet_json(&make_result_sheet("r_good", "d1", ResultStatus::UpToDate), false).is_ok());
}

#[test]
fn quoted_and_unquoted_csv_numeric_fields_import_identically() {
    let opts = CsvOptions::csv();
    let unquoted = "Control,Treated\n4.1,5.9\n3.8,6.2\n4.4,6.1\n";
    let quoted = "\"Control\",\"Treated\"\n\"4.1\",\"5.9\"\n\"3.8\",\"6.2\"\n\"4.4\",\"6.1\"\n";
    let ds_u = import_csv_to_datasheet("u", "Unquoted", unquoted, TableKind::Column, SubcolumnMode::Single, &opts).unwrap();
    let ds_q = import_csv_to_datasheet("q", "Quoted", quoted, TableKind::Column, SubcolumnMode::Single, &opts).unwrap();
    let TableArchetype::Column(ref col_u) = ds_u.archetype else { panic!("expected Column") };
    let TableArchetype::Column(ref col_q) = ds_q.archetype else { panic!("expected Column") };
    assert_eq!(col_u.data_sets, col_q.data_sets);

    // Quoted missing sentinels and non-numeric strings remain text while quoted numbers become numbers.
    let mixed = "Val\n\"NA\"\n\".\"\n\"NULL\"\n\"NaN\"\n\"\"\n\"label\"\n\"42.5\"\n";
    let ds_m = import_csv_to_datasheet("m", "Mixed", mixed, TableKind::Column, SubcolumnMode::Single, &opts).unwrap();
    let TableArchetype::Column(ref col_m) = ds_m.archetype else { panic!("expected Column") };
    assert_eq!(
        col_m.data_sets[0].cells,
        vec![
            vec![Cell::text("NA")],
            vec![Cell::text(".")],
            vec![Cell::text("NULL")],
            vec![Cell::text("NaN")],
            vec![Cell::text("")],
            vec![Cell::text("label")],
            vec![Cell::number(42.5)],
        ]
    );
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
    let mut ctrl_zip = curvebook_format::ZipWriter::new();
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
