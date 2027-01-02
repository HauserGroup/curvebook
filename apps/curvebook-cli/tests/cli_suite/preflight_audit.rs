//! Integration tests for `curvebook-cli audit <file> [--format text|json|markdown]`.

use std::fs;

use curvebook_doc::{AnalysisKind, AnalysisSpec, ImportedSnapshotSpec, ProjectDocument, ResultSheet};
use curvebook_engine::Session;
use curvebook_format::save_project_bytes;
use serde_json::{Value, json};

use crate::common::{CliHarness, TempDir, TempDirPair, TestResult};

fn build_flagged_project_bytes() -> Result<Vec<u8>, String> {
    let mut s = Session::new();
    s.execute(
        "sheet.createData",
        json!({ "sheet_id": "col3", "title": "Three Groups", "kind": "column", "cols": 3, "rows": 5, "auto_graph": false }),
    )
    .map_err(|e| e.to_string())?;
    for (col, vals) in [(0, [10.0, 11.0, 9.5, 10.5, 10.2]), (1, [14.0, 15.0, 13.5, 14.5, 14.2]), (2, [20.0, 21.0, 19.5, 20.5, 20.2])] {
        for (row, val) in vals.into_iter().enumerate() {
            s.execute("table.setCell", json!({ "sheet_id": "col3", "row": row, "col": col, "value": val })).map_err(|e| e.to_string())?;
        }
    }
    // Undocumented exclusion -> AUDIT-11 + AUDIT-12.
    s.execute("table.excludeCells", json!({ "sheet_id": "col3", "cells": [{ "row": 4, "col": 2 }], "excluded": true })).map_err(|e| e.to_string())?;
    // Two distinct pairs -> AUDIT-04.
    s.execute("stats.run", json!({ "sheet_id": "t-01", "source_sheet_id": "col3", "kind": "welch_t", "selected_data_sets": [0, 1] }))
        .map_err(|e| e.to_string())?;
    s.execute("stats.run", json!({ "sheet_id": "t-02", "source_sheet_id": "col3", "kind": "welch_t", "selected_data_sets": [0, 2] }))
        .map_err(|e| e.to_string())?;

    let mut doc = s.document().clone();
    let imp_spec =
        AnalysisSpec::new("imp-snap", "col3", AnalysisKind::ImportedSnapshot(ImportedSnapshotSpec::default())).map_err(|e| e.to_string())?;
    let imp_res =
        ResultSheet::new_imported(imp_spec, "external_archive", "One-way ANOVA", "imported read-only snapshot").map_err(|e| e.to_string())?;
    doc.add_result_sheet(imp_res).map_err(|e| e.to_string())?;
    save_project_bytes(&doc).map_err(|e| e.to_string())
}

