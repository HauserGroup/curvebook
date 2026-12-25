use std::fs;
use std::io::{BufRead, BufReader, Cursor, Write};

use curvebook_format::ZipWriter;
use curvebook_mcp::ui_catalog::UI_COMMANDS;
use curvebook_mcp::{McpServerState, serve};
use curvebook_svg::validate_svg_structure;
use serde_json::{Value, json};

use super::common::{TempDir, call_rpc_tool, decode_base64, decode_cl_frames, first_text_json, frame_cl, loopback_required, run_ndjson_batch};

fn slice0_handshake_and_catalog(state: &mut McpServerState) -> Result<(), String> {
    let mut handshake = Vec::new();
    for frame in [
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2024-11-05", "clientInfo": { "name": "e2e-test", "version": "1.0" } } }),
        json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        json!({ "jsonrpc": "2.0", "id": 2, "method": "ping" }),
        json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/list" }),
    ] {
        handshake.extend(frame_cl(&frame)?);
    }

    let mut hs_out = Vec::new();
    serve(&mut Cursor::new(handshake), &mut hs_out, state).map_err(|err| format!("handshake serve: {err}"))?;
    let hs_replies = decode_cl_frames(&hs_out)?;
    let [r0, _, r2] = hs_replies.as_slice() else {
        return Err(format!("expected 3 handshake replies, got {}", hs_replies.len()));
    };
    if r0.pointer("/result/protocolVersion") != Some(&json!("2024-11-05"))
        || r0.pointer("/result/serverInfo/name") != Some(&json!("curvebook"))
        || !r0.pointer("/result/capabilities/tools").is_some_and(Value::is_object)
        || r2.pointer("/result/tools").and_then(Value::as_array).map(Vec::len) != Some(11)
        || !state.is_initialized()
    {
        return Err(format!("unexpected handshake replies: {r0} / {r2}"));
    }

    let cmd_list = first_text_json(&call_rpc_tool(state, 4, "command_list", json!({}))?)?;
    let entries = cmd_list.get("commands").and_then(Value::as_array).ok_or("missing commands array")?;
    for spec in UI_COMMANDS {
        let hit = entries.iter().find(|item| item.get("id") == Some(&json!(spec.id))).ok_or_else(|| format!("missing UI command {}", spec.id))?;
        if hit.get("ui") != Some(&json!(true)) {
            return Err(format!("expected ui=true on {}: {hit}", spec.id));
        }
    }
    Ok(())
}

fn slice0_populate_and_fit(state: &mut McpServerState) -> Result<(), String> {
    let x_vals = [-9.0_f64, -8.0, -7.0, -6.0, -5.0, -4.0, -3.0];
    let mut edits = Vec::new();
    for (row, &x) in x_vals.iter().enumerate() {
        let y_exact = 10.0 + 80.0 / (1.0 + 10.0_f64.powf(-6.0 - x));
        edits.push(json!({ "row": row, "col": 0, "subcol": 0, "value": y_exact - 0.4 }));
        edits.push(json!({ "row": row, "col": 0, "subcol": 1, "value": y_exact + 0.4 }));
    }

    for (id, cmd, params, check_ptr) in [
        (
            5,
            "sheet.createData",
            json!({ "sheet_id": "xy-1", "title": "Agonist Dose-Response", "kind": "xy", "rows": 7, "cols": 1, "replicates": 2, "auto_family": true, "info_sheet_id": "info-1", "graph_sheet_id": "graph-1" }),
            Some(("/mutated", json!(true))),
        ),
        (6, "table.setXCells", json!({ "sheet_id": "xy-1", "values": x_vals }), None),
        (7, "table.setCells", json!({ "sheet_id": "xy-1", "edits": edits }), None),
        (
            8,
            "fit.run",
            json!({ "sheet_id": "fit-1", "source_sheet_id": "xy-1", "equation_id": "log_agonist_vs_response_4pl" }),
            Some(("/payload/sheet_id", json!("fit-1"))),
        ),
        (9, "graph.setRegressionOverlay", json!({ "sheet_id": "graph-1", "result_sheet_id": "fit-1", "all_series": true }), None),
    ] {
        let res = first_text_json(&call_rpc_tool(state, id, "command_run", json!({ "command_id": cmd, "params": params }))?)?;
        if let Some((ptr, expected)) = check_ptr
            && res.pointer(ptr) != Some(&expected)
        {
            return Err(format!("{cmd} unexpected {ptr}: {res}"));
        }
    }

    let inspect = first_text_json(&call_rpc_tool(state, 10, "doc_inspect", json!({}))?)?;
    let counts = (
        inspect.pointer("/sheets/data").and_then(Value::as_array).map(Vec::len),
        inspect.pointer("/sheets/info").and_then(Value::as_array).map(Vec::len),
        inspect.get("analyses").and_then(Value::as_array).map(Vec::len),
        inspect.get("graphs").and_then(Value::as_array).map(Vec::len),
    );
    if counts != (Some(1), Some(1), Some(1), Some(1)) {
        return Err(format!("unexpected sheet counts: {counts:?}"));
    }
    let log_ec50 = inspect
        .pointer("/variables/result_scalars")
        .and_then(Value::as_array)
        .ok_or("missing result scalars")?
        .iter()
        .find(|s| s.get("key") == Some(&json!("LogEC50")))
        .and_then(|s| s.get("value"))
        .and_then(Value::as_f64)
        .ok_or("LogEC50 scalar missing")?;
    if (log_ec50 - (-6.0)).abs() >= 0.05 {
        return Err(format!("unexpected LogEC50: {log_ec50}"));
    }
    Ok(())
}

