use curvebook_doc::{MAX_TITLE_BYTES, TableArchetype, TableColumnTarget, XColumnMode};
use curvebook_format_core::error::ImportWarningKind;
use curvebook_format_pzfx::import_pzfx_str;

use crate::common::{PzfxTableBuilder as Tbl, PzfxXmlBuilder as PzfxDoc};

#[test]
fn pzfx_preserves_scientific_column_attributes_on_x_and_y() {
    let xml = PzfxDoc::new()
        .table(
            Tbl::new("t-sci", "XY")
                .x_format("numbers")
                .y_format("replicates")
                .replicates(1)
                .title("Dose Curve")
                .x_col(&[("Width", "81"), ("Decimals", "2"), ("Subcolumns", "1"), ("Scientific", "1")], Some("Conc"), &[&["1e-9", "1e-6"]])
                .y_col(&[("Width", "81"), ("Decimals", "3"), ("Subcolumns", "1"), ("Scientific", "0")], Some("LinearY"), &[&["1.2", "3.4"]])
                .y_col(&[("Width", "81"), ("Decimals", "3"), ("Subcolumns", "1"), ("Scientific", "1")], Some("SciY"), &[&["2.5e-8", "9.1e-7"]])
                .y_col(&[("Width", "81"), ("Decimals", "3"), ("Subcolumns", "1"), ("scientific", "true")], Some("SciY2"), &[&["4.0e5", "8.0e5"]]),
        )
        .build();

    let report = import_pzfx_str(&xml).unwrap();
    assert!(report.warnings.is_empty(), "unexpected warnings: {:?}", report.warnings);

    let ds = &report.document.data_sheets[0];
    let meta = ds.format_metadata.as_ref().expect("expected TableFormatMetadata");
    assert!(meta.x_scientific);
    assert_eq!(meta.scientific_columns, vec![1, 2]);
    assert!(meta.is_cell_scientific(TableColumnTarget::X { subcol: 0 }, 0));
    assert!(!meta.is_cell_scientific(TableColumnTarget::Data { col: 0, subcol: 0 }, 0));
    assert!(meta.is_cell_scientific(TableColumnTarget::Data { col: 1, subcol: 0 }, 1));
    assert!(meta.is_cell_scientific(TableColumnTarget::Data { col: 2, subcol: 0 }, 0));
}

#[test]
fn pzfx_richtext_preserves_underline_and_font_color_and_ignores_malformed_hex() {
    let xml = r##"<?xml version="1.0" encoding="UTF-8"?>
<PrismFile>
  <TableSequence>
    <Table ID="t-rt" TableType="OneWay">
      <Title><U>Underlined</U> <Font Color="#1A2B3C">Blue</Font> <Font Color="#1A2B3C80" Underline="1">Translucent</Font></Title>
      <FloatingNote ID="fn-1" Color="Yellow">
        <Font Color="#FF00AA"><B><U>Alert</U></B></Font>
        <Font Color="#ZZZZZZ">BadHex</Font>
        <Font Color="#12">ShortHex</Font>
        <Font Color="">EmptyHex</Font>
        <Font Color="#🔥1234">EmojiHex</Font>
        <U></U><Font Color="#00FF00"></Font>
      </FloatingNote>
      <YColumn Width="81" Subcolumns="1">
        <Title><Font Face="Symbol" Color="#008000">a</Font>-<U>level</U></Title>
        <Subcolumn><d>1.0</d><d>2.0</d></Subcolumn>
      </YColumn>
    </Table>
  </TableSequence>
</PrismFile>"##;

    let report = import_pzfx_str(xml).unwrap();
    assert!(report.warnings.is_empty(), "unexpected warnings: {:?}", report.warnings);

    let ds = &report.document.data_sheets[0];
    assert_eq!(ds.title, "<u>Underlined</u> <color=#1A2B3C>Blue</color> <color=#1A2B3C80><u>Translucent</u></color>");

    let TableArchetype::Column(ref col) = ds.archetype else { panic!("expected Column") };
    assert_eq!(col.data_sets[0].title, "<color=#008000>α</color>-<u>level</u>");

    assert_eq!(ds.floating_notes.len(), 1);
    let note_body = &ds.floating_notes[0].body_markdown;
    assert!(note_body.contains("<color=#FF00AA><b><u>Alert</u></b></color>"), "unexpected note body: {note_body}");
    assert!(note_body.contains("BadHex") && note_body.contains("ShortHex") && note_body.contains("EmptyHex") && note_body.contains("EmojiHex"));
    assert!(!note_body.contains("<u></u>") && !note_body.contains("<color=#00FF00>"));
}

