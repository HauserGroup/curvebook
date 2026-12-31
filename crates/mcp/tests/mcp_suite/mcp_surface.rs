//! Wave 10 MCP surface integration tests:
//! - Progressive toolsets per `CommandGroup` + `notifications/tools/list_changed`
//! - `Effects` -> MCP `annotations` fidelity and normalized `[a-z0-9_]` per-command tools
//! - Structured `isError` + `structuredContent` error contracts
//! - `initialize` instructions & capabilities, `resources/list` + `resources/read`, `prompts/list` + `prompts/get`
//! - `WorkdirGuard` path-escape refusal across `open_file`, `save_file`, `export`, and command path params.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Cursor;
use std::path::Path;

use curvebook_doc::{Cell, DataSheet, ProjectDocument, SubcolumnMode, TableArchetype, XyTable};
use curvebook_engine::ExternalPathPolicy;
use curvebook_engine::Session;
use curvebook_engine::cmd::{CommandGroup, Effects, registry};
use curvebook_mcp::{
    ERR_INVALID_PARAMS, ERR_RESOURCE_NOT_FOUND, McpServerState, ResourceError, ToolAnnotations, ToolCallError, call_tool,
    command_id_to_mcp_tool_name, list_tools, list_tools_for_group, list_tools_for_state, read_resource, serve,
};
use serde_json::{Value, json};

use super::common::{
    RecordingGuiHost, RpcCase, TempDir, ToolCallCase, ToolExpect, call_ok_json, decode_cl_frames, frame_cl, noop_check, rpc_roundtrip,
    run_command_steps, run_rpc_cases, run_tool_cases,
};

fn snapshot_tool_names(tools: &[curvebook_mcp::ToolDefinition]) -> Vec<String> {
    tools.iter().map(|t| t.name.clone()).collect()
}

#[test]
fn progressive_toolsets_snapshot_per_command_group_and_list_changed_notification() {
    let mut state = McpServerState::new();
    let default_names = snapshot_tool_names(&list_tools_for_state(&state));
    assert_eq!(default_names.len(), 12);
    assert!(default_names.contains(&String::from("list_toolsets")) && default_names.contains(&String::from("enable_toolset")));

    let reg = registry();
    for &group in CommandGroup::all() {
        let expected_names: Vec<String> = reg.specs_by_group(group).into_iter().map(|spec| command_id_to_mcp_tool_name(spec.id)).collect();
        assert_eq!(snapshot_tool_names(&list_tools_for_group(group)), expected_names, "group mismatch for {}", group.as_str());
    }

    let enable_req = frame_cl(&json!({
        "jsonrpc": "2.0", "id": 10, "method": "tools/call",
        "params": { "name": "enable_toolset", "arguments": { "group": "sheet" } }
    }))
    .expect("frame_cl");
    let mut wire_out = Vec::new();
    serve(&mut Cursor::new(enable_req), &mut wire_out, &mut state).expect("serve enable_toolset");
    let frames = decode_cl_frames(&wire_out).expect("decode frames");
    assert_eq!(frames.len(), 2, "expected response + notifications/tools/list_changed");
    assert_eq!(
        (
            &frames[0]["id"],
            &frames[0]["result"]["isError"],
            &frames[0]["result"]["structuredContent"]["changed"],
            &frames[0]["result"]["structuredContent"]["enabled_groups"]
        ),
        (&json!(10), &json!(false), &json!(true), &json!(["sheet"]))
    );
    assert_eq!(frames[1], json!({ "jsonrpc": "2.0", "method": "notifications/tools/list_changed" }));

    // Enabling the same group again must NOT emit a duplicate notification.
    let mut second_out = Vec::new();
    let enable_again = frame_cl(&json!({
        "jsonrpc": "2.0", "id": 11, "method": "tools/call",
        "params": { "name": "enable_toolset", "arguments": { "group": "sheet" } }
    }))
    .expect("frame_cl repeat");
    serve(&mut Cursor::new(enable_again), &mut second_out, &mut state).expect("serve repeat enable");
    let second_frames = decode_cl_frames(&second_out).expect("decode second frames");
    assert_eq!(second_frames.len(), 1);
    assert_eq!(second_frames[0]["result"]["structuredContent"]["changed"], json!(false));

    let list_reply = rpc_roundtrip(&mut state, 12, "tools/list", json!({})).expect("tools/list");
    assert_eq!(list_reply["result"]["tools"].as_array().expect("tools array").len(), 12 + reg.specs_by_group(CommandGroup::Sheet).len());

    let call_reply = rpc_roundtrip(
        &mut state,
        13,
        "tools/call",
        json!({ "name": "sheet_create_data", "arguments": { "sheet_id": "xy-toolset", "title": "Toolset Created XY", "kind": "xy", "rows": 4, "cols": 1 } }),
    )
    .expect("sheet_create_data rpc");
    assert_eq!(
        (
            &call_reply["result"]["isError"],
            &call_reply["result"]["structuredContent"]["command_id"],
            &call_reply["result"]["structuredContent"]["mutated"]
        ),
        (&json!(false), &json!("sheet.createData"), &json!(true))
    );

    let inv_json = call_ok_json(&mut state, "list_toolsets", json!({})).expect("list_toolsets");
    assert_eq!((&inv_json["total_engine_commands"], &inv_json["enabled_groups"]), (&json!(reg.len()), &json!(["sheet"])));
}

