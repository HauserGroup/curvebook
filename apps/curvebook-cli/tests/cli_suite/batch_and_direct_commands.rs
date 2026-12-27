//! Batch manifest execution, scripting contract, deprecated flag/caller warnings,
//! and direct CLI user-equation / analysis command workflows.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use curvebook_engine::{Caller, ErrorCode, Session};
use curvebook_format::schemas::batch_v1_schema;
use curvebook_mcp::{McpServerState, call_tool};
use curvebook_ui_egui::UiApp;
use serde_json::{Value, json};

use super::common::{CliCase, CliExpect, CliHarness, TempDir, run_cli_cases, run_json, run_json_checked};

type BoxResult = Result<(), Box<dyn std::error::Error>>;

fn repo_root() -> Result<PathBuf, Box<dyn std::error::Error>> {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    Ok(manifest_dir.parent().and_then(Path::parent).ok_or("failed to resolve workspace root")?.to_path_buf())
}

fn extract_first_json_code_block(markdown: &str) -> Result<&str, Box<dyn std::error::Error>> {
    let (_, rest) = markdown.split_once("```json\n").ok_or("missing ```json fenced block")?;
    Ok(rest.split_once("```").ok_or("unclosed ```json fenced block")?.0)
}

fn object_property_keys(schema_node: &Value) -> Result<BTreeSet<String>, Box<dyn std::error::Error>> {
    Ok(schema_node.get("properties").and_then(Value::as_object).ok_or("missing `properties`")?.keys().cloned().collect())
}

#[test]
fn r1_s12_10_scripting_guide_matches_cli_manifest_and_error_contract() -> BoxResult {
    let root = repo_root()?;
    let guide = fs::read_to_string(root.join("docs/implementation/scripting-and-automation.md"))?;
    let main_src = fs::read_to_string(root.join("apps/curvebook-cli/src/main.rs"))?;
    let error_src = fs::read_to_string(root.join("apps/curvebook-cli/src/error.rs"))?;
    let schema_disk: Value = serde_json::from_str(&fs::read_to_string(root.join("docs/schemas/batch-v1.schema.json"))?)?;
    assert_eq!(schema_disk, batch_v1_schema());

    for forbidden in [
        "PathOutsideWorkdir",
        "results_json",
        "results_csv",
        "\"mode\": \"replace_data\"",
        "\"kind\": \"pdf\"",
        "\"kind\": \"project\"",
        "`import`",
        "`analyze`",
        "`verify`",
    ] {
        assert!(!guide.contains(forbidden), "scripting-and-automation.md still contains `{forbidden}`");
    }
    for subcmd in ["run", "batch", "convert", "export", "info", "commands", "bench", "perf", "mcp"] {
        assert!(guide.contains(&format!("`{subcmd}`")) && main_src.contains(&format!("Some(\"{subcmd}\")")), "{subcmd}");
    }
    assert!(error_src.contains("PathEscape(String)") && !error_src.contains("PathOutsideWorkdir"));
    assert!(guide.contains("CliError::PathEscape") && guide.contains("CliError::Schema"));

    let example: Value = serde_json::from_str(extract_first_json_code_block(&guide)?)?;
    let root_obj = example.as_object().ok_or("guide example must be object")?;
    let root_allowed = object_property_keys(&schema_disk)?;
    assert!(root_obj.keys().all(|k| root_allowed.contains(k)));
    assert_eq!(example["schema"].as_str(), Some("curvebook.batch.v1"));
    assert!(!(root_obj.contains_key("template") && root_obj.contains_key("project")));

    for (field, def_name) in [("inputs", "BatchInput"), ("commands", "BatchCommand"), ("exports", "BatchExport")] {
        let allowed = object_property_keys(&schema_disk["$defs"][def_name])?;
        for item in example[field].as_array().ok_or("missing array")? {
            assert!(item.as_object().ok_or("must be object")?.keys().all(|k| allowed.contains(k)), "{field}: {item}");
        }
    }
    let format_enum: BTreeSet<String> = schema_disk["$defs"]["BatchExport"]["properties"]["format"]["enum"]
        .as_array()
        .ok_or("format enum")?
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    for exp in example["exports"].as_array().ok_or("exports")? {
        if let Some(fmt) = exp.get("format").and_then(Value::as_str) {
            assert!(format_enum.contains(fmt), "unexpected export format `{fmt}`");
        }
    }
    Ok(())
}