fn slice0_render_and_exports(state: &mut McpServerState, dir: &std::path::Path) -> Result<(), String> {
    let preview = call_rpc_tool(state, 11, "render_preview", json!({ "sheet_id": "graph-1", "width_px": 640, "height_px": 480, "dpi": 96 }))?;
    if preview.get("isError") != Some(&json!(false))
        || preview.pointer("/content/0/type") != Some(&json!("image"))
        || preview.pointer("/content/0/mimeType") != Some(&json!("image/png"))
    {
        return Err(format!("invalid render_preview envelope: {preview}"));
    }
    if !decode_base64(preview.pointer("/content/0/data").and_then(Value::as_str).ok_or("png b64 missing")?)?.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err(String::from("invalid PNG signature"));
    }
    let preview_meta: Value = serde_json::from_str(preview.pointer("/content/1/text").and_then(Value::as_str).ok_or("meta text missing")?)
        .map_err(|e| format!("meta json: {e}"))?;
    if preview_meta["sheet_id"] != json!("graph-1")
        || preview_meta["width_px"] != json!(640)
        || preview_meta["height_px"] != json!(480)
        || preview_meta["primitives_count"].as_u64().unwrap_or(0) == 0
    {
        return Err(format!("unexpected preview meta: {preview_meta}"));
    }

    let svg_inline = call_rpc_tool(state, 12, "export", json!({ "format": "svg", "sheet_id": "graph-1" }))?;
    validate_svg_structure(svg_inline.pointer("/content/0/text").and_then(Value::as_str).ok_or("svg text missing")?)
        .map_err(|e| format!("valid inline SVG: {e}"))?;

    let (svg_path, pdf_path, tiff_path, csv_path) =
        (dir.join("dose_response.svg"), dir.join("dose_response.pdf"), dir.join("dose_response.tiff"), dir.join("fit_tidy.csv"));
    call_rpc_tool(state, 13, "export", json!({ "format": "svg", "sheet_id": "graph-1", "output_path": svg_path.display().to_string() }))?;
    validate_svg_structure(&fs::read_to_string(&svg_path).map_err(|e| format!("read svg: {e}"))?).map_err(|e| format!("valid disk SVG: {e}"))?;

    call_rpc_tool(state, 14, "export", json!({ "format": "pdf", "sheet_id": "graph-1", "output_path": pdf_path.display().to_string() }))?;
    if !fs::read(&pdf_path).map_err(|e| format!("read pdf: {e}"))?.starts_with(b"%PDF-") {
        return Err(String::from("invalid PDF header"));
    }
    call_rpc_tool(
        state,
        15,
        "export",
        json!({ "format": "tiff", "sheet_id": "graph-1", "width_px": 320, "height_px": 240, "output_path": tiff_path.display().to_string() }),
    )?;
    let tiff_bytes = fs::read(&tiff_path).map_err(|e| format!("read tiff: {e}"))?;
    if !tiff_bytes.starts_with(b"II*\0") && !tiff_bytes.starts_with(b"MM\0*") {
        return Err(String::from("invalid TIFF header"));
    }
    call_rpc_tool(state, 16, "export", json!({ "format": "csv", "sheet_id": "fit-1", "tidy": true, "output_path": csv_path.display().to_string() }))?;
    if !fs::read_to_string(&csv_path).map_err(|e| format!("read csv: {e}"))?.contains("LogEC50") {
        return Err(String::from("expected LogEC50 in CSV export"));
    }
    let json_inline = call_rpc_tool(state, 17, "export", json!({ "format": "json", "sheet_id": "fit-1" }))?;
    let exported_fit: Value = serde_json::from_str(json_inline.pointer("/content/0/text").and_then(Value::as_str).ok_or("fit json missing")?)
        .map_err(|e| format!("parse fit json: {e}"))?;
    if exported_fit.get("id") != Some(&json!("fit-1")) {
        return Err(format!("unexpected fit export id: {exported_fit}"));
    }
    Ok(())
}

fn slice0_save_and_reopen(state: &mut McpServerState, dir: &std::path::Path) -> Result<(), String> {
    let (project_path, template_path) = (dir.join("dose_response.curvebook"), dir.join("dose_response.cbtemplate"));
    if first_text_json(&call_rpc_tool(state, 18, "save_file", json!({ "path": project_path.display().to_string() }))?)?["saved"] != json!(true) {
        return Err(String::from("expected saved=true"));
    }
    first_text_json(&call_rpc_tool(state, 19, "save_file", json!({ "path": template_path.display().to_string() }))?)?;

    let mut reopened = McpServerState::new();
    let open_res = first_text_json(&call_rpc_tool(&mut reopened, 20, "open_file", json!({ "path": project_path.display().to_string() }))?)?;
    assert_eq!((&open_res["opened"], &open_res["total_sheet_count"]), (&json!(true), &json!(4)));
    let inspect = first_text_json(&call_rpc_tool(&mut reopened, 21, "doc_inspect", json!({}))?)?;
    assert_eq!((inspect["analyses"].as_array().map(Vec::len), inspect["graphs"].as_array().map(Vec::len)), (Some(1), Some(1)));
    let single_xy = first_text_json(&call_rpc_tool(&mut reopened, 22, "doc_inspect", json!({ "sheet_id": "xy-1", "include_cells": true }))?)?;
    assert!(single_xy["csv_preview"].as_str().is_some_and(|s| s.contains("-9")));

    let mut tpl_state = McpServerState::new();
    first_text_json(&call_rpc_tool(
        &mut tpl_state,
        23,
        "open_file",
        json!({ "path": template_path.display().to_string(), "title": "From Template" }),
    )?)?;
    assert_eq!(first_text_json(&call_rpc_tool(&mut tpl_state, 24, "doc_inspect", json!({}))?)?["title"], json!("From Template"));
    Ok(())
}

#[test]
fn slice0_end_to_end_via_mcp_jsonrpc() {
    let dir = TempDir::new("mcp-slice0").expect("temp dir");
    let mut state = McpServerState::new();
    slice0_handshake_and_catalog(&mut state).expect("slice0 handshake");
    slice0_populate_and_fit(&mut state).expect("slice0 populate and fit");
    slice0_render_and_exports(&mut state, &dir.path).expect("slice0 render and export");
    slice0_save_and_reopen(&mut state, &dir.path).expect("slice0 save and reopen");
}

#[test]
fn command_batch_atomic_rolls_back_all_mutations_on_failure() {
    let mut state = McpServerState::new();
    call_rpc_tool(
        &mut state,
        1,
        "command_run",
        json!({ "command_id": "sheet.createData", "params": { "sheet_id": "base-xy", "kind": "xy", "rows": 3, "cols": 1 } }),
    )
    .expect("create base-xy");

    let batch_fail = call_rpc_tool(
        &mut state,
        2,
        "command_batch",
        json!({
            "atomic": true,
            "commands": [
                { "command_id": "sheet.createData", "params": { "sheet_id": "ephemeral-1", "kind": "column", "rows": 3, "cols": 2 } },
                { "command_id": "table.setCell", "params": { "sheet_id": "ephemeral-1", "row": 0, "col": 0, "value": 42.0 } },
                { "command_id": "nonexistent.command.boom", "params": {} }
            ]
        }),
    )
    .expect("batch rpc envelope");
    assert_eq!(batch_fail["isError"], json!(true));
    let err_payload: Value = serde_json::from_str(batch_fail["content"][0]["text"].as_str().expect("error payload")).expect("json");
    assert_eq!((&err_payload["rolled_back"], &err_payload["failed_index"]), (&json!(true), &json!(2)));

    let inspect = first_text_json(&call_rpc_tool(&mut state, 3, "doc_inspect", json!({})).expect("inspect")).expect("inspect json");
    let data_sheets = inspect["sheets"]["data"].as_array().expect("data sheets");
    assert_eq!((data_sheets.len(), &data_sheets[0]["id"]), (1, &json!("base-xy")));
}

