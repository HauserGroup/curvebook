//! Integration tests for CLI v2 exit codes, structured `--json` errors, `commands`,
//! direct `<command-id>` schema-typed dispatch, `mcp --control-port` validation,
//! and a live stdio JSON-RPC smoke test against the compiled `curvebook-cli` binary.

use serde_json::{Value, json};

use super::common::{
    CliCase, CliExpect, CliHarness, TempDir, TestResult, frame_content_length, parse_content_length_frames, run_cli_cases, run_json,
};

#[test]
fn exit_codes_and_json_structured_errors_work_end_to_end() -> TestResult {
    let work = TempDir::new("cb_cli_v2_err")?;
    let wd_str = CliHarness::path_str(work.path())?;
    let missing_file = work.path().join("does-not-exist.curvebook");
    let missing_str = CliHarness::path_str(&missing_file)?;

    run_cli_cases(&[
        CliCase { label: "version", args: &["--version"], stdin: None, expect: CliExpect::Ok, stdout_contains: &[], stderr_contains: &[] },
        CliCase {
            label: "info_missing_json",
            args: &["info", missing_str, "--json"],
            stdin: None,
            expect: CliExpect::JsonError { exit: 1, code: "io_error", category: "io" },
            stdout_contains: &[],
            stderr_contains: &[],
        },
        CliCase {
            label: "info_missing_plain",
            args: &["info", missing_str],
            stdin: None,
            expect: CliExpect::ExitCode(1),
            stdout_contains: &[],
            stderr_contains: &["curvebook-cli:"],
        },
        CliCase {
            label: "engine_not_found",
            args: &["sheet.delete", "--sheet-id", "no_such_sheet", "--json"],
            stdin: None,
            expect: CliExpect::JsonError { exit: 1, code: "not_found", category: "state" },
            stdout_contains: &["no_such_sheet"],
            stderr_contains: &[],
        },
        CliCase {
            label: "usage_json",
            args: &["no-such-command", "--json"],
            stdin: None,
            expect: CliExpect::JsonError { exit: 2, code: "bad_input", category: "input" },
            stdout_contains: &[],
            stderr_contains: &[],
        },
        CliCase {
            label: "usage_plain",
            args: &["no-such-command"],
            stdin: None,
            expect: CliExpect::ExitCode(2),
            stdout_contains: &[],
            stderr_contains: &["usage error:"],
        },
        CliCase {
            label: "workdir_escape",
            args: &["sheet.createData", "--sheet-id", "d1", "--workdir", wd_str, "--out", "../outside.curvebook", "--json"],
            stdin: None,
            expect: CliExpect::JsonError { exit: 2, code: "path_escape", category: "policy" },
            stdout_contains: &[],
            stderr_contains: &[],
        },
    ])?;

    let err1 = CliHarness::assert_json_error(&["info", missing_str, "--json"], 1, "io_error", "io")?;
    assert_eq!(err1["error"]["retryable"], json!(true));
    assert!(CliHarness::run(&["info", missing_str])?.stdout.is_empty());
    assert!(CliHarness::run(&["no-such-command"])?.stdout.is_empty());
    assert!(!work.path().join("../outside.curvebook").exists());
    Ok(())
}

#[test]
fn commands_discovery_lists_plain_grouped_and_json_metadata() -> TestResult {
    run_cli_cases(&[
        CliCase {
            label: "commands_plain",
            args: &["commands"],
            stdin: None,
            expect: CliExpect::Ok,
            stdout_contains: &["sheet.createData", "project.inspect"],
            stderr_contains: &[],
        },
        CliCase {
            label: "commands_bad_group",
            args: &["commands", "--group", "unknown_group", "--json"],
            stdin: None,
            expect: CliExpect::JsonError { exit: 2, code: "bad_input", category: "input" },
            stdout_contains: &[],
            stderr_contains: &[],
        },
    ])?;

    let all_json = run_json(&["commands", "--json"])?;
    assert_eq!(all_json["ok"], json!(true));
    let cmds = all_json["commands"].as_array().ok_or("commands must be an array")?;
    assert!(cmds.len() >= 90, "expected >= 90 commands, got {}", cmds.len());
    for entry in cmds.iter().take(10) {
        for key in ["group", "id", "label", "shortcut", "summary", "beginner"] {
            assert!(entry.get(key).and_then(Value::as_str).is_some(), "missing string `{key}`");
        }
        assert!(entry.get("effects").and_then(Value::as_array).is_some());
        assert!(entry.get("input_schema").and_then(Value::as_object).is_some());
    }

    let sheet_json = run_json(&["commands", "--group", "sheet", "--json"])?;
    assert_eq!(sheet_json["group"], json!("sheet"));
    let sheet_cmds = sheet_json["commands"].as_array().ok_or("sheet commands array")?;
    assert!(!sheet_cmds.is_empty() && sheet_cmds.iter().all(|c| c["group"] == json!("sheet")));
    Ok(())
}

