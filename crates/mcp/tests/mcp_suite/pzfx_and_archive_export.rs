//! MCP integration tests for Wave 3 Track 3B (`§4.2`, `§6.1`, `§6.3`):
//! - `save_file` and `export` schemas include `"pzfx"`, experimental archive format, and `experimental` opt-in
//! - `.pzfx` export returns structured warnings, writes atomically, never mutates `file_path` or `dirty`, and round-trips
//! - `.prism` export works by default and preserves `file_path` / `dirty`
//! - `WorkdirGuard` path containment enforced on `.pzfx` and `.prism` destinations
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::sync::Arc;

use curvebook_doc::{AnalysisKind, ResultProvenance, ResultStatus, SheetId};
use curvebook_engine::{Caller, Session};
use curvebook_format::registry::DESC_PRISM;
use curvebook_format::{ZipWriter, compare_pzfx_data_layer, import_pzfx_bytes};
use curvebook_mcp::{McpServerState, call_tool, list_tools};
use curvebook_platform::sync::Mutex;
use serde_json::{Value, json};

use super::common::{ExportFixture, TempDir, ToolCallCase, ToolExpect, call_ok_json, noop_check, parse_result_json, run_tool_cases};

#[test]
fn mcp_save_file_narrows_schema_to_native_and_export_file_exposes_interchange_formats() {
    let tools = list_tools();
    let open_def = tools.iter().find(|t| t.name == "open_file").expect("missing tool open_file");
    assert_eq!(
        open_def.input_schema.pointer("/properties/format/enum"),
        Some(&json!(["curvebook", "curvebook.d", "cbtemplate", DESC_PRISM.id, "pzfx", "xlsx", "csv", "tsv"]))
    );

    let save_def = tools.iter().find(|t| t.name == "save_file").expect("missing tool save_file");
    let save_enums: Vec<&str> =
        save_def.input_schema.pointer("/properties/format/enum").and_then(Value::as_array).unwrap().iter().filter_map(Value::as_str).collect();
    assert_eq!(save_enums, vec!["curvebook", "curvebook.d", "cbtemplate"]);
    assert!(save_def.input_schema.pointer("/properties/experimental").is_none(), "save_file schema should omit deprecated experimental flag");

    let export_def = tools.iter().find(|t| t.name == "export_file").expect("missing tool export_file");
    let export_enums: Vec<&str> =
        export_def.input_schema.pointer("/properties/format/enum").and_then(Value::as_array).unwrap().iter().filter_map(Value::as_str).collect();
    assert!(export_enums.contains(&"pzfx"), "export_file format enum missing pzfx: {export_enums:?}");
    assert!(export_enums.contains(&DESC_PRISM.id), "export_file format enum missing archive format: {export_enums:?}");
    assert!(export_def.input_schema.pointer("/properties/output_path").is_some(), "export_file schema must expose canonical output_path");
    assert!(export_def.input_schema.pointer("/properties/path").is_none(), "export_file schema should omit duplicate path alias");
    assert!(export_def.input_schema.pointer("/properties/experimental").is_none(), "export_file schema should omit deprecated experimental flag");
}

