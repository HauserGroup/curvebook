//! `.pzfx` hardening: XML limits, verbatim titles/sentinels, `EVFormat`/summary modes/locale
//! parsing, nested CSV round-tripping, and overlong label truncation.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use crate::common::{PzfxTableBuilder as Tbl, PzfxXmlBuilder, pzfx_doc};
use curvebook_doc::{
    Cell, CellValue, ConstantValue, DataSheet, MAX_TITLE_BYTES, NestedGroupColumn, NestedTable, ProjectDocument, SequenceProgression, SheetId,
    SubcolumnMode, TableArchetype, TableKind, XColumnMode,
};
use curvebook_format_core::{
    CsvOptions, FormatError, ImportWarning, ImportWarningKind, export_datasheet_to_csv, import_csv_to_datasheet, validate_project_document,
};
use curvebook_format_pzfx::import_pzfx_str;

fn sheet<'a>(doc: &'a ProjectDocument, id: &str) -> &'a DataSheet {
    doc.data_sheet(&SheetId::new(id)).unwrap()
}

fn assert_warnings_present(warnings: &[ImportWarning], expected: &[(Option<ImportWarningKind>, Option<&str>, Option<&str>)]) {
    for &(kind, source_substr, msg_substr) in expected {
        assert!(
            warnings.iter().any(|w| {
                kind.is_none_or(|k| w.kind == k)
                    && source_substr.is_none_or(|s| w.source.contains(s))
                    && msg_substr.is_none_or(|m| w.message.contains(m))
            }),
            "missing warning ({kind:?}, src={source_substr:?}, msg={msg_substr:?}) in {warnings:?}"
        );
    }
}

#[test]
fn pzfx_hardens_evformat_exclusions_sdn_plusminus_asymmetric_limits_and_titles() {
    let xml = PzfxXmlBuilder::new()
        .with_bom()
        .root_attr("PrismXMLVersion", "5.00")
        .root_attr("Title", "Attr Project &copy; 2026")
        .raw_child("<Notes>Root project note</Notes><InfoSequence><Info ID=\"info-1\" Title=\"Protocol Info\"><Constant><Name>Conc &frac12;</Name><Value>2,5</Value><Units>uM</Units></Constant><Note>Step 1 &rarr; Step 2</Note><Description><![CDATA[Check <= 10 & >= 1]]></Description></Info></InfoSequence>")
        .table(
            Tbl::new("xy-ev", "XY").y_format("replicates").replicates(2).ev_format("AsteriskAfterNumber")
                .title("Asterisk Excluded Replicates").raw_child("<Note>Exclude spiked sample</Note>")
                .x_col(&[("Title", "Time (min)")], None, &[&["1", "2"]])
                .raw_child("<YColumn Title=\"Signal\"><Subcolumn><d>10.0</d><d>12.5*</d></Subcolumn><Subcolumn><d>10.5</d><d Excluded=\"true\">14.0</d></Subcolumn></YColumn>"),
        )
        .table(Tbl::new("col-sdn", "OneWay").y_format("SDN").ev_format("AsteriskBeforeNumber").title("SDN Summary").y_col(&[("Subcolumns", "3")], Some("Dose"), &[&["5.0"], &["0.5"], &["*3"]]))
        .table(Tbl::new("grp-rf", "Grouped").replicates(1).row_titles(Some("Genotype"), &["WT", "KO"]).raw_child("<YColumn Excluded=\"yes\"><Title>Masked</Title><d>*9.5</d><d>11.0</d></YColumn>"))
        .build();

    let report = import_pzfx_str(&xml).unwrap();
    let doc = &report.document;
    assert_eq!((doc.title.as_str(), doc.info_sheets.len()), ("Attr Project \u{00A9} 2026", 1));

    let info = &doc.info_sheets[0];
    assert_eq!(
        (info.title.as_str(), info.constants[0].name.as_str(), &info.constants[0].value),
        ("Protocol Info", "Conc \u{00BD}", &ConstantValue::Number(2.5))
    );
    assert!(
        info.notes_markdown.contains("Step 1 \u{2192} Step 2")
            && info.notes_markdown.contains("Check <= 10 & >= 1")
            && info.notes_markdown.contains("Root project note")
    );

    let xy_ev = sheet(doc, "xy-ev");
    assert_eq!((xy_ev.floating_notes.len(), xy_ev.floating_notes[0].body_markdown.as_str()), (1, "Exclude spiked sample"));
    let TableArchetype::Xy(ref xy) = xy_ev.archetype else { panic!("expected XY") };
    assert_eq!((xy.x_title.as_str(), xy.y_subcolumn_mode), ("Time (min)", SubcolumnMode::RawReplicates(2)));
    assert_eq!((xy.data_sets[0].cell(1, 0), xy.data_sets[0].cell(1, 1)), (Some(&Cell::excluded_number(12.5)), Some(&Cell::excluded_number(14.0))));
    assert!(!report.warnings.iter().any(|w| w.source == "xy-ev" && w.message.contains("unrecognized YFormat")));

    let TableArchetype::Column(ref col_sdn) = sheet(doc, "col-sdn").archetype else { panic!("expected Column") };
    assert_eq!((col_sdn.subcolumn_mode, col_sdn.data_sets[0].cell(0, 2)), (SubcolumnMode::MeanSdN, Some(&Cell::excluded_number(3.0))));

    let TableArchetype::Grouped(ref grp) = sheet(doc, "grp-rf").archetype else { panic!("expected Grouped") };
    assert_eq!((grp.row_factor_title.as_str(), &grp.row_titles), ("Genotype", &vec![String::from("WT"), String::from("KO")]));
    assert_eq!((grp.data_sets[0].cell(0, 0), grp.data_sets[0].cell(1, 0)), (Some(&Cell::excluded_number(9.5)), Some(&Cell::excluded_number(11.0))));
}

