//! End-to-end `curvebook-cli mcp` stdio JSON-RPC surface, headless workflows,
//! progressive toolsets, workdir confinement, and session-reset save safety.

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
    CliHarness, McpChild, TempDir, TempWorkdir, assert_approx, assert_structured_error_shape, decode_base64, read_result_json, result_scalar_f64,
    result_tab, tab_cell_f64,
};

#[test]
fn r73_stdio_initialize_ping_ndjson_and_content_length() -> Result<(), String> {
    let mut child = McpChild::spawn(&["mcp"])?;
    let init = child.initialize()?;
    assert_eq!(
        (
            &init["serverInfo"]["name"],
            &init["capabilities"]["tools"]["listChanged"],
            &init["capabilities"]["resources"]["listChanged"],
            &init["capabilities"]["prompts"]["listChanged"]
        ),
        (&json!("curvebook"), &json!(true), &json!(true), &json!(false))
    );
    let instr = init["instructions"].as_str().ok_or("missing initialize instructions")?;
    assert!(
        instr.contains("inspect_project") && instr.contains("create_project") && instr.contains("list_toolsets") && instr.contains("enable_toolset")
    );
    assert_eq!(child.request("ping", json!({}))?["result"], json!({}));
    assert_eq!(child.request_ndjson("ping", json!({}))?["result"], json!({}));
    Ok(())
}

#[test]
fn r73_stdio_progressive_toolsets_and_list_changed_notification() -> Result<(), String> {
    let mut child = McpChild::spawn(&["mcp"])?;
    child.initialize()?;

    let initial_tools = child.request("tools/list", json!({}))?["result"]["tools"].as_array().cloned().ok_or("tools/list missing array")?;
    let initial_names: Vec<&str> = initial_tools.iter().filter_map(|t| t["name"].as_str()).collect();
    for core in [
        "create_project",
        "inspect_project",
        "audit_project",
        "open_file",
        "save_file",
        "export_file",
        "render_preview",
        "run_command",
        "run_command_batch",
        "list_commands",
        "list_toolsets",
        "enable_toolset",
    ] {
        assert!(initial_names.contains(&core), "missing `{core}`");
    }
    assert!(!initial_names.iter().any(|n| n.starts_with("stats_") || n.starts_with("ui_")));

    let toolsets = child.call_tool_payload("list_toolsets", json!({}))?;
    let ts_arr = toolsets["toolsets"].as_array().ok_or("list_toolsets missing array")?;
    let groups = ["project", "edit", "sheet", "table", "info", "analysis", "graph", "layout", "export"];
    for group in groups {
        assert!(ts_arr.iter().any(|t| t["group"] == json!(group)), "missing `{group}`");
        let en = child.call_tool_payload("enable_toolset", json!({ "group": group, "enabled": true }))?;
        assert_eq!((&en["changed"], &en["enabled"]), (&json!(true), &json!(true)));
        assert_eq!(child.read_message()?["method"], json!("notifications/tools/list_changed"));
    }
    assert_eq!(toolsets["gui_toolset"]["group"], json!("gui"));

    let expanded = child.request("tools/list", json!({}))?["result"]["tools"].as_array().cloned().ok_or("expanded tools/list missing")?;
    let exp_names: Vec<&str> = expanded.iter().filter_map(|t| t["name"].as_str()).collect();
    for expected in ["sheet_create_data", "stats_run", "stats_pvalue_stack", "fit_run", "graph_create", "layout_create"] {
        assert!(exp_names.contains(&expected), "missing `{expected}`");
    }
    assert!(expanded.iter().all(|t| t["inputSchema"]["type"] == json!("object") && t["annotations"].is_object()));

    let created = child.call_tool_payload("sheet_create_data", json!({ "sheet_id": "ts-col", "kind": "Column", "rows": 4, "cols": 2 }))?;
    assert_eq!(created["payload"]["sheet_id"], json!("ts-col"));

    child.call_tool_payload("enable_toolset", json!({ "group": "analysis", "enabled": false }))?;
    assert_eq!(child.read_message()?["method"], json!("notifications/tools/list_changed"));
    let after_dis = child.request("tools/list", json!({}))?["result"]["tools"].as_array().cloned().ok_or("tools/list")?;
    assert!(!after_dis.iter().any(|t| t["name"] == json!("stats_run")));

    child.call_tool_payload("enable_toolset", json!({ "group": "gui", "enabled": true }))?;
    assert_structured_error_shape(&child.call_tool_err("ui_inspect", json!({ "scope": "all" }))?, "conflict", "unattached ui_inspect")
}