#[test]
fn mcp_save_file_and_export_pzfx_preserve_file_path_dirty_and_roundtrip_with_warnings() {
    let dir = TempDir::new_canonical("mcp-pzfx").unwrap();
    let ExportFixture { mut state, doc: expected_doc, cb_path } = ExportFixture::workdir_study(&dir).unwrap();

    // 1. `save_file` without explicit `path` for `pzfx` refuses so it can never overwrite `.curvebook`.
    run_tool_cases(
        &mut state,
        &[ToolCallCase {
            label: "missing_pzfx_path",
            tool: "save_file",
            args: json!({ "format": "pzfx" }),
            expect: ToolExpect::InvalidParams,
            check: noop_check,
        }],
    )
    .unwrap();

    // 2. `save_file` with `.pzfx` path writes atomically, returns warnings, keeps `file_path` & `dirty` intact.
    let saved_json = call_ok_json(&mut state, "save_file", json!({ "path": "exports/data_only.pzfx" })).unwrap();
    assert_eq!((&saved_json["saved"], &saved_json["format"]), (&json!(true), &json!("pzfx")));
    assert!(!saved_json["warnings"].as_array().unwrap().is_empty());
    assert!(saved_json["notice"].as_str().unwrap().contains("not tested in other applications"));
    assert_eq!(state.session().file_path(), Some(cb_path.as_path()));
    assert!(state.session().is_dirty());

    let disk_bytes = fs::read(dir.child("exports/data_only.pzfx")).unwrap();
    let re = import_pzfx_bytes(&disk_bytes).unwrap();
    assert!(compare_pzfx_data_layer(&expected_doc, &re.document).is_identical());

    // 3. `export` to disk and inline both work and preserve session state; workdir escape is blocked.
    run_tool_cases(
        &mut state,
        &[
            ToolCallCase {
                label: "export_pzfx_disk",
                tool: "export",
                args: json!({ "format": "pzfx", "output_path": "exports/via_export.pzfx" }),
                expect: ToolExpect::Ok,
                check: noop_check,
            },
            ToolCallCase {
                label: "export_pzfx_inline",
                tool: "export",
                args: json!({ "format": "pzfx" }),
                expect: ToolExpect::Ok,
                check: |v| {
                    assert!(!v["warnings"].as_array().unwrap().is_empty());
                    assert!(!v["xml"].as_str().unwrap().is_empty());
                    Ok(())
                },
            },
            ToolCallCase {
                label: "save_escape_pzfx",
                tool: "save_file",
                args: json!({ "path": "../escape.pzfx" }),
                expect: ToolExpect::IsError,
                check: noop_check,
            },
            ToolCallCase {
                label: "export_escape_pzfx",
                tool: "export",
                args: json!({ "format": "pzfx", "path": "../escape2.pzfx" }),
                expect: ToolExpect::IsError,
                check: noop_check,
            },
        ],
    )
    .unwrap();
    assert_eq!(fs::read(dir.child("exports/via_export.pzfx")).unwrap(), disk_bytes);
    let inline_json = call_ok_json(&mut state, "export", json!({ "format": "pzfx" })).unwrap();
    assert_eq!(inline_json["xml"].as_str().unwrap().as_bytes(), disk_bytes.as_slice());
}

#[test]
fn mcp_save_file_and_export_archive_preserve_session_state() {
    let dir = TempDir::new_canonical("mcp-archive").unwrap();
    let ExportFixture { mut state, cb_path, .. } = ExportFixture::workdir_study(&dir).unwrap();

    run_tool_cases(
        &mut state,
        &[
            ToolCallCase {
                label: "save_archive",
                tool: "save_file",
                args: json!({ "path": "study.prism" }),
                expect: ToolExpect::Ok,
                check: |j| {
                    assert_eq!((&j["format"], &j["data_sheet_count"]), (&json!(DESC_PRISM.id), &json!(1)));
                    assert!(!j["warnings"].as_array().unwrap().is_empty());
                    Ok(())
                },
            },
            ToolCallCase {
                label: "export_archive_inline",
                tool: "export",
                args: json!({ "format": DESC_PRISM.id }),
                expect: ToolExpect::Ok,
                check: |j| {
                    assert_eq!(j["encoding"], json!("base64"));
                    assert!(!j["data"].as_str().unwrap().is_empty());
                    Ok(())
                },
            },
            ToolCallCase {
                label: "export_archive_legacy_experimental",
                tool: "export",
                args: json!({ "format": DESC_PRISM.id, "path": "legacy.prism", "experimental": true }),
                expect: ToolExpect::Ok,
                check: noop_check,
            },
        ],
    )
    .unwrap();
    assert!(dir.child("study.prism").is_file() && dir.child("legacy.prism").is_file());
    assert_eq!(state.session().file_path(), Some(cb_path.as_path()));
    assert!(state.session().is_dirty());
}

