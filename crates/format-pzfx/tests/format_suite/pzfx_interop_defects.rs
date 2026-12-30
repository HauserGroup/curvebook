//! Synthetic regression tests for real-file `.pzfx` compatibility defects:
//! - No-N 2-subcolumn summary warnings (`SD`/`SE`/`CV`) on Y and X columns, plus contradicting
//!   `Subcolumns` declarations.
//! - Sequence ordering, asterisk exclusions, rich-text escapes, shared info warnings, and floating notes.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use curvebook_doc::{Cell, CellValue, DataSheet, ProjectDocument, SheetId, SubcolumnMode, TableArchetype, XColumnMode, XyTable};
use curvebook_format_core::{ImportWarning, ImportWarningKind, save_project_bytes};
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

#[test]
fn pzfx_script_numbers_ambiguous_commas_table_subcol_swap_large_roundtrip_preflight_and_excluded_asterisk() {
    use curvebook_doc::{Cell, ColumnDesignHint, ColumnTable, ConstantValue, DataSheet, InfoConstant, InfoSheet, TableFormatMetadata};

    use curvebook_format_pzfx::PZFX_ROOT_ELEMENT;
    // 1. CB-1753: <SUP>/<SUB> numbers stay text with warning in data cells and info constants, and export matches importer view.
    let xml_sup = format!(
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>",
            "<{root} PrismXMLVersion=\"5.00\">",
            "<InfoSequence><Ref ID=\"I0\"/></InfoSequence>",
            "<Info ID=\"I0\"><Title>Assay</Title><Constant><Name>Conc</Name><Value>10<SUP>3</SUP></Value></Constant></Info>",
            "<TableSequence><Ref ID=\"T0\"/></TableSequence>",
            "<Table ID=\"T0\" TableType=\"OneWay\"><Title>Scripts</Title>",
            "<YColumn><Title>Y</Title><Subcolumn><d>10<SUP>3</SUP></d><d>5.2<SUP>2</SUP></d><d>7<Sub>4</Sub></d></Subcolumn></YColumn></Table>",
            "</{root}>"
        ),
        root = PZFX_ROOT_ELEMENT
    );
    let rep_sup = import_pzfx_str(&xml_sup).unwrap();
    let TableArchetype::Column(col_sup) = &rep_sup.document.data_sheets[0].archetype else { panic!("expected Column") };
    assert_eq!(col_sup.data_sets[0].cells[0][0], Cell::text("10<sup>3</sup>"));
    assert_eq!(col_sup.data_sets[0].cells[1][0], Cell::text("5.2<sup>2</sup>"));
    assert_eq!(col_sup.data_sets[0].cells[2][0], Cell::text("7<sub>4</sub>"));
    assert!(rep_sup.warnings.iter().any(|w| w.message.contains("superscript/subscript")));
    assert_eq!(rep_sup.document.info_sheets[0].constants[0].value, ConstantValue::Text(String::from("10<sup>3</sup>")));
    // Round-tripping CurveBook's own `10<sup>3</sup>` text cell preserves text; `<b>103</b>` warns in export preflight.
    let mut doc_sup = ProjectDocument::new("Script Export").unwrap();
    let mut c_sup = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).unwrap();
    c_sup.data_sets[0].cells[0][0] = Cell::text("10<sup>3</sup>");
    c_sup.data_sets[0].cells[1][0] = Cell::text("<b>103</b>");
    doc_sup.add_data_sheet(DataSheet::new("s1", "S1", TableArchetype::Column(c_sup)).unwrap()).unwrap();
    let exp_sup = export_pzfx_bytes(&doc_sup).unwrap();
    assert!(exp_sup.preflight.dropped.iter().any(|g| g.items.iter().any(|i| i.contains("<b>103</b>"))));
    let re_sup = import_pzfx_bytes(&exp_sup.bytes).unwrap();
    let TableArchetype::Column(re_c_sup) = &re_sup.document.data_sheets[0].archetype else { panic!("expected Column") };
    assert_eq!(re_c_sup.data_sets[0].cells[0][0], Cell::text("10<sup>3</sup>"));

    // 2. CB-1754 & CB-1755: `1,234` with Decimals="2", in info constants, and in generated X start/step all warn.
    let xml_comma = format!(
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>",
            "<{root} PrismXMLVersion=\"5.00\">",
            "<InfoSequence><Ref ID=\"I1\"/></InfoSequence>",
            "<Info ID=\"I1\"><Title>Meta</Title><Constant><Name>Dose</Name><Value>1,234</Value></Constant></Info>",
            "<TableSequence><Ref ID=\"T1\"/><Ref ID=\"T2\"/></TableSequence>",
            "<Table ID=\"T1\" TableType=\"OneWay\"><Title>Dec2</Title>",
            "<YColumn Decimals=\"2\"><Title>Y</Title><Subcolumn><d>1,234</d><d>5</d></Subcolumn></YColumn></Table>",
            "<Table ID=\"T2\" TableType=\"XY\" XFormat=\"start-step\" X0=\"0\" DeltaX=\"1,234\"><Title>Seq</Title>",
            "<YColumn><Title>Y</Title><Subcolumn><d>10</d></Subcolumn></YColumn></Table>",
            "</{root}>"
        ),
        root = PZFX_ROOT_ELEMENT
    );
    let rep_comma = import_pzfx_str(&xml_comma).unwrap();
    assert!(rep_comma.warnings.iter().any(|w| w.message.contains("ambiguous `ddd,ddd`") && w.source == "T1"), "{:?}", rep_comma.warnings);
    assert!(rep_comma.warnings.iter().any(|w| w.message.contains("ambiguous `ddd,ddd`") && w.source == "I1"), "{:?}", rep_comma.warnings);
    assert!(rep_comma.warnings.iter().any(|w| w.message.contains("DeltaX=\"1,234\"") && w.source == "T2"), "{:?}", rep_comma.warnings);

    // 3. CB-1756: Table-level <SubColumnTitles> with "+Error, -Error" swaps values AND titles together.
    let xml_sct = pzfx_tables(concat!(
        "<Table ID=\"T3\" TableType=\"OneWay\" YFormat=\"low-high\">",
        "<Title>TableSubTitles</Title>",
        "<SubColumnTitles OwnSet=\"0\"><Subcolumn><d>Mean</d></Subcolumn><Subcolumn><d>+Error</d></Subcolumn><Subcolumn><d>-Error</d></Subcolumn></SubColumnTitles>",
        "<YColumn Subcolumns=\"3\"><Title>G1</Title><Subcolumn><d>10</d></Subcolumn><Subcolumn><d>4</d></Subcolumn><Subcolumn><d>1</d></Subcolumn></YColumn>",
        "</Table>",
    ));
    let rep_sct = import_pzfx_str(&xml_sct).unwrap();
    let TableArchetype::Column(col_sct) = &rep_sct.document.data_sheets[0].archetype else { panic!("expected Column") };
    assert_eq!(col_sct.data_sets[0].cells[0][0].active_number(), Some(10.0));
    assert_eq!(col_sct.data_sets[0].cells[0][1].active_number(), Some(1.0));
    assert_eq!(col_sct.data_sets[0].cells[0][2].active_number(), Some(4.0));
    assert_eq!(col_sct.data_sets[0].subcolumn_titles, vec!["Mean", "-Error", "+Error"]);
    assert!(rep_sct.warnings.iter().any(|w| w.message.contains("reordered asymmetric error subcolumns")));

    // 4. CB-1757: Exporting and reopening a 200 x 1000 `.pzfx` table succeeds within the 64 MiB XML DOM budget.
    let mut big_doc = ProjectDocument::new("Big 200x1000").unwrap();
    let mut big_col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 200, 1_000).unwrap();
    for (c, ds) in big_col.data_sets.iter_mut().enumerate() {
        for (r, row) in ds.cells.iter_mut().enumerate() {
            row[0] = Cell::number(((r + c) % 100) as f64 + 0.5);
        }
    }
    big_doc.add_data_sheet(DataSheet::new("big1", "Big", TableArchetype::Column(big_col)).unwrap()).unwrap();
    let big_exp = export_pzfx_bytes(&big_doc).unwrap();
    let big_re = import_pzfx_bytes(&big_exp.bytes).expect("200x1000 exported pzfx must reopen within XML DOM budget");
    let TableArchetype::Column(re_big) = &big_re.document.data_sheets[0].archetype else { panic!("expected Column") };
    assert_eq!(re_big.data_sets.len(), 200);
    assert_eq!(re_big.row_count(), 1_000);

    // 5. CB-1758: Preflight warns on underline/color markup, numeric/date text constants, alert_text, and TableFormatMetadata fields.
    let mut pre_doc = ProjectDocument::new("Preflight Completeness").unwrap();
    let mut info = InfoSheet::new_preseeded("info-p", "<u>Colored</u>").unwrap();
    info.alert_text = Some(String::from("Check batch"));
    info.constants.push(InfoConstant::new("Lot", ConstantValue::Text(String::from("451")), None).unwrap());
    info.constants.push(InfoConstant::new("Day", ConstantValue::Text(String::from("2026-01-15")), None).unwrap());
    pre_doc.add_info_sheet(info).unwrap();
    let col_p = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 1).unwrap();
    let mut ds_p = DataSheet::new("d-p", "<color=#FF0000>Alert</color>", TableArchetype::Column(col_p)).unwrap();
    ds_p.format_metadata = Some(TableFormatMetadata { x_scientific: true, ..TableFormatMetadata::default() });
    pre_doc.add_data_sheet(ds_p).unwrap();
    let pf = preflight_pzfx_export(&pre_doc);
    let all_items: Vec<&str> = pf.dropped.iter().flat_map(|g| g.items.iter().map(String::as_str)).collect();
    assert!(all_items.iter().any(|s| s.contains("unsupported inline text formatting")), "{all_items:?}");
    assert!(all_items.iter().any(|s| s.contains("`451`")), "{all_items:?}");
    assert!(all_items.iter().any(|s| s.contains("2026-01-15")), "{all_items:?}");
    assert!(all_items.iter().any(|s| s.contains("alert text")), "{all_items:?}");
    assert!(all_items.iter().any(|s| s.contains("scientific-notation")), "{all_items:?}");

    // 6. CB-1759: Excluded text cell `5*` round-trips as excluded text `5*`, not excluded number 5.
    let mut ex_doc = ProjectDocument::new("Excluded Asterisk").unwrap();
    let mut ex_col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).unwrap();
    ex_col.data_sets[0].cells[0][0] = Cell::excluded_text("5*");
    ex_col.data_sets[0].cells[1][0] = Cell::excluded_number(7.5);
    ex_doc.add_data_sheet(DataSheet::new("ex1", "Ex", TableArchetype::Column(ex_col)).unwrap()).unwrap();
    let ex_out = export_pzfx_bytes(&ex_doc).unwrap();
    let ex_re = import_pzfx_bytes(&ex_out.bytes).unwrap();
    let TableArchetype::Column(re_ex) = &ex_re.document.data_sheets[0].archetype else { panic!("expected Column") };
    assert_eq!(re_ex.data_sets[0].cells[0][0], Cell::excluded_text("5*"));
    assert_eq!(re_ex.data_sets[0].cells[1][0], Cell::excluded_number(7.5));
}

