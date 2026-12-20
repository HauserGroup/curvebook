//! Synthetic regression tests for real-file `.pzfx` compatibility defects:
//! - No-N 2-subcolumn summary warnings (`SD`/`SE`/`CV`) on Y and X columns, plus contradicting
//!   `Subcolumns` declarations.
//! - Sequence ordering, asterisk exclusions, rich-text escapes, shared info warnings, and floating notes.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use curvebook_doc::{CellValue, ProjectDocument, SheetId, SubcolumnMode, TableArchetype, XColumnMode};
use curvebook_format_core::{ImportWarningKind, save_project_bytes};
use curvebook_format_pzfx::{
    PzfxDroppedKind, PzfxExportWarningKind, compare_pzfx_data_layer, export_pzfx_bytes, import_pzfx_bytes, import_pzfx_str,
    lookup_pzfx_feature_coverage, preflight_pzfx_export,
};

use super::common::{PzfxTableBuilder as Tbl, PzfxXmlBuilder, pzfx_tables};

#[test]
fn pzfx_no_n_two_subcolumn_summary_formats_map_sd_se_natively_and_warn_on_cv_y_and_x() {
    let xml = PzfxXmlBuilder::new()
        .table(Tbl::new("col-sd", "OneWay").y_format("SD").y_col(&[("Subcolumns", "2")], Some("Dose"), &[&["12.0"], &["1.5"]]))
        .table(Tbl::new("xy-se", "XY").y_format("SE").x_single(None, &["1"]).y_col(&[("Subcolumns", "2")], Some("Resp"), &[&["50"], &["2.5"]]))
        .table(Tbl::new("grp-cv", "TwoWay").y_format("CV").y_col(&[("Subcolumns", "2")], Some("Arm"), &[&["20"], &["10"]]))
        .table(Tbl::new("col-sd-empty", "Column").y_format("SD").y_col(&[("Subcolumns", "2")], Some("EmptySD"), &[]))
        .table(
            Tbl::new("xy-xerr-corpus", "XY")
                .x_format("error")
                .x_col(&[("Subcolumns", "2")], Some("Conc"), &[&["3.0"], &["0.25"]])
                .y_single(Some("Y"), &["60"]),
        )
        .table(
            Tbl::new("xy-xerr-sd", "XY")
                .x_format("err")
                .attr("XEVFormat", "SD")
                .x_col(&[("Subcolumns", "2")], Some("Time"), &[&["5.0"], &["0.5"]])
                .y_single(Some("Y"), &["100"]),
        )
        .table(
            Tbl::new("xy-xerr-se", "XY")
                .x_format("err")
                .attr("XEVFormat", "SE")
                .x_col(&[("Subcolumns", "2")], Some("Conc"), &[&["2.0"], &["0.2"]])
                .y_single(Some("Y"), &["80"]),
        )
        .table(
            Tbl::new("xy-xerr-cv", "XY")
                .x_format("err")
                .attr("XEVFormat", "CV")
                .x_col(&[("Subcolumns", "2")], Some("Dil"), &[&["4.0"], &["5.0"]])
                .y_single(Some("Y"), &["40"]),
        )
        .build();
    let report = import_pzfx_str(&xml).unwrap();
    let doc = &report.document;

    for (id, expected_mode) in [("col-sd", SubcolumnMode::MeanSd), ("xy-se", SubcolumnMode::MeanSem), ("col-sd-empty", SubcolumnMode::MeanSd)] {
        let sheet = doc.data_sheet(&SheetId::new(id)).unwrap();
        match &sheet.archetype {
            TableArchetype::Column(c) => {
                assert_eq!(c.subcolumn_mode, expected_mode, "{id}");
                if !c.data_sets[0].cells.is_empty() {
                    assert_eq!(c.data_sets[0].cell(0, 2), None, "{id} must have 2 subcolumns");
                }
            }
            TableArchetype::Xy(xy) => {
                assert_eq!(xy.y_subcolumn_mode, expected_mode, "{id}");
                assert_eq!(xy.data_sets[0].cell(0, 2), None, "{id}");
            }
            other => panic!("unexpected archetype for {id}: {other:?}"),
        }
        assert!(!report.warnings.iter().any(|w| w.source == id), "unexpected warnings on `{id}`: {:?}", report.warnings);
    }

    let TableArchetype::Grouped(ref grp_cv) = doc.data_sheet(&SheetId::new("grp-cv")).unwrap().archetype else { panic!("expected Grouped") };
    assert_eq!(
        (grp_cv.subcolumn_mode, grp_cv.data_sets[0].cell(0, 1).unwrap().active_number(), &grp_cv.data_sets[0].cell(0, 2).unwrap().value),
        (SubcolumnMode::MeanCvN, Some(10.0), &CellValue::Empty)
    );
    assert!(report.warnings.iter().any(|w| w.kind == ImportWarningKind::MissingMetadata && w.source == "grp-cv" && w.message.contains("without N")));

    for (id, expected_x_mode) in
        [("xy-xerr-corpus", SubcolumnMode::MeanSd), ("xy-xerr-sd", SubcolumnMode::MeanSd), ("xy-xerr-se", SubcolumnMode::MeanSem)]
    {
        let TableArchetype::Xy(ref xy) = doc.data_sheet(&SheetId::new(id)).unwrap().archetype else { panic!("expected XY for {id}") };
        assert_eq!(xy.x_mode, XColumnMode::Numbers { subcolumn_mode: expected_x_mode }, "{id}");
        assert_eq!(xy.x_cells[0].len(), 2, "{id}");
        assert!(!report.warnings.iter().any(|w| w.source == id), "unexpected warnings on `{id}`: {:?}", report.warnings);
    }

    let TableArchetype::Xy(ref xy_cv) = doc.data_sheet(&SheetId::new("xy-xerr-cv")).unwrap().archetype else { panic!("expected XY") };
    assert_eq!(xy_cv.x_mode, XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::MeanCvN });
    assert_eq!(xy_cv.x_cells[0][2].value, CellValue::Empty);
    assert!(
        report.warnings.iter().any(|w| w.kind == ImportWarningKind::MissingMetadata && w.source == "xy-xerr-cv" && w.message.contains("XColumn"))
    );
}