#[test]
fn mcp_live_attach_pzfx_save_file_and_export_unwrap_payload() {
    let dir = TempDir::new_canonical("mcp-live-pzfx").unwrap();
    let ExportFixture { state: headless_seed, doc: expected_doc, cb_path } = ExportFixture::workdir_study(&dir).unwrap();
    let desktop = Arc::new(Mutex::named("test.live_pzfx.session", headless_seed.session().clone()));
    let mut state = ExportFixture::live_engine_session(49341, &desktop);

    let pzfx_path = dir.child("live_out.pzfx");
    let saved_json = call_ok_json(&mut state, "save_file", json!({ "path": pzfx_path.display().to_string() })).unwrap();
    assert_eq!(
        (&saved_json["mode"], &saved_json["saved"], &saved_json["format"], &saved_json["data_sheet_count"], &saved_json["info_sheet_count"]),
        (&json!("live_attach"), &json!(true), &json!("pzfx"), &json!(1), &json!(1))
    );
    assert!(saved_json["preflight"].is_object() && saved_json["total_dropped_count"].as_u64().unwrap_or(0) >= 2);
    assert!(!saved_json["warnings"].as_array().unwrap().is_empty());

    let disk_bytes = fs::read(&pzfx_path).unwrap();
    assert!(!disk_bytes.is_empty() && saved_json["bytes_written"].as_u64() == Some(disk_bytes.len() as u64));
    assert!(compare_pzfx_data_layer(&expected_doc, &import_pzfx_bytes(&disk_bytes).unwrap().document).is_identical());

    let inline_json = call_ok_json(&mut state, "export", json!({ "format": "pzfx" })).unwrap();
    assert_eq!((&inline_json["mode"], &inline_json["exported"]), (&json!("live_attach"), &json!(true)));
    assert_eq!(inline_json["xml"].as_str().unwrap().as_bytes(), disk_bytes.as_slice());
    assert!(inline_json["preflight"].is_object() && !inline_json["warnings"].as_array().unwrap().is_empty());

    let guard = desktop.lock_or_recover().unwrap();
    assert_eq!(guard.file_path(), Some(cb_path.as_path()));
    assert!(guard.is_dirty());
}

#[test]
fn mcp_live_attach_archive_export_unwraps_payload() {
    let dir = TempDir::new_canonical("mcp-live-archive").unwrap();
    let ExportFixture { state: headless_seed, cb_path, .. } = ExportFixture::workdir_study(&dir).unwrap();
    let desktop = Arc::new(Mutex::named("test.live_archive.session", headless_seed.session().clone()));
    let mut state = ExportFixture::live_engine_session(49341, &desktop);

    let exp_json = call_ok_json(&mut state, "export", json!({ "format": DESC_PRISM.id })).unwrap();
    assert_eq!((&exp_json["mode"], &exp_json["encoding"]), (&json!("live_attach"), &json!("base64")));
    assert!(exp_json["bytes_len"].as_u64().unwrap_or(0) > 0 && !exp_json["data"].as_str().unwrap().is_empty());
    assert!(!exp_json["warnings"].as_array().unwrap().is_empty());

    let guard = desktop.lock_or_recover().unwrap();
    assert_eq!(guard.file_path(), Some(cb_path.as_path()));
    assert!(guard.is_dirty());
}

