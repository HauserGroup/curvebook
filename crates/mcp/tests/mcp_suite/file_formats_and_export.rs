//! MCP file-open, append, dirty-tracking, undo preservation, `.xlsx` import options,
//! `save_file` path-clearing safety, and figure export warnings.

use std::fs;
use std::path::Path;
use std::sync::Arc;

use curvebook_doc::{Cell, CellCoord, CellValue, ProjectDocument, ResultStatus, SheetId, TableArchetype};
use curvebook_engine::Session;
use curvebook_format::registry::DESC_PRISM;
use curvebook_format::{ZipWriter, save_project_file, save_project_unpacked_dir, save_template_file};
use curvebook_mcp::{ContentBlock, McpServerState, ToolCallResult, call_tool, list_tools};
use serde_json::{Value, json};

use super::common::{ExportFixture, TempDir, TestResult, ToolCallCase, ToolExpect, call_ok_json, noop_check, run_command_steps, run_tool_cases};

fn read_y_cell_number(state: &McpServerState, sheet_id: &str, row: usize, col: usize) -> Option<f64> {
    let sheet = state.session().document().data_sheet(&SheetId::new(sheet_id))?;
    let cell = sheet.archetype.data_cell(CellCoord::new(row, col, 0))?;
    match cell.value {
        CellValue::Number(v) => Some(v),
        _ => None,
    }
}

fn assert_dirty_null_path(state: &mut McpServerState, expected_sheets: u64) -> TestResult {
    let inspect = call_ok_json(state, "doc_inspect", json!({}))?;
    assert_eq!((&inspect["dirty"], &inspect["file_path"], &inspect["total_sheet_count"]), (&json!(true), &Value::Null, &json!(expected_sheets)));
    assert!(state.session().is_dirty() && state.session().file_path().is_none());
    Ok(())
}

#[test]
fn r1_s12_05_non_append_csv_and_tsv_mark_dirty_with_no_file_path() -> TestResult {
    let dir = TempDir::new_canonical("cb_r1_s12_05_csv_tsv")?;
    let csv_path = dir.child("alpha.csv");
    let tsv_path = dir.child("beta.tsv");
    fs::write(&csv_path, "X,Y\n1,10\n2,20\n").map_err(|e| format!("write csv: {e}"))?;
    fs::write(&tsv_path, "Value\n123\n456\n").map_err(|e| format!("write tsv: {e}"))?;

    let mut state = McpServerState::new();
    for (args, fmt, sheet) in [
        (json!({ "path": csv_path.display().to_string() }), "csv", "alpha"),
        (json!({ "path": tsv_path.display().to_string(), "target_kind": "multiple_variables" }), "tsv", "beta"),
    ] {
        let res = call_ok_json(&mut state, "open_file", args)?;
        assert_eq!(
            (&res["opened"], &res["format"], &res["sheet_id"], &res["rows"], &res["columns"]),
            (&json!(true), &json!(fmt), &json!(sheet), &json!(2), &json!(1))
        );
        if fmt == "csv" {
            assert_eq!(read_y_cell_number(&state, "alpha", 0, 0), Some(10.0));
        }
        assert_dirty_null_path(&mut state, 1)?;
    }
    Ok(())
}

#[test]
fn r1_s12_05_tsv_with_commas_keeps_tab_delimiter_on_open_and_append() -> TestResult {
    let dir = TempDir::new_canonical("cb_r1_s12_05_tsv_commas")?;
    let first_csv = dir.child("first.csv");
    let comma_tsv = dir.child("labels.tsv");
    fs::write(&first_csv, "X,Y\n1,2\n").map_err(|e| format!("write csv: {e}"))?;
    fs::write(&comma_tsv, "Label\n\"1,234\"\n5,678\n").map_err(|e| format!("write tsv: {e}"))?;

    let mut state = McpServerState::new();
    call_ok_json(&mut state, "open_file", json!({ "path": first_csv.display().to_string() }))?;
    let appended = call_ok_json(
        &mut state,
        "open_file",
        json!({ "path": comma_tsv.display().to_string(), "append": true, "sheet_id": "labels", "target_kind": "multiple_variables" }),
    )?;
    assert_eq!((&appended["format"], &appended["columns"], &appended["rows"]), (&json!("tsv"), &json!(1), &json!(2)));
    assert!(state.session().is_dirty() && state.session().file_path().is_none());
    Ok(())
}

#[test]
fn r1_s12_05_append_csv_preserves_prior_undo_and_marks_dirty() -> TestResult {
    let dir = TempDir::new_canonical("cb_r1_s12_05_append_undo")?;
    let a_path = dir.child("a.csv");
    let b_path = dir.child("b.csv");
    fs::write(&a_path, "X,Y\n1,2\n3,4\n").map_err(|e| format!("write a.csv: {e}"))?;
    fs::write(&b_path, "X,Y\n10,20\n").map_err(|e| format!("write b.csv: {e}"))?;

    let mut state = McpServerState::new();
    run_tool_cases(
        &mut state,
        &[
            ToolCallCase {
                label: "enable",
                tool: "enable_toolset",
                args: json!({ "groups": ["table", "edit"] }),
                expect: ToolExpect::Ok,
                check: noop_check,
            },
            ToolCallCase {
                label: "open_a",
                tool: "open_file",
                args: json!({ "path": a_path.display().to_string() }),
                expect: ToolExpect::Ok,
                check: noop_check,
            },
            ToolCallCase {
                label: "edit_a",
                tool: "table_set_cell",
                args: json!({ "sheet_id": "a", "row": 0, "col": 0, "value": 99.0 }),
                expect: ToolExpect::Ok,
                check: noop_check,
            },
            ToolCallCase {
                label: "append_b",
                tool: "open_file",
                args: json!({ "path": b_path.display().to_string(), "append": true, "sheet_id": "b" }),
                expect: ToolExpect::Ok,
                check: |v| {
                    assert_eq!((&v["opened"], &v["sheet_id"]), (&json!(true), &json!("b")));
                    Ok(())
                },
            },
        ],
    )?;
    assert_dirty_null_path(&mut state, 2)?;
    assert_eq!((read_y_cell_number(&state, "a", 0, 0), read_y_cell_number(&state, "b", 0, 0)), (Some(99.0), Some(20.0)));

    call_ok_json(&mut state, "edit_undo", json!({}))?;
    assert_dirty_null_path(&mut state, 1)?;
    assert!(state.session().document().data_sheet(&SheetId::new("b")).is_none());
    assert_eq!(read_y_cell_number(&state, "a", 0, 0), Some(99.0));

    call_ok_json(&mut state, "edit_undo", json!({}))?;
    assert_eq!(read_y_cell_number(&state, "a", 0, 0), Some(2.0));

    call_ok_json(&mut state, "edit_redo", json!({}))?;
    assert_eq!(read_y_cell_number(&state, "a", 0, 0), Some(99.0));
    call_ok_json(&mut state, "edit_redo", json!({}))?;
    assert_eq!(read_y_cell_number(&state, "b", 0, 0), Some(20.0));
    Ok(())
}

#[test]
fn r1_s12_05_append_into_saved_project_preserves_path_marks_dirty_and_undoes() -> TestResult {
    let dir = TempDir::new_canonical("cb_r1_s12_05_append_proj")?;
    let seed_csv = dir.child("base.csv");
    let proj_path = dir.child("study.curvebook");
    let append_tsv = dir.child("extra.tsv");
    fs::write(&seed_csv, "X,Y\n1,5\n").map_err(|e| format!("write seed csv: {e}"))?;
    fs::write(&append_tsv, "X\tY\n7\t8\n").map_err(|e| format!("write extra tsv: {e}"))?;

    let mut seed_state = McpServerState::new();
    call_ok_json(&mut seed_state, "open_file", json!({ "path": seed_csv.display().to_string() }))?;
    save_project_file(&proj_path, seed_state.session().document()).map_err(|e| format!("save project: {e}"))?;

    let mut state = McpServerState::new();
    call_ok_json(&mut state, "enable_toolset", json!({ "groups": ["edit"] }))?;
    call_ok_json(&mut state, "open_file", json!({ "path": proj_path.display().to_string() }))?;
    let clean = call_ok_json(&mut state, "doc_inspect", json!({}))?;
    assert_eq!((&clean["dirty"], &clean["file_path"]), (&json!(false), &json!(proj_path.display().to_string())));

    call_ok_json(&mut state, "open_file", json!({ "path": append_tsv.display().to_string(), "append": true, "sheet_id": "extra" }))?;
    let dirty = call_ok_json(&mut state, "doc_inspect", json!({}))?;
    assert_eq!(
        (&dirty["dirty"], &dirty["file_path"], &dirty["total_sheet_count"]),
        (&json!(true), &json!(proj_path.display().to_string()), &json!(2))
    );
    assert_eq!(read_y_cell_number(&state, "extra", 0, 0), Some(8.0));

    call_ok_json(&mut state, "edit_undo", json!({}))?;
    assert_eq!(call_ok_json(&mut state, "doc_inspect", json!({}))?["total_sheet_count"], 1);
    assert!(state.session().document().data_sheet(&SheetId::new("extra")).is_none());
    assert_eq!(state.session().file_path(), Some(proj_path.as_path()));
    Ok(())
}