#[test]
fn cli_audit_formats_text_json_and_markdown_on_curvebook_file() -> TestResult {
    let dir = TempDir::new("cli-audit-formats")?;
    let proj_path = dir.child("study.curvebook");
    fs::write(&proj_path, build_flagged_project_bytes()?).map_err(|e| e.to_string())?;
    let path_str = CliHarness::path_str(&proj_path)?;

    // 1. JSON format.
    let out_json = CliHarness::run(&["audit", path_str, "--format", "json"])?;
    assert!(out_json.status.success(), "audit --format json failed: {}", String::from_utf8_lossy(&out_json.stderr));
    let parsed: Value = serde_json::from_slice(&out_json.stdout).map_err(|e| format!("parse json: {e}"))?;
    assert_eq!(parsed["format"], json!("curvebook"));
    assert_eq!(parsed["audited_result_sheets"], json!(2));
    assert_eq!(parsed["partial_sheets"].as_array().map(Vec::len), Some(1));
    assert_eq!(parsed["partial_sheets"][0]["status"], json!("partial"));
    let rule_ids: Vec<&str> = parsed["findings"].as_array().unwrap().iter().filter_map(|f| f["rule_id"].as_str()).collect();
    assert!(rule_ids.contains(&"AUDIT-04"), "missing AUDIT-04 in {rule_ids:?}");
    assert!(rule_ids.contains(&"AUDIT-11"), "missing AUDIT-11 in {rule_ids:?}");
    assert!(rule_ids.contains(&"AUDIT-12"), "missing AUDIT-12 in {rule_ids:?}");
    assert!(parsed["rules_checked"].as_array().is_some_and(|a| a.len() >= 14));

    // 2. Plain-text format.
    let out_text = CliHarness::run(&["audit", path_str, "--format", "text"])?;
    assert!(out_text.status.success(), "audit --format text failed: {}", String::from_utf8_lossy(&out_text.stderr));
    let text = String::from_utf8_lossy(&out_text.stdout);
    assert!(text.contains("AUDIT-04") && text.contains("AUDIT-11") && text.contains("[partial]"), "unexpected text:\n{text}");

    // 3. Markdown format.
    let out_md = CliHarness::run(&["audit", path_str, "--format", "markdown"])?;
    assert!(out_md.status.success(), "audit --format markdown failed: {}", String::from_utf8_lossy(&out_md.stderr));
    let md = String::from_utf8_lossy(&out_md.stdout);
    assert!(
        md.contains("# CurveBook Pre-Flight Audit Report") && md.contains("| `AUDIT-04` |") && md.contains("| `partial` |"),
        "unexpected md:\n{md}"
    );
    Ok(())
}

#[test]
fn cli_audit_supports_pzfx_prism_and_enforces_workdir() -> TestResult {
    let pair = TempDirPair::new("cli-audit-formats-workdir");
    let pzfx_path = pair.workdir.join("sample.pzfx");
    let pzfx_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<PrismFile PrismXMLVersion="5.00">
  <Table ID="Table0" TableType="OneWay">
    <Title>Imported Pzfx</Title>
    <YColumn Width="81" Decimals="1" Subcolumns="1">
      <Title>Control</Title>
      <Subcolumn><d>10</d><d Excluded="1">12</d><d>11</d></Subcolumn>
    </YColumn>
  </Table>
</PrismFile>"#;
    fs::write(&pzfx_path, pzfx_xml).map_err(|e| e.to_string())?;

    let wd_str = CliHarness::path_str(&pair.workdir)?;
    let out_pzfx = CliHarness::run(&["audit", "sample.pzfx", "--workdir", wd_str, "--format", "json"])?;
    assert!(out_pzfx.status.success(), "audit pzfx failed: {}", String::from_utf8_lossy(&out_pzfx.stderr));
    let pzfx_json: Value = serde_json::from_slice(&out_pzfx.stdout).map_err(|e| e.to_string())?;
    assert_eq!(pzfx_json["format"], json!("pzfx"));
    assert!(
        pzfx_json["findings"].as_array().unwrap().iter().any(|f| f["rule_id"] == json!("AUDIT-11")),
        "excluded cell in .pzfx without note should trigger AUDIT-11: {pzfx_json}"
    );

    // Export a `.prism` file and audit it read-only.
    let mut doc = ProjectDocument::new("Archive Audit Sample").map_err(|e| e.to_string())?;
    let ds = curvebook_doc::DataSheet::new(
        "d1",
        "Data 1",
        curvebook_doc::TableArchetype::Column(
            curvebook_doc::ColumnTable::new(curvebook_doc::ColumnDesignHint::default(), 2, 3).map_err(|e| e.to_string())?,
        ),
    )
    .map_err(|e| e.to_string())?;
    doc.add_data_sheet(ds).map_err(|e| e.to_string())?;
    let archive_bytes = curvebook_format::export_prism_bytes(&doc).map_err(|e| e.to_string())?.bytes;
    let archive_path = pair.workdir.join("sample.prism");
    fs::write(&archive_path, archive_bytes).map_err(|e| e.to_string())?;

    let out_archive = CliHarness::run(&["audit", "sample.prism", "--workdir", wd_str, "--format", "json"])?;
    assert!(out_archive.status.success(), "audit .prism failed: {}", String::from_utf8_lossy(&out_archive.stderr));
    let archive_json: Value = serde_json::from_slice(&out_archive.stdout).map_err(|e| e.to_string())?;
    assert_eq!(archive_json["format"], json!(curvebook_format::registry::DESC_PRISM.id));

    // Escape outside `--workdir` must fail with exit code 2.
    let outside_file = pair.outside.join("outside.curvebook");
    fs::write(&outside_file, build_flagged_project_bytes()?).map_err(|e| e.to_string())?;
    let escaped = CliHarness::run(&["audit", CliHarness::path_str(&outside_file)?, "--workdir", wd_str, "--format", "json"])?;
    assert_eq!(escaped.status.code(), Some(2), "outside path must be rejected with exit code 2");
    Ok(())
}

