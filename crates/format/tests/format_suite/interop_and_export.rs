use crate::common::{
    ExternalArchiveZipBuilder, build_zip_entries, col_sheet, make_result_sheet, pzfx_doc, pzfx_tables, result_sheet_with_kind, rnum,
    xlsx_single_sheet_zip,
};
use curvebook_doc::{
    AnalysisKind, Cell, CellCoord, CellValue, ChecklistItem, ChecklistStatus, CiBound, CurveSamplePoint, FittedCurveOverlay, OneWayAnovaSpec,
    PairwiseComparisonRecord, ResultCell, ResultProvenance, ResultScalarEntry, ResultSheet, ResultStatus, ResultTab, ResultTabKind, SheetId,
    SourceCellId, SubcolumnMode, TableArchetype, TableKind, VariableRole,
};
use curvebook_format::xml::decode_xml_entities;
use curvebook_format::{
    CsvOptions, FormatError, ImportWarningKind, XmlLimits, ZipLimits, export_result_sheet_json, export_result_sheet_tidy_csv,
    export_result_sheet_tidy_csv_with_neutralization, export_result_tab_csv, export_result_tab_csv_with_neutralization, import_prism_bytes,
    import_prism_bytes_with_limits, import_pzfx_str, import_xlsx_bytes, parse_delimited_records, parse_xml, parse_xml_with_limits,
    try_export_result_sheet_tidy_csv, write_delimited_records,
};
use serde_json::json;