#[test]
fn pzfx_preserves_x_advanced_column_time_display_alongside_numeric_x_and_handles_hostile_inputs() {
    let xml = PzfxDoc::new()
        .table(
            Tbl::new("t-time", "XY")
                .x_format("time")
                .y_format("replicates")
                .replicates(1)
                .title("Time Course")
                .x_col(&[("Width", "81"), ("Decimals", "1"), ("Subcolumns", "1")], Some("Elapsed (h)"), &[&["0", "1.5", "3"]])
                .raw_child(
                    r#"<XAdvancedColumn Width="81" Decimals="2" Subcolumns="1" Version="1"><Title>Wall Time</Title><Subcolumn><d>00:00:00</d><d>01:30:00</d><d>03:00:00</d></Subcolumn></XAdvancedColumn>"#,
                )
                .y_col(&[("Width", "81"), ("Decimals", "2"), ("Subcolumns", "1")], Some("Signal"), &[&["10", "20", "30"]]),
        )
        // Hostile XAdvancedColumn: more rows than table, invalid Decimals="99", overlong label.
        .table(
            Tbl::new("t-hostile-adv", "XY")
                .x_format("time")
                .y_format("replicates")
                .replicates(1)
                .title("Hostile Time")
                .x_col(&[("Width", "81"), ("Decimals", "1"), ("Subcolumns", "1")], Some("T"), &[&["0", "1"]])
                .raw_child(format!(
                    r#"<XAdvancedColumn Width="81" Decimals="99" Subcolumns="1"><Title>H</Title><Subcolumn><d>{}</d><d>01:00</d><d>extra-row-3</d><d>extra-row-4</d></Subcolumn></XAdvancedColumn>"#,
                    "x".repeat(MAX_TITLE_BYTES + 64)
                ))
                .y_col(&[("Width", "81"), ("Decimals", "1"), ("Subcolumns", "1")], Some("Y"), &[&["5", "6"]]),
        )
        .build();

    let report = import_pzfx_str(&xml).unwrap();
    let ds = &report.document.data_sheets[0];
    let TableArchetype::Xy(ref xy) = ds.archetype else { panic!("expected XY") };
    assert_eq!(xy.x_mode, XColumnMode::DateOrElapsedTime { unit_label: String::from("Elapsed (h)") });
    assert_eq!(
        (xy.x_cells[0][0].active_number(), xy.x_cells[1][0].active_number(), xy.x_cells[2][0].active_number()),
        (Some(0.0), Some(1.5), Some(3.0))
    );

    let td = ds.format_metadata.as_ref().and_then(|m| m.x_time_display.as_ref()).expect("expected x_time_display");
    assert_eq!(td.title.as_deref(), Some("Wall Time"));
    assert_eq!(td.display_decimals, Some(2));
    assert_eq!(td.format_hint.as_deref(), Some("time"));
    assert_eq!(td.formatted_labels, vec!["00:00:00", "01:30:00", "03:00:00"]);

    // Hostile table imports cleanly: Decimals="99" ignored, extra rows truncated to row_count (2), oversized label clamped.
    let hostile = &report.document.data_sheets[1];
    let htd = hostile.format_metadata.as_ref().and_then(|m| m.x_time_display.as_ref()).expect("expected clamped x_time_display");
    assert_eq!(htd.display_decimals, None);
    assert_eq!(htd.formatted_labels.len(), 2);
    assert!(htd.formatted_labels[0].len() <= MAX_TITLE_BYTES);
    assert_eq!(htd.formatted_labels[1], "01:00");
    assert!(report.warnings.iter().any(|w| w.kind == ImportWarningKind::TruncatedTitle));
}