#[test]
fn pzfx_contradicting_declared_subcolumns_emit_typed_warnings_and_follow_declared_count() {
    let xml = PzfxXmlBuilder::new()
        .table(Tbl::new("y-sd-decl3", "XY").y_format("SD").x_single(None, &["1"]).y_col(
            &[("Subcolumns", "3")],
            Some("Full"),
            &[&["10"], &["1"], &["6"]],
        ))
        .table(Tbl::new("y-sdn-decl2", "Column").y_format("SDN").y_col(&[("Subcolumns", "2")], Some("Short"), &[&["10"], &["1"]]))
        .table(Tbl::new("y-sd-decl1", "XY").y_format("SD").x_single(None, &["1"]).y_single(Some("One"), &["9"]))
        .table(Tbl::new("y-rep-decl2", "XY").y_format("replicates").replicates(3).x_single(None, &["1"]).y_col(
            &[("Subcolumns", "2")],
            Some("Two"),
            &[&["5"], &["6"]],
        ))
        .table(Tbl::new("y-single-decl2", "XY").y_format("single").x_single(None, &["1"]).y_col(
            &[("Subcolumns", "2")],
            Some("Two"),
            &[&["5"], &["6"]],
        ))
        .table(
            Tbl::new("x-sd-decl3", "XY")
                .x_format("err")
                .attr("XEVFormat", "SD")
                .x_col(&[("Subcolumns", "3")], None, &[&["1"], &["0.1"], &["4"]])
                .y_single(None, &["7"]),
        )
        .table(
            Tbl::new("x-sdn-decl2", "XY")
                .x_format("err")
                .attr("XEVFormat", "SDN")
                .x_col(&[("Subcolumns", "2")], None, &[&["1"], &["0.1"]])
                .y_single(None, &["7"]),
        )
        .table(Tbl::new("x-sd-decl1", "XY").x_format("err").attr("XEVFormat", "SD").x_single(None, &["1"]).y_single(None, &["7"]))
        .build();
    let report = import_pzfx_str(&xml).unwrap();
    let doc = &report.document;

    for id in ["y-sd-decl3", "y-sdn-decl2", "y-sd-decl1", "y-rep-decl2", "y-single-decl2", "x-sd-decl3", "x-sdn-decl2", "x-sd-decl1"] {
        assert!(
            report.warnings.iter().any(|w| w.kind == ImportWarningKind::CoercedValue && w.source == id && w.message.contains("contradicts")),
            "{id}"
        );
    }
    let xy_of = |id: &str| match &doc.data_sheet(&SheetId::new(id)).unwrap().archetype {
        TableArchetype::Xy(xy) => xy,
        _ => panic!("expected XY for {id}"),
    };
    assert_eq!(
        (xy_of("y-sd-decl3").y_subcolumn_mode, xy_of("y-sd-decl3").data_sets[0].cell(0, 2).unwrap().active_number()),
        (SubcolumnMode::MeanSdN, Some(6.0))
    );
    assert!(!report.warnings.iter().any(|w| w.kind == ImportWarningKind::MissingMetadata && w.source == "y-sd-decl3"));
    assert!(report.warnings.iter().any(|w| w.kind == ImportWarningKind::MissingMetadata && w.source == "y-sdn-decl2"));
    assert_eq!(xy_of("y-sd-decl1").y_subcolumn_mode, SubcolumnMode::Single);
    assert_eq!(xy_of("y-rep-decl2").y_subcolumn_mode, SubcolumnMode::RawReplicates(2));
    assert_eq!(xy_of("y-single-decl2").y_subcolumn_mode, SubcolumnMode::RawReplicates(2));
    assert_eq!(
        (&xy_of("x-sd-decl3").x_mode, xy_of("x-sd-decl3").x_cells[0][2].active_number()),
        (&XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::MeanSdN }, Some(4.0))
    );
    assert!(!report.warnings.iter().any(|w| w.kind == ImportWarningKind::MissingMetadata && w.source == "x-sd-decl3"));
    assert!(report.warnings.iter().any(|w| w.kind == ImportWarningKind::MissingMetadata && w.source == "x-sdn-decl2"));
    assert_eq!(xy_of("x-sd-decl1").x_mode, XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single });
}

