use curvebook_doc::{CellHorizontalAlignment, LayoutItem, TableColumnTarget};
use curvebook_format::archive::{open_project_bytes, open_template_bytes, save_project_bytes, save_template_bytes};
use curvebook_format::prism::import_prism_bytes;
use curvebook_format::pzfx::import_pzfx_str;
use serde_json::json;

use crate::common::ExternalArchiveZipBuilder;

#[test]
fn prism_import_fidelity_survives_curvebook_archive_and_template_roundtrip() {
    let zip = ExternalArchiveZipBuilder::new("Archive Roundtrip")
        .data_sheet_custom(
            "d-1",
            json!({
                "uid": "d-1",
                "title": "Kinetics",
                "subColumnTitleType": "default",
                "dateTimeConversion": { "units": "Hours", "zeroDate": "2026-03-01" },
                "pairwiseComparisonsDataUid": "pw-99",
                "table": {
                    "uid": "t-1",
                    "format": "xy",
                    "dataFormat": "y_single",
                    "xDataSet": "ds-x",
                    "xDataSetFormat": "date_se",
                    "dataSets": ["ds-y"]
                }
            }),
            Some(("t-1", b"00:00:00,00:06:00,10.0\n01:00:00,00:12:00,20.0\n")),
        )
        .json_entry(
            "data/sets/ds-x.json",
            json!({
                "title": "Time",
                "replicates": [
                    { "valueType": "timespan", "commonAttributes": ["SCI_NOTATION"] },
                    { "valueType": "timespan" }
                ]
            }),
        )
        .json_entry(
            "data/sets/ds-y.json",
            json!({
                "title": "Response",
                "replicates": [{
                    "valueType": "real",
                    "commonAttributes": ["SCI_NOTATION"],
                    "cellAttributes": [{ "rows": "0", "attributes": ["SECTION_TITLE"] }],
                    "cellAlignments": [{ "rows": "0~1", "alignment": "right" }]
                }]
            }),
        )
        .info_sheet("info-1", json!({ "uid": "info-1", "title": "Info", "linkedDataSheetID": "d-1", "alertText": "Verify drift" }))
        .analysis(
            "an-1",
            json!({ "uid": "an-1", "title": "Custom", "analysisClass": "CUSTOM_UNMAPPED", "inputSheets": [{"uid": "d-1"}] }),
            None,
            None,
        )
        .json_entry("analyses/an-1/floating_notes/fn-1.json", json!({ "text": "Analysis caveat" }))
        .graph_with_inputs("g-1", "Graph 1", &["ds-y"], None)
        .layout("lay-1", json!({ "uid": "lay-1", "title": "Main Layout", "linkedGraphSheets": ["g-1"] }), None)
        .build();

    let imported = import_prism_bytes(&zip).unwrap();

    // Full .curvebook archive save + streaming reopen must preserve every fidelity field.
    let saved = save_project_bytes(&imported.document).unwrap();
    let reopened = open_project_bytes(&saved).unwrap();

    assert_eq!(reopened.data_sheets[0].format_metadata, imported.document.data_sheets[0].format_metadata);
    let fm = reopened.data_sheets[0].format_metadata.as_ref().unwrap();
    assert_eq!(fm.x_error_cells.len(), 2);
    assert_eq!(fm.x_error_cells[0].active_number(), Some(0.1));
    assert!(fm.x_scientific);
    assert_eq!(fm.scientific_columns, vec![0]);
    assert!(fm.is_section_title(TableColumnTarget::Data { col: 0, subcol: 0 }, 0));
    assert_eq!(fm.cell_alignment(TableColumnTarget::Data { col: 0, subcol: 0 }, 1), Some(CellHorizontalAlignment::Right));
    assert_eq!(fm.subcolumn_title_type.as_deref(), Some("default"));
    assert_eq!(fm.x_zero_date.as_deref(), Some("2026-03-01"));
    assert_eq!(fm.pairwise_comparisons_data_uid.as_deref(), Some("pw-99"));

    assert_eq!(reopened.info_sheets[0].alert_text.as_deref(), Some("Verify drift"));
    assert_eq!(reopened.result_sheets[0].floating_notes.len(), 1);
    assert_eq!(reopened.result_sheets[0].floating_notes[0].body_markdown, "Analysis caveat");
    assert_eq!(reopened.layout_sheets.len(), 1);
    assert!(matches!(reopened.layout_sheets[0].spec.items.as_slice(), [LayoutItem::LiveGraph { .. }]));

    // Template save clears row-bound cells/ranges while keeping column-level formatting flags.
    let tmpl_bytes = save_template_bytes(&reopened).unwrap();
    let tmpl = open_template_bytes(&tmpl_bytes).unwrap();
    let tfm = tmpl.data_sheets[0].format_metadata.as_ref().unwrap();
    assert!(tfm.x_scientific);
    assert_eq!(tfm.scientific_columns, vec![0]);
    assert_eq!(tfm.subcolumn_title_type.as_deref(), Some("default"));
    assert_eq!(tfm.x_zero_date.as_deref(), Some("2026-03-01"));
    assert!(tfm.x_error_cells.is_empty());
    assert!(tfm.section_title_ranges.is_empty());
    assert!(tfm.cell_alignments.is_empty());
    assert!(tfm.pairwise_comparisons_data_uid.is_none());
}

