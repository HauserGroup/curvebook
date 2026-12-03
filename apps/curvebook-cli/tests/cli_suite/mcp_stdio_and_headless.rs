//! End-to-end `curvebook-cli mcp` stdio JSON-RPC surface, headless workflows,
//! progressive toolsets, workdir confinement, and session-reset save safety.

use std::env;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use curvebook_doc::{
    Cell, CellCoord, ColumnDesignHint, ColumnTable, DataSheet, ImportFilterSpec, ImportLinkSpec, ImportPlacementSpec, LinkSource, LinkedDataRegion,
    ProjectDocument, SheetCellRange, SheetId, TableArchetype,
};
use curvebook_engine::Session;
use curvebook_format::{ZipWriter, save_project_file};
use curvebook_svg::validate_svg_structure;
use serde_json::{Value, json};

use super::common::{
    CliHarness, McpChild, TempDir, TempWorkdir, assert_approx, decode_base64, read_framed_rpc, read_result_json, result_scalar_f64, result_tab,
    tab_cell_f64, write_framed_rpc,
};

fn assert_structured_error_shape(err_sc: &Value, expected_code: &str, context: &str) -> Result<(), String> {
    if err_sc["code"] != json!(expected_code) {
        return Err(format!("{context}: expected error code `{expected_code}`, got {err_sc}"));
    }
    if err_sc["category"].as_str().is_none_or(str::is_empty) {
        return Err(format!("{context}: missing `category` in {err_sc}"));
    }
    if err_sc["message"].as_str().is_none_or(str::is_empty) {
        return Err(format!("{context}: missing `message` in {err_sc}"));
    }
    if err_sc["retryable"].as_bool().is_none() {
        return Err(format!("{context}: missing `retryable` bool in {err_sc}"));
    }
    if err_sc.get("remediation").is_none() {
        return Err(format!("{context}: missing `remediation` field in {err_sc}"));
    }
    if matches!(expected_code, "path_escape" | "conflict") && err_sc["remediation"].as_str().is_none_or(str::is_empty) {
        return Err(format!("{context}: expected non-empty remediation for `{expected_code}` in {err_sc}"));
    }
    if err_sc.get("details").is_none() {
        return Err(format!("{context}: missing `details` field in {err_sc}"));
    }
    Ok(())
}

#[test]
fn r73_stdio_initialize_ping_ndjson_and_content_length() -> Result<(), String> {
    let mut child = McpChild::spawn(&["mcp"])?;
    let init = child.initialize()?;
    if init["serverInfo"]["name"] != json!("curvebook") {
        return Err(format!("unexpected serverInfo: {init}"));
    }
    if init["capabilities"]["tools"]["listChanged"] != json!(true) {
        return Err(format!("expected tools.listChanged=true: {init}"));
    }
    if init["capabilities"]["resources"]["listChanged"] != json!(false) || init["capabilities"]["prompts"]["listChanged"] != json!(false) {
        return Err(format!("unexpected resource/prompt capabilities: {init}"));
    }
    let instr = init["instructions"].as_str().ok_or("missing initialize instructions")?;
    if !instr.contains("doc_inspect") || !instr.contains("list_toolsets") || !instr.contains("enable_toolset") {
        return Err(format!("headless instructions missing workflow hints: {instr}"));
    }

    // Ping over Content-Length and raw NDJSON line framing on the same session.
    let ping_cl = child.request("ping", json!({}))?;
    if ping_cl["result"] != json!({}) {
        return Err(format!("ping Content-Length mismatch: {ping_cl}"));
    }
    let ping_ndjson = child.request_ndjson("ping", json!({}))?;
    if ping_ndjson["result"] != json!({}) {
        return Err(format!("ping NDJSON mismatch: {ping_ndjson}"));
    }
    Ok(())
}

#[test]
fn r73_stdio_progressive_toolsets_and_list_changed_notification() -> Result<(), String> {
    let mut child = McpChild::spawn(&["mcp"])?;
    child.initialize()?;

    let initial_tools = child.request("tools/list", json!({}))?["result"]["tools"].as_array().cloned().ok_or("tools/list missing array")?;
    let initial_names: Vec<&str> = initial_tools.iter().filter_map(|t| t["name"].as_str()).collect();
    for core in [
        "doc_inspect",
        "open_file",
        "save_file",
        "export",
        "render_preview",
        "command_run",
        "command_batch",
        "command_list",
        "list_toolsets",
        "enable_toolset",
    ] {
        if !initial_names.contains(&core) {
            return Err(format!("core tool `{core}` missing from default tools/list: {initial_names:?}"));
        }
    }
    if initial_names.iter().any(|n| n.starts_with("stats_") || n.starts_with("ui_")) {
        return Err(format!("progressive toolsets leaked before enable_toolset: {initial_names:?}"));
    }

    let toolsets = child.call_tool_payload("list_toolsets", json!({}))?;
    let ts_arr = toolsets["toolsets"].as_array().ok_or("list_toolsets missing array")?;
    let groups = ["project", "edit", "sheet", "table", "info", "analysis", "graph", "layout", "export"];
    for group in groups {
        if !ts_arr.iter().any(|t| t["group"] == json!(group)) {
            return Err(format!("toolset `{group}` missing from list_toolsets: {toolsets}"));
        }
    }
    if toolsets["gui_toolset"]["group"] != json!("gui") {
        return Err(format!("missing gui_toolset in list_toolsets: {toolsets}"));
    }

    // Enable every engine command group one by one and confirm list_changed + exposed schemas.
    for group in groups {
        let en = child.call_tool_payload("enable_toolset", json!({ "group": group, "enabled": true }))?;
        if en["changed"] != json!(true) || en["enabled"] != json!(true) {
            return Err(format!("enable_toolset({group}) unexpected result: {en}"));
        }
        let note = child.read_message()?;
        if note["method"] != json!("notifications/tools/list_changed") {
            return Err(format!("enable_toolset({group}) expected notifications/tools/list_changed, got {note}"));
        }
    }

    let expanded = child.request("tools/list", json!({}))?["result"]["tools"].as_array().cloned().ok_or("expanded tools/list missing array")?;
    let exp_names: Vec<&str> = expanded.iter().filter_map(|t| t["name"].as_str()).collect();
    for expected_tool in ["sheet_create_data", "stats_run", "stats_pvalue_stack", "fit_run", "graph_create", "layout_create"] {
        if !exp_names.contains(&expected_tool) {
            return Err(format!("missing enabled tool `{expected_tool}`"));
        }
    }
    for tool in &expanded {
        if tool["inputSchema"]["type"] != json!("object") || !tool["annotations"].is_object() {
            return Err(format!("tool missing valid inputSchema or annotations: {tool}"));
        }
    }

    // Invoke enabled direct tool directly over stdio JSON-RPC.
    let created = child.call_tool_payload("sheet_create_data", json!({ "sheet_id": "ts-col", "kind": "Column", "rows": 4, "cols": 2 }))?;
    if created["payload"]["sheet_id"] != json!("ts-col") {
        return Err(format!("direct sheet_create_data failed: {created}"));
    }

    // Disable `analysis` and confirm stats_run disappears + notification emitted.
    child.call_tool_payload("enable_toolset", json!({ "group": "analysis", "enabled": false }))?;
    let dis_note = child.read_message()?;
    if dis_note["method"] != json!("notifications/tools/list_changed") {
        return Err(format!("disabling toolset expected list_changed notification, got {dis_note}"));
    }
    let after_dis = child.request("tools/list", json!({}))?["result"]["tools"].as_array().cloned().ok_or("tools/list after disable missing array")?;
    if after_dis.iter().any(|t| t["name"] == json!("stats_run")) {
        return Err("stats_run still listed after disabling `analysis`".to_owned());
    }

    // Enable `gui` toolset in normal headless mode -> exposes all 8 ui_* tools, which return Conflict without host/port.
    child.call_tool_payload("enable_toolset", json!({ "group": "gui", "enabled": true }))?;
    let gui_err = child.call_tool_err("ui_inspect", json!({ "scope": "all" }))?;
    assert_structured_error_shape(&gui_err, "conflict", "unattached ui_inspect in headless mode")?;
    Ok(())
}