#[test]
fn pzfx_table_and_info_sequence_ordering_stays_linear_and_enforces_sheet_cap_early() {
    use curvebook_doc::{DocError, MAX_SHEETS_PER_PROJECT};
    use curvebook_format_core::FormatError;

    // 1. Exceeding MAX_SHEETS_PER_PROJECT tables/infos with many unmatched <Ref/> entries fails fast.
    let missing_5k = "<Ref ID=\"missing\"/>".repeat(5_000);
    let over_tables_xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><PrismFile><TableSequence>{missing_5k}</TableSequence>{}</PrismFile>",
        (0..=MAX_SHEETS_PER_PROJECT).map(|i| format!("<Table ID=\"T{i}\" TableType=\"OneWay\"/>")).collect::<String>()
    );
    assert!(matches!(import_pzfx_str(&over_tables_xml), Err(FormatError::Doc(DocError::TooManySheets { max, .. })) if max == MAX_SHEETS_PER_PROJECT));

    let over_infos_xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><PrismFile><InfoSequence>{missing_5k}</InfoSequence>{}</PrismFile>",
        (0..=MAX_SHEETS_PER_PROJECT).map(|i| format!("<Info ID=\"I{i}\"><Title>Info {i}</Title></Info>")).collect::<String>()
    );
    assert!(matches!(import_pzfx_str(&over_infos_xml), Err(FormatError::Doc(DocError::TooManySheets { max, .. })) if max == MAX_SHEETS_PER_PROJECT));

    // 3. Valid document with many unmatched <Ref/> entries + duplicate-ID tables/infos preserves FIFO ordering.
    let ordered_xml = PzfxXmlBuilder::new()
        .raw_child(format!(
            "<InfoSequence>{}<Ref ID=\"I_DUP\"/><Ref ID=\"I_B\"/><Ref ID=\"I_DUP\"/></InfoSequence>\
             <Info ID=\"I_B\"><Title>Info B</Title></Info><Info ID=\"I_DUP\"><Title>Info Dup 1</Title></Info><Info ID=\"I_DUP\"><Title>Info Dup 2</Title></Info>\
             <TableSequence>{}<Ref ID=\"T_DUP\"/><Ref ID=\"T_B\"/><Ref ID=\"T_DUP\"/></TableSequence>",
            "<Ref ID=\"no-such-info\"/>".repeat(10_000),
            "<Ref ID=\"no-such-table\"/>".repeat(10_000),
        ))
        .table(Tbl::new("T_B", "OneWay").title("Table B").y_single(None, &["1"]))
        .table(Tbl::new("T_DUP", "OneWay").title("Table Dup 1").y_single(None, &["2"]))
        .table(Tbl::new("T_DUP", "OneWay").title("Table Dup 2").y_single(None, &["3"]))
        .build();
    let rep = import_pzfx_str(&ordered_xml).unwrap();
    assert_eq!(rep.document.info_sheets.iter().map(|s| s.title.as_str()).collect::<Vec<_>>(), vec!["Info Dup 1", "Info B", "Info Dup 2"]);
    assert_eq!(rep.document.data_sheets.iter().map(|s| s.title.as_str()).collect::<Vec<_>>(), vec!["Table Dup 1", "Table B", "Table Dup 2"]);
}