fn build_promoted_archive_fixture_bytes() -> Vec<u8> {
    let mut zip = ZipWriter::new();
    let ttest_params = json!({"content": {"experimentalDesign": "UNPAIRED_T_TEST", "options": {"pValueTailType": "P_VALUE_TWO_TAILED"}}});
    let json_entries = [
        (
            "document.json",
            json!({
                "formatVersion": "1-6-0", "title": "MCP Promoted Archive",
                "sheets": { "data": ["d-groups", "d-single"], "analyses": ["an-ttest", "an-stale", "an-fallback"] },
                "sheetAttributesMap": {
                    "d-groups": { "title": "Groups" }, "d-single": { "title": "Single" },
                    "an-ttest": { "title": "Agreeing T-Test" }, "an-stale": { "title": "Stale T-Test" }, "an-fallback": { "title": "Degenerate T-Test" }
                }
            }),
        ),
        (
            "data/sheets/d-groups/sheet.json",
            json!({"uid": "d-groups", "title": "Groups", "table": {"uid": "t-groups", "format": "column", "dataFormat": "y_single", "dataSets": ["ds-a", "ds-b"]}}),
        ),
        ("data/sets/ds-a.json", json!({"title": "Control", "replicates": [{"valueType": "real"}]})),
        ("data/sets/ds-b.json", json!({"title": "Treated", "replicates": [{"valueType": "real"}]})),
        (
            "data/sheets/d-single/sheet.json",
            json!({"uid": "d-single", "title": "Single", "table": {"uid": "t-single", "format": "column", "dataFormat": "y_single", "dataSets": ["ds-only"]}}),
        ),
        ("data/sets/ds-only.json", json!({"title": "Only", "replicates": [{"valueType": "real"}]})),
        (
            "analyses/an-ttest/sheet.json",
            json!({"uid": "an-ttest", "title": "Agreeing T-Test", "analysisClass": "T_TESTS_AND_NONPARAMETRIC", "inputSheets": [{"uid": "d-groups"}]}),
        ),
        ("analyses/an-ttest/parameters.json", ttest_params.clone()),
        (
            "analyses/an-ttest/results.json",
            json!({"content": {"unpairedTTestModel": {"unpairedTTest": {"t": -6.123_724_356_957_945, "pValue": {"state": "P_VALUE_EQUAL", "value": 0.003_602_232_609_1}}}}}),
        ),
        (
            "analyses/an-stale/sheet.json",
            json!({"uid": "an-stale", "title": "Stale T-Test", "analysisClass": "T_TESTS_AND_NONPARAMETRIC", "inputSheets": [{"uid": "d-groups"}]}),
        ),
        ("analyses/an-stale/parameters.json", ttest_params.clone()),
        (
            "analyses/an-stale/results.json",
            json!({"content": {"unpairedTTestModel": {"unpairedTTest": {"t": -6.123_724_356_957_945, "pValue": {"state": "P_VALUE_EQUAL", "value": 0.156}}}}}),
        ),
        (
            "analyses/an-fallback/sheet.json",
            json!({
                "uid": "an-fallback", "title": "Degenerate T-Test", "analysisClass": "T_TESTS_AND_NONPARAMETRIC",
                "inputSheets": [{"uid": "d-single"}], "preferredResultSheet": "rs-fb", "resultSheets": [{"uid": "rs-fb", "title": "Cached Fallback"}]
            }),
        ),
        ("analyses/an-fallback/parameters.json", ttest_params),
        ("analyses/an-fallback/result_sheets/rs-fb.json", json!({"uid": "rs-fb", "name": "Cached Fallback", "dataSheet": "view-fb"})),
        (
            "data/sheets/view-fb/sheet.json",
            json!({"uid": "view-fb", "flags": ["ANALYSIS_VIEW"], "table": {"uid": "t-view-fb", "format": "view", "dataFormat": "text", "rowTitlesDataSet": "ds-fb-rt", "dataSets": ["ds-fb-v"]}}),
        ),
        ("data/sets/ds-fb-rt.json", json!({"title": "Metric", "replicates": [{"valueType": "string"}]})),
        ("data/sets/ds-fb-v.json", json!({"title": "Value", "replicates": [{"valueType": "string"}]})),
    ];
    for (path, value) in json_entries {
        zip.add_file(path, serde_json::to_vec(&value).unwrap()).unwrap();
    }
    for (path, csv) in [
        ("data/tables/t-groups/data.csv", b"10,20\n12,22\n14,24\n".as_slice()),
        ("data/tables/t-single/data.csv", b"1\n2\n3\n".as_slice()),
        ("data/tables/t-view-fb/data.csv", b"P value,0.042\n".as_slice()),
    ] {
        zip.add_file(path, csv.to_vec()).unwrap();
    }
    zip.finish().unwrap()
}