#[test]
fn tools_list_annotations_match_engine_effects_and_names_are_valid() {
    let mut state = McpServerState::new();
    call_ok_json(&mut state, "enable_toolset", json!({ "group": "all" })).expect("enable all");

    let list_reply = rpc_roundtrip(&mut state, 1, "tools/list", json!({})).expect("tools/list");
    let wire_tools = list_reply["result"]["tools"].as_array().expect("tools");
    assert_eq!(wire_tools.len(), list_tools().len() + registry().len());

    let mut unique_names = BTreeSet::new();
    for tool in wire_tools {
        let name = tool["name"].as_str().expect("tool name");
        assert!(name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'), "non-normalized name: {name}");
        assert!(unique_names.insert(name.to_owned()), "duplicate tool name: {name}");
        for flag in ["readOnlyHint", "destructiveHint", "idempotentHint", "openWorldHint"] {
            assert!(tool["annotations"][flag].is_boolean(), "{name}.{flag}");
        }
    }

    for (cmd_id, expected_effects) in [
        ("project.inspect", Effects::NONE.with(Effects::IDEMPOTENT)),
        ("sheet.delete", Effects::MUTATES_DOCUMENT.with(Effects::MAY_DISCARD_DATA)),
        ("export.svg", Effects::WRITES_FILESYSTEM.with(Effects::IDEMPOTENT)),
        (
            "project.open",
            Effects::MUTATES_DOCUMENT
                .with(Effects::READS_FILESYSTEM)
                .with(Effects::MAY_DISCARD_DATA)
                .with(Effects::MODIFIES_CHECKPOINTS)
                .with(Effects::MODIFIES_IMAGE_ASSETS),
        ),
    ] {
        let spec = registry().get(cmd_id).expect("spec exists");
        assert_eq!(spec.effects, expected_effects);
        let tool_name = command_id_to_mcp_tool_name(cmd_id);
        let wire = wire_tools.iter().find(|t| t["name"] == tool_name).expect("wire tool");
        assert_eq!(wire["annotations"], serde_json::to_value(ToolAnnotations::from_effects(expected_effects)).expect("ann"), "{cmd_id}");
    }
}

#[test]
fn structured_is_error_snapshot_includes_all_canonical_fields() {
    let mut state = McpServerState::new();

    let missing_sheet =
        rpc_roundtrip(&mut state, 1, "tools/call", json!({ "name": "doc_inspect", "arguments": { "sheet_id": "does-not-exist" } })).expect("rpc");
    let result = &missing_sheet["result"];
    assert_eq!(result["isError"], json!(true));
    let sc = result["structuredContent"].as_object().expect("structuredContent object");
    for key in ["code", "category", "message", "retryable", "remediation", "details"] {
        assert!(sc.contains_key(key), "missing structured error key '{key}' in {sc:?}");
    }
    assert_eq!((&sc["code"], &sc["category"], &sc["retryable"]), (&json!("not_found"), &json!("state"), &json!(false)));
    let text_json: Value = serde_json::from_str(result["content"][0]["text"].as_str().expect("error json text")).expect("parse text json");
    assert_eq!(text_json, result["structuredContent"]);

    run_tool_cases(
        &mut state,
        &[ToolCallCase {
            label: "ui_headless",
            tool: "command_run",
            args: json!({ "command_id": "ui.navigator.toggle", "params": {} }),
            expect: ToolExpect::IsErrorCode("conflict"),
            check: |v| {
                assert_eq!(v["category"], json!("state"));
                assert!(v["remediation"].as_str().is_some_and(|s| !s.is_empty()));
                Ok(())
            },
        }],
    )
    .expect("ui headless error");
}

#[test]
fn initialize_resources_and_prompts_work_end_to_end() {
    let mut state = McpServerState::new();

    run_rpc_cases(
        &mut state,
        1,
        &[RpcCase {
            label: "initialize",
            method: "initialize",
            params: json!({ "protocolVersion": "2024-11-05", "capabilities": {}, "clientInfo": { "name": "surface-test", "version": "1.0" } }),
            expected_err_code: None,
            check: |r| {
                let res = &r["result"];
                assert_eq!(res["capabilities"]["tools"]["listChanged"], json!(true));
                assert!(res["capabilities"]["resources"].is_object() && res["capabilities"]["prompts"].is_object());
                assert!(res["instructions"].as_str().is_some_and(|s| s.contains("enable_toolset")));
                Ok(())
            },
        }],
    )
    .expect("initialize");

    run_command_steps(
        &mut state,
        &[
            ("sheet.createData", json!({ "sheet_id": "xy-res", "title": "Resource Assay", "kind": "xy", "rows": 5, "cols": 1, "replicates": 1, "auto_family": true, "info_sheet_id": "info-res", "graph_sheet_id": "graph-res" })),
            ("table.setXCells", json!({ "sheet_id": "xy-res", "values": [-9.0, -8.0, -7.0, -6.0, -5.0] })),
            ("table.setCells", json!({ "sheet_id": "xy-res", "edits": [{ "row": 0, "col": 0, "value": 5.0 }, { "row": 1, "col": 0, "value": 20.0 }, { "row": 2, "col": 0, "value": 50.0 }, { "row": 3, "col": 0, "value": 80.0 }, { "row": 4, "col": 0, "value": 95.0 }] })),
            ("fit.run", json!({ "sheet_id": "fit-res", "source_sheet_id": "xy-res", "equation_id": "log_agonist_vs_response_4pl" })),
        ],
    )
    .expect("seed fit-res");

    run_rpc_cases(
        &mut state,
        2,
        &[
            RpcCase {
                label: "resources_list",
                method: "resources/list",
                params: json!({}),
                expected_err_code: None,
                check: |r| {
                    let uris: Vec<&str> = r["result"]["resources"].as_array().expect("resources").iter().filter_map(|x| x["uri"].as_str()).collect();
                    for exp in ["sheet://xy-res", "sheet://info-res", "sheet://fit-res", "sheet://graph-res", "result://fit-res"] {
                        assert!(uris.contains(&exp), "missing {exp} in {uris:?}");
                    }
                    Ok(())
                },
            },
            RpcCase {
                label: "read_sheet",
                method: "resources/read",
                params: json!({ "uri": "sheet://xy-res" }),
                expected_err_code: None,
                check: |r| {
                    let v: Value = serde_json::from_str(r["result"]["contents"][0]["text"].as_str().expect("text")).expect("json");
                    assert_eq!((&v["section"], &v["id"]), (&json!("data"), &json!("xy-res")));
                    Ok(())
                },
            },
            RpcCase {
                label: "read_result",
                method: "resources/read",
                params: json!({ "uri": "result://fit-res" }),
                expected_err_code: None,
                check: |r| {
                    assert_eq!(r["result"]["contents"][0]["mimeType"], json!("application/json"));
                    let v: Value = serde_json::from_str(r["result"]["contents"][0]["text"].as_str().expect("text")).expect("json");
                    assert_eq!(v["id"], json!("fit-res"));
                    assert!(!v["scalars"].as_array().expect("scalars").is_empty());
                    Ok(())
                },
            },
            RpcCase {
                label: "read_missing",
                method: "resources/read",
                params: json!({ "uri": "result://nope" }),
                expected_err_code: Some(ERR_RESOURCE_NOT_FOUND),
                check: noop_check,
            },
            RpcCase {
                label: "read_bad_scheme",
                method: "resources/read",
                params: json!({ "uri": "file:///etc/passwd" }),
                expected_err_code: Some(ERR_INVALID_PARAMS),
                check: noop_check,
            },
            RpcCase {
                label: "prompts_list",
                method: "prompts/list",
                params: json!({}),
                expected_err_code: None,
                check: |r| {
                    let names: Vec<&str> = r["result"]["prompts"].as_array().expect("prompts").iter().filter_map(|p| p["name"].as_str()).collect();
                    assert!(names.contains(&"dose_response_curve_fit") && names.contains(&"choose_two_group_test"));
                    Ok(())
                },
            },
            RpcCase {
                label: "prompt_dose",
                method: "prompts/get",
                params: json!({ "name": "dose_response_curve_fit", "arguments": { "sheet_id": "xy-res", "response_type": "antagonist" } }),
                expected_err_code: None,
                check: |r| {
                    let txt = r["result"]["messages"][0]["content"]["text"].as_str().expect("prompt text");
                    assert!(txt.contains("xy-res") && txt.contains("log_inhibitor_vs_response_4pl"));
                    Ok(())
                },
            },
            RpcCase {
                label: "prompt_two_group",
                method: "prompts/get",
                params: json!({ "name": "choose_two_group_test", "arguments": { "sheet_id": "col-a", "paired": "false", "parametric": "false" } }),
                expected_err_code: None,
                check: |r| {
                    assert!(r["result"]["messages"][0]["content"]["text"].as_str().is_some_and(|t| t.contains("Mann-Whitney")));
                    Ok(())
                },
            },
            RpcCase {
                label: "prompt_unknown",
                method: "prompts/get",
                params: json!({ "name": "nonexistent_prompt" }),
                expected_err_code: Some(ERR_INVALID_PARAMS),
                check: noop_check,
            },
        ],
    )
    .expect("resources and prompts rpc cases");
}

#[test]
fn workdir_guard_blocks_parent_traversal_and_outside_paths_on_all_io_surfaces() {
    let dir = TempDir::new("mcp-workdir").expect("temp dir");
    let sandbox_root = dir.path.join("sandbox");
    let outside_dir = dir.path.join("outside");
    fs::create_dir_all(&sandbox_root).expect("sandbox dir");
    fs::create_dir_all(&outside_dir).expect("outside dir");

    let outside_csv = outside_dir.join("secret.csv");
    fs::write(&outside_csv, "X,Y\n1,2\n").expect("outside csv");
    fs::write(sandbox_root.join("inside.csv"), "X,Y\n1,10\n2,20\n").expect("inside csv");

    let mut state = McpServerState::with_workdir(&sandbox_root).expect("with_workdir");
    let escape_cb = outside_dir.join("escape.curvebook");
    let cases = [
        ToolCallCase {
            label: "open_rel_esc",
            tool: "open_file",
            args: json!({ "path": "../outside/secret.csv" }),
            expect: ToolExpect::IsErrorCode("path_escape"),
            check: |sc| {
                assert_eq!(sc["category"], json!("policy"));
                Ok(())
            },
        },
        ToolCallCase {
            label: "open_abs_esc",
            tool: "open_file",
            args: json!({ "path": outside_csv.display().to_string() }),
            expect: ToolExpect::IsErrorCode("path_escape"),
            check: noop_check,
        },
        ToolCallCase {
            label: "save_rel_esc",
            tool: "save_file",
            args: json!({ "path": "../escape.curvebook" }),
            expect: ToolExpect::IsErrorCode("path_escape"),
            check: noop_check,
        },
        ToolCallCase {
            label: "save_abs_esc",
            tool: "save_file",
            args: json!({ "path": escape_cb.display().to_string() }),
            expect: ToolExpect::IsErrorCode("path_escape"),
            check: noop_check,
        },
        ToolCallCase { label: "open_inside", tool: "open_file", args: json!({ "path": "inside.csv" }), expect: ToolExpect::Ok, check: noop_check },
        ToolCallCase {
            label: "export_esc",
            tool: "export",
            args: json!({ "format": "csv", "output_path": "../outside/leak.csv" }),
            expect: ToolExpect::IsErrorCode("path_escape"),
            check: noop_check,
        },
        ToolCallCase {
            label: "export_inside",
            tool: "export",
            args: json!({ "format": "csv", "output_path": "nested/out.csv" }),
            expect: ToolExpect::Ok,
            check: noop_check,
        },
        ToolCallCase {
            label: "save_inside",
            tool: "save_file",
            args: json!({ "path": "saved.curvebook" }),
            expect: ToolExpect::Ok,
            check: noop_check,
        },
        ToolCallCase {
            label: "cmd_save_esc",
            tool: "command_run",
            args: json!({ "command_id": "project.save", "params": { "path": "../outside/cmd_escape.curvebook" } }),
            expect: ToolExpect::IsErrorCode("path_escape"),
            check: noop_check,
        },
    ];
    run_tool_cases(&mut state, &cases).expect("workdir guard cases");

    assert!(!escape_cb.exists() && !outside_dir.join("leak.csv").exists() && !outside_dir.join("cmd_escape.curvebook").exists());
    assert!(Path::new(&sandbox_root.join("nested/out.csv")).exists() && sandbox_root.join("saved.curvebook").exists());
}

#[test]
fn mcp_workdir_persists_across_open_file_and_blocks_stored_external_link_recalculate() {
    use curvebook_doc::{
        CellCoord, CellValue, ImportFilterSpec, ImportLinkSpec, ImportPlacementSpec, LinkSource, LinkedDataRegion, SheetCellRange, SheetId,
    };
    use curvebook_format::save_project_file;

    let dir = TempDir::new("mcp-stored-link").expect("temp dir");
    let (sandbox_root, outside_dir) = (dir.path.join("sandbox"), dir.path.join("outside"));
    fs::create_dir_all(&sandbox_root).expect("sandbox dir");
    fs::create_dir_all(&outside_dir).expect("outside dir");

    let outside_secret = outside_dir.join("secret.csv");
    fs::write(&outside_secret, "999.0\n").expect("write outside");
    let inside_csv = sandbox_root.join("nested").join("allowed.csv");
    fs::create_dir_all(inside_csv.parent().expect("parent")).expect("mkdir nested");
    fs::write(&inside_csv, "77.5\n").expect("write inside");

    let build_archive = |archive_path: &Path, link_target: &str| {
        let mut builder = Session::from_document(ProjectDocument::new("Linked").expect("doc"));
        builder
            .execute("sheet.createData", json!({ "sheet_id": "col-1", "title": "Target", "kind": "Column", "rows": 2, "cols": 1 }))
            .expect("create");
        builder.execute("table.setCells", json!({ "sheet_id": "col-1", "edits": [{ "row": 0, "col": 0, "value": 10.0 }] })).expect("seed");
        let mut doc = builder.document().clone();
        doc.data_sheet_mut(&SheetId::new("col-1")).expect("col-1").linked_regions.push(LinkedDataRegion {
            id: String::from("link-1"),
            spec: ImportLinkSpec {
                source: LinkSource::ExternalDelimitedFile {
                    path: link_target.to_owned(),
                    delimiter: ',',
                    decimal_separator: '.',
                    relative_path: None,
                },
                filter: ImportFilterSpec::default(),
                placement: ImportPlacementSpec::default(),
            },
            target_range: SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(0, 0, 0)),
            provenance_summary: String::from("external link"),
            owned_cells: None,
            source_digest: None,
            record_source_constants: false,
        });
        save_project_file(archive_path, &doc).expect("save archive");
    };

    build_archive(&sandbox_root.join("escape_link.curvebook"), &outside_secret.display().to_string());
    build_archive(&sandbox_root.join("inside_link.curvebook"), "nested/allowed.csv");

    let mut state = McpServerState::with_workdir(&sandbox_root).expect("with_workdir");
    run_tool_cases(
        &mut state,
        &[
            ToolCallCase {
                label: "open_esc_archive",
                tool: "open_file",
                args: json!({ "path": "escape_link.curvebook" }),
                expect: ToolExpect::Ok,
                check: noop_check,
            },
            ToolCallCase {
                label: "recalc_esc",
                tool: "command_run",
                args: json!({ "command_id": "project.recalculate", "params": { "include_external_links": true } }),
                expect: ToolExpect::IsErrorCode("path_escape"),
                check: noop_check,
            },
        ],
    )
    .expect("escape link blocked");
    assert!(state.session().path_policy().is_constrained(), "path_policy must survive open_file");
    let cell_after_bad =
        state.session().document().data_sheet(&SheetId::new("col-1")).expect("col-1").archetype.data_cell(CellCoord::new(0, 0, 0)).map(|c| &c.value);
    assert_eq!(cell_after_bad, Some(&CellValue::Number(10.0)));

    run_tool_cases(
        &mut state,
        &[
            ToolCallCase {
                label: "open_ok_archive",
                tool: "open_file",
                args: json!({ "path": "inside_link.curvebook" }),
                expect: ToolExpect::Ok,
                check: noop_check,
            },
            ToolCallCase {
                label: "recalc_ok",
                tool: "command_run",
                args: json!({
                    "command_id": "project.recalculate",
                    "params": { "include_external_links": true, "authorized_external_paths": ["nested/allowed.csv"] }
                }),
                expect: ToolExpect::Ok,
                check: noop_check,
            },
        ],
    )
    .expect("inside link succeeds");
    let cell_after_ok =
        state.session().document().data_sheet(&SheetId::new("col-1")).expect("col-1").archetype.data_cell(CellCoord::new(0, 0, 0)).map(|c| &c.value);
    assert_eq!(cell_after_ok, Some(&CellValue::Number(77.5)));
}

