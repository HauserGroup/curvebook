use curvebook_doc::{
    CellHorizontalAlignment, CellValue, LayoutItem, MAX_FLOATING_NOTE_BODY_BYTES, MAX_FLOATING_NOTES_PER_SHEET, MAX_LAYOUT_ITEMS, TableArchetype,
    TableColumnTarget, XColumnMode,
};
use curvebook_format_archive::{export_prism_bytes, import_prism_bytes};
use curvebook_format_core::error::{FormatError, ImportWarningKind};
use curvebook_palette::Rgba8;
use serde_json::json;

use crate::common::{ExternalArchiveZipBuilder, encode_rgba_png};

#[test]
fn prism_analysis_floating_notes_import_for_live_and_snapshot_and_fallback_scan() {
    let big_body = "α".repeat(MAX_FLOATING_NOTE_BODY_BYTES);
    let zip = ExternalArchiveZipBuilder::new("Analysis Notes")
        .data_sheet_custom(
            "d-1",
            json!({
                "uid": "d-1",
                "title": "Groups",
                "table": {
                    "uid": "t-1",
                    "format": "column",
                    "dataFormat": "y_single",
                    "dataSets": ["ds-a", "ds-b"]
                }
            }),
            Some(("t-1", b"1.0,4.0\n2.0,5.0\n3.0,6.0\n")),
        )
        .dataset("ds-a", "Ctrl", &["real"])
        .dataset("ds-b", "Drug", &["real"])
        // 1. Live-promoted analysis (descriptive stats) with explicit `floatingNotes` list
        .analysis(
            "an-live",
            json!({
                "uid": "an-live",
                "title": "Live Descriptive",
                "analysisClass": "COLUMN_STATISTICS",
                "inputSheets": [{"uid": "d-1"}],
                "floatingNotes": ["fn-live-1", {"uid": "fn-live-2"}, "fn-live-1", "fn-missing", "fn-corrupt"]
            }),
            Some(json!({ "version": "1.0", "content": {} })),
            Some(json!({ "version": "1.0", "content": {} })),
        )
        .json_entry(
            "analyses/an-live/floating_notes/fn-live-1.json",
            json!({
                "text": {
                    "string": "Check mean",
                    "formatting": [{"range": "6~9", "attributes": {"fontWeight": "bold"}}]
                },
                "position": "24;48",
                "size": {"width": 200.0, "height": 100.0},
                "color": "blue",
                "isCollapsed": true
            }),
        )
        .json_entry("analyses/an-live/floating_notes/fn-live-2.json", json!({ "text": big_body }))
        .entry("analyses/an-live/floating_notes/fn-corrupt.json", b"{bad json".as_slice())
        // Unscoped note belonging to another analysis must never leak into an-live.
        .json_entry("analyses/an-other/floating_notes/fn-missing.json", json!({ "text": "Wrong sheet" }))
        // 2. Imported read-only snapshot analysis WITHOUT `floatingNotes` key -> directory fallback scan
        .analysis(
            "an-snap",
            json!({
                "uid": "an-snap",
                "title": "Custom Snapshot",
                "analysisClass": "UNSUPPORTED_CUSTOM_MODEL",
                "inputSheets": [{"uid": "d-1"}]
            }),
            None,
            None,
        )
        .json_entry("analyses/an-snap/floating_notes/note-b.json", json!({ "text": "Second note", "color": "#112233", "position": [10.0, 20.0] }))
        .json_entry("analyses/an-snap/floating_notes/note-a.json", json!({ "text": "First note" }))
        .json_entry("analyses/an-snap/floating_notes/note-notext.json", json!({ "color": "yellow" }))
        .build();

    let rep = import_prism_bytes(&zip).unwrap();
    assert_eq!(rep.document.result_sheets.len(), 2);

    let live = &rep.document.result_sheets[0];
    assert_eq!(live.floating_notes.len(), 2, "expected 2 valid notes on live analysis");
    assert_eq!(live.floating_notes[0].id.as_str(), "fn-live-1");
    assert_eq!(live.floating_notes[0].body_markdown, "Check <b>mean</b>");
    assert_eq!(live.floating_notes[0].bounds_pt.x, 24.0);
    assert_eq!(live.floating_notes[0].bounds_pt.width, 200.0);
    assert_eq!(live.floating_notes[0].fill_color, Rgba8::rgb(0xC6, 0xE2, 0xFF));
    assert!(live.floating_notes[0].minimized);
    assert_eq!(live.floating_notes[1].id.as_str(), "fn-live-2");
    assert!(live.floating_notes[1].body_markdown.len() <= MAX_FLOATING_NOTE_BODY_BYTES);

    let snap = &rep.document.result_sheets[1];
    assert_eq!(snap.floating_notes.len(), 2, "expected 2 fallback-scanned notes on snapshot analysis");
    assert_eq!(snap.floating_notes[0].id.as_str(), "note-a");
    assert_eq!(snap.floating_notes[0].body_markdown, "First note");
    assert_eq!(snap.floating_notes[1].id.as_str(), "note-b");
    assert_eq!(snap.floating_notes[1].body_markdown, "Second note");
    assert_eq!(snap.floating_notes[1].fill_color, Rgba8::rgb(0x11, 0x22, 0x33));

    assert!(rep.warnings.iter().any(|w| w.kind == ImportWarningKind::CoercedValue && w.message.contains("truncated")));
    assert!(rep.warnings.iter().any(|w| w.kind == ImportWarningKind::MissingMetadata && w.message.contains("fn-missing")));
}

