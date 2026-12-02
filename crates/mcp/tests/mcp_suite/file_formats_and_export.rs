//! MCP file-open, append, dirty-tracking, undo preservation, `.xlsx` import options,
//! `save_file` path-clearing safety, and figure export warnings.

use std::fs;
use std::path::Path;
use std::sync::Arc;

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, CellCoord, CellValue, CurveSamplePoint, DataSheet, FittedCurveOverlay, GraphSheet, NonlinearFitSpec,
    ProjectDocument, RegressionOverlaySpec, ResultSheet, ResultStatus, SheetId, SubcolumnMode, TableArchetype, XyTable,
};
use curvebook_engine::Session;
use curvebook_format::{ZipWriter, save_project_file, save_project_unpacked_dir, save_template_file};
use curvebook_mcp::{ContentBlock, McpServerState, ToolCallError, ToolCallResult, call_tool, list_tools};
use serde_json::{Value, json};

use super::common::{TempDir, parse_result_json};

type TestResult<T = ()> = Result<T, String>;

fn call_json(state: &mut McpServerState, name: &str, args: Value) -> TestResult<Value> {
    let result = call_tool(state, name, args).map_err(|err| format!("{name} protocol failed: {err:?}"))?;
    if result.is_error {
        return Err(format!("expected {name} to succeed, got error: {:?}", result.structured_content));
    }
    parse_result_json(&result)
}

fn read_y_cell_number(state: &McpServerState, sheet_id: &str, row: usize, col: usize) -> Option<f64> {
    let sheet = state.session().document().data_sheet(&SheetId::new(sheet_id))?;
    let cell = sheet.archetype.data_cell(CellCoord::new(row, col, 0))?;
    match cell.value {
        CellValue::Number(v) => Some(v),
        _ => None,
    }
}

#[test]
fn r1_s12_05_non_append_csv_and_tsv_mark_dirty_with_no_file_path() -> TestResult {
    let dir = TempDir::new_canonical("cb_r1_s12_05_csv_tsv")?;
    let csv_path = dir.child("alpha.csv");
    let tsv_path = dir.child("beta.tsv");
    fs::write(&csv_path, "X,Y\n1,10\n2,20\n").map_err(|err| format!("write csv: {err}"))?;
    fs::write(&tsv_path, "Value\n123\n456\n").map_err(|err| format!("write tsv: {err}"))?;

    let mut state = McpServerState::new();
    let csv_res = call_json(&mut state, "open_file", json!({ "path": csv_path.display().to_string() }))?;
    assert_eq!(csv_res["opened"], true);
    assert_eq!(csv_res["format"], "csv");
    assert_eq!(csv_res["sheet_id"], "alpha");
    assert_eq!(csv_res["rows"], 2);
    assert_eq!(csv_res["columns"], 1);
    assert_eq!(read_y_cell_number(&state, "alpha", 0, 0), Some(10.0));

    let inspect_csv = call_json(&mut state, "doc_inspect", json!({}))?;
    assert_eq!(inspect_csv["dirty"], true);
    assert_eq!(inspect_csv["file_path"], Value::Null);
    assert_eq!(inspect_csv["total_sheet_count"], 1);
    assert!(state.session().is_dirty());
    assert!(state.session().file_path().is_none());

    let tsv_res = call_json(
        &mut state,
        "open_file",
        json!({
            "path": tsv_path.display().to_string(),
            "target_kind": "multiple_variables"
        }),
    )?;
    assert_eq!(tsv_res["opened"], true);
    assert_eq!(tsv_res["format"], "tsv");
    assert_eq!(tsv_res["sheet_id"], "beta");
    assert_eq!(tsv_res["rows"], 2);
    assert_eq!(tsv_res["columns"], 1);

    let inspect_tsv = call_json(&mut state, "doc_inspect", json!({}))?;
    assert_eq!(inspect_tsv["dirty"], true);
    assert_eq!(inspect_tsv["file_path"], Value::Null);
    assert_eq!(inspect_tsv["total_sheet_count"], 1);
    assert!(state.session().is_dirty());
    assert!(state.session().file_path().is_none());
    Ok(())
}

#[test]
fn r1_s12_05_tsv_with_commas_keeps_tab_delimiter_on_open_and_append() -> TestResult {
    let dir = TempDir::new_canonical("cb_r1_s12_05_tsv_commas")?;
    let first_csv = dir.child("first.csv");
    let comma_tsv = dir.child("labels.tsv");
    fs::write(&first_csv, "X,Y\n1,2\n").map_err(|err| format!("write csv: {err}"))?;
    fs::write(&comma_tsv, "Label\n\"1,234\"\n5,678\n").map_err(|err| format!("write tsv: {err}"))?;

    let mut state = McpServerState::new();
    call_json(&mut state, "open_file", json!({ "path": first_csv.display().to_string() }))?;
    let appended = call_json(
        &mut state,
        "open_file",
        json!({
            "path": comma_tsv.display().to_string(),
            "append": true,
            "sheet_id": "labels",
            "target_kind": "multiple_variables"
        }),
    )?;
    assert_eq!(appended["format"], "tsv");
    assert_eq!(appended["columns"], 1);
    assert_eq!(appended["rows"], 2);
    assert!(state.session().is_dirty());
    assert!(state.session().file_path().is_none());
    Ok(())
}