#[test]
fn pzfx_asterisk_plain_text_and_numeric_text_roundtrip_without_false_exclusions() {
    use curvebook_doc::{Cell, ColumnDesignHint, ColumnTable, DataSheet, MultipleVariablesTable};

    let xml = pzfx_tables(concat!(
        "<Table ID=\"mv\" TableType=\"OneWay\" ExtTableType=\"MultipleVariables\" EVFormat=\"AsteriskAfterNumber\">",
        "<YColumn><Subcolumn><d>WT*</d><d>5*</d><d>*</d><d Excluded=\"1\">Forced*</d></Subcolumn></YColumn></Table>",
        "<Table ID=\"col\" TableType=\"OneWay\" EVFormat=\"AsteriskAfterNumber\">",
        "<YColumn Subcolumns=\"1\"><Subcolumn><d>10.5</d><d>12.5*</d><d>Clone A*</d></Subcolumn></YColumn></Table>",
    ));
    let imported = import_pzfx_str(&xml).unwrap();
    let TableArchetype::MultipleVariables(ref mv) = imported.document.data_sheet(&SheetId::new("mv")).unwrap().archetype else {
        panic!("expected MV");
    };
    assert_eq!(mv.variables[0].cells[0], Cell::text("WT*"));
    assert_eq!(mv.variables[0].cells[2], Cell::text("*"));
    assert_eq!(mv.variables[0].cells[3], Cell { value: CellValue::Text(String::from("Forced*")), excluded: true });

    let TableArchetype::Column(ref col) = imported.document.data_sheet(&SheetId::new("col")).unwrap().archetype else {
        panic!("expected Column");
    };
    assert_eq!(col.data_sets[0].cell(1, 0), Some(&Cell::excluded_number(12.5)));
    assert_eq!(col.data_sets[0].cell(2, 0), Some(&Cell::text("Clone A*")));

    let mut doc = ProjectDocument::new("Asterisk Text Roundtrip").unwrap();
    let mut mv_out = MultipleVariablesTable::new(1, 4).unwrap();
    mv_out.variables[0].cells[0] = Cell::text("WT*");
    mv_out.variables[0].cells[1] = Cell::text("5*");
    mv_out.variables[0].cells[2] = Cell::text("*");
    mv_out.variables[0].cells[3] = Cell::excluded_number(9.5);
    mv_out.variables[0].refresh_inferred_role();
    doc.add_data_sheet(DataSheet::new("mv1", "MV Asterisk", TableArchetype::MultipleVariables(mv_out)).unwrap()).unwrap();

    let mut col_out = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).unwrap();
    col_out.data_sets[0].cells[0][0] = Cell::text("5*");
    col_out.data_sets[0].cells[1][0] = Cell::excluded_number(12.5);
    doc.add_data_sheet(DataSheet::new("col1", "Col Asterisk", TableArchetype::Column(col_out)).unwrap()).unwrap();

    let exported = export_pzfx_bytes(&doc).unwrap();
    let re = import_pzfx_bytes(&exported.bytes).unwrap();
    let diff = compare_pzfx_data_layer(&doc, &re.document);
    assert!(diff.is_identical(), "asterisk text round-trip diff: {diff:?}");
}