#[test]
fn direct_command_execution_supports_schema_typed_flags_and_atomic_save() -> TestResult {
    let work = TempDir::new("cb_cli_v2_direct")?;
    let wd_str = CliHarness::path_str(work.path())?;

    let created = run_json(&[
        "sheet.createData",
        "--sheet-id",
        "dose_1",
        "--title",
        "Dose Response",
        "--kind",
        "XY",
        "--rows",
        "4",
        "--cols",
        "2",
        "--auto-graph",
        "--variables",
        "Concentration,Response",
        "--x-mode",
        "numbers",
        "--workdir",
        wd_str,
        "--out",
        "nested/study.curvebook",
        "--json",
    ])?;
    assert_eq!(
        (&created["ok"], &created["command_id"], &created["mutated"], &created["result"]["sheet_id"]),
        (&json!(true), &json!("sheet.createData"), &json!(true), &json!("dose_1"))
    );

    let saved_file = work.path().join("nested/study.curvebook");
    assert!(saved_file.is_file(), "direct command --out must persist archive atomically");

    let edited = run_json(&[
        "table.setCell",
        "--workdir",
        wd_str,
        "--in",
        "nested/study.curvebook",
        "--out",
        "nested/study.curvebook",
        "--sheet-id",
        "dose_1",
        "--row",
        "0",
        "--col",
        "0",
        "--value",
        "12.5",
        "--json",
    ])?;
    assert_eq!((&edited["ok"], &edited["mutated"]), (&json!(true), &json!(true)));

    let info = run_json(&["info", CliHarness::path_str(&saved_file)?, "--json"])?;
    assert_eq!((&info["tables"][0]["id"], info["graphs"].as_array().map(Vec::len)), (&json!("dose_1"), Some(1)));

    run_cli_cases(&[
        CliCase {
            label: "bad_int",
            args: &["sheet.createData", "--rows", "abc", "--json"],
            stdin: None,
            expect: CliExpect::JsonError { exit: 2, code: "bad_input", category: "input" },
            stdout_contains: &[],
            stderr_contains: &[],
        },
        CliCase {
            label: "bad_flag",
            args: &["sheet.createData", "--no-such-flag", "--json"],
            stdin: None,
            expect: CliExpect::JsonError { exit: 2, code: "bad_input", category: "input" },
            stdout_contains: &[],
            stderr_contains: &[],
        },
    ])?;

    let analysis_cmds = run_json(&["commands", "--group", "analysis", "--json"])?;
    assert!(analysis_cmds["commands"].as_array().is_some_and(|arr| arr.iter().any(|c| c["id"] == json!("stats.pvalueStack"))));

    let col_created = run_json(&[
        "sheet.createData",
        "--sheet-id",
        "pvals_1",
        "--title",
        "CLI P Stack",
        "--kind",
        "Column",
        "--rows",
        "3",
        "--cols",
        "1",
        "--workdir",
        wd_str,
        "--out",
        "nested/pstack.curvebook",
        "--json",
    ])?;
    assert_eq!(col_created["ok"], json!(true));
    for (row, p) in ["0.001", "0.02", "0.40"].iter().enumerate() {
        let row_s = row.to_string();
        run_json(&[
            "table.setCell",
            "--workdir",
            wd_str,
            "--in",
            "nested/pstack.curvebook",
            "--out",
            "nested/pstack.curvebook",
            "--sheet-id",
            "pvals_1",
            "--row",
            &row_s,
            "--col",
            "0",
            "--value",
            p,
            "--json",
        ])?;
    }
    let pstack_res = run_json(&[
        "stats.pvalueStack",
        "--workdir",
        wd_str,
        "--in",
        "nested/pstack.curvebook",
        "--out",
        "nested/pstack.curvebook",
        "--sheet-id",
        "res_pstack",
        "--source-sheet-id",
        "pvals_1",
        "--method",
        "bonferroni",
        "--threshold",
        "0.05",
        "--json",
    ])?;
    assert_eq!(
        (
            &pstack_res["ok"],
            &pstack_res["result"]["scalars"]["TotalInputCount"]["value"],
            &pstack_res["result"]["scalars"]["TotalDiscoveries"]["value"]
        ),
        (&json!(true), &json!(3.0), &json!(1.0))
    );
    Ok(())
}