#[test]
fn r1_s12_05_append_csv_preserves_prior_undo_and_marks_dirty() -> TestResult {
    let dir = TempDir::new_canonical("cb_r1_s12_05_append_undo")?;
    let a_path = dir.child("a.csv");
    let b_path = dir.child("b.csv");
    fs::write(&a_path, "X,Y\n1,2\n3,4\n").map_err(|err| format!("write a.csv: {err}"))?;
    fs::write(&b_path, "X,Y\n10,20\n").map_err(|err| format!("write b.csv: {err}"))?;

    let mut state = McpServerState::new();
    call_json(&mut state, "enable_toolset", json!({ "groups": ["table", "edit"] }))?;
    call_json(&mut state, "open_file", json!({ "path": a_path.display().to_string() }))?;
    assert_eq!(read_y_cell_number(&state, "a", 0, 0), Some(2.0));

    call_json(
        &mut state,
        "table_set_cell",
        json!({
            "sheet_id": "a",
            "row": 0,
            "col": 0,
            "value": 99.0
        }),
    )?;
    assert_eq!(read_y_cell_number(&state, "a", 0, 0), Some(99.0));

    let appended = call_json(
        &mut state,
        "open_file",
        json!({
            "path": b_path.display().to_string(),
            "append": true,
            "sheet_id": "b"
        }),
    )?;
    assert_eq!(appended["opened"], true);
    assert_eq!(appended["sheet_id"], "b");

    let inspect = call_json(&mut state, "doc_inspect", json!({}))?;
    assert_eq!(inspect["dirty"], true);
    assert_eq!(inspect["file_path"], Value::Null);
    assert_eq!(inspect["total_sheet_count"], 2);
    assert!(state.session().document().data_sheet(&SheetId::new("b")).is_some());
    assert_eq!(read_y_cell_number(&state, "a", 0, 0), Some(99.0));
    assert_eq!(read_y_cell_number(&state, "b", 0, 0), Some(20.0));

    // First undo removes the appended CSV sheet while preserving the prior table.setCell edit.
    call_json(&mut state, "edit_undo", json!({}))?;
    let after_first_undo = call_json(&mut state, "doc_inspect", json!({}))?;
    assert_eq!(after_first_undo["total_sheet_count"], 1);
    assert_eq!(after_first_undo["dirty"], true);
    assert!(state.session().document().data_sheet(&SheetId::new("b")).is_none());
    assert_eq!(read_y_cell_number(&state, "a", 0, 0), Some(99.0));

    // Second undo restores the original pre-setCell CSV Y cell value.
    call_json(&mut state, "edit_undo", json!({}))?;
    assert_eq!(read_y_cell_number(&state, "a", 0, 0), Some(2.0));

    // Redo restores both the cell edit and the appended CSV sheet.
    call_json(&mut state, "edit_redo", json!({}))?;
    assert_eq!(read_y_cell_number(&state, "a", 0, 0), Some(99.0));
    call_json(&mut state, "edit_redo", json!({}))?;
    assert!(state.session().document().data_sheet(&SheetId::new("b")).is_some());
    assert_eq!(read_y_cell_number(&state, "b", 0, 0), Some(20.0));
    Ok(())
}

#[test]
fn r1_s12_05_append_into_saved_project_preserves_path_marks_dirty_and_undoes() -> TestResult {
    let dir = TempDir::new_canonical("cb_r1_s12_05_append_proj")?;
    let seed_csv = dir.child("base.csv");
    let proj_path = dir.child("study.curvebook");
    let append_tsv = dir.child("extra.tsv");
    fs::write(&seed_csv, "X,Y\n1,5\n").map_err(|err| format!("write seed csv: {err}"))?;
    fs::write(&append_tsv, "X\tY\n7\t8\n").map_err(|err| format!("write extra tsv: {err}"))?;

    let mut seed_state = McpServerState::new();
    call_json(&mut seed_state, "open_file", json!({ "path": seed_csv.display().to_string() }))?;
    save_project_file(&proj_path, seed_state.session().document()).map_err(|err| format!("save project: {err}"))?;

    let mut state = McpServerState::new();
    call_json(&mut state, "enable_toolset", json!({ "groups": ["edit"] }))?;
    call_json(&mut state, "open_file", json!({ "path": proj_path.display().to_string() }))?;
    let clean_inspect = call_json(&mut state, "doc_inspect", json!({}))?;
    assert_eq!(clean_inspect["dirty"], false);
    assert_eq!(clean_inspect["file_path"], proj_path.display().to_string());

    call_json(
        &mut state,
        "open_file",
        json!({
            "path": append_tsv.display().to_string(),
            "append": true,
            "sheet_id": "extra"
        }),
    )?;

    let dirty_inspect = call_json(&mut state, "doc_inspect", json!({}))?;
    assert_eq!(dirty_inspect["dirty"], true);
    assert_eq!(dirty_inspect["file_path"], proj_path.display().to_string());
    assert_eq!(dirty_inspect["total_sheet_count"], 2);
    assert_eq!(read_y_cell_number(&state, "extra", 0, 0), Some(8.0));

    call_json(&mut state, "edit_undo", json!({}))?;
    assert_eq!(call_json(&mut state, "doc_inspect", json!({}))?["total_sheet_count"], 1);
    assert!(state.session().document().data_sheet(&SheetId::new("extra")).is_none());
    assert_eq!(state.session().file_path(), Some(proj_path.as_path()));
    Ok(())
}