#[test]
fn cli_audit_sanitizes_terminal_escape_sequences_in_text_and_markdown() -> TestResult {
    let dir = TempDir::new("cli-audit-sanitize-esc")?;
    let mut s = Session::new();
    s.execute("project.new", json!({ "title": "Study \x1b[31mRED\x1b[0m \x1b]0;OSC-TITLE\x07" })).map_err(|e| e.to_string())?;
    s.execute(
        "sheet.createData",
        json!({ "sheet_id": "zvar", "title": "Sheet \x1b[2J\u{009b}31mCLEAR", "kind": "column", "cols": 2, "rows": 4, "auto_graph": false }),
    )
    .map_err(|e| e.to_string())?;
    s.execute("table.setGroupTitles", json!({ "sheet_id": "zvar", "titles": ["Ctrl\x1b[31mZERO", "Treated\x07"] })).map_err(|e| e.to_string())?;
    for (col, vals) in [(0, [5.0, 5.0, 5.0, 5.0]), (1, [10.0, 12.0, 14.0, 11.0])] {
        for (row, val) in vals.into_iter().enumerate() {
            s.execute("table.setCell", json!({ "sheet_id": "zvar", "row": row, "col": col, "value": val })).map_err(|e| e.to_string())?;
        }
    }
    s.execute("stats.run", json!({ "sheet_id": "t-esc", "source_sheet_id": "zvar", "kind": "welch_t", "title": "Result \x1b]2;EVIL\x07" }))
        .map_err(|e| e.to_string())?;

    let mut doc = s.document().clone();
    let imp_spec =
        AnalysisSpec::new("imp-esc", "zvar", AnalysisKind::ImportedSnapshot(ImportedSnapshotSpec::default())).map_err(|e| e.to_string())?;
    let imp_res =
        ResultSheet::new_imported(imp_spec, "external_archive", "ANOVA\x1b[1m", "reason \x1b]0;PWN\x07 \u{009b}2J").map_err(|e| e.to_string())?;
    doc.add_result_sheet(imp_res).map_err(|e| e.to_string())?;

    let proj_path = dir.child("escaped.curvebook");
    fs::write(&proj_path, save_project_bytes(&doc).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let path_str = CliHarness::path_str(&proj_path)?;

    for fmt in ["text", "markdown"] {
        let out = CliHarness::run(&["audit", path_str, "--format", fmt])?;
        assert!(out.status.success(), "audit --format {fmt} failed: {}", String::from_utf8_lossy(&out.stderr));
        let stdout = String::from_utf8(out.stdout).map_err(|e| format!("non-utf8 stdout ({fmt}): {e}"))?;
        assert!(stdout.contains("AUDIT-01"), "expected AUDIT-01 in {fmt} output:\n{stdout}");
        assert!(stdout.contains("partial"), "expected partial sheet in {fmt} output:\n{stdout}");
        for ch in stdout.chars() {
            assert!(!ch.is_control() || ch == '\n', "raw control/escape char {ch:?} (U+{:04X}) leaked into `{fmt}` output:\n{stdout}", ch as u32);
        }
        assert!(stdout.contains("\\u{1b}"), "expected escaped ESC marker in `{fmt}` output:\n{stdout}");
    }
    Ok(())
}

#[test]
fn cli_report_help_and_include_audit_end_to_end() -> TestResult {
    // 1. `--help` advertises `--include-audit` so CLI agents discover it immediately.
    let help = CliHarness::run_ok(&["report", "--help"], None)?;
    for flag in ["--include-audit", "--sheet", "--format", "--scope", "--figure", "--out", "--workdir", "--json"] {
        assert!(help.contains(flag), "`report --help` missing `{flag}`:\n{help}");
    }

    let pair = TempDirPair::new("cli-report-include-audit");
    let proj_path = pair.workdir.join("study.curvebook");
    fs::write(&proj_path, build_flagged_project_bytes()?).map_err(|e| e.to_string())?;
    let wd_str = CliHarness::path_str(&pair.workdir)?;

    // 2. Without `--include-audit`, report omits pre-flight audit notices.
    let base_out = CliHarness::run(&["report", "study.curvebook", "--sheet", "t-01", "--workdir", wd_str])?;
    assert!(base_out.status.success(), "report without audit failed: {}", String::from_utf8_lossy(&base_out.stderr));
    let base_md = String::from_utf8_lossy(&base_out.stdout);
    assert!(!base_md.contains("## Pre-flight Audit Notices"), "default report should omit audit section:\n{base_md}");

    // 3. With `--include-audit`, report bundles analysis summary + sheet-scoped audit findings in one call.
    let audit_out = CliHarness::run(&["report", "study.curvebook", "--sheet", "t-01", "--include-audit", "--workdir", wd_str])?;
    assert!(audit_out.status.success(), "report --include-audit failed: {}", String::from_utf8_lossy(&audit_out.stderr));
    let audit_md = String::from_utf8_lossy(&audit_out.stdout);
    assert!(audit_md.contains("# CurveBook Analysis Summary"), "missing summary heading:\n{audit_md}");
    assert!(audit_md.contains("## Pre-flight Audit Notices"), "missing audit section:\n{audit_md}");
    assert!(audit_md.contains("AUDIT-04"), "missing AUDIT-04 in report:\n{audit_md}");

    // 4. `--json` emits structured envelope with `include_audit: true` and inline `report`.
    let json_out = CliHarness::run(&["report", "study.curvebook", "--sheet", "t-01", "--include-audit", "--json", "--workdir", wd_str])?;
    assert!(json_out.status.success(), "report --include-audit --json failed: {}", String::from_utf8_lossy(&json_out.stderr));
    let parsed: Value = serde_json::from_slice(&json_out.stdout).map_err(|e| format!("parse json: {e}"))?;
    assert_eq!(parsed["ok"], json!(true));
    assert_eq!(parsed["command_id"], json!("result.generateReport"));
    assert_eq!(parsed["result"]["include_audit"], json!(true));
    assert!(parsed["result"]["report"].as_str().is_some_and(|r| r.contains("AUDIT-04")));

    // 5. Direct command parity (`result.generateReport --include-audit`).
    let direct_out = CliHarness::run(&[
        "result.generateReport",
        "--in",
        "study.curvebook",
        "--result-sheet-id",
        "t-01",
        "--include-audit",
        "--json",
        "--workdir",
        wd_str,
    ])?;
    assert!(direct_out.status.success(), "direct result.generateReport --include-audit failed: {}", String::from_utf8_lossy(&direct_out.stderr));
    let direct_json: Value = serde_json::from_slice(&direct_out.stdout).map_err(|e| format!("parse direct json: {e}"))?;
    assert_eq!(direct_json["result"]["include_audit"], json!(true));
    assert_eq!(direct_json["result"]["report"], parsed["result"]["report"]);

    // 6. `--workdir` escape is rejected with exit code 2.
    let outside_file = pair.outside.join("outside.curvebook");
    fs::write(&outside_file, build_flagged_project_bytes()?).map_err(|e| e.to_string())?;
    let escaped = CliHarness::run(&["report", CliHarness::path_str(&outside_file)?, "--include-audit", "--workdir", wd_str])?;
    assert_eq!(escaped.status.code(), Some(2), "outside path must fail with exit code 2");
    Ok(())
}