#[test]
fn mcp_open_file_and_import_archive_recompute_promoted_analyses_and_surface_warnings() {
    let dir = TempDir::new_canonical("mcp-promoted-archive").unwrap();
    let archive_path = dir.child("promoted.prism");
    fs::write(&archive_path, build_promoted_archive_fixture_bytes()).unwrap();

    // 1. Standalone `open_file`: finalizes promoted analyses and returns typed warnings.
    let mut state = McpServerState::with_workdir(dir.path()).unwrap();
    let opened_json = call_ok_json(&mut state, "open_file", json!({ "path": "promoted.prism" })).unwrap();
    let open_warns = opened_json["warnings"].as_array().unwrap();
    assert!(open_warns.iter().any(|w| w["kind"] == json!("RecomputedResultDisagreement") && w["message"].as_str().unwrap_or("").contains("0.156")));
    assert!(
        open_warns
            .iter()
            .any(|w| w["kind"] == json!("AnalysisRecomputeFallback") && w["message"].as_str().unwrap_or("").contains("Degenerate T-Test"))
    );
    assert!(!open_warns.iter().any(|w| w["source"] == json!("analyses/an-ttest")));

    let doc = state.session().document();
    assert_eq!(doc.result_sheet(&SheetId::new("an-ttest")).unwrap().status, ResultStatus::UpToDate);
    let stale = doc.result_sheet(&SheetId::new("an-stale")).unwrap();
    assert_eq!((&stale.status, &stale.provenance), (&ResultStatus::UpToDate, &ResultProvenance::Computed));
    assert!((stale.lookup_scalar("PValue", None).unwrap() - 0.003_602_232_609_1).abs() < 1e-9);
    let fb = doc.result_sheet(&SheetId::new("an-fallback")).unwrap();
    assert_eq!(fb.status, ResultStatus::Imported);
    assert!(matches!(fb.analysis.kind, AnalysisKind::ImportedSnapshot(_)) && fb.tabs.len() == 1);

    // 2. Direct `command_run` -> `table.importPrism`: same post-recompute warnings & live state.
    let mut cmd_state = McpServerState::with_workdir(dir.path()).unwrap();
    let imp_json =
        call_ok_json(&mut cmd_state, "command_run", json!({ "command_id": "table.importPrism", "params": { "path": "promoted.prism" } })).unwrap();
    let imp_warns = imp_json.pointer("/payload/warnings").and_then(Value::as_array).unwrap();
    assert!(imp_warns.iter().any(|w| w["kind"] == json!("RecomputedResultDisagreement")));
    assert!(imp_warns.iter().any(|w| w["kind"] == json!("AnalysisRecomputeFallback")));
    assert_eq!(imp_json.pointer("/payload/failed_count"), Some(&json!(0)));
    assert_eq!(cmd_state.session().document().result_sheet(&SheetId::new("an-ttest")).unwrap().status, ResultStatus::UpToDate);
    assert_eq!(cmd_state.session().document().result_sheet(&SheetId::new("an-fallback")).unwrap().status, ResultStatus::Imported);

    // 3. Live-attach `open_file` (replace via `command.batch` and append via `engine.execute`).
    let desktop = Arc::new(Mutex::named("test.live_promoted.session", Session::new()));
    let desktop_handler = Arc::clone(&desktop);
    let mut live = McpServerState::with_control_port(49342).unwrap().with_control_handler(move |method, params| match method {
        "engine.execute" => {
            let cmd_id = params.get("command_id").and_then(Value::as_str).ok_or_else(|| String::from("missing command_id"))?;
            let cmd_params = params.get("params").cloned().unwrap_or_else(|| json!({}));
            let mut guard = desktop_handler.lock_or_recover().map_err(|e| format!("lock: {e}"))?;
            let outcome = guard
                .execute_with_caller(cmd_id, cmd_params, Caller::Control, &std::sync::atomic::AtomicBool::new(false))
                .map_err(|e| e.message().to_owned())?;
            serde_json::to_value(outcome).map_err(|e| e.to_string())
        }
        "command.batch" => {
            let cmds = params.get("commands").and_then(Value::as_array).ok_or_else(|| String::from("missing commands"))?;
            let cancel = std::sync::atomic::AtomicBool::new(false);
            let mut guard = desktop_handler.lock_or_recover().map_err(|e| format!("lock: {e}"))?;
            let mut results = Vec::new();
            for (idx, item) in cmds.iter().enumerate() {
                let cmd_id = item.get("command").and_then(Value::as_str).ok_or_else(|| String::from("missing command"))?;
                let cmd_params = item.get("params").cloned().unwrap_or_else(|| json!({}));
                let outcome = guard.execute_with_caller(cmd_id, cmd_params, Caller::Control, &cancel).map_err(|e| e.message().to_owned())?;
                results.push(json!({ "index": idx, "command": cmd_id, "result": serde_json::to_value(outcome).map_err(|e| e.to_string())? }));
            }
            Ok(json!({ "atomic": true, "count": results.len(), "results": results }))
        }
        "doc.inspect" => {
            let guard = desktop_handler.lock_or_recover().map_err(|e| format!("lock: {e}"))?;
            Ok(json!({ "title": guard.document().title, "counts": { "total": guard.document().total_sheet_count() } }))
        }
        other => Err(format!("unexpected live method {other}")),
    });

    for (label, append) in [("live_replace", false), ("live_append", true)] {
        let opened = call_tool(&mut live, "open_file", json!({ "path": archive_path.display().to_string(), "append": append })).unwrap();
        assert!(!opened.is_error, "{label} failed: {:?}", opened.structured_content);
        let warns = parse_result_json(&opened).unwrap()["warnings"].as_array().unwrap().clone();
        assert!(warns.iter().any(|w| w["kind"] == json!("RecomputedResultDisagreement")), "{label}: {warns:?}");
        assert!(warns.iter().any(|w| w["kind"] == json!("AnalysisRecomputeFallback")), "{label}: {warns:?}");
    }
}