#[test]
fn issue_644_pzfx_upper_lower_limits_subcolumn_titles_decimal_comma_series_and_info() {
    use curvebook_doc::{CellValue, ConstantValue, SequenceProgression};
    use curvebook_format_pzfx::{export_pzfx_bytes, import_pzfx_bytes};

    // Item 1: upper-lower-limits stores [Center, Upper, Lower] in .pzfx.
    let xml_limits = r#"<?xml version="1.0" encoding="UTF-8"?>
<PrismFile PrismXMLVersion="5.00">
<Created/><InfoSequence/><TableSequence><Ref ID="Table0" Selected="1"/></TableSequence>
<Table ID="Table0" XFormat="none" YFormat="upper-lower-limits" TableType="TwoWay" EVFormat="AsteriskAfterNumber"><Title>T</Title>
<YColumn Width="81" Decimals="0" Subcolumns="3"><Title>A</Title>
<Subcolumn><d>1190</d></Subcolumn><Subcolumn><d>1434</d></Subcolumn><Subcolumn><d>989</d></Subcolumn></YColumn></Table>
</PrismFile>"#;
    let rep1 = import_pzfx_str(xml_limits).unwrap();
    let TableArchetype::Grouped(ref grp) = rep1.document.data_sheets[0].archetype else { panic!("expected Grouped") };
    // CurveBook stores [Mean, LowerLimit, UpperLimit].
    assert_eq!(grp.data_sets[0].cell(0, 0).unwrap().active_number(), Some(1190.0));
    assert_eq!(grp.data_sets[0].cell(0, 1).unwrap().active_number(), Some(989.0));
    assert_eq!(grp.data_sets[0].cell(0, 2).unwrap().active_number(), Some(1434.0));
    // Exporting back to .pzfx must write [Center, Upper, Lower] = 1190, 1434, 989.
    let exp1 = export_pzfx_bytes(&rep1.document).unwrap();
    let exp1_xml = std::str::from_utf8(&exp1.bytes).unwrap();
    let pos_1434 = exp1_xml.find("<d>1434</d>").expect("exported 1434");
    let pos_989 = exp1_xml.find("<d>989</d>").expect("exported 989");
    assert!(pos_1434 < pos_989, "pzfx export must write Upper before Lower: {exp1_xml}");

    // Item 2: <SubColumnTitles OwnSet="1"> has one <Subcolumn> per replicate and <d> across Y columns.
    let xml_titles = r#"<?xml version="1.0" encoding="UTF-8"?>
<PrismFile PrismXMLVersion="5.00">
<Created/><InfoSequence/><TableSequence><Ref ID="Table0" Selected="1"/></TableSequence>
<Table ID="Table0" XFormat="none" YFormat="replicates" Replicates="3" TableType="TwoWay" EVFormat="AsteriskAfterNumber"><Title>T</Title>
<SubColumnTitles OwnSet="1"><Subcolumn><d>a1</d><d>b1</d></Subcolumn><Subcolumn><d>a2</d><d>b2</d></Subcolumn><Subcolumn><d>a3</d><d>b3</d></Subcolumn></SubColumnTitles>
<YColumn Width="81" Decimals="0" Subcolumns="3"><Title>A</Title><Subcolumn><d>1</d></Subcolumn><Subcolumn><d>2</d></Subcolumn><Subcolumn><d>3</d></Subcolumn></YColumn>
<YColumn Width="81" Decimals="0" Subcolumns="3"><Title>B</Title><Subcolumn><d>4</d></Subcolumn><Subcolumn><d>5</d></Subcolumn><Subcolumn><d>6</d></Subcolumn></YColumn></Table>
</PrismFile>"#;
    let rep2 = import_pzfx_str(xml_titles).unwrap();
    let TableArchetype::Grouped(ref grp2) = rep2.document.data_sheets[0].archetype else { panic!("expected Grouped") };
    assert_eq!(grp2.data_sets[0].subcolumn_titles, vec!["a1", "a2", "a3"]);
    assert_eq!(grp2.data_sets[1].subcolumn_titles, vec!["b1", "b2", "b3"]);
    let exp2 = export_pzfx_bytes(&rep2.document).unwrap();
    let exp2_xml = std::str::from_utf8(&exp2.bytes).unwrap();
    assert!(
        exp2_xml.contains("<Subcolumn><d>a1</d><d>b1</d></Subcolumn>"),
        "export must place Y columns inside each replicate <Subcolumn>: {exp2_xml}"
    );
    let reimp2 = import_pzfx_bytes(&exp2.bytes).unwrap();
    let TableArchetype::Grouped(ref grp2_rt) = reimp2.document.data_sheets[0].archetype else { panic!("expected Grouped") };
    assert_eq!(grp2_rt.data_sets[0].subcolumn_titles, vec!["a1", "a2", "a3"]);
    assert_eq!(grp2_rt.data_sets[1].subcolumn_titles, vec!["b1", "b2", "b3"]);

    // Item 3: Decimal-comma values with Decimals != 3 and no dot context must not be multiplied by 1,000.
    let xml_comma = r#"<?xml version="1.0" encoding="UTF-8"?>
<PrismFile PrismXMLVersion="5.00">
<Created/><InfoSequence/><TableSequence><Ref ID="Table0" Selected="1"/></TableSequence>
<Table ID="Table0" XFormat="none" TableType="OneWay" EVFormat="AsteriskAfterNumber"><Title>T</Title>
<YColumn Width="81" Decimals="4" Subcolumns="1"><Title>A</Title><Subcolumn><d>51,024</d><d>13,281</d></Subcolumn></YColumn></Table>
</PrismFile>"#;
    let rep3 = import_pzfx_str(xml_comma).unwrap();
    let TableArchetype::Column(ref col3) = rep3.document.data_sheets[0].archetype else { panic!("expected Column") };
    assert_eq!(col3.data_sets[0].cell(0, 0).unwrap().active_number(), Some(51.024));
    assert_eq!(col3.data_sets[0].cell(1, 0).unwrap().active_number(), Some(13.281));

    // Item 4: .pzfx startenddate and date preserve calendar dates across import and export.
    let xml_dates = r#"<?xml version="1.0" encoding="UTF-8"?>
<PrismFile PrismXMLVersion="5.00">
<Created/><InfoSequence/><TableSequence><Ref ID="TDate" Selected="1"/><Ref ID="TStartEnd"/></TableSequence>
<Table ID="TDate" XFormat="date" TableType="XY" EVFormat="AsteriskAfterNumber"><Title>SingleDate</Title>
<XColumn Width="81" Decimals="0" Subcolumns="1"><Title>Days</Title><Subcolumn><d>0</d><d>7</d></Subcolumn></XColumn>
<XAdvancedColumn Width="81" Decimals="0" Subcolumns="1" Version="1"><Title>Date</Title><Subcolumn><d>2020-01-01</d><d>2020-01-08</d></Subcolumn></XAdvancedColumn>
<YColumn Width="81" Decimals="1" Subcolumns="1"><Title>A</Title><Subcolumn><d>1</d><d>2</d></Subcolumn></YColumn></Table>
<Table ID="TStartEnd" XFormat="startenddate" TableType="XY" EVFormat="AsteriskAfterNumber"><Title>StartEnd</Title>
<XColumn Width="81" Decimals="0" Subcolumns="1"><Title>Days</Title><Subcolumn><d>0</d><d>7</d></Subcolumn></XColumn>
<XAdvancedColumn Width="81" Decimals="0" Subcolumns="2" Version="1"><Title>Dates</Title><Subcolumn><d>2020-01-01</d><d>2020-01-08</d></Subcolumn><Subcolumn><d>2020-01-03</d><d>2020-01-10</d></Subcolumn></XAdvancedColumn>
<YColumn Width="81" Decimals="1" Subcolumns="1"><Title>A</Title><Subcolumn><d>10</d><d>20</d></Subcolumn></YColumn></Table>
</PrismFile>"#;
    let rep4 = import_pzfx_str(xml_dates).unwrap();
    let ds_se = &rep4.document.data_sheets[1];
    let TableArchetype::Xy(ref xy_se) = ds_se.archetype else { panic!("expected XY") };
    assert!(matches!(xy_se.x_mode, XColumnMode::DateOrElapsedTime { .. }), "startenddate must be DateOrElapsedTime, got {:?}", xy_se.x_mode);
    let fm_se = ds_se.format_metadata.as_ref().expect("startenddate metadata");
    assert_eq!(fm_se.x_time_display.as_ref().unwrap().formatted_labels, vec!["2020-01-01", "2020-01-08"]);
    assert_eq!(fm_se.x_error_cells.len(), 2);
    assert_eq!(fm_se.x_error_cells[0].value, CellValue::Text(String::from("2020-01-03")));
    assert_eq!(fm_se.x_error_cells[1].value, CellValue::Text(String::from("2020-01-10")));
    let exp4 = export_pzfx_bytes(&rep4.document).unwrap();
    let reimp4 = import_pzfx_bytes(&exp4.bytes).unwrap();
    assert_eq!(
        reimp4.document.data_sheets[0].format_metadata.as_ref().unwrap().x_time_display.as_ref().unwrap().formatted_labels,
        vec!["2020-01-01", "2020-01-08"]
    );
    let reimp4_se_fm = reimp4.document.data_sheets[1].format_metadata.as_ref().unwrap();
    assert_eq!(reimp4_se_fm.x_time_display.as_ref().unwrap().formatted_labels, vec!["2020-01-01", "2020-01-08"]);
    assert_eq!(reimp4_se_fm.x_error_cells[0].value, CellValue::Text(String::from("2020-01-03")));
    assert_eq!(reimp4_se_fm.x_error_cells[1].value, CellValue::Text(String::from("2020-01-10")));

    // Item 5: XFormat="series" with StartAt and Interval generates X values.
    let xml_series = r#"<?xml version="1.0" encoding="UTF-8"?>
<PrismFile PrismXMLVersion="5.00">
<Created/><InfoSequence/><TableSequence><Ref ID="Table0" Selected="1"/></TableSequence>
<Table ID="Table0" XFormat="series" StartAt="5" Interval="2" TableType="XY" EVFormat="AsteriskAfterNumber"><Title>T</Title>
<XColumn Width="81" Decimals="0" Subcolumns="1"><Title>X</Title><Subcolumn><d/><d/><d/></Subcolumn></XColumn>
<YColumn Width="81" Decimals="0" Subcolumns="1"><Title>A</Title><Subcolumn><d>1</d><d>2</d><d>3</d></Subcolumn></YColumn></Table>
</PrismFile>"#;
    let rep5 = import_pzfx_str(xml_series).unwrap();
    assert!(rep5.warnings.is_empty(), "unexpected warnings on XFormat=series: {:?}", rep5.warnings);
    let TableArchetype::Xy(ref xy5) = rep5.document.data_sheets[0].archetype else { panic!("expected XY") };
    assert_eq!(xy5.x_mode, XColumnMode::GeneratedSequence { start: 5.0, step: 2.0, progression: SequenceProgression::Arithmetic });
    assert_eq!((xy5.x_value_at(0), xy5.x_value_at(1), xy5.x_value_at(2)), (Some(5.0), Some(7.0), Some(9.0)));

    // Item 6: Unnamed info constants are retained with fallback names and leading zeros are preserved.
    let xml_info = r#"<?xml version="1.0" encoding="UTF-8"?>
<PrismFile PrismXMLVersion="5.00">
<Created/>
<InfoSequence><Ref ID="Info0"/></InfoSequence>
<Info ID="Info0"><Title>Meta</Title>
<Constant><Name/><Value>unnamed-val</Value></Constant>
<Constant><Name>Batch</Name><Value>02</Value></Constant>
<Constant><Name>Zero</Name><Value>0</Value></Constant>
<Constant><Name>Frac</Name><Value>0.5</Value></Constant>
</Info>
<TableSequence/>
</PrismFile>"#;
    let rep6 = import_pzfx_str(xml_info).unwrap();
    let info = &rep6.document.info_sheets[0];
    assert_eq!(info.constants.len(), 4, "unnamed constant must not be dropped: {:?}", info.constants);
    assert_eq!(info.constants[0].value, ConstantValue::Text(String::from("unnamed-val")));
    assert_eq!(info.get_constant("Batch").unwrap().value, ConstantValue::Text(String::from("02")));
    assert_eq!(info.get_constant("Zero").unwrap().value, ConstantValue::Number(0.0));
    assert_eq!(info.get_constant("Frac").unwrap().value, ConstantValue::Number(0.5));
}