#[test]
fn r1_s12_05_append_duplicate_sheet_id_errors_without_overwriting_or_losing_undo() -> TestResult {
    let dir = TempDir::new_canonical("cb_r1_s12_05_dup_sheet")?;
    let a_path = dir.child("a.csv");
    let b_path = dir.child("b.csv");
    fs::write(&a_path, "X,Y\n1,2\n").map_err(|e| format!("write a.csv: {e}"))?;
    fs::write(&b_path, "X,Y\n50,60\n").map_err(|e| format!("write b.csv: {e}"))?;

    let mut state = McpServerState::new();
    run_tool_cases(
        &mut state,
        &[
            ToolCallCase {
                label: "enable",
                tool: "enable_toolset",
                args: json!({ "groups": ["table", "edit"] }),
                expect: ToolExpect::Ok,
                check: noop_check,
            },
            ToolCallCase {
                label: "open_a",
                tool: "open_file",
                args: json!({ "path": a_path.display().to_string() }),
                expect: ToolExpect::Ok,
                check: noop_check,
            },
            ToolCallCase {
                label: "edit_a",
                tool: "table_set_cell",
                args: json!({ "sheet_id": "a", "row": 0, "col": 0, "value": 42.0 }),
                expect: ToolExpect::Ok,
                check: noop_check,
            },
            ToolCallCase {
                label: "dup_append",
                tool: "open_file",
                args: json!({ "path": b_path.display().to_string(), "append": true, "sheet_id": "a" }),
                expect: ToolExpect::IsErrorCode("already_exists"),
                check: noop_check,
            },
        ],
    )?;

    assert_eq!(call_ok_json(&mut state, "doc_inspect", json!({}))?["total_sheet_count"], 1);
    assert_eq!(read_y_cell_number(&state, "a", 0, 0), Some(42.0));
    call_ok_json(&mut state, "edit_undo", json!({}))?;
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
    fs::write(&pzfx_path, pzfx_xml).map_err(|e| format!("write pzfx: {e}"))?;

    let mut zip = ZipWriter::new();
    zip.add_file("data.csv", b"X,Y\n1,10\n2,20\n".to_vec()).map_err(|e| format!("add csv to prism zip: {e}"))?;
    fs::write(&prism_path, zip.finish().map_err(|e| format!("finish prism zip: {e}"))?).map_err(|e| format!("write prism: {e}"))?;

    let mut state = McpServerState::new();
    for (path, fmt) in [(pzfx_path, "pzfx"), (prism_path, "prism")] {
        let res = call_ok_json(&mut state, "open_file", json!({ "path": path.display().to_string() }))?;
        assert_eq!((&res["opened"], &res["format"], &res["total_sheet_count"]), (&json!(true), &json!(fmt), &json!(1)));
        assert!(res["warnings"].is_array());
        assert_dirty_null_path(&mut state, 1)?;
    }
    Ok(())
}

#[test]
fn r1_s12_05_curvebook_unpacked_and_template_semantics_stay_accurate() -> TestResult {
    let dir = TempDir::new_canonical("cb_r1_s12_05_proj_tpl")?;
    let seed_csv = dir.child("seed.csv");
    let proj_path = dir.child("saved.curvebook");
    let unpacked_dir = dir.child("saved.curvebook.d");
    let tpl_path = dir.child("starter.cbtemplate");
    fs::write(&seed_csv, "X,Y\n1,2\n").map_err(|e| format!("write seed csv: {e}"))?;

    let mut seed_state = McpServerState::new();
    call_ok_json(&mut seed_state, "open_file", json!({ "path": seed_csv.display().to_string() }))?;
    save_project_file(&proj_path, seed_state.session().document()).map_err(|e| format!("save project: {e}"))?;
    save_project_unpacked_dir(seed_state.session().document(), &unpacked_dir).map_err(|e| format!("save unpacked: {e}"))?;
    save_template_file(&tpl_path, seed_state.session().document()).map_err(|e| format!("save template: {e}"))?;

    let mut state = McpServerState::new();
    call_ok_json(&mut state, "open_file", json!({ "path": proj_path.display().to_string() }))?;
    let proj_inspect = call_ok_json(&mut state, "doc_inspect", json!({}))?;
    assert_eq!((&proj_inspect["dirty"], &proj_inspect["file_path"]), (&json!(false), &json!(proj_path.display().to_string())));

    let unpacked_res = call_ok_json(&mut state, "open_file", json!({ "path": unpacked_dir.display().to_string() }))?;
    assert_eq!(unpacked_res["format"], "curvebook.d");
    let unpacked_inspect = call_ok_json(&mut state, "doc_inspect", json!({}))?;
    assert_eq!(unpacked_inspect["dirty"], false);
    assert_eq!(Path::new(unpacked_inspect["file_path"].as_str().ok_or("missing file_path")?), unpacked_dir.as_path());

    let tpl_res = call_ok_json(&mut state, "open_file", json!({ "path": tpl_path.display().to_string(), "title": "Instantiated Study" }))?;
    assert_eq!((&tpl_res["format"], &tpl_res["title"]), (&json!("cbtemplate"), &json!("Instantiated Study")));
    let tpl_inspect = call_ok_json(&mut state, "doc_inspect", json!({}))?;
    assert_eq!((&tpl_inspect["dirty"], &tpl_inspect["file_path"]), (&json!(false), &Value::Null));
    Ok(())
}

#[test]
fn r1_s12_05_workdir_guard_allows_open_and_append_while_keeping_dirty_and_undo() -> TestResult {
    let dir = TempDir::new_canonical("cb_r1_s12_05_workdir")?;
    let outside_dir = TempDir::new_canonical("cb_r1_s12_05_outside")?;
    let outside_csv = outside_dir.child("outside.csv");
    fs::write(dir.child("a.csv"), "X,Y\n1,2\n").map_err(|e| format!("write a.csv: {e}"))?;
    fs::write(dir.child("b.csv"), "X,Y\n3,4\n").map_err(|e| format!("write b.csv: {e}"))?;
    fs::write(&outside_csv, "X,Y\n9,9\n").map_err(|e| format!("write outside.csv: {e}"))?;

    let mut state = McpServerState::with_workdir(&dir.path).map_err(|e| format!("workdir guard: {e}"))?;
    run_tool_cases(
        &mut state,
        &[
            ToolCallCase { label: "enable", tool: "enable_toolset", args: json!({ "groups": ["edit"] }), expect: ToolExpect::Ok, check: noop_check },
            ToolCallCase { label: "open_a", tool: "open_file", args: json!({ "path": "a.csv" }), expect: ToolExpect::Ok, check: noop_check },
        ],
    )?;
    assert_dirty_null_path(&mut state, 1)?;

    call_ok_json(&mut state, "open_file", json!({ "path": "b.csv", "append": true, "sheet_id": "b" }))?;
    assert_dirty_null_path(&mut state, 2)?;

    run_tool_cases(
        &mut state,
        &[ToolCallCase {
            label: "blocked_outside",
            tool: "open_file",
            args: json!({ "path": outside_csv.display().to_string() }),
            expect: ToolExpect::IsError,
            check: noop_check,
        }],
    )?;
    assert_eq!(call_ok_json(&mut state, "doc_inspect", json!({}))?["total_sheet_count"], 2);
    call_ok_json(&mut state, "edit_undo", json!({}))?;
    assert_eq!(call_ok_json(&mut state, "doc_inspect", json!({}))?["total_sheet_count"], 1);
    Ok(())
}

#[test]
fn mcp_open_file_and_table_import_xlsx_enumerate_and_select_sheets() -> Result<(), String> {
    let dir = TempDir::new_canonical("cb_r17_1_mcp_xlsx")?;
    let xlsx_path = dir.child("study.xlsx");
    let bytes = ExportFixture::xlsx_zip(&[
        (
            "xl/workbook.xml",
            r#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheets><sheet name="PlateA" sheetId="1" r:id="rId1"/><sheet name="PlateB" sheetId="2" r:id="rId2"/></sheets>
</workbook>"#,
        ),
        (
            "xl/_rels/workbook.xml.rels",
            r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
  <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet2.xml"/>
</Relationships>"#,
        ),
        (
            "xl/worksheets/sheet1.xml",
            r#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>
  <row r="1"><c r="A1" t="inlineStr"><is><t>Dose</t></is></c><c r="B1" t="inlineStr"><is><t>Val</t></is></c></row>
  <row r="2"><c r="A2"><v>1</v></c><c r="B2"><v>10</v></c></row>
</sheetData></worksheet>"#,
        ),
        (
            "xl/worksheets/sheet2.xml",
            r#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>
  <row r="1"><c r="A1" t="inlineStr"><is><t>Ctrl</t></is></c><c r="B1" t="inlineStr"><is><t>Treated</t></is></c></row>
  <row r="2"><c r="A2"><v>3.5</v></c><c r="B2"><v>7.5</v></c></row>
</sheetData></worksheet>"#,
        ),
    ]);
    fs::write(&xlsx_path, &bytes).map_err(|e| format!("write xlsx: {e}"))?;

    let mut state = McpServerState::new();
    let list_res = call_ok_json(&mut state, "open_file", json!({ "path": xlsx_path.display().to_string(), "list_sheets": true }))?;
    assert_eq!(
        (&list_res["sheet_count"], &list_res["sheets"][0]["name"], &list_res["sheets"][1]["name"]),
        (&json!(2), &json!("PlateA"), &json!("PlateB"))
    );

    let open_res = call_ok_json(&mut state, "open_file", json!({ "path": xlsx_path.display().to_string(), "sheets": ["PlateB"] }))?;
    assert_eq!((&open_res["opened"], &open_res["format"]), (&json!(true), &json!("xlsx")));
    assert_eq!((state.session().document().data_sheets.len(), state.session().document().data_sheets[0].title.as_str()), (1, "PlateB"));
    let TableArchetype::Xy(xy) = &state.session().document().data_sheets[0].archetype else {
        return Err(String::from("expected XY archetype from PlateB"));
    };
    assert_eq!((&xy.x_cells[0][0], &xy.data_sets[0].cells[0][0]), (&Cell::number(3.5), &Cell::number(7.5)));

    call_ok_json(&mut state, "enable_toolset", json!({ "group": "table" }))?;
    let imp_res =
        call_ok_json(&mut state, "table_import_xlsx", json!({ "path": xlsx_path.display().to_string(), "sheet_indices": [0], "merge": true }))?;
    assert_eq!((&imp_res["command_id"], &imp_res["mutated"]), (&json!("table.importXlsx"), &json!(true)));
    assert_eq!(state.session().document().data_sheets.len(), 2);
    Ok(())
}