#[test]
fn r1_s12_10_documented_batch_manifest_executes_and_replaces_sheet_end_to_end() -> BoxResult {
    let dir = TempDir::new("e2e")?;
    let workdir_str = dir.path().to_str().ok_or("non-UTF-8 temp dir")?;

    let tpl_script = dir.child("setup_template.jsonl");
    let tpl_lines = [
        json!({ "cmd": "sheet.createData", "params": { "sheet_id": "dose_1", "title": "Dose Response", "kind": "xy", "rows": 4, "cols": 1, "auto_info": true, "info_sheet_id": "info_1" } }).to_string(),
        json!({ "cmd": "graph.create", "params": { "sheet_id": "g_1", "data_sheet_id": "dose_1", "title": "Response Graph" } }).to_string(),
        json!({ "cmd": "graph.initialize", "params": { "sheet_id": "g_1", "kind": "xy" } }).to_string(),
        json!({ "cmd": "layout.create", "params": { "sheet_id": "layout_1", "title": "Summary Layout" } }).to_string(),
        json!({ "cmd": "project.saveTemplate", "params": { "path": "assay-4pl.cbtemplate" } }).to_string(),
    ]
    .join("\n");
    fs::write(&tpl_script, format!("{tpl_lines}\n"))?;
    assert_eq!(run_json(&["run", tpl_script.to_str().ok_or("path")?, "--workdir", workdir_str, "--json"])?["ok"], json!(true));

    fs::create_dir_all(dir.child("plates"))?;
    fs::write(dir.child("plates/plate_01.csv"), "LogConc,Response\n-9.0,10.2\n-8.0,12.5\n-7.0,32.0\n-6.5,55.0\n-6.0,78.0\n-5.0,96.5\n-4.0,99.1\n")?;

    let manifest_path = dir.child("manifest.json");
    let manifest = json!({
        "schema": "curvebook.batch.v1",
        "template": "assay-4pl.cbtemplate",
        "inputs": [{ "sheet": "Dose Response", "csv": "plates/plate_01.csv", "kind": "xy" }],
        "commands": [
            { "cmd": "info.setConstant", "params": { "name": "PlateID", "value": "P01" } },
            { "cmd": "fit.run", "params": { "source_sheet_id": "dose_1", "sheet_id": "fit_1", "title": "4PL Fit", "equation_id": "log_agonist_vs_response_4pl" } }
        ],
        "exports": [
            { "format": "json", "sheet": "4PL Fit", "out": "out/plate_01_fit.json" },
            { "format": "csv", "sheet": "4PL Fit", "out": "out/plate_01_params.csv", "tab_index": 0 },
            { "format": "pdf", "sheet": "Summary Layout", "out": "out/plate_01_figure.pdf" },
            { "format": "curvebook", "out": "out/plate_01.curvebook" }
        ]
    });
    fs::write(&manifest_path, serde_json::to_vec_pretty(&manifest)?)?;

    let batch_res = run_json(&["batch", manifest_path.to_str().ok_or("path")?, "--workdir", workdir_str, "--json"])?;
    assert_eq!((&batch_res["ok"], &batch_res["inputs_loaded"], &batch_res["exports_written"]), (&json!(true), &json!(1), &json!(4)));

    let fit_json: Value = serde_json::from_slice(&fs::read(dir.child("out/plate_01_fit.json"))?)?;
    assert!(fit_json.is_object() && !fs::read_to_string(dir.child("out/plate_01_params.csv"))?.trim().is_empty());
    assert!(fs::read(dir.child("out/plate_01_figure.pdf"))?.starts_with(b"%PDF-"));

    let out_project = dir.child("out/plate_01.curvebook");
    let out_project_str = out_project.to_str().ok_or("path")?;
    let info_res = run_json(&["info", out_project_str, "--json"])?;
    assert_eq!((&info_res["counts"]["tables"], &info_res["tables"][0]["rows"]), (&json!(1), &json!(7)));

    let exported_svg = dir.child("out/graph_via_export.svg");
    let export_res = run_json(&["export", out_project_str, "--out", exported_svg.to_str().ok_or("svg")?, "--sheet", "g_1", "--json"])?;
    assert_eq!((&export_res["ok"], &export_res["format"]), (&json!(true), &json!("svg")));
    assert!(fs::read_to_string(&exported_svg)?.contains("<svg"));
    Ok(())
}

#[test]
fn r1_s12_10_rejects_legacy_manifest_keys_removed_subcommands_and_path_escape() -> BoxResult {
    let dir = TempDir::new("errors")?;
    let outside = TempDir::new("outside")?;
    let workdir_str = dir.path().to_str().ok_or("non-UTF-8 temp dir")?;
    fs::write(dir.child("data.csv"), "X,Y\n1,2\n3,4\n")?;
    let outside_out = outside.child("escaped.json");

    for (name, doc, exp_code, exp_cat, msg_needles) in [
        (
            "legacy_kind_txt.json",
            json!({ "schema": "curvebook.batch.v1", "inputs": [{ "sheet": "d1", "csv": "data.csv", "kind": "xy" }], "exports": [{ "kind": "results_csv", "sheet": "d1", "out": "out/params.txt" }] }),
            "bad_input",
            "input",
            &["`kind`", "`format`"][..],
        ),
        (
            "legacy_kind_csv.json",
            json!({ "schema": "curvebook.batch.v1", "inputs": [{ "sheet": "d1", "csv": "data.csv", "kind": "xy" }], "exports": [{ "kind": "results_csv", "sheet": "d1", "out": "out/params.csv" }] }),
            "bad_input",
            "input",
            &["`kind`", "`format`"],
        ),
        (
            "legacy_mode.json",
            json!({ "schema": "curvebook.batch.v1", "inputs": [{ "sheet": "d1", "csv": "data.csv", "mode": "replace_data" }] }),
            "bad_input",
            "input",
            &["`mode`"],
        ),
        ("bad_cmd.json", json!({ "schema": "curvebook.batch.v1", "commands": [{ "cmd": "project.new", "args": {} }] }), "bad_input", "input", &[]),
        (
            "bad_pretty.json",
            json!({ "schema": "curvebook.batch.v1", "exports": [{ "format": "json", "out": "out/doc.json", "pretty": "false" }] }),
            "bad_input",
            "input",
            &[],
        ),
        (
            "escape.json",
            json!({ "schema": "curvebook.batch.v1", "exports": [{ "format": "json", "out": outside_out }] }),
            "path_escape",
            "policy",
            &[],
        ),
    ] {
        let path = dir.child(name);
        fs::write(&path, serde_json::to_vec(&doc)?)?;
        let err = CliHarness::assert_json_error(&["batch", path.to_str().ok_or("path")?, "--workdir", workdir_str, "--json"], 2, exp_code, exp_cat)?;
        let msg = err["error"]["message"].as_str().unwrap_or("");
        for needle in msg_needles {
            assert!(msg.contains(needle), "{name}: missing `{needle}` in `{msg}`");
        }
    }
    assert!(!outside_out.exists());

    run_cli_cases(&[
        CliCase {
            label: "legacy_import",
            args: &["import", "--json"],
            stdin: None,
            expect: CliExpect::JsonError { exit: 2, code: "bad_input", category: "input" },
            stdout_contains: &[],
            stderr_contains: &[],
        },
        CliCase {
            label: "legacy_analyze",
            args: &["analyze", "--json"],
            stdin: None,
            expect: CliExpect::JsonError { exit: 2, code: "bad_input", category: "input" },
            stdout_contains: &[],
            stderr_contains: &[],
        },
        CliCase {
            label: "legacy_verify",
            args: &["verify", "--json"],
            stdin: None,
            expect: CliExpect::JsonError { exit: 2, code: "bad_input", category: "input" },
            stdout_contains: &[],
            stderr_contains: &[],
        },
    ])?;
    Ok(())
}