#[test]
fn r73_stdio_resources_and_prompts_complete_surface() -> Result<(), String> {
    let wd = TempWorkdir::new("r73_res_prompts")?;
    let wd_str = wd.path_str();
    let mut child = McpChild::spawn(&["mcp", "--workdir", &wd_str])?;
    child.initialize()?;

    child.call_tool_payload(
        "command_batch",
        json!({
            "atomic": true,
            "commands": [
                { "command_id": "sheet.createData", "params": { "sheet_id": "res-col", "title": "Group Assay", "kind": "Column", "rows": 4, "cols": 3 } },
                { "command_id": "table.setTitles", "params": { "sheet_id": "res-col", "titles": ["Ctrl", "Low", "High"] } },
                { "command_id": "table.paste", "params": { "sheet_id": "res-col", "start_row": 0, "start_col": 0, "text": "10\t15\t24\n11\t16\t26\n9\t14\t25\n10\t15\t27" } },
                { "command_id": "stats.run", "params": { "source_sheet_id": "res-col", "sheet_id": "res-anova", "kind": "one_way_anova" } },
                { "command_id": "graph.create", "params": { "data_sheet_id": "res-col", "sheet_id": "res-graph" } },
                { "command_id": "layout.create", "params": { "sheet_id": "res-layout", "title": "Fig 1" } }
            ]
        }),
    )?;

    let res_list = child.request("resources/list", json!({}))?;
    let resources = res_list["result"]["resources"].as_array().ok_or("resources/list missing array")?;
    let uris: Vec<&str> = resources.iter().filter_map(|r| r["uri"].as_str()).collect();
    for expected in ["sheet://res-col", "sheet://res-anova", "result://res-anova", "sheet://res-graph", "sheet://res-layout"] {
        if !uris.contains(&expected) {
            return Err(format!("missing resource URI `{expected}` in {uris:?}"));
        }
    }

    let sheet_read = child.request("resources/read", json!({ "uri": "sheet://res-col" }))?;
    let sheet_text = sheet_read["result"]["contents"][0]["text"].as_str().ok_or("missing sheet:// text")?;
    if !sheet_text.contains("Ctrl") || !sheet_text.contains("27") {
        return Err(format!("sheet://res-col content incomplete: {sheet_text}"));
    }

    let rs_json = read_result_json(&mut child, "res-anova")?;
    if rs_json["id"] != json!("res-anova") || result_scalar_f64(&rs_json, "P value")? >= 0.001 {
        return Err(format!("unexpected result://res-anova JSON: {rs_json}"));
    }

    // Invalid URI -> -32602, Missing resource -> -32002.
    let bad_uri = child.request("resources/read", json!({ "uri": "http://bad/uri" }))?;
    if bad_uri["error"]["code"] != json!(-32602) {
        return Err(format!("expected -32602 for bad URI, got {bad_uri}"));
    }
    let missing_uri = child.request("resources/read", json!({ "uri": "result://nonexistent-rs" }))?;
    if missing_uri["error"]["code"] != json!(-32002) {
        return Err(format!("expected -32002 for missing resource, got {missing_uri}"));
    }

    // Prompts discovery & invocation.
    let plist = child.request("prompts/list", json!({}))?;
    let prompts = plist["result"]["prompts"].as_array().ok_or("prompts/list missing array")?;
    let pnames: Vec<&str> = prompts.iter().filter_map(|p| p["name"].as_str()).collect();
    for expected in ["dose_response_curve_fit", "choose_two_group_test", "publication_figure_checklist"] {
        if !pnames.contains(&expected) {
            return Err(format!("missing prompt `{expected}` in {pnames:?}"));
        }
    }

    let p1 = child
        .request("prompts/get", json!({ "name": "dose_response_curve_fit", "arguments": { "sheet_id": "xy-1", "response_type": "inhibitor" } }))?;
    let p1_txt = p1["result"]["messages"][0]["content"]["text"].as_str().ok_or("missing prompt message text")?;
    if !p1_txt.contains("xy-1") || !p1_txt.contains("log_inhibitor_vs_response_4pl") {
        return Err(format!("dose_response_curve_fit content mismatch: {p1_txt}"));
    }
    let p2 = child.request(
        "prompts/get",
        json!({ "name": "choose_two_group_test", "arguments": { "sheet_id": "res-col", "paired": "true", "parametric": "false" } }),
    )?;
    let p2_txt = p2["result"]["messages"][0]["content"]["text"].as_str().ok_or("missing choose_two_group_test text")?;
    if !p2_txt.contains("Wilcoxon") {
        return Err(format!("choose_two_group_test expected Wilcoxon recommendation: {p2_txt}"));
    }
    let p3 = child.request(
        "prompts/get",
        json!({ "name": "publication_figure_checklist", "arguments": { "graph_sheet_id": "res-graph", "target_format": "pdf" } }),
    )?;
    let p3_txt = p3["result"]["messages"][0]["content"]["text"].as_str().ok_or("missing publication_figure_checklist text")?;
    if !p3_txt.contains("res-graph") || !p3_txt.contains("PDF") {
        return Err(format!("publication_figure_checklist mismatch: {p3_txt}"));
    }

    let bad_prompt = child.request("prompts/get", json!({ "name": "unknown_prompt" }))?;
    if bad_prompt["error"]["code"] != json!(-32602) {
        return Err(format!("expected -32602 for unknown prompt: {bad_prompt}"));
    }
    let bad_arg = child.request("prompts/get", json!({ "name": "choose_two_group_test", "arguments": { "paired": 123 } }))?;
    if bad_arg["error"]["code"] != json!(-32602) {
        return Err(format!("expected -32602 for non-string prompt arg: {bad_arg}"));
    }
    Ok(())
}