#[test]
fn pzfx_roundtrip_preserves_floating_note_info_notes_markup_and_escaped_literal_tags() {
    use curvebook_doc::{ColumnDesignHint, ColumnTable, DataSheet, FloatingNote, InfoSheet, RectPt};

    let mut doc = ProjectDocument::new("Rich Text Notes").unwrap();
    let mut info = InfoSheet::new_preseeded("info-1", "Assay").unwrap();
    info.notes_markdown = String::from("5% CO<sub>2</sub>\nIncubated 24<sup>h</sup>");
    doc.add_info_sheet(info).unwrap();

    let col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 1).unwrap();
    let mut ds = DataSheet::new("ds-1", r"a\<b>x\</b>", TableArchetype::Column(col)).unwrap();
    ds.floating_notes.push(FloatingNote::new("fn-1", RectPt::new(10.0, 20.0, 120.0, 50.0), "<b>Alert</b>\n<i>Line 2</i>"));
    doc.add_data_sheet(ds).unwrap();

    let rep = export_pzfx_bytes(&doc).unwrap();
    let xml = std::str::from_utf8(&rep.bytes).unwrap();
    assert!(xml.contains("<Font><B>Alert</B><BR/><I>Line 2</I></Font>"), "xml={xml}");
    assert!(xml.contains("<Notes>5% CO<SUB>2</SUB><BR/>Incubated 24<SUP>h</SUP></Notes>"), "xml={xml}");
    assert!(xml.contains("<Title>a&lt;b&gt;x&lt;/b&gt;</Title>"), "xml={xml}");

    let re = import_pzfx_bytes(&rep.bytes).unwrap();
    let diff = compare_pzfx_data_layer(&doc, &re.document);
    assert!(diff.is_identical(), "rich-text round-trip diff: {diff:?}");

    // Literal escaped tags imported from an unformatted .pzfx <Title> stay escaped on second round-trip.
    let raw_lit = pzfx_tables(
        "<Table ID=\"lit\" TableType=\"OneWay\"><Title>a&lt;b&gt;x&lt;/b&gt;</Title><YColumn Subcolumns=\"1\"><Subcolumn><d>1</d></Subcolumn></YColumn></Table>",
    );
    let lit_imp = import_pzfx_str(&raw_lit).unwrap();
    assert_eq!(lit_imp.document.data_sheets[0].title, r"a\<b>x\</b>");
    let lit_exp = export_pzfx_bytes(&lit_imp.document).unwrap();
    let lit_xml = std::str::from_utf8(&lit_exp.bytes).unwrap();
    assert!(lit_xml.contains("<Title>a&lt;b&gt;x&lt;/b&gt;</Title>"), "lit_xml={lit_xml}");
}