#[test]
fn pzfx_import_fidelity_survives_curvebook_archive_roundtrip() {
    let xml = r##"<?xml version="1.0" encoding="UTF-8"?>
<PrismFile>
  <TableSequence>
    <Table ID="t-1" TableType="XY" XFormat="time" YFormat="replicates" Replicates="1">
      <Title><U>Kinetic</U> <Font Color="#0055AA">Run</Font></Title>
      <XColumn Width="81" Decimals="1" Subcolumns="1"><Title>Hours</Title><Subcolumn><d>0</d><d>2.5</d></Subcolumn></XColumn>
      <XAdvancedColumn Width="81" Decimals="1" Subcolumns="1"><Title>Clock</Title><Subcolumn><d>00:00:00</d><d>02:30:00</d></Subcolumn></XAdvancedColumn>
      <YColumn Width="81" Decimals="2" Subcolumns="1" Scientific="1"><Title>Counts</Title><Subcolumn><d>1.5e6</d><d>3.2e6</d></Subcolumn></YColumn>
    </Table>
  </TableSequence>
</PrismFile>"##;

    let imported = import_pzfx_str(xml).unwrap();
    let saved = save_project_bytes(&imported.document).unwrap();
    let reopened = open_project_bytes(&saved).unwrap();

    let ds = &reopened.data_sheets[0];
    assert_eq!(ds.title, "<u>Kinetic</u> <color=#0055AA>Run</color>");
    let fm = ds.format_metadata.as_ref().unwrap();
    assert_eq!(fm.scientific_columns, vec![0]);
    let td = fm.x_time_display.as_ref().unwrap();
    assert_eq!(td.title.as_deref(), Some("Clock"));
    assert_eq!(td.formatted_labels, vec!["00:00:00", "02:30:00"]);
}