#[test]
fn mcp_save_file_refuses_experimental_and_inapplicable_overwrite() {
    let dir = TempDir::new_canonical("mcp-save-inapplicable").unwrap();
    let ExportFixture { mut state, .. } = ExportFixture::workdir_study(&dir).unwrap();

    run_tool_cases(
        &mut state,
        &[
            ToolCallCase {
                label: "save_curvebook_experimental",
                tool: "save_file",
                args: json!({ "path": "out.curvebook", "experimental": true }),
                expect: ToolExpect::InvalidParams,
                check: noop_check,
            },
            ToolCallCase {
                label: "save_archive_experimental",
                tool: "save_file",
                args: json!({ "path": "out.prism", "experimental": true }),
                expect: ToolExpect::InvalidParams,
                check: noop_check,
            },
            ToolCallCase {
                label: "save_pzfx_overwrite",
                tool: "save_file",
                args: json!({ "path": "out.pzfx", "overwrite": true }),
                expect: ToolExpect::InvalidParams,
                check: noop_check,
            },
            ToolCallCase {
                label: "save_archive_overwrite",
                tool: "save_file",
                args: json!({ "path": "out.prism", "overwrite": false }),
                expect: ToolExpect::InvalidParams,
                check: noop_check,
            },
            ToolCallCase {
                label: "save_cbtemplate_overwrite",
                tool: "save_file",
                args: json!({ "path": "out.cbtemplate", "overwrite": true }),
                expect: ToolExpect::InvalidParams,
                check: noop_check,
            },
        ],
    )
    .unwrap();
}