#[test]
fn r73_stdio_headless_workflows_command_run_batch_save_reopen_export() -> Result<(), String> {
    let wd = TempWorkdir::new("r73_headless_wf")?;
    let wd_str = wd.path_str();
    let mut child = McpChild::spawn(&["mcp", "--workdir", &wd_str])?;
    child.initialize()?;

    // 1. atomic batch rollback on mid-batch error
    child.call_tool_payload(
        "command_run",
        json!({ "command_id": "sheet.createData", "params": { "sheet_id": "base-col", "kind": "Column", "rows": 3, "cols": 2 } }),
    )?;
    let atomic_err = child.call_tool_err(
        "command_batch",
        json!({
            "atomic": true,
            "commands": [
                { "command_id": "sheet.createData", "params": { "sheet_id": "transient-sheet", "kind": "Column", "rows": 2, "cols": 2 } },
                { "command_id": "stats.run", "params": { "source_sheet_id": "missing-sheet-xyz", "kind": "one_way_anova" } }
            ]
        }),
    )?;
    assert_structured_error_shape(&atomic_err, "not_found", "atomic batch rollback")?;
    let doc_after_rollback = child.call_tool_payload("doc_inspect", json!({}))?;
    if doc_after_rollback["data_sheets"].as_array().is_some_and(|arr| arr.iter().any(|s| s["id"] == json!("transient-sheet"))) {
        return Err("atomic rollback leaked transient-sheet".to_owned());
    }

    // 2. End-to-end headless scientific workflows via command_run + command_batch:
    // Column ANOVA, P-value stack BH, XY 4PL dose-response + constrained fit, MV PCA + GLM, Survival KM, Graph + Layout.
    child.call_tool_payload(
        "command_batch",
        json!({
            "atomic": true,
            "commands": [
                { "command_id": "table.setTitles", "params": { "sheet_id": "base-col", "titles": ["Ctrl", "DrugA"] } },
                { "command_id": "table.paste", "params": { "sheet_id": "base-col", "start_row": 0, "start_col": 0, "text": "10.0\t22.0\n11.0\t24.0\n12.0\t26.0" } },
                { "command_id": "stats.run", "params": { "source_sheet_id": "base-col", "sheet_id": "rs-tg", "kind": "welch_t" } },
                { "command_id": "sheet.createData", "params": { "sheet_id": "pval-col", "kind": "Column", "rows": 4, "cols": 1 } },
                { "command_id": "table.paste", "params": { "sheet_id": "pval-col", "start_row": 0, "start_col": 0, "text": "0.001\n0.012\n0.045\n0.400" } },
                { "command_id": "stats.pvalueStack", "params": { "source_sheet_id": "pval-col", "sheet_id": "rs-pstack", "method": "benjamini_hochberg", "threshold": 0.05 } },
                { "command_id": "sheet.createData", "params": { "sheet_id": "xy-4pl", "kind": "Xy", "rows": 7, "cols": 1 } },
                { "command_id": "table.setXCells", "params": { "sheet_id": "xy-4pl", "values": [-9.0, -8.0, -7.0, -6.0, -5.0, -4.0, -3.0] } },
                { "command_id": "table.paste", "params": { "sheet_id": "xy-4pl", "start_row": 0, "start_col": 0, "text": "98\n95\n82\n50\n18\n5\n2" } },
                { "command_id": "fit.run", "params": { "source_sheet_id": "xy-4pl", "sheet_id": "rs-4pl", "equation_id": "log_inhibitor_vs_response_4pl", "profile_likelihood_ci": true } },
                { "command_id": "graph.create", "params": { "data_sheet_id": "xy-4pl", "sheet_id": "g-4pl" } },
                { "command_id": "graph.setRegressionOverlay", "params": { "sheet_id": "g-4pl", "result_sheet_id": "rs-4pl", "series_index": 0, "show_confidence_band": true } },
                { "command_id": "layout.create", "params": { "sheet_id": "lay-main", "title": "Headless Plate" } },
                { "command_id": "layout.addPanel", "params": { "sheet_id": "lay-main", "kind": "graph", "graph_sheet_id": "g-4pl", "bounds_pt": [20.0, 20.0, 240.0, 160.0] } },
                { "command_id": "sheet.createData", "params": { "sheet_id": "anova-col", "kind": "Column", "rows": 4, "cols": 3 } },
                { "command_id": "table.paste", "params": { "sheet_id": "anova-col", "start_row": 0, "start_col": 0, "text": "10\t15\t25\n11\t16\t26\n9\t14\t24\n10\t15\t27" } },
                { "command_id": "stats.run", "params": { "source_sheet_id": "anova-col", "sheet_id": "rs-anova", "kind": "one_way_anova" } }
            ]
        }),
    )?;

    // Also verify non-atomic command_batch continues past error and preserves prior successful mutation.
    let non_atomic = child.call_tool_err(
        "command_batch",
        json!({
            "atomic": false,
            "commands": [
                { "command_id": "sheet.createData", "params": { "sheet_id": "kept-non-atomic", "kind": "Column", "rows": 2, "cols": 2 } },
                { "command_id": "stats.run", "params": { "source_sheet_id": "nonexistent-na", "kind": "one_way_anova" } }
            ]
        }),
    )?;
    if non_atomic["atomic"] != json!(false) || non_atomic["completed"] != json!(1) {
        return Err(format!("expected non-atomic batch with completed=1: {non_atomic}"));
    }
    let na_check = child.call_tool_payload("doc_inspect", json!({ "sheet_id": "kept-non-atomic" }))?;
    if na_check["id"] != json!("kept-non-atomic") {
        return Err(format!("non-atomic batch should retain kept-non-atomic: {na_check}"));
    }

    // Save `.curvebook`, `.curvebook.d`, and `.cbtemplate` inside --workdir.
    child.call_tool_payload("save_file", json!({ "path": "headless.curvebook" }))?;
    child.call_tool_payload("save_file", json!({ "path": "headless.curvebook.d", "format": "curvebook.d" }))?;
    child.call_tool_payload("save_file", json!({ "path": "headless.cbtemplate", "format": "cbtemplate" }))?;

    // Spawn a fresh headless `curvebook-cli mcp` child process and reopen `headless.curvebook`.
    let mut reopened = McpChild::spawn(&["mcp", "--workdir", &wd_str])?;
    reopened.initialize()?;
    reopened.call_tool_payload("open_file", json!({ "path": "headless.curvebook" }))?;

    let rs_4pl = read_result_json(&mut reopened, "rs-4pl")?;
    let logic50 = tab_cell_f64(result_tab(&rs_4pl, "nonlinear_parameters")?, "LogIC50", "Best-fit value")?;
    assert_approx(logic50, -6.0, 0.15, "reopened headless 4PL LogIC50")?;
    let rs_tg = read_result_json(&mut reopened, "rs-tg")?;
    if result_scalar_f64(&rs_tg, "PValue")? >= 0.01 {
        return Err("reopened Welch two-group PValue unexpectedly >= 0.01".to_owned());
    }
    let rs_pstack = read_result_json(&mut reopened, "rs-pstack")?;
    if (result_scalar_f64(&rs_pstack, "TotalDiscoveries")? - 2.0).abs() > 1e-9 {
        return Err(format!("reopened p-value stack TotalDiscoveries mismatch: {rs_pstack}"));
    }

    // Export all publication formats (SVG, PDF 1.7, PNG, TIFF, CSV tab/tidy, JSON) to disk inside --workdir.
    reopened.call_tool_payload("export", json!({ "format": "svg", "sheet_id": "g-4pl", "path": "exports/fig.svg" }))?;
    reopened.call_tool_payload("export", json!({ "format": "pdf", "sheet_id": "lay-main", "path": "exports/fig.pdf" }))?;
    reopened.call_tool_payload(
        "export",
        json!({ "format": "png", "sheet_id": "g-4pl", "dpi": 144, "width_px": 640, "height_px": 420, "path": "exports/fig.png" }),
    )?;
    reopened.call_tool_payload(
        "export",
        json!({ "format": "tiff", "sheet_id": "g-4pl", "dpi": 144, "width_px": 320, "height_px": 240, "path": "exports/fig.tiff" }),
    )?;
    reopened.call_tool_payload(
        "export",
        json!({ "format": "csv", "sheet_id": "rs-4pl", "tab_id": "nonlinear_parameters", "path": "exports/params.csv" }),
    )?;
    reopened.call_tool_payload("export", json!({ "format": "csv", "sheet_id": "rs-pstack", "tidy": true, "path": "exports/pstack_tidy.csv" }))?;
    reopened.call_tool_payload("export", json!({ "format": "json", "sheet_id": "rs-4pl", "pretty": true, "path": "exports/rs4pl.json" }))?;

    let svg_str = std::fs::read_to_string(wd.dir.join("exports/fig.svg")).map_err(|e| format!("read fig.svg: {e}"))?;
    validate_svg_structure(&svg_str).map_err(|e| format!("invalid fig.svg: {e}"))?;
    let pdf_bytes = std::fs::read(wd.dir.join("exports/fig.pdf")).map_err(|e| format!("read fig.pdf: {e}"))?;
    if !pdf_bytes.starts_with(b"%PDF-1.7") || !pdf_bytes.windows(5).any(|w| w == b"%%EOF") {
        return Err("exported fig.pdf missing %PDF-1.7 or %%EOF".to_owned());
    }
    let png_bytes = std::fs::read(wd.dir.join("exports/fig.png")).map_err(|e| format!("read fig.png: {e}"))?;
    if !png_bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err("exported fig.png missing PNG magic bytes".to_owned());
    }
    let tiff_bytes = std::fs::read(wd.dir.join("exports/fig.tiff")).map_err(|e| format!("read fig.tiff: {e}"))?;
    if !(tiff_bytes.starts_with(b"II*\0") || tiff_bytes.starts_with(b"MM\0*")) {
        return Err("exported fig.tiff missing TIFF magic bytes".to_owned());
    }
    let csv_params = std::fs::read_to_string(wd.dir.join("exports/params.csv")).map_err(|e| format!("read params.csv: {e}"))?;
    if !csv_params.contains("LogIC50") {
        return Err(format!("params.csv missing LogIC50: {csv_params}"));
    }

    // Also exercise render_preview and multi-format open_file (.curvebook.d, .cbtemplate, .csv, .tsv, append=true).
    let preview = reopened.call_tool_ok("render_preview", json!({ "sheet_id": "g-4pl", "width_px": 320, "height_px": 240 }))?;
    let img_b64 = preview["content"]
        .as_array()
        .and_then(|arr| arr.iter().find(|b| b["type"] == json!("image")))
        .and_then(|b| b["data"].as_str())
        .ok_or("render_preview missing PNG image content")?;
    if !decode_base64(img_b64)?.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err("render_preview PNG magic mismatch".to_owned());
    }

    std::fs::write(wd.dir.join("sample.csv"), "A,B\n1,2\n3,4\n").map_err(|e| format!("write sample.csv: {e}"))?;
    std::fs::write(wd.dir.join("sample.tsv"), "A\tB\n5\t6\n7\t8\n").map_err(|e| format!("write sample.tsv: {e}"))?;
    let pzfx_xml = r#"<PrismFile>
  <Title>Headless Enzyme Assay</Title>
  <TableSequence>
    <Table ID="tbl1" TableType="XY">
      <Title>Velocity</Title>
      <XColumn><Title>X</Title><Subcolumn><d>1</d><d>5</d><d>10</d></Subcolumn></XColumn>
      <YColumn><Title>Y</Title><Subcolumn><d>4.2</d><d>14.1</d><d>21.3</d></Subcolumn></YColumn>
    </Table>
  </TableSequence>