/// Wrap `tables` in a minimal `.pzfx` document with the given `<Created>` label and top-level info XML.
fn issue_644_doc(created: &str, info: &str, tables: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><PrismFile PrismXMLVersion="5.00"><Created>{created}</Created>{info}<TableSequence/>{tables}</PrismFile>"#
    )
}

fn issue_644_numbers(col: &curvebook_doc::DataSetColumn, row: usize) -> Vec<Option<f64>> {
    (0..col.subcolumn_count()).map(|s| col.cell(row, s).and_then(curvebook_doc::Cell::active_number)).collect()
}

#[test]
fn issue_644_pzfx_ambiguous_info_and_series_commas_are_reported() {
    use curvebook_doc::{ConstantValue, SequenceProgression};

    let info = r#"<Info ID="Info0"><Title>Meta</Title><Constant><Name>Cells</Name><Value>10,000</Value></Constant></Info>"#;
    let table = r#"<Table ID="T0" XFormat="series" StartAt="1,125" Interval="2,500" TableType="XY"><Title>T</Title><YColumn Subcolumns="1"><Title>A</Title><Subcolumn><d>1</d><d>2</d></Subcolumn></YColumn></Table>"#;
    let rep = import_pzfx_str(&issue_644_doc("", info, table)).unwrap();

    // Typed constants keep their thousands reading, and the guess is reported.
    assert_eq!(rep.document.info_sheets[0].get_constant("Cells").unwrap().value, ConstantValue::Number(10_000.0));
    assert!(
        rep.warnings.iter().any(|w| w.kind == ImportWarningKind::CoercedValue && w.source == "Info0" && w.message.contains("10,000")),
        "missing constant warning: {:?}",
        rep.warnings
    );
    // Machine-written sequence attributes never group thousands, but the guess is reported too.
    let TableArchetype::Xy(ref xy) = rep.document.data_sheets[0].archetype else { panic!("expected XY") };
    assert_eq!(xy.x_mode, XColumnMode::GeneratedSequence { start: 1.125, step: 2.5, progression: SequenceProgression::Arithmetic });
    for raw in ["StartAt=\"1,125\"", "Interval=\"2,500\""] {
        assert!(
            rep.warnings.iter().any(|w| w.kind == ImportWarningKind::CoercedValue && w.source == "T0" && w.message.contains(raw)),
            "missing {raw} warning: {:?}",
            rep.warnings
        );
    }
}