#[test]
fn open_file_list_sheets_refuses_import_only_options() {
    let dir = TempDir::new_canonical("mcp-list-sheets-inapplicable").unwrap();
    let xlsx_path = dir.child("book.xlsx");
    let mut zip = ZipWriter::new();
    zip.add_file(
        "xl/workbook.xml",
        b"<?xml version=\"1.0\"?><workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><sheets><sheet name=\"S1\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>".to_vec(),
    )
    .unwrap();
    zip.add_file(
        "xl/_rels/workbook.xml.rels",
        b"<?xml version=\"1.0\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet1.xml\"/></Relationships>".to_vec(),
    )
    .unwrap();
    zip.add_file(
        "xl/worksheets/sheet1.xml",
        b"<?xml version=\"1.0\"?><worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><sheetData><row r=\"1\"><c r=\"A1\"><v>1</v></c></row></sheetData></worksheet>".to_vec(),
    )
    .unwrap();
    fs::write(&xlsx_path, zip.finish().unwrap()).unwrap();

    let mut state = McpServerState::with_workdir(&dir.path).unwrap();
    let p = xlsx_path.display().to_string();

    run_tool_cases(
        &mut state,
        &[
            ToolCallCase {
                label: "list_sheets_ok",
                tool: "open_file",
                args: json!({ "path": p, "list_sheets": true }),
                expect: ToolExpect::Ok,
                check: noop_check,
            },
            ToolCallCase {
                label: "list_sheets_append",
                tool: "open_file",
                args: json!({ "path": p, "list_sheets": true, "append": true }),
                expect: ToolExpect::InvalidParams,
                check: noop_check,
            },
            ToolCallCase {
                label: "list_sheets_sheets",
                tool: "open_file",
                args: json!({ "path": p, "list_sheets": true, "sheets": ["S1"] }),
                expect: ToolExpect::InvalidParams,
                check: noop_check,
            },
            ToolCallCase {
                label: "list_sheets_sheet_indices",
                tool: "open_file",
                args: json!({ "path": p, "list_sheets": true, "sheet_indices": [0] }),
                expect: ToolExpect::InvalidParams,
                check: noop_check,
            },
            ToolCallCase {
                label: "list_sheets_target_kind",
                tool: "open_file",
                args: json!({ "path": p, "list_sheets": true, "target_kind": "xy" }),
                expect: ToolExpect::InvalidParams,
                check: noop_check,
            },
            ToolCallCase {
                label: "list_sheets_subcolumn_mode",
                tool: "open_file",
                args: json!({ "path": p, "list_sheets": true, "subcolumn_mode": "single" }),
                expect: ToolExpect::InvalidParams,
                check: noop_check,
            },
            ToolCallCase {
                label: "list_sheets_has_header",
                tool: "open_file",
                args: json!({ "path": p, "list_sheets": true, "has_header": false }),
                expect: ToolExpect::InvalidParams,
                check: noop_check,
            },
            ToolCallCase {
                label: "list_sheets_header_rows",
                tool: "open_file",
                args: json!({ "path": p, "list_sheets": true, "header_rows": 2 }),
                expect: ToolExpect::InvalidParams,
                check: noop_check,
            },
            ToolCallCase {
                label: "list_sheets_has_row_titles",
                tool: "open_file",
                args: json!({ "path": p, "list_sheets": true, "has_row_titles": true }),
                expect: ToolExpect::InvalidParams,
                check: noop_check,
            },
            ToolCallCase {
                label: "list_sheets_explicit_nulls_ok",
                tool: "open_file",
                args: json!({ "path": p, "list_sheets": true, "append": false, "sheets": null, "header_rows": null }),
                expect: ToolExpect::Ok,
                check: noop_check,
            },
        ],
    )
    .unwrap();
}