#[test]
fn r1_s12_05_append_duplicate_sheet_id_errors_without_overwriting_or_losing_undo() -> TestResult {
    let dir = TempDir::new_canonical("cb_r1_s12_05_dup_sheet")?;
    let a_path = dir.child("a.csv");
    let b_path = dir.child("b.csv");
    fs::write(&a_path, "X,Y\n1,2\n").map_err(|err| format!("write a.csv: {err}"))?;
    fs::write(&b_path, "X,Y\n50,60\n").map_err(|err| format!("write b.csv: {err}"))?;

    let mut state = McpServerState::new();
    call_json(&mut state, "enable_toolset", json!({ "groups": ["table", "edit"] }))?;
    call_json(&mut state, "open_file", json!({ "path": a_path.display().to_string() }))?;
    call_json(
        &mut state,
        "table_set_cell",
        json!({
            "sheet_id": "a",
            "row": 0,
            "col": 0,
            "value": 42.0
        }),
    )?;

    let dup_res = call_tool(
        &mut state,
        "open_file",
        json!({
            "path": b_path.display().to_string(),
            "append": true,
            "sheet_id": "a"
        }),
    )
    .map_err(|err| format!("duplicate append protocol failed: {err:?}"))?;
    assert!(dup_res.is_error, "expected duplicate sheet_id append to fail");
    let err_json = parse_result_json(&dup_res)?;
    assert_eq!(err_json["code"], "already_exists");

    assert_eq!(call_json(&mut state, "doc_inspect", json!({}))?["total_sheet_count"], 1);
    assert_eq!(read_y_cell_number(&state, "a", 0, 0), Some(42.0));
    call_json(&mut state, "edit_undo", json!({}))?;
    assert_eq!(read_y_cell_number(&state, "a", 0, 0), Some(2.0));
    Ok(())
}

#[test]
fn r1_s12_05_pzfx_and_prism_imports_mark_dirty_with_null_file_path() -> TestResult {
    let dir = TempDir::new_canonical("cb_r1_s12_05_pzfx_prism")?;
    let pzfx_path = dir.child("curve.pzfx");
    let prism_path = dir.child("bundle.prism");

    let pzfx_xml = r#"<PrismFile>
  <Title>PZFX Fixture</Title>
  <Table ID="tbl1" TableType="XY">
    <Title>Dose Curve</Title>
    <XColumn><Title>X</Title><Subcolumn><d>1</d><d>2</d></Subcolumn></XColumn>
    <YColumn><Title>Y</Title><Subcolumn><d>10</d><d>20</d></Subcolumn></YColumn>
  </Table>
</PrismFile>"#;
    fs::write(&pzfx_path, pzfx_xml).map_err(|err| format!("write pzfx: {err}"))?;

    let mut zip = ZipWriter::new();
    zip.add_file("data.csv", b"X,Y\n1,10\n2,20\n".to_vec()).map_err(|err| format!("add csv to prism zip: {err}"))?;
    let zip_bytes = zip.finish().map_err(|err| format!("finish prism zip: {err}"))?;
    fs::write(&prism_path, zip_bytes).map_err(|err| format!("write prism: {err}"))?;

    let mut state = McpServerState::new();
    let pzfx_res = call_json(&mut state, "open_file", json!({ "path": pzfx_path.display().to_string() }))?;
    assert_eq!(pzfx_res["opened"], true);
    assert_eq!(pzfx_res["format"], "pzfx");
    assert!(pzfx_res["warnings"].is_array());
    assert_eq!(pzfx_res["total_sheet_count"], 1);

    let pzfx_inspect = call_json(&mut state, "doc_inspect", json!({}))?;
    assert_eq!(pzfx_inspect["dirty"], true);
    assert_eq!(pzfx_inspect["file_path"], Value::Null);
    assert!(state.session().is_dirty());
    assert!(state.session().file_path().is_none());

    let prism_res = call_json(&mut state, "open_file", json!({ "path": prism_path.display().to_string() }))?;
    assert_eq!(prism_res["opened"], true);
    assert_eq!(prism_res["format"], "prism");
    assert!(prism_res["warnings"].is_array());
    assert_eq!(prism_res["total_sheet_count"], 1);

    let prism_inspect = call_json(&mut state, "doc_inspect", json!({}))?;
    assert_eq!(prism_inspect["dirty"], true);
    assert_eq!(prism_inspect["file_path"], Value::Null);
    assert!(state.session().is_dirty());
    assert!(state.session().file_path().is_none());
    Ok(())
}

#[test]
fn r1_s12_05_curvebook_unpacked_and_template_semantics_stay_accurate() -> TestResult {
    let dir = TempDir::new_canonical("cb_r1_s12_05_proj_tpl")?;
    let seed_csv = dir.child("seed.csv");
    let proj_path = dir.child("saved.curvebook");
    let unpacked_dir = dir.child("saved.curvebook.d");
    let tpl_path = dir.child("starter.cbtemplate");
    fs::write(&seed_csv, "X,Y\n1,2\n").map_err(|err| format!("write seed csv: {err}"))?;

    let mut seed_state = McpServerState::new();
    call_json(&mut seed_state, "open_file", json!({ "path": seed_csv.display().to_string() }))?;
    save_project_file(&proj_path, seed_state.session().document()).map_err(|err| format!("save project: {err}"))?;
    save_project_unpacked_dir(seed_state.session().document(), &unpacked_dir).map_err(|err| format!("save unpacked: {err}"))?;
    save_template_file(&tpl_path, seed_state.session().document()).map_err(|err| format!("save template: {err}"))?;

    let mut state = McpServerState::new();
    call_json(&mut state, "open_file", json!({ "path": proj_path.display().to_string() }))?;
    let proj_inspect = call_json(&mut state, "doc_inspect", json!({}))?;
    assert_eq!(proj_inspect["dirty"], false);
    assert_eq!(proj_inspect["file_path"], proj_path.display().to_string());

    let unpacked_res = call_json(&mut state, "open_file", json!({ "path": unpacked_dir.display().to_string() }))?;
    assert_eq!(unpacked_res["format"], "curvebook.d");
    let unpacked_inspect = call_json(&mut state, "doc_inspect", json!({}))?;
    assert_eq!(unpacked_inspect["dirty"], false);
    let unpacked_file_path = unpacked_inspect["file_path"].as_str().ok_or_else(|| String::from("missing file_path"))?;
    assert_eq!(Path::new(unpacked_file_path), unpacked_dir.as_path());

    let tpl_res = call_json(&mut state, "open_file", json!({ "path": tpl_path.display().to_string(), "title": "Instantiated Study" }))?;
    assert_eq!(tpl_res["format"], "cbtemplate");
    assert_eq!(tpl_res["title"], "Instantiated Study");
    let tpl_inspect = call_json(&mut state, "doc_inspect", json!({}))?;
    assert_eq!(tpl_inspect["dirty"], false);
    assert_eq!(tpl_inspect["file_path"], Value::Null);
    Ok(())
}