#[test]
fn pzfx_hardens_plusminus_asymmetric_limits_and_missing_n_summary_modes() {
    let xml = PzfxXmlBuilder::new()
        .table(Tbl::new("xy-pm", "XY").y_format("PlusMinus").raw_child("<XColumn><d>1</d><d>2</d></XColumn>").y_col(&[], Some("SymErr"), &[&["10", "20"], &["1.5", "2.5"]]))
        .table(Tbl::new("grp-ul", "Grouped").y_format("upper-lower-limits").raw_child("<YColumn><Subcolumn><Title>Mean</Title><d>50</d></Subcolumn><Subcolumn><Title>Upper CI</Title><d>62</d></Subcolumn><Subcolumn><Title>Lower CI</Title><d>38</d></Subcolumn></YColumn>"))
        .table(Tbl::new("col-ul-coerce", "Column").y_format("upper-lower-limits").y_col(&[], None, &[&["50"], &["62"], &["38"]]))
        .table(Tbl::new("col-sd2", "Column").y_format("SEM").y_col(&[], Some("MissingN"), &[&["8"], &["0.4"]]))
        .build();
    let report = import_pzfx_str(&xml).unwrap();
    let doc = &report.document;

    let TableArchetype::Xy(ref xy_pm) = sheet(doc, "xy-pm").archetype else { panic!("expected XY") };
    assert_eq!(
        (xy_pm.y_subcolumn_mode, xy_pm.data_sets[0].cell(0, 1).unwrap().active_number(), xy_pm.data_sets[0].cell(0, 2).unwrap().active_number()),
        (SubcolumnMode::MeanLowHigh, Some(1.5), Some(1.5))
    );

    let TableArchetype::Grouped(ref grp_ul) = sheet(doc, "grp-ul").archetype else { panic!("expected Grouped") };
    assert_eq!(
        (grp_ul.subcolumn_mode, grp_ul.data_sets[0].cell(0, 1).unwrap().active_number(), grp_ul.data_sets[0].cell(0, 2).unwrap().active_number()),
        (SubcolumnMode::UpperLowerLimits, Some(38.0), Some(62.0))
    );

    let TableArchetype::Column(ref col_ul_c) = sheet(doc, "col-ul-coerce").archetype else { panic!("expected Column") };
    if TableKind::Column.allows_subcolumn_mode(SubcolumnMode::UpperLowerLimits) {
        assert_eq!(
            (
                col_ul_c.subcolumn_mode,
                col_ul_c.data_sets[0].cell(0, 1).unwrap().active_number(),
                col_ul_c.data_sets[0].cell(0, 2).unwrap().active_number()
            ),
            (SubcolumnMode::UpperLowerLimits, Some(38.0), Some(62.0))
        );
    } else {
        assert_eq!(col_ul_c.subcolumn_mode, SubcolumnMode::Single);
        assert_warnings_present(&report.warnings, &[(Some(ImportWarningKind::CoercedValue), Some("col-ul-coerce"), None)]);
    }

    let TableArchetype::Column(ref col_sd2) = sheet(doc, "col-sd2").archetype else { panic!("expected Column") };
    assert_eq!(
        (
            col_sd2.subcolumn_mode,
            col_sd2.data_sets[0].cell(0, 0).unwrap().active_number(),
            col_sd2.data_sets[0].cell(0, 1).unwrap().active_number(),
            col_sd2.data_sets[0].cell(0, 2),
        ),
        (SubcolumnMode::MeanSem, Some(8.0), Some(0.4), None)
    );
    assert!(!report.warnings.iter().any(|w| w.source == "col-sd2"), "unexpected warnings for native MeanSem: {:?}", report.warnings);
    assert!(!report.warnings.iter().any(|w| w.source == "grp-ul"), "canonical [Center, Upper, Lower] should not warn: {:?}", report.warnings);

    assert_warnings_present(&report.warnings, &[(Some(ImportWarningKind::CoercedValue), Some("xy-pm"), None)]);
}