#[test]
fn mcp_table_import_xlsx_forwards_r17_7_options_and_preamble_info() -> Result<(), String> {
    let dir = TempDir::new_canonical("cb_r17_7_mcp_xlsx")?;
    let xlsx_path = dir.child("kinetic.xlsx");
    let bytes = ExportFixture::xlsx_zip(&[
        (
            "xl/workbook.xml",
            r#"<?xml version="1.0" encoding="UTF-8"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheets><sheet name="Kinetic" sheetId="1" r:id="rId1"/></sheets>
</workbook>"#,
        ),
        (
            "xl/_rels/workbook.xml.rels",
            r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
</Relationships>"#,
        ),
        (
            "xl/worksheets/sheet1.xml",
            r#"<?xml version="1.0" encoding="UTF-8"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>
  <row r="1"><c r="A1" t="inlineStr"><is><t>Assay: Dual Read</t></is></c></row>
  <row r="2"><c r="A2" t="inlineStr"><is><t>Channel</t></is></c><c r="B2" t="inlineStr"><is><t>Time</t></is></c><c r="C2" t="inlineStr"><is><t>A01</t></is></c></row>
  <row r="3"><c r="A3" t="inlineStr"><is><t>ChA</t></is></c><c r="B3"><v>0</v></c><c r="C3"><v>5</v></c></row>
  <row r="4"><c r="A4" t="inlineStr"><is><t>ChA</t></is></c><c r="B4"><v>10</v></c><c r="C4"><v>15</v></c></row>
  <row r="5"><c r="A5" t="inlineStr"><is><t>ChB</t></is></c><c r="B5"><v>0</v></c><c r="C5"><v>2</v></c></row>
  <row r="6"><c r="A6" t="inlineStr"><is><t>ChB</t></is></c><c r="B6"><v>10</v></c><c r="C6"><v>4</v></c></row>
</sheetData></worksheet>"#,
        ),
    ]);
    fs::write(&xlsx_path, &bytes).map_err(|e| format!("write xlsx: {e}"))?;

    let mut state = McpServerState::new();
    call_ok_json(&mut state, "enable_toolset", json!({ "group": "table" }))?;
    let imp_res = call_ok_json(
        &mut state,
        "table_import_xlsx",
        json!({ "path": xlsx_path.display().to_string(), "skip_rows": 1, "split_by_column": 0, "extract_preamble_info": true }),
    )?;
    assert_eq!((&imp_res["command_id"], &imp_res["mutated"]), (&json!("table.importXlsx"), &json!(true)));
    assert_eq!((state.session().document().data_sheets.len(), state.session().document().info_sheets.len()), (2, 1));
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
    let csv_msd = dir.child("data_msd.csv");
    fs::write(&csv_path, "X,Y\n1,10\n2,20\n").map_err(|e| e.to_string())?;
    fs::write(&csv_msd, "X,Y:Mean,Y:SD\n1,10,1.2\n2,20,2.3\n").map_err(|e| e.to_string())?;
    let mut state = McpServerState::new();
    run_tool_cases(
        &mut state,
        &[
            ToolCallCase {
                label: "subcol_none",
                tool: "open_file",
                args: json!({ "path": csv_path.display().to_string(), "subcolumn_mode": "none" }),
                expect: ToolExpect::Ok,
                check: noop_check,
            },
            ToolCallCase {
                label: "subcol_mean_sd",
                tool: "open_file",
                args: json!({ "path": csv_msd.display().to_string(), "subcolumn_mode": "mean_sd" }),
                expect: ToolExpect::Ok,
                check: noop_check,
            },
            ToolCallCase {
                label: "subcol_invalid",
                tool: "open_file",
                args: json!({ "path": csv_path.display().to_string(), "subcolumn_mode": "mean_invalid" }),
                expect: ToolExpect::InvalidParams,
                check: noop_check,
            },
        ],
    )?;

    let xlsx_path = dir.child("dose_study.xlsx");
    let xlsx = ExportFixture::xlsx_zip(&[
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

    call_ok_json(&mut state, "open_file", json!({ "path": xlsx_path.display().to_string() }))?;
    assert_eq!(state.session().document().title, "dose_study");
    call_ok_json(&mut state, "open_file", json!({ "path": xlsx_path.display().to_string(), "title": "Explicit Study Title" }))?;
    assert_eq!(state.session().document().title, "Explicit Study Title");
    call_ok_json(&mut state, "open_file", json!({ "path": xlsx_path.display().to_string(), "append": true }))?;
    assert!(state.session().document().data_sheets.len() >= 2);

    let seen = Arc::new(curvebook_platform::sync::Mutex::named("test.open_file_live", Vec::<Value>::new()));
    let seen_c = Arc::clone(&seen);
    let mut live = McpServerState::with_control_port(49814)?.with_control_handler(move |method, params| match method {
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
    call_ok_json(&mut live, "open_file", json!({ "path": heavy_path.display().to_string() }))?;
    call_ok_json(&mut live, "open_file", json!({ "path": xlsx_path.display().to_string(), "title": "Live Custom Title" }))?;

    let rec = seen.lock().map_err(|e| e.to_string())?;
    assert_eq!(rec.len(), 2);
    assert!(rec[0]["commands"][1]["params"].get("path").is_some() && rec[0]["commands"][1]["params"].get("csv").is_none());
    assert_eq!((&rec[1]["commands"][0]["params"]["title"], &rec[1]["commands"][1]["params"]["merge"]), (&json!("Live Custom Title"), &json!(true)));
    Ok(())
}

#[test]
fn open_file_explicit_delimiter_decimal_comma_title_policy_and_import_warnings() -> Result<(), String> {
    let dir = TempDir::new("open-file-wave3")?;
    let mut state = McpServerState::new();

    // 1. CB-1931: explicit `delimiter: ";"` and `"|"` still infer European decimal comma + dot thousands.
    let semi_csv = dir.child("eu_semi.csv");
    fs::write(&semi_csv, "X;Y\n1.234,5;0,5\n1.234;2,5\n").map_err(|e| e.to_string())?;
    call_ok_json(&mut state, "open_file", json!({ "path": semi_csv.display().to_string(), "delimiter": ";", "sheet_id": "eu_s" }))?;
    let ds = state.session().document().data_sheet(&SheetId::new("eu_s")).ok_or("missing eu_s")?;
    let TableArchetype::Xy(xy) = &ds.archetype else {
        return Err(String::from("expected XY sheet"));
    };
    assert_eq!(xy.x_cells[0][0].active_number(), Some(1234.5));
    assert_eq!(xy.data_sets[0].cells[0][0].active_number(), Some(0.5));
    assert_eq!(xy.x_cells[1][0].active_number(), Some(1234.0));
    assert_eq!(xy.data_sets[0].cells[1][0].active_number(), Some(2.5));

    let pipe_csv = dir.child("eu_pipe.csv");
    fs::write(&pipe_csv, "X|Y\n1.234,5|0,5\n1.234|2,5\n").map_err(|e| e.to_string())?;
    call_ok_json(&mut state, "open_file", json!({ "path": pipe_csv.display().to_string(), "delimiter": "|", "sheet_id": "eu_p" }))?;
    let ds_p = state.session().document().data_sheet(&SheetId::new("eu_p")).ok_or("missing eu_p")?;
    let TableArchetype::Xy(xy_p) = &ds_p.archetype else {
        return Err(String::from("expected XY pipe sheet"));
    };
    assert_eq!(xy_p.x_cells[0][0].active_number(), Some(1234.5));
    assert_eq!(xy_p.data_sets[0].cells[0][0].active_number(), Some(0.5));

    // 2. CB-1934: `open_file` forwards `table.importCsv` command warnings (e.g. elapsed-time `0:05:00` in XY X).
    let time_csv = dir.child("elapsed.csv");
    fs::write(&time_csv, "Time,Signal\n0:05:00,10.0\n0:10:00,20.0\n").map_err(|e| e.to_string())?;
    let time_res = call_ok_json(&mut state, "open_file", json!({ "path": time_csv.display().to_string(), "sheet_id": "t_xy" }))?;
    let warns = time_res["warnings"].as_array().ok_or_else(|| format!("expected warnings array in {time_res}"))?;
    assert!(warns.iter().any(|w| w.as_str().is_some_and(|s| s.contains("convert_x_time_unit"))), "missing convert_x_time_unit warning: {warns:?}");

    // 3. CB-1933: `title` applies to `.pzfx` without `append`, and rejects formats/modes where `title` has no effect.
    let pzfx_path = dir.child("study.pzfx");
    let pzfx_bytes = curvebook_format::export_pzfx_bytes(state.session().document()).map_err(|e| e.to_string())?.bytes;
    fs::write(&pzfx_path, pzfx_bytes).map_err(|e| e.to_string())?;
    let pzfx_res = call_ok_json(&mut state, "open_file", json!({ "path": pzfx_path.display().to_string(), "title": "Named PZFX Study" }))?;
    assert_eq!(pzfx_res["title"], json!("Named PZFX Study"));
    assert_eq!(state.session().document().title, "Named PZFX Study");

    let proj_path = dir.child("saved.curvebook");
    call_ok_json(&mut state, "save_file", json!({ "path": proj_path.display().to_string() }))?;
    let err_native = call_tool(&mut state, "open_file", json!({ "path": proj_path.display().to_string(), "title": "Ignored" }));
    assert!(
        matches!(err_native, Err(curvebook_mcp::ToolCallError::InvalidParams(_))),
        "expected InvalidParams for curvebook + title, got {err_native:?}"
    );
    let err_append_pzfx = call_tool(&mut state, "open_file", json!({ "path": pzfx_path.display().to_string(), "append": true, "title": "Ignored" }));
    assert!(
        matches!(err_append_pzfx, Err(curvebook_mcp::ToolCallError::InvalidParams(_))),
        "expected InvalidParams for pzfx append + title, got {err_append_pzfx:?}"
    );
    Ok(())
}

#[test]
fn open_file_refuses_format_inapplicable_options() -> Result<(), String> {
    let dir = TempDir::new("open-file-inapplicable")?;
    let mut state = McpServerState::new();

    let csv_path = dir.child("data.csv");
    fs::write(&csv_path, "X,Y\n1,2\n3,4\n").map_err(|e| e.to_string())?;
    call_ok_json(&mut state, "open_file", json!({ "path": csv_path.display().to_string() }))?;

    let proj_path = dir.child("study.curvebook");
    call_ok_json(&mut state, "save_file", json!({ "path": proj_path.display().to_string() }))?;
    let tpl_path = dir.child("study.cbtemplate");
    call_ok_json(&mut state, "save_file", json!({ "path": tpl_path.display().to_string() }))?;
    let pzfx_path = dir.child("study.pzfx");
    call_ok_json(&mut state, "save_file", json!({ "path": pzfx_path.display().to_string() }))?;
    let archive_path = dir.child("study.prism");
    call_ok_json(&mut state, "save_file", json!({ "path": archive_path.display().to_string() }))?;

    let xlsx_path = dir.child("book.xlsx");
    let mut zip = curvebook_format::ZipWriter::new();
    zip.add_file(
        "xl/workbook.xml",
        b"<?xml version=\"1.0\"?><workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><sheets><sheet name=\"S1\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>".to_vec(),
    )
    .map_err(|e| e.to_string())?;
    zip.add_file(
        "xl/_rels/workbook.xml.rels",
        b"<?xml version=\"1.0\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet1.xml\"/></Relationships>".to_vec(),
    )
    .map_err(|e| e.to_string())?;
    zip.add_file(
        "xl/worksheets/sheet1.xml",
        b"<?xml version=\"1.0\"?><worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><sheetData><row r=\"1\"><c r=\"A1\"><v>1</v></c></row></sheetData></worksheet>".to_vec(),
    )
    .map_err(|e| e.to_string())?;
    fs::write(&xlsx_path, zip.finish().map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;

    let csv_s = csv_path.display().to_string();
    let xlsx_s = xlsx_path.display().to_string();
    let proj_s = proj_path.display().to_string();
    let tpl_s = tpl_path.display().to_string();
    let pzfx_s = pzfx_path.display().to_string();
    let archive_s = archive_path.display().to_string();

    let rejected = [
        ("csv_sheets", json!({ "path": csv_s, "sheets": ["S1"] })),
        ("csv_sheet_indices", json!({ "path": csv_s, "sheet_indices": [0] })),
        ("csv_has_header", json!({ "path": csv_s, "has_header": false })),
        ("csv_header_rows", json!({ "path": csv_s, "header_rows": 2 })),
        ("csv_has_row_titles", json!({ "path": csv_s, "has_row_titles": true })),
        ("xlsx_delimiter", json!({ "path": xlsx_s, "delimiter": ";" })),
        ("xlsx_sheet_id", json!({ "path": xlsx_s, "sheet_id": "s1" })),
        ("curvebook_delimiter", json!({ "path": proj_s, "delimiter": "," })),
        ("curvebook_target_kind", json!({ "path": proj_s, "target_kind": "xy" })),
        ("curvebook_subcolumn_mode", json!({ "path": proj_s, "subcolumn_mode": "single" })),
        ("curvebook_sheet_id", json!({ "path": proj_s, "sheet_id": "s1" })),
        ("curvebook_has_header", json!({ "path": proj_s, "has_header": true })),
        ("cbtemplate_target_kind", json!({ "path": tpl_s, "target_kind": "column" })),
        ("pzfx_sheets", json!({ "path": pzfx_s, "sheets": ["S1"] })),
        ("pzfx_target_kind", json!({ "path": pzfx_s, "target_kind": "xy" })),
        ("archive_subcolumn_mode", json!({ "path": archive_s, "subcolumn_mode": "mean_sd" })),
        ("archive_has_row_titles", json!({ "path": archive_s, "has_row_titles": true })),
    ];
    for (label, args) in rejected {
        let res = call_tool(&mut state, "open_file", args);
        assert!(
            matches!(res, Err(curvebook_mcp::ToolCallError::InvalidParams(_))),
            "{label}: expected InvalidParams for inapplicable open_file option, got {res:?}"
        );
    }

    // Explicit `null` for an inapplicable optional field stays ignored (treated as absent).
    call_ok_json(&mut state, "open_file", json!({ "path": proj_path.display().to_string(), "delimiter": null, "sheets": null }))?;
    Ok(())
}

fn export_graph(state: &mut McpServerState, format: &str) -> ToolCallResult {
    call_tool(state, "export", json!({ "format": format, "sheet_id": "g" })).unwrap_or_else(|e| panic!("export {format}: {e:?}"))
}

#[test]
fn export_tool_reports_pending_fit_warning() {
    let mut st = ExportFixture::pending_fit_graph(ResultStatus::Dirty).unwrap();
    for format in ["svg", "pdf", "png"] {
        let result = export_graph(&mut st, format);
        assert!(!result.is_error, "{format}: {result:?}");
        let sc = result.structured_content.as_ref().expect("structured_content");
        assert_eq!(sc["format"], json!(format), "{format}: structured_content missing format: {sc}");
        assert_eq!(sc["sheet_id"], json!("g"), "{format}: structured_content missing sheet_id: {sc}");
        assert!(sc["bytes_len"].as_u64().is_some_and(|n| n > 0), "{format}: structured_content missing bytes_len: {sc}");
        let warnings = sc.get("warnings").and_then(|v| v.as_array()).cloned().unwrap_or_default();
        assert!(warnings.iter().any(|w| w["code"] == json!("pending_regression_result")), "{format}: {warnings:?}");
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
    let mut st = ExportFixture::pending_fit_graph(ResultStatus::UpToDate).unwrap();
    let result = export_graph(&mut st, "svg");
    assert!(!result.is_error, "inline SVG must succeed: {result:?}");
    let svg_text = match result.content.first() {
        Some(ContentBlock::Text { text }) => text,
        other => panic!("expected raw SVG text block, got {other:?}"),
    };
    assert!(svg_text.contains("<svg"), "content[0].text must keep raw SVG markup");
    let sc = result.structured_content.as_ref().expect("inline SVG must populate metadata structuredContent");
    assert_eq!(sc, &json!({ "format": "svg", "sheet_id": "g", "bytes_len": svg_text.len() }));
    assert!(sc.get("warnings").is_none());
    assert!(!result.content.iter().any(|b| matches!(b, ContentBlock::Text { text } if text.contains("Figure warnings"))));

    // Inline CSV and TSV exports also populate metadata-only structuredContent while keeping raw delimited text in content[0].text.
    for (fmt, sep) in [("csv", ","), ("tsv", "\t")] {
        let tab = call_tool(&mut st, "export", json!({ "format": fmt, "sheet_id": "d" })).expect("tabular inline export");
        assert!(!tab.is_error, "{fmt}: {tab:?}");
        let text = match tab.content.first() {
            Some(ContentBlock::Text { text }) => text,
            other => panic!("{fmt}: expected text block, got {other:?}"),
        };
        assert!(text.contains(sep), "{fmt}: content[0].text should contain delimiter {sep:?}: {text:?}");
        let tab_sc = tab.structured_content.as_ref().expect("tabular structuredContent");
        assert_eq!(tab_sc, &json!({ "format": fmt, "sheet_id": "d", "bytes_len": text.len() }));
    }
}

#[test]
fn gap_06_01_live_attach_export_with_path_forwards_figure_warnings() {
    let out_dir = TempDir::new("gap_06_01_live_export").unwrap();
    let mut st = McpServerState::with_control_port(49861).unwrap().with_control_handler(|method, params| {
        assert_eq!(method, "doc.export");
        Ok(json!({
            "exported": true,
            "format": params.get("format").and_then(Value::as_str).unwrap_or("svg"),
            "sheet_id": "g",
            "path": params.get("path").and_then(Value::as_str).unwrap_or_default(),
            "bytes_written": 256,
            "warnings": [{ "code": "pending_regression_result", "message": "Series 'Y' regression overlay from 'fit' was omitted because the analysis is pending recalculation." }]
        }))
    });

    for (format, path_key) in [("svg", "path"), ("pdf", "output_path"), ("png", "path")] {
        let dest = out_dir.child(&format!("figure.{format}"));
        let result = call_tool(&mut st, "export", json!({ "format": format, "sheet_id": "g", path_key: dest.display().to_string() }))
            .unwrap_or_else(|e| panic!("live export {format}: {e:?}"));
        assert!(!result.is_error, "{format}: {result:?}");
        let sc = result.structured_content.as_ref().expect("live file export structured_content");
        assert_eq!((&sc["exported"], &sc["mode"], &sc["bytes_written"]), (&json!(true), &json!("live_attach"), &json!(256)));
        assert!(
            sc.get("warnings").and_then(Value::as_array).is_some_and(|w| w.iter().any(|item| item["code"] == json!("pending_regression_result")))
        );
        assert!(result.content.iter().any(
            |b| matches!(b, ContentBlock::Text { text } if text.contains("Figure warnings (1):") && text.contains("pending_regression_result"))
        ));
    }

    let mut clean = McpServerState::with_control_port(49862).unwrap().with_control_handler(|method, params| {
        assert_eq!(method, "doc.export");
        Ok(json!({ "exported": true, "format": "svg", "sheet_id": "g", "path": params["path"], "bytes_written": 128, "warnings": [] }))
    });
    let clean_res =
        call_tool(&mut clean, "export", json!({ "format": "svg", "sheet_id": "g", "path": out_dir.child("clean.svg").display().to_string() }))
            .unwrap();
    assert!(!clean_res.is_error);
    assert!(clean_res.structured_content.as_ref().expect("clean sc").get("warnings").is_none());
    assert!(!clean_res.content.iter().any(|b| matches!(b, ContentBlock::Text { text } if text.contains("Figure warnings"))));
}

#[test]
fn r1_s12_03_mcp_save_without_path_refuses_after_project_new_and_preserves_old_file() -> TestResult {
    let dir = TempDir::new("save-guard")?;
    let (path_a, path_b, path_tpl) = (dir.child("A.curvebook"), dir.child("B.curvebook"), dir.child("tpl.cbtemplate"));

    let mut seed = Session::from_document(ProjectDocument::new("Original A").map_err(|e| e.to_string())?);
    seed.execute("sheet.createData", json!({ "sheet_id": "d1", "title": "Sentinel Data", "rows": 2, "cols": 1 })).map_err(|e| e.to_string())?;
    seed.execute("table.setCells", json!({ "sheet_id": "d1", "edits": [{ "row": 0, "col": 0, "value": 123.456 }] })).map_err(|e| e.to_string())?;
    let saved_a = seed.execute("project.save", json!({ "path": path_a.to_string_lossy(), "return_bytes": true })).map_err(|e| e.to_string())?;
    let bytes_b64 = saved_a.payload.get("bytes_base64").and_then(Value::as_str).ok_or("missing bytes_base64")?.to_owned();
    seed.execute("project.saveTemplate", json!({ "path": path_tpl.to_string_lossy() })).map_err(|e| e.to_string())?;

    let mut seed_b = Session::from_document(ProjectDocument::new("Original B").map_err(|e| e.to_string())?);
    seed_b.execute("project.save", json!({ "path": path_b.to_string_lossy() })).map_err(|e| e.to_string())?;
    let original_a_bytes = fs::read(&path_a).map_err(|e| format!("read A.curvebook: {e}"))?;

    let mut state = McpServerState::new();
    let open_a_str = path_a.to_string_lossy().into_owned();

    // Cases that clear `file_path` so subsequent `save_file {}` must refuse with InvalidParams and preserve A.curvebook:
    for (label, tool, args) in [
        ("project_new", "command_run", json!({ "command_id": "project.new", "params": { "title": "Brand New" } })),
        (
            "batch_new",
            "command_batch",
            json!({ "commands": [{ "command_id": "sheet.createData", "params": { "sheet_id": "extra" } }, { "command_id": "project.new", "params": { "title": "Cleared In Batch" } }] }),
        ),
        (
            "instantiate_tpl",
            "command_run",
            json!({ "command_id": "project.instantiateTemplate", "params": { "path": path_tpl.to_string_lossy(), "title": "Tpl" } }),
        ),
        ("open_bytes", "command_run", json!({ "command_id": "project.open", "params": { "bytes_base64": bytes_b64 } })),
    ] {
        call_ok_json(&mut state, "open_file", json!({ "path": open_a_str }))?;
        let before = call_ok_json(&mut state, "doc_inspect", json!({}))?;
        assert!(before["file_path"].as_str().is_some(), "{label}: expected file_path after open_file");
        call_ok_json(&mut state, tool, args)?;
        assert_eq!(call_ok_json(&mut state, "doc_inspect", json!({}))?["file_path"], Value::Null, "{label}: expected file_path null");
        run_tool_cases(
            &mut state,
            &[ToolCallCase { label, tool: "save_file", args: json!({}), expect: ToolExpect::InvalidParams, check: noop_check }],
        )?;
        assert_eq!(fs::read(&path_a).map_err(|e| e.to_string())?, original_a_bytes, "{label}: A.curvebook was modified");
    }

    // Switching to B.curvebook via `project.open { path: B }` saves to B, never A.
    call_ok_json(&mut state, "open_file", json!({ "path": open_a_str }))?;
    run_command_steps(&mut state, &[("project.open", json!({ "path": path_b.to_string_lossy() }))])?;
    let expected_b = path_b.to_string_lossy().into_owned();
    assert_eq!(call_ok_json(&mut state, "doc_inspect", json!({}))?["file_path"].as_str(), Some(expected_b.as_str()));
    call_ok_json(&mut state, "save_file", json!({}))?;
    assert_eq!(fs::read(&path_a).map_err(|e| e.to_string())?, original_a_bytes);
    Ok(())
}

#[test]
fn save_file_and_export_refuse_extension_mismatch_archive_overwrite_and_newer_files() -> TestResult {
    use curvebook_format::ZipWriter;

    let dir = TempDir::new_canonical("cb089-save-guard")?;
    let study_path = dir.child("study.curvebook");
    let data_pzfx_path = dir.child("data.pzfx");

    let mut state = McpServerState::with_workdir(&dir.path).map_err(|e| e.to_string())?;
    run_command_steps(
        &mut state,
        &[
            ("sheet.createData", json!({ "sheet_id": "c1", "title": "Data", "kind": "Column", "rows": 2, "cols": 2 })),
            ("table.setCells", json!({ "sheet_id": "c1", "edits": [{ "row": 0, "col": 0, "value": 1.0 }, { "row": 0, "col": 1, "value": 10.0 }] })),
        ],
    )?;

    call_ok_json(&mut state, "save_file", json!({ "path": "study.curvebook" }))?;
    let original_bytes = fs::read(&study_path).map_err(|e| format!("read study.curvebook: {e}"))?;
    assert!(original_bytes.starts_with(b"PK"), "expected ZIP archive header");
    assert_eq!(state.session().file_path(), Some(study_path.as_path()));
    assert!(!state.session().is_dirty());

    // Make session dirty so we also verify dirty/file_path state stays untouched on refused overwrites.
    run_command_steps(&mut state, &[("table.setCells", json!({ "sheet_id": "c1", "edits": [{ "row": 1, "col": 0, "value": 2.0 }] }))])?;
    assert!(state.session().is_dirty());

    run_tool_cases(
        &mut state,
        &[
            ToolCallCase {
                label: "save_study_as_pzfx",
                tool: "save_file",
                args: json!({ "path": "study.curvebook", "format": "pzfx" }),
                expect: ToolExpect::InvalidParams,
                check: noop_check,
            },
            ToolCallCase {
                label: "save_study_as_archive",
                tool: "save_file",
                args: json!({ "path": "study.curvebook", "format": DESC_PRISM.id }),
                expect: ToolExpect::InvalidParams,
                check: noop_check,
            },
            ToolCallCase {
                label: "save_study_as_cbtemplate",
                tool: "save_file",
                args: json!({ "path": "study.curvebook", "format": "cbtemplate" }),
                expect: ToolExpect::InvalidParams,
                check: noop_check,
            },
            ToolCallCase {
                label: "export_csv_to_study",
                tool: "export",
                args: json!({ "format": "csv", "sheet_id": "c1", "output_path": "study.curvebook" }),
                expect: ToolExpect::InvalidParams,
                check: noop_check,
            },
            ToolCallCase {
                label: "export_pzfx_to_study",
                tool: "export",
                args: json!({ "format": "pzfx", "output_path": "study.curvebook" }),
                expect: ToolExpect::InvalidParams,
                check: noop_check,
            },
            ToolCallCase {
                label: "save_pzfx_path_as_curvebook",
                tool: "save_file",
                args: json!({ "path": "data.pzfx", "format": "curvebook" }),
                expect: ToolExpect::InvalidParams,
                check: noop_check,
            },
            ToolCallCase {
                label: "export_csv_to_png_mismatch",
                tool: "export",
                args: json!({ "format": "csv", "sheet_id": "c1", "output_path": "out.png" }),
                expect: ToolExpect::InvalidParams,
                check: noop_check,
            },
        ],
    )?;

    assert_eq!(fs::read(&study_path).map_err(|e| e.to_string())?, original_bytes, "study.curvebook must be untouched");
    assert!(!data_pzfx_path.exists(), "data.pzfx must not be written");
    assert_eq!(state.session().file_path(), Some(study_path.as_path()));
    assert!(state.session().is_dirty());

    // Renamed existing native archive cannot be overwritten even when extension matches the foreign/export format.
    let disguised_pzfx = dir.child("disguised.pzfx");
    let disguised_csv = dir.child("disguised.csv");
    fs::write(&disguised_pzfx, &original_bytes).map_err(|e| e.to_string())?;
    fs::write(&disguised_csv, &original_bytes).map_err(|e| e.to_string())?;
    run_tool_cases(
        &mut state,
        &[
            ToolCallCase {
                label: "save_pzfx_over_disguised_archive",
                tool: "save_file",
                args: json!({ "path": "disguised.pzfx", "format": "pzfx" }),
                expect: ToolExpect::IsErrorCode("bad_input"),
                check: noop_check,
            },
            ToolCallCase {
                label: "export_csv_over_disguised_archive",
                tool: "export",
                args: json!({ "format": "csv", "sheet_id": "c1", "output_path": "disguised.csv" }),
                expect: ToolExpect::IsErrorCode("bad_input"),
                check: noop_check,
            },
        ],
    )?;
    assert_eq!(fs::read(&disguised_pzfx).map_err(|e| e.to_string())?, original_bytes);
    assert_eq!(fs::read(&disguised_csv).map_err(|e| e.to_string())?, original_bytes);

    // Newer-file guard prevents overwriting a future-schema `.curvebook` archive in both headless and live-attach modes.
    let mut zip = ZipWriter::new();
    zip.add_file("manifest.json", br#"{"format_magic":"curvebook-archive","schema_version":999}"#.to_vec()).map_err(|e| e.to_string())?;
    let future_bytes = zip.finish().map_err(|e| e.to_string())?;
    let future_path = dir.child("future.curvebook");
    fs::write(&future_path, &future_bytes).map_err(|e| e.to_string())?;
    run_tool_cases(
        &mut state,
        &[ToolCallCase {
            label: "save_over_newer_archive_headless",
            tool: "save_file",
            args: json!({ "path": "future.curvebook" }),
            expect: ToolExpect::IsErrorCode("unsupported_version"),
            check: noop_check,
        }],
    )?;
    assert_eq!(fs::read(&future_path).map_err(|e| e.to_string())?, future_bytes);

    let mut live_state = McpServerState::with_control_port(49871)?
        .with_control_handler(|method, _params| Err(format!("live_state should reject newer/mismatched saves before calling {method}")));
    run_tool_cases(
        &mut live_state,
        &[
            ToolCallCase {
                label: "live_save_pzfx_over_curvebook",
                tool: "save_file",
                args: json!({ "path": study_path.display().to_string(), "format": "pzfx" }),
                expect: ToolExpect::InvalidParams,
                check: noop_check,
            },
            ToolCallCase {
                label: "live_save_over_newer_archive",
                tool: "save_file",
                args: json!({ "path": future_path.display().to_string() }),
                expect: ToolExpect::IsErrorCode("unsupported_version"),
                check: noop_check,
            },
        ],
    )?;
    assert_eq!(fs::read(&future_path).map_err(|e| e.to_string())?, future_bytes);

    // Reopening `study.curvebook` still works cleanly.
    let mut reopen_state = McpServerState::with_workdir(&dir.path).map_err(|e| e.to_string())?;
    call_ok_json(&mut reopen_state, "open_file", json!({ "path": "study.curvebook" }))?;
    Ok(())
}

#[test]
fn headless_open_file_takes_native_project_fingerprint_from_the_parsed_bytes() -> TestResult {
    // CB-1111: headless `open_file` parsed the archive and then re-read the file to fingerprint
    // it, so an external save during the parse was fingerprinted as ours and later overwritten.
    // It now opens through the engine's `project.open`, which fingerprints the bytes it parsed.
    let dir = TempDir::new_canonical("cb1111-open-fingerprint")?;
    let study_path = dir.child("study.curvebook");
    let mut writer = McpServerState::with_workdir(&dir.path).map_err(|e| e.to_string())?;
    run_command_steps(&mut writer, &[("sheet.createData", json!({ "sheet_id": "c1", "title": "Data", "kind": "Column", "rows": 2, "cols": 2 }))])?;
    call_ok_json(&mut writer, "save_file", json!({ "path": "study.curvebook" }))?;

    let mut state = McpServerState::with_workdir(&dir.path).map_err(|e| e.to_string())?;
    let opened = call_ok_json(&mut state, "open_file", json!({ "path": "study.curvebook" }))?;
    assert_eq!((&opened["opened"], &opened["format"], &opened["total_sheet_count"]), (&json!(true), &json!("curvebook"), &json!(1)));
    let mut engine_session = curvebook_engine::Session::new();
    engine_session.execute("project.open", json!({ "path": study_path.display().to_string() })).map_err(|e| e.to_string())?;
    assert_eq!(state.session().file_fingerprint(), engine_session.file_fingerprint(), "same fingerprint as engine project.open");
    assert!(state.session().file_fingerprint().is_some());
    assert_eq!((state.session().undo_depth(), state.session().is_dirty()), (0, false), "a freshly opened project has no history");

    // An external save after the open is detected as a conflict on the next path-less save.
    engine_session
        .execute("table.setCells", json!({ "sheet_id": "c1", "edits": [{ "row": 1, "col": 0, "value": 99.0 }] }))
        .map_err(|e| e.to_string())?;
    engine_session.execute("project.save", json!({ "path": study_path.display().to_string() })).map_err(|e| e.to_string())?;
    let external_bytes = fs::read(&study_path).map_err(|e| e.to_string())?;
    run_command_steps(&mut state, &[("table.setCells", json!({ "sheet_id": "c1", "edits": [{ "row": 0, "col": 1, "value": 42.0 }] }))])?;
    run_tool_cases(
        &mut state,
        &[ToolCallCase {
            label: "open_file_then_external_save_conflicts",
            tool: "save_file",
            args: json!({}),
            expect: ToolExpect::IsErrorCode("conflict"),
            check: noop_check,
        }],
    )?;
    assert_eq!(fs::read(&study_path).map_err(|e| e.to_string())?, external_bytes);
    Ok(())
}

#[test]
fn save_file_and_export_enforce_fingerprints_readonly_and_dirty_preservation_headless_and_live() -> TestResult {
    let dir = TempDir::new_canonical("r30-1-mcp-guard")?;
    let study_path = dir.child("study.curvebook");
    let mut state = McpServerState::with_workdir(&dir.path).map_err(|e| e.to_string())?;
    run_command_steps(
        &mut state,
        &[
            ("sheet.createData", json!({ "sheet_id": "c1", "title": "Data", "kind": "Column", "rows": 2, "cols": 2 })),
            ("table.setCells", json!({ "sheet_id": "c1", "edits": [{ "row": 0, "col": 0, "value": 1.0 }] })),
        ],
    )?;
    call_ok_json(&mut state, "save_file", json!({ "path": "study.curvebook" }))?;
    assert!(!state.session().is_dirty());

    // External session modifies study.curvebook on disk.
    let mut external = curvebook_engine::Session::new();
    external.execute("project.open", json!({ "path": study_path.display().to_string() })).map_err(|e| e.to_string())?;
    external.execute("table.setCells", json!({ "sheet_id": "c1", "edits": [{ "row": 1, "col": 0, "value": 99.0 }] })).map_err(|e| e.to_string())?;
    external.execute("project.save", json!({ "path": study_path.display().to_string() })).map_err(|e| e.to_string())?;
    let external_bytes = fs::read(&study_path).map_err(|e| e.to_string())?;

    // Headless MCP edits and attempts save_file without overwrite -> conflict, external bytes preserved, dirty kept.
    run_command_steps(&mut state, &[("table.setCells", json!({ "sheet_id": "c1", "edits": [{ "row": 0, "col": 1, "value": 42.0 }] }))])?;
    assert!(state.session().is_dirty());
    run_tool_cases(
        &mut state,
        &[ToolCallCase {
            label: "headless_save_external_conflict",
            tool: "save_file",
            args: json!({ "path": "study.curvebook" }),
            expect: ToolExpect::IsErrorCode("conflict"),
            check: noop_check,
        }],
    )?;
    assert_eq!(fs::read(&study_path).map_err(|e| e.to_string())?, external_bytes);
    assert!(state.session().is_dirty());

    // Non-project exports / template save never clear dirty state.
    call_ok_json(&mut state, "save_file", json!({ "path": "tpl.cbtemplate" }))?;
    call_ok_json(&mut state, "save_file", json!({ "path": "out.pzfx", "format": "pzfx" }))?;
    call_ok_json(&mut state, "export", json!({ "format": "csv", "sheet_id": "c1", "output_path": "out.csv" }))?;
    assert!(state.session().is_dirty(), "template/pzfx/csv exports must preserve dirty state");

    // Explicit overwrite succeeds and clears dirty state.
    call_ok_json(&mut state, "save_file", json!({ "path": "study.curvebook", "overwrite": true }))?;
    assert!(!state.session().is_dirty());

    // Read-only target refused for save_file and export.
    let mut perms = fs::metadata(&study_path).map_err(|e| e.to_string())?.permissions();
    perms.set_readonly(true);
    fs::set_permissions(&study_path, perms).map_err(|e| e.to_string())?;
    let csv_out = dir.child("out.csv");
    let mut csv_perms = fs::metadata(&csv_out).map_err(|e| e.to_string())?.permissions();
    csv_perms.set_readonly(true);
    fs::set_permissions(&csv_out, csv_perms).map_err(|e| e.to_string())?;
    run_tool_cases(
        &mut state,
        &[
            ToolCallCase {
                label: "headless_save_readonly_conflict",
                tool: "save_file",
                args: json!({ "path": "study.curvebook", "overwrite": true }),
                expect: ToolExpect::IsErrorCode("conflict"),
                check: noop_check,
            },
            ToolCallCase {
                label: "headless_export_readonly_conflict",
                tool: "export",
                args: json!({ "format": "csv", "sheet_id": "c1", "output_path": "out.csv" }),
                expect: ToolExpect::IsErrorCode("conflict"),
                check: noop_check,
            },
        ],
    )?;

    // Live-attach MCP forwards `overwrite: true` to `project.save`.
    let saw_overwrite = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let saw_overwrite_clone = std::sync::Arc::clone(&saw_overwrite);
    let live_target = dir.child("live_out.curvebook");
    let mut live_state = McpServerState::with_control_port(49872)?.with_control_handler(move |method, params| {
        if method == "engine.execute" && params.get("command_id").and_then(|v| v.as_str()) == Some("project.save") {
            if params.pointer("/params/overwrite").and_then(|v| v.as_bool()) == Some(true) {
                saw_overwrite_clone.store(true, std::sync::atomic::Ordering::SeqCst);
            }
            return Ok(json!({ "ok": true, "payload": { "path": live_target.display().to_string() } }));
        }
        Ok(json!({ "schema_version": 1, "counts": { "total": 1 } }))
    });
    call_ok_json(&mut live_state, "save_file", json!({ "path": dir.child("live_out.curvebook").display().to_string(), "overwrite": true }))?;
    assert!(saw_overwrite.load(std::sync::atomic::Ordering::SeqCst), "live-attach save_file must forward overwrite: true");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = fs::set_permissions(&study_path, fs::Permissions::from_mode(0o644));
        let _ = fs::set_permissions(&csv_out, fs::Permissions::from_mode(0o644));
    }
    Ok(())
}

#[test]
fn export_supports_jpg_transparent_bg_grayscale_and_outline_text_options() -> TestResult {
    let dir = TempDir::new("mcp-export-parity")?;
    let mut state = McpServerState::with_workdir(dir.path()).map_err(|e| e.to_string())?;
    call_ok_json(&mut state, "command_run", json!({ "command_id": "sheet.createData", "params": { "sheet_id": "d1", "rows": 3, "cols": 2 } }))?;
    call_ok_json(
        &mut state,
        "command_run",
        json!({ "command_id": "table.paste", "params": { "sheet_id": "d1", "start_row": 0, "start_col": 0, "text": "1\t2\n2\t4\n3\t6" } }),
    )?;
    call_ok_json(&mut state, "command_run", json!({ "command_id": "graph.create", "params": { "sheet_id": "g1", "data_sheet_id": "d1" } }))?;

    // Inline JPEG export returns image/jpeg content block + metadata.
    let jpg_inline = call_tool(
        &mut state,
        "export",
        json!({ "format": "jpg", "sheet_id": "g1", "width_px": 240, "height_px": 180, "dpi": 96, "jpeg_quality": 85, "grayscale": true }),
    )
    .map_err(|e| format!("{e:?}"))?;
    assert!(!jpg_inline.is_error, "inline jpg failed: {jpg_inline:?}");
    assert!(
        jpg_inline.content.iter().any(|b| matches!(b, ContentBlock::Image { mime_type, data } if mime_type == "image/jpeg" && !data.is_empty())),
        "expected image/jpeg block: {jpg_inline:?}"
    );
    assert_eq!(jpg_inline.structured_content.as_ref().and_then(|v| v.get("format")), Some(&json!("jpg")));

    // File JPEG export accepts both .jpg and .jpeg extensions.
    for name in ["fig.jpg", "fig.jpeg"] {
        let out = call_ok_json(&mut state, "export", json!({ "format": "jpg", "sheet_id": "g1", "output_path": name, "jpeg_quality": 90 }))?;
        assert_eq!(out["exported"], json!(true));
        let bytes = fs::read(dir.child(name)).map_err(|e| e.to_string())?;
        assert!(bytes.starts_with(&[0xFF, 0xD8, 0xFF]), "{name} must have JPEG SOI header");
    }

    // Transparent PNG and outlined SVG/PDF succeed.
    let png_trans = call_tool(&mut state, "export", json!({ "format": "png", "sheet_id": "g1", "transparent_bg": true, "grayscale": true }))
        .map_err(|e| format!("{e:?}"))?;
    assert!(!png_trans.is_error, "transparent png failed: {png_trans:?}");

    let svg_out = call_tool(&mut state, "export", json!({ "format": "svg", "sheet_id": "g1", "transparent_bg": true, "svg_outline_text": true }))
        .map_err(|e| format!("{e:?}"))?;
    assert!(!svg_out.is_error, "svg_outline_text failed: {svg_out:?}");

    let pdf_out =
        call_tool(&mut state, "export", json!({ "format": "pdf", "sheet_id": "g1", "pdf_outline_text": true })).map_err(|e| format!("{e:?}"))?;
    assert!(!pdf_out.is_error, "pdf_outline_text failed: {pdf_out:?}");

    // Reject unsupported combinations (`transparent_bg` on jpg/pdf, `grayscale` on svg, out-of-range `jpeg_quality`).
    run_tool_cases(
        &mut state,
        &[
            ToolCallCase {
                label: "transparent_bg_jpg_rejected",
                tool: "export",
                args: json!({ "format": "jpg", "sheet_id": "g1", "transparent_bg": true }),
                expect: ToolExpect::InvalidParams,
                check: noop_check,
            },
            ToolCallCase {
                label: "grayscale_svg_rejected",
                tool: "export",
                args: json!({ "format": "svg", "sheet_id": "g1", "grayscale": true }),
                expect: ToolExpect::InvalidParams,
                check: noop_check,
            },
            ToolCallCase {
                label: "jpeg_quality_zero_rejected",
                tool: "export",
                args: json!({ "format": "jpg", "sheet_id": "g1", "jpeg_quality": 0 }),
                expect: ToolExpect::InvalidParams,
                check: noop_check,
            },
        ],
    )?;

    Ok(())
}

#[test]
fn mcp_export_supports_pptx_and_docx_inline_and_to_disk() -> TestResult {
    use curvebook_format::ZipArchive;

    let dir = TempDir::new_canonical("mcp-ooxml")?;
    let mut state = McpServerState::with_workdir(&dir.path).map_err(|e| e.to_string())?;
    run_command_steps(
        &mut state,
        &[
            ("sheet.createData", json!({ "sheet_id": "d1", "title": "Assay", "kind": "xy", "rows": 3, "cols": 1, "auto_graph": true })),
            ("table.setXCells", json!({ "sheet_id": "d1", "values": [1.0, 2.0, 3.0] })),
            ("table.setCells", json!({ "sheet_id": "d1", "rows": [[2.0], [4.0], [6.0]] })),
            ("stats.run", json!({ "sheet_id": "r1", "source_sheet_id": "d1", "kind": "descriptive" })),
        ],
    )?;

    let pptx_inline = call_ok_json(&mut state, "export", json!({ "format": "pptx", "dpi": 144 }))?;
    assert_eq!(pptx_inline["format"], "pptx");
    let pptx_bytes = curvebook_platform::base64::decode(pptx_inline["data"].as_str().ok_or("pptx base64")?).map_err(|e| e.to_string())?;
    assert!(ZipArchive::from_bytes(&pptx_bytes).map_err(|e| e.to_string())?.get("ppt/presentation.xml").is_some());

    let docx_inline = call_ok_json(&mut state, "export", json!({ "format": "docx", "dpi": 144 }))?;
    assert_eq!(docx_inline["format"], "docx");
    let docx_bytes = curvebook_platform::base64::decode(docx_inline["data"].as_str().ok_or("docx base64")?).map_err(|e| e.to_string())?;
    let docx_zip = ZipArchive::from_bytes(&docx_bytes).map_err(|e| e.to_string())?;
    assert!(docx_zip.get("word/document.xml").is_some());

    call_ok_json(&mut state, "export", json!({ "format": "pptx", "output_path": "deck.pptx", "dpi": 144 }))?;
    call_ok_json(&mut state, "export", json!({ "format": "docx", "output_path": "report.docx", "dpi": 144 }))?;
    assert!(dir.child("deck.pptx").is_file());
    assert!(dir.child("report.docx").is_file());

    // Extension mismatch refused cleanly.
    run_tool_cases(
        &mut state,
        &[ToolCallCase {
            label: "pptx_wrong_ext",
            tool: "export",
            args: json!({ "format": "pptx", "output_path": "deck.docx" }),
            expect: ToolExpect::InvalidParams,
            check: noop_check,
        }],
    )?;
    Ok(())
}

#[test]
fn mcp_inline_export_rejects_oversized_uncompressed_tiff_and_allows_workdir_output_path() -> TestResult {
    let dir = TempDir::new_canonical("mcp-tiff-budget")?;
    let mut state = McpServerState::with_workdir(&dir.path).map_err(|e| e.to_string())?;
    run_command_steps(
        &mut state,
        &[
            ("sheet.createData", json!({ "sheet_id": "d1", "title": "Assay", "kind": "xy", "rows": 3, "cols": 1, "auto_graph": true })),
            ("table.setXCells", json!({ "sheet_id": "d1", "values": [1.0, 2.0, 3.0] })),
            ("table.setCells", json!({ "sheet_id": "d1", "rows": [[2.0], [4.0], [6.0]] })),
        ],
    )?;

    // Oversized inline uncompressed TIFF without output_path must be rejected immediately before
    // raster allocation across explicit dual-axis, single-axis, and high-DPI requests.
    for (label, args) in [
        ("explicit_8192x8192", json!({ "format": "tiff", "width_px": 8192, "height_px": 8192, "tiff_compression": "none" })),
        ("single_axis_width_8192", json!({ "format": "tiff", "width_px": 8192, "tiff_compression": "none" })),
        ("single_axis_height_8192", json!({ "format": "tiff", "height_px": 8192, "tiff_compression": "none" })),
        ("high_dpi_2400", json!({ "format": "tiff", "dpi": 2400, "tiff_compression": "none" })),
    ] {
        let res = call_tool(&mut state, "export", args).map_err(|e| format!("{label}: unexpected protocol error: {e:?}"))?;
        assert!(res.is_error, "{label}: oversized inline uncompressed TIFF must return isError: true");
        let sc = res.structured_content.as_ref().ok_or("missing structured_content")?;
        assert_eq!(sc["code"], "resource_limit", "{label}: expected resource_limit");
        assert!(sc["remediation"].as_str().is_some_and(|r| r.contains("output_path")), "{label}: remediation must advise passing output_path: {sc}");
    }

    // An uncompressed TIFF above MAX_INLINE_EXPORT_BYTES (2048x1536 RGB ~= 9 MiB) succeeds when writing to a guarded output_path.
    let disk = call_ok_json(
        &mut state,
        "export",
        json!({
            "format": "tiff",
            "width_px": 2048,
            "height_px": 1536,
            "tiff_compression": "none",
            "output_path": "large_uncompressed.tiff"
        }),
    )?;
    assert_eq!(disk["exported"], true);
    assert_eq!(disk["format"], "tiff");
    let written = disk["bytes_written"].as_u64().ok_or("bytes_written")?;
    assert!(written > curvebook_mcp::MAX_INLINE_EXPORT_BYTES as u64, "expected disk TIFF > MAX_INLINE_EXPORT_BYTES, got {written}");
    let out_file = dir.child("large_uncompressed.tiff");
    assert!(out_file.is_file(), "TIFF file must exist on disk");
    assert_eq!(std::fs::metadata(&out_file).map_err(|e| e.to_string())?.len(), written);
    Ok(())
}

#[test]
fn foreign_project_export_enforces_inline_budget_in_live_and_headless_modes() -> TestResult {
    // 1. Live-attach .pzfx and .prism inline exports must reject oversized base64 BEFORE decode_base64.
    let oversized_b64_len = (curvebook_mcp::MAX_INLINE_EXPORT_BYTES / 3 + 3) * 4;
    let invalid_oversized_b64 = "!".repeat(oversized_b64_len);
    for (fmt, expected_cmd) in [("pzfx", "project.exportPzfx"), ("prism", "project.exportPrism")] {
        let payload_b64 = invalid_oversized_b64.clone();
        let mut live = McpServerState::with_control_port(49871)?.with_control_handler(move |method, params| {
            assert_eq!(method, "engine.execute");
            assert_eq!(params["command_id"], expected_cmd);
            Ok(json!({
                "payload": {
                    "bytes_len": curvebook_mcp::MAX_INLINE_EXPORT_BYTES + 16,
                    "bytes_base64": payload_b64,
                    "warnings": [],
                }
            }))
        });
        let res = call_tool(&mut live, "export", json!({ "format": fmt })).map_err(|e| format!("live {fmt}: {e:?}"))?;
        assert!(res.is_error, "live oversized inline {fmt} must return isError");
        let sc = res.structured_content.as_ref().ok_or("missing structured_content")?;
        assert_eq!(sc["code"], "resource_limit", "live {fmt}: expected resource_limit, got {sc}");
        assert!(sc["remediation"].as_str().is_some_and(|r| r.contains("output_path")), "live {fmt}: remediation must advise output_path: {sc}");
    }

    // 2. Headless .pzfx inline export exceeding MAX_INLINE_EXPORT_BYTES fails with ResourceLimit while disk output_path succeeds.
    let dir = TempDir::new_canonical("mcp-foreign-inline-budget")?;
    let mut headless = McpServerState::with_workdir(&dir.path).map_err(|e| e.to_string())?;
    let mut doc = ProjectDocument::new("Large PZFX Budget").map_err(|e| e.to_string())?;
    let rows = 80_usize;
    let big_cell = "A".repeat(85_000); // ~6.8 MiB total XML > 6 MiB MAX_INLINE_EXPORT_BYTES
    let mut col = curvebook_doc::ColumnTable::new(curvebook_doc::ColumnDesignHint::default(), 1, rows).map_err(|e| e.to_string())?;
    if let Some(ds_col) = col.data_sets.first_mut() {
        for r in 0..rows {
            if let Some(slot) = ds_col.cells.get_mut(r).and_then(|row| row.first_mut()) {
                *slot = curvebook_doc::Cell::text(big_cell.clone());
            }
        }
    }
    doc.add_data_sheet(curvebook_doc::DataSheet::new("col-big", "Big", curvebook_doc::TableArchetype::Column(col)).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    *headless.session_mut() = curvebook_engine::Session::from_document(doc);
    headless.session_mut().set_path_policy(curvebook_engine::ExternalPathPolicy::workdir(&dir.path).map_err(|e| e.to_string())?);

    let inline_res = call_tool(&mut headless, "export", json!({ "format": "pzfx" })).map_err(|e| format!("headless pzfx: {e:?}"))?;
    assert!(inline_res.is_error, "oversized headless inline pzfx must fail with isError");
    let sc = inline_res.structured_content.as_ref().ok_or("missing structured_content")?;
    assert_eq!(sc["code"], "resource_limit", "expected resource_limit, got {sc}");
    assert!(sc["remediation"].as_str().is_some_and(|r| r.contains("output_path")));

    let disk_res = call_ok_json(&mut headless, "export", json!({ "format": "pzfx", "output_path": "big.pzfx" }))?;
    assert_eq!(disk_res["exported"], true);
    assert!(disk_res["bytes_written"].as_u64().unwrap_or(0) > curvebook_mcp::MAX_INLINE_EXPORT_BYTES as u64);
    assert!(dir.child("big.pzfx").is_file());
    Ok(())
}

#[test]
fn mcp_export_refuses_inapplicable_format_options_across_formats() -> TestResult {
    let mut state = McpServerState::new();
    call_ok_json(
        &mut state,
        "run_command",
        json!({ "command_id": "sheet.createData", "params": { "sheet_id": "d1", "title": "D1", "kind": "xy", "rows": 2, "cols": 1 } }),
    )?;
    call_ok_json(
        &mut state,
        "run_command",
        json!({ "command_id": "graph.create", "params": { "sheet_id": "g1", "data_sheet_id": "d1", "title": "G1" } }),
    )?;

    let cases = [
        ("svg", Some("g1"), "jpeg_quality", json!(85)),
        ("svg", Some("g1"), "dpi", json!(300)),
        ("svg", Some("g1"), "tiff_compression", json!("deflate")),
        ("svg", Some("g1"), "pdf_color_space", json!("cmyk")),
        ("svg", Some("g1"), "csv_delimiter", json!(";")),
        ("png", Some("g1"), "svg_precision", json!(4)),
        ("png", Some("g1"), "svg_outline_text", json!(true)),
        ("png", Some("g1"), "pdf_version", json!("1.4")),
        ("png", Some("g1"), "all_graphs", json!(true)),
        ("png", Some("g1"), "pretty", json!(false)),
        ("pdf", Some("g1"), "width_px", json!(640)),
        ("pdf", Some("g1"), "height_px", json!(480)),
        ("pdf", Some("g1"), "tidy", json!(true)),
        ("csv", Some("d1"), "pdf_outline_text", json!(true)),
        ("json", Some("d1"), "tab_id", json!("summary")),
        ("pzfx", None, "dpi", json!(300)),
        ("prism", None, "jpeg_quality", json!(90)),
        // F10: whole-project foreign formats must reject `sheet_id`.
        ("pzfx", None, "sheet_id", json!("d1")),
        ("prism", None, "sheet_id", json!("d1")),
        // F9b: `experimental` is only accepted on `.prism` (legacy compat), refused elsewhere.
        ("svg", Some("g1"), "experimental", json!(true)),
        ("pzfx", None, "experimental", json!(true)),
    ];

    for (fmt, sheet_id, opt, val) in cases {
        let mut args = json!({ "format": fmt });
        if let Some(obj) = args.as_object_mut() {
            if let Some(sid) = sheet_id {
                obj.insert(String::from("sheet_id"), json!(sid));
            }
            obj.insert(opt.to_owned(), val);
        }
        let err = call_tool(&mut state, "export_file", args).expect_err(&format!("MCP export_file {fmt} with {opt} must fail"));
        assert!(
            matches!(err, curvebook_mcp::ToolCallError::InvalidParams(ref msg) if msg.contains(opt)),
            "{fmt}/{opt}: expected InvalidParams mentioning `{opt}`, got {err:?}"
        );
    }

    // Live-attach `export_file` must forward only format-applicable params to `doc.export`.
    let mut live = McpServerState::with_control_port(49879)?.with_control_handler(|method, params| {
        assert_eq!(method, "doc.export");
        assert_eq!(params.get("format"), Some(&json!("svg")));
        assert!(params.get("dpi").is_none(), "live SVG forward must not include dpi: {params}");
        assert!(params.get("tiff_compression").is_none(), "live SVG forward must not include tiff_compression: {params}");
        assert!(params.get("pdf_version").is_none(), "live SVG forward must not include pdf_version: {params}");
        assert!(params.get("tidy").is_none(), "live SVG forward must not include tidy: {params}");
        Ok(json!({ "sheet_id": "g1", "data_base64": "PHN2Zz48L3N2Zz4=" }))
    });
    let ok = call_tool(&mut live, "export_file", json!({ "format": "svg", "sheet_id": "g1" })).map_err(|e| format!("live svg: {e:?}"))?;
    assert!(!ok.is_error, "live svg export failed: {:?}", ok.structured_content);
    Ok(())
}