#[test]
fn single_replicate_parts_of_whole_and_unbalanced_nested_tables_import_without_false_warnings() {
    let xml = PzfxXmlBuilder::new()
        .table(Tbl::new("pow", "PartsOfWhole").y_format("replicates").replicates(1).y_col(&[("Subcolumns", "1")], Some("Share"), &[&["1", "2"]]))
        .table(
            Tbl::new("nested", "Nested")
                .y_format("replicates")
                .replicates(3)
                .y_col(&[("Subcolumns", "3")], Some("Ctrl"), &[&["1", "2"], &["2", "3"], &["3", "4"]])
                .y_col(&[("Subcolumns", "2")], Some("Drug"), &[&["4", "5"], &["5", "6"]]),
        )
        .build();
    let report = import_pzfx_str(&xml).unwrap();
    assert!(!report.warnings.iter().any(|w| w.kind == ImportWarningKind::CoercedValue), "{:?}", report.warnings);

    // More subcolumns than the table declares is still a contradiction worth reporting.
    let contradicting = PzfxXmlBuilder::new()
        .table(Tbl::new("nested", "Nested").y_format("replicates").replicates(1).y_col(
            &[("Subcolumns", "2")],
            Some("Drug"),
            &[&["4", "5"], &["5", "6"]],
        ))
        .build();
    let report = import_pzfx_str(&contradicting).unwrap();
    assert!(report.warnings.iter().any(|w| w.message.contains("contradicts")), "{:?}", report.warnings);
}

