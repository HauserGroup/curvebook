#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! `.xlsx`, delimited text, `.pzfx`/`.prism`, and plate-map import, warning propagation, and end-to-end ingestion tests.

mod xlsx_and_paste_import {
    use crate::common::{TempDir, assert_bad_input, ds, encode_base64, ok_cmd};
    use curvebook_doc::{Cell, CellValue, TableArchetype};
    use curvebook_engine::Session;
    use curvebook_format::zip::ZipWriter;
    use serde_json::json;

    fn multi_sheet_xlsx_bytes() -> Vec<u8> {
        let entries = [
            (
                "xl/workbook.xml",
                r#"<?xml version="1.0" encoding="UTF-8"?>
    <workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
      <sheets>
        <sheet name="Alpha" sheetId="1" r:id="rId1"/>
        <sheet name="Beta" sheetId="2" r:id="rId2"/>
        <sheet name="Secret" sheetId="3" state="hidden" r:id="rId3"/>
      </sheets>
    </workbook>"#,
            ),
            (
                "xl/_rels/workbook.xml.rels",
                r#"<?xml version="1.0" encoding="UTF-8"?>
    <Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
      <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
      <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet2.xml"/>
      <Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet3.xml"/>
    </Relationships>"#,
            ),
            (
                "xl/worksheets/sheet1.xml",
                r#"<?xml version="1.0" encoding="UTF-8"?>
    <worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>
      <row r="1"><c r="A1" t="inlineStr"><is><t>Dose</t></is></c><c r="B1" t="inlineStr"><is><t>Control</t></is></c></row>
      <row r="2"><c r="A2" t="inlineStr"><is><t>uM</t></is></c><c r="B2" t="inlineStr"><is><t>Mean</t></is></c></row>
      <row r="3"><c r="A3"><v>1</v></c><c r="B3"><v>10.5</v></c></row>
      <row r="4"><c r="A4"><v>10</v></c><c r="B4"><v>55.25</v></c></row>
    </sheetData></worksheet>"#,
            ),
            (
                "xl/worksheets/sheet2.xml",
                r#"<?xml version="1.0" encoding="UTF-8"?>
    <worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>
      <row r="1"><c r="A1" t="inlineStr"><is><t>GroupA</t></is></c><c r="B1" t="inlineStr"><is><t>GroupB</t></is></c></row>
      <row r="2"><c r="A2"><v>4.5</v></c><c r="B2"><v>8.5</v></c></row>
    </sheetData></worksheet>"#,
            ),
            (
                "xl/worksheets/sheet3.xml",
                r#"<?xml version="1.0" encoding="UTF-8"?>
    <worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>
      <row r="1"><c r="A1" t="inlineStr"><is><t>HiddenCol</t></is></c></row>
      <row r="2"><c r="A2"><v>7</v></c></row>
    </sheetData></worksheet>"#,
            ),
        ];
        let mut zw = ZipWriter::new();
        for (name, xml) in entries {
            zw.add_file(name, xml.as_bytes().to_vec()).expect("add zip entry");
        }
        zw.finish().expect("finish zip")
    }

    #[test]
    fn engine_import_xlsx_lists_sheets_selects_subsets_and_handles_merge_and_file_path_detachment() {
        let b64 = encode_base64(&multi_sheet_xlsx_bytes());
        let mut session = Session::new();

        // 1. Enumerate worksheets without mutating session.
        let list_out = ok_cmd(&mut session, "table.importXlsx", json!({ "bytes_base64": b64, "list_sheets": true }));
        assert!(!list_out.mutated && session.document().data_sheets.is_empty());
        assert_eq!(
            (&list_out.payload["sheet_count"], &list_out.payload["sheets"][0]["name"], &list_out.payload["sheets"][2]["state"]),
            (&json!(3), &json!("Alpha"), &json!("hidden"))
        );

        // 2. Selective multi-row header import on Alpha only (`merge: false` detaches prior archive path).
        session.set_file_path(Some(std::path::PathBuf::from("/tmp/previous.curvebook")), true);
        let alpha_out =
            ok_cmd(&mut session, "table.importXlsx", json!({ "bytes_base64": b64, "sheets": ["Alpha"], "header_rows": 2, "merge": false }));
        assert!(alpha_out.mutated && session.file_path().is_none() && session.document().data_sheets.len() == 1);
        let alpha = &session.document().data_sheets[0];
        assert_eq!(alpha.title, "Alpha");
        let TableArchetype::Xy(xy) = &alpha.archetype else { panic!("expected XY archetype") };
        assert_eq!(
            (xy.x_title.as_str(), xy.data_sets[0].title.as_str(), &xy.data_sets[0].cells[1][0]),
            ("Dose - uM", "Control - Mean", &Cell::number(55.25))
        );

        // 3. Merge Beta + Secret by sheet_indices without discarding Alpha.
        let merge_out = ok_cmd(&mut session, "table.importXlsx", json!({ "bytes_base64": b64, "sheet_indices": [1, 2], "merge": true }));
        assert!(merge_out.mutated);
        let titles: Vec<&str> = session.document().data_sheets.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(titles, vec!["Alpha", "Beta", "Secret"]);

        // 4. Reject unknown field cleanly with BadInput; AUD-13-14: honor explicit title override & reject blank title.
        assert_bad_input(&mut session, "table.importXlsx", json!({ "bytes_base64": b64, "unknown_flag": true }));
        let title_out = ok_cmd(&mut session, "table.importXlsx", json!({ "bytes_base64": b64, "title": "Custom Workbook Title" }));
        assert_eq!((&title_out.payload["title"], session.document().title.as_str()), (&json!("Custom Workbook Title"), "Custom Workbook Title"));
        assert_bad_input(&mut session, "table.importXlsx", json!({ "bytes_base64": b64, "title": "   " }));
    }

    #[test]
    fn engine_import_csv_and_paste_harden_utf16_bom_thousands_decimal_comma_and_quoted_newlines() {
        let mut session = Session::new();
        let dir = TempDir::new("r17-1-eng");
        let utf16_path = dir.child("eu_data.tsv");

        let text = "Treatment\tDose\nControl\t1.234,56\n\"Drug A\nLine2\"\t2,50*\nOnlyCol0\n";
        let mut raw_le = vec![0xFF, 0xFE];
        for u in text.encode_utf16() {
            raw_le.extend_from_slice(&u.to_le_bytes());
        }
        std::fs::write(&utf16_path, &raw_le).expect("write utf16 tsv");

        let out = ok_cmd(&mut session, "table.importCsv", json!({ "path": utf16_path.to_string_lossy(), "archetype": "MultipleVariables" }));
        let sid = out.payload["sheet_id"].as_str().expect("sheet_id").to_owned();
        let TableArchetype::MultipleVariables(mv) = &ds(&session, &sid).archetype else { panic!("expected MV") };
        assert_eq!(mv.variables[1].cells[0], Cell::number(1234.56));
        assert_eq!(mv.variables[0].cells[1], Cell::text("Drug A\nLine2"));
        assert_eq!(mv.variables[1].cells[1], Cell { value: CellValue::Number(2.5), excluded: true });
        assert_eq!(mv.variables[1].cells[2], Cell::empty());

        // Clipboard paste with US thousands + comma decimal TSV auto-detection
        ok_cmd(&mut session, "table.paste", json!({ "sheet_id": sid, "text": "1,234.56\t\"Line1\nLine2\"\n", "start_row": 0, "start_col": 0 }));
        let TableArchetype::MultipleVariables(mv_after) = &ds(&session, &sid).archetype else { panic!("expected MV") };
        assert_eq!(mv_after.variables[1].cells[0], Cell::text("Line1\nLine2"));
    }
}

mod import_warning_propagation {
    use crate::common::TempDir;
    use curvebook_engine::Session;
    use curvebook_format::ZipWriter;
    use serde_json::json;
    use std::fs;

