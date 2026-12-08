use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

use curvebook_doc::{
    CellCoord, ImportFilterSpec, ImportLinkSpec, ImportPlacementSpec, LinkSource, LinkedDataRegion, ProjectDocument, SheetCellRange, SheetId,
};
use curvebook_engine::Session;
use curvebook_format::save_project_file;
use serde_json::{Value, json};

use super::common::{CliCase, CliExpect, CliHarness, McpChild, TempDirPair, run_cli_cases};

fn save_project_with_external_link(archive_path: &Path, link_target: &str) {
    let mut session = Session::from_document(ProjectDocument::new("Stored Link").expect("doc"));
    session.execute("sheet.createData", json!({ "sheet_id": "d1", "title": "Data 1", "kind": "Column", "rows": 2, "cols": 1 })).expect("sheet");
    session.execute("table.setCells", json!({ "sheet_id": "d1", "edits": [{ "row": 0, "col": 0, "value": 12.0 }] })).expect("seed");
    let mut doc = session.document().clone();
    doc.data_sheet_mut(&SheetId::new("d1")).expect("d1").linked_regions.push(LinkedDataRegion {
        id: String::from("link-ext"),
        spec: ImportLinkSpec {
            source: LinkSource::ExternalDelimitedFile { path: link_target.to_owned(), delimiter: ',', decimal_separator: '.' },
            filter: ImportFilterSpec::default(),
            placement: ImportPlacementSpec::default(),
        },
        target_range: SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(0, 0, 0)),
        provenance_summary: String::from("external link"),
        owned_cells: None,
    });
    save_project_file(archive_path, &doc).expect("save project archive");
}

#[test]
fn r1_s12_01_batch_run_and_direct_workdir_reject_stored_external_link_escapes() {
    let dirs = TempDirPair::new("r1-s12-01");
    let secret_csv = dirs.outside.join("secret.csv");
    fs::write(&secret_csv, "999.0,secret_token_r1_s12\n").expect("write outside secret");
    fs::write(dirs.workdir.join("inside_data.csv"), "77.5\n").expect("write inside csv");

    let linked_abs = dirs.workdir.join("linked_abs.curvebook");
    let linked_rel = dirs.workdir.join("linked_rel.curvebook");
    save_project_with_external_link(&linked_abs, &secret_csv.display().to_string());
    save_project_with_external_link(&linked_rel, "../outside/secret.csv");
    let mut attack_archives = vec![("abs", &linked_abs), ("rel", &linked_rel)];

    #[cfg(unix)]
    let linked_sym = {
        std::os::unix::fs::symlink(&secret_csv, dirs.workdir.join("sym_secret.csv")).expect("symlink outside");
        let p = dirs.workdir.join("linked_sym.curvebook");
        save_project_with_external_link(&p, "sym_secret.csv");
        p
    };
    #[cfg(unix)]
    attack_archives.push(("sym", &linked_sym));

    let wd_str = dirs.workdir.display().to_string();

    for (label, archive) in &attack_archives {
        let out_csv = dirs.workdir.join(format!("out_{label}.csv"));
        let manifest_path = dirs.workdir.join(format!("manifest_{label}.json"));
        let archive_name = archive.file_name().expect("filename").to_string_lossy().into_owned();
        let manifest = json!({
            "schema": "curvebook.batch.v1",
            "project": archive_name,
            "commands": [{ "cmd": "project.recalculate", "params": { "include_external_links": true } }],
            "exports": [{ "format": "csv", "sheet": "d1", "out": format!("out_{label}.csv") }]
        });
        fs::write(&manifest_path, serde_json::to_vec_pretty(&manifest).expect("json")).expect("write manifest");

        let m_str = manifest_path.display().to_string();
        let out = CliHarness::run(&["batch", &m_str, "--workdir", &wd_str, "--json"]).expect("run batch");
        assert_eq!(out.status.code(), Some(2), "batch ({label})");
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(stdout.contains("path_escape") && !stdout.contains("secret_token_r1_s12"), "batch ({label}): {stdout}");
        assert!(!out_csv.exists());
    }

    let run_script = dirs.workdir.join("script.jsonl");
    fs::write(
        &run_script,
        format!(
            "{}\n{}\n",
            json!({ "cmd": "project.open", "params": { "path": "linked_abs.curvebook" } }),
            json!({ "cmd": "project.recalculate", "params": { "include_external_links": true } })
        ),
    )
    .expect("write run script");
    let run_str = run_script.display().to_string();

    save_project_with_external_link(&dirs.workdir.join("linked_ok.curvebook"), "inside_data.csv");
    let manifest_ok_path = dirs.workdir.join("manifest_ok.json");
    fs::write(
        &manifest_ok_path,
        serde_json::to_vec_pretty(&json!({
            "schema": "curvebook.batch.v1",
            "project": "linked_ok.curvebook",
            "commands": [{
                "cmd": "project.recalculate",
                "params": { "include_external_links": true, "authorized_external_paths": ["inside_data.csv"] }
            }],
            "exports": [{ "format": "csv", "sheet": "d1", "out": "out_ok.csv" }]
        }))
        .expect("json"),
    )
    .expect("write ok manifest");
    let ok_str = manifest_ok_path.display().to_string();

    run_cli_cases(&[
        CliCase {
            label: "run_escape",
            args: &["run", &run_str, "--workdir", &wd_str, "--json"],
            stdin: None,
            expect: CliExpect::JsonError { exit: 2, code: "path_escape", category: "policy" },
            stdout_contains: &[],
            stderr_contains: &[],
        },
        CliCase {
            label: "direct_recalc_escape",
            args: &["project.recalculate", "--in", "linked_rel.curvebook", "--workdir", &wd_str, "--json", "--include_external_links", "true"],
            stdin: None,
            expect: CliExpect::JsonError { exit: 2, code: "path_escape", category: "policy" },
            stdout_contains: &[],
            stderr_contains: &[],
        },
        CliCase {
            label: "inside_batch",
            args: &["batch", &ok_str, "--workdir", &wd_str, "--json"],
            stdin: None,
            expect: CliExpect::Ok,
            stdout_contains: &[],
            stderr_contains: &[],
        },
    ])
    .expect("workdir escape and inside cases");
    assert!(fs::read_to_string(dirs.workdir.join("out_ok.csv")).expect("read ok export").contains("77.5"));

    for key in ["dir", "directory", "destination_path", "unpacked_dir", "output_path"] {
        let script = dirs.workdir.join(format!("escape_{key}.json"));
        let mut params = serde_json::Map::new();
        params.insert(key.to_owned(), json!("../outside.target"));
        fs::write(&script, serde_json::to_vec(&json!([{ "cmd": "project.save", "params": serde_json::Value::Object(params) }])).expect("json"))
            .expect("write");
        let s_str = script.display().to_string();
        run_cli_cases(&[CliCase {
            label: key,
            args: &["run", &s_str, "--workdir", &wd_str, "--json"],
            stdin: None,
            expect: CliExpect::ExitCode(2),
            stdout_contains: &[],
            stderr_contains: &[],
        }])
        .expect("extra path key escape");
    }
}