#[test]
fn r1_s12_05_workdir_guard_allows_open_and_append_while_keeping_dirty_and_undo() -> TestResult {
    let dir = TempDir::new_canonical("cb_r1_s12_05_workdir")?;
    let a_path = dir.child("a.csv");
    let b_path = dir.child("b.csv");
    let outside_dir = TempDir::new_canonical("cb_r1_s12_05_outside")?;
    let outside_csv = outside_dir.child("outside.csv");
    fs::write(&a_path, "X,Y\n1,2\n").map_err(|err| format!("write a.csv: {err}"))?;
    fs::write(&b_path, "X,Y\n3,4\n").map_err(|err| format!("write b.csv: {err}"))?;
    fs::write(&outside_csv, "X,Y\n9,9\n").map_err(|err| format!("write outside.csv: {err}"))?;

    let mut state = McpServerState::with_workdir(&dir.path).map_err(|err| format!("workdir guard: {err}"))?;
    call_json(&mut state, "enable_toolset", json!({ "groups": ["edit"] }))?;

    call_json(&mut state, "open_file", json!({ "path": "a.csv" }))?;
    assert_eq!(call_json(&mut state, "doc_inspect", json!({}))?["dirty"], true);
    assert!(state.session().file_path().is_none());

    call_json(&mut state, "open_file", json!({ "path": "b.csv", "append": true, "sheet_id": "b" }))?;
    assert_eq!(call_json(&mut state, "doc_inspect", json!({}))?["total_sheet_count"], 2);
    assert_eq!(call_json(&mut state, "doc_inspect", json!({}))?["dirty"], true);

    let blocked = call_tool(&mut state, "open_file", json!({ "path": outside_csv.display().to_string() }))
        .map_err(|err| format!("blocked protocol failed: {err:?}"))?;
    assert!(blocked.is_error, "outside path must still be blocked");
    assert_eq!(call_json(&mut state, "doc_inspect", json!({}))?["total_sheet_count"], 2);

    call_json(&mut state, "edit_undo", json!({}))?;
    assert_eq!(call_json(&mut state, "doc_inspect", json!({}))?["total_sheet_count"], 1);
    Ok(())
}

fn build_xlsx_zip(entries: &[(&str, &str)]) -> Vec<u8> {
    let mut zw = ZipWriter::new();
    for (name, xml) in entries {
        zw.add_file(name, xml.as_bytes().to_vec()).expect("add zip entry");
    }
    zw.finish().expect("finish zip")
}

#[test]
fn mcp_open_file_and_table_import_xlsx_enumerate_and_select_sheets() -> Result<(), String> {
    let dir = TempDir::new_canonical("cb_r17_1_mcp_xlsx")?;
    let xlsx_path = dir.child("study.xlsx");

    let workbook = r#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheets>
    <sheet name="PlateA" sheetId="1" r:id="rId1"/>
    <sheet name="PlateB" sheetId="2" r:id="rId2"/>
  </sheets>
</workbook>"#;
    let wb_rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
  <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet2.xml"/>
</Relationships>"#;
    let s1 = r#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>
  <row r="1"><c r="A1" t="inlineStr"><is><t>Dose</t></is></c><c r="B1" t="inlineStr"><is><t>Val</t></is></c></row>
  <row r="2"><c r="A2"><v>1</v></c><c r="B2"><v>10</v></c></row>
</sheetData></worksheet>"#;
    let s2 = r#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>
  <row r="1"><c r="A1" t="inlineStr"><is><t>Ctrl</t></is></c><c r="B1" t="inlineStr"><is><t>Treated</t></is></c></row>
  <row r="2"><c r="A2"><v>3.5</v></c><c r="B2"><v>7.5</v></c></row>
</sheetData></worksheet>"#;

    let bytes = build_xlsx_zip(&[
        ("xl/workbook.xml", workbook),
        ("xl/_rels/workbook.xml.rels", wb_rels),
        ("xl/worksheets/sheet1.xml", s1),
        ("xl/worksheets/sheet2.xml", s2),
    ]);
    fs::write(&xlsx_path, &bytes).map_err(|e| format!("write xlsx: {e}"))?;

    let mut state = McpServerState::new();
    let list_res = call_json(&mut state, "open_file", json!({ "path": xlsx_path.display().to_string(), "list_sheets": true }))?;
    assert_eq!(list_res["sheet_count"], 2);
    assert_eq!(list_res["sheets"][0]["name"], "PlateA");
    assert_eq!(list_res["sheets"][1]["name"], "PlateB");

    let open_res = call_json(
        &mut state,
        "open_file",
        json!({
            "path": xlsx_path.display().to_string(),
            "sheets": ["PlateB"],
        }),
    )?;
    assert_eq!(open_res["opened"], true);
    assert_eq!(open_res["format"], "xlsx");
    assert_eq!(state.session().document().data_sheets.len(), 1);
    assert_eq!(state.session().document().data_sheets[0].title, "PlateB");
    let TableArchetype::Xy(xy) = &state.session().document().data_sheets[0].archetype else {
        return Err(String::from("expected XY archetype from PlateB"));
    };
    assert_eq!(xy.x_cells[0][0], Cell::number(3.5));
    assert_eq!(xy.data_sets[0].cells[0][0], Cell::number(7.5));

    // Also test direct engine-mirrored tool `table_import_xlsx` appending sheet index 0
    let _ = call_json(&mut state, "enable_toolset", json!({ "group": "table" }))?;
    let imp_res = call_json(
        &mut state,
        "table_import_xlsx",
        json!({
            "path": xlsx_path.display().to_string(),
            "sheet_indices": [0],
            "merge": true,
        }),
    )?;
    assert_eq!(imp_res["command_id"], "table.importXlsx");
    assert_eq!(imp_res["mutated"], true);
    assert_eq!(state.session().document().data_sheets.len(), 2);
    Ok(())
}