#[test]
fn pzfx_hardens_xformat_locale_numbers_placeholders_hugetables_and_unsupported_sections() {
    let xml = PzfxXmlBuilder::new()
        .root_attr("SchemaVersion", "14.2")
        .table(Tbl::new("xy-text", "XY").x_format("labels").x_col(&[], None, &[&["Vehicle", "DrugA"]]).y_col(&[], None, &[&["1,25", "\u{2212}3,5e-1"]]))
        .table(Tbl::new("xy-date", "XY").x_format("date").x_col(&[("Title", "Sample Day")], None, &[&["2026-01-15", "2026-02-01"]]).y_col(&[], None, &[&["42", "#N/A"]]))
        .table(Tbl::new("xy-seq", "XY").x_format("sequence").attr("Replicates", "oops").raw_child("<XColumn><X0>1,5</X0><DeltaX>0,25</DeltaX></XColumn>").y_col(&[("Subcolumns", "0")], None, &[&["1.250", "1,234.56"]]))
        .table(Tbl::new("cont-bad", "Contingency").y_col(&[("Title", "Counts")], None, &[&["-2", "3.5"]]))
        .table(Tbl::new("surv-bad", "Survival").x_col(&[], None, &[&["-5"]]).y_col(&[("Title", "ArmA")], None, &[&["2"]]))
        .raw_child("<HugeTableSequence><HugeTable ID=\"huge-1\"><Title>Large MultiVar</Title><YColumn><Subcolumn><d>1</d><d>x</d></Subcolumn></YColumn></HugeTable></HugeTableSequence><AnalysisSequence><Analysis/></AnalysisSequence><UserEquations><Equation Name=\"Hill\"/></UserEquations><Graph ID=\"g1\"/><Script ID=\"s1\"/>")
        .build();
    let report = import_pzfx_str(&xml).unwrap();
    let doc = &report.document;

    let TableArchetype::Xy(ref xy_text) = sheet(doc, "xy-text").archetype else { panic!("expected XY") };
    assert_eq!(xy_text.row_titles, vec!["Vehicle", "DrugA"]);
    assert!((xy_text.data_sets[0].cell(0, 0).unwrap().active_number().unwrap() - 1.25).abs() < 1e-12);
    assert!((xy_text.data_sets[0].cell(1, 0).unwrap().active_number().unwrap() + 0.35).abs() < 1e-12);

    let TableArchetype::Xy(ref xy_date) = sheet(doc, "xy-date").archetype else { panic!("expected XY") };
    assert_eq!(xy_date.x_mode, XColumnMode::DateOrElapsedTime { unit_label: String::from("Sample Day") });
    assert_eq!(xy_date.materialized_x_cell_at(0).value, CellValue::Text(String::from("2026-01-15")));
    assert_eq!(xy_date.data_sets[0].cell(1, 0).unwrap().value, CellValue::Text(String::from("#N/A")));

    let TableArchetype::Xy(ref xy_seq) = sheet(doc, "xy-seq").archetype else { panic!("expected XY") };
    assert_eq!(xy_seq.x_mode, XColumnMode::GeneratedSequence { start: 1.5, step: 0.25, progression: SequenceProgression::Arithmetic });
    assert!((xy_seq.data_sets[0].cell(1, 0).unwrap().active_number().unwrap() - 1234.56).abs() < 1e-9);
    assert_eq!(sheet(doc, "huge-1").archetype.kind(), TableKind::MultipleVariables);

    assert_warnings_present(
        &report.warnings,
        &[
            (Some(ImportWarningKind::MissingMetadata), Some("SchemaVersion"), None),
            (Some(ImportWarningKind::CoercedValue), Some("xy-text"), None),
            (Some(ImportWarningKind::CoercedValue), Some("xy-date"), None),
            (None, Some("xy-seq"), Some("Replicates")),
            (None, Some("xy-seq"), Some("Subcolumns=\"0\"")),
            (Some(ImportWarningKind::CoercedValue), Some("cont-bad"), None),
            (None, Some("surv-bad"), Some("time column")),
            (None, Some("surv-bad"), Some("status codes")),
            (Some(ImportWarningKind::UnsupportedTableType), Some("huge-1"), None),
            (Some(ImportWarningKind::IgnoredSection), Some("AnalysisSequence"), None),
            (Some(ImportWarningKind::UnsupportedEquation), Some("UserEquations"), None),
            (Some(ImportWarningKind::UnsupportedGraphOrLayout), Some("Graph"), None),
            (Some(ImportWarningKind::UnsupportedScript), Some("Script"), None),
        ],
    );
}