</PrismFile>"#;
    std::fs::write(wd.dir.join("assay.pzfx"), pzfx_xml).map_err(|e| format!("write pzfx: {e}"))?;
    let mut zw = ZipWriter::new();
    zw.add_file(
        "manifest.json",
        br#"{"title":"Headless External Archive","sheets":[{"id":"dose","title":"Dose","kind":"xy","csv_path":"tables/dose.csv"}]}"#.to_vec(),
    )
    .map_err(|e| format!("zip manifest: {e}"))?;
    zw.add_file("tables/dose.csv", b"Dose,Response\n-8,5\n-6,50\n-4,95\n".to_vec()).map_err(|e| format!("zip table: {e}"))?;
    std::fs::write(wd.dir.join("bundle.prism"), zw.finish().map_err(|e| format!("zip finish: {e}"))?).map_err(|e| format!("write prism: {e}"))?;

    reopened.call_tool_payload("open_file", json!({ "path": "headless.curvebook.d" }))?;
    reopened.call_tool_payload("open_file", json!({ "path": "headless.cbtemplate" }))?;
    let opened_pzfx = reopened.call_tool_payload("open_file", json!({ "path": "assay.pzfx" }))?;
    if opened_pzfx["format"] != json!("pzfx") {
        return Err(format!("unexpected pzfx open response: {opened_pzfx}"));
    }
    let opened_prism = reopened.call_tool_payload("open_file", json!({ "path": "bundle.prism" }))?;
    if opened_prism["format"] != json!("prism") {
        return Err(format!("unexpected prism open response: {opened_prism}"));
    }
    reopened.call_tool_payload("open_file", json!({ "path": "sample.csv" }))?;
    reopened.call_tool_payload("open_file", json!({ "path": "sample.tsv", "append": true, "sheet_id": "appended-tsv" }))?;
    let doc_final = reopened.call_tool_payload("doc_inspect", json!({ "sheet_id": "appended-tsv", "include_cells": true }))?;
    if doc_final["id"] != json!("appended-tsv") || doc_final["rows"] != json!(2) {
        return Err(format!("append tsv missing in doc_inspect: {doc_final}"));
    }
    Ok(())
}