#[test]
fn audit_71_batch_fails_on_failed_result_sheets_without_writing_exports() -> BoxResult {
    use curvebook_doc::{Cell, DataSheet, ProjectDocument, SubcolumnMode, TableArchetype, XyTable};
    use curvebook_format::save_template_file;

    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 4)?;
    for (r, (x, y)) in [(1.0, 2.0), (2.0, 4.0), (3.0, 6.0), (4.0, 8.0)].into_iter().enumerate() {
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    let mut doc = ProjectDocument::new("Template Base")?;
    doc.add_data_sheet(DataSheet::new("plate", "Dose Plate", TableArchetype::Xy(xy))?)?;
    let mut session = Session::from_document(doc);
    session.execute_with_caller(
        "analysis.run",
        json!({ "source_sheet_id": "plate", "sheet_id": "fit_blank_y", "title": "Blank-Y Fit", "kind": "linear_regression" }),
        Caller::Cli,
        &AtomicBool::new(false),
    )?;

    let dir_a = TempDir::new("audit71-blank-y")?;
    save_template_file(&dir_a.child("linear.cbtemplate"), session.document())?;
    fs::write(dir_a.child("blank_y.csv"), "X,Y\n1,\n2,\n3,\n4,\n")?;
    let manifest_a = dir_a.child("manifest_a.json");
    fs::write(
        &manifest_a,
        serde_json::to_vec_pretty(&json!({
            "schema": "curvebook.batch.v1",
            "template": "linear.cbtemplate",
            "inputs": [{ "sheet": "Dose Plate", "csv": "blank_y.csv", "kind": "xy" }],
            "exports": [{ "format": "json", "sheet": "Blank-Y Fit", "out": "out/fit.json" }, { "format": "csv", "sheet": "Dose Plate", "out": "out/data.csv" }, { "format": "curvebook", "out": "out/project.curvebook" }]
        }))?,
    )?;
    let out_a = CliHarness::run(&["batch", manifest_a.to_str().ok_or("path")?, "--workdir", &dir_a.path_str(), "--json"])?;
    assert_eq!(out_a.status.code(), Some(1));
    let err_a: Value = serde_json::from_slice(&out_a.stdout)?;
    assert!(
        err_a["error"]["message"].as_str().unwrap_or("").contains("Blank-Y Fit")
            && err_a["error"]["message"].as_str().unwrap_or("").contains("fit_blank_y")
    );
    assert_eq!(
        (
            &err_a["error"]["details"]["failed_count"],
            &err_a["error"]["details"]["failed_result_sheets"][0]["sheet_id"],
            &err_a["error"]["details"]["failed_result_sheets"][0]["title"]
        ),
        (&json!(1), &json!("fit_blank_y"), &json!("Blank-Y Fit"))
    );
    for rel in ["out/fit.json", "out/data.csv", "out/project.curvebook"] {
        assert!(!dir_a.child(rel).exists());
    }

    let dir_b = TempDir::new("audit71-multi-fail")?;
    fs::write(dir_b.child("valid.csv"), "X,Y\n1,2\n2,4\n3,6\n4,8\n")?;
    let manifest_b = dir_b.child("manifest_b.json");
    fs::write(
        &manifest_b,
        serde_json::to_vec_pretty(&json!({
            "schema": "curvebook.batch.v1",
            "commands": [
                { "cmd": "sheet.createData", "params": { "sheet_id": "d1", "title": "Assay", "kind": "xy", "rows": 7, "cols": 1 } },
                { "cmd": "table.setXCells", "params": { "sheet_id": "d1", "values": [-9.0, -8.0, -7.0, -6.5, -6.0, -5.0, -4.0] } },
                { "cmd": "table.setCells", "params": { "sheet_id": "d1", "rows": [[10.2], [12.5], [32.0], [55.0], [78.0], [96.5], [99.1]] } },
                { "cmd": "analysis.run", "params": { "source_sheet_id": "d1", "sheet_id": "fit_alpha", "title": "Alpha Fit", "kind": "linear_regression" } },
                { "cmd": "fit.run", "params": { "source_sheet_id": "d1", "sheet_id": "fit_beta", "title": "Beta Fit", "equation_id": "log_agonist_vs_response_4pl" } },
                { "cmd": "table.setCells", "params": { "sheet_id": "d1", "rows": [["bad"], ["text"], ["n/a"], ["err"], ["bad"], ["bad"], ["bad"]] } }
            ],
            "exports": [{ "format": "json", "sheet": "Alpha Fit", "out": "out/alpha.json" }, { "format": "json", "sheet": "Beta Fit", "out": "out/beta.json" }, { "format": "csv", "sheet": "Assay", "out": "out/assay.csv" }, { "format": "curvebook", "out": "out/multi.curvebook" }]
        }))?,
    )?;
    let out_b = CliHarness::run(&["batch", manifest_b.to_str().ok_or("path")?, "--workdir", &dir_b.path_str(), "--json"])?;
    assert_eq!(out_b.status.code(), Some(1));
    let err_b: Value = serde_json::from_slice(&out_b.stdout)?;
    let msg_b = err_b["error"]["message"].as_str().unwrap_or("");
    assert!(msg_b.contains("Alpha Fit") && msg_b.contains("fit_alpha") && msg_b.contains("Beta Fit") && msg_b.contains("fit_beta"));
    assert_eq!(err_b["error"]["details"]["failed_count"], json!(2));
    for rel in ["out/alpha.json", "out/beta.json", "out/assay.csv", "out/multi.curvebook"] {
        assert!(!dir_b.child(rel).exists());
    }
    Ok(())
}