#[test]
fn prism_analysis_floating_notes_cap_enforced_at_max_per_sheet() {
    let mut builder = ExternalArchiveZipBuilder::new("Note Cap");
    let mut refs = Vec::new();
    for i in 0..(MAX_FLOATING_NOTES_PER_SHEET + 5) {
        let nid = format!("n-{i:03}");
        builder = builder.json_entry(format!("analyses/an-cap/floating_notes/{nid}.json"), json!({ "text": format!("Note {i}") }));
        refs.push(nid);
    }
    let zip = builder
        .analysis(
            "an-cap",
            json!({
                "uid": "an-cap",
                "title": "Many Notes",
                "analysisClass": "UNSUPPORTED_CUSTOM",
                "floatingNotes": refs
            }),
            None,
            None,
        )
        .build();

    let rep = import_prism_bytes(&zip).unwrap();
    assert_eq!(rep.document.result_sheets[0].floating_notes.len(), MAX_FLOATING_NOTES_PER_SHEET);
    assert!(rep.warnings.iter().any(|w| w.kind == ImportWarningKind::IgnoredSection && w.message.contains("analysis floating note")));
}

#[test]
fn prism_layout_rebuilds_multi_panel_from_linked_graph_sheets_when_preview_absent() {
    let png = encode_rgba_png(4, 4);
    let zip = ExternalArchiveZipBuilder::new("Layouts")
        .data_sheet_custom(
            "d-1",
            json!({
                "uid": "d-1",
                "title": "Series",
                "table": {
                    "uid": "t-1",
                    "format": "xy",
                    "dataFormat": "y_single",
                    "xDataSet": "ds-x",
                    "dataSets": ["ds-y1", "ds-y2", "ds-y3"]
                }
            }),
            Some(("t-1", b"1,10,20,30\n2,15,25,35\n")),
        )
        .dataset("ds-x", "X", &["real"])
        .dataset("ds-y1", "Y1", &["real"])
        .dataset("ds-y2", "Y2", &["real"])
        .dataset("ds-y3", "Y3", &["real"])
        .graph_with_inputs("g-1", "Panel A", &["ds-y1"], Some(b"PCFFGRA4"))
        .graph_with_inputs("g-2", "Panel B", &["ds-y2"], Some(b"PCFFGRA4"))
        .graph_with_inputs("g-3", "Panel C", &["ds-y3"], Some(b"PCFFGRA4"))
        // Layout without preview.png -> rebuild multi-panel grid from linkedGraphSheets (strings + objects + duplicate + unresolved)
        .layout(
            "lay-rebuilt",
            json!({
                "uid": "lay-rebuilt",
                "title": "Figure 1",
                "highlightColor": "#336699",
                "linkedGraphSheets": ["g-1", {"uid": "g-2"}, "g-1", "g-3", "g-nonexistent"]
            }),
            None,
        )
        .entry("layouts/lay-rebuilt/data.bin", b"PCFFGRA4".as_slice())
        // Layout with preview.png -> keeps preview EmbeddedImage path
        .layout(
            "lay-preview",
            json!({
                "uid": "lay-preview",
                "title": "Figure 2 Preview",
                "linkedGraphSheets": ["g-1", "g-2"]
            }),
            Some(png),
        )
        // Layout with only unresolved graphs and no preview -> no layout sheet created
        .layout(
            "lay-unresolved",
            json!({
                "uid": "lay-unresolved",
                "title": "Orphan Layout",
                "linkedGraphSheets": ["g-missing"]
            }),
            None,
        )
        .build();

    let rep = import_prism_bytes(&zip).unwrap();
    assert_eq!(rep.document.graph_sheets.len(), 3);
    assert_eq!(rep.document.layout_sheets.len(), 2);

    let rebuilt = &rep.document.layout_sheets[0];
    assert_eq!(rebuilt.title, "Figure 1");
    assert_eq!(rebuilt.color_tag, Some(Rgba8::rgb(0x33, 0x66, 0x99)));
    assert_eq!(rebuilt.spec.grid_template, Some((2, 2)));
    assert_eq!(rebuilt.spec.items.len(), 3);

    let page = rebuilt.spec.page_size_pt();
    let mut rects = Vec::new();
    for (idx, item) in rebuilt.spec.items.iter().enumerate() {
        let LayoutItem::LiveGraph { id, graph_sheet_id, bounds_pt, scale_percent, .. } = item else {
            panic!("expected LiveGraph panel at {idx}");
        };
        assert_eq!(id, &format!("panel-{}", idx + 1));
        assert_eq!(*graph_sheet_id, rep.document.graph_sheets[idx].id);
        assert_eq!(*scale_percent, 100.0);
        assert!(bounds_pt.width > 0.0 && bounds_pt.height > 0.0 && bounds_pt.is_finite());
        assert!(bounds_pt.x >= 0.0 && bounds_pt.y >= 0.0);
        assert!(bounds_pt.x + bounds_pt.width <= page.width + 1e-6);
        assert!(bounds_pt.y + bounds_pt.height <= page.height + 1e-6);
        rects.push(*bounds_pt);
    }
    // Verify panels do not overlap.
    for i in 0..rects.len() {
        for j in (i + 1)..rects.len() {
            let a = rects[i];
            let b = rects[j];
            let separated =
                a.x + a.width <= b.x + 1e-6 || b.x + b.width <= a.x + 1e-6 || a.y + a.height <= b.y + 1e-6 || b.y + b.height <= a.y + 1e-6;
            assert!(separated, "panels {i} and {j} overlap: {a:?} vs {b:?}");
        }
    }

    // Preview layout preserves EmbeddedImage behavior.
    let preview = &rep.document.layout_sheets[1];
    assert_eq!(preview.spec.items.len(), 1);
    assert!(matches!(preview.spec.items[0], LayoutItem::EmbeddedImage { .. }));

    assert!(rep.warnings.iter().any(|w| {
        w.kind == ImportWarningKind::UnsupportedGraphOrLayout
            && w.message.contains("rebuilt multi-panel layout with 3 linked graph panel(s)")
            && w.message.contains("1 linked graph reference(s) could not be resolved")
    }));
}

