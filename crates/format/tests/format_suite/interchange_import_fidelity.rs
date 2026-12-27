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

fn pzfx_table(attrs: &str, body: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><PrismFile PrismXMLVersion="5.00"><TableSequence/><Table ID="T0" {attrs}><Title>T</Title>{body}</Table></PrismFile>"#
    )
}

#[test]
fn issue_644_unnamed_constants_never_reuse_a_real_name() {
    let names = |doc: &curvebook_doc::ProjectDocument| doc.info_sheets[0].constants.iter().map(|c| c.name.clone()).collect::<Vec<_>>();
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?><PrismFile PrismXMLVersion="5.00"><Info ID="I0"><Title>Info</Title><Constant><Name></Name><Value>5</Value></Constant><Constant><Name>constant 1</Name><Value>7</Value></Constant><Constant><Name></Name><Value>9</Value></Constant></Info></PrismFile>"#;
    assert_eq!(names(&import_pzfx_str(xml).unwrap().document), ["Constant 2", "constant 1", "Constant 3"]);

    let zip = ExternalArchiveZipBuilder::new("Constants")
        .info_sheet(
            "info-1",
            json!({ "uid": "info-1", "title": "Info", "constants": [
                { "name": "", "value": "5" }, { "name": "constant 1", "value": "7" }, { "name": "", "value": "9" }
            ] }),
        )
        .build();
    assert_eq!(names(&import_prism_bytes(&zip).unwrap().document), ["Constant 2", "constant 1", "Constant 3"]);
}

#[test]
fn issue_644_single_date_x_exports_to_archive_as_date() {
    use curvebook_format::prism::export_prism_bytes;

    let format_after_export = |x: [&str; 2]| {
        let csv = format!("{},10\n{},20\n", x[0], x[1]);
        let zip = ExternalArchiveZipBuilder::new("Dates")
            .data_sheet_custom(
                "d-1",
                json!({ "uid": "d-1", "title": "Data", "table": {
                    "uid": "t-1", "format": "xy", "dataFormat": "y_single", "xDataSet": "ds-x", "xDataSetFormat": "date", "dataSets": ["ds-y"]
                } }),
                Some(("t-1", csv.as_bytes())),
            )
            .json_entry("data/sets/ds-x.json", json!({ "title": "Day", "format": "date", "replicates": [{ "valueType": "date" }] }))
            .json_entry("data/sets/ds-y.json", json!({ "title": "Y", "replicates": [{ "valueType": "real" }] }))
            .build();
        let exported = export_prism_bytes(&import_prism_bytes(&zip).unwrap().document).unwrap().bytes;
        let archive = curvebook_format::ZipArchive::from_bytes(&exported).unwrap();
        let format = archive
            .iter()
            .filter(|(name, _)| name.starts_with("data/sets/"))
            .filter_map(|(_, bytes)| serde_json::from_slice::<serde_json::Value>(bytes).ok())
            .find(|v| v["title"].to_string().contains("Day"))
            .map(|v| (v["format"].as_str().unwrap().to_owned(), v["replicates"][0]["valueType"].as_str().unwrap().to_owned()));
        let again = import_prism_bytes(&exported).unwrap().document;
        let x0 = again.data_sheets[0].x_or_time_cell(0, 0).cloned();
        (format, x0)
    };
    let (format, x0) = format_after_export(["2020-01-01", "2020-01-08"]);
    assert_eq!(format, Some((String::from("date"), String::from("date"))));
    assert_eq!(x0, Some(curvebook_doc::Cell::text("2020-01-01")));
    // Elapsed values stay time spans, also beside a stray text entry.
    assert_eq!(format_after_export(["01:00:00", "n/a"]).0.map(|f| f.0).as_deref(), Some("timeSpan"));
}

