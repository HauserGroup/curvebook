//! Delimited-text (`.csv`/`.tsv`) import/export hardening, `.xlsx` registry wiring, range/window/
//! split/row-match filters, formula-injection neutralization, and quote-aware round-trip tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::float_cmp, clippy::panic)]

use std::error::Error;
use std::path::Path;

use crate::common::{build_archive_zip, col_sheet, make_result_sheet, param_rule};
use curvebook_doc::{
    AnalysisKind, CURRENT_SCHEMA_VERSION, Cell, CellCoord, CellValue, ChecklistItem, ChecklistStatus, ColumnDesignHint, ColumnEqualsFilter,
    ColumnTable, ConstantValue, CurveSamplePoint, DataSheet, DocError, ErrorCode, FittedCurveOverlay, ImportFilterSpec, LinearRegressionSpec,
    NonlinearFitSpec, NormalizeAnchor, OneWayAnovaSpec, PairwiseComparisonRecord, ParameterScope, PartsOfWholeTable, ProjectDocument, ResultCell,
    ResultScalarEntry, ResultStatus, ResultTab, ResultTabKind, SheetId, SubcolumnMode, TableArchetype, TableKind, TransformAnalysisSpec, XColumnMode,
    XyTable,
};
use curvebook_format::{
    CsvFilteredImportSpec, CsvOptions, ExportOptions, ExportSource, FormatError, FormatKind, FormatRegistry, ImportWarningKind,
    decode_delimited_text_bytes, ensure_result_sheet_csv_exportable, export_datasheet_to_csv, export_result_sheet_json, export_result_sheet_tidy_csv,
    export_result_tab_csv, import_csv_sheets_with_filter, import_csv_to_datasheet, open_project_bytes, parse_delimited_records, save_project_bytes,
    try_export_result_sheet_tidy_csv, try_export_result_tab_csv,
};

type TestResult = Result<(), Box<dyn Error>>;