#[test]
fn prism_layout_rebuild_caps_linked_graphs_at_max_layout_items() {
    let mut builder = ExternalArchiveZipBuilder::new("Layout Cap")
        .data_sheet_custom(
            "d-1",
            json!({
                "uid": "d-1",
                "title": "D",
                "table": { "uid": "t-1", "format": "column", "dataFormat": "y_single", "dataSets": ["ds-1"] }
            }),
            Some(("t-1", b"1\n2\n")),
        )
        .dataset("ds-1", "A", &["real"]);

    let mut graph_uids = Vec::new();
    for i in 0..(MAX_LAYOUT_ITEMS + 4) {
        let gid = format!("g-{i:03}");
        builder = builder.graph_with_inputs(&gid, &format!("G {i}"), &["ds-1"], None);
        graph_uids.push(gid);
    }
    let zip = builder.layout("lay-huge", json!({ "uid": "lay-huge", "title": "Huge Layout", "linkedGraphSheets": graph_uids }), None).build();

    let rep = import_prism_bytes(&zip).unwrap();
    assert_eq!(rep.document.layout_sheets.len(), 1);
    assert_eq!(rep.document.layout_sheets[0].spec.items.len(), MAX_LAYOUT_ITEMS);
    assert!(rep.warnings.iter().any(|w| w.message.contains("omitted 4 panel(s)")));
}

