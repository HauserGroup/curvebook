//! End-to-end compatibility test for retired live wire parameter aliases vs persisted v1 migrations.
//!
//! Verifies that the exact same deprecated spellings—including both a command-level alias
//! (`sheet.rename` with `id`/`new_title`) and an analysis-kind-dependent alias
//! (`stats.run` with `kind: "pvalue_stack"` and `"alpha": 0.01`, which maps to canonical
//! `"threshold"` only for `pvalue_stack`)—are:
//! 1. Rejected with typed errors on live CLI, MCP, and `--control` wire execution.
//! 2. Accepted and normalized to identical canonical persisted state via `ops.journal` v1 replay
//!    (with raw CRC32 verification before migration) and `curvebook.batch.v1` manifest execution.

use std::fs;

use curvebook_doc::AnalysisKind;
use curvebook_engine::{ErrorCode, Session};
use curvebook_format::{BATCH_SCHEMA_V1, JournalBackend, MemoryJournalBackend, compute_record_crc32, open_project_file};
use curvebook_mcp::{McpServerState, call_tool};
use curvebook_ui_egui::UiApp;
use serde_json::{Value, json};

use super::common::{CliHarness, TempDir};

type TestResult = Result<(), String>;

#[test]
fn deprecated_spellings_fail_on_live_wires_but_migrate_cleanly_in_journal_v1_and_batch_v1() -> TestResult {
    let work = TempDir::new("cb_wire_alias_retirement")?;
    let wd = CliHarness::path_str(work.path())?;

    let deprecated_rename = json!({ "id": "pvals", "new_title": "Migrated P-Values" });
    let deprecated_pvalue_stack = json!({
        "sheet_id": "pstack1",
        "source_sheet_id": "pvals",
        "kind": "pvalue_stack",
        "method": "bh",
        "alpha": 0.01
    });

    // Seed a canonical baseline project for live CLI tests.
    let csv_path = work.path().join("pvals.csv");
    fs::write(&csv_path, "P\n0.001\n0.02\n0.04\n0.25\n").map_err(|e| e.to_string())?;
    let (seed_ok, _) = CliHarness::run_checked_json(&[
        "sheet.createData",
        "--sheet-id",
        "pvals",
        "--kind",
        "column",
        "--rows",
        "4",
        "--cols",
        "1",
        "--workdir",
        wd,
        "--out",
        "seed.curvebook",
        "--json",
    ])?;
    assert_eq!(seed_ok["ok"], json!(true));

    // 1a. Live CLI direct flags: retired `--id` / `--new-title` fail with typed `usage_error`.
    let cli_direct_err =
        CliHarness::run(&["sheet.rename", "--workdir", wd, "--in", "seed.curvebook", "--id", "pvals", "--new-title", "Migrated P-Values", "--json"])?;
    assert_eq!(cli_direct_err.status.code(), Some(2), "retired CLI flags must fail with usage exit code 2");
    let cli_direct_json: Value = serde_json::from_slice(&cli_direct_err.stdout).map_err(|e| e.to_string())?;
    assert_eq!(cli_direct_json["error"]["code"], json!("bad_input"), "got: {cli_direct_json}");
    assert!(cli_direct_json["error"]["message"].as_str().is_some_and(|m| m.contains("unknown flag `--id`")), "got: {cli_direct_json}");

    // 1b. Live CLI `run <script>` JSONL: both command-level and analysis-kind-dependent retired
    // spellings fail with typed `bad_input`.
    for (idx, (cmd_id, params)) in
        [("sheet.rename", deprecated_rename.clone()), ("stats.run", deprecated_pvalue_stack.clone())].into_iter().enumerate()
    {
        let script_path = work.path().join(format!("live_{idx}.jsonl"));
        let line = json!({ "cmd": cmd_id, "params": params }).to_string();
        fs::write(&script_path, format!("{line}\n")).map_err(|e| e.to_string())?;
        let out = CliHarness::run(&["run", CliHarness::path_str(&script_path)?, "--in", "seed.curvebook", "--workdir", wd, "--json"])?;
        assert_ne!(out.status.code(), Some(0), "live CLI run must reject retired spelling for `{cmd_id}`");
        let payload: Value = serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())?;
        assert_eq!(payload["error"]["code"], json!("bad_input"), "cmd={cmd_id}: {payload}");
    }

    // 1c. Live MCP `command_run`: both retired spellings fail with typed `bad_input`.
    let mut mcp = McpServerState::new();
    let mcp_seed = call_tool(
        &mut mcp,
        "command_batch",
        json!({
            "atomic": true,
            "commands": [
                { "command_id": "sheet.createData", "params": { "sheet_id": "pvals", "kind": "column", "rows": 4, "cols": 1, "auto_graph": false } },
                { "command_id": "table.paste", "params": { "sheet_id": "pvals", "text": "0.001\n0.02\n0.04\n0.25" } }
            ]
        }),
    )
    .map_err(|e| e.to_string())?;
    assert!(!mcp_seed.is_error);

    for (cmd_id, params) in [("sheet.rename", deprecated_rename.clone()), ("stats.run", deprecated_pvalue_stack.clone())] {
        let res = call_tool(&mut mcp, "command_run", json!({ "command_id": cmd_id, "params": params })).map_err(|e| e.to_string())?;
        assert!(res.is_error, "live MCP must reject retired spelling for `{cmd_id}`");
        let sc = res.structured_content.as_ref().ok_or("missing MCP structuredContent")?;
        assert_eq!(sc["code"], json!("bad_input"), "MCP cmd={cmd_id}: {sc}");
    }

    // 1d. Live `--control` wire execution (`UiApp::execute_control_command`): both fail with `ErrorCode::BadInput`.
    let mut app = UiApp::new();
    let _ = app
        .execute_control_command("sheet.createData", json!({ "sheet_id": "pvals", "kind": "column", "rows": 4, "cols": 1, "auto_graph": false }))
        .map_err(|e| e.to_string())?;
    let _ =
        app.execute_control_command("table.paste", json!({ "sheet_id": "pvals", "text": "0.001\n0.02\n0.04\n0.25" })).map_err(|e| e.to_string())?;

    for (cmd_id, params) in [("sheet.rename", deprecated_rename.clone()), ("stats.run", deprecated_pvalue_stack.clone())] {
        let err = app.execute_control_command(cmd_id, params).expect_err("live --control must reject retired spelling");
        assert_eq!(err.code, ErrorCode::BadInput, "control cmd={cmd_id}: {err}");
    }

    // 2. Persisted `ops.journal` v1 replay: exact same deprecated spellings migrate cleanly
    //    to canonical persisted state (with zero recovery warnings).
    let v1_commands = [
        json!({ "command_id": "sheet.createData", "params": { "id": "pvals", "archetype": "column", "rows": 4, "cols": 1, "autoGraph": false } }),
        json!({ "command_id": "table.paste", "params": { "sheetId": "pvals", "tsv": "0.001\n0.02\n0.04\n0.25" } }),
        json!({ "command_id": "sheet.rename", "params": deprecated_rename.clone() }),
        json!({ "command_id": "stats.run", "params": deprecated_pvalue_stack.clone() }),
    ];
    let mut backend = MemoryJournalBackend::new();
    for (idx, cmd) in v1_commands.iter().enumerate() {
        let seq = (idx + 1) as u64;
        let line = json!({
            "format_version": 1,
            "seq": seq,
            "crc32": compute_record_crc32(seq, cmd).map_err(|e| e.to_string())?,
            "command_json": cmd
        })
        .to_string();
        backend.append_journal_line(&line).map_err(|e| e.to_string())?;
    }

    let (recovered_session, _journal, report) =
        Session::open_with_recovery(backend, "wire-alias-compat", 10_000, 1_000).map_err(|e| format!("v1 journal recovery failed: {e}"))?;
    assert!(report.warnings.is_empty(), "unexpected recovery warnings: {:?}", report.warnings);
    assert_eq!(report.recovered_commands.len(), 4);
    assert_eq!(
        report.recovered_commands[2],
        json!({ "command_id": "sheet.rename", "params": { "sheet_id": "pvals", "title": "Migrated P-Values" } })
    );
    assert_eq!(report.recovered_commands[3]["params"]["threshold"], json!(0.01));
    assert!(report.recovered_commands[3]["params"].get("alpha").is_none());

    let recovered_doc = recovered_session.document();
    assert_eq!(recovered_doc.data_sheets[0].title, "Migrated P-Values");
    let journal_result = recovered_doc.result_sheets.iter().find(|r| r.id.as_str() == "pstack1").ok_or("missing replayed pstack1 result sheet")?;
    match &journal_result.analysis.kind {
        AnalysisKind::PValueStack(spec) => {
            assert!((spec.threshold - 0.01).abs() < 1e-12, "expected canonical threshold 0.01, got {}", spec.threshold);
        }
        other => return Err(format!("expected PValueStack analysis, got {other:?}")),
    }

    // 2b. Journal checksum-before-migration: tampering the deprecated `"alpha"` field in a v1
    //     record must fail raw CRC32 verification before any v1 -> v2 upgrade runs.
    let mut tampered_backend = MemoryJournalBackend::new();
    let orig_crc = compute_record_crc32(1, &v1_commands[3]).map_err(|e| e.to_string())?;
    let mut tampered_cmd = v1_commands[3].clone();
    tampered_cmd["params"]["alpha"] = json!(0.05);
    let tampered_line = json!({
        "format_version": 1,
        "seq": 1,
        "crc32": orig_crc,
        "command_json": tampered_cmd
    })
    .to_string();
    tampered_backend.append_journal_line(&tampered_line).map_err(|e| e.to_string())?;
    let crc_err =
        Session::open_with_recovery(tampered_backend, "tampered-v1", 10_000, 1_000).expect_err("tampered v1 record must fail CRC before migration");
    assert!(
        crc_err.to_string().to_ascii_lowercase().contains("crc") || crc_err.to_string().contains("checksum"),
        "expected CRC/checksum failure, got: {crc_err}"
    );

    // 3. Persisted `curvebook.batch.v1` manifest execution: exact same deprecated spellings
    //    normalize cleanly and persist the identical canonical document state.
    let batch_path = work.path().join("legacy_compat_batch.json");
    let batch_out_path = work.path().join("batch_compat_out.curvebook");
    let batch_manifest = json!({
        "schema": BATCH_SCHEMA_V1,
        "inputs": [{ "csv": "pvals.csv", "sheetId": "pvals", "tableKind": "column" }],
        "commands": [
            { "command": "sheet.rename", "params": deprecated_rename },
            { "method": "stats.run", "params": deprecated_pvalue_stack },
            { "cmd": "project.save", "params": { "path": "batch_compat_out.curvebook" } }
        ],
        "exports": []
    });
    fs::write(&batch_path, serde_json::to_string_pretty(&batch_manifest).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;

    let (batch_json, batch_stderr) = CliHarness::run_checked_json(&["batch", CliHarness::path_str(&batch_path)?, "--workdir", wd, "--json"])?;
    assert_eq!(batch_json["ok"], json!(true));
    assert_eq!(batch_json["commands_executed"], json!(3));
    assert!(batch_stderr.contains("warning:"), "batch manifest normalization should warn on stderr: {batch_stderr}");

    let batch_doc = open_project_file(&batch_out_path).map_err(|e| format!("failed to load batch output archive: {e}"))?;
    assert_eq!(batch_doc.data_sheets[0].title, "Migrated P-Values");
    let batch_result = batch_doc.result_sheets.iter().find(|r| r.id.as_str() == "pstack1").ok_or("missing batch pstack1 result sheet")?;
    match &batch_result.analysis.kind {
        AnalysisKind::PValueStack(spec) => {
            assert!((spec.threshold - 0.01).abs() < 1e-12, "expected canonical threshold 0.01, got {}", spec.threshold);
        }
        other => return Err(format!("expected PValueStack analysis in batch output, got {other:?}")),
    }

    Ok(())
}
