//! `.pzfx` and `.prism` external archive hardening: XML limits, verbatim titles/sentinels,
//! `EVFormat`/summary modes/locale parsing, sheet ID sanitization & remapping, nested CSV
//! round-tripping, and embedded image-asset bounds.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use std::collections::BTreeMap;
use std::error::Error;

use crate::common::{
    PzfxTableBuilder as Tbl, PzfxXmlBuilder, RawZipEntry, build_raw_zip, build_zip_entries, callout_item, encode_rgba_png, live_graph_item,
    make_array_bomb_json, param_rule, pzfx_doc, result_sheet_with_kind, xy_sheet,
};
use curvebook_doc::{
    AnalysisKind, CURRENT_SCHEMA_VERSION, Cell, CellCoord, CellValue, ColumnDesignHint, ColumnTable, ConstantValue, DataSheet, DocError,
    FloatingNote, GraphAnnotation, GraphSheet, HookSource, ImportFilterSpec, ImportLinkSpec, ImportPlacementSpec, InfoConstant, InfoSheet,
    InternalLinkKind, LayoutItem, LayoutSheet, LayoutSpec, LinkSource, LinkedDataRegion, MAX_IMAGE_ASSET_BYTES, MAX_PROJECT_IMAGE_ASSETS,
    MAX_TITLE_BYTES, NestedGroupColumn, NestedTable, NonlinearFitSpec, NormalizeAnchor, OneWayAnovaSpec, ParameterScope, ProjectDocument, RectPt,
    SequenceProgression, SheetCellRange, SheetId, SourceCellId, SubcolumnMode, TableArchetype, TableKind, TransformAnalysisSpec, XColumnMode,
    content_addressed_asset_id,
};
use curvebook_format::{
    CsvOptions, FormatError, ImportWarning, ImportWarningKind, MAX_EXTERNAL_INDEX_SHEET_ATTRS, MAX_EXTERNAL_INDEX_SHEET_REFS, MAX_IMPORT_WARNINGS,
    MAX_XML_BYTES, MAX_XML_NODES, XmlLimits, export_datasheet_to_csv, import_csv_to_datasheet, import_prism_bytes, import_pzfx_str,
    ingest_image_asset, parse_xml, parse_xml_with_limits, validate_project_document,
};
use serde_json::{Value, json};