#[test]
fn issue_644_pzfx_decimals_three_settles_conflicting_document_evidence() {
    let tables = r#"<Table ID="T0" TableType="OneWay"><Title>T</Title><YColumn Decimals="3" Subcolumns="1"><Title>A</Title><Subcolumn><d>51,024</d></Subcolumn></YColumn></Table>
<Table ID="T1" TableType="OneWay"><Title>T1</Title><YColumn Subcolumns="1"><Title>A</Title><Subcolumn><d>1.5</d></Subcolumn></YColumn></Table>
<Table ID="T2" TableType="OneWay"><Title>T2</Title><YColumn Subcolumns="1"><Title>A</Title><Subcolumn><d>1,5</d></Subcolumn></YColumn></Table>"#;
    let rep = import_pzfx_str(&issue_644_doc("", "", tables)).unwrap();
    let TableArchetype::Column(ref col) = rep.document.data_sheets[0].archetype else { panic!("expected Column") };
    assert_eq!(col.data_sets[0].cell(0, 0).unwrap().active_number(), Some(51.024));
    assert!(rep.warnings.iter().any(|w| w.kind == ImportWarningKind::CoercedValue && w.source == "T0"));
}

#[test]
fn issue_644_pzfx_dropped_end_values_are_reported() {
    let table = |advanced: &str| {
        format!(
            r#"<Table ID="T0" XFormat="startenddate" TableType="XY"><Title>T</Title><XColumn Subcolumns="2"><Title>Days</Title><Subcolumn><d>0</d><d>7</d></Subcolumn><Subcolumn><d>2</d><d>9</d></Subcolumn></XColumn>{advanced}<YColumn Subcolumns="1"><Title>A</Title><Subcolumn><d>1</d><d>2</d></Subcolumn></YColumn></Table>"#
        )
    };
    let reports_loss =
        |xml: &str| import_pzfx_str(xml).unwrap().warnings.iter().any(|w| w.kind == ImportWarningKind::CoercedValue && w.message.contains("XColumn"));
    let start_only = r#"<XAdvancedColumn Subcolumns="1"><Title>D</Title><Subcolumn><d>2020-01-01</d><d>2020-01-08</d></Subcolumn></XAdvancedColumn>"#;
    let both = r#"<XAdvancedColumn Subcolumns="2"><Title>D</Title><Subcolumn><d>2020-01-01</d><d>2020-01-08</d></Subcolumn><Subcolumn><d>2020-01-03</d><d>2020-01-10</d></Subcolumn></XAdvancedColumn>"#;
    assert!(reports_loss(&issue_644_doc("", "", &table(""))), "end values without dates must be reported");
    assert!(reports_loss(&issue_644_doc("", "", &table(start_only))), "end values without end dates must be reported");
    assert!(!reports_loss(&issue_644_doc("", "", &table(both))), "end dates are kept, so nothing is lost");
}