#[test]
fn mcp_control_port_and_token_flag_validation_reject_invalid_and_unexpected_args() -> TestResult {
    let work = TempDir::new("cb_cli_mcp_tok_file")?;
    let private_dir = work.path().join("private");
    let tok_file = private_dir.join("mcp.token");
    curvebook_platform::private_fs::write_private_secret_file(&tok_file, b"valid-mcp-token-01\n").map_err(|e| e.to_string())?;
    let tok_file_str = CliHarness::path_str(&tok_file)?;

    let mut cases: Vec<CliCase<'_>> = [
        &["mcp", "--control-port", "0"][..],
        &["mcp", "--control-port=0"][..],
        &["mcp", "--control-port", "65536"][..],
        &["mcp", "--control-port", "not-a-port"][..],
        &["mcp", "--control-port"][..],
        &["mcp", "--control-token", "secret-tok"][..],
        &["mcp", "--control-token=secret-tok"][..],
        &["mcp", "--control-token", ""][..],
        &["mcp", "--control-token="][..],
        &["mcp", "--control-token", "has space"][..],
        &["mcp", "--control-token"][..],
        &["mcp", "--control-token-file"][..],
        &["mcp", "--control-token-file="][..],
        &["mcp", "--control-token-file", "   "][..],
        &["mcp", "--gui-only"][..],
        &["mcp", "--unexpected-flag"][..],
        &["mcp", "extra-arg"][..],
    ]
    .into_iter()
    .map(|args| CliCase { label: "mcp_bad_arg", args, stdin: None, expect: CliExpect::ExitCode(2), stdout_contains: &[], stderr_contains: &[] })
    .collect();
    cases.extend([
        CliCase {
            label: "port_0_json",
            args: &["mcp", "--control-port", "0", "--json"],
            stdin: None,
            expect: CliExpect::JsonError { exit: 2, code: "bad_input", category: "input" },
            stdout_contains: &[],
            stderr_contains: &[],
        },
        CliCase {
            label: "forbidden_token_json",
            args: &["mcp", "--control-token", "secret-tok", "--json"],
            stdin: None,
            expect: CliExpect::JsonError { exit: 2, code: "bad_input", category: "input" },
            stdout_contains: &["--control-token-file"],
            stderr_contains: &[],
        },
        CliCase {
            label: "forbidden_token_eq_plain",
            args: &["mcp", "--control-token=secret-tok"],
            stdin: None,
            expect: CliExpect::ExitCode(2),
            stdout_contains: &[],
            stderr_contains: &["--control-token-file", "CURVEBOOK_CONTROL_TOKEN"],
        },
        CliCase {
            label: "help_mcp",
            args: &["--help"],
            stdin: None,
            expect: CliExpect::Ok,
            stdout_contains: &["mcp [--control-port <port>] [--workdir <dir>] [--control-token-file <path>]"],
            stderr_contains: &[],
        },
    ]);
    run_cli_cases(&cases)?;

    // Valid private 0600 `--control-token-file` starts MCP stdio cleanly.
    let init = frame_content_length(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"tok-file-smoke","version":"0.1.0"}}}"#,
    );
    let ok_out = CliHarness::run_with_stdin(&["mcp", "--control-token-file", tok_file_str], Some(&init))?;
    assert_eq!(ok_out.status.code(), Some(0), "stderr:\n{}", String::from_utf8_lossy(&ok_out.stderr));
    let responses = parse_content_length_frames(&ok_out.stdout)?;
    assert_eq!(responses.len(), 1);
    assert_eq!(responses[0]["id"], json!(1));

    // On Unix, `--control-token-file` must reject symlinks and group/world-readable (0644/0660) files.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let sym = private_dir.join("sym.token");
        std::os::unix::fs::symlink(&tok_file, &sym).map_err(|e| e.to_string())?;
        let sym_str = CliHarness::path_str(&sym)?;
        let perm_644 = private_dir.join("perm644.token");
        std::fs::write(&perm_644, "valid-mcp-token\n").map_err(|e| e.to_string())?;
        std::fs::set_permissions(&perm_644, std::fs::Permissions::from_mode(0o644)).map_err(|e| e.to_string())?;
        let perm_644_str = CliHarness::path_str(&perm_644)?;
        let perm_660 = private_dir.join("perm660.token");
        std::fs::write(&perm_660, "valid-mcp-token\n").map_err(|e| e.to_string())?;
        std::fs::set_permissions(&perm_660, std::fs::Permissions::from_mode(0o660)).map_err(|e| e.to_string())?;
        let perm_660_str = CliHarness::path_str(&perm_660)?;

        run_cli_cases(&[
            CliCase {
                label: "token_file_symlink",
                args: &["mcp", "--control-token-file", sym_str],
                stdin: None,
                expect: CliExpect::ExitCode(2),
                stdout_contains: &[],
                stderr_contains: &["symlink"],
            },
            CliCase {
                label: "token_file_0644",
                args: &["mcp", "--control-token-file", perm_644_str],
                stdin: None,
                expect: CliExpect::ExitCode(2),
                stdout_contains: &[],
                stderr_contains: &["0600"],
            },
            CliCase {
                label: "token_file_0660",
                args: &["mcp", "--control-token-file", perm_660_str],
                stdin: None,
                expect: CliExpect::ExitCode(2),
                stdout_contains: &[],
                stderr_contains: &["0600"],
            },
        ])?;
    }
    Ok(())
}