#[test]
fn r10_10_analysis_toolset_exposes_and_executes_stats_pvalue_stack() {
    let mut state = McpServerState::new();
    for group in ["analysis", "sheet", "table"] {
        call_ok_json(&mut state, "enable_toolset", json!({ "group": group })).expect("enable group");
    }
    assert_eq!(command_id_to_mcp_tool_name("stats.pvalueStack"), "stats_pvalue_stack");

    let listed = rpc_roundtrip(&mut state, 100, "tools/list", json!({})).expect("tools/list");
    let pstack_tool =
        listed["result"]["tools"].as_array().expect("tools").iter().find(|t| t["name"] == "stats_pvalue_stack").expect("stats_pvalue_stack");
    assert_eq!(pstack_tool["annotations"]["readOnlyHint"], json!(false));

    run_tool_cases(
        &mut state,
        &[
            ToolCallCase { label: "create", tool: "sheet_create_data", args: json!({ "sheet_id": "mcp-pvals", "title": "MCP P Stack", "kind": "column", "rows": 4, "cols": 1 }), expect: ToolExpect::Ok, check: noop_check },
            ToolCallCase {
                label: "set_cells",
                tool: "table_set_cells",
                args: json!({ "sheet_id": "mcp-pvals", "edits": [{ "row": 0, "col": 0, "value": 0.002 }, { "row": 1, "col": 0, "value": 0.015 }, { "row": 2, "col": 0, "value": 0.045 }, { "row": 3, "col": 0, "value": 0.600 }] }),
                expect: ToolExpect::Ok,
                check: noop_check,
            },
            ToolCallCase {
                label: "pstack",
                tool: "stats_pvalue_stack",
                args: json!({ "sheet_id": "mcp-res-pstack", "source_sheet_id": "mcp-pvals", "method": "holm", "threshold": 0.05 }),
                expect: ToolExpect::Ok,
                check: |v| {
                    let p = &v["payload"];
                    assert_eq!((&p["sheet_id"], &p["scalars"]["TotalInputCount"]["value"], &p["scalars"]["TotalDiscoveries"]["value"]), (&json!("mcp-res-pstack"), &json!(4.0), &json!(2.0)));
                    Ok(())
                },
            },
        ],
    )
    .expect("pstack flow");
}