#[test]
fn r1_x1_04_mcp_workdir_enforces_containment_across_all_surfaces() -> Result<(), Box<dyn std::error::Error>> {
    let dirs = TempDirPair::new("r1-x1-04");
    let outside_csv = dirs.outside.join("secret.csv");
    fs::write(&outside_csv, "X,Y\n1,999\n")?;
    let inside_csv = dirs.workdir.join("inside.csv");
    fs::write(&inside_csv, "X,Y\n1,25\n2,50\n")?;
    save_project_with_external_link(&dirs.workdir.join("linked_escape.curvebook"), &outside_csv.display().to_string());

    let missing_wd = dirs.root.join("no-such-dir").display().to_string();
    let inside_str = inside_csv.display().to_string();
    run_cli_cases(&[
        CliCase {
            label: "help",
            args: &["--help"],
            stdin: None,
            expect: CliExpect::Ok,
            stdout_contains: &["mcp [--control-port <port>] [--workdir <dir>]"],
            stderr_contains: &[],
        },
        CliCase {
            label: "missing_wd",
            args: &["mcp", "--workdir", &missing_wd],
            stdin: None,
            expect: CliExpect::ExitCode(2),
            stdout_contains: &[],
            stderr_contains: &[],
        },
        CliCase {
            label: "file_wd",
            args: &["mcp", "--workdir", &inside_str],
            stdin: None,
            expect: CliExpect::ExitCode(2),
            stdout_contains: &[],
            stderr_contains: &[],
        },
    ])?;

    let wd_str = dirs.workdir.display().to_string();
    let mut mcp = McpChild::spawn_piped(&["mcp", "--workdir", &wd_str])?;
    let init = mcp.request_with_id(
        1,
        "initialize",
        json!({ "protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": { "name": "x1-04-test", "version": "0.1.0" } }),
    )?;
    assert!(init.get("error").is_none());
    mcp.send_notification("notifications/initialized", json!({}))?;

    let mut id = 2;
    let mut call_check = |tool: &str, args: Value, expect_err: bool, expected_code: Option<&str>| -> Result<(), Box<dyn std::error::Error>> {
        let resp = mcp.call_tool_envelope(id, tool, args)?;
        id += 1;
        assert_eq!(resp["result"]["isError"], json!(expect_err), "{tool}: {resp}");
        if let Some(code) = expected_code {
            assert_eq!(resp["result"]["structuredContent"]["code"], json!(code));
        }
        Ok(())
    };

    call_check("open_file", json!({ "path": "../outside/secret.csv" }), true, Some("path_escape"))?;
    call_check("open_file", json!({ "path": outside_csv.display().to_string() }), true, Some("path_escape"))?;
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&outside_csv, dirs.workdir.join("sym_outside.csv"))?;
        call_check("open_file", json!({ "path": "sym_outside.csv" }), true, Some("path_escape"))?;
    }
    call_check("open_file", json!({ "path": "linked_escape.curvebook" }), false, None)?;
    call_check(
        "command_run",
        json!({ "command_id": "project.recalculate", "params": { "include_external_links": true } }),
        true,
        Some("path_escape"),
    )?;
    call_check(
        "command_run",
        json!({ "command_id": "project.save", "params": { "path": "../outside/escape.curvebook" } }),
        true,
        Some("path_escape"),
    )?;
    assert!(!dirs.outside.join("escape.curvebook").exists());

    call_check("open_file", json!({ "path": "inside.csv" }), false, None)?;
    call_check("export", json!({ "format": "csv", "output_path": "nested/out.csv" }), false, None)?;
    call_check("save_file", json!({ "path": "nested/saved.curvebook" }), false, None)?;
    assert!(dirs.workdir.join("nested/out.csv").exists() && dirs.workdir.join("nested/saved.curvebook").exists());

    mcp.finish()?;
    Ok(())
}