#[test]
fn issue_644_limits_and_their_titles_stay_together() {
    use curvebook_doc::{Cell, TableArchetype};

    let import = |y_format: &str, titles: &str, column: &str| {
        let body = format!(r#"{titles}<YColumn Subcolumns="3"><Title>A</Title>{column}</YColumn>"#);
        let doc = import_pzfx_str(&pzfx_table(&format!(r#"TableType="OneWay" YFormat="{y_format}""#), &body)).unwrap().document;
        let TableArchetype::Column(ref t) = doc.data_sheets[0].archetype else { panic!("expected Column") };
        let col = &t.data_sets[0];
        ((0..3).map(|s| col.cell(0, s).and_then(Cell::active_number)).collect::<Vec<_>>(), col.subcolumn_titles.clone())
    };
    let shared = |a: &str, b: &str| {
        format!(
            "<SubColumnTitles OwnSet=\"0\"><Subcolumn><d>Mid</d></Subcolumn><Subcolumn><d>{a}</d></Subcolumn><Subcolumn><d>{b}</d></Subcolumn></SubColumnTitles>"
        )
    };

    // Only the upper limit is present: it must not land in the lower slot.
    let (values, _) = import("upper-lower-limits", "", "<Subcolumn><d>50</d></Subcolumn><Subcolumn><d>62</d></Subcolumn>");
    assert_eq!(values, [Some(50.0), None, Some(62.0)]);

    // Inline titles say the values are already lower-first, so the shared titles must not be swapped either.
    let lower_first =
        "<Subcolumn><d>50</d></Subcolumn><Subcolumn><Title>Lower</Title><d>40</d></Subcolumn><Subcolumn><Title>Upper</Title><d>62</d></Subcolumn>";
    let (values, titles) = import("upper-lower-limits", &shared("From", "To"), lower_first);
    assert_eq!((values, titles), (vec![Some(50.0), Some(40.0), Some(62.0)], vec!["Mid".into(), "From".into(), "To".into()]));

    // Without inline titles the file order is upper-first and both follow.
    let plain = "<Subcolumn><d>50</d></Subcolumn><Subcolumn><d>62</d></Subcolumn><Subcolumn><d>40</d></Subcolumn>";
    let (values, titles) = import("upper-lower-limits", &shared("To", "From"), plain);
    assert_eq!((values, titles), (vec![Some(50.0), Some(40.0), Some(62.0)], vec!["Mid".into(), "From".into(), "To".into()]));

    // Low/high columns reordered because of their inline titles take the shared titles along.
    let upper_first =
        "<Subcolumn><d>50</d></Subcolumn><Subcolumn><Title>Upper</Title><d>62</d></Subcolumn><Subcolumn><Title>Lower</Title><d>40</d></Subcolumn>";
    let (values, titles) = import("low-high", &shared("To", "From"), upper_first);
    assert_eq!((values, titles), (vec![Some(50.0), Some(40.0), Some(62.0)], vec!["Mid".into(), "From".into(), "To".into()]));
}

#[test]
fn issue_644_second_x_column_keeps_numbers_and_exclusions_through_pzfx() {
    use curvebook_doc::{Cell, CellValue};
    use curvebook_format::pzfx::export_pzfx_bytes;

    let second_column = |first: [&str; 2], second: [&str; 2]| {
        let x = format!(
            r#"<XColumn Subcolumns="1"><Title>Days</Title><Subcolumn><d>0</d><d>7</d></Subcolumn></XColumn><XAdvancedColumn Subcolumns="2"><Title>D</Title><Subcolumn><d>{}</d><d>{}</d></Subcolumn><Subcolumn><d Excluded="1">{}</d><d>{}</d></Subcolumn></XAdvancedColumn><YColumn Subcolumns="1"><Title>A</Title><Subcolumn><d>1</d><d>2</d></Subcolumn></YColumn>"#,
            first[0], first[1], second[0], second[1]
        );
        let once = import_pzfx_str(&pzfx_table(r#"XFormat="startenddate" TableType="XY""#, &x)).unwrap().document;
        let twice = import_pzfx_str(&String::from_utf8(export_pzfx_bytes(&once).unwrap().bytes).unwrap()).unwrap().document;
        [once, twice].map(|doc| doc.data_sheets[0].format_metadata.as_ref().unwrap().x_error_cells.clone())
    };
    let excluded = |value: CellValue| Cell { value, excluded: true };
    for cells in second_column(["0", "7"], ["0.5", "1.25"]) {
        assert_eq!(cells, [excluded(CellValue::Number(0.5)), Cell::number(1.25)]);
    }
    // Beside real dates every entry stays exactly as written.
    // The same holds when the start dates are blank.
    for first in [["1-Jan-2020", "8-Jan-2020"], ["", ""]] {
        for cells in second_column(first, ["2021", "9.5"]) {
            assert_eq!(cells, [excluded(CellValue::Text("2021".into())), Cell::text("9.5")], "{first:?}");
        }
    }
}

#[test]
fn issue_644_series_attribute_alone_warns_when_it_settles_grouped_cells() {
    use curvebook_doc::Cell;

    let import = |y1: &str| {
        let body = format!(
            r#"<XColumn Subcolumns="1"><Title>X</Title></XColumn><YColumn Subcolumns="1"><Title>A</Title><Subcolumn><d>51,024</d><d>{y1}</d></Subcolumn></YColumn>"#
        );
        let rep = import_pzfx_str(&pzfx_table(r#"TableType="XY" XFormat="series" StartAt="0.5" Interval="1""#, &body)).unwrap();
        let curvebook_doc::TableArchetype::Xy(ref xy) = rep.document.data_sheets[0].archetype else { panic!("expected XY") };
        (xy.data_sets[0].cell(0, 0).and_then(Cell::active_number), rep.warnings.iter().filter(|w| w.message.contains("thousands-grouped")).count())
    };
    assert_eq!(import("7"), (Some(51_024.0), 1));
    // A dot decimal among the cells themselves is firm evidence.
    assert_eq!(import("7.5"), (Some(51_024.0), 0));
}

#[test]
fn prism_export_note_names_the_unit_written_for_an_unknown_start_end_date_unit() {
    use curvebook_format::prism::{export_prism_bytes, preflight_archive_export};

    let notes_and_unit = |title: &str| {
        let body = format!(
            r#"<XColumn Subcolumns="1"><Title>{title}</Title><Subcolumn><d>5</d><d>7</d></Subcolumn></XColumn><XAdvancedColumn Subcolumns="2"><Title>D</Title><Subcolumn><d>1-Jan-2020</d><d>8-Jan-2020</d></Subcolumn><Subcolumn><d>3-Jan-2020</d><d>10-Jan-2020</d></Subcolumn></XAdvancedColumn><YColumn Subcolumns="1"><Title>A</Title><Subcolumn><d>1</d><d>2</d></Subcolumn></YColumn>"#
        );
        let doc = import_pzfx_str(&pzfx_table(r#"XFormat="startenddate" TableType="XY""#, &body)).unwrap().document;
        let notes: Vec<String> = preflight_archive_export(&doc)
            .dropped
            .iter()
            .flat_map(|group| group.items.clone())
            .filter(|item| item.contains("elapsed X unit"))
            .collect();
        let back = import_prism_bytes(&export_prism_bytes(&doc).unwrap().bytes).unwrap().document;
        let curvebook_doc::TableArchetype::Xy(ref xy) = back.data_sheets[0].archetype else { panic!("expected XY") };
        let curvebook_doc::XColumnMode::DateOrElapsedTime { ref unit_label } = xy.x_mode else { panic!("expected elapsed X") };
        (notes, unit_label.clone())
    };
    let (notes, unit) = notes_and_unit("Visit");
    assert_eq!(unit, "Hours");
    assert!(matches!(notes.as_slice(), [note] if note.contains("`Visit`") && note.contains("written as hours")), "{notes:?}");
    assert_eq!(notes_and_unit("Days"), (Vec::new(), String::from("Days")));
}

#[test]
fn pzfx_export_notes_only_name_losses_that_happen_on_reopen() {
    use curvebook_doc::{ColumnDesignHint, ColumnTable, ConstantValue, DataSheet, InfoConstant, InfoSheet, ProjectDocument, TableArchetype};
    use curvebook_format::pzfx::{export_pzfx_bytes, import_pzfx_bytes};

    let mut doc = ProjectDocument::new("Notes").unwrap();
    let mut info = InfoSheet::new_preseeded("info-1", "Protocol").unwrap();
    info.constants.clear();
    for (name, text) in [("Batch", "007"), ("Dose", "7")] {
        info.constants.push(InfoConstant::new(name, ConstantValue::Text(text.into()), None).unwrap());
    }
    doc.info_sheets.push(info);
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 40, 10_000).unwrap();
    for set in &mut col.data_sets {
        for row in 0..10_000 {
            set.cells[row][0] = curvebook_doc::Cell::number(1.5);
        }
    }
    doc.add_data_sheet(DataSheet::new("d-1", "Large", TableArchetype::Column(col)).unwrap()).unwrap();

    let out = export_pzfx_bytes(&doc).unwrap();
    let back = import_pzfx_bytes(&out.bytes).unwrap().document;
    let constant = |name: &str| back.info_sheets[0].get_constant(name).unwrap().value.clone();
    assert_eq!((constant("Batch"), constant("Dose")), (ConstantValue::Text("007".into()), ConstantValue::Number(7.0)));
    let items: Vec<&String> = out.preflight.dropped.iter().flat_map(|group| &group.items).collect();
    assert!(items.iter().any(|item| item.contains("1 numeric-looking text constant(s) (e.g. `7`)")), "{items:?}");
    assert!(!items.iter().any(|item| item.contains("import budget")), "{items:?}");
}