#[test]
fn issue_644_pzfx_reads_limits_and_titles_exported_by_older_releases() {
    use curvebook_format_pzfx::{export_pzfx_bytes, import_pzfx_bytes};

    // Releases up to 0.3.0 wrote the stored order and one flattened title per <Subcolumn>.
    let table = |s1: &str, s2: &str| {
        let col = |t: &str| {
            format!(
                "<YColumn Subcolumns=\"3\"><Title>{t}</Title><Subcolumn><d>10</d></Subcolumn><Subcolumn><d>{s1}</d></Subcolumn><Subcolumn><d>{s2}</d></Subcolumn></YColumn>"
            )
        };
        let titles: String = ["a1", "a2", "a3", "b1", "b2", "b3"].iter().map(|t| format!("<Subcolumn><d>{t}</d></Subcolumn>")).collect();
        format!(
            "<Table ID=\"T0\" YFormat=\"upper-lower-limits\" TableType=\"TwoWay\"><Title>T</Title><SubColumnTitles OwnSet=\"1\">{titles}</SubColumnTitles>{}{}</Table>",
            col("A"),
            col("B")
        )
    };
    let check = |rep: &curvebook_format_core::ImportReport, titles: [[&str; 3]; 2], label: &str| {
        let TableArchetype::Grouped(ref grp) = rep.document.data_sheets[0].archetype else { panic!("expected Grouped") };
        for (ds, expected) in grp.data_sets.iter().zip(titles) {
            assert_eq!(issue_644_numbers(ds, 0), [Some(10.0), Some(8.0), Some(13.0)], "{label}: mean, lower, upper");
            assert_eq!(ds.subcolumn_titles, expected, "{label}");
        }
    };
    let in_order = [["a1", "a2", "a3"], ["b1", "b2", "b3"]];
    let old = import_pzfx_str(&issue_644_doc("CurveBook 0.3.0", "", &table("8", "13"))).unwrap();
    check(&old, in_order, "0.3.0 project export");
    // 0.3.0 passed the upper-first order of other applications straight through.
    let passed_through = import_pzfx_str(&issue_644_doc("CurveBook 0.3.0", "", &table("13", "8"))).unwrap();
    check(&passed_through, [["a1", "a3", "a2"], ["b1", "b3", "b2"]], "0.3.0 pass-through export");

    // Current exports carry the same version number, so they must be told apart from old ones.
    let current = import_pzfx_bytes(&export_pzfx_bytes(&old.document).unwrap().bytes).unwrap();
    check(&current, in_order, "current export");
    assert!(current.warnings.is_empty(), "{:?}", current.warnings);
}