#[test]
fn r73_stdio_workdir_guard_and_structured_errors() -> Result<(), String> {
    let wd = TempWorkdir::new("r73_wd_guard")?;
    let outside = TempWorkdir::new("r73_wd_outside")?;
    let wd_str = wd.path_str();
    let outside_file = outside.dir.join("secret.curvebook");
    std::fs::write(&outside_file, b"not-a-project").map_err(|e| format!("write outside file: {e}"))?;

    #[cfg(unix)]
    {
        let link_path = wd.dir.join("sym-escape.curvebook");
        std::os::unix::fs::symlink(&outside_file, &link_path).map_err(|e| format!("create symlink: {e}"))?;
    }

    let mut headless = McpChild::spawn(&["mcp", "--workdir", &wd_str])?;
    headless.initialize()?;
    headless.call_tool_payload(
        "command_run",
        json!({ "command_id": "sheet.createData", "params": { "sheet_id": "wd-s1", "kind": "Column", "rows": 2, "cols": 2 } }),
    )?;

    let outside_str = outside_file.to_string_lossy().into_owned();
    for (tool, args) in [
        ("save_file", json!({ "path": "../escape.curvebook" })),
        ("open_file", json!({ "path": &outside_str })),
        ("export", json!({ "format": "svg", "path": "../escape.svg" })),
        ("command_run", json!({ "command_id": "project.save", "params": { "path": "../cmd_escape.curvebook" } })),
    ] {
        let err = headless.call_tool_err(tool, args)?;
        assert_structured_error_shape(&err, "path_escape", &format!("headless {tool}"))?;
    }
    #[cfg(unix)]
    {
        let sym_err = headless.call_tool_err("open_file", json!({ "path": "sym-escape.curvebook" }))?;
        assert_structured_error_shape(&sym_err, "path_escape", "symlink escape")?;
    }

    // Stored external link escape inside an archive opened under --workdir is blocked on project.recalculate.
    let escape_csv = outside.dir.join("external_link.csv");
    std::fs::write(&escape_csv, "A,B\n1,2\n").map_err(|e| format!("write external csv: {e}"))?;
    let mut link_builder = Session::from_document(ProjectDocument::new("Linked").map_err(|e| e.to_string())?);
    link_builder
        .execute("sheet.createData", json!({ "sheet_id": "linked-ds", "title": "Linked", "kind": "Column", "rows": 2, "cols": 1 }))
        .map_err(|e| e.to_string())?;
    let mut link_doc = link_builder.document().clone();
    link_doc.data_sheet_mut(&SheetId::new("linked-ds")).ok_or("missing linked-ds")?.linked_regions.push(LinkedDataRegion {
        id: String::from("link-1"),
        spec: ImportLinkSpec {
            source: LinkSource::ExternalDelimitedFile { path: escape_csv.to_string_lossy().into_owned(), delimiter: ',', decimal_separator: '.' },
            filter: ImportFilterSpec::default(),
            placement: ImportPlacementSpec::default(),
        },
        target_range: SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(0, 0, 0)),
        provenance_summary: String::from("external link"),
        owned_cells: None,
    });
    let linked_archive = wd.dir.join("with_external_link.curvebook");
    save_project_file(&linked_archive, &link_doc).map_err(|e| format!("save linked archive: {e}"))?;

    headless.call_tool_payload("open_file", json!({ "path": "with_external_link.curvebook" }))?;
    let recalc_err =
        headless.call_tool_err("command_run", json!({ "command_id": "project.recalculate", "params": { "include_external_links": true } }))?;
    assert_structured_error_shape(&recalc_err, "path_escape", "stored external link escape")?;
    Ok(())
}