#[test]
fn prism_preserves_date_se_cell_attributes_alignments_sheet_metadata_and_info_alert_text() {
    let huge_alert = "⚠".repeat(MAX_FLOATING_NOTE_BODY_BYTES);
    let zip = ExternalArchiveZipBuilder::new("Metadata")
        .data_sheet_custom(
            "d-meta",
            json!({
                "uid": "d-meta",
                "title": "Kinetics",
                "subColumnTitleType": "custom_replicates",
                "dateTimeConversion": { "units": "Hours", "zeroDate": "2026-01-15" },
                "pairwiseComparisonsDataUid": "pw-data-42",
                "cellAlignments": [
                    { "target": "rowTitles", "rows": "0~1", "alignment": "right" },
                    { "column": 1, "replicate": 0, "rows": "*", "alignment": "decimal" },
                    { "column": 0, "rows": "0", "alignment": "BOGUS_IGNORED" }
                ],
                "table": {
                    "uid": "t-meta",
                    "format": "xy",
                    "dataFormat": "y_high_low",
                    "xDataSet": "ds-x",
                    "xDataSetFormat": "date_se",
                    "rowTitlesDataSet": "ds-rt",
                    "dataSets": ["ds-y0", "ds-y1"]
                }
            }),
            // rowTitle, X, X_err, Y0_mean, Y0_+err, Y0_-err, Y1_mean, Y1_+err, Y1_-err
            Some((
                "t-meta",
                b"Phase A,00:00:00,00:15:00,10,1,2,100,5,6\nPhase B,01:30:00,00:30:00,20,2,3,200,7,8\nPhase C,03:00:00,,30,3,4,300,9,10\n",
            )),
        )
        .json_entry(
            "data/sets/ds-rt.json",
            json!({
                "title": "Row",
                "replicates": [{
                    "valueType": "string",
                    "cellAttributes": [{ "rows": "0,2", "attributes": ["SECTION_TITLE"] }]
                }]
            }),
        )
        .json_entry(
            "data/sets/ds-x.json",
            json!({
                "title": "Time",
                "dateTimeConversion": { "units": "Hours", "zeroDate": "2026-02-01" },
                "replicates": [
                    {
                        "valueType": "timespan",
                        "commonAttributes": ["SCI_NOTATION"],
                        "cellAlignments": [{ "rows": "0~999999", "alignment": "center" }]
                    },
                    {
                        "valueType": "timespan",
                        "cellAttributes": [{ "rows": "1", "attributes": ["EXCLUDED"] }]
                    }
                ]
            }),
        )
        .json_entry(
            "data/sets/ds-y0.json",
            json!({
                "title": "Series 0",
                "replicates": [
                    {
                        "valueType": "real",
                        "cellAttributes": [
                            { "rows": "0~1", "attributes": ["SCI_NOTATION"] },
                            { "rows": "0", "attributes": ["SECTION_TITLE"] }
                        ],
                        "cellAlignments": { "left": "0", "right": "1~2" }
                    },
                    {
                        // +Err in .prism -> swapped to CurveBook subcolumn 2
                        "valueType": "real",
                        "cellAttributes": [{ "rows": "1~2", "attributes": ["SCI_NOTATION"] }]
                    },
                    {
                        // -Err in .prism -> swapped to CurveBook subcolumn 1
                        "valueType": "real",
                        "cellAttributes": [{ "rows": "2", "attributes": ["SECTION_TITLE"] }]
                    }
                ]
            }),
        )
        .json_entry(
            "data/sets/ds-y1.json",
            json!({
                "title": "Series 1",
                "replicates": [
                    { "valueType": "real", "commonAttributes": ["SCI_NOTATION"] },
                    { "valueType": "real", "commonAttributes": ["SCI_NOTATION"] },
                    { "valueType": "real", "commonAttributes": ["SCI_NOTATION"] }
                ]
            }),
        )
        .info_sheet(
            "info-1",
            json!({
                "uid": "info-1",
                "title": "Experiment Info",
                "linkedDataSheetID": "d-meta",
                "notesText": "Protocol notes",
                "alertText": {
                    "string": "Caution: cold chain",
                    "formatting": [{"range": "0~7", "attributes": {"fontWeight": "bold", "color": "#CC0000"}}]
                }
            }),
        )
        .info_sheet(
            "info-big-alert",
            json!({
                "uid": "info-big-alert",
                "title": "Huge Alert",
                "alertText": huge_alert
            }),
        )
        .build();

    let rep = import_prism_bytes(&zip).unwrap();
    // The X errors are kept, but nothing reads them, so the user is told once.
    let x_error_notes: Vec<_> = rep.warnings.iter().filter(|w| w.message.contains("date_se")).collect();
    assert!(
        matches!(x_error_notes.as_slice(), [w] if w.message.contains("kept in the project but not shown")),
        "expected one date_se notice: {:?}",
        rep.warnings
    );

    let ds = &rep.document.data_sheets[0];
    let TableArchetype::Xy(ref xy) = ds.archetype else { panic!("expected Xy") };
    assert_eq!(xy.x_mode, XColumnMode::DateOrElapsedTime { unit_label: String::from("Hours") });
    assert_eq!(xy.x_cells[0][0].active_number(), Some(0.0));
    assert_eq!(xy.x_cells[1][0].active_number(), Some(1.5));
    assert_eq!(xy.x_cells[2][0].active_number(), Some(3.0));

    let meta = ds.format_metadata.as_ref().expect("expected TableFormatMetadata");
    assert_kinetics_format_metadata(meta);

    // 6. Info alertText preserved + oversized alertText truncated safely + round-trips through `.prism` export.
    let info0 = &rep.document.info_sheets[0];
    assert_eq!(info0.alert_text.as_deref(), Some("<color=#CC0000><b>Caution:</b></color> cold chain"));
    let info1 = &rep.document.info_sheets[1];
    assert!(info1.alert_text.as_deref().unwrap().len() <= MAX_FLOATING_NOTE_BODY_BYTES);
    assert!(rep.warnings.iter().any(|w| w.kind == ImportWarningKind::CoercedValue && w.message.contains("alertText")));

    let exported = export_prism_bytes(&rep.document).unwrap();
    let reimported = import_prism_bytes(&exported.bytes).unwrap();
    assert_eq!(reimported.document.info_sheets[0].alert_text, info0.alert_text);
}