#[test]
fn xlsx_registry_resolves_xlsx_descriptor() {
    let reg = FormatRegistry::default_registry();
    let importer = reg.importer_for_path(Path::new("plate_run.xlsx")).unwrap();
    assert_eq!((importer.descriptor().id, importer.descriptor().kind), ("xlsx", FormatKind::ForeignProject));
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
        &CsvFilteredImportSpec {
            target_kind: TableKind::Xy,
            subcolumn_mode: SubcolumnMode::Single,
            opts: &CsvOptions::csv(),
            filter: &bad_filter,
            split_by_column: Some(0),
            extract_preamble_info: true,
        },
    );
    assert!(matches!(conflict, Err(FormatError::InvalidPipeline { .. })));

    let res = import_csv_sheets_with_filter(
        "run1",
        "Kinetic CSV",
        raw_csv,
        &CsvFilteredImportSpec {
            target_kind: TableKind::Xy,
            subcolumn_mode: SubcolumnMode::Single,
            opts: &CsvOptions::csv(),
            filter: &filter,
            split_by_column: Some(0),
            extract_preamble_info: true,
        },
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
        &CsvFilteredImportSpec {
            target_kind: TableKind::Xy,
            subcolumn_mode: SubcolumnMode::Single,
            opts: &CsvOptions::european_csv(),
            filter: &eu_filter,
            split_by_column: None,
            extract_preamble_info: true,
        },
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
        &CsvFilteredImportSpec {
            target_kind: TableKind::Xy,
            subcolumn_mode: SubcolumnMode::Single,
            opts: &CsvOptions::csv(),
            filter: &ImportFilterSpec { decimate_every_k: Some(2), ..ImportFilterSpec::default() },
            split_by_column: Some(0),
            extract_preamble_info: false,
        },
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
        &CsvFilteredImportSpec {
            target_kind: TableKind::Xy,
            subcolumn_mode: SubcolumnMode::Single,
            opts: &CsvOptions::csv(),
            filter: &ImportFilterSpec {
                decimate_every_k: Some(2),
                row_match: Some(ColumnEqualsFilter { column: 0, equals: String::from("Ch2"), drop_column: true }),
                ..ImportFilterSpec::default()
            },
            split_by_column: None,
            extract_preamble_info: false,
        },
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
        ci_lower: None,
        ci_upper: None,
        ci_coverage: None,
        standard_error: None,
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
    // On explicit numeric archetypes (`Column`), RFC-4180 quotes are transport quoting so whole-field
    // numeric tokens ("007", "1e3") parse as numbers while sentinels/strings remain text.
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

    // On untyped `MultipleVariables` CSV columns (F35), leading-zero integer tokens (`"007"`, `"00123"`,
    // `"+0042"`, `"-0042"`, `"0042*"`) stay verbatim `Text` and infer `Categorical`, whereas `"0"`, `"-0"`,
    // `"0.5"`, `"0,5"`, and `"0e3"` remain numeric (`Continuous`).
    let mv_csv = "ID,Signed,Starred,Zeros\n\"007\",+0042,0042*,0\n00123,-0042,0007,-0\n0042,\u{2212}0001,0099,0.5\n,,0000,0e3\n";
    let mv_res = import_csv_sheets_with_filter(
        "mv-lz",
        "MV Leading Zeros",
        mv_csv,
        &CsvFilteredImportSpec {
            target_kind: TableKind::MultipleVariables,
            subcolumn_mode: SubcolumnMode::Single,
            opts: &opts,
            filter: &ImportFilterSpec::default(),
            split_by_column: None,
            extract_preamble_info: false,
        },
    )
    .unwrap();
    let TableArchetype::MultipleVariables(ref mv) = mv_res.sheets[0].archetype else { panic!("expected MultipleVariables") };
    assert_eq!(mv.variables[0].role, curvebook_doc::VariableRole::Categorical);
    assert_eq!(
        mv.variables[0].cells.iter().cloned().collect::<Vec<_>>(),
        vec![Cell::text("007"), Cell::text("00123"), Cell::text("0042"), Cell::empty()]
    );
    assert_eq!(mv.variables[1].role, curvebook_doc::VariableRole::Categorical);
    assert_eq!(
        mv.variables[1].cells.iter().cloned().collect::<Vec<_>>(),
        vec![Cell::text("+0042"), Cell::text("-0042"), Cell::text("\u{2212}0001"), Cell::empty()]
    );
    assert_eq!(mv.variables[2].role, curvebook_doc::VariableRole::Categorical);
    assert_eq!(
        mv.variables[2].cells.iter().cloned().collect::<Vec<_>>(),
        vec![Cell::text("0042*"), Cell::text("0007"), Cell::text("0099"), Cell::text("0000")]
    );
    assert!(mv_res.warnings.iter().any(|w| w.message.contains("Starred") && w.message.contains("1 trailing-asterisk")));
    assert_eq!(mv.variables[3].role, curvebook_doc::VariableRole::Continuous);
    assert_eq!(mv.variables[3].cells.iter().map(|c| c.active_number()).collect::<Vec<_>>(), vec![Some(0.0), Some(-0.0), Some(0.5), Some(0.0)]);
    let eu_mv = import_csv_to_datasheet(
        "mv-eu-lz",
        "EU MV",
        "Batch;Dec\n007;0,5\n0042;0\n",
        TableKind::MultipleVariables,
        SubcolumnMode::Single,
        &CsvOptions::european_csv(),
    )
    .unwrap();
    let TableArchetype::MultipleVariables(ref eu_mv_t) = eu_mv.archetype else { panic!("expected MultipleVariables") };
    assert_eq!(eu_mv_t.variables[0].role, curvebook_doc::VariableRole::Categorical);
    assert_eq!(eu_mv_t.variables[0].cells.iter().cloned().collect::<Vec<_>>(), vec![Cell::text("007"), Cell::text("0042")]);
    assert_eq!(eu_mv_t.variables[1].role, curvebook_doc::VariableRole::Continuous);
    assert_eq!(eu_mv_t.variables[1].cells.iter().cloned().collect::<Vec<_>>(), vec![Cell::number(0.5), Cell::number(0.0)]);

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
fn multivar_categorical_excluded_text_round_trips_as_excluded_through_csv() {
    let mut mv = curvebook_doc::MultipleVariablesTable::new(2, 3).unwrap();
    mv.variables[0].title = String::from("Group");
    mv.variables[1].title = String::from("Value");
    mv.variables[0].cells = vec![Cell::text("ctrl"), Cell::text("drug"), Cell::excluded_text("ctrl")].into();
    mv.variables[1].cells = vec![Cell::number(1.0), Cell::number(2.0), Cell::number(3.0)].into();
    mv.variables[0].refresh_inferred_role();
    mv.variables[1].refresh_inferred_role();
    let sheet = DataSheet::new("mv_ex", "MV Excluded", TableArchetype::MultipleVariables(mv)).unwrap();

    let opts = CsvOptions::csv();
    let exported = export_datasheet_to_csv(&sheet, &opts).unwrap();
    let re = import_csv_to_datasheet("mv_re", "MV Re", &exported, TableKind::MultipleVariables, SubcolumnMode::Single, &opts).unwrap();
    let TableArchetype::MultipleVariables(re_mv) = &re.archetype else { panic!("expected MultipleVariables") };
    assert_eq!(re_mv.variables[0].cells[0], Cell::text("ctrl"));
    assert_eq!(re_mv.variables[0].cells[1], Cell::text("drug"));
    assert_eq!(re_mv.variables[0].cells[2], Cell::excluded_text("ctrl"));
}

#[test]
fn csv_column_role_overrides_preserve_literal_text_without_coercion() {
    use std::collections::BTreeMap;

    use curvebook_doc::{ImportFilterSpec, VariableRole};
    use curvebook_format::import_csv_sheets_with_filter_and_roles;

    let mut roles = BTreeMap::new();
    roles.insert(0_usize, VariableRole::Categorical);
    roles.insert(1_usize, VariableRole::Continuous);

    // Dot-decimal CSV: column 0 overridden to Categorical keeps every token verbatim as active Text.
    let csv = "ID,Concentration\n00123,1.5\n1e2,oops\nNA,3.25\n*tag,4.0\n";
    let res = import_csv_sheets_with_filter_and_roles(
        "mv-dot",
        "Dot MV",
        csv,
        &CsvFilteredImportSpec {
            target_kind: TableKind::MultipleVariables,
            subcolumn_mode: SubcolumnMode::Single,
            opts: &CsvOptions::csv(),
            filter: &ImportFilterSpec::default(),
            split_by_column: None,
            extract_preamble_info: false,
        },
        Some(&roles),
    )
    .unwrap();
    let TableArchetype::MultipleVariables(mv) = &res.sheets[0].archetype else { panic!("expected MultipleVariables") };
    assert_eq!(mv.variables[0].role, VariableRole::Categorical);
    assert!(!mv.variables[0].role_inferred);
    assert_eq!(mv.variables[0].cells.as_slice(), &[Cell::text("00123"), Cell::text("1e2"), Cell::text("NA"), Cell::text("*tag")]);
    assert_eq!(mv.variables[1].role, VariableRole::Continuous);
    assert_eq!(mv.variables[1].cells[0], Cell::number(1.5));
    assert_eq!(mv.variables[1].cells[1], Cell::text("oops"));

    // Semicolon / decimal-comma locale matches identically.
    let mut eu_opts = CsvOptions::csv();
    eu_opts.delimiter = ';';
    eu_opts.decimal_separator = ',';
    let eu_csv = "ID;Concentration\n00123;1,5\n1e2;bad\n";
    let eu_res = import_csv_sheets_with_filter_and_roles(
        "mv-eu",
        "EU MV",
        eu_csv,
        &CsvFilteredImportSpec {
            target_kind: TableKind::MultipleVariables,
            subcolumn_mode: SubcolumnMode::Single,
            opts: &eu_opts,
            filter: &ImportFilterSpec::default(),
            split_by_column: None,
            extract_preamble_info: false,
        },
        Some(&roles),
    )
    .unwrap();
    let TableArchetype::MultipleVariables(eu_mv) = &eu_res.sheets[0].archetype else { panic!("expected MultipleVariables") };
    assert_eq!(eu_mv.variables[0].cells.as_slice(), &[Cell::text("00123"), Cell::text("1e2")]);
    assert_eq!(eu_mv.variables[1].cells[0], Cell::number(1.5));
    assert_eq!(eu_mv.variables[1].cells[1], Cell::text("bad"));
}