struct StdioMcp {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: u64,
}

impl StdioMcp {
    fn spawn(workdir: &Path) -> Result<Self, String> {
        let mut child = Command::new(env!("CARGO_BIN_EXE_curvebook-cli"))
            .arg("mcp")
            .arg("--workdir")
            .arg(workdir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|err| format!("spawn curvebook-cli mcp: {err}"))?;
        let stdin = child.stdin.take().ok_or("missing child stdin")?;
        let stdout = BufReader::new(child.stdout.take().ok_or("missing child stdout")?);
        let mut client = Self { child, stdin, stdout, next_id: 1 };
        let _ = client.request(
            "initialize",
            json!({
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": { "name": "r17-4-e2e-test", "version": "1.0" }
            }),
        )?;
        client.notify("notifications/initialized", json!({}))?;
        Ok(client)
    }

    fn send(&mut self, msg: &Value) -> Result<(), String> {
        let body = serde_json::to_vec(msg).map_err(|err| format!("encode rpc: {err}"))?;
        write!(self.stdin, "Content-Length: {}\r\n\r\n", body.len()).map_err(|err| format!("write header: {err}"))?;
        self.stdin.write_all(&body).map_err(|err| format!("write body: {err}"))?;
        self.stdin.flush().map_err(|err| format!("flush: {err}"))
    }

    fn read_frame(&mut self) -> Result<(usize, Value), String> {
        let mut content_len: Option<usize> = None;
        loop {
            let mut line = String::new();
            let n = self.stdout.read_line(&mut line).map_err(|err| format!("read header: {err}"))?;
            if n == 0 {
                return Err(String::from("unexpected EOF from curvebook-cli mcp stdout"));
            }
            let trimmed = line.trim();
            if trimmed.is_empty() {
                break;
            }
            if let Some((k, v)) = trimmed.split_once(':')
                && k.trim().eq_ignore_ascii_case("Content-Length")
            {
                content_len = v.trim().parse::<usize>().ok();
            }
        }
        let len = content_len.ok_or("missing Content-Length header")?;
        let mut buf = vec![0_u8; len];
        self.stdout.read_exact(&mut buf).map_err(|err| format!("read body: {err}"))?;
        let val: Value = serde_json::from_slice(&buf).map_err(|err| format!("parse rpc json: {err}"))?;
        Ok((buf.len(), val))
    }

    fn notify(&mut self, method: &str, params: Value) -> Result<(), String> {
        self.send(&json!({ "jsonrpc": "2.0", "method": method, "params": params }))
    }

    fn request(&mut self, method: &str, params: Value) -> Result<(usize, Value), String> {
        let id = self.next_id;
        self.next_id += 1;
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))?;
        loop {
            let (bytes, msg) = self.read_frame()?;
            if msg.get("id") == Some(&json!(id)) {
                return Ok((bytes, msg));
            }
        }
    }

    fn call_ok(&mut self, name: &str, args: Value) -> Result<(usize, Value), String> {
        let (bytes, resp) = self.request("tools/call", json!({ "name": name, "arguments": args }))?;
        let res = &resp["result"];
        if res["isError"] == json!(true) || resp.get("error").is_some() {
            return Err(format!("tool `{name}` failed: {resp}"));
        }
        let sc = res.get("structuredContent").cloned().ok_or_else(|| format!("missing structuredContent on `{name}`"))?;
        Ok((bytes, sc))
    }

    fn call_err(&mut self, name: &str, args: Value) -> Result<Value, String> {
        let (_, resp) = self.request("tools/call", json!({ "name": name, "arguments": args }))?;
        if resp["result"]["isError"] != json!(true) {
            return Err(format!("expected isError=true for `{name}`, got {resp}"));
        }
        Ok(resp["result"]["structuredContent"].clone())
    }
}

impl Drop for StdioMcp {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn stdio_workflows_1_through_4_end_to_end_compact_and_accurate() -> Result<(), String> {
    let dir = TempWorkdir::new("wf14")?;
    let messy_csv = dir.path().join("elisa.csv");
    fs::write(
        &messy_csv,
        "Dose_nM;Ctrl_1;Ctrl_2;Drug_1;Drug_2;\n0.1;101.2;99.1;100.4;98.8;\n1.0;98.5;ND;83.2;81.9;\n10.0;100.1;99.4;49.8;9999.0;\n100.0;99.6;;19.1;18.4;\n",
    )
    .map_err(|e| e.to_string())?;

    let mut mcp = StdioMcp::spawn(dir.path())?;

    // Discovery budget sanity checks
    let (ts_bytes, ts_json) = mcp.call_ok("list_toolsets", json!({ "include_tools": false }))?;
    if ts_bytes > 4096 || ts_json["total_engine_commands"].as_u64().unwrap_or(0) < 100 {
        return Err(format!("unexpected list_toolsets(include_tools=false) bytes={ts_bytes}: {ts_json}"));
    }
    let (cl_bytes, _) = mcp.call_ok("command_list", json!({ "filter": "fit", "include_ui": false }))?;
    if cl_bytes > 4096 {
        return Err(format!("filtered compact command_list exceeded budget: {cl_bytes}B"));
    }
    let (_, fit_schema) = mcp.call_ok("command_list", json!({ "command_id": "fit.run" }))?;
    if fit_schema.pointer("/commands/0/input_schema/properties/method").is_none() {
        return Err(format!("fit.run schema missing method parameter: {fit_schema}"));
    }