fn assert_kinetics_format_metadata(meta: &curvebook_doc::TableFormatMetadata) {
    // 1. date_se secondary error column preserved (converted to Hours, with exclusion on row 1 and empty row 2).
    assert_eq!(meta.x_error_cells.len(), 3);
    assert_eq!(meta.x_error_cells[0].active_number(), Some(0.25));
    assert!(!meta.x_error_cells[0].excluded);
    assert!(meta.x_error_cells[1].excluded);
    assert_eq!(meta.x_error_cells[1].value, CellValue::Number(0.5));
    assert!(meta.x_error_cells[2].is_empty());

    // 2. Scalar metadata (x_set zeroDate overrides sheet.json zeroDate).
    assert_eq!(meta.subcolumn_title_type.as_deref(), Some("custom_replicates"));
    assert_eq!(meta.x_zero_date.as_deref(), Some("2026-02-01"));
    assert_eq!(meta.pairwise_comparisons_data_uid.as_deref(), Some("pw-data-42"));

    // 3. SCI_NOTATION (column-level & swapped subcolumn cell ranges).
    assert!(meta.x_scientific);
    assert_eq!(meta.scientific_columns, vec![1]);
    assert!(meta.is_cell_scientific(TableColumnTarget::Data { col: 0, subcol: 0 }, 0));
    assert!(meta.is_cell_scientific(TableColumnTarget::Data { col: 0, subcol: 0 }, 1));
    assert!(!meta.is_cell_scientific(TableColumnTarget::Data { col: 0, subcol: 0 }, 2));
    assert!(meta.is_cell_scientific(TableColumnTarget::Data { col: 0, subcol: 2 }, 1));
    assert!(meta.is_cell_scientific(TableColumnTarget::Data { col: 0, subcol: 2 }, 2));
    assert!(!meta.is_cell_scientific(TableColumnTarget::Data { col: 0, subcol: 1 }, 1));

    // 4. SECTION_TITLE (row titles + swapped -Err replicate 2 -> subcol 1).
    assert!(meta.is_section_title(TableColumnTarget::RowTitles, 0));
    assert!(!meta.is_section_title(TableColumnTarget::RowTitles, 1));
    assert!(meta.is_section_title(TableColumnTarget::RowTitles, 2));
    assert!(meta.is_section_title(TableColumnTarget::Data { col: 0, subcol: 0 }, 0));
    assert!(meta.is_section_title(TableColumnTarget::Data { col: 0, subcol: 1 }, 2));

    // 5. cellAlignments (both replicate-level & sheet-level, with huge 0~999999 clamped to 0..=2).
    assert_eq!(meta.cell_alignment(TableColumnTarget::X { subcol: 0 }, 2), Some(CellHorizontalAlignment::Center));
    assert_eq!(meta.cell_alignment(TableColumnTarget::RowTitles, 1), Some(CellHorizontalAlignment::Right));
    assert_eq!(meta.cell_alignment(TableColumnTarget::Data { col: 0, subcol: 0 }, 0), Some(CellHorizontalAlignment::Left));
    assert_eq!(meta.cell_alignment(TableColumnTarget::Data { col: 0, subcol: 0 }, 2), Some(CellHorizontalAlignment::Right));
    assert_eq!(meta.cell_alignment(TableColumnTarget::Data { col: 1, subcol: 0 }, 2), Some(CellHorizontalAlignment::Decimal));
}