/// Import one low/high (or limits) column and return its first row, its titles and all warnings.
fn import_error_column(y_format: &str, subs: &[(&str, &str)]) -> (Vec<CellValue>, Vec<String>, Vec<String>) {
    let body: String = subs.iter().map(|(title, v)| format!("<Subcolumn><Title>{title}</Title><d>{v}</d></Subcolumn>")).collect();
    let xml = PzfxXmlBuilder::new()
        .table(
            Tbl::new("t", "TwoWay").y_format(y_format).raw_child(format!("<YColumn Subcolumns=\"{}\"><Title>A</Title>{body}</YColumn>", subs.len())),
        )
        .build();
    let report = import_pzfx_str(&xml).unwrap();
    let TableArchetype::Grouped(t) = &report.document.data_sheets[0].archetype else { panic!("expected Grouped") };
    let row = t.data_sets[0].cells[0].iter().map(|c| c.value.clone()).collect();
    (row, t.data_sets[0].subcolumn_titles.clone(), report.warnings.iter().map(|w| w.message.clone()).collect())
}

#[test]
fn one_sided_and_reversed_error_titles_reach_the_matching_side() {
    use CellValue::{Empty, Number};
    let n = Number;
    // (format, subcolumns as (title, value), expected [center, lower, upper], text a warning must hold)
    type Case<'a> = (&'a str, &'a [(&'a str, &'a str)], [CellValue; 3], Option<&'a str>);
    let cases: &[Case<'_>] = &[
        ("low-high", &[("Mean", "10"), ("+Error", "3")], [n(10.0), Empty, n(3.0)], Some("lower error left empty")),
        ("low-high", &[("Mean", "10"), ("-Error", "2")], [n(10.0), n(2.0), Empty], Some("upper error left empty")),
        ("low-high", &[("Mean", "10"), ("-Error", "2"), ("+Error", "3")], [n(10.0), n(2.0), n(3.0)], None),
        ("low-high", &[("Mean", "10"), ("+Error", "3"), ("-Error", "2")], [n(10.0), n(2.0), n(3.0)], Some("reordered")),
        ("low-high", &[("Mean", "10"), ("+Error", "3"), ("", "2")], [n(10.0), n(2.0), n(3.0)], Some("reordered")),
        ("low-high", &[("Mean", "10"), ("", "3"), ("-Error", "2")], [n(10.0), n(2.0), n(3.0)], Some("reordered")),
        // A hyphen inside a name says nothing about the side.
        ("low-high", &[("Mean", "10"), ("", "2"), ("Anti-X", "3")], [n(10.0), n(2.0), n(3.0)], None),
        ("upper-lower-limits", &[("Mean", "10"), ("Upper", "13")], [n(10.0), Empty, n(13.0)], Some("lower limit left empty")),
        ("upper-lower-limits", &[("Mean", "10"), ("Lower", "8")], [n(10.0), n(8.0), Empty], Some("upper limit left empty")),
        ("upper-lower-limits", &[("Mean", "10"), ("", "13"), ("", "8")], [n(10.0), n(8.0), n(13.0)], None),
        ("upper-lower-limits", &[("Mean", "10"), ("Lower", "8"), ("", "13")], [n(10.0), n(8.0), n(13.0)], None),
        ("upper-lower-limits", &[("Mean", "10"), ("", "8"), ("Upper", "13")], [n(10.0), n(8.0), n(13.0)], None),
        ("median-iqr", &[("Median", "10"), ("Upper", "13"), ("Lower", "8")], [n(10.0), n(8.0), n(13.0)], Some("reordered")),
        ("median-iqr", &[("Median", "10"), ("Upper", "13")], [n(10.0), Empty, n(13.0)], Some("lower quartile left empty")),
    ];
    for (format, subs, expected, warning) in cases {
        let (row, titles, warnings) = import_error_column(format, subs);
        assert_eq!(row, expected.to_vec(), "{format} {subs:?}");
        for (slot, value) in row.iter().enumerate() {
            let source = subs.iter().find(|(_, v)| matches!(value, Number(x) if *v == x.to_string()));
            assert_eq!(titles.get(slot).map_or("", String::as_str), source.map_or("", |(t, _)| t), "{format} {subs:?} title {slot}");
        }
        match warning {
            Some(text) => assert!(warnings.iter().any(|m| m.contains(text)), "{format} {subs:?}: {warnings:?}"),
            None => assert!(!warnings.iter().any(|m| m.contains("left empty") || m.contains("reordered")), "{format} {subs:?}: {warnings:?}"),
        }
    }
}