#[test]
fn r73_stdio_resources_and_prompts_complete_surface() -> Result<(), String> {
    let wd = TempWorkdir::new("r73_res_prompts")?;
    let mut child = McpChild::spawn(&["mcp", "--workdir", &wd.path_str()])?;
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
    let uris: Vec<&str> = res_list["result"]["resources"].as_array().ok_or("resources")?.iter().filter_map(|r| r["uri"].as_str()).collect();
    for expected in ["sheet://res-col", "sheet://res-anova", "result://res-anova", "sheet://res-graph", "sheet://res-layout"] {
        assert!(uris.contains(&expected), "missing `{expected}` in {uris:?}");
    }

    let sheet_text =
        child.request("resources/read", json!({ "uri": "sheet://res-col" }))?["result"]["contents"][0]["text"].as_str().ok_or("text")?.to_owned();
    assert!(sheet_text.contains("Ctrl") && sheet_text.contains("27"));

    let rs_json = read_result_json(&mut child, "res-anova")?;
    assert!(rs_json["id"] == json!("res-anova") && result_scalar_f64(&rs_json, "P value")? < 0.001);

    for (uri, code) in [("http://bad/uri", -32602), ("result://nonexistent-rs", -32002)] {
        assert_eq!(child.request("resources/read", json!({ "uri": uri }))?["error"]["code"], json!(code), "{uri}");
    }

    let plist = child.request("prompts/list", json!({}))?;
    let pnames: Vec<&str> = plist["result"]["prompts"].as_array().ok_or("prompts")?.iter().filter_map(|p| p["name"].as_str()).collect();
    for expected in ["dose_response_curve_fit", "choose_two_group_test", "publication_figure_checklist"] {
        assert!(pnames.contains(&expected), "missing `{expected}`");
    }

    for (name, args, needles) in [
        ("dose_response_curve_fit", json!({ "sheet_id": "xy-1", "response_type": "antagonist" }), &["xy-1", "log_inhibitor_vs_response_4pl"][..]),
        ("choose_two_group_test", json!({ "sheet_id": "res-col", "paired": "true", "parametric": "false" }), &["Wilcoxon"]),
        ("publication_figure_checklist", json!({ "graph_sheet_id": "res-graph", "target_format": "pdf" }), &["res-graph", "PDF"]),
    ] {
        let resp = child.request("prompts/get", json!({ "name": name, "arguments": args }))?;
        let txt = resp["result"]["messages"][0]["content"]["text"].as_str().ok_or("missing prompt text")?;
        for needle in needles {
            assert!(txt.contains(needle), "{name} missing `{needle}`: {txt}");
        }
    }
    for (name, args) in [("unknown_prompt", json!({})), ("choose_two_group_test", json!({ "paired": 123 }))] {
        assert_eq!(child.request("prompts/get", json!({ "name": name, "arguments": args }))?["error"]["code"], json!(-32602));
    }
    Ok(())
}