#[test]
fn mcp_table_import_xlsx_forwards_r17_7_options_and_preamble_info() -> Result<(), String> {
    let dir = TempDir::new_canonical("cb_r17_7_mcp_xlsx")?;
    let xlsx_path = dir.child("kinetic.xlsx");

    let workbook = r#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheets><sheet name="Kinetic" sheetId="1" r:id="rId1"/></sheets>
</workbook>"#;
    let wb_rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
</Relationships>"#;
    let s1 = r#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>
  <row r="1"><c r="A1" t="inlineStr"><is><t>Assay: Dual Read</t></is></c></row>
  <row r="2"><c r="A2" t="inlineStr"><is><t>Channel</t></is></c><c r="B2" t="inlineStr"><is><t>Time</t></is></c><c r="C2" t="inlineStr"><is><t>A01</t></is></c></row>
  <row r="3"><c r="A3" t="inlineStr"><is><t>ChA</t></is></c><c r="B3"><v>0</v></c><c r="C3"><v>5</v></c></row>
  <row r="4"><c r="A4" t="inlineStr"><is><t>ChA</t></is></c><c r="B4"><v>10</v></c><c r="C4"><v>15</v></c></row>
  <row r="5"><c r="A5" t="inlineStr"><is><t>ChB</t></is></c><c r="B5"><v>0</v></c><c r="C5"><v>2</v></c></row>
  <row r="6"><c r="A6" t="inlineStr"><is><t>ChB</t></is></c><c r="B6"><v>10</v></c><c r="C6"><v>4</v></c></row>
</sheetData></worksheet>"#;

    let bytes = build_xlsx_zip(&[("xl/workbook.xml", workbook), ("xl/_rels/workbook.xml.rels", wb_rels), ("xl/worksheets/sheet1.xml", s1)]);
    fs::write(&xlsx_path, &bytes).map_err(|e| format!("write xlsx: {e}"))?;

    let mut state = McpServerState::new();
    let _ = call_json(&mut state, "enable_toolset", json!({ "group": "table" }))?;
    let imp_res = call_json(
        &mut state,
        "table_import_xlsx",
        json!({
            "path": xlsx_path.display().to_string(),
            "skip_rows": 1,
            "split_by_column": 0,
            "extract_preamble_info": true,
        }),
    )?;
    assert_eq!(imp_res["command_id"], "table.importXlsx");
    assert_eq!(imp_res["mutated"], true);
    assert_eq!(state.session().document().data_sheets.len(), 2);
    assert_eq!(state.session().document().info_sheets.len(), 1);
    assert!(imp_res["payload"]["info_sheet_id"].as_str().is_some());
    Ok(())
}