    // Workflow 1: messy CSV import, warning surface, exclusion cleanup, rename
    let (_, opened) = mcp.call_ok(
        "open_file",
        json!({
            "path": messy_csv.display().to_string(),
            "target_kind": "xy",
            "subcolumn_mode": "replicates:2",
            "delimiter": ";",
            "sheet_id": "elisa-1"
        }),
    )?;
    if opened["warnings"].as_array().is_none_or(Vec::is_empty) {
        return Err(format!("expected ND text placeholder warning from open_file: {opened}"));
    }
    let missing_reason = mcp.call_err(
        "command_run",
        json!({ "command_id": "table.excludeCellsWithReason", "params": { "sheet_id": "elisa-1", "row": 2, "col": 1, "subcol": 1 } }),
    )?;
    if !missing_reason["remediation"].as_str().unwrap_or("").contains("command_list") {
        return Err(format!("missing reason_tag remediation hint: {missing_reason}"));
    }
    mcp.call_ok(
        "command_run",
        json!({
            "command_id": "table.excludeCellsWithReason",
            "params": { "sheet_id": "elisa-1", "coords": [{ "row": 2, "col": 1, "subcol": 1 }], "reason_tag": "pipetting_spike" }
        }),
    )?;
    mcp.call_ok("command_run", json!({ "command_id": "sheet.rename", "params": { "sheet_id": "elisa-1", "title": "Clean ELISA" } }))?;

    // Workflow 2: 3-group statistical comparison + fuzzy error recovery
    let bad_kind = mcp.call_err(
        "command_run",
        json!({ "command_id": "stats.run", "params": { "sheet_id": "st-1", "source_sheet_id": "elisa-1", "kind": "anova_one_way" } }),
    )?;
    if !bad_kind["remediation"].as_str().unwrap_or("").contains("one_way_anova") {
        return Err(format!("bad kind missing one_way_anova remediation: {bad_kind}"));
    }
    mcp.call_ok(
        "command_run",
        json!({ "command_id": "sheet.createData", "params": { "sheet_id": "col-1", "title": "Cohort", "kind": "column", "rows": 6, "cols": 3 } }),
    )?;
    let groups = [[10.2, 10.8, 9.9, 11.1, 10.4, 10.6], [8.4, 8.9, 8.1, 8.7, 9.0, 8.5], [4.2, 4.8, 4.5, 4.9, 4.3, 4.6]];
    let col_edits: Vec<Value> = groups
        .iter()
        .enumerate()
        .flat_map(|(c, vals)| vals.iter().enumerate().map(move |(r, v)| json!({ "row": r, "col": c, "subcol": 0, "value": v })))
        .collect();
    mcp.call_ok("command_run", json!({ "command_id": "table.setCells", "params": { "sheet_id": "col-1", "edits": col_edits } }))?;
    mcp.call_ok(
        "command_run",
        json!({ "command_id": "stats.run", "params": { "sheet_id": "anova-1", "source_sheet_id": "col-1", "kind": "one_way_anova" } }),
    )?;
    let (_, anova_tab) = mcp.call_ok("doc_inspect", json!({ "sheet_id": "anova-1", "include_cells": true, "tab_id": "anova-table" }))?;
    if anova_tab["tabs"].as_array().map(Vec::len) != Some(1) {
        return Err(format!("expected filtered anova_table tab: {anova_tab}"));
    }

    // Workflow 3: nonlinear 4PL fit + ROUT outlier + identifiability + compact result resource
    mcp.call_ok(
        "command_run",
        json!({
            "command_id": "sheet.createData",
            "params": {
                "sheet_id": "dr-xy",
                "title": "IC50 Curve",
                "kind": "xy",
                "rows": 8,
                "cols": 1,
                "replicates": 3,
                "auto_family": true,
                "graph_sheet_id": "dr-graph"
            }
        }),
    )?;
    let xs = [-9.0_f64, -8.5, -8.0, -7.5, -7.0, -6.5, -6.0, -5.0];
    mcp.call_ok("command_run", json!({ "command_id": "table.setXCells", "params": { "sheet_id": "dr-xy", "values": xs } }))?;
    let mut dr_edits = Vec::new();
    for (r, x) in xs.iter().enumerate() {
        let y = 5.0 + 95.0 / (1.0 + 10.0_f64.powf(x - (-7.0)));
        for s in 0..3 {
            let val = if r == 5 && s == 1 { 195.0 } else { y + ((s as f64) - 1.0) * 1.2 };
            dr_edits.push(json!({ "row": r, "col": 0, "subcol": s, "value": val }));
        }
    }
    mcp.call_ok("command_run", json!({ "command_id": "table.setCells", "params": { "sheet_id": "dr-xy", "edits": dr_edits } }))?;
    mcp.call_ok(
        "command_run",
        json!({
            "command_id": "fit.run",
            "params": {
                "sheet_id": "dr-fit",
                "source_sheet_id": "dr-xy",
                "equation_id": "log_inhibitor_vs_response_4pl",
                "method": "rout",
                "identify_unstable_parameters": true
            }
        }),
    )?;
    let (_, fit_params) = mcp.call_ok("doc_inspect", json!({ "sheet_id": "dr-fit", "include_cells": true, "tab_id": "nonlinear_parameters" }))?;
    let log_ic50 = fit_params["scalars"]
        .as_array()
        .ok_or("missing scalars")?
        .iter()
        .find(|s| s["key"] == json!("LogIC50"))
        .and_then(|s| s["value"].as_f64())
        .ok_or("missing LogIC50")?;
    if (log_ic50 - (-7.0)).abs() > 0.1 {
        return Err(format!("ROUT fit LogIC50 drifted: {log_ic50}"));
    }
    let (res_full_bytes, _) = mcp.request("resources/read", json!({ "uri": "result://dr-fit" }))?;
    let (res_trim_bytes, res_trim_resp) = mcp.request("resources/read", json!({ "uri": "result://dr-fit?include_curves=false" }))?;
    if res_trim_bytes * 2 >= res_full_bytes {
        return Err(format!("expected include_curves=false to cut >50%: full={res_full_bytes}B trim={res_trim_bytes}B"));
    }
    let trim_val: Value =
        serde_json::from_str(res_trim_resp["result"]["contents"][0]["text"].as_str().ok_or("missing text")?).map_err(|e| e.to_string())?;
    if trim_val["fitted_curves"][0]["points_omitted"] != json!(true) {
        return Err(format!("expected points_omitted=true in trimmed result resource: {trim_val}"));
    }