#[test]
fn r73_stdio_headless_workflows_command_run_batch_save_reopen_export() -> Result<(), String> {
    let wd = TempWorkdir::new("r73_headless_wf")?;
    let wd_str = wd.path_str();
    let mut child = McpChild::spawn(&["mcp", "--workdir", &wd_str])?;
    child.initialize()?;

    child.call_tool_payload(
        "command_run",
        json!({ "command_id": "sheet.createData", "params": { "sheet_id": "base-col", "kind": "Column", "rows": 3, "cols": 2 } }),
    )?;
    let atomic_err = child.call_tool_err("command_batch", json!({
        "atomic": true,
        "commands": [{ "command_id": "sheet.createData", "params": { "sheet_id": "transient-sheet", "kind": "Column", "rows": 2, "cols": 2 } }, { "command_id": "stats.run", "params": { "source_sheet_id": "missing-sheet-xyz", "kind": "one_way_anova" } }]
    }))?;
    assert_structured_error_shape(&atomic_err, "not_found", "atomic batch rollback")?;
    assert!(
        !child.call_tool_payload("doc_inspect", json!({}))?["data_sheets"]
            .as_array()
            .is_some_and(|arr| arr.iter().any(|s| s["id"] == json!("transient-sheet")))
    );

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

    let non_atomic = child.call_tool_err("command_batch", json!({
        "atomic": false,
        "commands": [{ "command_id": "sheet.createData", "params": { "sheet_id": "kept-non-atomic", "kind": "Column", "rows": 2, "cols": 2 } }, { "command_id": "stats.run", "params": { "source_sheet_id": "nonexistent-na", "kind": "one_way_anova" } }]
    }))?;
    assert_eq!((&non_atomic["atomic"], &non_atomic["completed"]), (&json!(false), &json!(1)));
    assert_eq!(child.call_tool_payload("doc_inspect", json!({ "sheet_id": "kept-non-atomic" }))?["id"], json!("kept-non-atomic"));

    for (path, fmt) in [("headless.curvebook", None), ("headless.curvebook.d", Some("curvebook.d")), ("headless.cbtemplate", Some("cbtemplate"))] {
        let mut args = json!({ "path": path });
        if let Some(f) = fmt {
            args["format"] = json!(f);
        }
        child.call_tool_payload("save_file", args)?;
    }

    let mut reopened = McpChild::spawn(&["mcp", "--workdir", &wd_str])?;
    reopened.initialize()?;
    reopened.call_tool_payload("open_file", json!({ "path": "headless.curvebook" }))?;

    let rs_4pl = read_result_json(&mut reopened, "rs-4pl")?;
    assert_approx(tab_cell_f64(result_tab(&rs_4pl, "nonlinear_parameters")?, "LogIC50", "Best-fit value")?, -6.0, 0.15, "reopened 4PL LogIC50")?;
    assert!(result_scalar_f64(&read_result_json(&mut reopened, "rs-tg")?, "PValue")? < 0.01);
    assert!((result_scalar_f64(&read_result_json(&mut reopened, "rs-pstack")?, "TotalDiscoveries")? - 2.0).abs() <= 1e-9);

    for args in [
        json!({ "format": "svg", "sheet_id": "g-4pl", "path": "exports/fig.svg" }),
        json!({ "format": "pdf", "sheet_id": "lay-main", "path": "exports/fig.pdf" }),
        json!({ "format": "png", "sheet_id": "g-4pl", "dpi": 144, "width_px": 640, "height_px": 420, "path": "exports/fig.png" }),
        json!({ "format": "tiff", "sheet_id": "g-4pl", "dpi": 144, "width_px": 320, "height_px": 240, "path": "exports/fig.tiff" }),
        json!({ "format": "csv", "sheet_id": "rs-4pl", "tab_id": "nonlinear_parameters", "path": "exports/params.csv" }),
        json!({ "format": "csv", "sheet_id": "rs-pstack", "tidy": true, "path": "exports/pstack_tidy.csv" }),
        json!({ "format": "json", "sheet_id": "rs-4pl", "pretty": true, "path": "exports/rs4pl.json" }),
    ] {
        reopened.call_tool_payload("export", args)?;
    }

    validate_svg_structure(&fs::read_to_string(wd.child("exports/fig.svg")).map_err(|e| e.to_string())?).map_err(|e| format!("invalid svg: {e}"))?;
    let pdf_bytes = fs::read(wd.child("exports/fig.pdf")).map_err(|e| e.to_string())?;
    assert!(pdf_bytes.starts_with(b"%PDF-1.7") && pdf_bytes.windows(5).any(|w| w == b"%%EOF"));
    assert!(fs::read(wd.child("exports/fig.png")).map_err(|e| e.to_string())?.starts_with(b"\x89PNG\r\n\x1a\n"));
    let tiff_bytes = fs::read(wd.child("exports/fig.tiff")).map_err(|e| e.to_string())?;
    assert!(tiff_bytes.starts_with(b"II*\0") || tiff_bytes.starts_with(b"MM\0*"));
    assert!(fs::read_to_string(wd.child("exports/params.csv")).map_err(|e| e.to_string())?.contains("LogIC50"));

    let preview = reopened.call_tool_ok("render_preview", json!({ "sheet_id": "g-4pl", "width_px": 320, "height_px": 240 }))?;
    let img_b64 = preview["content"]
        .as_array()
        .and_then(|arr| arr.iter().find(|b| b["type"] == json!("image")))
        .and_then(|b| b["data"].as_str())
        .ok_or("missing PNG")?;
    assert!(decode_base64(img_b64)?.starts_with(b"\x89PNG\r\n\x1a\n"));

    fs::write(wd.child("sample.csv"), "A,B\n1,2\n3,4\n").map_err(|e| e.to_string())?;
    fs::write(wd.child("sample.tsv"), "A\tB\n5\t6\n7\t8\n").map_err(|e| e.to_string())?;
    fs::write(wd.child("assay.pzfx"), r#"<PrismFile><Title>Headless Enzyme Assay</Title><TableSequence><Table ID="tbl1" TableType="XY"><Title>Velocity</Title><XColumn><Title>X</Title><Subcolumn><d>1</d><d>5</d><d>10</d></Subcolumn></XColumn><YColumn><Title>Y</Title><Subcolumn><d>4.2</d><d>14.1</d><d>21.3</d></Subcolumn></YColumn></Table></TableSequence></PrismFile>"#).map_err(|e| e.to_string())?;
    let mut zw = ZipWriter::new();
    zw.add_file(
        "manifest.json",
        br#"{"title":"Headless External Archive","sheets":[{"id":"dose","title":"Dose","kind":"xy","csv_path":"tables/dose.csv"}]}"#.to_vec(),
    )
    .map_err(|e| e.to_string())?;
    zw.add_file("tables/dose.csv", b"Dose,Response\n-8,5\n-6,50\n-4,95\n".to_vec()).map_err(|e| e.to_string())?;
    fs::write(wd.child("bundle.prism"), zw.finish().map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;

    for (path, fmt) in [
        ("headless.curvebook.d", None),
        ("headless.cbtemplate", None),
        ("assay.pzfx", Some("pzfx")),
        ("bundle.prism", Some("prism")),
        ("sample.csv", None),
    ] {
        let res = reopened.call_tool_payload("open_file", json!({ "path": path }))?;
        if let Some(f) = fmt {
            assert_eq!(res["format"], json!(f));
        }
    }
    reopened.call_tool_payload("open_file", json!({ "path": "sample.tsv", "append": true, "sheet_id": "appended-tsv" }))?;
    let doc_final = reopened.call_tool_payload("doc_inspect", json!({ "sheet_id": "appended-tsv", "include_cells": true }))?;
    assert_eq!((&doc_final["id"], &doc_final["rows"]), (&json!("appended-tsv"), &json!(2)));
    Ok(())
}

#[test]
fn r73_stdio_workdir_guard_and_structured_errors() -> Result<(), String> {
    let wd = TempWorkdir::new("r73_wd_guard")?;
    let outside = TempWorkdir::new("r73_wd_outside")?;
    let outside_file = outside.child("secret.curvebook");
    fs::write(&outside_file, b"not-a-project").map_err(|e| e.to_string())?;
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside_file, wd.child("sym-escape.curvebook")).map_err(|e| e.to_string())?;

    let mut headless = McpChild::spawn(&["mcp", "--workdir", &wd.path_str()])?;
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
        assert_structured_error_shape(&headless.call_tool_err(tool, args)?, "path_escape", tool)?;
    }
    #[cfg(unix)]
    assert_structured_error_shape(&headless.call_tool_err("open_file", json!({ "path": "sym-escape.curvebook" }))?, "path_escape", "symlink escape")?;

    let escape_csv = outside.child("external_link.csv");
    fs::write(&escape_csv, "A,B\n1,2\n").map_err(|e| e.to_string())?;
    let mut link_builder = Session::from_document(ProjectDocument::new("Linked").map_err(|e| e.to_string())?);
    link_builder
        .execute("sheet.createData", json!({ "sheet_id": "linked-ds", "title": "Linked", "kind": "Column", "rows": 2, "cols": 1 }))
        .map_err(|e| e.to_string())?;
    let mut link_doc = link_builder.document().clone();
    link_doc.data_sheet_mut(&SheetId::new("linked-ds")).ok_or("missing linked-ds")?.linked_regions.push(LinkedDataRegion {
        id: String::from("link-1"),
        spec: ImportLinkSpec {
            source: LinkSource::ExternalDelimitedFile {
                path: escape_csv.to_string_lossy().into_owned(),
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
    save_project_file(&wd.child("with_external_link.curvebook"), &link_doc).map_err(|e| e.to_string())?;

    headless.call_tool_payload("open_file", json!({ "path": "with_external_link.curvebook" }))?;
    assert_structured_error_shape(
        &headless.call_tool_err("command_run", json!({ "command_id": "project.recalculate", "params": { "include_external_links": true } }))?,
        "path_escape",
        "external link escape",
    )
}

struct StdioMcp {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: u64,
}

impl StdioMcp {
    fn spawn(workdir: &Path) -> Result<Self, String> {
        let mut child = Command::new(CliHarness::bin())
            .args(["mcp", "--workdir"])
            .arg(workdir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|err| format!("spawn mcp: {err}"))?;
        let stdin = child.stdin.take().ok_or("missing stdin")?;
        let stdout = BufReader::new(child.stdout.take().ok_or("missing stdout")?);
        let mut client = Self { child, stdin, stdout, next_id: 1 };
        client.request(
            "initialize",
            json!({ "protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": { "name": "r17-4-e2e-test", "version": "1.0" } }),
        )?;
        client.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized", "params": {} }))?;
        Ok(client)
    }

    fn send(&mut self, msg: &Value) -> Result<(), String> {
        let body = serde_json::to_vec(msg).map_err(|e| e.to_string())?;
        write!(self.stdin, "Content-Length: {}\r\n\r\n", body.len()).map_err(|e| e.to_string())?;
        self.stdin.write_all(&body).and_then(|()| self.stdin.flush()).map_err(|e| e.to_string())
    }

    fn read_frame(&mut self) -> Result<(usize, Value), String> {
        let mut content_len: Option<usize> = None;
        loop {
            let mut line = String::new();
            if self.stdout.read_line(&mut line).map_err(|e| e.to_string())? == 0 {
                return Err(String::from("unexpected EOF"));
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
        self.stdout.read_exact(&mut buf).map_err(|e| e.to_string())?;
        Ok((buf.len(), serde_json::from_slice(&buf).map_err(|e| e.to_string())?))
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
        Ok((bytes, res.get("structuredContent").cloned().ok_or_else(|| format!("missing structuredContent on `{name}`"))?))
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
    let messy_csv = dir.child("elisa.csv");
    fs::write(&messy_csv, "Dose_nM;Ctrl_1;Ctrl_2;Drug_1;Drug_2;\n0.1;101.2;99.1;100.4;98.8;\n1.0;98.5;ND;83.2;81.9;\n10.0;100.1;99.4;49.8;9999.0;\n100.0;99.6;;19.1;18.4;\n").map_err(|e| e.to_string())?;

    let mut mcp = StdioMcp::spawn(dir.path())?;
    let (ts_bytes, ts_json) = mcp.call_ok("list_toolsets", json!({ "include_tools": false }))?;
    assert!(ts_bytes <= 4096 && ts_json["total_engine_commands"].as_u64().unwrap_or(0) >= 100);
    let (cl_bytes, _) = mcp.call_ok("command_list", json!({ "filter": "fit", "include_ui": false }))?;
    assert!(cl_bytes <= 4096);
    assert!(mcp.call_ok("command_list", json!({ "command_id": "fit.run" }))?.1.pointer("/commands/0/input_schema/properties/method").is_some());

    let (_, opened) = mcp.call_ok("open_file", json!({ "path": messy_csv.display().to_string(), "target_kind": "xy", "subcolumn_mode": "replicates:2", "delimiter": ";", "sheet_id": "elisa-1" }))?;
    assert!(!opened["warnings"].as_array().is_none_or(Vec::is_empty));
    assert!(
        mcp.call_err(
            "command_run",
            json!({ "command_id": "table.excludeCellsWithReason", "params": { "sheet_id": "elisa-1", "row": 2, "col": 1, "subcol": 1 } })
        )?["remediation"]
            .as_str()
            .unwrap_or("")
            .contains("list_commands")
    );
    mcp.call_ok("command_run", json!({ "command_id": "table.excludeCellsWithReason", "params": { "sheet_id": "elisa-1", "coords": [{ "row": 2, "col": 1, "subcol": 1 }], "reason_tag": "pipetting_spike" } }))?;
    mcp.call_ok("command_run", json!({ "command_id": "sheet.rename", "params": { "sheet_id": "elisa-1", "title": "Clean ELISA" } }))?;

    assert!(
        mcp.call_err(
            "command_run",
            json!({ "command_id": "stats.run", "params": { "sheet_id": "st-1", "source_sheet_id": "elisa-1", "kind": "anova_one_way" } })
        )?["remediation"]
            .as_str()
            .unwrap_or("")
            .contains("one_way_anova")
    );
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
    assert_eq!(
        mcp.call_ok("doc_inspect", json!({ "sheet_id": "anova-1", "include_cells": true, "tab_id": "welch-anova" }))?.1["tabs"]
            .as_array()
            .map(Vec::len),
        Some(1)
    );

    mcp.call_ok("command_run", json!({ "command_id": "sheet.createData", "params": { "sheet_id": "dr-xy", "title": "IC50 Curve", "kind": "xy", "rows": 8, "cols": 1, "replicates": 3, "auto_family": true, "graph_sheet_id": "dr-graph" } }))?;
    let xs = [-9.0_f64, -8.5, -8.0, -7.5, -7.0, -6.5, -6.0, -5.0];
    mcp.call_ok("command_run", json!({ "command_id": "table.setXCells", "params": { "sheet_id": "dr-xy", "values": xs } }))?;
    let mut dr_edits = Vec::new();
    for (r, x) in xs.iter().enumerate() {
        let y = 5.0 + 95.0 / (1.0 + 10.0_f64.powf(x - (-7.0)));
        for s in 0..3 {
            dr_edits.push(json!({ "row": r, "col": 0, "subcol": s, "value": if r == 5 && s == 1 { 195.0 } else { y + ((s as f64) - 1.0) * 1.2 } }));
        }
    }
    mcp.call_ok("command_run", json!({ "command_id": "table.setCells", "params": { "sheet_id": "dr-xy", "edits": dr_edits } }))?;
    mcp.call_ok("command_run", json!({ "command_id": "fit.run", "params": { "sheet_id": "dr-fit", "source_sheet_id": "dr-xy", "equation_id": "log_inhibitor_vs_response_4pl", "method": "rout", "identify_unstable_parameters": true } }))?;
    let log_ic50 = mcp.call_ok("doc_inspect", json!({ "sheet_id": "dr-fit", "include_cells": true, "tab_id": "nonlinear_parameters" }))?.1["scalars"]
        .as_array()
        .ok_or("scalars")?
        .iter()
        .find(|s| s["key"] == json!("LogIC50"))
        .and_then(|s| s["value"].as_f64())
        .ok_or("LogIC50")?;
    assert!((log_ic50 - (-7.0)).abs() <= 0.1);

    let (res_full_bytes, _) = mcp.request("resources/read", json!({ "uri": "result://dr-fit" }))?;
    let (res_trim_bytes, res_trim_resp) = mcp.request("resources/read", json!({ "uri": "result://dr-fit?include_curves=false" }))?;
    assert!(res_trim_bytes * 2 < res_full_bytes);
    let trim_val: Value = serde_json::from_str(res_trim_resp["result"]["contents"][0]["text"].as_str().ok_or("text")?).map_err(|e| e.to_string())?;
    assert_eq!(trim_val["fitted_curves"][0]["points_omitted"], json!(true));

    mcp.call_ok(
        "command_run",
        json!({ "command_id": "graph.setRegressionOverlay", "params": { "sheet_id": "dr-graph", "result_sheet_id": "dr-fit", "all_series": true } }),
    )?;
    mcp.call_ok("command_run", json!({ "command_id": "graph.preflightCheck", "params": { "sheet_id": "dr-graph" } }))?;
    let (gmeta_bytes, gmeta) = mcp.call_ok("doc_inspect", json!({ "sheet_id": "dr-graph", "include_cells": false }))?;
    assert!(gmeta.get("spec").is_none() && gmeta_bytes <= 2048);
    let (_, preview_resp) = mcp.request(
        "tools/call",
        json!({ "name": "render_preview", "arguments": { "sheet_id": "dr-graph", "width_px": 320, "height_px": 240, "dpi": 144 } }),
    )?;
    assert_eq!((&preview_resp["result"]["isError"], &preview_resp["result"]["content"][0]["mimeType"]), (&json!(false), &json!("image/png")));
    for (fmt, ext, magic) in [("svg", "svg", b"<svg".as_slice()), ("pdf", "pdf", b"%PDF".as_slice()), ("png", "png", b"\x89PNG".as_slice())] {
        let out = dir.child(&format!("figure.{ext}"));
        let mut params = json!({ "sheet_id": "dr-graph", "format": fmt, "output_path": out.display().to_string() });
        if fmt == "png" {
            params["dpi"] = json!(300);
        }
        mcp.call_ok("export", params)?;
        assert!(fs::read(&out).map_err(|e| e.to_string())?.windows(magic.len()).any(|w| w == magic));
    }
    Ok(())
}

#[test]
fn r1_s12_03_mcp_cli_subprocess_save_without_path_after_project_new_preserves_file() -> Result<(), String> {
    let dir = TempDir::new("mcp-save-guard")?;
    let path_a = dir.child("A.curvebook");

    let mut doc = ProjectDocument::new("Sentinel Archive").map_err(|e| e.to_string())?;
    let mut ds = DataSheet::new(
        "d1",
        "A Data",
        TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 1).map_err(|e| e.to_string())?),
    )
    .map_err(|e| e.to_string())?;
    ds.set_cell(CellCoord::new(0, 0, 0), Cell::number(77.0)).map_err(|e| e.to_string())?;
    doc.add_data_sheet(ds).map_err(|e| e.to_string())?;
    save_project_file(&path_a, &doc).map_err(|e| e.to_string())?;
    let original_bytes = fs::read(&path_a).map_err(|e| e.to_string())?;

    let mut mcp = McpChild::spawn_piped(&["mcp", "--workdir", &dir.path_str()])?;
    mcp.initialize()?;
    mcp.call_tool_payload("open_file", json!({ "path": "A.curvebook" }))?;
    mcp.call_tool_payload("command_run", json!({ "command_id": "project.new", "params": { "title": "Fresh Untitled" } }))?;
    let save_err = mcp.call_tool_envelope(99, "save_file", json!({}))?;
    assert_eq!(save_err["error"]["code"], json!(-32602));
    assert_eq!(fs::read(&path_a).map_err(|e| e.to_string())?, original_bytes);
    Ok(())
}