#[test]
fn rv94_two_group_prompt_interpolates_sheet_id_when_unpaired_unknown() {
    let mut state = McpServerState::new();
    let resp = rpc_roundtrip(
        &mut state,
        101,
        "prompts/get",
        json!({ "name": "choose_two_group_test", "arguments": { "sheet_id": "col-cohort-94", "paired": "false", "parametric": "unknown" } }),
    )
    .expect("prompts/get");
    let text = resp["result"]["messages"][0]["content"]["text"].as_str().expect("prompt text");
    assert!(text.contains("sheet://col-cohort-94"), "expected interpolated sheet://col-cohort-94, got:\n{text}");
    assert!(!text.contains("{sheet_id}"), "unsubstituted literal {{sheet_id}} leaked into prompt:\n{text}");
}

#[test]
fn rv95_resources_read_caps_csv_preview_rows_and_bytes_and_surfaces_export_errors() {
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 250).unwrap();
    for r in 0..250 {
        xy.x_cells[r][0] = Cell::number(r as f64);
        xy.data_sets[0].cells[r][0] = Cell::number((r * 2) as f64);
    }
    let mut doc = ProjectDocument::new("RV-95 Preview Caps").unwrap();
    doc.add_data_sheet(DataSheet::new("xy-many-rows", "Many Rows", TableArchetype::Xy(xy)).unwrap()).unwrap();

    let val: Value =
        serde_json::from_str(read_resource(&doc, "sheet://xy-many-rows").expect("row-capped")[0].text.as_deref().expect("text")).unwrap();
    let preview = val["csv_preview"].as_str().unwrap();
    assert_eq!((&val["rows"], &val["csv_preview_truncated"], preview.lines().count()), (&json!(250), &json!(true), 101));
    assert!(!preview.contains("249,498"), "tail rows must not be serialized in preview");

    let mut wide_xy = XyTable::new(SubcolumnMode::Single, 200, 80).unwrap();
    for (c, ds) in wide_xy.data_sets.iter_mut().enumerate() {
        ds.title = format!("Col_{c:03}_LongTitleHeader");
        for (r, row) in ds.cells.iter_mut().enumerate() {
            row[0] = Cell::number(1000.123456 + (r as f64) + (c as f64) * 0.01);
        }
    }
    doc.add_data_sheet(DataSheet::new("xy-wide", "Wide Sheet", TableArchetype::Xy(wide_xy)).unwrap()).unwrap();
    let wide_val: Value =
        serde_json::from_str(read_resource(&doc, "sheet://xy-wide").expect("byte-capped")[0].text.as_deref().expect("text")).unwrap();
    assert_eq!(wide_val["csv_preview_truncated"], json!(true));
    assert!(wide_val["csv_preview"].as_str().unwrap().len() <= 65_536);

    let mut bad_xy = XyTable::new(SubcolumnMode::Single, 1, 3).unwrap();
    bad_xy.x_cells.pop();
    let mut bad_doc = ProjectDocument::new("Invalid Preview").unwrap();
    let mut ok_ds = DataSheet::new("xy-bad", "Bad Sheet", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 1, 3).unwrap())).unwrap();
    ok_ds.archetype = TableArchetype::Xy(bad_xy);
    bad_doc.data_sheets.push(ok_ds);

    let err = read_resource(&bad_doc, "sheet://xy-bad").expect_err("corrupt sheet export must surface error");
    assert!(matches!(err, ResourceError::Internal(msg) if msg.contains("CSV preview export failed")));
}

#[test]
fn ui_state_and_filesystem_write_tools_report_worst_case_annotations() {
    let mut state = McpServerState::new();
    call_ok_json(&mut state, "enable_toolset", json!({ "group": "all" })).expect("enable all");

    let tools = list_tools_for_state(&state);
    let by_name: BTreeMap<&str, ToolAnnotations> = tools.iter().map(|t| (t.name.as_str(), t.annotations)).collect();

    for tool_name in ["enable_toolset", "sheet_select"] {
        assert!(!by_name[tool_name].read_only_hint, "{tool_name} modifies UI/session state");
    }
    for tool_name in [
        "export_file",
        "save_file",
        "project_save",
        "project_save_template",
        "table_export_csv",
        "export_svg",
        "export_pdf",
        "export_png",
        "export_tiff",
        "analysis_export_csv",
        "analysis_export_json",
    ] {
        let ann = by_name[tool_name];
        assert!(ann.destructive_hint && !ann.read_only_hint && ann.open_world_hint, "{tool_name}");
    }
    for tool_name in ["inspect_project", "list_commands", "render_preview", "list_toolsets"] {
        let ann = by_name[tool_name];
        assert!(ann.read_only_hint && !ann.destructive_hint, "{tool_name}");
    }
    let create_ann = by_name["create_project"];
    assert!(!create_ann.read_only_hint && create_ann.destructive_hint && !create_ann.open_world_hint, "create_project");
    for spec in registry().specs() {
        let name = command_id_to_mcp_tool_name(spec.id);
        let ann = by_name[name.as_str()];
        if spec.effects.contains(Effects::WRITES_FILESYSTEM) {
            assert!(ann.destructive_hint && !ann.read_only_hint, "command `{}` ({name})", spec.id);
        }
        if spec.effects.contains(Effects::CHANGES_UI_STATE) {
            assert!(!ann.read_only_hint, "command `{}` ({name})", spec.id);
        }
    }
}