#[test]
fn open_file_supports_csv_tsv_pzfx_and_prism_containers() {
    let dir = TempDir::new("mcp-import").expect("temp dir");
    let (csv_file, tsv_file, pzfx_file, prism_file) =
        (dir.child("kinetics.csv"), dir.child("groups.tsv"), dir.child("assay.pzfx"), dir.child("bundle.prism"));

    fs::write(&csv_file, "X,Control,Treated\n0,10,10\n5,25,60\n10,40,95\n").expect("write csv");
    fs::write(&tsv_file, "Ctrl\tDrug\n1.2\t3.4\n1.5\t3.9\n").expect("write tsv");
    fs::write(&pzfx_file, r#"<PrismFile><Title>Cleanroom Enzyme Assay</Title><InfoSequence><Info ID="info1"><Title>Assay Notes</Title><Constant><Name>SubstrateKm</Name><Value>12.5</Value></Constant></Info></InfoSequence><TableSequence><Table ID="tbl1" TableType="XY"><Title>Michaelis Data</Title><XColumn><Title>Substrate</Title><Subcolumn><d>1</d><d>5</d><d>10</d></Subcolumn></XColumn><YColumn><Title>Velocity</Title><Subcolumn><d>4.2</d><d>14.1</d><d>21.3</d></Subcolumn></YColumn></Table></TableSequence></PrismFile>"#).expect("write pzfx");

    let mut zw = ZipWriter::new();
    zw.add_file(
        "manifest.json",
        br#"{"title":"Cleanroom External Archive","sheets":[{"id":"dose","title":"Dose","kind":"xy","csv_path":"tables/dose.csv"}]}"#.to_vec(),
    )
    .expect("zip manifest");
    zw.add_file("tables/dose.csv", b"Dose,Response\n-8,5\n-6,50\n-4,95\n".to_vec()).expect("zip table");
    fs::write(&prism_file, zw.finish().expect("finish zip")).expect("write prism zip");

    let mut state = McpServerState::new();
    let csv_res = first_text_json(
        &call_rpc_tool(&mut state, 1, "open_file", json!({ "path": csv_file.display().to_string(), "target_kind": "xy" })).expect("csv"),
    )
    .expect("json");
    assert_eq!((&csv_res["format"], &csv_res["rows"]), (&json!("csv"), &json!(3)));

    let tsv_res = first_text_json(
        &call_rpc_tool(
            &mut state,
            2,
            "open_file",
            json!({ "path": tsv_file.display().to_string(), "target_kind": "column", "append": true, "sheet_id": "grp-tsv" }),
        )
        .expect("tsv"),
    )
    .expect("json");
    assert_eq!(tsv_res["format"], json!("tsv"));
    assert_eq!(
        first_text_json(&call_rpc_tool(&mut state, 3, "doc_inspect", json!({})).expect("inspect")).expect("json")["sheets"]["data"]
            .as_array()
            .expect("data")
            .len(),
        2
    );

    for (id, path, fmt, title) in [(4, pzfx_file, "pzfx", "Cleanroom Enzyme Assay"), (5, prism_file, "prism", "Cleanroom External Archive")] {
        let res =
            first_text_json(&call_rpc_tool(&mut state, id, "open_file", json!({ "path": path.display().to_string() })).expect("open")).expect("json");
        assert_eq!((&res["format"], &res["title"]), (&json!(fmt), &json!(title)));
    }
}

#[test]
fn newline_transport_supports_layout_rendering_and_multipage_pdf() {
    let mut state = McpServerState::new();
    let batch_replies = run_ndjson_batch(
        &mut state,
        &[
            json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2024-11-05" } }),
            json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
            json!({
                "jsonrpc": "2.0", "id": 2, "method": "tools/call",
                "params": {
                    "name": "command_batch",
                    "arguments": { "commands": [
                        { "command_id": "sheet.createData", "params": { "sheet_id": "d1", "kind": "column", "rows": 4, "cols": 2, "auto_graph": true, "graph_sheet_id": "g1" } },
                        { "command_id": "table.setCells", "params": { "sheet_id": "d1", "rows": [[10.0, 20.0], [12.0, 24.0], [11.0, 22.0]] } },
                        { "command_id": "layout.create", "params": { "sheet_id": "lay-1", "title": "Figure 1", "preset": "double_column" } },
                        { "command_id": "layout.addPanel", "params": { "sheet_id": "lay-1", "graph_sheet_id": "g1" } }
                    ] }
                }
            }),
            json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "render_preview", "arguments": { "sheet_id": "lay-1" } } }),
            json!({ "jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": { "name": "export", "arguments": { "format": "pdf", "all_graphs": true } } }),
        ],
    )
    .expect("run ndjson batch");
    assert_eq!((batch_replies.len(), &batch_replies[0]["id"], &batch_replies[1]["result"]["isError"]), (4, &json!(1), &json!(false)));

    let preview = &batch_replies[2]["result"];
    assert_eq!(preview["isError"], json!(false));
    assert!(decode_base64(preview["content"][0]["data"].as_str().expect("layout png")).expect("decode").starts_with(b"\x89PNG\r\n\x1a\n"));

    let multi_pdf = first_text_json(&batch_replies[3]["result"]).expect("multi pdf json");
    assert_eq!(multi_pdf["format"], json!("pdf"));
    assert!(decode_base64(multi_pdf["data"].as_str().expect("pdf b64")).expect("decode").starts_with(b"%PDF-"));
}