#[test]
fn dotted_numbers_in_a_date_column_without_display_dates_are_reported() {
    let import = |x_format: &str, advanced: &str| {
        let xml = PzfxXmlBuilder::new()
            .table(
                Tbl::new("t", "XY")
                    .x_format(x_format)
                    .x_single(Some("Day"), &["9.10", "1.02", "12"])
                    .raw_child(advanced)
                    .y_single(Some("Y"), &["1", "2", "3"]),
            )
            .build();
        let report = import_pzfx_str(&xml).unwrap();
        let TableArchetype::Xy(xy) = &report.document.data_sheets[0].archetype else { panic!("expected XY") };
        assert_eq!(xy.x_cells[0][0].value, CellValue::Number(9.1));
        report.warnings.into_iter().map(|w| w.message).filter(|m| m.contains("day.month")).collect::<Vec<_>>()
    };
    let messages = import("date", "");
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(messages[0].contains("read 2 ") && messages[0].contains("`9.10`"), "{messages:?}");
    // Elapsed numbers beside their display dates are the normal layout, and elapsed times are decimals.
    let shown = r#"<XAdvancedColumn Version="1" Subcolumns="1"><Subcolumn><d>9-Oct</d><d>1-Feb</d><d>12-Mar</d></Subcolumn></XAdvancedColumn>"#;
    assert!(import("date", shown).is_empty());
    assert!(import("time", "").is_empty());
    let blank = r#"<XAdvancedColumn Version="1" Subcolumns="1"><Subcolumn><d/><d/><d/></Subcolumn></XAdvancedColumn>"#;
    assert_eq!(import("date", blank).len(), 1, "blank display dates settle nothing");
}