#[test]
fn xml_parser_handles_bom_comments_cdata_entities_and_security_bounds() {
    let xml = "\u{FEFF}<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!-- lead comment -->\n<Root attr=\"a &amp; b\">\n  <Title>Conc (10<sup>-6</sup> M)</Title>\n  <Raw><![CDATA[<tag> & &#65;]]></Raw>\n  <Glyph>&#x3B1; &lt; 0.05 &apos;ok&apos; &quot;1&quot;</Glyph>\n</Root>";
    let root = parse_xml(xml).unwrap();
    assert_eq!(root.attr("attr"), Some("a & b"));
    assert_eq!(root.first_child("Title").unwrap().plain_text(), "Conc (10-6 M)");
    assert_eq!(root.first_child("Raw").unwrap().plain_text(), "<tag> & &#65;");
    assert_eq!(root.first_child("Glyph").unwrap().plain_text(), "α < 0.05 'ok' \"1\"");

    assert!(matches!(parse_xml("<!DOCTYPE foo [<!ENTITY bar \"baz\">]><Root/>"), Err(FormatError::XmlParse { .. })));
    let limits = XmlLimits { max_bytes: 4096, max_depth: 3, max_nodes: 100 };
    assert!(matches!(parse_xml_with_limits("<A><B><C><D/></C></B></A>", limits), Err(FormatError::XmlDepthExceeded { depth: 4, max: 3 })));

    // NUL and forbidden XML 1.0 C0/nonchar entities rejected everywhere; whitespace refs accepted.
    for bad in ["&#0;", "&#x0;", "&#x00;", "&#1;", "&#8;", "&#11;", "&#x0C;", "&#31;", "&#xFFFE;", "&#xFFFF;"] {
        assert!(matches!(decode_xml_entities(bad, 0), Err(FormatError::XmlParse { .. })), "{bad}");
        assert!(matches!(parse_xml(&format!("<Root>{bad}</Root>")), Err(FormatError::XmlParse { .. })), "{bad}");
    }
    let bad_pzfx =
        pzfx_tables("<Table TableType=\"OneWay\"><Title>T</Title><YColumn><Title>A</Title><Subcolumn><d>Dose&#0;1</d></Subcolumn></YColumn></Table>");
    assert!(matches!(import_pzfx_str(&bad_pzfx), Err(FormatError::XmlParse { .. })));
    let bad_xlsx = xlsx_single_sheet_zip("Nul", r#"<row r="1"><c r="A1" t="inlineStr"><is><t>Sample&#x0;A</t></is></c></row>"#);
    assert!(matches!(import_xlsx_bytes(&bad_xlsx), Err(FormatError::XmlParse { .. })));
    assert_eq!(parse_xml("<Root>a&#9;b&#10;c&#13;d&#32;e</Root>").unwrap().plain_text(), "a\tb\nc\rd e");
}

fn interchange_table_fixture() -> String {
    pzfx_doc(
        r#"<Title>Multi-Table Assay</Title>
  <InfoSequence><Info ID="info-main"><Title>Experiment Metadata</Title>
    <Constant><Name>HotNM</Name><Value>2.5</Value><Units>nM</Units></Constant>
    <Constant><Name>Buffer</Name><Value>HEPES pH 7.4</Value></Constant>
    <Notes>All assays performed in triplicate.</Notes>
  </Info></InfoSequence>
  <TableSequence>
    <Table ID="t-xy" TableType="XY" XFormat="numbers" YFormat="replicates" Replicates="2">
      <Title>Dose Response (10<sup>-6</sup> M)</Title>
      <RowTitlesColumn><Subcolumn><d>Low</d><d>High</d></Subcolumn></RowTitlesColumn>
      <XColumn><Title>Conc</Title><Subcolumn><d>1.0</d><d>10.0</d></Subcolumn></XColumn>
      <YColumn><Title>Wildtype</Title><Subcolumn><d>12.5</d><d>80.0</d></Subcolumn><Subcolumn><d Excluded="1">999.0</d><d>82.0</d></Subcolumn></YColumn>
    </Table>
    <Table ID="t-col" TableType="OneWay"><Title>Treatment Groups</Title>
      <YColumn><Title>Control</Title><Subcolumn><d>5.1</d><d>5.3</d></Subcolumn></YColumn>
      <YColumn><Title>Drug</Title><Subcolumn><d>9.4</d><d Excluded="true">99.0</d></Subcolumn></YColumn>
    </Table>
    <Table ID="t-grp" TableType="TwoWay" YFormat="SD"><Title>Factorial Assay</Title>
      <RowTitlesColumn><Subcolumn><d>24h</d></Subcolumn></RowTitlesColumn>
      <YColumn><Title>Vehicle</Title><Subcolumn><d>10</d></Subcolumn><Subcolumn><d>1.2</d></Subcolumn><Subcolumn><d>6</d></Subcolumn></YColumn>
    </Table>
    <Table ID="t-cont" TableType="Contingency"><Title>Responder Counts</Title>
      <RowTitlesColumn><Subcolumn><d>Exposed</d><d>Unexposed</d></Subcolumn></RowTitlesColumn>
      <YColumn><Title>Positive</Title><Subcolumn><d>14</d><d>3</d></Subcolumn></YColumn>
      <YColumn><Title>Negative</Title><Subcolumn><d>6</d><d>17</d></Subcolumn></YColumn>
    </Table>
    <Table ID="t-surv" TableType="Survival"><Title>Kaplan-Meier</Title>
      <XColumn><Title>Days</Title><Subcolumn><d>5</d><d>12</d></Subcolumn></XColumn>
      <YColumn><Title>Cohort A</Title><Subcolumn><d>1</d><d>0</d></Subcolumn></YColumn>
    </Table>
    <Table ID="t-pow" TableType="PartsOfWhole"><Title>Cell Fractions</Title>
      <RowTitlesColumn><Subcolumn><d>CD4+</d><d>CD8+</d></Subcolumn></RowTitlesColumn>
      <YColumn><Title>Count</Title><Subcolumn><d>45</d><d>55</d></Subcolumn></YColumn>
    </Table>
    <Table ID="t-mv" TableType="MultipleVariables"><Title>Patient Cohort</Title>
      <YColumn><Title>Cohort</Title><Subcolumn><d>A</d><d>B</d></Subcolumn></YColumn>
      <YColumn><Title>Age</Title><Subcolumn><d>42</d><d>58</d></Subcolumn></YColumn>
    </Table>
    <Table ID="t-nest" TableType="Nested" Replicates="2"><Title>Animal Replicates</Title>
      <YColumn><Title>WT</Title><Subcolumn><d>1.1</d><d>1.2</d></Subcolumn><Subcolumn><d>1.3</d><d>1.4</d></Subcolumn></YColumn>
    </Table>
    <Table ID="t-unk" TableType="CustomFuture"><Title>Fallback</Title><YColumn><Title>A</Title><Subcolumn><d>1</d></Subcolumn></YColumn></Table>
  </TableSequence>
  <AnalysisSequence><Analysis ID="an-1"/></AnalysisSequence>"#,
    )
}

#[test]
fn pzfx_importer_covers_all_eight_table_types_exclusions_and_info_constants() {
    let report = import_pzfx_str(&interchange_table_fixture()).unwrap();
    let doc = &report.document;
    assert_eq!((doc.title.as_str(), doc.info_sheets.len(), doc.data_sheets.len()), ("Multi-Table Assay", 1, 9));
    assert_eq!(doc.info_sheets[0].get_constant("HotNM").unwrap().value.as_finite_f64(), Some(2.5));
    assert_eq!(doc.data_sheets[0].title, "Dose Response (10<sup>-6</sup> M)");

    let TableArchetype::Xy(xy) = &doc.data_sheets[0].archetype else { panic!("expected XY") };
    let excl = xy.data_sets[0].cell(0, 1).unwrap();
    assert_eq!(
        (xy.y_subcolumn_mode, excl.active_number(), excl.excluded, excl.value.finite_f64()),
        (SubcolumnMode::RawReplicates(2), None, true, Some(999.0))
    );

    let expected_kinds = [
        TableKind::Xy,
        TableKind::Column,
        TableKind::Grouped,
        TableKind::Contingency,
        TableKind::Survival,
        TableKind::PartsOfWhole,
        TableKind::MultipleVariables,
        TableKind::Nested,
    ];
    for (idx, expected) in expected_kinds.iter().enumerate() {
        assert_eq!(doc.data_sheets[idx].kind(), *expected, "sheet {idx}");
    }
    let TableArchetype::MultipleVariables(mv) = &doc.data_sheets[6].archetype else { panic!("expected MV") };
    assert_eq!((mv.variables[0].role, mv.variables[1].role), (VariableRole::Categorical, VariableRole::Continuous));
    assert!(report.warnings.iter().any(|w| w.kind == ImportWarningKind::UnsupportedTableType));
    assert!(report.warnings.iter().any(|w| w.kind == ImportWarningKind::IgnoredSection));
}

#[test]
fn export_fidelity_interchange_reopens_all_table_archetypes() {
    use curvebook_format::prism::export_prism_bytes;
    use curvebook_format::pzfx::{export_pzfx_bytes, import_pzfx_bytes};

    let mut source = import_pzfx_str(&interchange_table_fixture()).unwrap().document;
    source.data_sheets.truncate(8); // The ninth table deliberately has an unknown external type.
    let pzfx = export_pzfx_bytes(&source).expect("eight supported table archetypes must export to .pzfx");
    let prism = export_prism_bytes(&source).expect("eight supported table archetypes must export to .prism");
    let reopened = [
        (".pzfx", import_pzfx_bytes(&pzfx.bytes).expect("exported .pzfx must reopen").document),
        (".prism", import_prism_bytes(&prism.bytes).expect("exported .prism must reopen").document),
    ];
    for (format, document) in reopened {
        assert_eq!(document.data_sheets.len(), source.data_sheets.len(), "{format}: exported sheet count");
        for (original, restored) in source.data_sheets.iter().zip(&document.data_sheets) {
            let label = &original.title;
            let original_table = &original.archetype;
            let restored_table = &restored.archetype;
            assert_eq!(restored.kind(), original.kind(), "{format}: {label}: table kind");
            assert_eq!(restored.title, *label, "{format}: sheet title");
            assert_eq!(restored_table.row_count(), original_table.row_count(), "{format}: {label}: row count");
            assert_eq!(restored_table.column_count(), original_table.column_count(), "{format}: {label}: column count");
            for row in 0..original_table.row_count() {
                for col in 0..original_table.column_count() {
                    for subcol in 0..3 {
                        let coord = CellCoord { row, col, subcol };
                        let signature = |cell: &Cell| (cell.value.clone(), cell.excluded);
                        assert_eq!(
                            restored_table.data_cell(coord).map(signature),
                            original_table.data_cell(coord).map(signature),
                            "{format}: {label}: data at {coord:?}"
                        );
                    }
                }
                let signature = |cell: &Cell| (cell.value.clone(), cell.excluded);
                assert_eq!(
                    restored_table.x_or_time_cell(row, 0).map(signature),
                    original_table.x_or_time_cell(row, 0).map(signature),
                    "{format}: {label}: X/time at row {row}"
                );
            }
        }
    }
}

#[test]
fn prism_zip_importer_reads_csv_json_and_warns_on_unknown_binary_chunks() {
    let manifest = serde_json::to_vec(&json!({
        "title": "External Container Assay",
        "sheets": [{ "id": "sheet-xy", "title": "Kinetic Trace", "kind": "XY", "subcolumn_mode": "Single", "csv_path": "data/kinetics.csv" }]
    }))
    .unwrap();
    let info = serde_json::to_vec(
        &json!({ "id": "info-1", "title": "Notes", "constants": { "Km": 12.5, "Operator": "A. Researcher" }, "notes": "Imported cleanly" }),
    )
    .unwrap();
    let zip_bytes = build_zip_entries(&[
        ("manifest.json", &manifest),
        ("data/kinetics.csv", b"Time,Signal\n0,1.0\n5,4.2*\n10,9.5\n"),
        ("info/info.json", &info),
        ("chunks/raw.arrow", &[0xDE, 0xAD, 0xBE, 0xEF]),
        ("scripts/plot.py", b"print('hi')"),
    ]);

    let report = import_prism_bytes(&zip_bytes).unwrap();
    assert_eq!(
        (report.document.title.as_str(), report.document.info_sheets.len(), report.document.data_sheets.len()),
        ("External Container Assay", 1, 1)
    );
    assert_eq!(report.document.info_sheets[0].get_constant("Km").unwrap().value.as_finite_f64(), Some(12.5));
    let TableArchetype::Xy(xy) = &report.document.data_sheets[0].archetype else { panic!("expected XY") };
    assert!(xy.data_sets[0].cell(1, 0).unwrap().excluded);
    assert_eq!(report.warnings.len(), 2);
    assert!(report.warnings.iter().all(|w| w.kind == ImportWarningKind::UnsupportedChunk));

    let tight = ZipLimits { max_entries: 2, max_total_uncompressed_bytes: 1024 * 1024, max_entry_uncompressed_bytes: 1024 * 1024 };
    assert!(matches!(import_prism_bytes_with_limits(&zip_bytes, tight), Err(FormatError::ZipBomb { .. })));
}

#[test]
fn result_sheet_tidy_csv_and_structured_json_export() {
    let mut res = result_sheet_with_kind("anova-1", "data-1", AnalysisKind::OneWayAnova(OneWayAnovaSpec::default()));
    res.status = ResultStatus::UpToDate;
    res.scalars.push(ResultScalarEntry { key: String::from("R2"), data_set_index: None, value: 0.942, units: None });
    res.tabs.push(ResultTab {
        id: String::from("summary"),
        title: String::from("ANOVA Summary"),
        kind: ResultTabKind::AnovaTable,
        column_headers: vec![String::from("F"), String::from("P value"), String::from("95% CI"), String::from("Significant")],
        row_labels: vec![String::from("Treatment")],
        rows: vec![vec![
            rnum(18.4),
            ResultCell::PValue { raw: 0.000_032, formatted: String::from("< 0.0001"), stars: String::from("****") },
            ResultCell::ConfidenceInterval { lower: CiBound::Finite(2.1), upper: CiBound::Open },
            ResultCell::Boolean(true),
        ]],
        footnotes: vec![],
    });
    res.pairwise_comparisons.push(PairwiseComparisonRecord {
        group_a: 0,
        group_b: 1,
        label_a: String::from("Control"),
        label_b: String::from("Treated"),
        estimate_diff: Some(4.5),
        raw_p_or_q: 0.0021,
        is_fdr_q: false,
        significant: true,
        ci_lower: None,
        ci_upper: None,
        ci_coverage: None,
        standard_error: None,
    });
    res.fitted_curves.push(FittedCurveOverlay {
        data_set_index: 0,
        equation_id: String::from("four_pl"),
        converged: true,
        ambiguous: false,
        points: vec![CurveSamplePoint { x: -7.0, y: 50.0, ci_lower: Some(45.0), ci_upper: Some(55.0), pred_lower: None, pred_upper: None }],
    });
    res.checklist.push(ChecklistItem {
        assumption: String::from("Normality of residuals"),
        status: ChecklistStatus::Pass,
        diagnostic_metric: Some(String::from("W = 0.98")),
        explanation: String::from("Residuals consistent with Gaussian distribution"),
        remediation: None,
    });

    let opts = CsvOptions::csv();
    let tab_rows = parse_delimited_records(&export_result_tab_csv(&res.tabs[0], &opts), &opts).unwrap();
    assert_eq!(
        (tab_rows.len(), tab_rows[1][0].as_str(), tab_rows[1][2].as_str(), tab_rows[1][3].as_str()),
        (2, "Treatment", "< 0.0001 (****)", "[2.1, Open]")
    );

    let tidy_rows = parse_delimited_records(&export_result_sheet_tidy_csv(&res, &opts), &opts).unwrap();
    assert_eq!(tidy_rows.len(), 9);
    assert!(tidy_rows.iter().any(|r| r[2] == "tab_cell" && r[12] == "0.000032"));
    assert!(tidy_rows.iter().any(|r| r[2] == "scalar" && r[6] == "R2" && r[9] == "0.942"));
    assert!(tidy_rows.iter().any(|r| r[2] == "pairwise_comparison" && r[16] == "true"));
    assert!(tidy_rows.iter().any(|r| r[2] == "curve_point" && r[14] == "45"));
    assert!(tidy_rows.iter().any(|r| r[2] == "checklist" && r[17] == "Pass"));

    for options in [CsvOptions::csv(), CsvOptions::tsv()] {
        let headerless = CsvOptions { include_column_titles: false, ..options.clone() };
        for (with_header, without_header) in [
            (export_result_tab_csv(&res.tabs[0], &options), export_result_tab_csv(&res.tabs[0], &headerless)),
            (export_result_sheet_tidy_csv(&res, &options), export_result_sheet_tidy_csv(&res, &headerless)),
        ] {
            let full = parse_delimited_records(&with_header, &options).unwrap();
            let body = parse_delimited_records(&without_header, &headerless).unwrap();
            assert_eq!(body.as_slice(), &full[1..], "omitting titles must remove only the first row");
        }
    }

    let parsed: serde_json::Value = serde_json::from_str(&export_result_sheet_json(&res, true).unwrap()).unwrap();
    assert_eq!((&parsed["id"], &parsed["scalars"][0]["key"]), (&json!("anova-1"), &json!("R2")));
}

#[test]
fn prism_zip_importer_uses_neutral_default_title_when_manifest_title_missing() {
    let zip = build_zip_entries(&[("manifest.json", br#"{"title":"   "}"#), ("data/values.csv", b"Group,Response\nA,1.5\nB,2.5\n")]);
    assert_eq!(import_prism_bytes(&zip).unwrap().document.title, "Imported Project");
}

#[test]
fn result_exports_preserve_outliers_pred_bands_footnotes_and_analyzable_data() {
    let mut rs = make_result_sheet("fit-rout", "data-1", ResultStatus::UpToDate);
    rs.tabs[0].footnotes = vec![String::from("ROUT Q = 1%"), String::from("=formula_note")];
    rs.fitted_curves.push(FittedCurveOverlay {
        data_set_index: 0,
        equation_id: String::from("four_pl"),
        converged: true,
        ambiguous: false,
        points: vec![CurveSamplePoint {
            x: -7.0,
            y: 50.0,
            ci_lower: Some(45.0),
            ci_upper: Some(55.0),
            pred_lower: Some(35.0),
            pred_upper: Some(65.0),
        }],
    });
    rs.eliminated_outliers.push(SourceCellId { sheet_id: SheetId::new("data-1"), row: 2, col: 0, subcol: 1 });
    let mut cleaned = col_sheet("fit-rout-cleaned", 1, 1);
    cleaned.set_cell(CellCoord::new(0, 0, 0), Cell::number(42.0)).unwrap();
    rs.analyzable_data = Some(cleaned);

    let opts = CsvOptions::csv();
    let tidy = parse_delimited_records(&export_result_sheet_tidy_csv(&rs, &opts), &opts).unwrap();
    assert_eq!((tidy[0].len(), tidy[0][19].as_str(), tidy[0][20].as_str(), tidy[0][21].as_str()), (22, "pred_lower", "pred_upper", "provenance"));
    assert!(tidy.iter().all(|r| r.len() == 22));
    assert!(tidy.iter().any(|r| r[2] == "curve_point" && r[14] == "45" && r[15] == "55" && r[19] == "35" && r[20] == "65" && r[21] == "computed"));
    assert!(tidy.iter().any(|r| r[2] == "tab_footnote" && r[3] == "summary" && r[8] == "ROUT Q = 1%"));
    assert!(tidy.iter().any(|r| r[2] == "tab_footnote" && r[8] == "'=formula_note"));
    assert!(tidy.iter().any(|r| r[2] == "eliminated_outlier" && r[3] == "data-1" && r[6] == "row_2" && r[7] == "col_0_sub_1"));

    let jv: serde_json::Value = serde_json::from_str(&export_result_sheet_json(&rs, false).unwrap()).unwrap();
    assert_eq!(
        (
            &jv["eliminated_outliers"][0]["sheet_id"],
            &jv["eliminated_outliers"][0]["row"],
            &jv["eliminated_outliers"][0]["subcol"],
            &jv["analyzable_data"]["id"]
        ),
        (&json!("data-1"), &json!(2), &json!(1), &json!("fit-rout-cleaned"))
    );
    if let Some(ref mut ad) = rs.analyzable_data
        && let TableArchetype::Column(ref mut ct) = ad.archetype
    {
        ct.data_sets[0].cells[0][0] = Cell { value: CellValue::Number(f64::NAN), excluded: false };
    }
    assert!(matches!(export_result_sheet_json(&rs, false), Err(FormatError::NonFiniteFloat { .. })));
}

#[test]
fn result_csv_and_tidy_csv_streaming_match_rfc4180_whitespace_and_neutralization_oracle() {
    fn ref_neutralize(raw: &str, neutralize: bool) -> String {
        if neutralize && raw.starts_with(['=', '+', '-', '@', '\t', '\r']) { format!("'{raw}") } else { raw.to_owned() }
    }
    fn ref_float(val: Option<f64>, opts: &CsvOptions) -> String {
        let Some(v) = val.filter(|x| x.is_finite()) else {
            return String::new();
        };
        let clean = if v == 0.0 { 0.0 } else { v };
        let s = format!("{clean}");
        if opts.decimal_separator == ',' { s.replace('.', ",") } else { s }
    }
    fn ref_ci(bound: CiBound, opts: &CsvOptions) -> String {
        match bound {
            CiBound::Finite(v) => ref_float(Some(v), opts),
            CiBound::Open => String::from("Open"),
            CiBound::Unavailable => String::from("Unavailable"),
        }
    }
    fn ref_cell_display(cell: &ResultCell, opts: &CsvOptions, neutralize: bool) -> String {
        match cell {
            ResultCell::Empty => String::new(),
            ResultCell::Number { value, prefix, units } => {
                let num = ref_float(Some(*value), opts);
                let has_prefix = prefix.as_deref().is_some_and(|p| !p.is_empty());
                let has_units = units.as_deref().is_some_and(|u| !u.is_empty());
                if !has_prefix && !has_units {
                    return num;
                }
                let mut out = String::new();
                if let Some(p) = prefix {
                    out.push_str(p);
                }
                out.push_str(&num);
                if let Some(u) = units
                    && !u.is_empty()
                {
                    out.push(' ');
                    out.push_str(u);
                }
                ref_neutralize(&out, neutralize)
            }
            ResultCell::Integer(n) => n.to_string(),
            ResultCell::ConfidenceInterval { lower, upper } => format!("[{}, {}]", ref_ci(*lower, opts), ref_ci(*upper, opts)),
            ResultCell::PValue { formatted, stars, .. } => {
                let localized = if opts.decimal_separator == ',' { formatted.replace('.', ",") } else { formatted.clone() };
                let raw = if stars.is_empty() { localized } else { format!("{localized} ({stars})") };
                ref_neutralize(&raw, neutralize)
            }
            ResultCell::Text(s) => ref_neutralize(s, neutralize),
            ResultCell::Boolean(b) => b.to_string(),
        }
    }
    fn ref_export_tab(tab: &ResultTab, opts: &CsvOptions, neutralize: bool) -> String {
        let mut rows = Vec::new();
        let include_row_labels = !tab.row_labels.is_empty();
        let mut header = Vec::new();
        if include_row_labels {
            header.push(String::from("Row"));
        }
        header.extend(tab.column_headers.iter().map(|h| ref_neutralize(h, neutralize)));
        rows.push(header);
        for (r_idx, row) in tab.rows.iter().enumerate() {
            let mut out = Vec::new();
            if include_row_labels {
                out.push(ref_neutralize(tab.row_labels.get(r_idx).map(String::as_str).unwrap_or(""), neutralize));
            }
            for cell in row {
                out.push(ref_cell_display(cell, opts, neutralize));
            }
            rows.push(out);
        }
        write_delimited_records(&rows, opts)
    }
    fn ref_export_tidy(sheet: &ResultSheet, opts: &CsvOptions, neutralize: bool) -> String {
        let mut rows: Vec<Vec<String>> = vec![
            [
                "result_id",
                "analysis_title",
                "record_type",
                "tab_id",
                "tab_title",
                "tab_kind",
                "row_label",
                "col_header",
                "value_text",
                "numeric_value",
                "prefix",
                "units",
                "raw_p_or_q",
                "stars",
                "ci_lower",
                "ci_upper",
                "significant",
                "status",
                "diagnostic_metric",
                "pred_lower",
                "pred_upper",
                "provenance",
            ]
            .into_iter()
            .map(String::from)
            .collect(),
        ];
        let res_id = ref_neutralize(sheet.id.as_str(), neutralize);
        let title = ref_neutralize(sheet.title(), neutralize);
        let provenance = match (&sheet.provenance, &sheet.status) {
            (ResultProvenance::Computed, _) => String::from("computed"),
            (ResultProvenance::Imported { source_format, .. }, ResultStatus::ImportedStale) => {
                ref_neutralize(&format!("imported_stale:{source_format}"), neutralize)
            }
            (ResultProvenance::Imported { source_format, .. }, _) => ref_neutralize(&format!("imported:{source_format}"), neutralize),
        };
        for tab in &sheet.tabs {
            let kind = format!("{:?}", tab.kind);
            let tid = ref_neutralize(&tab.id, neutralize);
            let ttitle = ref_neutralize(&tab.title, neutralize);
            for (r_idx, row) in tab.rows.iter().enumerate() {
                let rlab = tab.row_labels.get(r_idx).map_or_else(|| format!("row_{r_idx}"), |s| ref_neutralize(s, neutralize));
                for (c_idx, cell) in row.iter().enumerate() {
                    let chdr = tab.column_headers.get(c_idx).map_or_else(|| format!("col_{c_idx}"), |s| ref_neutralize(s, neutralize));
                    let disp = ref_cell_display(cell, opts, neutralize);
                    let mut rec =
                        vec![res_id.clone(), title.clone(), String::from("tab_cell"), tid.clone(), ttitle.clone(), kind.clone(), rlab.clone(), chdr];
                    match cell {
                        ResultCell::Empty => rec.extend([
                            disp,
                            String::new(),
                            String::new(),
                            String::new(),
                            String::new(),
                            String::new(),
                            String::new(),
                            String::new(),
                        ]),
                        ResultCell::Number { value, prefix, units } => rec.extend([
                            disp,
                            ref_float(Some(*value), opts),
                            prefix.as_deref().map_or_else(String::new, |p| ref_neutralize(p, neutralize)),
                            units.as_deref().map_or_else(String::new, |u| ref_neutralize(u, neutralize)),
                            String::new(),
                            String::new(),
                            String::new(),
                            String::new(),
                        ]),
                        ResultCell::Integer(n) => rec.extend([
                            disp,
                            n.to_string(),
                            String::new(),
                            String::new(),
                            String::new(),
                            String::new(),
                            String::new(),
                            String::new(),
                        ]),
                        ResultCell::ConfidenceInterval { lower, upper } => rec.extend([
                            disp,
                            String::new(),
                            String::new(),
                            String::new(),
                            String::new(),
                            String::new(),
                            ref_ci(*lower, opts),
                            ref_ci(*upper, opts),
                        ]),
                        ResultCell::PValue { raw, stars, .. } => rec.extend([
                            disp,
                            ref_float(Some(*raw), opts),
                            String::new(),
                            String::new(),
                            ref_float(Some(*raw), opts),
                            ref_neutralize(stars, neutralize),
                            String::new(),
                            String::new(),
                        ]),
                        ResultCell::Text(_) => rec.extend([
                            disp,
                            String::new(),
                            String::new(),
                            String::new(),
                            String::new(),
                            String::new(),
                            String::new(),
                            String::new(),
                        ]),
                        ResultCell::Boolean(b) => rec.extend([
                            b.to_string(),
                            String::new(),
                            String::new(),
                            String::new(),
                            String::new(),
                            String::new(),
                            String::new(),
                            String::new(),
                        ]),
                    }
                    rec.extend([String::new(), String::new(), String::new(), String::new(), String::new(), provenance.clone()]);
                    rows.push(rec);
                }
            }
            for (f_idx, note) in tab.footnotes.iter().enumerate() {
                rows.push(vec![
                    res_id.clone(),
                    title.clone(),
                    String::from("tab_footnote"),
                    tid.clone(),
                    ttitle.clone(),
                    kind.clone(),
                    format!("footnote_{f_idx}"),
                    String::from("footnote"),
                    ref_neutralize(note, neutralize),
                    String::new(),
                    String::new(),
                    String::new(),
                    String::new(),
                    String::new(),
                    String::new(),
                    String::new(),
                    String::new(),
                    String::new(),
                    String::new(),
                    String::new(),
                    String::new(),
                    provenance.clone(),
                ]);
            }
        }
        for s in &sheet.scalars {
            let ds = s.data_set_index.map_or_else(|| String::from("global"), |i| format!("data_set_{i}"));
            let v = ref_float(Some(s.value), opts);
            rows.push(vec![
                res_id.clone(),
                title.clone(),
                String::from("scalar"),
                String::new(),
                String::new(),
                String::new(),
                ref_neutralize(&s.key, neutralize),
                ds,
                v.clone(),
                v,
                String::new(),
                s.units.as_deref().map_or_else(String::new, |u| ref_neutralize(u, neutralize)),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                provenance.clone(),
            ]);
        }
        for c in &sheet.pairwise_comparisons {
            let diff = ref_float(c.estimate_diff, opts);
            rows.push(vec![
                res_id.clone(),
                title.clone(),
                String::from("pairwise_comparison"),
                String::new(),
                String::new(),
                String::from("MultipleComparisons"),
                ref_neutralize(&format!("{} vs {}", c.label_a, c.label_b), neutralize),
                String::from(if c.is_fdr_q { "FDR q" } else { "FWER p" }),
                diff.clone(),
                diff,
                String::new(),
                String::new(),
                ref_float(Some(c.raw_p_or_q), opts),
                String::new(),
                String::new(),
                String::new(),
                c.significant.to_string(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                provenance.clone(),
            ]);
        }
        for curve in &sheet.fitted_curves {
            let diag = format!("converged={},ambiguous={}", curve.converged, curve.ambiguous);
            let eq = ref_neutralize(&curve.equation_id, neutralize);
            for pt in &curve.points {
                let y = ref_float(Some(pt.y), opts);
                rows.push(vec![
                    res_id.clone(),
                    title.clone(),
                    String::from("curve_point"),
                    eq.clone(),
                    format!("data_set_{}", curve.data_set_index),
                    String::from("CurveCoordinates"),
                    ref_float(Some(pt.x), opts),
                    String::from("y"),
                    y.clone(),
                    y,
                    String::new(),
                    String::new(),
                    String::new(),
                    String::new(),
                    ref_float(pt.ci_lower, opts),
                    ref_float(pt.ci_upper, opts),
                    String::new(),
                    String::new(),
                    diag.clone(),
                    ref_float(pt.pred_lower, opts),
                    ref_float(pt.pred_upper, opts),
                    provenance.clone(),
                ]);
            }
        }
        for o in &sheet.eliminated_outliers {
            let coord = format!("sheet={},row={},col={},subcol={}", o.sheet_id.as_str(), o.row, o.col, o.subcol);
            rows.push(vec![
                res_id.clone(),
                title.clone(),
                String::from("eliminated_outlier"),
                ref_neutralize(o.sheet_id.as_str(), neutralize),
                format!("data_set_{}", o.col),
                String::from("EliminatedOutliers"),
                format!("row_{}", o.row),
                format!("col_{}_sub_{}", o.col, o.subcol),
                ref_neutralize(&coord, neutralize),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                provenance.clone(),
            ]);
        }
        for item in &sheet.checklist {
            rows.push(vec![
                res_id.clone(),
                title.clone(),
                String::from("checklist"),
                String::new(),
                String::new(),
                String::from("Diagnostics"),
                ref_neutralize(&item.assumption, neutralize),
                String::from("explanation"),
                ref_neutralize(&item.explanation, neutralize),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                format!("{:?}", item.status),
                item.diagnostic_metric.as_deref().map_or_else(String::new, |m| ref_neutralize(m, neutralize)),
                String::new(),
                String::new(),
                provenance.clone(),
            ]);
        }
        write_delimited_records(&rows, opts)
    }

    let mut sheet = result_sheet_with_kind("=res-1", "data-1", AnalysisKind::OneWayAnova(OneWayAnovaSpec::default()));
    sheet.analysis.custom_title = Some(String::from("  Padded, \"Quoted\"\nTitle  "));
    sheet.status = ResultStatus::UpToDate;
    sheet.tabs.push(ResultTab {
        id: String::from("+tab-main"),
        title: String::from("  Summary  "),
        kind: ResultTabKind::AnovaTable,
        column_headers: vec![
            String::from("  Padded Header  "),
            String::from("=SUM(A1:A2)"),
            String::from("Comma, \"Quote\"\nHeader"),
            String::from("P-Val"),
            String::from("CI"),
            String::from("Int"),
            String::from("Bool"),
        ],
        row_labels: vec![String::from("  Row One  "), String::from("-Row Two")],
        rows: vec![
            vec![
                ResultCell::Empty,
                ResultCell::Number { value: -5.25, prefix: None, units: None },
                ResultCell::Number { value: -1.5, prefix: Some(String::from("approx. ")), units: Some(String::from(" nM ")) },
                ResultCell::PValue { raw: 0.000_25, formatted: String::from("< 0.0003"), stars: String::from("***") },
                ResultCell::ConfidenceInterval { lower: CiBound::Finite(-1.25), upper: CiBound::Open },
                ResultCell::Integer(-42),
                ResultCell::Boolean(true),
                ResultCell::Text(String::from("  trailing space text  ")),
            ],
            vec![
                ResultCell::Number { value: -0.0, prefix: None, units: Some(String::from("=units")) },
                ResultCell::Number { value: f64::NAN, prefix: Some(String::from("+")), units: None },
                ResultCell::Text(String::from("@formula, \"with\"\nnewline")),
                ResultCell::PValue { raw: 0.05, formatted: String::from("=0.05"), stars: String::new() },
                ResultCell::ConfidenceInterval { lower: CiBound::Unavailable, upper: CiBound::Finite(4.5) },
                ResultCell::Integer(0),
                ResultCell::Boolean(false),
            ],
            // Third row has no matching row_label -> triggers `row_2` in tidy CSV and `""` in wide tab CSV.
            vec![ResultCell::Text(String::from("\tleading_tab")), ResultCell::Text(String::from("\rleading_cr"))],
        ],
        footnotes: vec![String::from("  unquoted padded note  "), String::from("=cmd|note, \"quoted\"")],
    });
    // Second tab with empty `row_labels` -> wide export omits the `Row` column.
    sheet.tabs.push(ResultTab {
        id: String::from("no-row-labels"),
        title: String::from("No Labels"),
        kind: ResultTabKind::MainSummary,
        column_headers: vec![String::from("  A  ")],
        row_labels: vec![],
        rows: vec![vec![ResultCell::Text(String::from("  spaced  "))]],
        footnotes: vec![],
    });
    sheet.scalars.push(ResultScalarEntry { key: String::from("  IC50  "), data_set_index: None, value: -0.0, units: Some(String::from(" nM ")) });
    sheet.scalars.push(ResultScalarEntry { key: String::from("=R2"), data_set_index: Some(2), value: 0.985, units: None });
    sheet.pairwise_comparisons.push(PairwiseComparisonRecord {
        group_a: 0,
        group_b: 1,
        label_a: String::from("+Drug A"),
        label_b: String::from("Control"),
        estimate_diff: Some(-3.75),
        raw_p_or_q: 0.0125,
        is_fdr_q: true,
        significant: true,
        ci_lower: None,
        ci_upper: None,
        ci_coverage: None,
        standard_error: None,
    });
    sheet.pairwise_comparisons.push(PairwiseComparisonRecord {
        group_a: 1,
        group_b: 2,
        label_a: String::from("  A  "),
        label_b: String::from("B"),
        estimate_diff: None,
        raw_p_or_q: 0.5,
        is_fdr_q: false,
        significant: false,
        ci_lower: None,
        ci_upper: None,
        ci_coverage: None,
        standard_error: None,
    });
    sheet.fitted_curves.push(FittedCurveOverlay {
        data_set_index: 1,
        equation_id: String::from("-hill"),
        converged: false,
        ambiguous: true,
        points: vec![CurveSamplePoint { x: -6.5, y: 42.25, ci_lower: Some(38.5), ci_upper: Some(46.0), pred_lower: None, pred_upper: Some(55.5) }],
    });
    sheet.eliminated_outliers.push(SourceCellId { sheet_id: SheetId::new("+sheet-1"), row: 3, col: 1, subcol: 2 });
    sheet.checklist.push(ChecklistItem {
        assumption: String::from("  Homoscedasticity  "),
        status: ChecklistStatus::Warn,
        diagnostic_metric: Some(String::from("=F=2.15")),
        explanation: String::from("  Variance ratio, \"mild\"\ncheck  "),
        remediation: None,
    });
    sheet.checklist.push(ChecklistItem {
        assumption: String::from("-Normality"),
        status: ChecklistStatus::Violated,
        diagnostic_metric: None,
        explanation: String::from("Non-normal"),
        remediation: None,
    });

    let mut single_quote_opts = CsvOptions::csv();
    single_quote_opts.quote_char = '\'';
    let option_sets = [CsvOptions::csv(), CsvOptions::european_csv(), single_quote_opts];

    let mut imported_sheet = sheet.clone();
    imported_sheet.provenance = ResultProvenance::Imported {
        source_format: String::from("pzfx"),
        original_kind_label: String::from("One-way ANOVA"),
        reason: String::from("Imported read-only snapshot"),
    };
    let mut stale_sheet = imported_sheet.clone();
    stale_sheet.status = ResultStatus::ImportedStale;

    // Verify leading/trailing whitespace is NOT force-quoted (matching `write_field(..., false)`).
    let no_label_csv = export_result_tab_csv_with_neutralization(&sheet.tabs[1], &CsvOptions::csv(), true);
    assert_eq!(no_label_csv, "  A  \n  spaced  ");

    for candidate in [&sheet, &imported_sheet, &stale_sheet] {
        for opts in &option_sets {
            for neutralize in [true, false] {
                for tab in &candidate.tabs {
                    assert_eq!(
                        export_result_tab_csv_with_neutralization(tab, opts, neutralize),
                        ref_export_tab(tab, opts, neutralize),
                        "tab `{}` mismatch (neutralize={neutralize}, sep={:?}, dec={:?}, quote={:?})",
                        tab.id,
                        opts.delimiter,
                        opts.decimal_separator,
                        opts.quote_char
                    );
                }
                assert_eq!(
                    export_result_sheet_tidy_csv_with_neutralization(candidate, opts, neutralize),
                    ref_export_tidy(candidate, opts, neutralize),
                    "tidy CSV mismatch (neutralize={neutralize}, sep={:?}, dec={:?}, quote={:?})",
                    opts.delimiter,
                    opts.decimal_separator,
                    opts.quote_char
                );
            }
        }
    }
}

#[test]
fn external_archive_analyses_3hop_preferred_result_snapshot() {
    // Unpromoted design (`MANN_WHITNEY`) stays an imported read-only 3-hop snapshot.
    let zip = ExternalArchiveZipBuilder::new("Analysis Project")
        .sheet_title("d-src", "Groups")
        .sheet_attr("an-1", json!({ "title": "Mann-Whitney test of Groups", "highlightColor": "#228844" }))
        .column_sheet("d-src", "t-src", "y_single", &["ds-a", "ds-b"], "10,20\n12,22\n11,21\n")
        .real_datasets(&[("ds-a", "Ctrl"), ("ds-b", "Treated")])
        .analysis(
            "an-1",
            json!({
                "uid": "an-1", "title": "Mann-Whitney test of Groups", "analysisClass": "T_TESTS_AND_NONPARAMETRIC",
                "preferredResultSheet": "rs-main", "inputSheets": [{ "uid": "d-src", "title": "Groups" }],
                "resultSheets": [{ "uid": "rs-main", "title": "Tabular results" }]
            }),
            Some(json!({"content": {"experimentalDesign": "MANN_WHITNEY", "options": {"pValueTailType": "P_VALUE_ONE_TAILED"}}})),
            Some(json!({"content": {"status": {"error": "", "warning": []}, "tStatistic": 12.2474, "pValue": 0.00025}})),
        )
        .analysis_result_sheet("an-1", "rs-main", json!({"uid": "rs-main", "name": "Tabular results", "dataSheet": "view-1"}))
        .analysis_view("view-1", "t-view-1", Some(("ds-vrt", "Metric")), ("ds-vcol", "Value"), "P value,0.00025\nt statistic,12.2474\n")
        .build();
    let report = import_prism_bytes(&zip).unwrap();
    assert_eq!(report.document.data_sheets.len(), 1);
    assert_eq!(report.document.result_sheets.len(), 1);
    assert!(report.promoted_analyses.is_empty());
    let rs = &report.document.result_sheets[0];
    assert_eq!(rs.status, ResultStatus::Imported);
    let expected_fmt = ".prism".trim_start_matches('.');
    assert!(matches!(rs.provenance, ResultProvenance::Imported { ref source_format, .. } if source_format == expected_fmt));
    let tidy = try_export_result_sheet_tidy_csv(rs, &curvebook_format::CsvOptions::csv()).unwrap();
    assert!(tidy.contains(&format!("imported:{expected_fmt}")), "tidy CSV should emit canonical imported:<format> without leading dot");
    assert!(matches!(rs.analysis.kind, AnalysisKind::ImportedSnapshot(_)) && rs.analyzable_data.is_none());
    assert_eq!(rs.analysis.source_sheet_id, Some(SheetId::new("d-src")));
    assert_eq!(rs.color_tag, Some(curvebook_palette::Rgba8::rgb(0x22, 0x88, 0x44)));
    assert_eq!(
        (rs.tabs.len(), rs.tabs[0].title.as_str(), &rs.tabs[0].row_labels),
        (1, "Tabular results", &vec!["P value".into(), "t statistic".into()])
    );
    assert_eq!(rs.tabs[0].rows[0][0], ResultCell::Number { value: 0.00025, prefix: None, units: None });
    assert!(rs.scalars.iter().any(|s| s.key == "tStatistic" && (s.value - 12.2474).abs() < 1e-9));
    assert!(report.warnings.iter().any(|w| w.kind == ImportWarningKind::UnsupportedAnalysis && w.source == "analyses/an-1"));
}