#[test]
fn live_control_port_attach_dispatches_ui_and_engine_and_atomic_undo() {
    use std::io::ErrorKind;
    use std::net::{TcpListener, TcpStream};
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    assert!(McpServerState::with_control_port(0).is_err());

    let listener = match TcpListener::bind("127.0.0.1:0") {
        Ok(l) => l,
        Err(err) if err.kind() == ErrorKind::PermissionDenied => {
            assert!(!loopback_required(), "FAIL-CLOSED loopback bind denied under CI/CURVEBOOK_REQUIRE_LOOPBACK: {err}");
            let mut state = McpServerState::with_control_port(59999).expect("valid port");
            assert_eq!(call_rpc_tool(&mut state, 1, "doc_inspect", json!({})).expect("rpc reply")["isError"], json!(true));
            return;
        }
        Err(err) => panic!("unexpected loopback bind error: {err}"),
    };
    let probe_addr = listener.local_addr().expect("probe addr");
    let port = probe_addr.port();
    match TcpStream::connect_timeout(&probe_addr, Duration::from_millis(200)) {
        Ok(stream) => {
            drop(stream);
            let _ = listener.accept();
        }
        Err(err) if err.kind() == ErrorKind::PermissionDenied => {
            assert!(!loopback_required(), "FAIL-CLOSED loopback connect denied under CI/CURVEBOOK_REQUIRE_LOOPBACK: {err}");
            let mut state = McpServerState::with_control_port(port).expect("valid port");
            let res = call_rpc_tool(&mut state, 1, "doc_inspect", json!({})).expect("rpc reply");
            assert_eq!(res["isError"], json!(true));
            assert!(res["content"][0]["text"].as_str().is_some_and(|t| t.contains("failed to connect")));
            return;
        }
        Err(err) => panic!("unexpected loopback probe error: {err}"),
    }

    let (methods_tx, methods_rx) = mpsc::channel::<String>();
    let handle = thread::spawn(move || {
        for stream_res in listener.incoming().take(4) {
            let mut stream = stream_res.expect("accept");
            let mut line = String::new();
            BufReader::new(stream.try_clone().expect("clone")).read_line(&mut line).expect("read");
            let req: Value = serde_json::from_str(&line).expect("json req");
            let (id, method) = (req["id"].as_str().unwrap_or("mcp-1").to_owned(), req["method"].as_str().unwrap_or("").to_owned());
            methods_tx.send(method.clone()).expect("record method");

            let resp = match method.as_str() {
                "ping" => json!({ "id": id, "ok": true, "result": { "pong": true } }),
                "state.snapshot" => json!({ "id": id, "ok": true, "result": { "title": "Live Desktop Window", "active_sheet_id": "xy-live" } }),
                "doc.inspect" => json!({
                    "id": id, "ok": true,
                    "result": {
                        "title": "Live Desktop Window", "file_path": null, "dirty": false,
                        "counts": { "total": 1, "data": 1, "info": 0, "results": 0, "graphs": 0, "layouts": 0 },
                        "data_sheets": [{ "id": "xy-live", "title": "Live XY", "kind": "xy", "rows": 2, "cols": 2, "frozen": false }],
                        "info_sheets": [], "result_sheets": [], "graph_sheets": [], "layout_sheets": [],
                    }
                }),
                "ui.navigator.toggle" => json!({ "id": id, "ok": true, "result": { "navigator_open": false } }),
                "command.batch" => {
                    let (atomic, commands) =
                        (req["params"]["atomic"].as_bool().unwrap_or(false), req["params"]["commands"].as_array().cloned().unwrap_or_default());
                    if let Some(idx) = commands.iter().position(|c| c["command_id"].as_str() == Some("fail.step")) {
                        json!({
                            "id": id, "ok": false,
                            "error": format!("batch step {idx} (fail.step) failed (rolled_back={atomic}): simulated engine failure"),
                            "error_detail": { "code": "bad_input", "category": "validation", "message": "simulated engine failure", "retryable": false }
                        })
                    } else {
                        let results: Vec<Value> = commands.iter().enumerate().map(|(i, c)| json!({ "index": i, "command": c["command_id"], "result": { "command_id": c["command_id"], "mutated": true } })).collect();
                        json!({ "id": id, "ok": true, "result": { "atomic": atomic, "count": results.len(), "results": results } })
                    }
                }
                _ => json!({ "id": id, "ok": false, "error": "unknown method" }),
            };
            stream.write_all(format!("{resp}\n").as_bytes()).expect("write resp");
            stream.flush().expect("flush");
        }
    });

    let mut state = McpServerState::with_control_port(port).expect("with_control_port");
    let inspect = first_text_json(&call_rpc_tool(&mut state, 1, "doc_inspect", json!({})).expect("inspect")).expect("json");
    assert_eq!(
        (&inspect["mode"], &inspect["snapshot"]["title"], &inspect["title"], &inspect["total_sheet_count"], &inspect["sheets"]["data"][0]["id"]),
        (&json!("live_attach"), &json!("Live Desktop Window"), &json!("Live Desktop Window"), &json!(1), &json!("xy-live"))
    );
    let ui_res =
        first_text_json(&call_rpc_tool(&mut state, 2, "command_run", json!({ "command_id": "ui.navigator.toggle", "params": {} })).expect("ui"))
            .expect("json");
    assert_eq!((&ui_res["live_attach"], &ui_res["result"]["navigator_open"]), (&json!(true), &json!(false)));

    let batch = call_rpc_tool(&mut state, 3, "command_batch", json!({
        "atomic": true, "commands": [{ "command_id": "sheet.createData", "params": { "sheet_id": "live-1" } }, { "command_id": "fail.step", "params": {} }]
    })).expect("batch rpc");
    assert_eq!(batch["isError"], json!(true));
    let bj: Value = serde_json::from_str(batch["content"][0]["text"].as_str().expect("text")).expect("json");
    assert_eq!(
        (
            &bj["atomic"],
            &bj["failed_index"],
            &bj["failed_command_id"],
            &bj["rolled_back"],
            &bj["session_rolled_back"],
            &bj["filesystem_side_effects_persisted"]
        ),
        (&json!(true), &json!(1), &json!("fail.step"), &json!(true), &json!(true), &json!(false))
    );

    handle.join().expect("server thread finished");
    assert_eq!(methods_rx.iter().collect::<Vec<String>>(), vec!["state.snapshot", "doc.inspect", "ui.navigator.toggle", "command.batch"]);
}

#[test]
fn rv14_atomic_command_batch_reports_persisted_filesystem_side_effects_accurately() {
    let dir = TempDir::new("mcp-rv14-atomic-fs").expect("temp dir");
    let svg_out = dir.child("persisted_after_fail.svg");

    let mut state = McpServerState::new();
    for (id, cmd, params) in [
        (
            1,
            "sheet.createData",
            json!({ "sheet_id": "rv14-xy", "graph_sheet_id": "rv14-graph", "kind": "xy", "rows": 3, "cols": 1, "auto_graph": true }),
        ),
        (2, "table.setXCells", json!({ "sheet_id": "rv14-xy", "values": [1.0, 2.0, 3.0] })),
        (3, "table.setCells", json!({ "sheet_id": "rv14-xy", "rows": [[10.0], [20.0], [30.0]] })),
    ] {
        call_rpc_tool(&mut state, id, "command_run", json!({ "command_id": cmd, "params": params })).expect(cmd);
    }

    let batch_fs_fail = call_rpc_tool(
        &mut state,
        4,
        "command_batch",
        json!({
            "atomic": true,
            "commands": [
                { "command_id": "sheet.createData", "params": { "sheet_id": "rv14-ephemeral", "kind": "column", "rows": 2, "cols": 1 } },
                { "command_id": "export.svg", "params": { "sheet_id": "rv14-graph", "path": svg_out.display().to_string() } },
                { "command_id": "nonexistent.command.boom", "params": {} }
            ]
        }),
    )
    .expect("atomic batch");
    assert_eq!(batch_fs_fail["isError"], json!(true));
    let payload = &batch_fs_fail["structuredContent"];
    assert!(svg_out.is_file());
    assert_eq!(
        (
            &payload["atomic"],
            &payload["session_rolled_back"],
            &payload["filesystem_side_effects_persisted"],
            &payload["rolled_back"],
            &payload["persisted_filesystem_steps"][0]["command_id"]
        ),
        (&json!(true), &json!(true), &json!(true), &json!(false), &json!("export.svg"))
    );
    assert!(payload["warning"].as_str().is_some_and(|w| w.contains("filesystem writes")));

    let inspect = first_text_json(&call_rpc_tool(&mut state, 5, "doc_inspect", json!({})).expect("inspect")).expect("json");
    let data_sheets = inspect["sheets"]["data"].as_array().expect("data sheets");
    assert_eq!((data_sheets.len(), &data_sheets[0]["id"]), (1, &json!("rv14-xy")));

    let batch_mem_fail = call_rpc_tool(&mut state, 6, "command_batch", json!({
        "atomic": true,
        "commands": [{ "command_id": "export.svg", "params": { "sheet_id": "rv14-graph" } }, { "command_id": "nonexistent.command.boom", "params": {} }]
    })).expect("in-memory export atomic batch");
    assert_eq!(
        (&batch_mem_fail["structuredContent"]["rolled_back"], &batch_mem_fail["structuredContent"]["filesystem_side_effects_persisted"]),
        (&json!(true), &json!(false))
    );
}