#[test]
fn path_policy_extra_keys_gui_tab_screenshot_and_batch_cap_overflow() {
    let td = TempDir::new("policy_keys").unwrap();
    let csv = td.child("in.csv");
    fs::write(&csv, "X,Y\n1,2\n").unwrap();
    let (out_cb, out_csv) = (td.child("out.curvebook"), td.child("out.csv"));

    let mut state = McpServerState::new();
    state.session_mut().set_path_policy(ExternalPathPolicy::RejectExternal);
    let reject_cases: Vec<ToolCallCase> = [
        ("open_file", json!({ "path": csv.display().to_string() })),
        ("save_file", json!({ "path": out_cb.display().to_string() })),
        ("export", json!({ "format": "csv", "output_path": out_csv.display().to_string() })),
        ("command_run", json!({ "command_id": "project.save", "params": { "path": out_cb.display().to_string() } })),
        ("command_run", json!({ "command_id": "project.save", "params": { "destination_path": out_cb.display().to_string() } })),
        ("command_batch", json!({ "commands": [{ "command_id": "project.save", "params": { "output_path": out_cb.display().to_string() } }] })),
    ]
    .into_iter()
    .map(|(tool, args)| ToolCallCase { label: tool, tool, args, expect: ToolExpect::IsErrorCode("path_escape"), check: noop_check })
    .collect();
    run_tool_cases(&mut state, &reject_cases).unwrap();
    assert!(!out_cb.exists() && !out_csv.exists());

    let wd = td.child("wd");
    fs::create_dir_all(&wd).unwrap();
    let mut sandboxed = McpServerState::with_workdir(&wd).unwrap();
    let extra_key_cases: Vec<ToolCallCase> = ["dir", "directory", "destination_path", "unpacked_dir", "output_path"]
        .into_iter()
        .map(|key| {
            let mut obj = serde_json::Map::new();
            obj.insert(key.to_owned(), json!("../escape.out"));
            ToolCallCase {
                label: key,
                tool: "command_run",
                args: json!({ "command_id": "project.save", "params": Value::Object(obj) }),
                expect: ToolExpect::IsErrorCode("path_escape"),
                check: noop_check,
            }
        })
        .collect();
    run_tool_cases(&mut sandboxed, &extra_key_cases).unwrap();

    let (host, calls, next_reply) = RecordingGuiHost::with_session(Session::new());
    let mut gui = McpServerState::with_gui_host(Box::new(host));
    call_ok_json(&mut gui, "ui_switch_tab", json!({ "tab": 1 })).unwrap();
    *next_reply.lock_or_recover().unwrap() =
        Some(json!({ "path": "/tmp/shot.png", "width_px": 2400, "height_px": 1800, "dpi": 300, "byte_len": 13_000_000, "inline_omitted": true }));
    let shot = call_ok_json(&mut gui, "ui_screenshot", json!({ "target": "full_window" })).unwrap();
    assert_eq!(shot["inline_omitted"], json!(true));
    assert_eq!(calls.lock_or_recover().unwrap()[0].1["tab"], json!("1"));

    let mut headless = McpServerState::new();
    let too_many: Vec<Value> = (0..1_001).map(|_| json!({ "command_id": "project.inspect", "params": {} })).collect();
    assert!(
        matches!(call_tool(&mut headless, "command_batch", json!({ "commands": too_many })), Err(ToolCallError::InvalidParams(ref m)) if m.contains("1000"))
    );

    let mut live = McpServerState::with_control_port(49813).unwrap().with_control_handler(|method, params| {
        if method == "command.batch" {
            return Err(String::from(if params["commands"].as_array().map_or(0, Vec::len) == 2 {
                "control response exceeds maximum control line size (16777216 bytes)"
            } else {
                "command.batch exceeds maximum step limit (1000)"
            }));
        }
        Ok(json!({}))
    });
    run_tool_cases(
        &mut live,
        &[
            ToolCallCase {
                label: "ovf_persisted",
                tool: "command_batch",
                args: json!({ "atomic": true, "commands": [{ "command_id": "project.save", "params": { "path": "saved.curvebook" } }, { "command_id": "project.inspect", "params": {} }] }),
                expect: ToolExpect::IsError,
                check: |sc| {
                    assert_eq!((&sc["filesystem_side_effects_persisted"], &sc["failed_index"]), (&json!(true), &json!(1)));
                    Ok(())
                },
            },
            ToolCallCase {
                label: "pre_reject",
                tool: "command_batch",
                args: json!({ "atomic": true, "commands": [{ "command_id": "project.save", "params": { "path": "saved.curvebook" } }] }),
                expect: ToolExpect::IsError,
                check: |sc| {
                    assert_eq!((&sc["rolled_back"], &sc["filesystem_side_effects_persisted"]), (&json!(true), &json!(false)));
                    Ok(())
                },
            },
        ],
    )
    .unwrap();
}

#[test]
fn filtered_result_resource_matches_unfiltered_export_fields_and_float_guards() {
    let mut state = McpServerState::new();
    run_command_steps(
        &mut state,
        &[
            ("sheet.createData", json!({ "sheet_id": "xy-1", "title": "Dose", "kind": "Xy", "cols": 1, "rows": 5, "x_mode": { "GeneratedSequence": { "start": 1.0, "step": 1.0, "progression": "Arithmetic" } } })),
            ("table.setCells", json!({ "sheet_id": "xy-1", "edits": [{ "row": 0, "col": 0, "value": 2.1 }, { "row": 1, "col": 0, "value": 3.9 }, { "row": 2, "col": 0, "value": 6.2 }, { "row": 3, "col": 0, "value": 7.8 }, { "row": 4, "col": 0, "value": 99.0 }] })),
            ("table.excludeCellsWithReason", json!({ "sheet_id": "xy-1", "row": 4, "col": 0, "reason_tag": "outlier_test" })),
            ("analysis.run", json!({ "sheet_id": "res-lin", "source_sheet_id": "xy-1", "kind": "linear" })),
        ],
    )
    .expect("seed filtered result");

    let mut doc = state.session().document().clone();
    if let Some(rs) = doc.result_sheet_mut(&curvebook_doc::SheetId::new("res-lin"))
        && rs.cell_details.is_empty()
    {
        rs.cell_details.push(curvebook_doc::ResultCellDetail {
            tab_id: rs.tabs.first().map_or_else(String::new, |t| t.id.clone()),
            row: 0,
            col: 0,
            raw_value: Some(2.0),
            detail: String::from("slope"),
        });
    }
    assert!(doc.result_sheet(&curvebook_doc::SheetId::new("res-lin")).unwrap().observation_accounting().is_some());

    let full_json: Value =
        serde_json::from_str(read_resource(&doc, "result://res-lin").expect("unfiltered")[0].text.as_deref().expect("text")).unwrap();
    assert!(full_json.get("provenance").is_some() && full_json.get("cell_details").is_some() && full_json.get("observation_accounting").is_some());

    let eq_json: Value =
        serde_json::from_str(read_resource(&doc, "result://res-lin?max_rows=100&include_curves=true").expect("eq")[0].text.as_deref().expect("text"))
            .unwrap();
    assert_eq!(eq_json, full_json, "filtered result JSON must equal unfiltered export_result_sheet_json");

    let first_tab = full_json["tabs"].as_array().and_then(|arr| arr.first()).and_then(|t| t["id"].as_str()).expect("first tab id");
    let filt_uri = format!("result://res-lin?tab_id={first_tab}&max_rows=2&include_curves=false");
    let filt_json: Value = serde_json::from_str(read_resource(&doc, &filt_uri).expect("filt")[0].text.as_deref().expect("text")).unwrap();
    assert_eq!(
        (&filt_json["provenance"], &filt_json["cell_details"], &filt_json["observation_accounting"]),
        (&full_json["provenance"], &full_json["cell_details"], &full_json["observation_accounting"])
    );
    assert_eq!(filt_json["tabs"].as_array().unwrap().len(), 1);
    assert_eq!(filt_json["fitted_curves"].as_array().and_then(|arr| arr.first()).and_then(|c| c.get("points_omitted")), Some(&json!(true)));

    doc.result_sheet_mut(&curvebook_doc::SheetId::new("res-lin")).unwrap().cell_details.first_mut().unwrap().raw_value = Some(f64::NAN);
    assert!(matches!(read_resource(&doc, "result://res-lin"), Err(ResourceError::Internal(_))));
    assert!(matches!(read_resource(&doc, &filt_uri), Err(ResourceError::Internal(_))));
}