type TestResult = Result<(), Box<dyn Error>>;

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
        .table(Tbl::new("col-ul-coerce", "Column").y_format("upper-lower-limits").y_col(&[], None, &[&["50"], &["38"], &["62"]]))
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

    assert_warnings_present(
        &report.warnings,
        &[(Some(ImportWarningKind::CoercedValue), Some("xy-pm"), None), (Some(ImportWarningKind::CoercedValue), Some("grp-ul"), None)],
    );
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
fn prism_hardens_nested_roots_case_variants_external_doc_json_sqlite_and_metadata_clamping() {
    let doc_json = format!(
        r#"{{"projectTitle":"{}","tables":{{"dose_resp":{{"name":"Dose Curve","tableType":"XY","yFormat":"SDN","csvPath":"./Data/Dose.CSV"}},"missing_ref":{{"title":"Ghost Sheet","kind":"Column","csv_path":"Data/DoesNotExist.CSV"}}}},"info":[{{"title":"Reagent Lot","constants":[{{"name":"{}","value":100,"units":"nM"}}],"notes_markdown":"Freshly prepared"}}],"equations":["Y = Bottom + (Top - Bottom)/(1 + 10^((LogEC50 - X)*HillSlope))"]}}"#,
        "T".repeat(MAX_TITLE_BYTES + 40),
        "K".repeat(MAX_TITLE_BYTES + 25),
    );
    let zip = build_zip_entries(&[
        ("ProjectRoot/Document.JSON", doc_json.as_bytes()),
        ("ProjectRoot/Data/Dose.CSV", "\u{FEFF}\"Row Title\n(Well)\",X,Y_mean,Y_sd,Y_n\n\"A1\",0.1,10,1,3\n\"B1\",1.0,50,2,3\n".as_bytes()),
        (
            "ProjectRoot/Tables/grp/meta.json",
            br#"{"title":"Grouped Sidecar","kind":"Grouped","subcolumn_mode":"plus-minus","replicates":0,"csv_path":"sub.csv"}"#,
        ),
        ("ProjectRoot/Tables/grp/sub.csv", b"Row Factor,G1-,G1+,G2-,G2+\nT0,5,5,8,8\n"),
        ("ProjectRoot/Analyses/fit1.json", br#"{"title":"Nonlinear Fit","model":"4PL"}"#),
        ("ProjectRoot/Graphs/curve_plot.json", br#"{"title":"Main Figure","axes":[]}"#),
        ("ProjectRoot/Scripts/export.json", br#"{"title":"Batch Export","code":"print(1)"}"#),
        ("ProjectRoot/db/store.sqlite", b"SQLite format 3\0mock_sqlite_payload"),
        ("ProjectRoot/misc/extra.json", br#"{"title":"Unknown Plugin Config","foo":true}"#),
    ]);

    let report = import_prism_bytes(&zip).unwrap();
    let doc = &report.document;
    assert_eq!(
        (doc.title.len(), doc.info_sheets.len(), doc.info_sheets[0].constants[0].name.len(), doc.data_sheets.len()),
        (MAX_TITLE_BYTES, 1, MAX_TITLE_BYTES, 2)
    );

    let dose = sheet(doc, "dose_resp");
    assert_eq!(dose.title, "Dose Curve");
    let TableArchetype::Xy(ref xy) = dose.archetype else { panic!("expected XY") };
    assert_eq!((xy.y_subcolumn_mode, &xy.row_titles), (SubcolumnMode::MeanSdN, &vec![String::from("A1"), String::from("B1")]));

    assert!(report.warnings.iter().filter(|w| w.kind == ImportWarningKind::TruncatedTitle).count() >= 2);
    assert_warnings_present(
        &report.warnings,
        &[
            (Some(ImportWarningKind::MissingMetadata), Some("Data/DoesNotExist.CSV"), None),
            (Some(ImportWarningKind::CoercedValue), None, None),
            (Some(ImportWarningKind::UnsupportedEquation), None, None),
            (Some(ImportWarningKind::UnsupportedAnalysis), Some("fit1.json"), None),
            (Some(ImportWarningKind::UnsupportedGraphOrLayout), Some("curve_plot.json"), None),
            (Some(ImportWarningKind::UnsupportedScript), Some("export.json"), None),
            (Some(ImportWarningKind::UnsupportedChunk), None, Some("SQLite")),
            (Some(ImportWarningKind::UnsupportedChunk), Some("extra.json"), None),
        ],
    );
}

#[test]
fn fa_sec04_01_prism_zip_rejects_excess_and_duplicate_image_stubs_before_cloning() -> TestResult {
    let png_bytes = encode_rgba_png(4, 4);
    let asset = ingest_image_asset(&png_bytes)?;
    let asset_path = format!("assets/{}.png", asset.asset_id);
    let base_doc = ProjectDocument::new("Embedded Image Stubs")?;
    let stub = json!({ "asset_id": asset.asset_id, "media_type": "Png", "pixel_size": [4, 4] });
    let zip_with = |stubs: Vec<Value>| {
        let mut v = serde_json::to_value(&base_doc).unwrap();
        v["image_assets"] = Value::Array(stubs);
        build_zip_entries(&[("document.json", &serde_json::to_vec(&v).unwrap()), (&asset_path, &png_bytes)])
    };

    for count in [10_000, MAX_PROJECT_IMAGE_ASSETS + 1] {
        assert!(
            matches!(import_prism_bytes(&zip_with(vec![stub.clone(); count])), Err(FormatError::Doc(DocError::TooManyImageAssets { count: c, max })) if c == count && max == MAX_PROJECT_IMAGE_ASSETS)
        );
    }
    assert!(
        matches!(import_prism_bytes(&zip_with(vec![stub.clone(), stub])), Err(FormatError::DuplicateEntry { ref path }) if path == &asset.asset_id)
    );

    let mut doc_ok = base_doc;
    doc_ok.upsert_image_asset(asset.clone())?;
    let mut ok_val = serde_json::to_value(&doc_ok)?;
    ok_val["image_assets"][0].as_object_mut().unwrap().remove("bytes");
    let imported = import_prism_bytes(&build_zip_entries(&[("document.json", &serde_json::to_vec(&ok_val)?), (&asset_path, &png_bytes)]))?.document;
    assert_eq!(
        (imported.image_assets.len(), imported.image_assets[0].asset_id.as_str(), imported.image_assets[0].bytes.as_slice()),
        (1, asset.asset_id.as_str(), png_bytes.as_slice())
    );
    Ok(())
}

#[test]
fn fa_sec04_01_prism_zip_rejects_oversized_corrupt_and_missing_image_assets_before_cloning() -> TestResult {
    let base_doc = ProjectDocument::new("Embedded Image Asset Bounds")?;

    let oversized = vec![0u8; MAX_IMAGE_ASSET_BYTES + 1];
    let oversized_id = content_addressed_asset_id(&oversized);
    let mut doc_big = serde_json::to_value(&base_doc)?;
    doc_big["image_assets"] = json!([{ "asset_id": oversized_id, "media_type": "Png", "pixel_size": [4, 4] }]);
    let zip_big = build_zip_entries(&[("document.json", &serde_json::to_vec(&doc_big)?), (&format!("assets/{oversized_id}.png"), &oversized)]);
    assert!(matches!(import_prism_bytes(&zip_big), Err(FormatError::FileTooLarge { limit_bytes, .. }) if limit_bytes == MAX_IMAGE_ASSET_BYTES));

    let mut doc_inline = serde_json::to_value(&base_doc)?;
    doc_inline["schema_version"] = json!(CURRENT_SCHEMA_VERSION);
    doc_inline["image_assets"] = json!([{ "asset_id": "img-0123456789abcdef", "media_type": "Png", "pixel_size": [4, 4], "bytes": "A".repeat((MAX_IMAGE_ASSET_BYTES + 1).div_ceil(3) * 4) }]);
    assert!(
        matches!(import_prism_bytes(&build_zip_entries(&[("document.json", &serde_json::to_vec(&doc_inline)?)])), Err(FormatError::FileTooLarge { limit_bytes, .. }) if limit_bytes == MAX_IMAGE_ASSET_BYTES)
    );

    let (valid_png, other_png) = (encode_rgba_png(4, 4), encode_rgba_png(5, 5));
    let valid_id = content_addressed_asset_id(&valid_png);
    let mut doc_tampered = serde_json::to_value(&base_doc)?;
    doc_tampered["image_assets"] = json!([{ "asset_id": valid_id, "media_type": "Png", "pixel_size": [4, 4] }]);
    let doc_bytes = serde_json::to_vec(&doc_tampered)?;
    assert!(matches!(
        import_prism_bytes(&build_zip_entries(&[("document.json", &doc_bytes), (&format!("assets/{valid_id}.png"), &other_png)])),
        Err(FormatError::UnsupportedFormat { .. })
    ));
    assert!(matches!(import_prism_bytes(&build_zip_entries(&[("document.json", &doc_bytes)])), Err(FormatError::MissingArchiveEntry { .. })));
    Ok(())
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
fn audit_27_prism_merge_embedded_pzfx_remaps_clashing_info_sheet_ids() {
    let make_pzfx = |s: &str, v: &str| {
        pzfx_doc(&format!(
            r#"<InfoSequence><Info ID="info-1"><Title>Info {s}</Title><Constant><Name>Source</Name><Value>File{s}</Value></Constant></Info></InfoSequence><TableSequence><Table ID="tbl" TableType="Column"><Title>Table {s}</Title><YColumn><Subcolumn><d>{v}</d></Subcolumn></YColumn></Table></TableSequence>"#
        ))
    };
    let (pzfx_a, pzfx_b) = (make_pzfx("A", "1"), make_pzfx("B", "2"));
    let doc = import_prism_bytes(&build_zip_entries(&[
        ("info/base.json", br#"{"id":"info-1","title":"Base Info","constants":{"Source":"Base"}}"#),
        ("embedded_a.pzfx", pzfx_a.as_bytes()),
        ("embedded_b.pzfx", pzfx_b.as_bytes()),
    ]))
    .unwrap()
    .document;
    assert_eq!((doc.info_sheets.len(), doc.data_sheets.len()), (3, 2));
    let info_by_id: BTreeMap<&str, &InfoSheet> = doc.info_sheets.iter().map(|s| (s.id.as_str(), s)).collect();
    assert_eq!(info_by_id.len(), 3);
    for ds in &doc.data_sheets {
        assert_eq!(info_by_id[ds.info_sheet_id.as_ref().unwrap().as_str()].title, if ds.title == "Table A" { "Info A" } else { "Info B" });
    }
}

#[test]
fn audit_28_prism_bounds_embedded_document_and_manifest_json() {
    let bomb = make_array_bomb_json(2_010_000);
    for (label, entries) in [
        ("document.json", vec![RawZipEntry::stored(b"document.json", &bomb)]),
        ("manifest.json", vec![RawZipEntry::stored(b"manifest.json", &bomb), RawZipEntry::stored(b"sheets/a.csv", b"A\n1\n")]),
        ("info/info.json", vec![RawZipEntry::stored(b"info/info.json", &bomb)]),
    ] {
        assert!(matches!(import_prism_bytes(&build_raw_zip(&entries, b"")), Err(FormatError::Json(_))), "{label}");
    }
}

#[test]
fn audit_29_pzfx_and_prism_validate_and_sanitize_invalid_sheet_ids() {
    let pzfx_xml = pzfx_doc(&format!(
        r#"<InfoSequence><Info ID="bad info:1"><Title>Info</Title></Info></InfoSequence><TableSequence>
  <Table ID="tbl 1:dose {{{{x}}}}" TableType="Column"><Title>T1</Title><YColumn><Subcolumn><d>1</d></Subcolumn></YColumn></Table>
  <Table ID="   " TableType="Column"><Title>T2</Title><YColumn><Subcolumn><d>2</d></Subcolumn></YColumn></Table>
  <Table ID="{}" TableType="Column"><Title>T3</Title><YColumn><Subcolumn><d>3</d></Subcolumn></YColumn></Table>
</TableSequence>"#,
        "s".repeat(270)
    ));
    let pzfx_rep = import_pzfx_str(&pzfx_xml).unwrap();
    assert!(pzfx_rep.document.info_sheets.iter().all(|s| SheetId::try_new(s.id.as_str()).is_ok()));
    assert!(
        pzfx_rep
            .document
            .data_sheets
            .iter()
            .all(|ds| SheetId::try_new(ds.id.as_str()).is_ok() && ds.info_sheet_id.as_ref() == Some(&pzfx_rep.document.info_sheets[0].id))
    );
    assert!(pzfx_rep.warnings.iter().filter(|w| w.kind == ImportWarningKind::CoercedValue).count() >= 4);

    let archive_rep = import_prism_bytes(&build_zip_entries(&[
        ("manifest.json", br#"{"title":"Archive Invalid IDs","info_sheets":[{"id":"info : bad","title":"Info"}],"sheets":[{"id":"data {{1}}","kind":"Column","csv_path":"sheets/a.csv"}]}"#),
        ("sheets/a.csv", b"A\n1\n"),
    ]))
    .unwrap();
    assert!(
        SheetId::try_new(archive_rep.document.info_sheets[0].id.as_str()).is_ok()
            && SheetId::try_new(archive_rep.document.data_sheets[0].id.as_str()).is_ok()
    );
    assert_eq!(archive_rep.document.data_sheets[0].info_sheet_id.as_ref(), Some(&archive_rep.document.info_sheets[0].id));
    assert!(archive_rep.warnings.iter().filter(|w| w.kind == ImportWarningKind::CoercedValue).count() >= 2);

    let (bad_info, bad_up, bad_data, bad_res, bad_graph, bad_layout) = (
        SheetId::new("info bad:id"),
        SheetId::new("up stream:0"),
        SheetId::new("data {{1}}"),
        SheetId::new("res 1\tbad"),
        SheetId::new("graph:bad"),
        SheetId::new("layout}}bad"),
    );
    let mut info = InfoSheet::new_preseeded(bad_info.as_str().to_owned(), "Info").unwrap();
    info.linked_data_sheets.push(bad_data.clone());
    let mut up_col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 1).unwrap();
    up_col.data_sets[0].cells[0][0] = Cell::number(9.0);
    let up_ds = DataSheet::new(bad_up.clone(), "Upstream", TableArchetype::Column(up_col)).unwrap();
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).unwrap();
    col.data_sets[0].cells = vec![vec![Cell::number(1.0)], vec![Cell::number(2.0)]].into();
    let mut ds = DataSheet::new(bad_data.clone(), "Data", TableArchetype::Column(col)).unwrap();
    ds.info_sheet_id = Some(bad_info);
    let zero_range = SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(0, 0, 0));
    ds.linked_regions.push(LinkedDataRegion {
        id: String::from("link-1"),
        spec: ImportLinkSpec {
            source: LinkSource::InternalSheet { sheet_id: bad_up, kind: InternalLinkKind::DataSheet, tab_id: None, range: zero_range },
            filter: ImportFilterSpec::default(),
            placement: ImportPlacementSpec::default(),
        },
        target_range: zero_range,
        provenance_summary: String::from("upstream link"),
        owned_cells: None,
    });
    let res = result_sheet_with_kind(bad_res.as_str(), bad_data.as_str(), AnalysisKind::OneWayAnova(OneWayAnovaSpec::default()));
    let gs = GraphSheet::new_uninitialized_for_data(bad_graph.clone(), &ds).unwrap();
    let mut ls_spec = LayoutSpec::default();
    ls_spec.items.push(live_graph_item("panel-1", bad_graph.as_str()));
    let ls = LayoutSheet::new(bad_layout, "Layout", ls_spec).unwrap();

    let mut doc = ProjectDocument::new("Embedded Bad IDs").unwrap();
    doc.info_sheets.push(info);
    doc.data_sheets.extend([up_ds, ds]);
    doc.result_sheets.push(res);
    doc.graph_sheets.push(gs);
    doc.layout_sheets.push(ls);
    doc.active_sheet_id = Some(bad_graph);
    doc.family_anchor_sheet_id = Some(bad_data);

    let loaded = import_prism_bytes(&build_zip_entries(&[("document.json", &serde_json::to_vec(&doc).unwrap())])).unwrap();
    let clean = &loaded.document;
    validate_project_document(clean).unwrap();
    assert_eq!(loaded.warnings.iter().filter(|w| w.kind == ImportWarningKind::CoercedValue).count(), 6);
    for id in [
        clean.info_sheets[0].id.as_str(),
        clean.data_sheets[0].id.as_str(),
        clean.data_sheets[1].id.as_str(),
        clean.result_sheets[0].id.as_str(),
        clean.graph_sheets[0].id.as_str(),
        clean.layout_sheets[0].id.as_str(),
    ] {
        assert!(SheetId::try_new(id).is_ok(), "{id:?}");
    }
    let (clean_up_id, clean_ds) = (&clean.data_sheets[0].id, &clean.data_sheets[1]);
    assert_eq!(clean.info_sheets[0].linked_data_sheets, vec![clean_ds.id.clone()]);
    assert_eq!(clean_ds.info_sheet_id.as_ref(), Some(&clean.info_sheets[0].id));
    assert_eq!(clean_ds.linked_regions[0].spec.source.upstream_sheet_id(), Some(clean_up_id));
    assert_eq!(
        (&clean.result_sheets[0].analysis.id, clean.result_sheets[0].analysis.source_sheet_id.as_ref()),
        (&clean.result_sheets[0].id, Some(&clean_ds.id))
    );
    assert_eq!(
        (&clean.graph_sheets[0].spec.primary_source_sheet_id, clean.active_sheet_id.as_ref(), clean.family_anchor_sheet_id.as_ref()),
        (&clean_ds.id, Some(&clean.graph_sheets[0].id), Some(&clean_ds.id))
    );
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
fn fa_sec04_12_container_sheet_id_remap_covers_hooks_outliers_notes_and_inline_tokens() {
    let ds = xy_sheet("Data 1", SubcolumnMode::Single, 1, 3);
    let mut info = InfoSheet::new_preseeded("Info 1", "Info 1").unwrap();
    info.linked_data_sheets.push(SheetId::from("Data 1"));
    info.constants.push(InfoConstant::new("Conc", ConstantValue::Number(10.0), None).unwrap());

    let rs_src = result_sheet_with_kind("Result 1", "Data 1", AnalysisKind::OneWayAnova(OneWayAnovaSpec::default()));
    let info_hook = HookSource::InfoConstant { info_sheet_id: Some(SheetId::from("Info 1")), constant_name: String::from("Conc") };
    let res_hook =
        HookSource::ResultScalar { result_sheet_id: SheetId::from("Result 1"), parameter_key: String::from("EC50"), data_set_index: Some(0) };

    let mut rs_norm = result_sheet_with_kind(
        "res_norm",
        "Data 1",
        AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
            zero_anchor: NormalizeAnchor::Hooked(info_hook.clone()),
            hundred_anchor: NormalizeAnchor::Hooked(res_hook),
            output_percent: true,
            per_data_set: true,
        }),
    );
    rs_norm.eliminated_outliers.push(SourceCellId { sheet_id: SheetId::from("Data 1"), row: 1, col: 0, subcol: 0 });

    let mut nl_spec = NonlinearFitSpec::new("one_site_binding");
    nl_spec.parameter_rules.push(param_rule("Bmax", ParameterScope::HookedConstant(info_hook)));
    let rs_nl = result_sheet_with_kind("res_nl", "Data 1", AnalysisKind::NonlinearRegression(Box::new(nl_spec)));

    let mut gs = GraphSheet::new_uninitialized_for_data("Graph 1", &ds).unwrap();
    gs.spec.title = String::from("Title {{info:Info 1:Conc}} / {{result:Result 1:0:EC50}}");
    gs.spec.x_axis.title = String::from("X {{info:Info 1:Conc}}");
    gs.spec.y_axis.title = String::from("Y {{result:Result 1:EC50}}");
    if let Some(ref mut y2) = gs.spec.y2_axis {
        y2.title = String::from("Y2 {{info:Info 1:Conc}}");
    }
    gs.spec.annotations.push(GraphAnnotation::TextBox {
        bounds_pt: RectPt::new(10.0, 10.0, 100.0, 40.0),
        markdown: String::from("Box {{info:Info 1:Conc}}"),
        bordered: true,
    });
    gs.floating_notes.push(FloatingNote::new("n1", RectPt::new(5.0, 5.0, 50.0, 20.0), "Note {{result:Result 1:0:EC50}}"));

    let mut layout_spec = LayoutSpec::default();
    layout_spec.items.push(callout_item("tc1", "Layout {{info:Info 1:Conc}} + {{result:Result 1:EC50}}"));
    let ls = LayoutSheet::new("Layout 1", "Layout 1", layout_spec).unwrap();

    let mut doc = ProjectDocument::new("Remap Test").unwrap();
    doc.data_sheets.push(ds);
    doc.info_sheets.push(info);
    doc.result_sheets.extend([rs_src, rs_norm, rs_nl]);
    doc.graph_sheets.push(gs);
    doc.layout_sheets.push(ls);

    let imported = import_prism_bytes(&build_zip_entries(&[("document.json", &serde_json::to_vec(&doc).unwrap())])).unwrap().document;
    imported.validate().unwrap();
    validate_project_document(&imported).unwrap();

    let (new_data_id, new_info_id, new_rs_src_id) = (&imported.data_sheets[0].id, &imported.info_sheets[0].id, &imported.result_sheets[0].id);
    assert!(new_data_id.as_str() != "Data 1" && new_info_id.as_str() != "Info 1" && new_rs_src_id.as_str() != "Result 1");
    assert_eq!(&imported.result_sheets[1].eliminated_outliers[0].sheet_id, new_data_id);

    assert!(matches!(
        &imported.result_sheets[1].analysis.kind,
        AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
            zero_anchor: NormalizeAnchor::Hooked(HookSource::InfoConstant { info_sheet_id, .. }),
            hundred_anchor: NormalizeAnchor::Hooked(HookSource::ResultScalar { result_sheet_id, .. }),
            ..
        }) if info_sheet_id.as_ref() == Some(new_info_id) && result_sheet_id == new_rs_src_id
    ));
    assert!(matches!(
        &imported.result_sheets[2].analysis.kind,
        AnalysisKind::NonlinearRegression(spec)
            if matches!(&spec.parameter_rules[0].scope, ParameterScope::HookedConstant(HookSource::InfoConstant { info_sheet_id, .. }) if info_sheet_id.as_ref() == Some(new_info_id))
    ));

    let (info_tok, res_tok0, res_tok) = (
        format!("{{{{info:{new_info_id}:Conc}}}}"),
        format!("{{{{result:{new_rs_src_id}:0:EC50}}}}"),
        format!("{{{{result:{new_rs_src_id}:EC50}}}}"),
    );
    let g = &imported.graph_sheets[0];
    assert!(
        g.spec.title.contains(&info_tok)
            && g.spec.title.contains(&res_tok0)
            && g.spec.x_axis.title.contains(&info_tok)
            && g.spec.y_axis.title.contains(&res_tok)
            && g.floating_notes[0].body_markdown.contains(&res_tok0)
    );
    let LayoutItem::TextCallout { markdown, .. } = &imported.layout_sheets[0].spec.items[0] else { panic!("expected TextCallout") };
    assert!(markdown.contains(&info_tok) && markdown.contains(&res_tok));
}

#[test]
fn fa_sec04_13_container_schema_version_clamps_u64_and_rejects_non_u64() {
    let zip_with_ver = |ver: Option<Value>| {
        let mut obj = json!({ "title": "Schema Peek", "data_sheets": [], "info_sheets": [], "result_sheets": [], "graph_sheets": [], "layout_sheets": [], "active_sheet_id": null, "family_anchor_sheet_id": null });
        if let Some(v) = ver {
            obj["schema_version"] = v;
        }
        build_zip_entries(&[("document.json", &serde_json::to_vec(&obj).unwrap())])
    };
    assert!(matches!(
        import_prism_bytes(&zip_with_ver(Some(json!(5_000_000_000_u64)))),
        Err(FormatError::UnsupportedSchemaVersion { version: u32::MAX, max_supported: CURRENT_SCHEMA_VERSION })
    ));
    for bad in [json!("7"), json!(-1), json!(1.5), json!(true)] {
        assert!(matches!(import_prism_bytes(&zip_with_ver(Some(bad.clone()))), Err(FormatError::Json(_))), "schema_version={bad}");
    }
    for ok_ver in [None, Some(Value::Null)] {
        assert_eq!(import_prism_bytes(&zip_with_ver(ok_ver)).unwrap().document.schema_version, CURRENT_SCHEMA_VERSION);
    }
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
fn r1_s06_11_xml_counts_text_cdata_attributes_and_rejects_duplicate_attrs() {
    // (label, xml, exact_node_count)
    let limit_cases = [
        ("text_nodes", "<root>a<x/>b<y/>c</root>", 6),
        ("cdata_nodes", "<root><![CDATA[alpha]]><![CDATA[beta]]><x/></root>", 4),
        ("attributes", r#"<root a1="1" a2="2" a3="3" a4="4"/>"#, 5),
    ];
    for (label, xml, exact_nodes) in limit_cases {
        let too_tight = XmlLimits { max_bytes: 4096, max_depth: 16, max_nodes: exact_nodes - 1 };
        let exact = XmlLimits { max_bytes: 4096, max_depth: 16, max_nodes: exact_nodes };
        assert!(matches!(parse_xml_with_limits(xml, too_tight), Err(FormatError::XmlParse { .. })), "{label} must count toward max_nodes");
        assert!(parse_xml_with_limits(xml, exact).is_ok(), "{label} should pass at exact limit {exact_nodes}");
    }

    let mut distinct_attrs = String::from("<root");
    for i in 0..25 {
        distinct_attrs.push_str(&format!(" attr_{i}=\"{i}\""));
    }
    let dup_large = format!("{distinct_attrs} attr_3=\"dup\"/>");
    for (label, xml) in [("dup_small", r#"<root dup="1" other="2" dup="3"/>"#), ("dup_hashset", dup_large.as_str())] {
        assert!(
            matches!(parse_xml(xml), Err(FormatError::XmlParse { reason, .. }) if reason.contains("duplicate attribute")),
            "{label}: duplicate attribute must be rejected"
        );
    }

    distinct_attrs.push_str("/>");
    assert!(parse_xml(&distinct_attrs).is_ok(), "25 distinct attributes should parse cleanly");
}

#[test]
fn external_archive_index_rejects_sheet_refs_above_cap_before_warning_allocation() {
    let missing_ids: Vec<String> = (0..=MAX_EXTERNAL_INDEX_SHEET_REFS).map(|i| format!("missing-data-{i}")).collect();
    let doc_json = json!({
        "title": "Oversized Data Sheet Index",
        "formatVersion": "1.0",
        "sheets": {
            "data": missing_ids,
            "info": [],
            "analyses": [],
            "graphs": [],
            "layouts": []
        }
    });
    let zip = build_zip_entries(&[("document.json", doc_json.to_string().as_bytes())]);
    let err = import_prism_bytes(&zip).expect_err("oversized external index must be rejected");
    assert!(
        matches!(err, FormatError::ZipBomb { ref reason } if reason.contains("sheet references")),
        "expected FormatError::ZipBomb for oversized external sheet refs, got {err:?}"
    );
}

#[test]
fn external_archive_index_enforces_aggregate_cap_across_mixed_folders_repeated_ids_and_attrs() {
    // 1. Mixed folder arrays summing to MAX_EXTERNAL_INDEX_SHEET_REFS + 1.
    let per_folder = MAX_EXTERNAL_INDEX_SHEET_REFS / 5;
    let remainder = MAX_EXTERNAL_INDEX_SHEET_REFS - per_folder * 5 + 1;
    let mixed_doc = json!({
        "title": "Mixed Folder Overshoot",
        "sheets": {
            "data": (0..per_folder).map(|i| format!("d-{i}")).collect::<Vec<_>>(),
            "info": (0..per_folder).map(|i| format!("i-{i}")).collect::<Vec<_>>(),
            "analyses": (0..per_folder).map(|i| format!("a-{i}")).collect::<Vec<_>>(),
            "graphs": (0..per_folder).map(|i| format!("g-{i}")).collect::<Vec<_>>(),
            "layouts": (0..(per_folder + remainder)).map(|i| format!("l-{i}")).collect::<Vec<_>>()
        }
    });
    let mixed_zip = build_zip_entries(&[("document.json", mixed_doc.to_string().as_bytes())]);
    let mixed_err = import_prism_bytes(&mixed_zip).expect_err("mixed-folder overshoot must be rejected");
    assert!(
        matches!(mixed_err, FormatError::ZipBomb { ref reason } if reason.contains("sheet references")),
        "expected ZipBomb for mixed-folder overshoot, got {mixed_err:?}"
    );

    // 2. Repeated identical IDs exceeding MAX_EXTERNAL_INDEX_SHEET_REFS.
    let repeated_ids = vec!["dup-sheet-id"; MAX_EXTERNAL_INDEX_SHEET_REFS + 1];
    let repeated_doc = json!({
        "title": "Repeated ID Overshoot",
        "sheets": {
            "data": repeated_ids
        }
    });
    let repeated_zip = build_zip_entries(&[("document.json", repeated_doc.to_string().as_bytes())]);
    let repeated_err = import_prism_bytes(&repeated_zip).expect_err("repeated-ID overshoot must be rejected");
    assert!(
        matches!(repeated_err, FormatError::ZipBomb { ref reason } if reason.contains("sheet references")),
        "expected ZipBomb for repeated-ID overshoot, got {repeated_err:?}"
    );

    // 3. `sheetAttributesMap` exceeding MAX_EXTERNAL_INDEX_SHEET_ATTRS.
    let mut attrs = serde_json::Map::with_capacity(MAX_EXTERNAL_INDEX_SHEET_ATTRS + 1);
    for i in 0..=MAX_EXTERNAL_INDEX_SHEET_ATTRS {
        attrs.insert(format!("sheet-{i}"), json!({ "title": "T" }));
    }
    let attrs_doc = json!({
        "title": "Oversized Sheet Attributes",
        "sheets": { "data": [] },
        "sheetAttributesMap": Value::Object(attrs)
    });
    let attrs_zip = build_zip_entries(&[("document.json", attrs_doc.to_string().as_bytes())]);
    let attrs_err = import_prism_bytes(&attrs_zip).expect_err("oversized sheetAttributesMap must be rejected");
    assert!(
        matches!(attrs_err, FormatError::ZipBomb { ref reason } if reason.contains("sheetAttributesMap")),
        "expected ZipBomb for oversized sheetAttributesMap, got {attrs_err:?}"
    );
}

#[test]
fn external_archive_index_bounds_import_warnings_and_emits_single_suppression_summary() {
    let total_missing = 300usize;
    assert!(total_missing > MAX_IMPORT_WARNINGS);
    assert!(total_missing <= MAX_EXTERNAL_INDEX_SHEET_REFS);

    let missing_ids: Vec<String> = (0..total_missing).map(|i| format!("missing-sheet-{i}")).collect();
    let doc_json = json!({
        "title": "Bounded Warning Archive",
        "formatVersion": "1.0",
        "sheets": {
            "data": missing_ids,
            "info": [],
            "analyses": [],
            "graphs": [],
            "layouts": []
        }
    });
    let zip = build_zip_entries(&[("document.json", doc_json.to_string().as_bytes())]);
    let report = import_prism_bytes(&zip).expect("archive below ref cap should import with bounded warnings");
    assert_eq!(report.warnings.len(), MAX_IMPORT_WARNINGS + 1);

    let expected_suppressed = total_missing - MAX_IMPORT_WARNINGS;
    let summary_warnings: Vec<&ImportWarning> = report.warnings.iter().filter(|w| w.source == "import" && w.message.contains("suppressed")).collect();
    assert_eq!(summary_warnings.len(), 1, "must emit exactly one suppression summary warning");

    let last = report.warnings.last().expect("final suppression summary warning");
    assert_eq!(last.kind, ImportWarningKind::MissingMetadata);
    assert_eq!(last.source, "import");
    assert!(
        last.message.contains(&format!("suppressed {expected_suppressed} additional import warning(s)")),
        "unexpected suppression summary: {}",
        last.message
    );
    assert!(
        last.message.contains(&format!("{MAX_IMPORT_WARNINGS}-warning retention limit")),
        "summary should cite retention limit: {}",
        last.message
    );
}

#[test]
fn pzfx_import_rejects_shallow_xml_element_flood_via_dom_heap_budget() {
    let count = 700_000_usize;
    let mut body = String::with_capacity(count * 4);
    for _ in 0..count {
        body.push_str("<a/>");
    }
    let flood_xml = pzfx_doc(&body);
    assert!(flood_xml.len() < MAX_XML_BYTES / 16);
    assert!(count + 1 < MAX_XML_NODES);

    let err = import_pzfx_str(&flood_xml).expect_err("shallow <a/> flood in .pzfx must be rejected by DOM heap budget");
    assert!(
        matches!(err, FormatError::XmlParse { ref reason, .. } if reason.contains("DOM heap") && reason.contains("budget")),
        "expected DOM heap budget error for .pzfx flood, got {err:?}"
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