    #[test]
    fn engine_table_import_pzfx_and_prism_propagate_structured_warnings() -> Result<(), String> {
        let xml = concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
            "<PrismFile>\n",
            "  <TableSequence>\n",
            "    <Table ID=\"t1\" TableType=\"XY\" YFormat=\"PlusMinus\">\n",
            "      <XColumn><Subcolumn><d>1</d><d>2</d></Subcolumn></XColumn>\n",
            "      <YColumn><Subcolumn><d>10</d><d>20</d></Subcolumn><Subcolumn><d>1.2</d><d>2.4</d></Subcolumn></YColumn>\n",
            "    </Table>\n",
            "  </TableSequence>\n",
            "  <UserEquations><Equation Name=\"Cust\"/></UserEquations>\n",
            "</PrismFile>",
        );

        let mut pzfx_session = Session::new();
        let pzfx_out = pzfx_session.execute("table.importPzfx", json!({ "xml": xml })).map_err(|e| format!("table.importPzfx failed: {e}"))?;
        assert!(pzfx_out.warnings.iter().any(|w| w.contains("[CoercedValue]") && w.contains("t1")));
        assert!(pzfx_out.warnings.iter().any(|w| w.contains("[UnsupportedEquation]") && w.contains("UserEquations")));
        let payload_warnings = pzfx_out.payload["warnings"].as_array().ok_or("expected structured payload warnings")?;
        assert_eq!(payload_warnings.len(), pzfx_out.warnings.len());