#[test]
fn mcp_consumed_command_schemas_preserve_nullable_open_maps_and_deprecated_aliases() {
    let mut state = McpServerState::new();
    let out = call_ok_json(&mut state, "command_list", json!({ "include_schemas": true, "include_ui": false })).expect("command_list");
    let commands = out["commands"].as_array().expect("commands array");
    assert!(!commands.is_empty());

    let find_schema = |cmd_id: &str| -> &Value {
        commands
            .iter()
            .find(|c| c.get("id").and_then(Value::as_str) == Some(cmd_id))
            .and_then(|c| c.get("input_schema"))
            .unwrap_or_else(|| panic!("missing `{cmd_id}`"))
    };
    fn assert_mcp_clean(val: &Value, cmd_id: &str) {
        match val {
            Value::Object(map) => {
                for banned in ["$schema", "$defs", "$ref"] {
                    assert!(!map.contains_key(banned), "MCP schema `{cmd_id}` leaked `{banned}`");
                }
                for child in map.values() {
                    assert_mcp_clean(child, cmd_id);
                }
            }
            Value::Array(items) => items.iter().for_each(|item| assert_mcp_clean(item, cmd_id)),
            _ => {}
        }
    }

    for entry in commands {
        assert_mcp_clean(entry.get("input_schema").expect("input_schema"), entry["id"].as_str().expect("id"));
    }
    assert_eq!(find_schema("graph.setAxes").pointer("/properties/y2_axis/type"), Some(&json!(["object", "null"])));
    assert_eq!(find_schema("graph.setAxes").get("additionalProperties"), Some(&json!(true)));
    assert_eq!(find_schema("analysis.updateParams").pointer("/properties/title/type"), Some(&json!(["string", "null"])));
    assert_eq!(find_schema("analysis.updateParams").get("additionalProperties"), Some(&json!(true)));
    assert_eq!(find_schema("analyze.run").get("additionalProperties"), Some(&json!(false)));
    assert_eq!(find_schema("graph.setSpec").get("additionalProperties"), Some(&json!(true)));
    let create_data = find_schema("sheet.createData");
    assert!(create_data.get("x-deprecated-aliases").is_none() && create_data.get("x-aliases").is_none());
}

#[test]
fn mcp_csv_preview_respects_multiline_quoted_record_boundaries() {
    // CB-220: multiline quoted cells must not be split by `doc_inspect` or `curvebook://sheets/...`.
    let mut state = McpServerState::new();
    for group in ["sheet", "table"] {
        call_ok_json(&mut state, "enable_toolset", json!({ "group": group })).expect("enable group");
    }
    call_ok_json(&mut state, "sheet_create_data", json!({ "sheet_id": "ml", "title": "Multiline", "kind": "column", "rows": 2, "cols": 1 }))
        .expect("create sheet");
    call_ok_json(
        &mut state,
        "table_set_cells",
        json!({ "sheet_id": "ml", "edits": [{ "row": 0, "col": 0, "value": "first\nsecond" }, { "row": 1, "col": 0, "value": "row2" }] }),
    )
    .expect("set cells");

    let one_row = call_ok_json(&mut state, "doc_inspect", json!({ "sheet_id": "ml", "detail": "full", "max_rows": 1 })).expect("inspect 1 row");
    let preview_1 = one_row["csv_preview"].as_str().expect("csv_preview 1");
    assert_eq!(preview_1.chars().filter(|&c| c == '"').count() % 2, 0, "unterminated quote in 1-row preview: {preview_1:?}");
    assert!(preview_1.contains("first\nsecond"), "1-row preview must keep full multiline cell: {preview_1:?}");
    assert_eq!(one_row["csv_preview_truncated"], json!(true));

    let two_rows = call_ok_json(&mut state, "doc_inspect", json!({ "sheet_id": "ml", "detail": "full", "max_rows": 2 })).expect("inspect 2 rows");
    let preview_2 = two_rows["csv_preview"].as_str().expect("csv_preview 2");
    assert!(preview_2.contains("first\nsecond") && preview_2.contains("row2"), "2-row preview must include both records: {preview_2:?}");
    assert_eq!(two_rows["csv_preview_truncated"], json!(false));

    let res = rpc_roundtrip(&mut state, 220, "resources/read", json!({ "uri": "sheet://ml?max_rows=1" })).expect("resource read");
    let res_text = res["result"]["contents"][0]["text"].as_str().expect("resource text");
    let res_json: Value = serde_json::from_str(res_text).expect("resource json");
    let res_preview = res_json["csv_preview"].as_str().expect("resource csv_preview");
    assert!(res_preview.contains("first\nsecond"), "resource preview must keep full multiline cell: {res_preview:?}");
    assert_eq!(res_preview.chars().filter(|&c| c == '"').count() % 2, 0);
}

#[test]
fn core_tools_expose_titles_output_schemas_and_full_parameter_descriptions() {
    fn assert_all_properties_described(schema: &Value, path: &str) {
        if let Some(props) = schema.get("properties").and_then(Value::as_object) {
            for (prop_name, prop_schema) in props {
                let prop_path = format!("{path}.{prop_name}");
                let desc = prop_schema.get("description").and_then(Value::as_str).unwrap_or("");
                assert!(!desc.trim().is_empty(), "missing or empty description on `{prop_path}`");
                assert_all_properties_described(prop_schema, &prop_path);
            }
        }
        if let Some(items) = schema.get("items") {
            assert_all_properties_described(items, &format!("{path}[]"));
        }
    }

    let mut state = McpServerState::new();
    let core_reply = rpc_roundtrip(&mut state, 301, "tools/list", json!({})).expect("core tools/list");
    let core_tools = core_reply["result"]["tools"].as_array().expect("core tools array");
    assert_eq!(core_tools.len(), 12);

    let mut core_names = BTreeSet::new();
    for tool in core_tools {
        let name = tool["name"].as_str().expect("tool name");
        core_names.insert(name.to_owned());
        assert!(tool["title"].as_str().is_some_and(|t| !t.trim().is_empty()), "core tool `{name}` must expose non-empty `title`");
        let output_schema = tool.get("outputSchema").unwrap_or_else(|| panic!("core tool `{name}` missing `outputSchema`"));
        assert_eq!(output_schema["type"], json!("object"), "core tool `{name}` outputSchema must be an object schema");
        assert_all_properties_described(&tool["inputSchema"], name);
    }

    call_ok_json(&mut state, "enable_toolset", json!({ "groups": ["sheet", "gui"] })).expect("enable sheet + gui");
    let full_reply = rpc_roundtrip(&mut state, 302, "tools/list", json!({})).expect("full tools/list");
    let all_tools = full_reply["result"]["tools"].as_array().expect("all tools array");
    assert_eq!(all_tools.len(), 12 + registry().specs_by_group(CommandGroup::Sheet).len() + 7);

    for tool in all_tools {
        let name = tool["name"].as_str().expect("tool name");
        assert!(tool["title"].as_str().is_some_and(|t| !t.trim().is_empty()), "tool `{name}` must expose non-empty `title`");
        if !core_names.contains(name) {
            assert!(tool.get("outputSchema").is_none(), "non-core tool `{name}` should omit `outputSchema`");
        }
    }
}