#[test]
fn prism_hostile_cell_alignments_flood_rejected_by_range_budget() {
    let many_ranges = (0..70_000).map(|i| i.to_string()).collect::<Vec<_>>().join(",");
    let zip = ExternalArchiveZipBuilder::new("Flood")
        .data_sheet_custom(
            "d-flood",
            json!({
                "uid": "d-flood",
                "title": "Flood",
                "table": { "uid": "t-flood", "format": "column", "dataFormat": "y_single", "dataSets": ["ds-1"] }
            }),
            Some(("t-flood", b"1\n2\n")),
        )
        .json_entry(
            "data/sets/ds-1.json",
            json!({
                "title": "A",
                "replicates": [{
                    "valueType": "real",
                    "cellAlignments": [{ "rows": many_ranges, "alignment": "center" }]
                }]
            }),
        )
        .build();

    let err = import_prism_bytes(&zip).unwrap_err();
    assert!(matches!(err, FormatError::ZipBomb { .. }), "expected ZipBomb budget rejection, got {err:?}");
}

#[test]
fn prism_hostile_omitted_rows_cell_alignments_charge_shared_range_budget() {
    // Consume 65_535 of the 65_536 per-dataset range budget with one compact string, then supply
    // two omitted-`rows` alignment entries so the second must trip `FormatError::ZipBomb` directly
    // via `parse_row_spec_or_wildcard`'s `None` arm (well within the JSON DOM memory budget).
    let fill_budget = (0..65_535).map(|i| i.to_string()).collect::<Vec<_>>().join(",");
    let zip = ExternalArchiveZipBuilder::new("Omitted Rows Flood")
        .data_sheet_custom(
            "d-omit",
            json!({
                "uid": "d-omit",
                "title": "Omitted Rows",
                "table": { "uid": "t-omit", "format": "column", "dataFormat": "y_single", "dataSets": ["ds-1"] }
            }),
            Some(("t-omit", b"1\n2\n")),
        )
        .json_entry(
            "data/sets/ds-1.json",
            json!({
                "title": "A",
                "replicates": [{
                    "valueType": "real",
                    "cellAlignments": [
                        { "rows": fill_budget, "alignment": "left" },
                        { "alignment": "center" },
                        { "alignment": "right" }
                    ]
                }]
            }),
        )
        .build();

    let err = import_prism_bytes(&zip).unwrap_err();
    assert!(matches!(err, FormatError::ZipBomb { .. }), "expected ZipBomb budget rejection for omitted-rows alignments, got {err:?}");
}