fn string_array(val: &Value, key: &str) -> Result<Vec<String>, String> {
    val.get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| format!("expected `{key}`"))?
        .iter()
        .map(|i| i.as_str().map(str::to_owned).ok_or_else(|| format!("non-string in `{key}`")))
        .collect()
}

#[test]
fn cli_direct_retired_alias_flags_fail_with_typed_usage_error() -> Result<(), String> {
    let work = TempDir::new("cb_r165_cli_dep_direct")?;
    let wd = CliHarness::path_str(work.path())?;
    run_cli_cases(&[CliCase {
        label: "retired_archetype",
        args: &[
            "sheet.createData",
            "--sheet-id",
            "d1",
            "--archetype",
            "xy",
            "--rows",
            "4",
            "--cols",
            "1",
            "--workdir",
            wd,
            "--out",
            "study.curvebook",
            "--json",
        ],
        stdin: None,
        expect: CliExpect::JsonError { exit: 2, code: "bad_input", category: "input" },
        stdout_contains: &[],
        stderr_contains: &[],
    }])?;
    let (created_json, created_err) = run_json_checked(&[
        "sheet.createData",
        "--sheet-id",
        "d1",
        "--kind",
        "xy",
        "--rows",
        "4",
        "--cols",
        "1",
        "--workdir",
        wd,
        "--out",
        "study.curvebook",
        "--json",
    ])?;
    assert!(created_json["ok"] == json!(true) && created_err.trim().is_empty());
    run_cli_cases(&[CliCase {
        label: "retired_rename",
        args: &[
            "sheet.rename",
            "--workdir",
            wd,
            "--in",
            "study.curvebook",
            "--out",
            "study.curvebook",
            "--id",
            "d1",
            "--new-title",
            "Renamed Dose",
            "--json",
        ],
        stdin: None,
        expect: CliExpect::JsonError { exit: 2, code: "bad_input", category: "input" },
        stdout_contains: &[],
        stderr_contains: &[],
    }])
}

