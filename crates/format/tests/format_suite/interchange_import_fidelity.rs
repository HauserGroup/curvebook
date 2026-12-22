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