#[test]
fn open_file_subcolumn_schema_xlsx_title_append_and_live_csv_escape_fallback() -> Result<(), String> {
    let tools = list_tools();
    let desc = tools.iter().find(|t| t.name == "open_file").ok_or("missing open_file")?.input_schema["properties"]["subcolumn_mode"]["description"]
        .as_str()
        .ok_or("missing desc")?;
    assert!(desc.contains("single") && desc.contains("upper_lower_limits") && desc.contains("'mean_sd'") && desc.contains("'mean_sem'"));

    let dir = TempDir::new("open_file_rem")?;
    let csv_path = dir.child("data.csv");
    fs::write(&csv_path, "X,Y\n1,10\n2,20\n").map_err(|e| e.to_string())?;
    let mut state = McpServerState::new();
    assert!(
        !call_tool(&mut state, "open_file", json!({ "path": csv_path.display().to_string(), "subcolumn_mode": "none" }))
            .map_err(|e| e.to_string())?
            .is_error
    );
    let csv_msd = dir.child("data_msd.csv");
    fs::write(&csv_msd, "X,Y:Mean,Y:SD\n1,10,1.2\n2,20,2.3\n").map_err(|e| e.to_string())?;
    assert!(
        !call_tool(&mut state, "open_file", json!({ "path": csv_msd.display().to_string(), "subcolumn_mode": "mean_sd" }))
            .map_err(|e| e.to_string())?
            .is_error
    );
    assert!(matches!(
        call_tool(&mut state, "open_file", json!({ "path": csv_path.display().to_string(), "subcolumn_mode": "mean_invalid" })),
        Err(ToolCallError::InvalidParams(ref m)) if m.contains("mean_sd_n")
    ));

    let xlsx_path = dir.child("dose_study.xlsx");
    let xlsx = build_xlsx_zip(&[
        (
            "xl/workbook.xml",
            r#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Assay" sheetId="1" r:id="rId1"/></sheets></workbook>"#,
        ),
        (
            "xl/_rels/workbook.xml.rels",
            r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#,
        ),
        (
            "xl/worksheets/sheet1.xml",
            r#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Dose</t></is></c><c r="B1" t="inlineStr"><is><t>Response</t></is></c></row><row r="2"><c r="A2"><v>1</v></c><c r="B2"><v>10</v></c></row></sheetData></worksheet>"#,
        ),
    ]);
    fs::write(&xlsx_path, xlsx).map_err(|e| e.to_string())?;

    let _ = call_json(&mut state, "open_file", json!({ "path": xlsx_path.display().to_string() }))?;
    assert_eq!(state.session().document().title, "dose_study");
    let _ = call_json(&mut state, "open_file", json!({ "path": xlsx_path.display().to_string(), "title": "Explicit Study Title" }))?;
    assert_eq!(state.session().document().title, "Explicit Study Title");
    let _ = call_json(&mut state, "open_file", json!({ "path": xlsx_path.display().to_string(), "append": true }))?;
    assert!(state.session().document().data_sheets.len() >= 2);

    // Live-attach: ~3.5 MiB control-char TSV whose JSON-escaped payload exceeds 16 MiB falls back to `path` mode,
    // and `.xlsx` with explicit `title` sends `file.new {title}` + `table.importXlsx {merge: true}`.
    let seen = Arc::new(curvebook_platform::sync::Mutex::named("test.open_file_live", Vec::<Value>::new()));
    let seen_c = Arc::clone(&seen);
    let mut live = McpServerState::with_control_port(49814).map_err(|e| e.to_string())?.with_control_handler(move |method, params| match method {
        "command.batch" => {
            if let Ok(mut g) = seen_c.lock() {
                g.push(params.clone());
            }
            Ok(json!({ "results": [{ "ok": true }, { "ok": true }] }))
        }
        "doc.inspect" => Ok(json!({ "title": "Live Title", "counts": { "total": 1 }, "kind": "xy", "rows": 2, "cols": 2 })),
        _ => Ok(json!({})),
    });
    let mut heavy = String::from("X\tY\n");
    let chunk = "\u{000b}".repeat(1024);
    for _ in 0..3_200 {
        heavy.push_str("1\t");
        heavy.push_str(&chunk);
        heavy.push('\n');
    }
    assert!(heavy.len() < 8 * 1024 * 1024);
    let heavy_path = dir.child("heavy_escaped.tsv");
    fs::write(&heavy_path, &heavy).map_err(|e| e.to_string())?;
    let _ = call_json(&mut live, "open_file", json!({ "path": heavy_path.display().to_string() }))?;
    let _ = call_json(&mut live, "open_file", json!({ "path": xlsx_path.display().to_string(), "title": "Live Custom Title" }))?;

    let rec = seen.lock().map_err(|e| e.to_string())?;
    assert_eq!(rec.len(), 2);
    assert!(rec[0]["commands"][1]["params"].get("path").is_some() && rec[0]["commands"][1]["params"].get("csv").is_none());
    assert_eq!((&rec[1]["commands"][0]["params"]["title"], &rec[1]["commands"][1]["params"]["merge"]), (&json!("Live Custom Title"), &json!(true)));
    Ok(())
}

fn state(status: ResultStatus) -> McpServerState {
    let mut doc = ProjectDocument::new("Pending fit").unwrap();
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 3).unwrap();
    for (r, (x, y)) in [(1.0, 10.0), (2.0, 21.0), (3.0, 29.0)].into_iter().enumerate() {
        xy.set_x_cell(r, Cell::number(x)).unwrap();
        xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    let ds = DataSheet::new("d", "Dose response", TableArchetype::Xy(xy)).unwrap();
    doc.add_data_sheet(ds.clone()).unwrap();
    let mut res =
        ResultSheet::new(AnalysisSpec::new("fit", "d", AnalysisKind::NonlinearRegression(NonlinearFitSpec::new("linear"))).unwrap()).unwrap();
    res.status = status;
    let pt = |x: f64, y: f64| CurveSamplePoint { x, y, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None };
    res.fitted_curves.push(FittedCurveOverlay {
        data_set_index: 0,
        equation_id: String::from("linear"),
        converged: true,
        ambiguous: false,
        points: vec![pt(1.0, 10.0), pt(3.0, 30.0)],
    });
    doc.add_result_sheet(res).unwrap();
    let mut graph = GraphSheet::new_uninitialized_for_data("g", &ds).unwrap();
    graph.spec.series[0].regression_overlay = Some(RegressionOverlaySpec {
        result_sheet_id: SheetId::new("fit"),
        sample_segments: 20,
        show_confidence_band: false,
        show_prediction_band: false,
        shaded_ribbon: false,
    });
    doc.add_graph_sheet(graph).unwrap();
    McpServerState::from_session(Session::from_document(doc))
}