#[test]
fn issue_644_prism_missing_dataset_info_constants_csv_padding_dates_and_export_forms() {
    use curvebook_doc::{Cell, CellValue, ConstantValue, DataSheet, ProjectDocument, SubcolumnMode, TableArchetype, XyTable};
    use curvebook_format_core::zip::ZipArchive;

    // Item 7: Missing data/sets/<uid>.json imports table with default column title and warning.
    let missing_set_zip = ExternalArchiveZipBuilder::new("Missing Set")
        .data_sheet_custom(
            "d-miss",
            json!({
                "uid": "d-miss",
                "title": "Partial Meta",
                "table": {
                    "uid": "t-miss",
                    "format": "column",
                    "dataFormat": "y_single",
                    "dataSets": ["ds-present", "ds-missing"]
                }
            }),
            Some(("t-miss", b"10,20\n30,40\n")),
        )
        .json_entry("data/sets/ds-present.json", json!({ "title": "Known", "replicates": [{ "valueType": "real" }] }))
        .build();
    let rep_miss = import_prism_bytes(&missing_set_zip).unwrap();
    assert_eq!(rep_miss.document.data_sheets.len(), 1, "table must not be skipped when one dataset JSON is missing");
    let TableArchetype::Column(ref col_miss) = rep_miss.document.data_sheets[0].archetype else { panic!("expected Column") };
    assert_eq!(col_miss.data_sets[0].title, "Known");
    assert_eq!(col_miss.data_sets[1].cell(0, 0).unwrap().active_number(), Some(20.0));
    assert_eq!(col_miss.data_sets[1].cell(1, 0).unwrap().active_number(), Some(40.0));
    assert!(rep_miss.warnings.iter().any(|w| w.kind == ImportWarningKind::MissingMetadata && w.source == "ds-missing"));

    // Item 6 (.prism): unnamed info constants retained and leading zeros preserved.
    let info_zip = ExternalArchiveZipBuilder::new("Info 644")
        .info_sheet(
            "info-644",
            json!({
                "uid": "info-644",
                "title": "Meta",
                "constants": [
                    { "name": "", "value": "kept-unnamed" },
                    { "name": "Code", "value": "02" },
                    { "name": "Zero", "value": "0" }
                ]
            }),
        )
        .build();
    let rep_info = import_prism_bytes(&info_zip).unwrap();
    let info = &rep_info.document.info_sheets[0];
    assert_eq!(info.constants.len(), 3, "unnamed constant must be retained: {:?}", info.constants);
    assert_eq!(info.constants[0].value, ConstantValue::Text(String::from("kept-unnamed")));
    assert_eq!(info.get_constant("Code").unwrap().value, ConstantValue::Text(String::from("02")));
    assert_eq!(info.get_constant("Zero").unwrap().value, ConstantValue::Number(0.0));

    // Item 8 (.prism): blank-padded CSV exceeding 524,288 fields and > 1,024 trailing blank columns imports cleanly.
    let mut padded_csv = String::with_capacity(600_000);
    padded_csv.push_str("1,2");
    for _ in 0..1_050 {
        padded_csv.push(',');
    }
    padded_csv.push('\n');
    for _ in 0..550 {
        for _ in 0..1_051 {
            padded_csv.push(',');
        }
        padded_csv.push('\n');
    }
    let mut ds_uids: Vec<String> = (0..1_050).map(|i| format!("ds-{i}")).collect();
    let mut pad_builder = ExternalArchiveZipBuilder::new("Blank Padding").data_sheet_custom(
        "d-pad",
        json!({
            "uid": "d-pad",
            "title": "Padded",
            "table": {
                "uid": "t-pad",
                "format": "column",
                "dataFormat": "y_single",
                "dataSets": ds_uids
            }
        }),
        Some(("t-pad", padded_csv.as_bytes())),
    );
    pad_builder = pad_builder
        .json_entry("data/sets/ds-0.json", json!({ "title": "ColA", "replicates": [{ "valueType": "real" }] }))
        .json_entry("data/sets/ds-1.json", json!({ "title": "ColB", "replicates": [{ "valueType": "real" }] }));
    for i in 2..1_050 {
        pad_builder = pad_builder.json_entry(format!("data/sets/ds-{i}.json"), json!({ "title": "", "replicates": [{ "valueType": "real" }] }));
    }
    let _ = ds_uids.drain(..);
    let pad_zip = pad_builder.build();
    let rep_pad = import_prism_bytes(&pad_zip).expect("blank-padded .prism CSV must import cleanly");
    assert_eq!(rep_pad.document.data_sheets.len(), 1);
    let TableArchetype::Column(ref col_pad) = rep_pad.document.data_sheets[0].archetype else { panic!("expected Column") };
    assert_eq!(col_pad.data_sets[0].cell(0, 0).unwrap().active_number(), Some(1.0));
    assert_eq!(col_pad.data_sets[1].cell(0, 0).unwrap().active_number(), Some(2.0));

    // Item 4 (.prism date_se round-trip): calendar start/end dates and zeroDate survive .prism export + reopen.
    let date_se_zip = ExternalArchiveZipBuilder::new("DateSE")
        .data_sheet_custom(
            "d-date",
            json!({
                "uid": "d-date",
                "title": "Calendar",
                "dateTimeConversion": { "units": "Days", "zeroDate": "2020-01-01" },
                "table": {
                    "uid": "t-date",
                    "format": "xy",
                    "dataFormat": "y_single",
                    "xDataSet": "ds-x",
                    "xDataSetFormat": "date_se",
                    "dataSets": ["ds-y"]
                }
            }),
            Some(("t-date", b"2020-01-01,2020-01-03,10\n2020-01-08,2020-01-10,20\n")),
        )
        .json_entry("data/sets/ds-x.json", json!({ "title": "Dates", "replicates": [{ "valueType": "date" }, { "valueType": "date" }] }))
        .json_entry("data/sets/ds-y.json", json!({ "title": "Y", "replicates": [{ "valueType": "real" }] }))
        .build();
    let rep_date = import_prism_bytes(&date_se_zip).unwrap();
    let exp_date = export_prism_bytes(&rep_date.document).unwrap();
    let reimp_date = import_prism_bytes(&exp_date.bytes).unwrap();
    let ds_date_rt = &reimp_date.document.data_sheets[0];
    let TableArchetype::Xy(ref xy_rt) = ds_date_rt.archetype else { panic!("expected Xy") };
    assert_eq!(xy_rt.x_cells[0][0].value, CellValue::Text(String::from("2020-01-01")));
    assert_eq!(xy_rt.x_cells[1][0].value, CellValue::Text(String::from("2020-01-08")));
    let fm_rt = ds_date_rt.format_metadata.as_ref().expect("date_se format_metadata must survive .prism export");
    assert_eq!(fm_rt.x_zero_date.as_deref(), Some("2020-01-01"));
    assert_eq!(fm_rt.x_error_cells[0].value, CellValue::Text(String::from("2020-01-03")));
    assert_eq!(fm_rt.x_error_cells[1].value, CellValue::Text(String::from("2020-01-10")));

    // Item 9 (.prism export): non-contiguous exclusions never emit comma lists ("1,4") and MeanCvN emits y_sd_n (not y_cv_n).
    let mut doc9 = ProjectDocument::new("Export Forms").unwrap();
    let mut xy9 = XyTable::new(SubcolumnMode::MeanCvN, 1, 6).unwrap();
    for r in 0..6 {
        xy9.x_cells[r][0] = Cell::number(r as f64);
        xy9.data_sets[0].cells[r][0] = if r == 1 || r == 4 { Cell::excluded_number(100.0) } else { Cell::number(100.0) };
        xy9.data_sets[0].cells[r][1] = Cell::number(10.0);
        xy9.data_sets[0].cells[r][2] = Cell::number(3.0);
    }
    doc9.add_data_sheet(DataSheet::new("d-9", "CV Table", TableArchetype::Xy(xy9)).unwrap()).unwrap();
    let exp9 = export_prism_bytes(&doc9).unwrap();
    let zip9 = ZipArchive::from_bytes(&exp9.bytes).unwrap();
    let doc9_json: serde_json::Value = serde_json::from_slice(zip9.get("document.json").unwrap()).unwrap();
    let sheet_uid = doc9_json["sheets"]["data"][0].as_str().unwrap();
    let sheet9_json: serde_json::Value = serde_json::from_slice(zip9.get(&format!("data/sheets/{sheet_uid}/sheet.json")).unwrap()).unwrap();
    assert_eq!(sheet9_json["table"]["dataFormat"], "y_sd_n", "CV table must export as y_sd_n, never y_cv_n");
    let y_uid = sheet9_json["table"]["dataSets"][0].as_str().unwrap();
    let y_json: serde_json::Value = serde_json::from_slice(zip9.get(&format!("data/sets/{y_uid}.json")).unwrap()).unwrap();
    assert_eq!(y_json["format"], "y_sd_n");
    let attrs = y_json["replicates"][0]["cellAttributes"].as_array().expect("cellAttributes array");
    assert_eq!(attrs.len(), 2, "disjoint excluded rows must emit separate N / N~M entries, not comma list: {attrs:?}");
    for entry in attrs {
        let rows = entry["rows"].as_str().unwrap();
        assert!(!rows.contains(','), "rows string must never contain comma list: {rows}");
    }
}