#[test]
fn atomic_command_batch_preserves_dirty_state_when_project_save_diverges_from_rollback() {
    let dir = TempDir::new("mcp-r30-12-atomic-save-dirty").expect("temp dir");
    let proj_path = dir.child("study.curvebook");
    let proj_str = proj_path.display().to_string();

    let mut state = McpServerState::new();
    for (id, cmd, params) in [
        (1, "sheet.createData", json!({ "sheet_id": "d1", "title": "Data", "kind": "column", "rows": 2, "cols": 1 })),
        (2, "table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 10.0 })),
        (3, "project.save", json!({ "path": proj_str })),
    ] {
        call_rpc_tool(&mut state, id, "command_run", json!({ "command_id": cmd, "params": params })).expect(cmd);
    }
    assert!(!state.session().is_dirty(), "session must start clean after initial project.save");

    let batch_fail = call_rpc_tool(
        &mut state,
        4,
        "command_batch",
        json!({
            "atomic": true,
            "commands": [
                { "command_id": "table.setCell", "params": { "sheet_id": "d1", "row": 0, "col": 0, "value": 42.0 } },
                { "command_id": "project.save", "params": { "path": proj_str } },
                { "command_id": "table.setCell", "params": { "sheet_id": "missing-sheet", "row": 0, "col": 0, "value": 1.0 } }
            ]
        }),
    )
    .expect("atomic batch");
    assert_eq!(batch_fail["isError"], json!(true));
    let sc = &batch_fail["structuredContent"];
    assert_eq!(
        (
            &sc["atomic"],
            &sc["session_rolled_back"],
            &sc["filesystem_side_effects_persisted"],
            &sc["rolled_back"],
            &sc["dirty"],
            &sc["persisted_filesystem_steps"][0]["index"],
            &sc["persisted_filesystem_steps"][0]["command_id"],
            &sc["completed_before_failure"][1]["outcome"]["dirty"],
        ),
        (&json!(true), &json!(true), &json!(true), &json!(false), &json!(true), &json!(1), &json!("project.save"), &json!(true))
    );
    assert!(state.session().is_dirty(), "rolled-back MCP session must report dirty when disk diverges from memory");

    // Project-level doc_inspect must report dirty: true while sheet inspection confirms rollback to 10.0.
    let proj_inspect = first_text_json(&call_rpc_tool(&mut state, 5, "doc_inspect", json!({})).expect("project inspect")).expect("inspect json");
    assert_eq!(proj_inspect["dirty"], json!(true));
    let sheet_inspect =
        first_text_json(&call_rpc_tool(&mut state, 6, "doc_inspect", json!({ "sheet_id": "d1", "include_cells": true })).expect("sheet inspect"))
            .expect("sheet inspect json");
    let preview = sheet_inspect["csv_preview"].as_str().expect("csv_preview");
    assert!(preview.contains("10") && !preview.contains("42"), "in-memory sheet preview must reflect rollback: {preview}");

    // Disk holds the persisted mutated value (42.0).
    let mut verifier = curvebook_engine::Session::new();
    verifier.execute("project.open", json!({ "path": proj_str })).expect("open persisted file");
    let ds = verifier.document().data_sheet(&curvebook_doc::SheetId::new("d1")).expect("d1");
    let curvebook_doc::TableArchetype::Column(tbl) = &ds.archetype else {
        panic!("expected column table");
    };
    assert_eq!(tbl.data_sets[0].cells[0][0].value, curvebook_doc::CellValue::Number(42.0));

    // Saving again reconciles cleanly without false conflict and clears dirty.
    let resave =
        call_rpc_tool(&mut state, 7, "command_run", json!({ "command_id": "project.save", "params": { "path": proj_str } })).expect("resave");
    assert_ne!(resave["isError"], json!(true));
    assert!(!state.session().is_dirty());
}

#[test]
fn rv18_notifications_cancelled_and_registry_abort_commands_batches_and_imports() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    let dir = TempDir::new("mcp-rv18-cancel").expect("temp dir");
    let csv_path = dir.child("cancel_me.csv");
    fs::write(&csv_path, "X,Y\n1,2\n3,4\n").expect("write csv");

    let mut state = McpServerState::new();
    let replies = run_ndjson_batch(
        &mut state,
        &[
            json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": "req-cmd-1", "reason": "user abort" } }),
            json!({ "jsonrpc": "2.0", "id": "req-cmd-1", "method": "tools/call", "params": { "name": "command_run", "arguments": { "command_id": "sheet.createData", "params": { "sheet_id": "never-created" } } } }),
            json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": 202 } }),
            json!({ "jsonrpc": "2.0", "id": 202, "method": "tools/call", "params": { "name": "open_file", "arguments": { "path": csv_path.display().to_string() } } }),
            json!({ "jsonrpc": "2.0", "id": "req-ok-after", "method": "tools/call", "params": { "name": "command_run", "arguments": { "command_id": "sheet.createData", "params": { "sheet_id": "created-ok" } } } }),
        ],
    )
    .expect("ndjson cancelled batch");
    assert_eq!(replies.len(), 3);
    assert_eq!(
        (&replies[0]["id"], &replies[0]["result"]["isError"], &replies[0]["result"]["structuredContent"]["code"]),
        (&json!("req-cmd-1"), &json!(true), &json!("cancelled"))
    );
    assert_eq!(
        (&replies[1]["id"], &replies[1]["result"]["isError"], &replies[1]["result"]["structuredContent"]["code"]),
        (&json!(202), &json!(true), &json!("cancelled"))
    );
    assert_eq!((&replies[2]["id"], &replies[2]["result"]["isError"]), (&json!("req-ok-after"), &json!(false)));

    let reg_holder: Arc<std::sync::OnceLock<curvebook_mcp::CancellationRegistry>> = Arc::new(std::sync::OnceLock::new());
    let reg_in_hook = Arc::clone(&reg_holder);
    let tripped_in_flight = Arc::new(AtomicBool::new(false));
    let tripped_bg = Arc::clone(&tripped_in_flight);

    let mut live_state = McpServerState::with_control_port(49499).expect("port").with_control_handler(move |method, params| {
        if method == "ping" {
            return Ok(json!({ "pong": true }));
        }
        if method == "command.batch" {
            let (atomic, commands) = (
                params.get("atomic").and_then(Value::as_bool).unwrap_or(false),
                params.get("commands").and_then(Value::as_array).cloned().unwrap_or_default(),
            );
            let mut results = Vec::new();
            for (idx, step) in commands.iter().enumerate() {
                let cmd_id = step.get("command_id").and_then(Value::as_str).unwrap_or("");
                if tripped_bg.load(Ordering::Acquire) {
                    return Err(format!("batch step {idx} ({cmd_id}) failed (rolled_back={atomic}): command `{cmd_id}` cancelled"));
                }
                if cmd_id == "sheet.createData"
                    && let Some(reg) = reg_in_hook.get()
                {
                    let reg_clone = reg.clone();
                    tripped_bg
                        .store(std::thread::spawn(move || reg_clone.cancel(&json!("inflight-batch-77"))).join().unwrap_or(false), Ordering::Release);
                }
                results.push(json!({ "index": idx, "command": cmd_id, "result": { "command_id": cmd_id, "mutated": true } }));
            }
            return Ok(json!({ "atomic": atomic, "count": results.len(), "results": results }));
        }
        Err(format!("unexpected method {method}"))
    });
    let _ = reg_holder.set(live_state.cancellation_registry());

    let cancel_reply = curvebook_mcp::dispatch_json_value(
        json!({
            "jsonrpc": "2.0", "id": "inflight-batch-77", "method": "tools/call",
            "params": { "name": "command_batch", "arguments": { "atomic": true, "commands": [{ "command_id": "sheet.createData", "params": { "sheet_id": "step-0" } }, { "command_id": "table.setCell", "params": { "sheet_id": "step-0", "row": 0, "col": 0, "value": 1.0 } }] } }
        }),
        &mut live_state,
    )
    .expect("inflight batch reply");

    assert!(tripped_in_flight.load(Ordering::Acquire) && live_state.cancellation_registry().active_count() == 0);
    assert_eq!(cancel_reply["result"]["isError"], json!(true));
    let sc = &cancel_reply["result"]["structuredContent"];
    assert_eq!((&sc["code"], &sc["failed_index"], &sc["rolled_back"]), (&json!("cancelled"), &json!(1), &json!(true)));
}