#[test]
fn untitled_external_low_high_asymmetric_errors_warn_to_verify_direction() {
    let has_direction_warning = |warnings: &[ImportWarning], source: &str, col_label: &str| {
        warnings.iter().any(|w| {
            w.kind == ImportWarningKind::MissingMetadata
                && w.source == source
                && w.message.contains(col_label)
                && w.message.contains("verify asymmetric error bars")
        })
    };

    // 1. External untitled 3-subcolumn Y `low-high` with unequal errors warns while keeping [-Error, +Error].
    let xml_untitled = pzfx_tables(concat!(
        "<Table ID=\"T1\" TableType=\"OneWay\" YFormat=\"low-high\">",
        "<Title>Asym</Title>",
        "<YColumn Subcolumns=\"3\"><Title>Drug</Title>",
        "<Subcolumn><d>10</d></Subcolumn><Subcolumn><d>1</d></Subcolumn><Subcolumn><d>3</d></Subcolumn>",
        "</YColumn></Table>",
    ));
    let rep_untitled = import_pzfx_str(&xml_untitled).unwrap();
    assert!(has_direction_warning(&rep_untitled.warnings, "T1", "Drug"), "{:?}", rep_untitled.warnings);
    let TableArchetype::Column(col) = &rep_untitled.document.data_sheets[0].archetype else { panic!("expected Column") };
    assert_eq!(col.data_sets[0].cells[0][0].active_number(), Some(10.0));
    assert_eq!(col.data_sets[0].cells[0][1].active_number(), Some(1.0));
    assert_eq!(col.data_sets[0].cells[0][2].active_number(), Some(3.0));

    // 2. External untitled `low-high` with symmetric errors (or empty error cells) does not emit a noisy warning.
    let xml_sym = pzfx_tables(concat!(
        "<Table ID=\"T2\" TableType=\"OneWay\" YFormat=\"low-high\">",
        "<Title>Sym</Title>",
        "<YColumn Subcolumns=\"3\"><Title>Ctrl</Title>",
        "<Subcolumn><d>10</d><d>20</d></Subcolumn><Subcolumn><d>2</d><d/></Subcolumn><Subcolumn><d>2</d><d/></Subcolumn>",
        "</YColumn></Table>",
    ));
    let rep_sym = import_pzfx_str(&xml_sym).unwrap();
    assert!(!has_direction_warning(&rep_sym.warnings, "T2", "Ctrl"), "{:?}", rep_sym.warnings);

    // 3. Explicit +/- subcolumn titles (either inline or via <SubColumnTitles>) suppress the ambiguity warning.
    let xml_titled = pzfx_tables(concat!(
        "<Table ID=\"T3\" TableType=\"OneWay\" YFormat=\"low-high\">",
        "<Title>Titled</Title>",
        "<SubColumnTitles OwnSet=\"0\"><Subcolumn><d>Mean</d></Subcolumn><Subcolumn><d>-Error</d></Subcolumn><Subcolumn><d>+Error</d></Subcolumn></SubColumnTitles>",
        "<YColumn Subcolumns=\"3\"><Title>Labeled</Title>",
        "<Subcolumn><d>10</d></Subcolumn><Subcolumn><d>1</d></Subcolumn><Subcolumn><d>3</d></Subcolumn>",
        "</YColumn></Table>",
    ));
    let rep_titled = import_pzfx_str(&xml_titled).unwrap();
    assert!(!has_direction_warning(&rep_titled.warnings, "T3", "Labeled"), "{:?}", rep_titled.warnings);

    // 4. Reversed titled (+Error, -Error) reorders and emits only the reorder warning, not the untitled ambiguity warning.
    let xml_rev = pzfx_tables(concat!(
        "<Table ID=\"T4\" TableType=\"OneWay\" YFormat=\"low-high\">",
        "<Title>Rev</Title>",
        "<SubColumnTitles OwnSet=\"0\"><Subcolumn><d>Mean</d></Subcolumn><Subcolumn><d>+Error</d></Subcolumn><Subcolumn><d>-Error</d></Subcolumn></SubColumnTitles>",
        "<YColumn Subcolumns=\"3\"><Title>Swapped</Title>",
        "<Subcolumn><d>10</d></Subcolumn><Subcolumn><d>3</d></Subcolumn><Subcolumn><d>1</d></Subcolumn>",
        "</YColumn></Table>",
    ));
    let rep_rev = import_pzfx_str(&xml_rev).unwrap();
    assert!(rep_rev.warnings.iter().any(|w| w.message.contains("reordered asymmetric error subcolumns")), "{:?}", rep_rev.warnings);
    assert!(!has_direction_warning(&rep_rev.warnings, "T4", "Swapped"), "{:?}", rep_rev.warnings);

    // 5. External untitled 3-subcolumn X `XFormat="error" XEVFormat="low-high"` (`MeanLowHigh`) with unequal errors also warns.
    let xml_x = pzfx_tables(concat!(
        "<Table ID=\"TX\" TableType=\"XY\" XFormat=\"error\" XEVFormat=\"low-high\" YFormat=\"replicates\" Replicates=\"1\">",
        "<Title>AsymX</Title>",
        "<XColumn Subcolumns=\"3\"><Title>Dose</Title>",
        "<Subcolumn><d>5</d></Subcolumn><Subcolumn><d>0.5</d></Subcolumn><Subcolumn><d>1.5</d></Subcolumn>",
        "</XColumn>",
        "<YColumn Subcolumns=\"1\"><Title>Y</Title><Subcolumn><d>1</d></Subcolumn></YColumn>",
        "</Table>",
    ));
    let rep_x = import_pzfx_str(&xml_x).unwrap();
    assert!(has_direction_warning(&rep_x.warnings, "TX", "Dose"), "{:?}", rep_x.warnings);

    // 6. CurveBook's own `.pzfx` exports know their [-Error, +Error] order and do not warn on reopen.
    let mut doc = ProjectDocument::new("Own LowHigh").unwrap();
    let mut xy =
        XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::MeanLowHigh }, SubcolumnMode::MeanLowHigh, 1, 1).unwrap();
    xy.x_cells[0][0] = Cell::number(5.0);
    xy.x_cells[0][1] = Cell::number(0.5);
    xy.x_cells[0][2] = Cell::number(1.5);
    xy.data_sets[0].cells[0][0] = Cell::number(10.0);
    xy.data_sets[0].cells[0][1] = Cell::number(1.0);
    xy.data_sets[0].cells[0][2] = Cell::number(3.0);
    doc.add_data_sheet(DataSheet::new("own1", "Own", TableArchetype::Xy(xy)).unwrap()).unwrap();
    let exported = export_pzfx_bytes(&doc).unwrap();
    let reopened = import_pzfx_bytes(&exported.bytes).unwrap();
    assert!(!reopened.warnings.iter().any(|w| w.message.contains("verify asymmetric error bars")), "{:?}", reopened.warnings);
}