#[test]
fn audit_26_pzfx_verbatim_titles_labels_sentinels_and_strict_xml_exclusions() {
    let xml = pzfx_doc(
        r#"<Title>  Project Padded  </Title>
  <InfoSequence><Info ID="info-1"><Title>  Metadata Padded  </Title></Info></InfoSequence>
  <TableSequence>
    <Table ID="xy-1" TableType="XY"><Title>  Dose Response  </Title>
      <RowTitlesColumn><Subcolumn><d>NA</d><d>NaN</d><d>NULL</d><d>.</d><d>007</d><d>1.50</d><d>Control*</d><d>  Padded Row  </d></Subcolumn></RowTitlesColumn>
      <XColumn><Title>  Time (hr)  </Title><Subcolumn><d>1</d><d>2</d><d>3</d><d>4</d><d>5</d><d>6</d><d>7</d><d>8</d></Subcolumn></XColumn>
      <YColumn><Title>  Drug A  </Title><Subcolumn><Title>  Rep One  </Title><d>NA</d><d>NaN</d><d>NULL</d><d>.</d><d>1.2*</d><d>*2.4</d><d>*</d><d Excluded="1">9.5</d></Subcolumn></YColumn>
    </Table>
    <Table ID="mv-1" TableType="MultipleVariables"><Title>MV Sentinels</Title><YColumn><Title>Element</Title><Subcolumn><d>Na</d><d>Ca*</d><d>  keep spaces  </d><d Excluded="true"/></Subcolumn></YColumn></Table>
    <Table ID="pow-1" TableType="PartsOfWhole"><Title>Slice Labels</Title><XColumn><Subcolumn><d>NA</d><d>007</d><d>1.50</d><d>Slice*</d><d>  Padded Slice  </d></Subcolumn></XColumn><YColumn><Title>Pct</Title><Subcolumn><d>10</d><d>20</d><d>30</d><d>25</d><d>15</d></Subcolumn></YColumn></Table>
  </TableSequence>"#,
    );
    let doc = import_pzfx_str(&xml).unwrap().document;
    assert_eq!((doc.title.as_str(), doc.info_sheets[0].title.as_str()), ("  Project Padded  ", "  Metadata Padded  "));

    let TableArchetype::Xy(ref xy) = doc.data_sheets[0].archetype else { panic!("expected XY") };
    assert_eq!(
        (doc.data_sheets[0].title.as_str(), xy.x_title.as_str(), xy.data_sets[0].title.as_str()),
        ("  Dose Response  ", "  Time (hr)  ", "  Drug A  ")
    );
    assert_eq!(xy.row_titles, vec!["NA", "NaN", "NULL", ".", "007", "1.50", "Control*", "  Padded Row  "]);
    let expected = [
        Cell::text("NA"),
        Cell::text("NaN"),
        Cell::text("NULL"),
        Cell::text("."),
        Cell::text("1.2*"),
        Cell::text("*2.4"),
        Cell::text("*"),
        Cell::excluded_number(9.5),
    ];
    assert_eq!(xy.data_sets[0].cells.iter().map(|r| r[0].clone()).collect::<Vec<_>>(), expected);

    let TableArchetype::MultipleVariables(ref mv) = doc.data_sheets[1].archetype else { panic!("expected MV") };
    assert_eq!(
        mv.variables[0].cells,
        vec![Cell::text("Na"), Cell::text("Ca*"), Cell::text("  keep spaces  "), Cell { value: CellValue::Empty, excluded: true }]
    );
    let TableArchetype::PartsOfWhole(ref pow) = doc.data_sheets[2].archetype else { panic!("expected PoW") };
    assert_eq!(pow.slice_labels, vec!["NA", "007", "1.50", "Slice*", "  Padded Slice  "]);
}