#[test]
fn audit_23_cli_mcp_rejects_combining_control_port_with_workdir() -> Result<(), Box<dyn std::error::Error>> {
    let dirs = TempDirPair::new("audit23-cli-exclusive");
    let wd_str = dirs.workdir.display().to_string();
    run_cli_cases(&[
        CliCase {
            label: "port_then_wd",
            args: &["mcp", "--control-port", "49154", "--workdir", &wd_str],
            stdin: None,
            expect: CliExpect::ExitCode(2),
            stdout_contains: &[],
            stderr_contains: &["--control-port", "--workdir"],
        },
        CliCase {
            label: "wd_then_port",
            args: &["mcp", "--workdir", &wd_str, "--control-port=49154"],
            stdin: None,
            expect: CliExpect::ExitCode(2),
            stdout_contains: &[],
            stderr_contains: &["--control-port", "--workdir"],
        },
    ])?;

    let env_out = Command::new(CliHarness::bin())
        .args(["mcp", "--workdir", &wd_str, "--json"])
        .env("CURVEBOOK_CONTROL_PORT", "49154")
        .stdin(Stdio::null())
        .output()?;
    assert_eq!(env_out.status.code(), Some(2));
    let env_stdout = String::from_utf8_lossy(&env_out.stdout);
    assert!(env_stdout.contains("--control-port") && env_stdout.contains("--workdir"), "{env_stdout}");
    Ok(())
}