#[test]
fn cli_batch_legacy_manifest_and_script_emit_warnings_while_canonical_cli_emits_zero_warnings() -> Result<(), String> {
    let work = TempDir::new("cb_r165_cli_batch")?;
    let wd = CliHarness::path_str(work.path())?;
    fs::write(work.child("dose.csv"), "x,y\n1,2\n2,4\n3,6\n4,8\n").map_err(|e| e.to_string())?;

    let legacy_manifest_path = work.child("legacy_batch.json");
    fs::write(
        &legacy_manifest_path,
        serde_json::to_string_pretty(&json!({
            "schema": "curvebook.batch.v1",
            "inputs": [{ "csv": "dose.csv", "sheetId": "xy1", "tableKind": "xy", "subcolumnMode": "single", "decimalSeparator": "." }],
            "commands": [
                { "command": "sheet.rename", "params": { "id": "xy1", "new_title": "Assay" } },
                { "method": "fit.run", "params": { "id": "fit1", "source_sheet": "xy1", "kind": "linear", "deming": true } },
                { "cmd": "graph.create", "params": { "id": "g1", "source_sheet_id": "xy1", "kind": "xy" } },
                { "cmd": "graph.addAnnotation", "params": { "id": "g1", "type": "shape", "color": "#112233", "rect_pt": { "x": 12.0, "y": 14.0, "width": 50.0, "height": 24.0 } } }
            ],
            "exports": [{ "out": "legacy_fit.csv", "format": "csv", "sheetId": "fit1", "tabIndex": 0 }]
        }))
        .map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;

    let (batch_json, batch_err) = run_json_checked(&["batch", CliHarness::path_str(&legacy_manifest_path)?, "--workdir", wd, "--json"])?;
    assert_eq!(
        (&batch_json["ok"], &batch_json["inputs_loaded"], &batch_json["commands_executed"], &batch_json["exports_written"]),
        (&json!(true), &json!(1), &json!(4), &json!(1))
    );
    assert!(work.child("legacy_fit.csv").is_file() && batch_err.contains("warning:"));

    let top_warnings = string_array(&batch_json, "warnings")?;
    for expected in ["inputs[0].sheetId", "inputs[0].tableKind", "`new_title`", "`stroke_color`", "exports[0].sheetId"] {
        assert!(top_warnings.iter().any(|w| w.contains(expected)), "missing `{expected}` in {top_warnings:?}");
    }
    assert!(top_warnings.iter().any(|w| w.contains("graph.addAnnotation") && w.contains("`type`") && w.contains("`kind`")));

    let script_path = work.child("legacy_script.jsonl");
    fs::write(&script_path, "{\"cmd\":\"sheet.createData\",\"params\":{\"sheet_id\":\"d1\",\"kind\":\"xy\",\"rows\":3,\"cols\":1}}\n{\"cmd\":\"sheet.rename\",\"params\":{\"id\":\"d1\",\"new_title\":\"Script Renamed\"}}\n").map_err(|e| e.to_string())?;
    let script_out = CliHarness::run(&["run", CliHarness::path_str(&script_path)?, "--workdir", wd, "--json"])?;
    assert_ne!(script_out.status.code(), Some(0));
    assert_eq!(serde_json::from_slice::<Value>(&script_out.stdout).map_err(|e| e.to_string())?["error"]["code"], json!("bad_input"));

    let (canon_direct, canon_direct_err) = run_json_checked(&[
        "sheet.createData",
        "--sheet-id",
        "canon_1",
        "--title",
        "Canonical Direct",
        "--kind",
        "xy",
        "--rows",
        "4",
        "--cols",
        "1",
        "--workdir",
        wd,
        "--out",
        "canon.curvebook",
        "--json",
    ])?;
    assert!(canon_direct["ok"] == json!(true) && canon_direct_err.trim().is_empty() && canon_direct.get("warnings").is_none());

    let canon_manifest_path = work.child("canon_batch.json");
    fs::write(
        &canon_manifest_path,
        serde_json::to_string_pretty(&json!({
            "schema": "curvebook.batch.v1",
            "inputs": [{ "csv": "dose.csv", "sheet": "xy1", "kind": "xy", "subcolumn_mode": "single", "decimal_separator": "." }],
            "commands": [
                { "cmd": "sheet.rename", "params": { "sheet_id": "xy1", "title": "Canonical Assay" } },
                { "cmd": "fit.run", "params": { "sheet_id": "fit1", "source_sheet_id": "xy1", "kind": "linear", "deming": true } },
                { "cmd": "graph.create", "params": { "sheet_id": "g1", "data_sheet_id": "xy1", "kind": "xy" } },
                { "cmd": "graph.addAnnotation", "params": { "sheet_id": "g1", "kind": "shape", "stroke_color": "#112233", "bounds_pt": { "x": 12.0, "y": 14.0, "width": 50.0, "height": 24.0 } } }
            ],
            "exports": [{ "out": "canon_fit.csv", "format": "csv", "sheet": "fit1", "tab_index": 0 }]
        }))
        .map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let (canon_batch, canon_batch_err) = run_json_checked(&["batch", CliHarness::path_str(&canon_manifest_path)?, "--workdir", wd, "--json"])?;
    assert!(canon_batch["ok"] == json!(true) && canon_batch_err.trim().is_empty() && canon_batch.get("warnings").is_none());
    assert!(canon_batch["results"].as_array().ok_or("results")?.iter().all(|e| e.get("warnings").is_none()));
    Ok(())
}

#[test]
fn canonical_ui_mcp_and_cli_callers_emit_zero_warnings() -> Result<(), String> {
    let cancel = AtomicBool::new(false);
    let mut app = UiApp::new();
    for (cmd_id, params) in [
        ("sheet.createData", json!({ "sheet_id": "xy1", "title": "Dose", "kind": "xy", "rows": 4, "cols": 1, "auto_graph": false })),
        ("table.setXCells", json!({ "sheet_id": "xy1", "values": [1.0, 2.0, 3.0, 4.0] })),
        (
            "table.setCells",
            json!({ "sheet_id": "xy1", "edits": [{ "row": 0, "col": 0, "subcol": 0, "value": 2.0 }, { "row": 1, "col": 0, "subcol": 0, "value": 4.1 }, { "row": 2, "col": 0, "subcol": 0, "value": 5.9 }, { "row": 3, "col": 0, "subcol": 0, "value": 8.0 }] }),
        ),
        ("fit.run", json!({ "sheet_id": "fit1", "source_sheet_id": "xy1", "kind": "linear", "deming": false })),
        ("graph.create", json!({ "sheet_id": "g1", "data_sheet_id": "xy1", "kind": "xy", "title": "Dose Plot" })),
        (
            "graph.addAnnotation",
            json!({ "sheet_id": "g1", "kind": "shape", "stroke_color": "#000000", "bounds_pt": { "x": 10.0, "y": 10.0, "width": 50.0, "height": 25.0 } }),
        ),
        ("layout.create", json!({ "sheet_id": "lay1", "title": "Figure 1", "preset": "SingleColumn85Mm" })),
        ("layout.addPanel", json!({ "sheet_id": "lay1", "kind": "graph", "graph_sheet_id": "g1", "bounds_pt": [18.0, 18.0, 180.0, 140.0] })),
    ] {
        assert!(app.execute_command(cmd_id, params).map_err(|e| format!("{cmd_id}: {e}"))?.warnings.is_empty());
    }
    assert!(
        app.execute_control_command("sheet.rename", json!({ "sheet_id": "xy1", "title": "Dose Clean" }))
            .map_err(|e| e.to_string())?
            .warnings
            .is_empty()
    );
    assert_eq!(
        app.execute_control_command("sheet.rename", json!({ "id": "xy1", "new_title": "Dose Deprecated" })).expect_err("retired alias").code,
        ErrorCode::BadInput
    );

    let mut mcp = McpServerState::new();
    call_tool(&mut mcp, "enable_toolset", json!({ "group": "sheet" })).map_err(|e| e.to_string())?;
    let mcp_direct = call_tool(
        &mut mcp,
        "sheet_create_data",
        json!({ "sheet_id": "col1", "title": "Cohorts", "kind": "column", "rows": 3, "cols": 2, "auto_graph": false }),
    )
    .map_err(|e| e.to_string())?;
    assert!(!mcp_direct.is_error && mcp_direct.structured_content.as_ref().ok_or("missing sc")?.get("warnings").is_none());

    let mcp_batch = call_tool(&mut mcp, "command_batch", json!({
        "atomic": true,
        "commands": [{ "command_id": "table.paste", "params": { "sheet_id": "col1", "text": "10\t20\n11\t22\n12\t24" } }, { "command_id": "stats.run", "params": { "sheet_id": "anova1", "source_sheet_id": "col1", "kind": "ordinary_one_way_anova", "multiplicity": "tukey", "alpha": 0.05 } }]
    })).map_err(|e| e.to_string())?;
    assert!(!mcp_batch.is_error);
    assert!(
        mcp_batch.structured_content.as_ref().ok_or("sc")?["results"]
            .as_array()
            .ok_or("results")?
            .iter()
            .all(|e| e["outcome"].get("warnings").is_none())
    );

    let mcp_deprecated =
        call_tool(&mut mcp, "command_run", json!({ "command_id": "sheet.rename", "params": { "id": "col1", "new_title": "Deprecated Rename" } }))
            .map_err(|e| e.to_string())?;
    assert!(mcp_deprecated.is_error && mcp_deprecated.structured_content.as_ref().ok_or("sc")?["code"] == json!("bad_input"));

    for caller in [Caller::Ui, Caller::Mcp, Caller::Cli] {
        let mut session = Session::new();
        for (cmd, params) in [
            ("sheet.createData", json!({ "sheet_id": "s1", "title": "Study", "kind": "column", "rows": 3, "cols": 2, "auto_graph": false })),
            ("table.paste", json!({ "sheet_id": "s1", "text": "10\t20\n11\t22\n12\t24" })),
            ("stats.run", json!({ "sheet_id": "res1", "source_sheet_id": "s1", "kind": "welch_t" })),
        ] {
            assert!(session.execute_with_caller(cmd, params, caller, &cancel).map_err(|e| format!("{caller:?} {cmd}: {e}"))?.warnings.is_empty());
        }
    }
    Ok(())
}

#[test]
fn cli_commands_lists_r23_unlink_and_user_equation_commands() -> Result<(), String> {
    let payload = run_json(&["commands", "--json"])?;
    let cmds = payload["commands"].as_array().ok_or("missing commands array")?;
    for expected in [
        "table.unlinkCalculatedVariable",
        "fit.listUserEquations",
        "fit.getUserEquation",
        "fit.saveUserEquation",
        "fit.deleteUserEquation",
        "fit.cloneBuiltinEquation",
    ] {
        assert!(cmds.iter().any(|c| c["id"] == json!(expected)), "missing `{expected}`");
    }
    Ok(())
}

#[test]
fn cli_direct_user_equation_library_workflow_respects_workdir() -> Result<(), String> {
    let work = TempDir::new("r23-cli-eq")?;
    let work_str = work.path_str();

    let cloned =
        run_json(&["fit.cloneBuiltinEquation", "--workdir", &work_str, "--builtin-id", "one_phase_decay", "--new-id", "cli_decay_custom", "--json"])?;
    assert_eq!(
        (&cloned["ok"], &cloned["result"]["saved"], &cloned["result"]["equation"]["id"]),
        (&json!(true), &json!(true), &json!("cli_decay_custom"))
    );
    assert!(work.child("user_equations.json").exists());

    let saved = run_json(&[
        "fit.saveUserEquation",
        "--workdir",
        &work_str,
        "--id",
        "cli_mm_custom",
        "--name",
        "CLI Michaelis-Menten",
        "--dsl-source",
        "Y = Vmax * X / (Km + X)\n[Constraints]\nKm >= 0\n[Transforms]\nHalfVmax = Vmax / 2",
        "--overwrite",
        "true",
        "--json",
    ])?;
    assert_eq!((&saved["ok"], &saved["result"]["equation"]["transforms_count"]), (&json!(true), &json!(1)));

    assert_eq!(run_json(&["fit.listUserEquations", "--workdir", &work_str, "--json"])?["result"]["count"], json!(2));
    assert_eq!(
        run_json(&["fit.getUserEquation", "--workdir", &work_str, "--id", "cli_decay_custom", "--json"])?["result"]["equation"]["cloned_from_builtin"],
        json!("one_phase_decay")
    );

    run_cli_cases(&[CliCase {
        label: "user_eq_esc",
        args: &["fit.listUserEquations", "--workdir", &work_str, "--dir", "../outside", "--json"],
        stdin: None,
        expect: CliExpect::ExitCode(2),
        stdout_contains: &[],
        stderr_contains: &[],
    }])?;
    assert_eq!(run_json(&["fit.deleteUserEquation", "--workdir", &work_str, "--id", "cli_mm_custom", "--json"])?["result"]["deleted"], json!(true));
    Ok(())
}

#[test]
fn cli_run_script_executes_r23_analyses_unlink_and_chained_monte_carlo() -> Result<(), String> {
    let work = TempDir::new("r23-cli-run")?;
    let (work_str, script_path, out_proj, report_md) =
        (work.path_str(), work.child("r23_pipeline.json"), work.child("r23_out.cbproj"), work.child("mc_methods.md"));

    let script = json!([
        { "cmd": "sheet.createData", "params": { "sheet_id": "mv-1", "title": "Cohort", "kind": "multiple_variables", "rows": 3, "cols": 2, "variables": [{ "title": "Input", "role": "Continuous" }, { "title": "Derived", "role": "Continuous" }] } },
        { "cmd": "table.setCells", "params": { "sheet_id": "mv-1", "edits": [{ "row": 0, "col": 0, "value": 2.0 }, { "row": 1, "col": 0, "value": 4.0 }, { "row": 2, "col": 0, "value": 6.0 }] } },
        { "cmd": "table.setCalculatedVariable", "params": { "sheet_id": "mv-1", "col": 1, "formula": "= [Input] + 10" } },
        { "cmd": "table.unlinkCalculatedVariable", "params": { "sheet_id": "mv-1", "col": 1 } },
        { "cmd": "table.importCsv", "params": { "sheet_id": "xy-1", "title": "Decay", "archetype": "xy", "csv": "X,Y\n0,100\n1,61\n2,37\n3,23\n4,14\n5,9\n" } },
        { "cmd": "transform.run", "params": { "sheet_id": "res-deriv", "source_sheet_id": "xy-1", "kind": "curve_calculus", "operation": "first_derivative" } },
        { "cmd": "fit.run", "params": { "sheet_id": "res-dist", "source_sheet_id": "xy-1", "kind": "nonlinear", "plot_distribution": { "family": "StudentT", "parameters": [10.0], "tail_shade": { "TwoTailed": { "lower": -2.228, "upper": 2.228 } } } } },
        { "cmd": "transform.run", "params": { "sheet_id": "sim-xy", "source_sheet_id": "xy-1", "kind": "simulate", "seed": 42, "row_count": 7, "replicates": 1, "x_min": 0.0, "x_max": 6.0, "equation_id": "one_phase_decay", "parameters": { "Y0": 100.0, "Plateau": 10.0, "K": 0.5 }, "noise": { "Gaussian": { "sd": 2.0 } } } },
        { "cmd": "fit.run", "params": { "sheet_id": "fit-sim", "source_sheet_id": "sim-xy", "equation_id": "one_phase_decay" } },
        { "cmd": "stats.run", "params": { "sheet_id": "res-mc", "source_sheet_id": "sim-xy", "kind": "monte_carlo", "seed": 99, "iterations": 12, "downstream_result_sheet_id": "fit-sim", "tracked_scalars": [{ "label": "RateK", "parameter_key": "K", "data_set_index": 0 }], "hit_rules": [{ "scalar_index": 0, "op": "Between", "threshold": 0.3, "upper_threshold": 0.7 }], "exclude_flagged_fits": true } },
        { "cmd": "result.generateReport", "params": { "result_sheet_id": "res-mc", "format": "markdown", "path": "mc_methods.md" } },
        { "cmd": "project.save", "params": { "path": "r23_out.cbproj" } }
    ]);
    fs::write(&script_path, serde_json::to_string_pretty(&script).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;

    let run_out = run_json(&["run", CliHarness::path_str(&script_path)?, "--workdir", &work_str, "--json"])?;
    assert_eq!((&run_out["ok"], &run_out["commands_executed"]), (&json!(true), &json!(12)));
    assert!(out_proj.exists());
    let report = fs::read_to_string(&report_md).map_err(|e| e.to_string())?;
    assert!(report.contains("Monte Carlo") && !report.contains("MonteCarloSimulation("));
    Ok(())
}

#[test]
fn cli_run_script_exits_nonzero_when_result_sheet_fails() -> Result<(), String> {
    let work = TempDir::new("cb-105-cli-run")?;
    let (work_str, script_path) = (work.path_str(), work.child("fail_script.jsonl"));
    let lines = [
        json!({ "cmd": "table.importCsv", "params": { "sheet_id": "d1", "csv": "A,B\n1,5\n2,6\n3,8\n", "archetype": "column" } }).to_string(),
        json!({ "cmd": "stats.run", "params": { "sheet_id": "r1", "source_sheet_id": "d1", "kind": "unpaired_t" } }).to_string(),
        json!({ "cmd": "table.setCells", "params": { "sheet_id": "d1", "edits": [{ "row": 0, "col": 0, "value": null }, { "row": 1, "col": 0, "value": null }] } }).to_string(),
        json!({ "cmd": "project.save", "params": { "path": "out.cbproj" } }).to_string(),
    ]
    .join("\n");
    fs::write(&script_path, lines).map_err(|e| e.to_string())?;

    run_cli_cases(&[CliCase {
        label: "cb105_run_failed_analysis",
        args: &["run", CliHarness::path_str(&script_path)?, "--workdir", &work_str],
        stdin: None,
        expect: CliExpect::ExitCode(1),
        stdout_contains: &[],
        stderr_contains: &["r1"],
    }])?;
    Ok(())
}

/// `CB-1118`: a batch `template` goes through the same load path as `project.instantiateTemplate`, so a
/// legacy `MultipleRowTTests` spec with `Dunnett` multiplicity is normalized to Holm–Šidák with a warning
/// instead of reaching recalculation unchanged.
#[test]
fn cli_batch_template_normalizes_legacy_specs_and_reports_load_warnings() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, DataSheet, GroupedTable, MultipleRowTestsSpec, MultiplicityMethod, MultiplicitySpec, ProjectDocument,
        ResultSheet, SubcolumnMode, TableArchetype,
    };
    use curvebook_format::save_template_file;

    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(3), 2, 2)?;
    grp.row_titles = vec![String::from("Row1"), String::from("Row2")];
    grp.data_sets[0].title = String::from("Ctrl");
    grp.data_sets[1].title = String::from("Drug");
    let mut doc = ProjectDocument::new("Legacy Template")?;
    doc.add_data_sheet(DataSheet::new("grp", "Plate", TableArchetype::Grouped(grp))?)?;
    let spec = AnalysisSpec::new(
        "res-mrow",
        "grp",
        AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec {
            multiplicity: MultiplicitySpec {
                method: MultiplicityMethod::Dunnett { control_column: 0 },
                control_column: Some(0),
                ..MultiplicitySpec::default()
            },
            ..MultipleRowTestsSpec::default()
        }),
    )?;
    doc.add_result_sheet(ResultSheet::new(spec)?)?;

    let dir = TempDir::new("cb1118-template")?;
    save_template_file(&dir.child("legacy.cbtemplate"), &doc)?;
    let manifest = dir.child("manifest.json");
    fs::write(
        &manifest,
        serde_json::to_vec_pretty(&json!({
            "schema": "curvebook.batch.v1",
            "template": "legacy.cbtemplate",
            "exports": [{ "format": "curvebook", "out": "out/project.curvebook" }]
        }))?,
    )?;
    let out = CliHarness::run(&["batch", manifest.to_str().ok_or("path")?, "--workdir", &dir.path_str(), "--json"])?;
    // The template carries no data (templates strip it), so the batch then fails on the empty table; the
    // normalization warning must still reach stderr before that.
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.lines().any(|l| l.starts_with("warning: normalized legacy `MultipleRowTTests` result sheet `res-mrow`") && l.contains("Dunnett")),
        "stderr {stderr}\nstdout {}",
        String::from_utf8_lossy(&out.stdout)
    );
    Ok(())
}