#[test]
fn all_seven_workflow_prompts_list_render_validate_and_cite_valid_commands() {
    let mut state = McpServerState::new();

    let expected_prompts = [
        "dose_response_curve_fit",
        "choose_two_group_test",
        "publication_figure_checklist",
        "anova_multiple_comparisons",
        "survival_kaplan_meier",
        "microplate_dose_response",
        "import_and_audit_legacy_file",
    ];

    let list_reply = rpc_roundtrip(&mut state, 400, "prompts/list", json!({})).expect("prompts/list");
    let prompts = list_reply["result"]["prompts"].as_array().expect("prompts array");
    assert_eq!(prompts.len(), expected_prompts.len());
    let listed_names: Vec<&str> = prompts.iter().filter_map(|p| p["name"].as_str()).collect();
    assert_eq!(listed_names, expected_prompts);
    for prompt in prompts {
        let name = prompt["name"].as_str().expect("prompt name");
        assert!(prompt["title"].as_str().is_some_and(|t| !t.trim().is_empty()), "prompt `{name}` missing title");
        assert!(prompt["description"].as_str().is_some_and(|d| !d.trim().is_empty()), "prompt `{name}` missing description");
    }

    let valid_cases: Vec<(&str, Value, &[&str])> = vec![
        (
            "dose_response_curve_fit",
            json!({ "sheet_id": "xy-1", "response_type": "agonist" }),
            &["log_agonist_vs_response_4pl", "fit.run", "\"all_series\":true"],
        ),
        ("choose_two_group_test", json!({ "sheet_id": "col-1", "paired": "true", "parametric": "true" }), &["Paired Student's t-test", "stats.run"]),
        (
            "publication_figure_checklist",
            json!({ "graph_sheet_id": "graph-2", "target_format": "jpg" }),
            &["jpg", "jpeg_quality", "graph.preflightCheck"],
        ),
        ("publication_figure_checklist", json!({ "graph_sheet_id": "graph-2", "target_format": "emf" }), &["emf", "EMF", "graph.preflightCheck"]),
        ("anova_multiple_comparisons", json!({}), &["\"kind\":\"ordinary_one_way_anova\""]),
        (
            "anova_multiple_comparisons",
            json!({ "sheet_id": "col-anova", "design": "welch", "show_cld": "true" }),
            &["welch_anova", "stats.run", "graph.setCompactLetterDisplay", "exact"],
        ),
        (
            "anova_multiple_comparisons",
            json!({ "design": "kruskal_wallis", "show_cld": "false" }),
            &["kruskal_wallis", "graph.addComparisonBrackets"],
        ),
        ("anova_multiple_comparisons", json!({ "design": "two_way" }), &["grp-1", "two_way_anova"]),
        (
            "survival_kaplan_meier",
            json!({ "sheet_id": "surv-2", "compare_test": "log_rank" }),
            &["kaplan_meier", "gehan_breslow_wilcoxon\":false", "exact P values"],
        ),
        (
            "survival_kaplan_meier",
            json!({ "sheet_id": "surv-2", "compare_test": "gehan_breslow_wilcoxon" }),
            &["gehan_breslow_wilcoxon\":true", "Gehan-Breslow-Wilcoxon"],
        ),
        (
            "microplate_dose_response",
            json!({ "plate_path": "assay96.csv", "response_type": "antagonist" }),
            &["assay96.csv", "table.importPlateMap", "log_inhibitor_vs_response_4pl", "fit.run", "\"all_series\":true"],
        ),
        (
            "import_and_audit_legacy_file",
            json!({ "path": "archive.prism" }),
            &["archive.prism", "open_file", "project.recalculate", "result.generateReport", "graph.preflightCheck", "save_file"],
        ),
    ];

    let reg = registry();
    let known_prefixes = [
        "project.",
        "sheet.",
        "table.",
        "transform.",
        "stats.",
        "fit.",
        "graph.",
        "layout.",
        "result.",
        "analysis.",
        "analyze.",
        "edit.",
        "export.",
        "info.",
        "file.",
    ];

    for (idx, (name, arguments, needles)) in valid_cases.into_iter().enumerate() {
        let reply = rpc_roundtrip(&mut state, 410 + idx as i64, "prompts/get", json!({ "name": name, "arguments": arguments })).expect("prompts/get");
        assert!(reply.get("error").is_none(), "unexpected error for `{name}`: {reply}");
        let txt = reply["result"]["messages"][0]["content"]["text"].as_str().expect("prompt text");
        for needle in needles {
            assert!(txt.contains(needle), "prompt `{name}` missing `{needle}` in:\n{txt}");
        }
        // Verify every backtick-quoted engine command ID exists in cmd::registry().
        for segment in txt.split('`').skip(1).step_by(2) {
            if known_prefixes.iter().any(|p| segment.starts_with(p)) && !segment.contains(' ') {
                assert!(reg.get(segment).is_some(), "prompt `{name}` cited unknown engine command `{segment}`");
            }
        }
    }

    let invalid_cases = [
        ("publication_figure_checklist", json!({ "target_format": "bmp" })),
        ("anova_multiple_comparisons", json!({ "design": "three_way" })),
        ("anova_multiple_comparisons", json!({ "show_cld": "yes" })),
        ("anova_multiple_comparisons", json!({ "unexpected": "1" })),
        ("survival_kaplan_meier", json!({ "compare_test": "cox" })),
        ("survival_kaplan_meier", json!({ "sheet_id": "   " })),
        ("microplate_dose_response", json!({ "response_type": "partial" })),
        ("microplate_dose_response", json!({ "plate_path": 42 })),
        ("import_and_audit_legacy_file", json!({ "path": "" })),
        ("import_and_audit_legacy_file", json!({ "extra": "nope" })),
    ];

    for (idx, (name, arguments)) in invalid_cases.into_iter().enumerate() {
        let reply =
            rpc_roundtrip(&mut state, 500 + idx as i64, "prompts/get", json!({ "name": name, "arguments": arguments })).expect("invalid prompts/get");
        assert_eq!(reply["error"]["code"], json!(ERR_INVALID_PARAMS), "expected invalid params for `{name}` with {arguments}: {reply}");
    }
}

#[test]
fn create_project_lifecycle_guards_unsaved_edits_and_emits_resource_list_changed() {
    let mut state = McpServerState::new();

    // Clean start: creating a named project succeeds with discarded_unsaved = false.
    let created = call_ok_json(&mut state, "create_project", json!({ "title": "Assay Alpha" })).expect("create_project");
    assert_eq!(
        (&created["created"], &created["title"], &created["file_path"], &created["total_sheet_count"], &created["discarded_unsaved"]),
        (&json!(true), &json!("Assay Alpha"), &Value::Null, &json!(0), &json!(false))
    );

    // Seed a sheet so the project is dirty and has non-empty sheet inventory.
    call_ok_json(
        &mut state,
        "run_command",
        json!({ "command_id": "sheet.createData", "params": { "sheet_id": "d1", "kind": "column", "rows": 3, "cols": 2 } }),
    )
    .expect("create sheet");
    let before = call_ok_json(&mut state, "inspect_project", json!({})).expect("inspect_project");
    assert_eq!((&before["dirty"], &before["total_sheet_count"]), (&json!(true), &json!(1)));

    // Guarded reset (`discard_unsaved: false`) refuses with typed `conflict` and preserves state.
    let refused = call_tool(&mut state, "create_project", json!({ "title": "Blocked", "discard_unsaved": false })).expect("conflict result");
    assert!(refused.is_error);
    let sc = refused.structured_content.as_ref().expect("structured error");
    assert_eq!(sc["code"], json!("conflict"));
    assert!(sc["remediation"].as_str().is_some_and(|r| r.contains("save_file") && r.contains("discard_unsaved")));
    let still_present = call_ok_json(&mut state, "inspect_project", json!({})).expect("still present");
    assert_eq!((&still_present["title"], &still_present["total_sheet_count"]), (&json!("Assay Alpha"), &json!(1)));

    // Resetting over framed JSON-RPC clears sheets, reports discarded_unsaved = true, and emits resources/list_changed.
    let req = frame_cl(&json!({
        "jsonrpc": "2.0", "id": 601, "method": "tools/call",
        "params": { "name": "create_project", "arguments": { "title": "Fresh Study", "discard_unsaved": true } }
    }))
    .expect("frame_cl");
    let mut wire_out = Vec::new();
    serve(&mut Cursor::new(req), &mut wire_out, &mut state).expect("serve create_project");
    let frames = decode_cl_frames(&wire_out).expect("decode frames");
    assert_eq!(frames.len(), 2, "expected tool response + notifications/resources/list_changed: {frames:?}");
    assert_eq!(
        (
            &frames[0]["id"],
            &frames[0]["result"]["isError"],
            &frames[0]["result"]["structuredContent"]["created"],
            &frames[0]["result"]["structuredContent"]["title"],
            &frames[0]["result"]["structuredContent"]["total_sheet_count"],
            &frames[0]["result"]["structuredContent"]["discarded_unsaved"],
        ),
        (&json!(601), &json!(false), &json!(true), &json!("Fresh Study"), &json!(0), &json!(true))
    );
    assert_eq!(frames[1], json!({ "jsonrpc": "2.0", "method": "notifications/resources/list_changed" }));

    // Blank title and unknown arguments are rejected as InvalidParams.
    assert!(matches!(call_tool(&mut state, "create_project", json!({ "title": "   " })), Err(ToolCallError::InvalidParams(_))));
    assert!(matches!(call_tool(&mut state, "create_project", json!({ "bogus": true })), Err(ToolCallError::InvalidParams(_))));
}