#[test]
fn fa_sec04_11_nested_pzfx_csv_round_trip_preserves_groups_and_subcolumns() {
    let pzfx_xml = pzfx_doc(
        r#"<Table ID="Table0" TableType="Nested" Replicates="2"><Title>Nested Study</Title>
  <RowTitlesColumn><Subcolumn><d>R1</d><d>R2</d></Subcolumn></RowTitlesColumn>
  <YColumn Width="81" Decimals="1" Subcolumns="2"><Title>Control</Title><Subcolumn><Title>Mouse 1</Title><d>10.5</d><d Excluded="true">11.0</d></Subcolumn><Subcolumn><Title>Mouse 2</Title><d>12.5</d><d>13.0</d></Subcolumn></YColumn>
  <YColumn Width="81" Decimals="1" Subcolumns="2"><Title>Treated</Title><Subcolumn><Title>Mouse 3</Title><d>20.5</d><d>21.0</d></Subcolumn><Subcolumn><Title>Mouse 4</Title><d>22.5</d><d>23.0</d></Subcolumn></YColumn>
</Table>"#,
    );
    let orig = &import_pzfx_str(&pzfx_xml).unwrap().document.data_sheets[0];
    let exported = export_datasheet_to_csv(orig, &CsvOptions::csv()).unwrap();
    assert_eq!(exported.lines().next().unwrap(), "Row Title,Control:Mouse 1,Control:Mouse 2,Treated:Mouse 3,Treated:Mouse 4");

    let re = import_csv_to_datasheet(
        "re_nested",
        "Nested Reimported",
        &exported,
        TableKind::Nested,
        SubcolumnMode::RawReplicates(2),
        &CsvOptions { header_rows: 1, has_row_titles: true, ..CsvOptions::csv() },
    )
    .unwrap();
    let (TableArchetype::Nested(a), TableArchetype::Nested(b)) = (&orig.archetype, &re.archetype) else { panic!("expected NestedTable") };
    assert_eq!((a.groups.len(), &b.row_titles), (b.groups.len(), &a.row_titles));
    assert_eq!(
        (
            b.groups[0].title.as_str(),
            b.groups[0].biological_unit_count(),
            &b.groups[0].subcolumn_titles,
            &b.groups[0].cells,
            b.groups[0].cells[1][0].excluded
        ),
        ("Control", 2, &vec![String::from("Control:Mouse 1"), String::from("Control:Mouse 2")], &a.groups[0].cells, true)
    );
    assert_eq!(
        (b.groups[1].title.as_str(), b.groups[1].biological_unit_count(), &b.groups[1].subcolumn_titles, &b.groups[1].cells),
        ("Treated", 2, &vec![String::from("Treated:Mouse 3"), String::from("Treated:Mouse 4")], &a.groups[1].cells)
    );

    let mut g0 = NestedGroupColumn::new("Control", 2, 2).unwrap();
    g0.subcolumn_titles = vec![String::from("M1"), String::from("M2")];
    g0.cells[0] = vec![Cell::number(1.0), Cell::excluded_number(2.0)];
    let mut g1 = NestedGroupColumn::new("Treated", 1, 2).unwrap();
    g1.subcolumn_titles = vec![String::from("M3")];
    g1.cells[0] = vec![Cell::number(3.0)];
    let unequal = DataSheet::new(
        "n_unequal",
        "Unequal",
        TableArchetype::Nested(NestedTable { groups: vec![g0.clone(), g1.clone()], row_titles: vec![String::new(); 2], row_titles_expanded: false }),
    )
    .unwrap();
    let unequal_csv = export_datasheet_to_csv(&unequal, &CsvOptions::csv()).unwrap();
    assert_eq!(unequal_csv.lines().next().unwrap(), "Control:M1,Control:M2,Treated:M3");
    let TableArchetype::Nested(t) =
        import_csv_to_datasheet("n_u2", "Unequal2", &unequal_csv, TableKind::Nested, SubcolumnMode::RawReplicates(1), &CsvOptions::csv())
            .unwrap()
            .archetype
    else {
        panic!("expected Nested")
    };
    assert_eq!(
        (t.groups.len(), t.groups[0].biological_unit_count(), t.groups[1].biological_unit_count(), &t.groups[0].cells[0], &t.groups[1].cells[0]),
        (2, 2, 1, &g0.cells[0], &g1.cells[0])
    );
}