#[test]
fn pzfx_warns_non_primary_shared_info_and_checks_x_error_replicates_coverage() {
    use curvebook_doc::{ColumnDesignHint, ColumnTable, DataSheet, InfoSheet, XyTable};

    let mut doc = ProjectDocument::new("Shared Info & Coverage").unwrap();
    doc.add_info_sheet(InfoSheet::new_preseeded("info-1", "Primary").unwrap()).unwrap();
    doc.add_info_sheet(InfoSheet::new_preseeded("info-2", "Secondary").unwrap()).unwrap();

    for id in ["c1", "c2"] {
        let col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 1).unwrap();
        let mut ds = DataSheet::new(id, id, TableArchetype::Column(col)).unwrap();
        ds.info_sheet_id = Some(SheetId::new("info-2"));
        doc.add_data_sheet(ds).unwrap();
    }

    let xy = XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::MeanSd }, SubcolumnMode::RawReplicates(7), 1, 1).unwrap();
    doc.add_data_sheet(DataSheet::new("xy7", "Seven Reps", TableArchetype::Xy(xy)).unwrap()).unwrap();

    let preflight = preflight_pzfx_export(&doc);
    let unrep = preflight.group(PzfxDroppedKind::UnrepresentableTableFeatures).expect("expected shared info warning");
    assert!(unrep.items.iter().any(|s| s.contains("info-2")), "items={:?}", unrep.items);

    let rep = export_pzfx_bytes(&doc).unwrap();
    let cov: Vec<_> = rep.warnings.iter().filter(|w| w.kind == PzfxExportWarningKind::InsufficientCorpusCoverage).collect();
    assert!(cov.iter().any(|w| w.source == "xy7" && w.message.contains("x_format:error")), "cov={cov:?}");
    assert!(cov.iter().any(|w| w.source == "xy7" && w.message.contains("Replicates=7")), "cov={cov:?}");

    let d_bold = lookup_pzfx_feature_coverage("elem:d/B").unwrap();
    assert!(d_bold.corpus_files >= d_bold.corpus_sources);
}

#[test]
fn pzfx_floating_notes_truncate_and_warn_without_failing_import() {
    use curvebook_doc::{MAX_FLOATING_NOTE_BODY_BYTES, MAX_FLOATING_NOTES_PER_SHEET, error::MAX_SHEET_ID_BYTES};

    // 1. 70 <FloatingNote> children + <Notes> on a single <Table> -> caps at 64 + TruncatedMetadata warning.
    let mut notes_xml = String::from("<Notes>Trailing table notes that overflow 64 notes</Notes>");
    for i in 0..70 {
        notes_xml.push_str(&format!("<FloatingNote ID=\"n-{i}\"><Font>Note {i}</Font></FloatingNote>"));
    }
    let many_xml = pzfx_tables(&format!(
        "<Table ID=\"many-notes\" TableType=\"OneWay\">{notes_xml}<YColumn Subcolumns=\"1\"><Subcolumn><d>1</d></Subcolumn></YColumn></Table>"
    ));
    let many_rep = import_pzfx_str(&many_xml).unwrap();
    let many_sheet = &many_rep.document.data_sheets[0];
    assert_eq!(many_sheet.floating_notes.len(), MAX_FLOATING_NOTES_PER_SHEET);
    assert!(
        many_rep.warnings.iter().any(|w| w.kind == ImportWarningKind::TruncatedMetadata && w.source == "many-notes"),
        "expected TruncatedMetadata warning when note count exceeds 64, got: {:?}",
        many_rep.warnings
    );
    assert!(save_project_bytes(&many_rep.document).is_ok());

    // 2. Oversized UTF-8 body (> 64 KiB straddling multibyte boundary) + oversized note ID with padding.
    let body_padding = "a".repeat(MAX_FLOATING_NOTE_BODY_BYTES - 1);
    let oversized_body = format!("{body_padding}étail");
    let oversized_id = format!("  {}{}   ", "id-", "é".repeat(130));
    let big_xml = pzfx_tables(&format!(
        "<Table ID=\"big-note\" TableType=\"OneWay\"><FloatingNote ID=\"{oversized_id}\"><Font>{oversized_body}</Font></FloatingNote><YColumn Subcolumns=\"1\"><Subcolumn><d>2</d></Subcolumn></YColumn></Table>"
    ));
    let big_rep = import_pzfx_str(&big_xml).unwrap();
    let note = &big_rep.document.data_sheets[0].floating_notes[0];
    assert!(note.body_markdown.len() <= MAX_FLOATING_NOTE_BODY_BYTES);
    assert_eq!(note.body_markdown.len(), MAX_FLOATING_NOTE_BODY_BYTES - 1, "must cut cleanly before split multi-byte char");
    assert!(note.id.as_str().len() <= MAX_SHEET_ID_BYTES);
    assert_eq!(note.id.as_str(), note.id.as_str().trim());
    assert!(
        big_rep.warnings.iter().any(|w| w.kind == ImportWarningKind::TruncatedMetadata && w.message.contains("body")),
        "expected TruncatedMetadata warning on oversized body, got: {:?}",
        big_rep.warnings
    );
    assert!(save_project_bytes(&big_rep.document).is_ok());
}