fn export(state: &mut McpServerState, format: &str) -> ToolCallResult {
    call_tool(state, "export", json!({ "format": format, "sheet_id": "g" })).unwrap_or_else(|e| panic!("export {format}: {e:?}"))
}

#[test]
fn export_tool_reports_pending_fit_warning() {
    let mut st = state(ResultStatus::Dirty);
    for format in ["svg", "pdf", "png"] {
        let result = export(&mut st, format);
        assert!(!result.is_error, "{format}: {result:?}");
        let warnings = result.structured_content.as_ref().and_then(|v| v.get("warnings")).and_then(|v| v.as_array()).cloned().unwrap_or_default();
        assert!(warnings.iter().any(|w| w["code"] == json!("pending_regression_result")), "{format}: structured warnings {warnings:?}");
        assert!(
            result.content.iter().any(
                |b| matches!(b, ContentBlock::Text { text } if text.contains("Figure warnings (") && text.contains("pending_regression_result"))
            ),
            "{format}: no warning text block in {:?}",
            result.content
        );
    }
}

#[test]
fn export_tool_adds_nothing_for_current_fit() {
    let mut st = state(ResultStatus::UpToDate);
    let result = export(&mut st, "svg");
    assert!(result.structured_content.is_none(), "inline SVG without warnings keeps its plain text result: {result:?}");
    assert!(!result.content.iter().any(|b| matches!(b, ContentBlock::Text { text } if text.contains("Figure warnings"))));
}