    // Workflow 4: publication graph preflight, compact graph metadata, render_preview, SVG/PDF/PNG export
    mcp.call_ok(
        "command_run",
        json!({ "command_id": "graph.setRegressionOverlay", "params": { "sheet_id": "dr-graph", "result_sheet_id": "dr-fit", "all_series": true } }),
    )?;
    mcp.call_ok("command_run", json!({ "command_id": "graph.preflightCheck", "params": { "sheet_id": "dr-graph" } }))?;
    let (gmeta_bytes, gmeta) = mcp.call_ok("doc_inspect", json!({ "sheet_id": "dr-graph", "include_cells": false }))?;
    if gmeta.get("spec").is_some() || gmeta_bytes > 2048 {
        return Err(format!("graph include_cells=false bloated ({gmeta_bytes}B): {gmeta}"));
    }
    let (_, preview_resp) = mcp.request(
        "tools/call",
        json!({ "name": "render_preview", "arguments": { "sheet_id": "dr-graph", "width_px": 320, "height_px": 240, "dpi": 144 } }),
    )?;
    if preview_resp["result"]["isError"] != json!(false) || preview_resp["result"]["content"][0]["mimeType"] != json!("image/png") {
        return Err(format!("render_preview failed: {preview_resp}"));
    }
    for (fmt, ext, magic) in [("svg", "svg", b"<svg".as_slice()), ("pdf", "pdf", b"%PDF".as_slice()), ("png", "png", b"\x89PNG".as_slice())] {
        let out = dir.path().join(format!("figure.{ext}"));
        mcp.call_ok("export", json!({ "sheet_id": "dr-graph", "format": fmt, "output_path": out.display().to_string(), "dpi": 300 }))?;
        let data = fs::read(&out).map_err(|e| format!("read {ext}: {e}"))?;
        if !data.windows(magic.len()).any(|w| w == magic) {
            return Err(format!("exported `{ext}` missing expected signature"));
        }
    }
    Ok(())
}

fn send_mcp(stdin: &mut impl std::io::Write, msg: &Value) -> Result<(), String> {
    write_framed_rpc(stdin, msg)
}

fn recv_mcp(reader: &mut BufReader<impl std::io::Read>) -> Result<Value, String> {
    read_framed_rpc(reader)
}

struct ChildGuard(Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn r1_s12_03_mcp_cli_subprocess_save_without_path_after_project_new_preserves_file() -> Result<(), String> {
    let dir = TempDir::new("mcp-save-guard")?;
    let path_a = dir.path().join("A.curvebook");

    let mut doc = ProjectDocument::new("Sentinel Archive").map_err(|e| e.to_string())?;
    let col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 1).map_err(|e| e.to_string())?;
    let mut ds = DataSheet::new("d1", "A Data", TableArchetype::Column(col)).map_err(|e| e.to_string())?;
    ds.set_cell(CellCoord::new(0, 0, 0), Cell::number(77.0)).map_err(|e| e.to_string())?;
    doc.add_data_sheet(ds).map_err(|e| e.to_string())?;
    save_project_file(&path_a, &doc).map_err(|e| e.to_string())?;
    let original_bytes = fs::read(&path_a).map_err(|e| e.to_string())?;

    let mut child = ChildGuard(
        Command::new(CliHarness::bin())
            .args(["mcp", "--workdir", &dir.path().to_string_lossy()])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("spawn mcp: {e}"))?,
    );

    let mut stdin = child.0.stdin.take().ok_or_else(|| String::from("missing mcp stdin"))?;
    let stdout = child.0.stdout.take().ok_or_else(|| String::from("missing mcp stdout"))?;
    let mut reader = BufReader::new(stdout);

    send_mcp(
        &mut stdin,
        &json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": { "protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": { "name": "test", "version": "1.0" } }
        }),
    )?;
    let _ = recv_mcp(&mut reader)?;
    send_mcp(&mut stdin, &json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }))?;

    send_mcp(
        &mut stdin,
        &json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": { "name": "open_file", "arguments": { "path": "A.curvebook" } } }),
    )?;
    let open_resp = recv_mcp(&mut reader)?;
    if open_resp.get("error").is_some() || open_resp["result"]["isError"] == Value::Bool(true) {
        return Err(format!("open_file failed unexpectedly: {open_resp}"));
    }

    send_mcp(
        &mut stdin,
        &json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": { "name": "command_run", "arguments": { "command_id": "project.new", "params": { "title": "Fresh Untitled" } } }
        }),
    )?;
    let new_resp = recv_mcp(&mut reader)?;
    if new_resp.get("error").is_some() || new_resp["result"]["isError"] == Value::Bool(true) {
        return Err(format!("project.new failed unexpectedly: {new_resp}"));
    }

    send_mcp(&mut stdin, &json!({ "jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": { "name": "save_file", "arguments": {} } }))?;
    let save_resp = recv_mcp(&mut reader)?;
    let is_rejected = save_resp.get("error").is_some() || save_resp["result"]["isError"] == Value::Bool(true);
    if !is_rejected {
        return Err(format!("expected save_file {{}} after project.new to fail, got {save_resp}"));
    }

    let after_bytes = fs::read(&path_a).map_err(|e| e.to_string())?;
    if after_bytes != original_bytes {
        return Err(String::from("A.curvebook was overwritten after project.new + save_file {}"));
    }

    Ok(())
}