#[test]
fn live_mcp_stdio_recovers_after_oversized_content_length_request() -> TestResult {
    let mut script = Vec::new();
    script.extend(frame_content_length(
        r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"cli-drain","version":"0.1.0"}}}"#,
    ));
    let pad = "x".repeat(16 * 1024 * 1024 + 512);
    script.extend(frame_content_length(&format!(r#"{{"jsonrpc":"2.0","id":"huge-1","method":"ping","params":{{"blob":"{pad}"}}}}"#)));
    script.extend(frame_content_length(r#"{"jsonrpc":"2.0","id":2,"method":"ping","params":{}}"#));

    let out = CliHarness::run_with_stdin(&["mcp"], Some(&script))?;
    assert_eq!(out.status.code(), Some(0), "stderr:\n{}", String::from_utf8_lossy(&out.stderr));
    let responses = parse_content_length_frames(&out.stdout)?;
    assert_eq!(responses.len(), 3);
    // `ping` is answered on the reader-thread fast-path, so it may overtake the queued
    // `-32600` error from the oversized frame; verify all three responses by `id`.
    let resp_init = responses.iter().find(|r| r["id"] == json!(0)).ok_or("missing initialize response (id=0)")?;
    let resp_huge = responses.iter().find(|r| r["id"] == json!("huge-1")).ok_or("missing oversized frame error (id=huge-1)")?;
    let resp_ping = responses.iter().find(|r| r["id"] == json!(2)).ok_or("missing recovery ping response (id=2)")?;
    assert!(resp_init["result"].is_object(), "initialize should succeed: {resp_init}");
    assert_eq!(resp_huge["error"]["code"], json!(-32600));
    assert_eq!(resp_ping["result"], json!({}));
    Ok(())
}

#[test]
fn live_mcp_stdio_smoke_test_initialize_tools_prompts_resources_and_call() -> TestResult {
    let mut script = Vec::new();
    for msg in [
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"cli-smoke","version":"0.1.0"}}}"#,
        r#"{"jsonrpc":"2.0","method":"notifications/initialized","params":{}}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}"#,
        r#"{"jsonrpc":"2.0","id":3,"method":"prompts/list","params":{}}"#,
        r#"{"jsonrpc":"2.0","id":4,"method":"resources/list","params":{}}"#,
        r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"doc_inspect","arguments":{}}}"#,
    ] {
        script.extend(frame_content_length(msg));
    }

    let out = CliHarness::run_with_stdin(&["mcp"], Some(&script))?;
    assert_eq!(out.status.code(), Some(0), "stderr:\n{}", String::from_utf8_lossy(&out.stderr));
    let responses = parse_content_length_frames(&out.stdout)?;
    assert_eq!(responses.len(), 5);
    assert_eq!((&responses[0]["id"], &responses[0]["result"]["serverInfo"]["name"]), (&json!(1), &json!("curvebook")));
    assert_eq!(responses[1]["id"], json!(2));
    assert!(responses[1]["result"]["tools"].as_array().ok_or("tools")?.iter().any(|t| t["name"] == json!("inspect_project")));
    assert_eq!(responses[2]["id"], json!(3));
    assert!(!responses[2]["result"]["prompts"].as_array().ok_or("prompts")?.is_empty());
    assert_eq!(responses[3]["id"], json!(4));
    assert!(responses[3]["result"]["resources"].is_array());
    assert_eq!(responses[4]["id"], json!(5));
    assert!(responses[4].get("error").is_none() && responses[4]["result"]["isError"] != json!(true));
    Ok(())
}