#[test]
fn gap_06_01_live_attach_export_with_path_forwards_figure_warnings() {
    let out_dir = std::env::temp_dir().join(format!("cb-gap-06-01-live-export-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&out_dir);

    let mut st = McpServerState::with_control_port(49861).unwrap().with_control_handler(|method, params| {
        assert_eq!(method, "doc.export");
        let path = params.get("path").and_then(serde_json::Value::as_str).unwrap_or_default().to_owned();
        let format = params.get("format").and_then(serde_json::Value::as_str).unwrap_or("svg").to_owned();
        Ok(json!({
            "exported": true,
            "format": format,
            "sheet_id": "g",
            "path": path,
            "bytes_written": 256,
            "warnings": [
                {
                    "code": "pending_regression_result",
                    "message": "Series 'Y' regression overlay from 'fit' was omitted because the analysis is pending recalculation."
                }
            ]
        }))
    });

    for (format, path_key) in [("svg", "path"), ("pdf", "output_path"), ("png", "path")] {
        let dest = out_dir.join(format!("figure.{format}"));
        let result = call_tool(&mut st, "export", json!({ "format": format, "sheet_id": "g", path_key: dest.display().to_string() }))
            .unwrap_or_else(|e| panic!("live export {format}: {e:?}"));
        assert!(!result.is_error, "{format}: {result:?}");

        let sc = result.structured_content.as_ref().expect("live file export structured_content");
        assert_eq!(sc["exported"], json!(true));
        assert_eq!(sc["mode"], json!("live_attach"));
        assert_eq!(sc["bytes_written"], json!(256));
        let warnings = sc.get("warnings").and_then(serde_json::Value::as_array).cloned().unwrap_or_default();
        assert!(
            warnings.iter().any(|w| w["code"] == json!("pending_regression_result")),
            "{format}: missing pending_regression_result in structured warnings: {warnings:?}"
        );
        assert!(
            result.content.iter().any(
                |b| matches!(b, ContentBlock::Text { text } if text.contains("Figure warnings (1):") && text.contains("pending_regression_result"))
            ),
            "{format}: missing Figure warnings text block in {:?}",
            result.content
        );
    }

    // Empty warnings array from desktop on a current fit must not inject a warnings block.
    let mut clean = McpServerState::with_control_port(49862).unwrap().with_control_handler(|method, params| {
        assert_eq!(method, "doc.export");
        Ok(json!({
            "exported": true,
            "format": "svg",
            "sheet_id": "g",
            "path": params["path"],
            "bytes_written": 128,
            "warnings": []
        }))
    });
    let clean_dest = out_dir.join("clean.svg");
    let clean_res = call_tool(&mut clean, "export", json!({ "format": "svg", "sheet_id": "g", "path": clean_dest.display().to_string() })).unwrap();
    assert!(!clean_res.is_error);
    let clean_sc = clean_res.structured_content.as_ref().expect("clean structured_content");
    assert!(clean_sc.get("warnings").is_none(), "empty warnings should not populate structured_content.warnings: {clean_sc:?}");
    assert!(!clean_res.content.iter().any(|b| matches!(b, ContentBlock::Text { text } if text.contains("Figure warnings"))));

    let _ = std::fs::remove_dir_all(&out_dir);
}

fn call_json_str(state: &mut McpServerState, tool: &str, args: Value) -> Result<Value, String> {
    let res = call_tool(state, tool, args).map_err(|err| format!("tool `{tool}` failed: {err}"))?;
    let text = res
        .content
        .first()
        .and_then(|block| serde_json::to_value(block).ok())
        .and_then(|val| val.get("text").and_then(Value::as_str).map(ToOwned::to_owned))
        .ok_or_else(|| format!("missing text response block for `{tool}`"))?;
    serde_json::from_str(&text).map_err(|err| format!("parse `{tool}` response JSON: {err}"))
}

#[test]
fn r1_s12_03_mcp_save_without_path_refuses_after_project_new_and_preserves_old_file() -> TestResult {
    let dir = TempDir::new("save-guard")?;
    let path_a = dir.path.join("A.curvebook");
    let path_b = dir.path.join("B.curvebook");
    let path_tpl = dir.path.join("tpl.cbtemplate");

    // Seed A.curvebook, B.curvebook, and tpl.cbtemplate on disk.
    let mut seed = Session::from_document(ProjectDocument::new("Original A").map_err(|e| e.to_string())?);
    seed.execute("sheet.createData", json!({ "sheet_id": "d1", "title": "Sentinel Data", "rows": 2, "cols": 1 })).map_err(|e| e.to_string())?;
    seed.execute("table.setCells", json!({ "sheet_id": "d1", "edits": [{ "row": 0, "col": 0, "value": 123.456 }] })).map_err(|e| e.to_string())?;
    let saved_a = seed.execute("project.save", json!({ "path": path_a.to_string_lossy(), "return_bytes": true })).map_err(|e| e.to_string())?;
    let bytes_b64 = saved_a.payload.get("bytes_base64").and_then(Value::as_str).ok_or_else(|| String::from("missing bytes_base64"))?.to_owned();
    seed.execute("project.saveTemplate", json!({ "path": path_tpl.to_string_lossy() })).map_err(|e| e.to_string())?;

    let mut seed_b = Session::from_document(ProjectDocument::new("Original B").map_err(|e| e.to_string())?);
    seed_b.execute("project.save", json!({ "path": path_b.to_string_lossy() })).map_err(|e| e.to_string())?;

    let original_a_bytes = fs::read(&path_a).map_err(|e| format!("read A.curvebook: {e}"))?;

    let mut state = McpServerState::new();

    // 1. Open A.curvebook -> project.new -> save_file {} must refuse and preserve A.curvebook.
    call_json_str(&mut state, "open_file", json!({ "path": path_a.to_string_lossy() }))?;
    let inspected_before = call_json_str(&mut state, "doc_inspect", json!({}))?;
    if inspected_before.get("file_path").and_then(Value::as_str).is_none() {
        return Err(format!("expected file_path set after open_file, got {inspected_before}"));
    }

    call_json_str(&mut state, "command_run", json!({ "command_id": "project.new", "params": { "title": "Brand New" } }))?;
    let inspected_after = call_json_str(&mut state, "doc_inspect", json!({}))?;
    if inspected_after.get("file_path") != Some(&Value::Null) {
        return Err(format!("expected file_path null after project.new, got {inspected_after}"));
    }

    match call_tool(&mut state, "save_file", json!({})) {
        Err(ToolCallError::InvalidParams(_)) => {}
        other => return Err(format!("expected InvalidParams from save_file after project.new, got {other:?}")),
    }
    let after_new_bytes = fs::read(&path_a).map_err(|e| format!("re-read A.curvebook: {e}"))?;
    if after_new_bytes != original_a_bytes {
        return Err(String::from("A.curvebook was modified after project.new + save_file {}"));
    }

    // 2. Open A.curvebook -> command_batch ending in project.new -> save_file {} refuses.
    call_json_str(&mut state, "open_file", json!({ "path": path_a.to_string_lossy() }))?;
    call_json_str(
        &mut state,
        "command_batch",
        json!({
            "commands": [
                { "command_id": "sheet.createData", "params": { "sheet_id": "extra" } },
                { "command_id": "project.new", "params": { "title": "Cleared In Batch" } }
            ]
        }),
    )?;
    match call_tool(&mut state, "save_file", json!({})) {
        Err(ToolCallError::InvalidParams(_)) => {}
        other => return Err(format!("expected InvalidParams from save_file after batch project.new, got {other:?}")),
    }
    if fs::read(&path_a).map_err(|e| e.to_string())? != original_a_bytes {
        return Err(String::from("A.curvebook was modified after command_batch project.new"));
    }

    // 3. Open A.curvebook -> project.instantiateTemplate / project.open(bytes_base64) -> save_file {} refuses.
    for (cmd_id, params) in [
        ("project.instantiateTemplate", json!({ "path": path_tpl.to_string_lossy(), "title": "Tpl" })),
        ("project.open", json!({ "bytes_base64": bytes_b64 })),
    ] {
        call_json_str(&mut state, "open_file", json!({ "path": path_a.to_string_lossy() }))?;
        call_json_str(&mut state, "command_run", json!({ "command_id": cmd_id, "params": params }))?;
        match call_tool(&mut state, "save_file", json!({})) {
            Err(ToolCallError::InvalidParams(_)) => {}
            other => return Err(format!("expected InvalidParams from save_file after {cmd_id}, got {other:?}")),
        }
        if fs::read(&path_a).map_err(|e| e.to_string())? != original_a_bytes {
            return Err(format!("A.curvebook modified after {cmd_id}"));
        }
    }

    // 4. Open A.curvebook -> command_run project.open { path: B } -> save_file {} writes B, never A.
    call_json_str(&mut state, "open_file", json!({ "path": path_a.to_string_lossy() }))?;
    call_json_str(&mut state, "command_run", json!({ "command_id": "project.open", "params": { "path": path_b.to_string_lossy() } }))?;
    let inspected_b = call_json_str(&mut state, "doc_inspect", json!({}))?;
    let expected_b = path_b.to_string_lossy().to_string();
    if inspected_b.get("file_path").and_then(Value::as_str) != Some(expected_b.as_str()) {
        return Err(format!("expected file_path `{expected_b}`, got {inspected_b}"));
    }
    call_json_str(&mut state, "save_file", json!({}))?;
    if fs::read(&path_a).map_err(|e| e.to_string())? != original_a_bytes {
        return Err(String::from("A.curvebook modified after switching to B.curvebook via project.open"));
    }

    Ok(())
}