#[test]
fn cb_1663_live_atomic_batch_connection_loss_reports_unknown_not_rolled_back() {
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let port = listener.local_addr().expect("local addr").port();
    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().expect("accept");
        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        let _ = reader.read_line(&mut line);
        // Close immediately after reading the batch without sending a reply.
    });

    let mut state = McpServerState::with_control_port(port).expect("port");
    let res = curvebook_mcp::call_tool(
        &mut state,
        "command_batch",
        json!({
            "atomic": true,
            "commands": [{ "command_id": "sheet.createData", "params": { "sheet_id": "s1" } }]
        }),
    )
    .expect("live batch result");
    server.join().expect("server thread");

    assert!(res.is_error);
    let sc = res.structured_content.as_ref().expect("structuredContent");
    assert_eq!(sc.get("outcome"), Some(&json!("unknown")), "CB-1663: lost connection must report outcome=unknown: {sc}");
    assert_ne!(sc.get("rolled_back"), Some(&json!(true)), "CB-1663: must not claim rolled_back=true: {sc}");
    assert_ne!(sc.get("session_rolled_back"), Some(&json!(true)), "CB-1663: must not claim session_rolled_back=true: {sc}");
    assert!(sc.get("failed_index").is_none(), "CB-1663: must not fabricate failed_index=0: {sc}");
}

#[test]
fn cb_1664_oversized_committed_batch_reports_committed_and_command_summary() {
    let huge = "X".repeat(curvebook_mcp::MAX_INLINE_EXPORT_BYTES + 2 * 1024 * 1024);
    let mut live = McpServerState::with_control_port(49889).expect("port").with_control_handler(move |method, _params| {
        if method == "command.batch" {
            Ok(json!({
                "results": [
                    { "index": 0, "command": "sheet.createData", "result": { "command_id": "sheet.createData", "mutated": true } },
                    { "index": 1, "command": "project.inspect", "result": { "command_id": "project.inspect", "mutated": false, "blob": huge } },
                ]
            }))
        } else {
            Ok(json!({}))
        }
    });
    for atomic in [false, true] {
        let res = curvebook_mcp::call_tool(
            &mut live,
            "command_batch",
            json!({
                "atomic": atomic,
                "commands": [
                    { "command_id": "sheet.createData", "params": { "sheet_id": "d1" } },
                    { "command_id": "project.inspect", "params": {} }
                ]
            }),
        )
        .expect("live oversized batch");
        assert!(res.is_error);
        let sc = res.structured_content.as_ref().expect("structuredContent");
        assert_eq!(sc.get("code"), Some(&json!("resource_limit")));
        assert_eq!(sc.get("committed"), Some(&json!(true)), "CB-1664: must report committed=true (atomic={atomic}): {sc}");
        let results = sc.get("results").and_then(Value::as_array).expect("summary results array");
        assert_eq!(results.len(), 2);
        assert_eq!(results[0]["command_id"], json!("sheet.createData"));
        assert_eq!(results[1]["command_id"], json!("project.inspect"));
        assert_eq!(results[1]["outcome_truncated"], json!(true));
    }

    // Exercise the desktop `dispatch.rs` non-atomic payload-overflow reply (`detail_committed == true`)
    // over a real loopback control socket so `live_control.rs` must NOT append a contradictory
    // `ok: false` duplicate entry for step `idx`.
    {
        use std::io::{BufRead, BufReader, Write};
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let port = listener.local_addr().expect("local addr").port();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut line = String::new();
            let mut reader = BufReader::new(stream.try_clone().expect("clone"));
            let _ = reader.read_line(&mut line);
            let req: Value = serde_json::from_str(&line).expect("req json");
            let req_id = req["id"].as_str().unwrap_or("1");
            let reply = json!({
                "id": req_id,
                "ok": false,
                "error": "command.batch committed steps 0..=1, but the serialized payload exceeds maximum outcome budget",
                "error_detail": {
                    "code": "resource_limit",
                    "category": "resource",
                    "message": "command.batch committed steps 0..=1, but the serialized payload exceeds maximum outcome budget",
                    "retryable": false,
                    "committed": true,
                    "details": {
                        "committed": true,
                        "completed_steps": 2,
                        "rolled_back": false,
                        "completed_results": [
                            { "index": 0, "command": "sheet.createData", "result": { "mutated": true, "outcome_truncated": true } },
                            { "index": 1, "command": "project.inspect", "result": { "mutated": false, "outcome_truncated": true } }
                        ]
                    }
                }
            });
            let _ = writeln!(stream, "{reply}");
            let _ = stream.flush();
        });

        let mut live_tcp = McpServerState::with_control_port(port).expect("port");
        let res = curvebook_mcp::call_tool(
            &mut live_tcp,
            "command_batch",
            json!({
                "atomic": false,
                "commands": [
                    { "command_id": "sheet.createData", "params": { "sheet_id": "d1" } },
                    { "command_id": "project.inspect", "params": {} }
                ]
            }),
        )
        .expect("live dispatch detail_committed batch");
        server.join().expect("server thread");

        assert!(res.is_error);
        let sc = res.structured_content.as_ref().expect("structuredContent");
        assert_eq!(sc.get("code"), Some(&json!("resource_limit")));
        assert_eq!(sc.get("committed"), Some(&json!(true)), "CB-1664 dispatch detail_committed must report committed=true: {sc}");
        assert!(sc.get("failed_index").is_none(), "CB-1664 dispatch detail_committed must not include contradictory failed_index: {sc}");
        let results = sc.get("results").and_then(Value::as_array).expect("summary results array");
        assert_eq!(results.len(), 2, "must not append duplicate failed_entry for index 1: {sc}");
        assert!(results.iter().all(|r| r.get("ok") == Some(&json!(true))), "all committed entries must be ok=true: {sc}");
        assert_eq!(results[1]["command_id"], json!("project.inspect"));
        assert_eq!(results[1]["outcome_truncated"], json!(true));
    }
}