        let mut zw = ZipWriter::new();
        zw.add_file("manifest.json", br#"{"title":"Legacy Bundle","analyses":[{"id":"a1"}]}"#.to_vec()).map_err(|e| format!("zip manifest: {e}"))?;
        zw.add_file("sheets/t1.csv", b"X,Y\n1,5\n2,8\n".to_vec()).map_err(|e| format!("zip csv: {e}"))?;
        zw.add_file("graphs/fig1.json", br#"{"title":"Main Plot","axes":[]}"#.to_vec()).map_err(|e| format!("zip graph: {e}"))?;
        let zip_bytes = zw.finish().map_err(|e| format!("zip finish: {e}"))?;
        let dir = TempDir::try_new("r17-5")?;
        let zip_path = dir.child("bundle.prism");
        fs::write(&zip_path, &zip_bytes).map_err(|e| format!("write temp archive: {e}"))?;

        let mut archive_session = Session::new();
        let archive_out = archive_session
            .execute("table.importPrism", json!({ "path": zip_path.to_str() }))
            .map_err(|e| format!("table.importPrism failed: {e}"))?;
        assert!(archive_out.warnings.iter().any(|w| w.contains("[UnsupportedAnalysis]")));
        assert!(archive_out.warnings.iter().any(|w| w.contains("[UnsupportedGraphOrLayout]")));
        let archive_payload_warnings = archive_out.payload["warnings"].as_array().ok_or("expected structured payload warnings")?;
        assert_eq!(archive_payload_warnings.len(), archive_out.warnings.len());
        Ok(())
    }

    #[test]
    fn engine_table_imports_refuse_pcff_and_external_indexed_archives_and_warn_on_no_n_summary() -> Result<(), String> {
        use curvebook_doc::ErrorCode;
        use curvebook_format::BINARY_PZF_UNSUPPORTED_MESSAGE;

        let dir = TempDir::try_new("r17-5-hardening")?;

        // 1. `table.importPzfx` refuses binary `PCFF` payloads with `ErrorCode::UnsupportedFormat`.
        let pcff_path = dir.child("legacy_binary.pzfx");
        fs::write(&pcff_path, b"PCFF\x00\x01\xFF\xFEbinary").map_err(|e| format!("write pcff fixture: {e}"))?;
        let mut s1 = Session::new();
        let pcff_err = s1.execute("table.importPzfx", json!({ "path": pcff_path.to_str() })).expect_err("binary PCFF .pzfx must be refused");
        assert_eq!(pcff_err.code, ErrorCode::UnsupportedFormat);
        assert!(pcff_err.message().contains(BINARY_PZF_UNSUPPORTED_MESSAGE), "unexpected error: {}", pcff_err.message());

        // 2. `table.importPzfx` maps 2-subcolumn `SD` natively to `MeanSd` (zero warnings) and surfaces
        //    no-N `CV` summary MissingMetadata warnings cleanly.
        let no_n_xml = concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
            "<PrismFile><TableSequence>",
            "<Table ID=\"sd2\" TableType=\"Column\" YFormat=\"SD\">",
            "<YColumn Subcolumns=\"2\"><Title>Group</Title><Subcolumn><d>5.0</d></Subcolumn><Subcolumn><d>0.5</d></Subcolumn></YColumn>",
            "</Table>",
            "<Table ID=\"cv2\" TableType=\"Column\" YFormat=\"CV\">",
            "<YColumn Subcolumns=\"2\"><Title>Group</Title><Subcolumn><d>20.0</d></Subcolumn><Subcolumn><d>10.0</d></Subcolumn></YColumn>",
            "</Table></TableSequence></PrismFile>",
        );
        let mut s2 = Session::new();
        let no_n_out = s2.execute("table.importPzfx", json!({ "xml": no_n_xml })).map_err(|e| format!("no-N import failed: {e}"))?;
        assert!(!no_n_out.warnings.iter().any(|w| w.contains("sd2")), "expected native MeanSd without warnings: {:?}", no_n_out.warnings);
        assert!(no_n_out.warnings.iter().any(|w| w.contains("[MissingMetadata]") && w.contains("cv2")));

        // 3. `table.importPrism` imports valid external ID-indexed `.prism` archives without losing
        //    row 0 of headerless CSVs, and refuses malformed external `document.json` without falling back.
        let mut zw = ZipWriter::new();
        zw.add_file("document.json", br#"{"sheets":{"data":["s1"]},"sheetAttributesMap":{"s1":{"title":"Dose"}}}"#.to_vec())
            .map_err(|e| format!("zip doc: {e}"))?;
        zw.add_file(
            "data/sheets/s1/sheet.json",
            br#"{"title":"Dose","table":{"uid":"t1","format":"xy","dataFormat":"y_sd_n","xDataSet":"ds-x","xDataSetFormat":"y_single","dataSets":["ds-y1"]}}"#.to_vec(),
        )
        .map_err(|e| format!("zip sheet: {e}"))?;
        zw.add_file(
            "data/sets/ds-x.json",
            br#"{"@class":"DataSet","uid":"ds-x","title":"Conc","format":"y_single","replicates":[{"valueType":"real"}]}"#.to_vec(),
        )
        .map_err(|e| format!("zip ds-x: {e}"))?;
        zw.add_file(
            "data/sets/ds-y1.json",
            br#"{"@class":"DataSet","uid":"ds-y1","title":"Response","format":"y_sd_n","replicates":[{"valueType":"real"},{"valueType":"real"},{"valueType":"int"}]}"#.to_vec(),
        )
        .map_err(|e| format!("zip ds-y1: {e}"))?;
        zw.add_file("data/tables/t1/data.csv", b"1.0,10.0,1.0,3\n2.0,20.0,2.0,3\n".to_vec()).map_err(|e| format!("zip csv: {e}"))?;
        let ext_zip_bytes = zw.finish().map_err(|e| format!("zip finish: {e}"))?;
        let ext_path = dir.child("external_indexed.prism");
        fs::write(&ext_path, &ext_zip_bytes).map_err(|e| format!("write ext fixture: {e}"))?;

        let mut s3 = Session::new();
        let ext_out =
            s3.execute("table.importPrism", json!({ "path": ext_path.to_str() })).map_err(|e| format!("external .prism import failed: {e}"))?;
        assert_eq!(ext_out.payload["sheet_count"], json!(1));
        assert_eq!(s3.document().data_sheets.len(), 1);
        assert_eq!(s3.document().data_sheets[0].archetype.row_count(), 2, "headerless row 0 must not be dropped");

        let mut bad_zw = ZipWriter::new();
        bad_zw.add_file("document.json", b"{\"sheets\":{\"data\":[\"s1\"]".to_vec()).map_err(|e| format!("zip bad doc: {e}"))?;
        bad_zw.add_file("data/tables/t1/data.csv", b"1.0,10.0\n2.0,20.0\n".to_vec()).map_err(|e| format!("zip bad csv: {e}"))?;
        let bad_zip_bytes = bad_zw.finish().map_err(|e| format!("zip bad finish: {e}"))?;
        let bad_path = dir.child("external_malformed.prism");
        fs::write(&bad_path, &bad_zip_bytes).map_err(|e| format!("write bad fixture: {e}"))?;

        let mut s4 = Session::new();
        let bad_err =
            s4.execute("table.importPrism", json!({ "path": bad_path.to_str() })).expect_err("malformed external document.json must be refused");
        assert_eq!(bad_err.code, ErrorCode::CorruptData);
        Ok(())
    }

    #[test]
    fn issue_81_imported_rebuilt_graphs_compile_render_and_edit_via_engine() -> Result<(), String> {
        use curvebook_chart::{ScenePrimitive, compile_graph};
        use curvebook_doc::{GraphKind, SheetId};
        use curvebook_format::{REBUILT_GRAPH_WARNING_LABEL, open_project_bytes, save_project_bytes};

        let mut zw = ZipWriter::new();
        let doc_json = json!({
            "formatVersion": "1-6-1",
            "title": "Engine Rebuilt Graphs",
            "sheets": {
                "data": ["s-xy", "s-col", "s-grp", "s-surv", "s-cont", "s-pow", "s-nest", "s-mv"],
                "graphs": ["g-xy", "g-col", "g-grp", "g-surv", "g-cont", "g-pow", "g-nest", "g-mv"]
            },
            "sheetAttributesMap": {
                "g-xy": { "title": "XY Dose Curve" },
                "g-col": { "title": "Column Summary" },
                "g-grp": { "title": "Grouped Means" },
                "g-surv": { "title": "Survival Curve" },
                "g-cont": { "title": "Contingency Bars" },
                "g-pow": { "title": "Composition Donut" },
                "g-nest": { "title": "Nested Groups" },
                "g-mv": { "title": "Multivariate Plot" }
            }
        });
        zw.add_file("document.json", serde_json::to_vec(&doc_json).map_err(|e| format!("{e}"))?).map_err(|e| format!("{e}"))?;

        let entries: Vec<(&str, Vec<u8>)> = vec![
            (
                "data/sheets/s-xy/sheet.json",
                br#"{"table":{"uid":"t-xy","format":"xy","dataFormat":"y_single","xDataSet":"dx-xy","dataSets":["dy-xy"]}}"#.to_vec(),
            ),
            ("data/sets/dx-xy.json", br#"{"title":"Dose","replicates":[{"valueType":"real"}]}"#.to_vec()),
            ("data/sets/dy-xy.json", br#"{"title":"Resp","replicates":[{"valueType":"real"}]}"#.to_vec()),
            ("data/tables/t-xy/data.csv", b"1,10\n2,20\n4,35\n".to_vec()),
            (
                "data/sheets/s-col/sheet.json",
                br#"{"table":{"uid":"t-col","format":"column","dataFormat":"y_single","dataSets":["dy-c1","dy-c2"]}}"#.to_vec(),
            ),
            ("data/sets/dy-c1.json", br#"{"title":"Ctrl","replicates":[{"valueType":"real"}]}"#.to_vec()),
            ("data/sets/dy-c2.json", br#"{"title":"Drug","replicates":[{"valueType":"real"}]}"#.to_vec()),
            ("data/tables/t-col/data.csv", b"4,8\n5,9\n6,10\n".to_vec()),
            (
                "data/sheets/s-grp/sheet.json",
                br#"{"table":{"uid":"t-grp","format":"grouped","dataFormat":"y_replicates","replicatesCount":2,"rowTitlesDataSet":"rt-g","dataSets":["dy-g1"]}}"#.to_vec(),
            ),
            ("data/sets/rt-g.json", br#"{"title":"Time","replicates":[{"valueType":"string"}]}"#.to_vec()),
            ("data/sets/dy-g1.json", br#"{"title":"Arm","replicates":[{"valueType":"real"},{"valueType":"real"}]}"#.to_vec()),
            ("data/tables/t-grp/data.csv", b"T1,5,6\nT2,11,13\n".to_vec()),
            (
                "data/sheets/s-surv/sheet.json",
                br#"{"table":{"uid":"t-surv","format":"survival","dataFormat":"y_single","xDataSet":"dx-s","dataSets":["dy-s1"]}}"#.to_vec(),
            ),
            ("data/sets/dx-s.json", br#"{"title":"Days","replicates":[{"valueType":"real"}]}"#.to_vec()),
            ("data/sets/dy-s1.json", br#"{"title":"Cohort","replicates":[{"valueType":"int"}]}"#.to_vec()),
            ("data/tables/t-surv/data.csv", b"5,1\n10,1\n15,0\n".to_vec()),
            (
                "data/sheets/s-cont/sheet.json",
                br#"{"table":{"uid":"t-cont","format":"contingency","dataFormat":"y_single","rowTitlesDataSet":"rt-k","dataSets":["dy-k1","dy-k2"]}}"#.to_vec(),
            ),
            ("data/sets/rt-k.json", br#"{"title":"Outcome","replicates":[{"valueType":"string"}]}"#.to_vec()),
            ("data/sets/dy-k1.json", br#"{"title":"Yes","replicates":[{"valueType":"int"}]}"#.to_vec()),
            ("data/sets/dy-k2.json", br#"{"title":"No","replicates":[{"valueType":"int"}]}"#.to_vec()),
            ("data/tables/t-cont/data.csv", b"A,12,4\nB,5,15\n".to_vec()),
            (
                "data/sheets/s-pow/sheet.json",
                br#"{"table":{"uid":"t-pow","format":"parts_of_whole","dataFormat":"y_single","rowTitlesDataSet":"rt-p","dataSets":["dy-p1"]}}"#.to_vec(),
            ),
            ("data/sets/rt-p.json", br#"{"title":"Part","replicates":[{"valueType":"string"}]}"#.to_vec()),
            ("data/sets/dy-p1.json", br#"{"title":"Share","replicates":[{"valueType":"real"}]}"#.to_vec()),
            ("data/tables/t-pow/data.csv", b"X,40\nY,60\n".to_vec()),
            (
                "data/sheets/s-nest/sheet.json",
                br#"{"table":{"uid":"t-nest","format":"nested","dataFormat":"y_replicates","replicatesCount":2,"dataSets":["dy-n1"]}}"#.to_vec(),
            ),
            ("data/sets/dy-n1.json", br#"{"title":"Nest","replicates":[{"valueType":"real"},{"valueType":"real"}]}"#.to_vec()),
            ("data/tables/t-nest/data.csv", b"2,3\n4,5\n".to_vec()),
            (
                "data/sheets/s-mv/sheet.json",
                br#"{"table":{"uid":"t-mv","format":"multivariable","dataFormat":"y_single","dataSets":["dy-mv1","dy-mv2"]}}"#.to_vec(),
            ),
            ("data/sets/dy-mv1.json", br#"{"title":"V1","replicates":[{"valueType":"real"}]}"#.to_vec()),
            ("data/sets/dy-mv2.json", br#"{"title":"V2","replicates":[{"valueType":"real"}]}"#.to_vec()),
            ("data/tables/t-mv/data.csv", b"1,2\n3,6\n5,9\n".to_vec()),
            ("graphs/g-xy/sheet.json", br#"{"uid":"g-xy","inputDataSets":["dy-xy"],"floatingNotes":["n-1"]}"#.to_vec()),
            ("graphs/g-xy/floating_notes/n-1.json", br#"{"uid":"n-1","position":"-1;-1","text":"Rebuilt annotation text"}"#.to_vec()),
            ("graphs/g-xy/data.bin", b"PCFFGRA4opaque".to_vec()),
            ("graphs/g-col/sheet.json", br#"{"uid":"g-col","inputDataSets":["dy-c1","dy-c2"]}"#.to_vec()),
            ("graphs/g-grp/sheet.json", br#"{"uid":"g-grp","inputDataSets":["dy-g1"]}"#.to_vec()),
            ("graphs/g-surv/sheet.json", br#"{"uid":"g-surv","inputDataSets":["dy-s1"]}"#.to_vec()),
            ("graphs/g-cont/sheet.json", br#"{"uid":"g-cont","inputDataSets":["dy-k1","dy-k2"]}"#.to_vec()),
            ("graphs/g-pow/sheet.json", br#"{"uid":"g-pow","inputDataSets":["dy-p1"]}"#.to_vec()),
            ("graphs/g-nest/sheet.json", br#"{"uid":"g-nest","inputDataSets":["dy-n1"]}"#.to_vec()),
            ("graphs/g-mv/sheet.json", br#"{"uid":"g-mv","inputDataSets":["dy-mv1","dy-mv2"]}"#.to_vec()),
        ];
        for (path, data) in entries {
            zw.add_file(path, data).map_err(|e| format!("{e}"))?;
        }
        let archive_bytes = zw.finish().map_err(|e| format!("{e}"))?;
        let dir = TempDir::try_new("issue-81-engine")?;
        let archive_path = dir.child("rebuilt_graphs.prism");
        fs::write(&archive_path, &archive_bytes).map_err(|e| format!("{e}"))?;

        let mut session = Session::new();
        let import_out = session.execute("table.importPrism", json!({ "path": archive_path.to_str() })).map_err(|e| format!("{e}"))?;
        assert!(
            import_out.warnings.iter().any(|w| w.contains("[UnsupportedGraphOrLayout]") && w.contains(REBUILT_GRAPH_WARNING_LABEL)),
            "expected rebuilt graph warning label in engine output: {:?}",
            import_out.warnings
        );

        session.recalculate_all().map_err(|e| format!("recalculate_all failed: {e}"))?;
        assert_eq!(session.document().graph_sheets.len(), 8);

        // Every rebuilt graph across all 8 archetypes must compile cleanly into a non-empty ChartScene.
        for gs in &session.document().graph_sheets {
            assert!(gs.initialized);
            let scene = compile_graph(gs, session.document()).map_err(|e| format!("compile_graph({}) failed: {e}", gs.id))?;
            assert!(!scene.primitives.is_empty(), "compiled scene for {} was empty", gs.id);
            if gs.id == SheetId::new("g-xy") {
                let has_note_text = scene.primitives.iter().any(|p| match p {
                    ScenePrimitive::Text(t) => t.rich.plain_text().contains("Rebuilt annotation text"),
                    _ => false,
                });
                assert!(has_note_text, "expected imported floatingNote text in compiled g-xy scene");
            }
        }

        // Rebuilt graphs are standard editable CurveBook sheets (e.g., graph.setAxes).
        session
            .execute(
                "graph.setAxes",
                json!({
                    "sheet_id": "g-xy",
                    "x_axis": { "title": "Edited Dose (nM)" },
                    "y_axis": { "title": "Edited Response (%)" }
                }),
            )
            .map_err(|e| format!("graph.setAxes failed on rebuilt graph: {e}"))?;
        let g_xy = session.document().graph_sheet(&SheetId::new("g-xy")).ok_or("missing g-xy")?;
        assert_eq!(g_xy.spec.kind, GraphKind::Xy);
        assert_eq!(g_xy.spec.x_axis.title, "Edited Dose (nM)");
        assert_eq!(g_xy.spec.y_axis.title, "Edited Response (%)");

        let saved = save_project_bytes(session.document()).map_err(|e| format!("save failed: {e}"))?;
        let reopened = open_project_bytes(&saved).map_err(|e| format!("open failed: {e}"))?;
        assert_eq!(reopened.graph_sheets, session.document().graph_sheets);
        Ok(())
    }
}

mod plate_map_and_stacked_import {
    use crate::common::{assert_err_code, ds, encode_base64, info, ok_cmd, rs, scalar_ds};
    use curvebook_doc::{CellCoord, CellValue, ErrorCode, PlateGeometry, PlateWellRole, ResultStatus, SheetId, TableArchetype};
    use curvebook_engine::Session;
    use curvebook_engine::methods_report::{ReportFormat, generate_methods_report};
    use curvebook_format::zip::ZipWriter;
    use curvebook_format::{PlateMapFile, open_project_bytes, save_project_bytes, serialize_cbplate_json, validate_project_document};
    use serde_json::{Value, json};
    use std::error::Error;
    use std::fmt::Write as _;

    type TestResult = Result<(), Box<dyn Error>>;

    #[derive(Clone)]
    enum XlsxCell {
        Empty,
        Str(String),
        Num(f64),
    }

    fn col_letters(mut col_zero: usize) -> String {
        let mut chars = Vec::new();
        loop {
            chars.push(char::from(b'A' + (col_zero % 26) as u8));
            if col_zero < 26 {
                break;
            }
            col_zero = col_zero / 26 - 1;
        }
        chars.into_iter().rev().collect()
    }

    fn xml_escape(raw: &str) -> String {
        raw.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
    }

    fn build_single_sheet_xlsx(sheet_name: &str, rows: &[Vec<XlsxCell>], merges: &[&str]) -> Result<Vec<u8>, Box<dyn Error>> {
        let wb = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="{}" sheetId="1" r:id="rId1"/></sheets></workbook>"#,
            xml_escape(sheet_name)
        );
        let rels = r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#;
        let mut ws = String::from(
            r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>"#,
        );
        for (r_idx, row) in rows.iter().enumerate() {
            let r_num = r_idx + 1;
            let _ = write!(ws, r#"<row r="{r_num}">"#);
            for (c_idx, cell) in row.iter().enumerate() {
                let cell_ref = format!("{}{r_num}", col_letters(c_idx));
                match cell {
                    XlsxCell::Empty => {}
                    XlsxCell::Str(t) => {
                        let _ = write!(ws, r#"<c r="{cell_ref}" t="inlineStr"><is><t>{}</t></is></c>"#, xml_escape(t));
                    }
                    XlsxCell::Num(v) => {
                        let _ = write!(ws, r#"<c r="{cell_ref}"><v>{v}</v></c>"#);
                    }
                }
            }
            ws.push_str("</row>");
        }
        ws.push_str("</sheetData>");
        if !merges.is_empty() {
            let _ = write!(ws, r#"<mergeCells count="{}">"#, merges.len());
            for m in merges {
                let _ = write!(ws, r#"<mergeCell ref="{m}"/>"#);
            }
            ws.push_str("</mergeCells>");
        }
        ws.push_str("</worksheet>");
        let mut zw = ZipWriter::new();
        zw.add_file("xl/workbook.xml", wb.into_bytes())?;
        zw.add_file("xl/_rels/workbook.xml.rels", rels.as_bytes().to_vec())?;
        zw.add_file("xl/worksheets/sheet1.xml", ws.into_bytes())?;
        Ok(zw.finish()?)
    }

    fn well_label_96(idx: usize) -> String {
        format!("{}{:02}", char::from(b'A' + (idx / 12) as u8), (idx % 12) + 1)
    }

    fn build_synthetic_stacked_kinetic_xlsx() -> Result<Vec<u8>, Box<dyn Error>> {
        let mut rows: Vec<Vec<XlsxCell>> = vec![
            vec![XlsxCell::Str("Protocol: Dual-Channel Kinetic Screen".into())],
            vec![XlsxCell::Str("Temperature: 37.0".into())],
            vec![XlsxCell::Str("Equilibrated 10 min before kinetic read.".into())],
        ];
        let mut header = vec![XlsxCell::Str("Channel".into()), XlsxCell::Str("Time (s)".into())];
        header.extend((0..96).map(|i| XlsxCell::Str(well_label_96(i))));
        rows.push(header);

        let well_y_a = |idx: usize| -> f64 {
            match idx {
                0..=3 => 8.0,
                4..=7 => -2.0,
                8..=11 => 5.0,
                80..=82 => 6.0,
                83 => 6.2,
                84..=87 => 0.5,
                88..=91 => 10.0,
                _ => 0.0,
            }
        };
        let times = [0.0, 10.0, 20.0, 30.0, 40.0, 50.0, 60.0];
        let push_block = |rows: &mut Vec<Vec<XlsxCell>>, ch: &str, scale: f64, off: f64| {
            for &t in &times {
                let mut r = Vec::with_capacity(98);
                r.push(XlsxCell::Str(ch.into()));
                r.push(XlsxCell::Num(t));
                r.extend((0..96).map(|i| XlsxCell::Num(well_y_a(i) * scale + off)));
                rows.push(r);
            }
        };
        push_block(&mut rows, "Channel A", 1.0, 0.0);
        rows.push(Vec::new());
        push_block(&mut rows, "Channel B", 0.5, 1.0);
        build_single_sheet_xlsx("KineticRead", &rows, &[])
    }

    fn build_synthetic_merged_layout_xlsx() -> Result<Vec<u8>, Box<dyn Error>> {
        let mut rows = vec![vec![XlsxCell::Empty; 13]; 11];
        let set = |rows: &mut [Vec<XlsxCell>], r: usize, c: usize, cell: XlsxCell| {
            if let Some(slot) = rows.get_mut(r).and_then(|row| row.get_mut(c)) {
                *slot = cell;
            }
        };
        set(&mut rows, 0, 0, XlsxCell::Str("Plate Layout Map".into()));
        for col in 1..=12 {
            set(&mut rows, 2, col, XlsxCell::Num(col as f64));
        }
        for pr in 0..8 {
            set(&mut rows, 3 + pr, 0, XlsxCell::Str(char::from(b'A' + (pr as u8)).to_string()));
        }
        for (r, c, label) in
            [(3, 1, "Compound 1"), (3, 5, "Compound 2"), (3, 9, "Compound 3"), (9, 9, "Compound 4"), (10, 1, "Buffer"), (10, 5, "Reference")]
        {
            set(&mut rows, r, c, XlsxCell::Str(label.into()));
        }
        build_single_sheet_xlsx("PlateLayout", &rows, &["B4:E4", "F4:I4", "J4:M4", "J10:M10", "B11:E11", "F11:I11"])
    }

    fn find_well_coord(payload: &Value, well: &str) -> Result<CellCoord, Box<dyn Error>> {
        let entries = payload.get("well_cell_map").and_then(Value::as_array).ok_or("missing well_cell_map")?;
        for e in entries {
            if e.get("well").and_then(Value::as_str) == Some(well) {
                let u = |k| e.get(k).and_then(Value::as_u64).ok_or(k).map(|v| v as usize);
                return Ok(CellCoord::new(u("row")?, u("col")?, u("subcol")?));
            }
        }
        Err(format!("well `{well}` not found").into())
    }

    fn imported_ids(payload: &Value) -> Result<Vec<String>, Box<dyn Error>> {
        Ok(payload
            .get("imported_sheet_ids")
            .and_then(Value::as_array)
            .ok_or("missing imported_sheet_ids")?
            .iter()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect())
    }

    fn verify_slice1_snapshot_and_v8(session: &mut Session, ch_a_id: &str, a01: CellCoord, g12: CellCoord) -> TestResult {
        ok_cmd(session, "table.setCell", json!({ "sheet_id": ch_a_id, "row": 3, "col": 0, "subcol": 0, "value": 28.0 }));
        let TableArchetype::MultipleVariables(mv) = &rs(session, "auc-ch-a").analyzable_data.as_ref().ok_or("auc analyzable_data")?.archetype else {
            return Err("expected MV analyzable_data".into());
        };
        let net = mv
            .variables
            .iter()
            .find(|v| v.title == "Net Area")
            .and_then(|v| v.cells.first())
            .and_then(|c| c.active_number())
            .ok_or("A01 Net Area")?;
        assert!((net - 520.0).abs() < 1e-9, "recomputed A01 AUC={net}");
        assert_eq!(ds(session, "screen-col").cell(a01).and_then(|c| c.active_number()), Some(320.0));

        ok_cmd(session, "table.paste", json!({ "sheet_id": "screen-col", "text": "999", "mode": "insert_rows", "start_row": 0, "start_col": 0 }));
        let (g12_s, a01_s) = (CellCoord::new(g12.row + 1, g12.col, g12.subcol), CellCoord::new(a01.row + 1, a01.col, a01.subcol));
        assert_eq!(
            (ds(session, "screen-col").plate_well_origin(g12_s), ds(session, "screen-col").plate_well_origin(a01_s)),
            (Some("G12"), Some("A01"))
        );

        ok_cmd(
            session,
            "table.excludeCellsWithReason",
            json!({ "sheet_id": "screen-col", "row": g12_s.row, "col": g12_s.col, "subcol": g12_s.subcol, "reason_tag": "qc_bubble", "note": "Air bubble observed in well G12" }),
        );
        assert_eq!(ds(session, "screen-col").plate_well_origin(g12_s), Some("G12"));

        ok_cmd(
            session,
            "table.setCell",
            json!({ "sheet_id": "screen-col", "row": a01_s.row, "col": a01_s.col, "subcol": a01_s.subcol, "value": 123.45 }),
        );
        assert_eq!(ds(session, "screen-col").plate_well_origin(a01_s), None);
        assert!(session.undo()? && ds(session, "screen-col").plate_well_origin(a01_s) == Some("A01"));
        assert!(session.redo()? && ds(session, "screen-col").plate_well_origin(a01_s).is_none());

        let reopened = open_project_bytes(&save_project_bytes(session.document())?)?;
        validate_project_document(&reopened)?;
        assert_eq!(reopened.schema_version, curvebook_doc::CURRENT_SCHEMA_VERSION);
        let r_scr = reopened.data_sheet(&SheetId::new("screen-col")).ok_or("reopened screen-col")?;
        assert_eq!((r_scr.plate_well_origin(g12_s), r_scr.plate_well_origin(a01_s)), (Some("G12"), None));
        assert!(r_scr.cell(g12_s).is_some_and(|c| c.excluded));
        Ok(())
    }

    #[test]
    fn slice1_gate_stacked_xlsx_auc_layout_plate_map_normalize_anova_and_v8_lifecycle() -> TestResult {
        let mut session = Session::new();
        let imp = ok_cmd(
            &mut session,
            "table.importXlsx",
            json!({ "bytes_base64": encode_base64(&build_synthetic_stacked_kinetic_xlsx()?), "skip_rows": 3, "split_by_column": 0, "extract_preamble_info": true }),
        );
        let kinetic_ids = imported_ids(&imp.payload)?;
        assert_eq!(kinetic_ids.len(), 2);
        let info_s = info(&session, imp.payload.get("info_sheet_id").and_then(Value::as_str).ok_or("info_sheet_id")?);
        assert!(
            info_s.linked_data_sheets.len() == 2
                && info_s.get_constant("Protocol").is_some()
                && info_s.get_constant("Temperature").is_some()
                && info_s.notes_markdown.contains("Equilibrated")
        );
        let ch_a = kinetic_ids.first().ok_or("ch A")?.clone();

        let auc = ok_cmd(
            &mut session,
            "analysis.run",
            json!({ "source_sheet_id": ch_a, "sheet_id": "auc-ch-a", "kind": "auc", "baseline": 0.0, "x_min": 10.0, "x_max": 50.0 }),
        );
        assert!(auc.mutated && rs(&session, "auc-ch-a").status == ResultStatus::UpToDate && rs(&session, "auc-ch-a").analyzable_data.is_some());

        let plain = generate_methods_report(session.document(), &SheetId::new("auc-ch-a"), ReportFormat::PlainText)?;
        assert!(plain.contains("Yeh & Kwan") && plain.contains("Bailer (1988)"));
        for fmt in [ReportFormat::Markdown, ReportFormat::Latex] {
            let r = generate_methods_report(session.document(), &SheetId::new("auc-ch-a"), fmt)?;
            assert!(r.contains("Yeh") && r.contains("Kwan") && r.contains("Bailer"));
        }
        ok_cmd(&mut session, "analysis.updateParams", json!({ "sheet_id": "auc-ch-a", "baseline": "first_point", "x_min": null }));
        ok_cmd(
            &mut session,
            "analysis.updateParams",
            json!({ "sheet_id": "auc-ch-a", "baseline": { "mode": "fixed", "value": 0.0 }, "x_min": 10.0, "x_max": 50.0 }),
        );

        let imp_lay = ok_cmd(
            &mut session,
            "table.importXlsx",
            json!({ "bytes_base64": encode_base64(&build_synthetic_merged_layout_xlsx()?), "merge": true, "has_header": false, "cell_range": "B4:M11", "fill_merged_cells": true }),
        );
        let layout_ids = imported_ids(&imp_lay.payload)?;
        assert_eq!(layout_ids.len(), 1);
        let layout_id = layout_ids.first().ok_or("layout_id")?.clone();
        assert_eq!((ds(&session, &layout_id).archetype.row_count(), ds(&session, &layout_id).archetype.column_count()), (8, 12));

        // Stale-result freshness guard: Dirty ResultSheet refused with ErrorCode::Conflict.
        let mut stale_doc = session.document().clone();
        if let Some(r) = stale_doc.result_sheet_mut(&SheetId::new("auc-ch-a")) {
            r.status = ResultStatus::Dirty;
        }
        assert_err_code(
            &mut Session::from_document(stale_doc),
            "table.importPlateMap",
            json!({ "sheet_id": "screen-stale", "title": "Stale Attempt", "source": { "sheet_id": "auc-ch-a", "value_column": "Net Area" }, "layout_sheet_id": layout_id, "blank_labels": ["Buffer"], "positive_control_labels": ["Reference"], "target_kind": "Column" }),
            ErrorCode::Conflict,
        );

        let plate = ok_cmd(
            &mut session,
            "table.importPlateMap",
            json!({ "sheet_id": "screen-col", "title": "Screen AUC", "source": { "sheet_id": "auc-ch-a", "value_column": "Net Area" }, "layout_sheet_id": layout_id, "blank_labels": ["Buffer"], "positive_control_labels": ["Reference"], "target_kind": "Column", "subtract_blank_mean": false }),
        );
        let scr = ds(&session, "screen-col");
        let TableArchetype::Column(col_tbl) = &scr.archetype else { return Err("expected Column".into()) };
        for (title, exp) in [
            ("Compound 1", vec![320.0; 4]),
            ("Compound 2", vec![-80.0; 4]),
            ("Compound 3", vec![200.0; 4]),
            ("Compound 4", vec![240.0, 240.0, 240.0, 248.0]),
            ("Positive Control", vec![400.0; 4]),
            ("Blank", vec![20.0; 4]),
        ] {
            let got: Vec<f64> = col_tbl
                .data_sets
                .iter()
                .find(|d| d.title == title)
                .ok_or(title)?
                .cells
                .iter()
                .filter_map(|r| r.first().and_then(|c| c.active_number()))
                .collect();
            assert_eq!(got, exp, "{title}");
        }
        assert!(scr.floating_notes.iter().any(|n| n.body_markdown.contains("auc-ch-a") && n.body_markdown.contains("Net Area")));
        let (g12, a01) = (find_well_coord(&plate.payload, "G12")?, find_well_coord(&plate.payload, "A01")?);
        assert_eq!(
            (scr.plate_well_origin(g12), scr.cell(g12).and_then(|c| c.active_number()), scr.plate_well_origin(a01)),
            (Some("G12"), Some(248.0), Some("A01"))
        );

        ok_cmd(
            &mut session,
            "analysis.run",
            json!({ "source_sheet_id": "screen-col", "sheet_id": "norm-screen", "kind": "normalize", "zero_anchor": "ColumnMin", "hundred_anchor": "ColumnMax", "per_data_set": false }),
        );
        ok_cmd(
            &mut session,
            "analysis.run",
            json!({ "source_sheet_id": "screen-col", "sheet_id": "anova-screen", "kind": "ordinary_one_way_anova", "selected_data_sets": [0, 1, 2, 3, 4, 5], "multiplicity": "dunnett", "control_column": 5 }),
        );
        assert_eq!(
            (rs(&session, "norm-screen").status.clone(), rs(&session, "anova-screen").status.clone()),
            (ResultStatus::UpToDate, ResultStatus::UpToDate)
        );
        verify_slice1_snapshot_and_v8(&mut session, &ch_a, a01, g12)
    }

    fn hill_4pl(log_x: f64, bottom: f64, top: f64, log_ec50: f64, hill: f64) -> f64 {
        bottom + (top - bottom) / (1.0 + 10.0_f64.powf((log_ec50 - log_x) * hill))
    }

    struct Slice2Fixture {
        label_grid: Vec<Vec<Option<String>>>,
        x_grid: Vec<Vec<Option<f64>>>,
        csv: String,
    }

    fn build_slice2_shifted_ladder_fixture() -> Slice2Fixture {
        let (mut label_grid, mut x_grid, mut sig) = (vec![vec![None; 12]; 8], vec![vec![None; 12]; 8], vec![0.0_f64; 96]);
        let mut put = |r: usize, c: usize, lbl: &str, x: Option<f64>, val: f64| {
            if let Some(s) = label_grid.get_mut(r).and_then(|row| row.get_mut(c)) {
                *s = Some(lbl.into());
            }
            if let Some(s) = x_grid.get_mut(r).and_then(|row| row.get_mut(c)) {
                *s = x;
            }
            if let Some(s) = sig.get_mut(r * 12 + c) {
                *s = val;
            }
        };
        for r in 0..8 {
            let lx = -6.0 - (r as f64);
            let y = hill_4pl(lx, 10.0, 110.0, -9.0, 1.0);
            for c in 0..3 {
                put(r, c, "Agonist A", Some(lx), y);
            }
        }
        for r in 0..7 {
            let lx = -7.0 - (r as f64);
            let y = hill_4pl(lx, 10.0, 90.0, -10.2, 1.0);
            for c in 3..6 {
                put(r, c, "Agonist B", Some(lx), y);
            }
        }
        put(6, 11, "Agonist A", Some(-12.0), 5000.0);
        for c in 9..12 {
            put(7, c, "Buffer", None, 0.0);
        }

        let mut csv =
            String::from("Assay: Shifted-Ladder Kinetic CRC,,,,,\nTemperature: 25.5,,,,,\nPlate equilibrated prior to read,,,,,\nChannel,Time");
        for idx in 0..96 {
            let _ = write!(csv, ",{}", well_label_96(idx));
        }
        csv.push('\n');
        for (ch, scale, off) in [("Em460", 1.0, 20.0), ("Em530", 0.5, 5.0)] {
            for t in [0.0, 15.0, 30.0, 45.0, 60.0, 75.0, 90.0] {
                let _ = write!(csv, "{ch},{t}");
                for &d in &sig {
                    let _ = write!(csv, ",{:.6}", off + scale * d);
                }
                csv.push('\n');
            }
            csv.push('\n');
        }
        Slice2Fixture { label_grid, x_grid, csv }
    }

    fn map_exclude_g12_and_verify_4pl_log_ec50(session: &mut Session, f: &Slice2Fixture, plate_id: &str, fit_id: &str, src: Value) -> TestResult {
        let plate = ok_cmd(
            session,
            "table.importPlateMap",
            json!({ "sheet_id": plate_id, "title": plate_id, "source": src, "label_grid": f.label_grid, "x_grid": f.x_grid, "blank_labels": ["Buffer"], "x_title": "Log[Agonist] (M)", "target_kind": "Xy" }),
        );
        let g12 = find_well_coord(&plate.payload, "G12")?;
        assert_eq!(ds(session, plate_id).plate_well_origin(g12), Some("G12"));
        ok_cmd(
            session,
            "table.excludeCellsWithReason",
            json!({ "sheet_id": plate_id, "row": g12.row, "col": g12.col, "subcol": g12.subcol, "reason_tag": "pipetting_outlier", "note": "Anomalous spike in well G12" }),
        );
        assert_eq!(ds(session, plate_id).plate_well_origin(g12), Some("G12"));
        ok_cmd(session, "fit.run", json!({ "source_sheet_id": plate_id, "sheet_id": fit_id, "kind": "log_agonist_vs_response_4pl" }));
        assert_eq!(rs(session, fit_id).status, ResultStatus::UpToDate);
        assert!((scalar_ds(session, fit_id, "LogEC50", Some(0)).ok_or("A LogEC50")? - (-9.0)).abs() < 1e-3);
        assert!((scalar_ds(session, fit_id, "LogEC50", Some(1)).ok_or("B LogEC50")? - (-10.2)).abs() < 1e-3);
        Ok(())
    }

    #[test]
    fn slice2_gate_stacked_csv_remove_baseline_auc_and_x_window_mean_shifted_ladder_4pl() -> TestResult {
        let f = build_slice2_shifted_ladder_fixture();
        let mut session = Session::new();
        for bad in [
            json!({ "csv": f.csv, "filter": { "row_start": 3, "row_match": { "column": 0, "equals": "Em460" } }, "split_by_column": 0 }),
            json!({ "csv": f.csv, "filter": { "row_start": 3 }, "split_by_column": 0, "link": true }),
        ] {
            assert_err_code(&mut session, "table.importCsv", bad, ErrorCode::BadInput);
        }

        let imp = ok_cmd(
            &mut session,
            "table.importCsv",
            json!({ "sheet_id": "kin", "title": "Kinetic CRC", "csv": f.csv, "archetype": "xy", "filter": { "row_start": 3 }, "split_by_column": 0, "extract_preamble_info": true }),
        );
        let csv_ids = imported_ids(&imp.payload)?;
        assert!(csv_ids.len() == 2 && imp.payload.get("info_sheet_id").and_then(Value::as_str).is_some());
        let em460 = csv_ids.first().ok_or("Em460")?.clone();
        assert_err_code(
            &mut session,
            "table.importCsv",
            json!({ "sheet_id": em460, "csv": f.csv, "filter": { "row_start": 3 }, "split_by_column": 0 }),
            ErrorCode::BadInput,
        );

        ok_cmd(
            &mut session,
            "analysis.run",
            json!({ "source_sheet_id": em460, "sheet_id": "delta-em460", "kind": "remove_baseline", "baseline_columns": [93, 94, 95], "operation": "difference" }),
        );
        ok_cmd(
            &mut session,
            "analysis.run",
            json!({ "source_sheet_id": "delta-em460", "sheet_id": "auc-em460", "kind": "auc", "baseline": 0.0, "x_min": 15.0, "x_max": 75.0 }),
        );
        assert_eq!(
            (rs(&session, "delta-em460").status.clone(), rs(&session, "auc-em460").status.clone()),
            (ResultStatus::UpToDate, ResultStatus::UpToDate)
        );

        map_exclude_g12_and_verify_4pl_log_ec50(
            &mut session,
            &f,
            "crc-auc",
            "fit-crc-auc",
            json!({ "sheet_id": "auc-em460", "value_column": "Net Area" }),
        )?;
        map_exclude_g12_and_verify_4pl_log_ec50(
            &mut session,
            &f,
            "crc-win",
            "fit-crc-win",
            json!({ "sheet_id": "delta-em460", "reducer": { "x_window_mean": { "x_min": 15.0, "x_max": 75.0 } } }),
        )?;
        for (sid, red) in [("red-min", json!("min")), ("red-max", json!("max")), ("red-row", json!({ "row_index": 2 }))] {
            assert!(ok_cmd(&mut session, "table.importPlateMap", json!({ "sheet_id": sid, "source": { "sheet_id": "delta-em460", "reducer": red }, "label_grid": f.label_grid, "x_grid": f.x_grid, "blank_labels": ["Buffer"], "target_kind": "Column" })).mutated);
        }
        Ok(())
    }

    #[test]
    fn plate_map_cbplate_v1_forward_refusal_legacy_replicate_default_and_csv_new_sheet_filter() -> TestResult {
        let mut session = Session::new();
        let mut wells = vec![PlateWellRole::Excluded; 96];
        for (idx, rep) in [(0, 0), (1, 1)] {
            if let Some(w) = wells.get_mut(idx) {
                *w = PlateWellRole::Treatment { group_name: "Drug".into(), dilution_x: -6.0, replicate: rep };
            }
        }
        let cbplate_json = serialize_cbplate_json(&PlateMapFile::new("V1 Plate", PlateGeometry::Wells96, "Log[M]", wells)?, false)?;
        let mut values = vec![None; 96];
        for (idx, val) in [(0, 42.0), (1, 48.0)] {
            if let Some(v) = values.get_mut(idx) {
                *v = Some(val);
            }
        }
        let cbplate_obj: Value = serde_json::from_str(&cbplate_json)?;
        assert!(
            ok_cmd(
                &mut session,
                "table.importPlateMap",
                json!({ "sheet_id": "cbplate-str", "values": values, "template": cbplate_json, "target_kind": "Column" })
            )
            .mutated
        );
        assert!(
            ok_cmd(
                &mut session,
                "table.importPlateMap",
                json!({ "sheet_id": "cbplate-obj", "values": values, "template": cbplate_obj, "target_kind": "Column" })
            )
            .mutated
        );

        let mut v2_obj: Value = serde_json::from_str(&cbplate_json)?;
        if let Some(m) = v2_obj.as_object_mut() {
            m.insert("format_version".into(), json!(2));
        }
        assert!(
            session
                .execute(
                    "table.importPlateMap",
                    json!({ "sheet_id": "cbplate-v2", "values": values, "template": serde_json::to_string(&v2_obj)?, "target_kind": "Column" })
                )
                .is_err()
        );

        let mut legacy_roles = vec![json!("excluded"); 96];
        if let Some(r0) = legacy_roles.first_mut() {
            *r0 = json!({ "role": "treatment", "group_name": "ArmA", "dilution_x": 1.0 });
        }
        ok_cmd(
            &mut session,
            "table.importPlateMap",
            json!({ "sheet_id": "legacy-mv", "geometry": 96, "values": values, "roles": legacy_roles, "target_kind": "MultipleVariables" }),
        );
        let TableArchetype::MultipleVariables(mv) = &ds(&session, "legacy-mv").archetype else { return Err("expected MV".into()) };
        assert_eq!(
            mv.variables.iter().find(|v| v.title == "Replicate").and_then(|v| v.cells.first()).map(|c| &c.value),
            Some(&CellValue::Number(1.0))
        );

        let csv_text = "Meta: Test\nChannel,Time,Signal\nCh1,0,10\nCh2,0,99\nCh1,10,20\nCh1,20,30\nCh1,30,40\n";
        let csv_out = ok_cmd(
            &mut session,
            "table.importCsv",
            json!({ "sheet_id": "filtered-new", "csv": csv_text, "archetype": "xy", "filter": { "row_start": 1, "row_match": { "column": 0, "equals": "Ch1", "drop_column": true }, "decimate_every_k": 2 } }),
        );
        assert_eq!(csv_out.payload["sheet_id"], "filtered-new");
        let TableArchetype::Xy(xy) = &ds(&session, "filtered-new").archetype else { return Err("expected XY".into()) };
        assert_eq!((xy.row_count(), xy.x_value_at(0), xy.x_value_at(1)), (2, Some(0.0), Some(20.0)));
        assert_eq!(xy.data_sets.first().and_then(|d| d.cells.first()).and_then(|r| r.first()).and_then(|c| c.active_number()), Some(10.0));
        assert_eq!(xy.data_sets.first().and_then(|d| d.cells.get(1)).and_then(|r| r.first()).and_then(|c| c.active_number()), Some(30.0));
        Ok(())
    }
}

mod plate_map_and_csv_import_guards {
    use crate::common::{assert_bad_input, assert_bad_inputs, ok_payload as ok_cmd, session_with, xy_sheet};
    use curvebook_doc::SheetId;
    use curvebook_engine::Session;
    use serde_json::{Value, json};
    use std::error::Error;

    type TestResult = Result<(), Box<dyn Error>>;

    #[test]
    fn audit_57_import_plate_map_rejects_ragged_and_wrong_row_count_grids() -> TestResult {
        let mut session = Session::new();
        let roles96: Vec<Value> = (0..96)
            .map(|i| {
                if i < 4 {
                    json!("Blank")
                } else {
                    json!({ "role": "treatment", "group_name": format!("G{}", i / 12), "dilution_x": (i % 12 + 1) as f64, "replicate": 1 })
                }
            })
            .collect();

        let mut ragged: Vec<Vec<Option<f64>>> = vec![vec![Some(1.0); 12]; 8];
        ragged[3].pop();
        ragged[7].push(Some(2.0));
        let err_ragged = assert_bad_input(&mut session, "table.importPlateMap", json!({ "geometry": 96, "roles": roles96, "values": ragged }));
        assert!(err_ragged.message().contains("row 3"));

        assert_bad_inputs(
            &mut session,
            &[
                ("table.importPlateMap", json!({ "geometry": 96, "roles": roles96, "values": vec![vec![Some(1.0); 16]; 6] })),
                ("table.importPlateMap", json!({ "geometry": 96, "roles": roles96, "values": vec![Some(1.0); 95] })),
            ],
        );
        let ok = ok_cmd(&mut session, "table.importPlateMap", json!({ "geometry": 96, "roles": roles96, "values": vec![vec![Some(5.0); 12]; 8] }))?;
        assert!(ok.get("sheet_id").and_then(Value::as_str).is_some());
        Ok(())
    }

    #[test]
    fn audit_71_recalculate_and_import_csv_surface_failed_result_sheets() -> TestResult {
        let mut session = session_with("Audit 71", vec![xy_sheet("d1", "Dose", "X", &[1.0, 2.0, 3.0, 4.0], &[("Y", &[2.0, 4.0, 6.0, 8.0])])]);
        ok_cmd(&mut session, "fit.run", json!({ "sheet_id": "fit_1", "source_sheet_id": "d1", "kind": "linear", "title": "Linear Fit" }))?;

        let imp =
            session.execute("table.importCsv", json!({ "sheet_id": "d1", "archetype": "xy", "replace": true, "csv": "X,Y\n1,\n2,\n3,\n4,\n" }))?;
        assert_eq!(
            (
                imp.payload["failed_count"].as_u64(),
                imp.payload["failed_result_sheets"][0]["sheet_id"].as_str(),
                imp.payload["failed_result_sheets"][0]["title"].as_str()
            ),
            (Some(1), Some("fit_1"), Some("Linear Fit"))
        );
        assert!(imp.message.contains("fit_1"));

        let recalc = session.execute("project.recalculate", json!({}))?;
        assert_eq!(
            (recalc.payload["failed_count"].as_u64(), recalc.payload["failed_result_sheets"][0]["sheet_id"].as_str()),
            (Some(1), Some("fit_1"))
        );
        assert!(recalc.message.contains("fit_1"));

        assert_eq!(session.recalculate_all_with_report()?.failed_result_sheets, vec![SheetId::new("fit_1")]);
        let failed = session.failed_result_sheets();
        assert_eq!((failed.len(), &failed[0].sheet_id), (1, &SheetId::new("fit_1")));
        session.recalculate_all()?;
        Ok(())
    }
}

mod decimal_separator_validation {

    use curvebook_doc::{Cell, DataSheet, SubcolumnMode, TableArchetype, XColumnMode, XyTable};
    use std::error::Error;

    use crate::common::{assert_bad_inputs, col_sheet, ok_payload as ok_cmd, session_with};
    use serde_json::json;

    type TestResult = Result<(), Box<dyn Error>>;

    fn seed_xy_sheet(id: &str, title: &str, data_sets: usize, y_sub: SubcolumnMode, rows: usize) -> Result<DataSheet, Box<dyn Error>> {
        let mut xy = XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }, y_sub, data_sets, rows)?;
        let subs = y_sub.subcolumn_count();
        for r in 0..rows {
            xy.x_cells[r][0] = Cell::number((r + 1) as f64);
            for c in 0..data_sets {
                for s in 0..subs {
                    xy.data_sets[c].cells[r][s] = Cell::number(((c + 1) * 10 + r) as f64 + s as f64 * 0.1);
                }
            }
        }
        Ok(DataSheet::new(id, title, TableArchetype::Xy(xy))?)
    }

    #[test]
    fn fa_sec12_09_explicit_decimal_separator_rejects_auto_and_invalid_values() -> TestResult {
        let mut session =
            session_with("SEC12-09", vec![seed_xy_sheet("xy1", "XY", 1, SubcolumnMode::Single, 3)?, col_sheet("col1", "Col", &[("A", &[])])]);
        for bad_sep in ["auto", "semicolon"] {
            assert_bad_inputs(
                &mut session,
                &[
                    ("table.setCell", json!({ "sheet_id": "col1", "row": 0, "col": 0, "value": "1,5", "decimal_separator": bad_sep })),
                    (
                        "table.setCells",
                        json!({ "sheet_id": "col1", "edits": [{ "row": 0, "col": 0, "value": "1,5", "decimal_separator": bad_sep }] }),
                    ),
                    ("table.setCells", json!({ "sheet_id": "col1", "rows": [[{ "value": "1,5", "decimal_separator": bad_sep }]] })),
                    ("table.setXCells", json!({ "sheet_id": "xy1", "row": 0, "value": "1,5", "decimal_separator": bad_sep })),
                    ("table.setXCells", json!({ "sheet_id": "xy1", "edits": [{ "row": 0, "value": "1,5", "decimal_separator": bad_sep }] })),
                    ("table.paste", json!({ "sheet_id": "col1", "rows": [["1,5"]], "decimal_separator": bad_sep })),
                    ("table.exportCsv", json!({ "sheet_id": "col1", "decimal_separator": bad_sep })),
                ],
            );
        }
        ok_cmd(&mut session, "table.paste", json!({ "sheet_id": "col1", "text": "1,5\n2,5\n", "decimal_separator": "auto" }))?;
        Ok(())
    }
}