#[test]
fn relative_external_link_binds_origin_across_working_directories() -> Result<(), Box<dyn std::error::Error>> {
    let dirs = TempDirPair::new("rel-link-cwd");
    let dir1 = dirs.workdir.join("dir1");
    let dir2 = dirs.workdir.join("dir2");
    fs::create_dir_all(&dir1)?;
    fs::create_dir_all(&dir2)?;
    fs::write(dir1.join("readings.csv"), "10\n20\n30\n")?;
    fs::write(dir2.join("readings.csv"), "90\n900\n9000\n")?;

    let archive = dir1.join("study.curvebook");
    let create_script = dir1.join("create.jsonl");
    fs::write(
        &create_script,
        format!(
            "{}\n{}\n{}\n{}\n",
            json!({ "command": "sheet.createData", "params": { "sheet_id": "d1", "kind": "column", "cols": 1, "rows": 3 } }),
            json!({ "command": "table.importCsv", "params": { "sheet_id": "d1", "path": "readings.csv", "has_header": false, "replace": false, "link": true } }),
            json!({ "command": "analysis.run", "params": { "sheet_id": "res1", "source_sheet_id": "d1", "kind": "descriptive_stats" } }),
            json!({ "command": "project.save", "params": { "path": archive.to_string_lossy() } }),
        ),
    )?;
    let out1 = Command::new(CliHarness::bin()).current_dir(&dir1).args(["run", "create.jsonl", "--json"]).output()?;
    assert!(out1.status.success(), "dir1 run failed: {}", String::from_utf8_lossy(&out1.stderr));

    // Reopen from dir2 (which has a conflicting readings.csv) and recalculate: must still read dir1/readings.csv.
    let reopen_script = dir2.join("reopen.jsonl");
    fs::write(
        &reopen_script,
        format!(
            "{}\n{}\n{}\n",
            json!({ "command": "project.open", "params": { "path": archive.to_string_lossy() } }),
            json!({ "command": "project.recalculate", "params": { "include_external_links": true } }),
            json!({ "command": "analysis.exportJson", "params": { "sheet_id": "res1" } }),
        ),
    )?;
    let out2 = Command::new(CliHarness::bin()).current_dir(&dir2).args(["run", "reopen.jsonl", "--json"]).output()?;
    assert!(out2.status.success(), "dir2 run failed: {}", String::from_utf8_lossy(&out2.stderr));
    let parsed: Value = serde_json::from_slice(&out2.stdout)?;
    let results = parsed["results"].as_array().ok_or("missing results")?;
    let exported = results.last().ok_or("missing export")?;
    let res_json: Value = serde_json::from_str(exported["result"]["json"].as_str().ok_or_else(|| format!("missing json in {exported}"))?)?;
    let mean = res_json["scalars"]
        .as_array()
        .and_then(|arr| arr.iter().find(|s| s["key"] == "Mean").and_then(|s| s["value"].as_f64()))
        .or_else(|| res_json["scalars"]["Mean"].as_f64())
        .ok_or_else(|| format!("missing Mean in exported result: {res_json}"))?;
    assert!((mean - 20.0).abs() < 1e-9, "expected dir1 mean 20.0, got {mean} (payload: {res_json})");
    Ok(())
}

#[test]
fn run_and_batch_stdin_and_source_workdir_containment() -> Result<(), Box<dyn std::error::Error>> {
    let dirs = TempDirPair::new("source-workdir-stdin");
    let outside_script = dirs.outside.join("outside.ndjson");
    fs::write(&outside_script, format!("{}\n", json!({ "cmd": "project.save", "params": { "path": "leaked.curvebook" } })))?;
    let outside_manifest = dirs.outside.join("outside_manifest.json");
    fs::write(
        &outside_manifest,
        serde_json::to_vec_pretty(&json!({
            "schema": "curvebook.batch.v1",
            "commands": [{ "cmd": "project.inspect" }],
            "exports": []
        }))?,
    )?;

    let wd_str = dirs.workdir.display().to_string();
    let out_script_str = outside_script.display().to_string();
    let out_manifest_str = outside_manifest.display().to_string();
    let stdin_script = format!("{}\n", json!({ "cmd": "project.inspect" }));
    let stdin_manifest = serde_json::to_string(&json!({
        "schema": "curvebook.batch.v1",
        "commands": [{ "cmd": "project.inspect" }],
        "exports": []
    }))?;

    run_cli_cases(&[
        CliCase {
            label: "run_outside_abs",
            args: &["run", &out_script_str, "--workdir", &wd_str, "--json"],
            stdin: None,
            expect: CliExpect::JsonError { exit: 2, code: "path_escape", category: "policy" },
            stdout_contains: &[],
            stderr_contains: &[],
        },
        CliCase {
            label: "batch_outside_abs",
            args: &["batch", &out_manifest_str, "--workdir", &wd_str, "--json"],
            stdin: None,
            expect: CliExpect::JsonError { exit: 2, code: "path_escape", category: "policy" },
            stdout_contains: &[],
            stderr_contains: &[],
        },
        CliCase {
            label: "run_stdin_under_workdir",
            args: &["run", "-", "--workdir", &wd_str, "--json"],
            stdin: Some(stdin_script.as_bytes()),
            expect: CliExpect::Ok,
            stdout_contains: &["\"commands_executed\": 1"],
            stderr_contains: &[],
        },
        CliCase {
            label: "batch_stdin_under_workdir",
            args: &["batch", "-", "--workdir", &wd_str, "--json"],
            stdin: Some(stdin_manifest.as_bytes()),
            expect: CliExpect::Ok,
            stdout_contains: &["\"commands_executed\": 1"],
            stderr_contains: &[],
        },
    ])?;
    assert!(!dirs.workdir.join("leaked.curvebook").exists());
    Ok(())
}