#[test]
fn cb_1664_headless_oversized_committed_batch_reports_committed_and_summary() {
    use curvebook_engine::services::MAX_BATCH_OUTCOME_BYTES;

    // Exercise BOTH headless `batch.rs` oversized committed-batch paths:
    // - non-atomic (`atomic=false`): cumulative outcome budget stops after committing steps 0..=idx.
    // - atomic (`atomic=true`): all steps fit inside `MAX_BATCH_OUTCOME_BYTES` in the engine and commit,
    //   then the MCP envelope wrapper pushes total bytes past `MAX_MCP_BATCH_RESULT_BYTES`.
    for atomic in [false, true] {
        let mut doc = curvebook_doc::ProjectDocument::new("CB-1664 Headless Budget").expect("doc");
        let mut bytes = Vec::with_capacity(320 * 1024 + 8);
        bytes.extend_from_slice(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
        let mut rng: u64 = 0x1234_5678_9abc_def0;
        for _ in 0..(320 * 1024) {
            rng = rng.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            bytes.push((rng >> 33) as u8);
        }
        let asset_id = curvebook_doc::content_addressed_asset_id(&bytes);
        let asset = curvebook_doc::ProjectImageAsset { asset_id, media_type: curvebook_doc::ImageMimeKind::Png, pixel_size: (1, 1), bytes };
        doc.upsert_image_asset(asset).expect("upsert asset");
        let mut headless = McpServerState::from_session(curvebook_engine::Session::from_document(doc));

        let mut commands =
            vec![json!({ "command_id": "sheet.createData", "params": { "sheet_id": "committed-marker", "kind": "column", "cols": 1, "rows": 2 } })];
        if atomic {
            let mut probe = headless.session().clone();
            let create_out = probe
                .execute("sheet.createData", json!({ "sheet_id": "committed-marker", "kind": "column", "cols": 1, "rows": 2 }))
                .expect("probe create");
            let create_bytes = serde_json::to_vec(&create_out).expect("ser").len();
            let save_bytes =
                serde_json::to_vec(&probe.execute("project.save", json!({ "return_bytes": true })).expect("probe save")).expect("ser").len();
            let insp_bytes = serde_json::to_vec(&probe.execute("project.inspect", json!({})).expect("probe inspect")).expect("ser").len();
            let n_saves = (MAX_BATCH_OUTCOME_BYTES - 150_000) / save_bytes;
            let used = create_bytes + n_saves * save_bytes;
            let n_inspects = ((MAX_BATCH_OUTCOME_BYTES - used - 2_000) / insp_bytes).min(950);
            for _ in 0..n_saves {
                commands.push(json!({ "command_id": "project.save", "params": { "return_bytes": true } }));
            }
            for _ in 0..n_inspects {
                commands.push(json!({ "command_id": "project.inspect", "params": {} }));
            }
        } else {
            for _ in 0..20 {
                commands.push(json!({ "command_id": "project.save", "params": { "return_bytes": true } }));
            }
        }
        let expected_len = commands.len();
        let res = curvebook_mcp::call_tool(&mut headless, "command_batch", json!({ "atomic": atomic, "commands": commands }))
            .expect("headless oversized batch");
        assert!(res.is_error, "expected resource_limit error (atomic={atomic})");
        let sc = res.structured_content.as_ref().expect("structuredContent");
        assert_eq!(sc.get("code"), Some(&json!("resource_limit")), "expected resource_limit (atomic={atomic}): {sc}");
        assert_eq!(sc.get("committed"), Some(&json!(true)), "CB-1664 headless batch must report committed=true (atomic={atomic}): {sc}");
        assert!(
            headless.session().document().data_sheets.iter().any(|s| s.id.as_str() == "committed-marker"),
            "CB-1664 headless batch actually committed committed-marker (atomic={atomic})"
        );
        let results = sc.get("results").and_then(Value::as_array).expect("summary results");
        assert!(!results.is_empty());
        assert_eq!(results[0]["ok"], json!(true));
        if atomic {
            assert_eq!(results.len(), expected_len);
            assert_eq!(results[0]["command_id"], json!("sheet.createData"));
            assert_eq!(results[0]["outcome_truncated"], json!(true));
        } else {
            assert!(results.iter().all(|r| r.get("ok") == Some(&json!(true))), "non-atomic truncated entries must all be ok=true: {sc}");
        }
    }
}

#[test]
fn cb_1665_and_cb_1666_live_csv_import_ignores_followup_inspect_and_inspect_project_propagates_error() {
    let tmp = TempDir::new("cb1665-1666").expect("temp dir");
    let csv_path = tmp.child("data.csv");
    std::fs::write(&csv_path, "X,Y\n1,2\n3,4\n").expect("write csv");

    for append in [false, true] {
        let mut state = McpServerState::with_control_port(49890).expect("port").with_control_handler(move |method, _params| match method {
            "engine.execute" | "command.batch" => Ok(json!({ "ok": true, "payload": { "rows": 2, "cols": 2 } })),
            "doc.inspect" => Err(String::from("desktop disconnected after import")),
            other => Err(format!("unexpected method {other}")),
        });
        let res = curvebook_mcp::call_tool(&mut state, "open_file", json!({ "path": csv_path.display().to_string(), "append": append }))
            .expect("open_file");
        assert!(
            !res.is_error,
            "CB-1665: committed live CSV import (append={append}) must succeed even if doc.inspect fails: {:?}",
            res.structured_content
        );
        let sc = res.structured_content.as_ref().expect("structuredContent");
        assert_eq!(sc.get("opened"), Some(&json!(true)));
        assert_eq!(sc.get("inspect_unavailable"), Some(&json!(true)));
    }

    let mut inspect_state = McpServerState::with_control_port(49891).expect("port").with_control_handler(|method, _params| match method {
        "state.snapshot" => Ok(json!({ "dirty": true })),
        "doc.inspect" => Err(String::from("desktop inspection failed")),
        other => Err(format!("unexpected method {other}")),
    });
    let res = curvebook_mcp::call_tool(&mut inspect_state, "inspect_project", json!({})).expect("inspect_project");
    assert!(res.is_error, "CB-1666: inspect_project must return error when live doc.inspect fails, not empty project");
}

#[test]
fn cb_1667_save_file_does_not_discard_finished_uncollected_async_task() {
    let tmp = TempDir::new("cb1667-save-task").expect("temp dir");
    let save_path = tmp.child("saved.curvebook");

    let mut state = McpServerState::new();
    let _ = crate::common::call_ok_json(
        &mut state,
        "command_run",
        json!({ "command_id": "sheet.createData", "params": { "sheet_id": "d1", "kind": "column", "cols": 1, "rows": 4 } }),
    )
    .expect("create data");
    let _ = crate::common::call_ok_json(
        &mut state,
        "command_run",
        json!({ "command_id": "table.setCells", "params": { "sheet_id": "d1", "edits": [
        { "row": 0, "col": 0, "value": 10.0 },
        { "row": 1, "col": 0, "value": 12.0 },
        { "row": 2, "col": 0, "value": 14.0 },
        { "row": 3, "col": 0, "value": 16.0 }
    ] } }),
    )
    .expect("set cells");

    // Submit an async analysis task.
    let create_reply = curvebook_mcp::dispatch_json_value(
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {
                "name": "command_run",
                "arguments": {
                    "command_id": "analysis.run",
                    "params": { "source_sheet_id": "d1", "analysis": { "kind": "descriptive_stats" } }
                },
                "task": { "ttl": 30000 }
            }
        }),
        &mut state,
    )
    .expect("create task reply");
    let task_id = create_reply["result"]["taskId"].as_str().expect("taskId").to_owned();

    // Wait for background task to finish without collecting it yet (`tasks/list` doesn't collect).
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let listed = curvebook_mcp::dispatch_json_value(json!({ "jsonrpc": "2.0", "id": 2, "method": "tasks/list", "params": {} }), &mut state)
            .expect("tasks/list");
        let status = listed["result"]["tasks"]
            .as_array()
            .and_then(|arr| arr.iter().find(|t| t["taskId"] == json!(task_id)))
            .and_then(|t| t["status"].as_str())
            .unwrap_or("");
        if status == "completed" {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "async task did not finish in time (status={status})");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }

    // Save the project BEFORE collecting the finished task.
    let save_out = crate::common::call_ok_json(&mut state, "save_file", json!({ "path": save_path.display().to_string() })).expect("save_file");
    assert_eq!(save_out["saved"], json!(true));

    // Collecting the finished task must succeed (never fail with Conflict) and keep saved file_path!
    let task_res =
        curvebook_mcp::dispatch_json_value(json!({ "jsonrpc": "2.0", "id": 3, "method": "tasks/get", "params": { "taskId": task_id } }), &mut state)
            .expect("tasks/get");
    assert_eq!(task_res["result"]["status"], json!("completed"), "CB-1667: save_file must not discard finished task: {task_res}");
    assert_eq!(state.session().file_path(), Some(save_path.as_path()));
}