#[test]
fn pzfx_export_escapes_ambiguous_scientific_and_grouped_asterisk_text_cells() {
    use curvebook_doc::{Cell, ColumnDesignHint, ColumnTable, DataSheet, TableArchetype};

    let mut doc = ProjectDocument::new("Asterisk Scientific Ambiguity").unwrap();
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 5).unwrap();
    col.data_sets[0].cells[0][0] = Cell::text("1e5*");
    col.data_sets[0].cells[1][0] = Cell::text("-2.5e-3*");
    col.data_sets[0].cells[2][0] = Cell::text(".5*");
    col.data_sets[0].cells[3][0] = Cell::text("1,234*");
    col.data_sets[0].cells[4][0] = Cell::excluded_number(1e5);
    doc.add_data_sheet(DataSheet::new("c1", "Col", TableArchetype::Column(col)).unwrap()).unwrap();

    let exported = export_pzfx_bytes(&doc).unwrap();
    let re = import_pzfx_bytes(&exported.bytes).unwrap();
    let diff = compare_pzfx_data_layer(&doc, &re.document);
    assert!(diff.is_identical(), "scientific/grouped asterisk text round-trip diff: {diff:?}");
    let TableArchetype::Column(re_col) = &re.document.data_sheets[0].archetype else { panic!() };
    assert_eq!(re_col.data_sets[0].cells[0][0], Cell::text("1e5*"));
    assert_eq!(re_col.data_sets[0].cells[1][0], Cell::text("-2.5e-3*"));
    assert_eq!(re_col.data_sets[0].cells[2][0], Cell::text(".5*"));
    assert_eq!(re_col.data_sets[0].cells[3][0], Cell::text("1,234*"));
    assert_eq!(re_col.data_sets[0].cells[4][0], Cell::excluded_number(1e5));
}

#[test]
fn pzfx_reversed_asymmetric_error_subcolumns_swap_titles_alongside_values() {
    let xml = pzfx_tables(
        "<Table ID=\"t1\" TableType=\"XY\" XFormat=\"numbers\" YFormat=\"upper-lower-limits\" Subcolumns=\"3\">\
         <Title>Asymmetric</Title>\
         <XColumn><Title>X</Title><Subcolumn><d>1</d></Subcolumn></XColumn>\
         <YColumn><Title>Y</Title>\
         <Subcolumn><Title>Mean</Title><d>10</d></Subcolumn>\
         <Subcolumn><Title>+Error</Title><d>15</d></Subcolumn>\
         <Subcolumn><Title>-Error</Title><d>6</d></Subcolumn>\
         </YColumn></Table>",
    );
    let rep = import_pzfx_str(&xml).unwrap();
    let TableArchetype::Xy(xy) = &rep.document.data_sheets[0].archetype else { panic!("expected XY") };
    assert_eq!(xy.data_sets[0].cells[0][0].active_number(), Some(10.0));
    assert_eq!(xy.data_sets[0].cells[0][1].active_number(), Some(6.0));
    assert_eq!(xy.data_sets[0].cells[0][2].active_number(), Some(15.0));
    assert_eq!(xy.data_sets[0].subcolumn_titles, vec!["Mean", "-Error", "+Error"]);
}