#[test]
fn issue_644_cross_format_pzfx_to_prism_limits_dates_and_large_dom() {
    use curvebook_format::prism::{export_prism_bytes, import_prism_bytes};
    use curvebook_format::pzfx::{export_pzfx_bytes, import_pzfx_bytes};
    use curvebook_format::zip::ZipArchive;

    // Exact issue #644 Item 1 repro: .pzfx upper-lower-limits -> .prism export data.csv must contain 1190,244,201 (not 1190,0,0).
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<PrismFile PrismXMLVersion="5.00">
<Created/><InfoSequence/><TableSequence><Ref ID="Table0" Selected="1"/></TableSequence>
<Table ID="Table0" XFormat="none" YFormat="upper-lower-limits" TableType="TwoWay" EVFormat="AsteriskAfterNumber"><Title>T</Title>
<YColumn Width="81" Decimals="0" Subcolumns="3"><Title>A</Title>
<Subcolumn><d>1190</d></Subcolumn><Subcolumn><d>1434</d></Subcolumn><Subcolumn><d>989</d></Subcolumn></YColumn></Table>
</PrismFile>"#;
    let rep = import_pzfx_str(xml).unwrap();
    let exported = export_prism_bytes(&rep.document).unwrap();
    let zip = ZipArchive::from_bytes(&exported.bytes).unwrap();
    let doc_j: serde_json::Value = serde_json::from_slice(zip.get("document.json").unwrap()).unwrap();
    let sheet_uid = doc_j["sheets"]["data"][0].as_str().unwrap();
    let sheet_j: serde_json::Value = serde_json::from_slice(zip.get(&format!("data/sheets/{sheet_uid}/sheet.json")).unwrap()).unwrap();
    let table_uid = sheet_j["table"]["uid"].as_str().unwrap();
    let csv = std::str::from_utf8(zip.get(&format!("data/tables/{table_uid}/data.csv")).unwrap()).unwrap();
    assert_eq!(csv.trim(), ",1190,244,201", "expected offsets 244 and 201, got {csv:?}");

    // Item 8: A ~2 MB .pzfx table (~180,000 <d> cells) must not trip the 64 MiB XML DOM budget,
    // and round-tripping through both .pzfx and .prism exports must reopen cleanly.
    let mut big_xml = String::with_capacity(2_500_000);
    big_xml.push_str(
        r#"<?xml version="1.0" encoding="UTF-8"?><PrismFile PrismXMLVersion="5.00"><Created/><InfoSequence/><TableSequence><Ref ID="T0" Selected="1"/></TableSequence><Table ID="T0" XFormat="none" TableType="OneWay"><Title>Big</Title>"#,
    );
    for c in 0..20 {
        big_xml.push_str(&format!(r#"<YColumn Width="81" Decimals="1" Subcolumns="1"><Title>C{c}</Title><Subcolumn>"#));
        for r in 0..10_000 {
            big_xml.push_str(&format!("<d>{}</d>", r % 100));
        }
        big_xml.push_str("</Subcolumn></YColumn>");
    }
    big_xml.push_str("</Table></PrismFile>");
    assert!(big_xml.len() >= 1_700_000, "test .pzfx should exceed 1.7 MB, got {}", big_xml.len());
    let big_rep = import_pzfx_str(&big_xml).expect("1.7+ MB .pzfx must open within XML DOM budget");
    assert_eq!(big_rep.document.data_sheets[0].archetype.row_count(), 10_000);
    let big_archive = export_prism_bytes(&big_rep.document).unwrap();
    assert_eq!(import_prism_bytes(&big_archive.bytes).unwrap().document.data_sheets[0].archetype.row_count(), 10_000);
    let big_pzfx = export_pzfx_bytes(&big_rep.document).unwrap();
    assert_eq!(import_pzfx_bytes(&big_pzfx.bytes).unwrap().document.data_sheets[0].archetype.row_count(), 10_000);
}

#[test]
fn issue_644_pzfx_dates_keep_numeric_x_through_prism_export() {
    use curvebook_doc::{Cell, CellValue, TableArchetype};
    use curvebook_format::ImportReport;
    use curvebook_format::prism::{export_prism_bytes, preflight_archive_export};

    let import = |x_format: &str, end_dates: &str| -> ImportReport {
        import_pzfx_str(&format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><PrismFile PrismXMLVersion="5.00"><TableSequence/><Table ID="T0" XFormat="{x_format}" TableType="XY"><Title>Visits</Title><XColumn Subcolumns="1"><Title>Days</Title><Subcolumn><d>0</d><d>7</d></Subcolumn></XColumn><XAdvancedColumn><Title>Date</Title><Subcolumn><d>1-Jan-2020</d><d>8-Jan-2020</d></Subcolumn>{end_dates}</XAdvancedColumn><YColumn Subcolumns="1"><Title>A</Title><Subcolumn><d>1</d><d>2</d></Subcolumn></YColumn></Table></PrismFile>"#
        ))
        .unwrap()
    };
    let x_values = |rep: &ImportReport| -> Vec<CellValue> {
        let TableArchetype::Xy(ref xy) = rep.document.data_sheets[0].archetype else { panic!("expected XY") };
        xy.x_cells.iter().map(|row| row[0].value.clone()).collect()
    };
    let end = "<Subcolumn><d>3-Jan-2020</d><d>10-Jan-2020</d></Subcolumn>";
    for (x_format, end_dates) in [("date", ""), ("startenddate", ""), ("startenddate", end)] {
        let label = format!("{x_format} end dates: {}", !end_dates.is_empty());
        let mut rep = import(x_format, end_dates);
        let exported = export_prism_bytes(&rep.document).unwrap();
        let reopened = import_prism_bytes(&exported.bytes).unwrap();
        assert_eq!(x_values(&reopened), [CellValue::Number(0.0), CellValue::Number(7.0)], "{label}");
        let omitted: Vec<String> = preflight_archive_export(&rep.document).dropped.into_iter().flat_map(|group| group.items).collect();
        assert!(matches!(omitted.as_slice(), [item] if item.contains("Visits") && item.contains("date labels")), "{label}: {omitted:?}");
        assert!(exported.warnings.iter().any(|w| w.source == "table_features"), "{label}: {:?}", exported.warnings);
        if !end_dates.is_empty() {
            let ends = &reopened.document.data_sheets[0].format_metadata.as_ref().unwrap().x_error_cells;
            assert_eq!(ends.as_slice(), [Cell::text("3-Jan-2020"), Cell::text("10-Jan-2020")], "{label}");
        }

        // An edited or cleared X value must win over the label it was imported with.
        let TableArchetype::Xy(ref mut xy) = rep.document.data_sheets[0].archetype else { panic!("expected XY") };
        xy.x_cells[0][0] = Cell::number(100.0);
        xy.x_cells[1][0] = Cell::empty();
        let edited = import_prism_bytes(&export_prism_bytes(&rep.document).unwrap().bytes).unwrap();
        assert_eq!(x_values(&edited), [CellValue::Number(100.0), CellValue::Empty], "{label} edited");
    }
}

#[test]
fn issue_644_pzfx_export_drops_date_label_of_edited_x() {
    use curvebook_doc::Cell;
    use curvebook_format::pzfx::export_pzfx_bytes;

    let xml = r#"<?xml version="1.0" encoding="UTF-8"?><PrismFile PrismXMLVersion="5.00"><TableSequence/><Table ID="T0" XFormat="date" TableType="XY"><Title>Visits</Title><XColumn Subcolumns="1"><Title>Days</Title><Subcolumn><d>0</d><d>7</d></Subcolumn></XColumn><XAdvancedColumn><Title>Date</Title><Subcolumn><d>1-Jan-2020</d><d>8-Jan-2020</d></Subcolumn></XAdvancedColumn><YColumn Subcolumns="1"><Title>A</Title><Subcolumn><d>1</d><d>2</d></Subcolumn></YColumn></Table></PrismFile>"#;
    let mut document = import_pzfx_str(xml).unwrap().document;
    let export = |document: &curvebook_doc::ProjectDocument| {
        let out = export_pzfx_bytes(document).unwrap();
        let missing_dates = out.preflight.dropped.iter().flat_map(|g| &g.items).filter(|i| i.contains("Visits") && i.contains("date label")).count();
        (String::from_utf8(out.bytes).unwrap(), missing_dates)
    };

    // Writing the same value back is not an edit: both labels stay.
    document.data_sheets[0].set_x_or_time_cell(0, 0, Cell::number(0.0)).unwrap();
    let (text, missing_dates) = export(&document);
    assert!(text.contains("1-Jan-2020") && text.contains("8-Jan-2020"), "{text}");
    assert_eq!(missing_dates, 0);

    document.data_sheets[0].set_x_or_time_cell(0, 0, Cell::number(100.0)).unwrap();
    let (text, missing_dates) = export(&document);
    assert!(!text.contains("1-Jan-2020"), "label of the replaced X value must not be exported: {text}");
    assert!(text.contains("8-Jan-2020"), "label of the untouched row must stay: {text}");
    assert_eq!(missing_dates, 1, "the export must report the row without a date");
    let reopened = import_pzfx_str(&text).unwrap().document;
    let labels = &reopened.data_sheets[0].format_metadata.as_ref().unwrap().x_time_display.as_ref().unwrap().formatted_labels;
    assert_eq!(labels.as_slice(), ["", "8-Jan-2020"]);

    // With every date replaced, plain numbers must not be written as if they were dates.
    document.data_sheets[0].set_x_or_time_cell(1, 0, Cell::number(200.0)).unwrap();
    let (text, missing_dates) = export(&document);
    assert_eq!(missing_dates, 1);
    let reopened = import_pzfx_str(&text).unwrap().document;
    let sheet = &reopened.data_sheets[0];
    assert_eq!((0..2).map(|r| sheet.x_or_time_cell(r, 0).and_then(Cell::active_number)).collect::<Vec<_>>(), [Some(100.0), Some(200.0)]);
    let labels = sheet.format_metadata.as_ref().and_then(|fm| fm.x_time_display.as_ref()).map_or(&[][..], |td| td.formatted_labels.as_slice());
    assert!(labels.is_empty(), "{labels:?}");
}

#[test]
fn issue_644_archive_missing_x_dataset_never_invents_or_shifts_values() {
    use curvebook_doc::{Cell, TableArchetype};

    let import = |x_format: Option<&str>, csv: &[u8]| {
        let mut table = json!({ "uid": "t-1", "format": "xy", "dataFormat": "y_single", "xDataSet": "gone", "dataSets": ["ds-y"] });
        if let Some(fmt) = x_format {
            table["xDataSetFormat"] = json!(fmt);
        }
        let zip = ExternalArchiveZipBuilder::new("Missing X")
            .data_sheet_custom("d-1", json!({ "uid": "d-1", "title": "Data", "table": table }), Some(("t-1", csv)))
            .json_entry("data/sets/ds-y.json", json!({ "title": "Y", "replicates": [{ "valueType": "real" }] }))
            .build();
        import_prism_bytes(&zip).unwrap()
    };
    let x_y = |rep: &curvebook_format::ImportReport| -> Vec<(Option<f64>, Option<f64>)> {
        let sheet = &rep.document.data_sheets[0];
        let TableArchetype::Xy(ref xy) = sheet.archetype else { panic!("expected XY") };
        (0..2).map(|r| (xy.x_value_at(r), xy.data_sets[0].cell(r, 0).and_then(Cell::active_number))).collect()
    };
    let warned =
        |rep: &curvebook_format::ImportReport, text: &str| rep.warnings.iter().any(|w| w.message.contains("gone") && w.message.contains(text));

    // A series is described only by the missing file, so X stays blank while Y is kept.
    let series = import(Some("series"), b"10\n20\n");
    assert_eq!(x_y(&series), [(None, Some(10.0)), (None, Some(20.0))]);
    assert!(warned(&series, "X values are left blank"), "{:?}", series.warnings);

    // Without a recorded format the number of X columns is unknown, so Y cannot be located.
    for fmt in [None, Some(" ")] {
        let unknown = import(fmt, b"1,0.1,10\n2,0.1,20\n");
        assert!(unknown.document.data_sheets.is_empty(), "{fmt:?}");
        assert!(warned(&unknown, "skipping table"), "{fmt:?}: {:?}", unknown.warnings);
    }

    // A recorded format still locates every column.
    let known = import(Some("y_errorbar"), b"1,0.1,10\n2,0.1,20\n");
    assert_eq!(x_y(&known), [(Some(1.0), Some(10.0)), (Some(2.0), Some(20.0))]);
}