#[test]
fn pzfx_mv_out_of_range_decimals_attr_ignored_and_does_not_perturb_comma_parsing() {
    use curvebook_doc::CellValue;

    // Decimals="256" (> MAX_DISPLAY_DECIMALS = 15) must not populate display_decimals or perturb
    // decimal-comma heuristics under conflicting document evidence.
    let tables = r#"<Table ID="T0" TableType="OneWay" ExtTableType="MultipleVariables"><Title>MV</Title>
<YColumn Width="81" Decimals="256" Subcolumns="1" MVType="Continues"><Title>Conc</Title><Subcolumn><d>51,024</d><d>12</d></Subcolumn></YColumn>
</Table>
<Table ID="T1" TableType="OneWay"><Title>Dot</Title><YColumn Subcolumns="1"><Title>A</Title><Subcolumn><d>1.5</d></Subcolumn></YColumn></Table>
<Table ID="T2" TableType="OneWay"><Title>Comma</Title><YColumn Subcolumns="1"><Title>B</Title><Subcolumn><d>1,5</d></Subcolumn></YColumn></Table>"#;
    let rep = import_pzfx_str(&issue_644_doc("", "", tables)).unwrap();
    let TableArchetype::MultipleVariables(ref mv) = rep.document.data_sheets[0].archetype else { panic!("expected MultipleVariables") };
    assert_eq!(mv.variables[0].display_decimals, None, "out-of-range Decimals=256 must be ignored");
    // Under conflicting doc evidence without a valid Decimals="3", ambiguous 51,024 stays text safely.
    assert_eq!(mv.variables[0].cells[0].value, CellValue::Text(String::from("51,024")));
    assert_eq!(mv.variables[0].cells[1].active_number(), Some(12.0));
}