#[test]
fn r1_s06_10_pzfx_overlong_row_titles_and_pow_slice_labels_truncate_safely() {
    let overlong_row_title: String = std::iter::repeat_n('é', MAX_TITLE_BYTES).collect();
    assert!(overlong_row_title.len() > MAX_TITLE_BYTES);
    let overlong_slice: String = "切片".repeat(MAX_TITLE_BYTES / 2);

    let cases = [
        (
            "oneway_row_title",
            pzfx_doc(&format!(
                r#"<Table Sequence="0" TableType="OneWay"><Title>Row Title Truncation</Title><RowTitlesColumn><Subcolumn><d>{overlong_row_title}</d></Subcolumn></RowTitlesColumn><YColumn><Title>Group A</Title><Subcolumn><d>10.5</d></Subcolumn></YColumn></Table>"#
            )),
        ),
        (
            "pow_slice_label",
            pzfx_doc(&format!(
                r#"<Table Sequence="1" TableType="PartsOfWhole"><Title>PoW Slice Truncation</Title><XColumn><Subcolumn><d>{overlong_slice}</d></Subcolumn></XColumn><YColumn><Title>Counts</Title><Subcolumn><d>42</d></Subcolumn></YColumn></Table>"#
            )),
        ),
    ];

    for (label, xml) in cases {
        let report = import_pzfx_str(&xml).unwrap_or_else(|e| panic!("{label}: should truncate, not fail: {e:?}"));
        assert!(report.warnings.iter().any(|w| w.kind == ImportWarningKind::TruncatedTitle), "{label}: missing TruncatedTitle warning");
        assert!(validate_project_document(&report.document).is_ok(), "{label}: document should validate");
        match &report.document.data_sheets[0].archetype {
            TableArchetype::Column(col) => assert!(!col.row_titles.is_empty() && col.row_titles[0].len() <= MAX_TITLE_BYTES),
            TableArchetype::PartsOfWhole(pow) => assert!(!pow.slice_labels.is_empty() && pow.slice_labels[0].len() <= MAX_TITLE_BYTES),
            other => panic!("{label}: unexpected archetype {other:?}"),
        }
    }
}

#[test]
fn pzfx_import_rejects_shallow_xml_element_flood_via_dom_heap_budget() {
    let count = 1_600_000_usize;
    let mut body = String::with_capacity(count * 10);
    for _ in 0..count {
        body.push_str(r#"<a x="1"/>"#);
    }
    let flood_xml = pzfx_doc(&body);
    assert!(flood_xml.len() < curvebook_format_core::xml::MAX_XML_OPAQUE_BYTES / 8);
    assert!(count * 2 + 1 < curvebook_format_core::xml::MAX_XML_OPAQUE_NODES);

    let err = import_pzfx_str(&flood_xml).expect_err("shallow element flood in .pzfx must be rejected by DOM heap budget");
    assert!(
        matches!(err, FormatError::XmlLimitExceeded { ref reason, .. } if reason.contains("DOM heap") && reason.contains("budget")),
        "expected DOM heap budget XmlLimitExceeded for .pzfx flood, got {err:?}"
    );

    // Ordinary `.pzfx` tables continue to import cleanly under the same DOM heap budget.
    let normal_xml = pzfx_doc(
        r#"<TableSequence>
  <Table ID="tbl-1" TableType="XY"><Title>Dose Response</Title>
    <XColumn><Title>Dose</Title><Subcolumn><d>1</d><d>10</d><d>100</d></Subcolumn></XColumn>
    <YColumn><Title>Response</Title><Subcolumn><d>5.5</d><d>52.0</d><d>94.5</d></Subcolumn></YColumn>
  </Table>
</TableSequence>"#,
    );
    let report = import_pzfx_str(&normal_xml).expect("ordinary .pzfx should import cleanly");
    assert_eq!(report.document.data_sheets.len(), 1);
    assert_eq!(report.document.data_sheets[0].title, "Dose Response");
}