#[test]
fn convert_csv_warns_on_text_cells_and_direct_command_out_reports_dropped_content() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDir::new("cli-wave3-warnings")?;
    let wd = dir.path_str();

    // 1. CB-1965: `curvebook-cli convert` on CSV with text in numeric columns emits a warning in both `--json` and stderr.
    let bad_csv = dir.child("text_cells.csv");
    fs::write(&bad_csv, "X,Y\n1,2.5\n2,N/A\n3,missing\n")?;
    let out_cbk = dir.child("from_csv.curvebook");
    let conv_json = run_json(&["convert", bad_csv.to_str().ok_or("csv")?, out_cbk.to_str().ok_or("cbk")?, "--json"])?;
    let conv_warnings = string_array(&conv_json, "warnings").map_err(|e| format!("{e}: {conv_json}"))?;
    assert!(
        conv_warnings.iter().any(|w| w.contains("2 non-numeric text cell(s)") && w.contains("N/A")),
        "expected CSV text warning in convert --json: {conv_warnings:?}"
    );
    let out_cbk2 = dir.child("from_csv_human.curvebook");
    let conv_human = CliHarness::run(&["convert", bad_csv.to_str().ok_or("csv")?, out_cbk2.to_str().ok_or("cbk2")?])?;
    assert!(conv_human.status.success());
    let conv_stderr = String::from_utf8_lossy(&conv_human.stderr);
    assert!(conv_stderr.contains("2 non-numeric text cell(s)"), "expected CSV text warning on stderr: {conv_stderr}");

    // 2. CB-1966: direct CLI command with `--out out.pzfx` reports dropped-content warnings in `--json` and stderr.
    let (direct_json, direct_stderr) = run_json_checked(&[
        "sheet.createData",
        "--sheet-id",
        "xy1",
        "--kind",
        "xy",
        "--rows",
        "2",
        "--cols",
        "1",
        "--auto-graph",
        "true",
        "--workdir",
        &wd,
        "--out",
        "dropped.pzfx",
        "--json",
    ])?;
    let direct_warnings = string_array(&direct_json, "warnings").map_err(|e| format!("{e}: {direct_json}"))?;
    assert!(
        direct_warnings.iter().any(|w| w.to_ascii_lowercase().contains("graph") || w.contains("DroppedContent") || w.contains("dropped")),
        "expected dropped-content warning in direct --out --json: {direct_warnings:?}"
    );
    assert!(
        direct_stderr.to_ascii_lowercase().contains("warning:")
            && (direct_stderr.to_ascii_lowercase().contains("graph") || direct_stderr.contains("dropped")),
        "expected dropped-content warning on stderr: {direct_stderr}"
    );
    Ok(())
}
