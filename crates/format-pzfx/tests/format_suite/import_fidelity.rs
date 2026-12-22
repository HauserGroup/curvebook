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