#[test]
fn canonical_verb_noun_core_tools_and_legacy_aliases_share_semantics() {
    let mut state = McpServerState::new();

    // `list_commands` accepts canonical `detail: "compact"` and legacy `detail: "summary"`, matching `command_list`.
    let compact = call_ok_json(&mut state, "list_commands", json!({ "group": "project", "detail": "compact" })).expect("list_commands compact");
    let summary_alias = call_ok_json(&mut state, "command_list", json!({ "group": "project", "detail": "summary" })).expect("command_list summary");
    assert_eq!(compact, summary_alias);

    // `run_command_batch` and `run_command` execute canonically, and `inspect_project` matches `doc_inspect`.
    let batch = call_ok_json(
        &mut state,
        "run_command_batch",
        json!({
            "atomic": true,
            "commands": [
                { "command_id": "sheet.createData", "params": { "sheet_id": "col-1", "kind": "column", "rows": 2, "cols": 1 } },
                { "command_id": "table.setCell", "params": { "sheet_id": "col-1", "row": 0, "col": 0, "value": 12.5 } }
            ]
        }),
    )
    .expect("run_command_batch");
    assert_eq!(batch["count"], json!(2));

    let canon_inspect = call_ok_json(&mut state, "inspect_project", json!({})).expect("inspect_project");
    let alias_inspect = call_ok_json(&mut state, "doc_inspect", json!({})).expect("doc_inspect");
    assert_eq!(canon_inspect, alias_inspect);

    // `export_file` matches legacy `export` alias on inline CSV export.
    let canon_exp = call_tool(&mut state, "export_file", json!({ "format": "csv", "sheet_id": "col-1" })).expect("export_file");
    let alias_exp = call_tool(&mut state, "export", json!({ "format": "csv", "sheet_id": "col-1" })).expect("export alias");
    assert!(!canon_exp.is_error && !alias_exp.is_error);
    assert_eq!(canon_exp.content, alias_exp.content);

    // Opt-in async task execution works with canonical `run_command_batch`.
    let task_reply = rpc_roundtrip(
        &mut state,
        701,
        "tools/call",
        json!({
            "name": "run_command_batch",
            "arguments": {
                "atomic": true,
                "commands": [{ "command_id": "sheet.createData", "params": { "sheet_id": "async-col", "kind": "column", "rows": 2, "cols": 1 } }]
            },
            "task": { "ttlMs": 30000 }
        }),
    )
    .expect("async run_command_batch");
    assert_eq!(task_reply["result"]["resultType"], json!("task"));
    assert_eq!(task_reply["result"]["status"], json!("working"));
}

#[test]
fn unknown_tool_errors_only_recommend_listed_tools() {
    let mut state = McpServerState::new();
    let reply = rpc_roundtrip(&mut state, 899, "tools/list", json!({})).expect("tools/list");
    let tools = reply["result"]["tools"].as_array().expect("tools").clone();
    let listed: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
    for unknown in ["graph_create", "run_comand", "zzz_nothing_like_it"] {
        let reply = rpc_roundtrip(&mut state, 900, "tools/call", json!({ "name": unknown, "arguments": {} })).expect("reply");
        let message = reply["error"]["message"].as_str().expect("message").to_owned();
        let named: Vec<&str> = message.split('`').skip(1).step_by(2).filter(|t| t.contains('_')).collect();
        assert!(!named.is_empty(), "{message}");
        for tool in named {
            // `command_id: "graph.create"` is a parameter, not a tool.
            assert!(tool.starts_with("command_id") || listed.contains(&tool), "`{tool}` is not listed: {message}");
        }
    }
}

#[test]
fn doc_inspect_on_graph_exposes_accessible_overview_signed_gap_and_exact_values() {
    let mut state = McpServerState::new();
    call_ok_json(
        &mut state,
        "run_command",
        json!({
            "command_id": "sheet.createData",
            "params": { "sheet_id": "d-gap", "title": "Dose Gap", "kind": "xy", "rows": 3, "cols": 2, "x_title": "Dose (nM)" }
        }),
    )
    .expect("create data");
    call_ok_json(
        &mut state,
        "run_command",
        json!({
            "command_id": "table.setTitles",
            "params": { "sheet_id": "d-gap", "x_title": "Dose (nM)", "titles": ["Response A (%)", "Response B (%)"] }
        }),
    )
    .expect("set titles");
    call_ok_json(
        &mut state,
        "run_command",
        json!({ "command_id": "table.setXCells", "params": { "sheet_id": "d-gap", "values": [1.0, 4.0, 16.0] } }),
    )
    .expect("set X");
    call_ok_json(
        &mut state,
        "run_command",
        json!({
            "command_id": "table.setCells",
            "params": {
                "sheet_id": "d-gap",
                "edits": [
                    { "row": 0, "col": 0, "value": 15.0 },
                    { "row": 1, "col": 0, "value": 60.0 },
                    { "row": 2, "col": 0, "value": 95.0 },
                    { "row": 0, "col": 1, "value": 5.0 },
                    { "row": 1, "col": 1, "value": 35.0 },
                    { "row": 2, "col": 1, "value": 85.0 }
                ]
            }
        }),
    )
    .expect("set Y");
    call_ok_json(
        &mut state,
        "run_command",
        json!({ "command_id": "graph.create", "params": { "sheet_id": "g-gap", "data_sheet_id": "d-gap", "title": "Gap Plot" } }),
    )
    .expect("create graph");
    call_ok_json(
        &mut state,
        "run_command",
        json!({ "command_id": "graph.setAxes", "params": { "sheet_id": "g-gap", "axis": "x", "title": "Dose (nM)" } }),
    )
    .expect("set x axis");
    call_ok_json(
        &mut state,
        "run_command",
        json!({ "command_id": "graph.setAxes", "params": { "sheet_id": "g-gap", "axis": "y", "title": "Response (%)" } }),
    )
    .expect("set y axis");

    let inspected = call_ok_json(&mut state, "doc_inspect", json!({ "sheet_id": "g-gap" })).expect("doc_inspect graph");
    assert_eq!(inspected["is_empty_view"], json!(false));
    let overview = inspected["accessible_overview"].as_str().expect("accessible_overview");
    assert!(overview.contains("+25 percentage points at 4 nM (60% vs 35%)"), "{overview}");
    assert!(inspected.get("exact_values").is_none(), "compact doc_inspect must omit exact_values: {inspected}");

    let inspected_full =
        call_ok_json(&mut state, "doc_inspect", json!({ "sheet_id": "g-gap", "include_cells": true })).expect("doc_inspect graph full");
    assert_eq!(inspected_full["exact_values"].as_array().expect("exact_values").len(), 6);
}