#[test]
fn pzfx_bare_cr_and_entity_cr_cell_line_breaks_normalize_to_lf_and_roundtrip() {
    use curvebook_doc::CellValue;
    use curvebook_format_pzfx::{export_pzfx_bytes, import_pzfx_bytes};

    let xml = concat!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>",
        "<PrismFile PrismXMLVersion=\"5.00\"><Created/><TableSequence><Ref ID=\"T0\" Selected=\"1\"/></TableSequence>",
        "<Table ID=\"T0\" TableType=\"OneWay\" ExtTableType=\"MultipleVariables\"><Title>LineBreaks</Title>",
        "<YColumn Width=\"81\" Subcolumns=\"1\" MVType=\"Categorical\"><Title>Notes</Title><Subcolumn>",
        "<d>RowA\rLine2</d>",
        "<d>RowB\r\nLine2</d>",
        "<d>RowC&#13;Line2</d>",
        "<d>RowD&#xD;Line2</d>",
        "<d>RowE&#13;&#10;Line2</d>",
        "<d><B>RowF</B>&#13;Line2</d>",
        "</Subcolumn></YColumn></Table></PrismFile>"
    );

    let rep = import_pzfx_str(xml).unwrap();
    let TableArchetype::MultipleVariables(ref mv) = rep.document.data_sheets[0].archetype else { panic!("expected MultipleVariables") };
    let expected = ["RowA\nLine2", "RowB\nLine2", "RowC\nLine2", "RowD\nLine2", "RowE\nLine2", "<b>RowF</b>\nLine2"];
    for (idx, exp) in expected.iter().enumerate() {
        assert_eq!(mv.variables[0].cells[idx].value, CellValue::Text((*exp).to_owned()), "row {idx} must normalize CR to LF");
    }

    let exported = export_pzfx_bytes(&rep.document).unwrap();
    let reimported = import_pzfx_bytes(&exported.bytes).unwrap();
    let TableArchetype::MultipleVariables(ref re_mv) = reimported.document.data_sheets[0].archetype else { panic!("expected MultipleVariables") };
    for (idx, exp) in expected.iter().enumerate() {
        assert_eq!(re_mv.variables[0].cells[idx].value, CellValue::Text((*exp).to_owned()), "row {idx} must round-trip LF cleanly");
    }
}