#[test]
fn cb_1670_simulate_xy_and_spec_renames_emit_resources_list_changed() {
    let mut state = McpServerState::new();
    let _ = curvebook_mcp::dispatch_json_value(json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }), &mut state);

    let call_and_check_changed = |state: &mut McpServerState, id: i64, cmd: &str, params: Value| -> bool {
        let reply = curvebook_mcp::dispatch_json_value(
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": "tools/call",
                "params": { "name": "command_run", "arguments": { "command_id": cmd, "params": params } }
            }),
            state,
        )
        .expect("rpc reply");
        assert_eq!(reply["result"]["isError"], json!(false), "{cmd} failed: {reply}");
        state.take_pending_notifications().iter().any(|n| n.get("method") == Some(&json!("notifications/resources/list_changed")))
    };

    // 1. `table.simulateXy` creates a new data sheet -> must emit resources/list_changed.
    assert!(
        call_and_check_changed(
            &mut state,
            2,
            "table.simulateXy",
            json!({ "sheet_id": "sim-1", "title": "Sim Curve", "equation_id": "linear", "x_min": 0.0, "x_max": 10.0, "row_count": 5 })
        ),
        "CB-1670: table.simulateXy must emit resources/list_changed"
    );

    // 2. Create graph + rename via `graph.setSpec` -> must emit resources/list_changed.
    let _ = call_and_check_changed(&mut state, 3, "graph.create", json!({ "sheet_id": "g-1", "data_sheet_id": "sim-1", "title": "Old Graph" }));
    assert!(
        call_and_check_changed(&mut state, 4, "graph.setSpec", json!({ "sheet_id": "g-1", "title": "Renamed Graph" })),
        "CB-1670: graph.setSpec title change must emit resources/list_changed"
    );

    // 3. `layout.create` + rename via `layout.setSpec` -> must emit resources/list_changed.
    let _ = call_and_check_changed(&mut state, 5, "layout.create", json!({ "sheet_id": "l-1", "title": "Old Layout" }));
    assert!(
        call_and_check_changed(&mut state, 6, "layout.setSpec", json!({ "sheet_id": "l-1", "title": "Renamed Layout" })),
        "CB-1670: layout.setSpec title change must emit resources/list_changed"
    );
}
