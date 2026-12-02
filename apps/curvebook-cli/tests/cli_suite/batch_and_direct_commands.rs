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

use super::common::{CliHarness, TempDir};

type BoxResult = Result<(), Box<dyn std::error::Error>>;

fn repo_root() -> Result<PathBuf, Box<dyn std::error::Error>> {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let root = manifest_dir.parent().and_then(Path::parent).ok_or("failed to resolve workspace root from CARGO_MANIFEST_DIR")?;
    Ok(root.to_path_buf())
}

fn assert_json_cli_error(
    args: &[&str],
    expected_exit: i32,
    expected_code: &str,
    expected_category: &str,
) -> Result<Value, Box<dyn std::error::Error>> {
    Ok(CliHarness::assert_json_error(args, expected_exit, expected_code, expected_category)?)
}

fn extract_first_json_code_block(markdown: &str) -> Result<&str, Box<dyn std::error::Error>> {
    let marker = "```json\n";
    let (_, rest) = markdown.split_once(marker).ok_or("missing ```json fenced block in docs/implementation/scripting-and-automation.md")?;
    let (block, _) = rest.split_once("```").ok_or("unclosed ```json fenced block in docs/implementation/scripting-and-automation.md")?;
    Ok(block)
}

fn object_property_keys(schema_node: &Value) -> Result<BTreeSet<String>, Box<dyn std::error::Error>> {
    let props = schema_node.get("properties").and_then(Value::as_object).ok_or("missing `properties` object in schema node")?;
    Ok(props.keys().cloned().collect())
}

#[test]
fn r1_s12_10_scripting_guide_matches_cli_manifest_and_error_contract() -> Result<(), Box<dyn std::error::Error>> {
    let root = repo_root()?;
    let guide = fs::read_to_string(root.join("docs/implementation/scripting-and-automation.md"))?;
    let main_src = fs::read_to_string(root.join("apps/curvebook-cli/src/main.rs"))?;
    let error_src = fs::read_to_string(root.join("apps/curvebook-cli/src/error.rs"))?;
    let schema_disk: Value = serde_json::from_str(&fs::read_to_string(root.join("docs/schemas/batch-v1.schema.json"))?)?;
    let schema_live = batch_v1_schema();
    assert_eq!(schema_disk, schema_live, "docs/schemas/batch-v1.schema.json must match batch_v1_schema()");

    // 1. Stale legacy guide drift must be gone.
    for forbidden in ["PathOutsideWorkdir", "results_json", "results_csv", "\"mode\": \"replace_data\"", "\"kind\": \"pdf\"", "\"kind\": \"project\""]
    {
        assert!(!guide.contains(forbidden), "docs/implementation/scripting-and-automation.md still contains stale `{forbidden}`");
    }
    for removed_subcmd in ["`import`", "`analyze`", "`verify`"] {
        assert!(
            !guide.contains(removed_subcmd),
            "docs/implementation/scripting-and-automation.md still documents removed subcommand {removed_subcmd}"
        );
    }

    // 2. Documented subcommands and error variant match main.rs & error.rs.
    for subcmd in ["run", "batch", "convert", "export", "info", "commands", "bench", "perf", "mcp"] {
        assert!(guide.contains(&format!("`{subcmd}`")), "guide should document `{subcmd}` subcommand");
        assert!(main_src.contains(&format!("Some(\"{subcmd}\")")), "main.rs dispatch missing `{subcmd}`");
    }
    assert!(error_src.contains("PathEscape(String)"), "error.rs should define CliError::PathEscape");
    assert!(!error_src.contains("PathOutsideWorkdir"));
    assert!(guide.contains("CliError::PathEscape"), "guide must reference CliError::PathEscape");
    assert!(guide.contains("CliError::Schema"), "guide must reference CliError::Schema");

    // 3. Example manifest in docs/implementation/scripting-and-automation.md conforms strictly to batch-v1.schema.json.
    let example_raw = extract_first_json_code_block(&guide)?;
    let example: Value = serde_json::from_str(example_raw)?;
    let root_obj = example.as_object().ok_or("guide example manifest must be a JSON object")?;
    let root_allowed = object_property_keys(&schema_disk)?;
    for key in root_obj.keys() {
        assert!(root_allowed.contains(key), "guide example root key `{key}` is not in batch-v1.schema.json");
    }
    assert_eq!(example["schema"].as_str(), Some("curvebook.batch.v1"));
    assert!(!(root_obj.contains_key("template") && root_obj.contains_key("project")));

    let input_allowed = object_property_keys(&schema_disk["$defs"]["BatchInput"])?;
    for input in example["inputs"].as_array().ok_or("guide example missing `inputs` array")? {
        let obj = input.as_object().ok_or("guide example input must be an object")?;
        for key in obj.keys() {
            assert!(input_allowed.contains(key), "guide example input key `{key}` not in BatchInput schema");
        }
    }

    let cmd_allowed = object_property_keys(&schema_disk["$defs"]["BatchCommand"])?;
    for cmd in example["commands"].as_array().ok_or("guide example missing `commands` array")? {
        let obj = cmd.as_object().ok_or("guide example command must be an object")?;
        for key in obj.keys() {
            assert!(cmd_allowed.contains(key), "guide example command key `{key}` not in BatchCommand schema");
        }
    }

    let export_allowed = object_property_keys(&schema_disk["$defs"]["BatchExport"])?;
    let format_enum: BTreeSet<String> = schema_disk["$defs"]["BatchExport"]["properties"]["format"]["enum"]
        .as_array()
        .ok_or("BatchExport format enum missing")?
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    for exp in example["exports"].as_array().ok_or("guide example missing `exports` array")? {
        let obj = exp.as_object().ok_or("guide example export must be an object")?;
        for key in obj.keys() {
            assert!(export_allowed.contains(key), "guide example export key `{key}` not in BatchExport schema");
        }
        if let Some(fmt) = obj.get("format").and_then(Value::as_str) {
            assert!(format_enum.contains(fmt), "guide example export format `{fmt}` not in BatchExport format enum");
        }
    }

    Ok(())
}

#[test]
fn r1_s12_10_documented_batch_manifest_executes_and_replaces_sheet_end_to_end() -> BoxResult {
    let dir = TempDir::new("e2e")?;
    let workdir_str = dir.path().to_str().ok_or("non-UTF-8 temp dir")?;

    // 1. Create a reusable template matching the guide's `"Dose Response"` and `"Summary Layout"` titles.
    let tpl_script = dir.child("setup_template.jsonl");
    let tpl_lines = [
        json!({
            "cmd": "sheet.createData",
            "params": {
                "sheet_id": "dose_1",
                "title": "Dose Response",
                "kind": "xy",
                "rows": 4,
                "cols": 1,
                "auto_info": true,
                "info_sheet_id": "info_1"
            }
        })
        .to_string(),
        json!({ "cmd": "graph.create", "params": { "sheet_id": "g_1", "data_sheet_id": "dose_1", "title": "Response Graph" } }).to_string(),
        json!({ "cmd": "graph.initialize", "params": { "sheet_id": "g_1", "kind": "xy" } }).to_string(),
        json!({ "cmd": "layout.create", "params": { "sheet_id": "layout_1", "title": "Summary Layout" } }).to_string(),
        json!({ "cmd": "project.saveTemplate", "params": { "path": "assay-4pl.cbtemplate" } }).to_string(),
    ]
    .join("\n");
    fs::write(&tpl_script, format!("{tpl_lines}\n"))?;
    let tpl_script_str = tpl_script.to_str().ok_or("non-UTF-8 script path")?;
    let setup_res = CliHarness::run_ok_json(&["run", tpl_script_str, "--workdir", workdir_str, "--json"])?;
    assert_eq!(setup_res["ok"], json!(true));

    // 2. Write plate CSV inside `plates/plate_01.csv`.
    fs::create_dir_all(dir.child("plates"))?;
    fs::write(dir.child("plates/plate_01.csv"), "LogConc,Response\n-9.0,10.2\n-8.0,12.5\n-7.0,32.0\n-6.5,55.0\n-6.0,78.0\n-5.0,96.5\n-4.0,99.1\n")?;

    // 3. Execute a `curvebook.batch.v1` manifest following the documented schema.
    let manifest_path = dir.child("manifest.json");
    let manifest = json!({
        "schema": "curvebook.batch.v1",
        "template": "assay-4pl.cbtemplate",
        "inputs": [
            { "sheet": "Dose Response", "csv": "plates/plate_01.csv", "kind": "xy" }
        ],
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

    let manifest_str = manifest_path.to_str().ok_or("non-UTF-8 manifest path")?;
    let batch_res = CliHarness::run_ok_json(&["batch", manifest_str, "--workdir", workdir_str, "--json"])?;
    assert_eq!(batch_res["ok"], json!(true));
    assert_eq!(batch_res["inputs_loaded"], json!(1));
    assert_eq!(batch_res["exports_written"], json!(4));

    let fit_json: Value = serde_json::from_slice(&fs::read(dir.child("out/plate_01_fit.json"))?)?;
    assert!(fit_json.is_object(), "exported result JSON must be a JSON object");

    let params_csv = fs::read_to_string(dir.child("out/plate_01_params.csv"))?;
    assert!(!params_csv.trim().is_empty(), "exported result tab CSV must be non-empty");

    let pdf_bytes = fs::read(dir.child("out/plate_01_figure.pdf"))?;
    assert!(pdf_bytes.starts_with(b"%PDF-"), "exported figure must start with %PDF-");

    // 4. Verify `"Dose Response"` was replaced in place (1 table, not 2) and test `curvebook-cli export`.
    let out_project = dir.child("out/plate_01.curvebook");
    let out_project_str = out_project.to_str().ok_or("non-UTF-8 project path")?;
    let info_res = CliHarness::run_ok_json(&["info", out_project_str, "--json"])?;
    assert_eq!(info_res["counts"]["tables"], json!(1), "matching sheet title must replace existing data sheet rather than appending");
    assert_eq!(info_res["tables"][0]["rows"], json!(7));

    let exported_svg = dir.child("out/graph_via_export.svg");
    let exported_svg_str = exported_svg.to_str().ok_or("non-UTF-8 svg path")?;
    let export_res = CliHarness::run_ok_json(&["export", out_project_str, "--out", exported_svg_str, "--sheet", "g_1", "--json"])?;
    assert_eq!(export_res["ok"], json!(true));
    assert_eq!(export_res["format"], json!("svg"));
    assert!(fs::read_to_string(&exported_svg)?.contains("<svg"));

    Ok(())
}

#[test]
fn r1_s12_10_rejects_legacy_manifest_keys_removed_subcommands_and_path_escape() -> BoxResult {
    let dir = TempDir::new("errors")?;
    let outside = TempDir::new("outside")?;
    let workdir_str = dir.path().to_str().ok_or("non-UTF-8 temp dir")?;

    fs::write(dir.child("data.csv"), "X,Y\n1,2\n3,4\n")?;

    // 1. Legacy `exports[].kind` (with or without recognizable extension) is rejected as a schema error (exit 2).
    for (name, out_rel) in [("legacy_kind_txt.json", "out/params.txt"), ("legacy_kind_csv.json", "out/params.csv")] {
        let path = dir.child(name);
        let doc = json!({
            "schema": "curvebook.batch.v1",
            "inputs": [{ "sheet": "d1", "csv": "data.csv", "kind": "xy" }],
            "exports": [{ "kind": "results_csv", "sheet": "d1", "out": out_rel }]
        });
        fs::write(&path, serde_json::to_vec(&doc)?)?;
        let path_str = path.to_str().ok_or("non-UTF-8 path")?;
        let err = assert_json_cli_error(&["batch", path_str, "--workdir", workdir_str, "--json"], 2, "bad_input", "input")?;
        let msg = err["error"]["message"].as_str().unwrap_or("");
        assert!(msg.contains("`kind`") && msg.contains("`format`"), "expected actionable hint for exports[].kind, got `{msg}`");
    }

    // 2. Legacy `inputs[].mode` and unknown root/command fields are rejected with exit 2.
    let mode_manifest = dir.child("legacy_mode.json");
    fs::write(
        &mode_manifest,
        serde_json::to_vec(&json!({
            "schema": "curvebook.batch.v1",
            "inputs": [{ "sheet": "d1", "csv": "data.csv", "mode": "replace_data" }]
        }))?,
    )?;
    let mode_err = assert_json_cli_error(
        &["batch", mode_manifest.to_str().ok_or("non-UTF-8 path")?, "--workdir", workdir_str, "--json"],
        2,
        "bad_input",
        "input",
    )?;
    assert!(mode_err["error"]["message"].as_str().is_some_and(|m| m.contains("`mode`")));

    let bad_cmd_manifest = dir.child("bad_cmd.json");
    fs::write(
        &bad_cmd_manifest,
        serde_json::to_vec(&json!({
            "schema": "curvebook.batch.v1",
            "commands": [{ "cmd": "project.new", "args": {} }]
        }))?,
    )?;
    assert_json_cli_error(
        &["batch", bad_cmd_manifest.to_str().ok_or("non-UTF-8 path")?, "--workdir", workdir_str, "--json"],
        2,
        "bad_input",
        "input",
    )?;

    let bad_pretty_manifest = dir.child("bad_pretty.json");
    fs::write(
        &bad_pretty_manifest,
        serde_json::to_vec(&json!({
            "schema": "curvebook.batch.v1",
            "exports": [{ "format": "json", "out": "out/doc.json", "pretty": "false" }]
        }))?,
    )?;
    assert_json_cli_error(
        &["batch", bad_pretty_manifest.to_str().ok_or("non-UTF-8 path")?, "--workdir", workdir_str, "--json"],
        2,
        "bad_input",
        "input",
    )?;

    // 3. Path traversal / outside path fails with CliError::PathEscape (`path_escape`, category `policy`, exit 2).
    let escape_manifest = dir.child("escape.json");
    let outside_out = outside.child("escaped.json");
    fs::write(
        &escape_manifest,
        serde_json::to_vec(&json!({
            "schema": "curvebook.batch.v1",
            "exports": [{ "format": "json", "out": outside_out }]
        }))?,
    )?;
    assert_json_cli_error(
        &["batch", escape_manifest.to_str().ok_or("non-UTF-8 path")?, "--workdir", workdir_str, "--json"],
        2,
        "path_escape",
        "policy",
    )?;
    assert!(!outside_out.exists(), "escaping export must not write outside workdir");

    // 4. Unimplemented legacy CLI subcommands are rejected as usage errors (exit 2).
    for legacy_cmd in ["import", "analyze", "verify"] {
        assert_json_cli_error(&[legacy_cmd, "--json"], 2, "bad_input", "input")?;
    }

    Ok(())
}

#[test]
fn audit_71_batch_fails_on_failed_result_sheets_without_writing_exports() -> BoxResult {
    use std::sync::atomic::AtomicBool;

    use curvebook_doc::{Cell, DataSheet, ProjectDocument, SubcolumnMode, TableArchetype, XyTable};
    use curvebook_engine::Session;
    use curvebook_engine::cmd::Caller;
    use curvebook_format::save_template_file;

    // Build a valid template with a Linear Regression ResultSheet via engine dispatch.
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
        json!({
            "source_sheet_id": "plate",
            "sheet_id": "fit_blank_y",
            "title": "Blank-Y Fit",
            "kind": "linear_regression"
        }),
        Caller::Cli,
        &AtomicBool::new(false),
    )?;

    // Scenario A: blank Y CSV loaded into a template whose existing ResultSheet fails recalculation.
    let dir_a = TempDir::new("audit71-blank-y")?;
    let wd_a = dir_a.path().to_str().ok_or("non-UTF-8 temp dir")?;
    save_template_file(&dir_a.child("linear.cbtemplate"), session.document())?;
    fs::write(dir_a.child("blank_y.csv"), "X,Y\n1,\n2,\n3,\n4,\n")?;
    let manifest_a = dir_a.child("manifest_a.json");
    fs::write(
        &manifest_a,
        serde_json::to_vec_pretty(&json!({
            "schema": "curvebook.batch.v1",
            "template": "linear.cbtemplate",
            "inputs": [{ "sheet": "Dose Plate", "csv": "blank_y.csv", "kind": "xy" }],
            "exports": [
                { "format": "json", "sheet": "Blank-Y Fit", "out": "out/fit.json" },
                { "format": "csv", "sheet": "Dose Plate", "out": "out/data.csv" },
                { "format": "curvebook", "out": "out/project.curvebook" }
            ]
        }))?,
    )?;
    let out_a = CliHarness::run(&["batch", manifest_a.to_str().ok_or("non-UTF-8 path")?, "--workdir", wd_a, "--json"])?;
    assert_eq!(out_a.status.code(), Some(1), "batch with blank-Y failed result sheet must exit 1: {}", String::from_utf8_lossy(&out_a.stdout));
    let err_a: Value = serde_json::from_slice(&out_a.stdout)?;
    let msg_a = err_a["error"]["message"].as_str().unwrap_or("");
    assert!(msg_a.contains("Blank-Y Fit") && msg_a.contains("fit_blank_y"), "error must name failed result sheet: {msg_a}");
    assert_eq!(err_a["error"]["details"]["failed_count"], json!(1));
    assert_eq!(err_a["error"]["details"]["failed_result_sheets"][0]["sheet_id"], json!("fit_blank_y"));
    assert_eq!(err_a["error"]["details"]["failed_result_sheets"][0]["title"], json!("Blank-Y Fit"));
    for rel in ["out/fit.json", "out/data.csv", "out/project.curvebook"] {
        assert!(!dir_a.child(rel).exists(), "failed batch must write zero export files ({rel} exists)");
    }

    // Scenario B: manifest adds two analyses on valid data then overwrites Y cells with text -> both ResultSheets fail.
    let dir_b = TempDir::new("audit71-multi-fail")?;
    let wd_b = dir_b.path().to_str().ok_or("non-UTF-8 temp dir")?;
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
            "exports": [
                { "format": "json", "sheet": "Alpha Fit", "out": "out/alpha.json" },
                { "format": "json", "sheet": "Beta Fit", "out": "out/beta.json" },
                { "format": "csv", "sheet": "Assay", "out": "out/assay.csv" },
                { "format": "curvebook", "out": "out/multi.curvebook" }
            ]
        }))?,
    )?;
    let out_b = CliHarness::run(&["batch", manifest_b.to_str().ok_or("non-UTF-8 path")?, "--workdir", wd_b, "--json"])?;
    assert_eq!(out_b.status.code(), Some(1), "batch with multiple failed result sheets must exit 1: {}", String::from_utf8_lossy(&out_b.stdout));
    let err_b: Value = serde_json::from_slice(&out_b.stdout)?;
    let msg_b = err_b["error"]["message"].as_str().unwrap_or("");
    assert!(
        msg_b.contains("Alpha Fit") && msg_b.contains("fit_alpha") && msg_b.contains("Beta Fit") && msg_b.contains("fit_beta"),
        "error message must name every failed result sheet: {msg_b}"
    );
    assert_eq!(err_b["error"]["details"]["failed_count"], json!(2));
    for rel in ["out/alpha.json", "out/beta.json", "out/assay.csv", "out/multi.curvebook"] {
        assert!(!dir_b.child(rel).exists(), "failed batch must write zero export files ({rel} exists)");
    }

    Ok(())
}

fn string_array(val: &Value, key: &str) -> Result<Vec<String>, String> {
    let arr = val.get(key).and_then(Value::as_array).ok_or_else(|| format!("expected array at `{key}` in {val}"))?;
    arr.iter().map(|item| item.as_str().map(str::to_owned).ok_or_else(|| format!("non-string item in `{key}`: {item}"))).collect()
}

#[test]
fn cli_direct_retired_alias_flags_fail_with_typed_usage_error() -> Result<(), String> {
    let work = TempDir::new("cb_r165_cli_dep_direct")?;
    let wd = CliHarness::path_str(work.path())?;

    let retired_create = CliHarness::run(&[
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
    ])?;
    assert_eq!(retired_create.status.code(), Some(2), "retired --archetype must fail with usage exit code 2");
    let create_payload: Value = serde_json::from_slice(&retired_create.stdout).map_err(|e| e.to_string())?;
    assert_eq!(create_payload["error"]["code"], json!("bad_input"), "got: {create_payload}");

    // Create canonical study, then verify retired rename flags are rejected.
    let (created_json, created_err) = CliHarness::run_checked_json(&[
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
    assert_eq!(created_json["ok"], json!(true));
    assert!(created_err.trim().is_empty(), "unexpected stderr: {created_err}");

    let retired_rename = CliHarness::run(&[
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
    ])?;
    assert_eq!(retired_rename.status.code(), Some(2), "retired --id/--new-title must fail with usage exit code 2");
    let rename_payload: Value = serde_json::from_slice(&retired_rename.stdout).map_err(|e| e.to_string())?;
    assert_eq!(rename_payload["error"]["code"], json!("bad_input"), "got: {rename_payload}");
    Ok(())
}

#[test]
fn cli_batch_legacy_manifest_and_script_emit_warnings_while_canonical_cli_emits_zero_warnings() -> Result<(), String> {
    let work = TempDir::new("cb_r165_cli_batch")?;
    let wd = CliHarness::path_str(work.path())?;
    let csv_path = work.path().join("dose.csv");
    fs::write(&csv_path, "x,y\n1,2\n2,4\n3,6\n4,8\n").map_err(|e| e.to_string())?;

    // 1. Legacy `curvebook.batch.v1` manifest with deprecated input/command/export keys,
    // plus `graph.addAnnotation` combining `"type": "shape"` and `"color"`.
    let legacy_manifest_path = work.path().join("legacy_batch.json");
    let legacy_manifest = json!({
        "schema": "curvebook.batch.v1",
        "inputs": [{
            "csv": "dose.csv",
            "sheetId": "xy1",
            "tableKind": "xy",
            "subcolumnMode": "single",
            "decimalSeparator": "."
        }],
        "commands": [
            { "command": "sheet.rename", "params": { "id": "xy1", "new_title": "Assay" } },
            { "method": "fit.run", "params": { "id": "fit1", "source_sheet": "xy1", "kind": "linear", "deming": true } },
            { "cmd": "graph.create", "params": { "id": "g1", "source_sheet_id": "xy1", "kind": "xy" } },
            {
                "cmd": "graph.addAnnotation",
                "params": {
                    "id": "g1",
                    "type": "shape",
                    "color": "#112233",
                    "rect_pt": { "x": 12.0, "y": 14.0, "width": 50.0, "height": 24.0 }
                }
            }
        ],
        "exports": [{ "out": "legacy_fit.csv", "format": "csv", "sheetId": "fit1", "tabIndex": 0 }]
    });
    fs::write(&legacy_manifest_path, serde_json::to_string_pretty(&legacy_manifest).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;

    let (batch_json, batch_err) = CliHarness::run_checked_json(&["batch", CliHarness::path_str(&legacy_manifest_path)?, "--workdir", wd, "--json"])?;
    assert_eq!(batch_json["ok"], json!(true));
    assert_eq!(batch_json["inputs_loaded"], json!(1));
    assert_eq!(batch_json["commands_executed"], json!(4));
    assert_eq!(batch_json["exports_written"], json!(1));
    assert!(work.path().join("legacy_fit.csv").is_file());
    assert!(batch_err.contains("warning:"), "expected deprecation warnings on stderr: {batch_err}");

    let top_warnings = string_array(&batch_json, "warnings")?;
    assert!(top_warnings.iter().any(|w| w.contains("inputs[0].sheetId")), "missing sheetId warning: {top_warnings:?}");
    assert!(top_warnings.iter().any(|w| w.contains("inputs[0].tableKind")), "missing tableKind warning: {top_warnings:?}");
    assert!(top_warnings.iter().any(|w| w.contains("commands[0]") && w.contains("`new_title`")), "missing command warning: {top_warnings:?}");
    assert!(
        top_warnings.iter().any(|w| w.contains("graph.addAnnotation") && w.contains("`type`") && w.contains("`kind`")),
        "missing type->kind warning: {top_warnings:?}"
    );
    assert!(
        top_warnings.iter().any(|w| w.contains("graph.addAnnotation") && w.contains("`color`") && w.contains("`stroke_color`")),
        "missing color->stroke_color warning: {top_warnings:?}"
    );
    assert!(top_warnings.iter().any(|w| w.contains("exports[0].sheetId")), "missing export sheetId warning: {top_warnings:?}");

    // 2. `run <script>` executes commands directly against the engine without v1 migration,
    // so retired wire aliases fail with a typed `bad_input` error.
    let script_path = work.path().join("legacy_script.jsonl");
    fs::write(
        &script_path,
        concat!(
            "{\"cmd\":\"sheet.createData\",\"params\":{\"sheet_id\":\"d1\",\"kind\":\"xy\",\"rows\":3,\"cols\":1}}\n",
            "{\"cmd\":\"sheet.rename\",\"params\":{\"id\":\"d1\",\"new_title\":\"Script Renamed\"}}\n"
        ),
    )
    .map_err(|e| e.to_string())?;
    let script_out = CliHarness::run(&["run", CliHarness::path_str(&script_path)?, "--workdir", wd, "--json"])?;
    assert_ne!(script_out.status.code(), Some(0), "retired alias in live run script must fail");
    let script_json: Value = serde_json::from_slice(&script_out.stdout).map_err(|e| e.to_string())?;
    assert_eq!(script_json["error"]["code"], json!("bad_input"), "got: {script_json}");

    // 3. Canonical CLI direct command emits ZERO warnings (empty stderr, no `warnings` key in JSON).
    let (canon_direct, canon_direct_err) = CliHarness::run_checked_json(&[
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
    assert_eq!(canon_direct["ok"], json!(true));
    assert!(canon_direct_err.trim().is_empty(), "canonical direct CLI wrote unexpected stderr: {canon_direct_err}");
    assert!(canon_direct.get("warnings").is_none(), "canonical direct JSON must omit `warnings`: {canon_direct}");

    // 4. Canonical `curvebook.batch.v1` manifest emits ZERO warnings everywhere.
    let canon_manifest_path = work.path().join("canon_batch.json");
    let canon_manifest = json!({
        "schema": "curvebook.batch.v1",
        "inputs": [{
            "csv": "dose.csv",
            "sheet": "xy1",
            "kind": "xy",
            "subcolumn_mode": "single",
            "decimal_separator": "."
        }],
        "commands": [
            { "cmd": "sheet.rename", "params": { "sheet_id": "xy1", "title": "Canonical Assay" } },
            { "cmd": "fit.run", "params": { "sheet_id": "fit1", "source_sheet_id": "xy1", "kind": "linear", "deming": true } },
            { "cmd": "graph.create", "params": { "sheet_id": "g1", "data_sheet_id": "xy1", "kind": "xy" } },
            {
                "cmd": "graph.addAnnotation",
                "params": {
                    "sheet_id": "g1",
                    "kind": "shape",
                    "stroke_color": "#112233",
                    "bounds_pt": { "x": 12.0, "y": 14.0, "width": 50.0, "height": 24.0 }
                }
            }
        ],
        "exports": [{ "out": "canon_fit.csv", "format": "csv", "sheet": "fit1", "tab_index": 0 }]
    });
    fs::write(&canon_manifest_path, serde_json::to_string_pretty(&canon_manifest).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;

    let (canon_batch, canon_batch_err) =
        CliHarness::run_checked_json(&["batch", CliHarness::path_str(&canon_manifest_path)?, "--workdir", wd, "--json"])?;
    assert_eq!(canon_batch["ok"], json!(true));
    assert!(canon_batch_err.trim().is_empty(), "canonical batch CLI wrote unexpected stderr: {canon_batch_err}");
    assert!(canon_batch.get("warnings").is_none(), "canonical batch JSON must omit `warnings`: {canon_batch}");
    let batch_results = canon_batch["results"].as_array().ok_or("missing batch results array")?;
    for entry in batch_results {
        assert!(entry.get("warnings").is_none(), "canonical batch entry must omit `warnings`: {entry}");
    }
    Ok(())
}

#[test]
fn canonical_ui_mcp_and_cli_callers_emit_zero_warnings() -> Result<(), String> {
    let cancel = AtomicBool::new(false);

    // 1. UiApp (`Caller::Ui` & `Caller::Control`) canonical flow emits zero warnings.
    let mut app = UiApp::new();
    let ui_steps: [(&str, Value); 8] = [
        ("sheet.createData", json!({ "sheet_id": "xy1", "title": "Dose", "kind": "xy", "rows": 4, "cols": 1, "auto_graph": false })),
        ("table.setXCells", json!({ "sheet_id": "xy1", "values": [1.0, 2.0, 3.0, 4.0] })),
        (
            "table.setCells",
            json!({
                "sheet_id": "xy1",
                "edits": [
                    { "row": 0, "col": 0, "subcol": 0, "value": 2.0 },
                    { "row": 1, "col": 0, "subcol": 0, "value": 4.1 },
                    { "row": 2, "col": 0, "subcol": 0, "value": 5.9 },
                    { "row": 3, "col": 0, "subcol": 0, "value": 8.0 }
                ]
            }),
        ),
        ("fit.run", json!({ "sheet_id": "fit1", "source_sheet_id": "xy1", "kind": "linear", "deming": false })),
        ("graph.create", json!({ "sheet_id": "g1", "data_sheet_id": "xy1", "kind": "xy", "title": "Dose Plot" })),
        (
            "graph.addAnnotation",
            json!({ "sheet_id": "g1", "kind": "shape", "stroke_color": "#000000", "bounds_pt": { "x": 10.0, "y": 10.0, "width": 50.0, "height": 25.0 } }),
        ),
        ("layout.create", json!({ "sheet_id": "lay1", "title": "Figure 1", "preset": "SingleColumn85Mm" })),
        ("layout.addPanel", json!({ "sheet_id": "lay1", "kind": "graph", "graph_sheet_id": "g1", "bounds_pt": [18.0, 18.0, 180.0, 140.0] })),
    ];
    for (cmd_id, params) in ui_steps {
        let outcome = app.execute_command(cmd_id, params).map_err(|e| format!("UiApp `{cmd_id}` failed: {e}"))?;
        assert!(outcome.warnings.is_empty(), "UiApp `{cmd_id}` emitted unexpected warnings: {:?}", outcome.warnings);
    }

    let ctrl_clean = app
        .execute_control_command("sheet.rename", json!({ "sheet_id": "xy1", "title": "Dose Clean" }))
        .map_err(|e| format!("control rename failed: {e}"))?;
    assert!(ctrl_clean.warnings.is_empty(), "canonical Control emitted warnings: {:?}", ctrl_clean.warnings);
    let ctrl_err = app
        .execute_control_command("sheet.rename", json!({ "id": "xy1", "new_title": "Dose Deprecated" }))
        .expect_err("retired alias on Control must fail");
    assert_eq!(ctrl_err.code, ErrorCode::BadInput);

    // 2. `curvebook-mcp` (`Caller::Mcp`) canonical flow emits zero warnings & omits `"warnings"` from structuredContent.
    let mut mcp = McpServerState::new();
    let _ = call_tool(&mut mcp, "enable_toolset", json!({ "group": "sheet" })).map_err(|e| e.to_string())?;
    let mcp_direct = call_tool(
        &mut mcp,
        "sheet_create_data",
        json!({ "sheet_id": "col1", "title": "Cohorts", "kind": "column", "rows": 3, "cols": 2, "auto_graph": false }),
    )
    .map_err(|e| e.to_string())?;
    assert!(!mcp_direct.is_error);
    let mcp_direct_sc = mcp_direct.structured_content.as_ref().ok_or("missing structuredContent for sheet_create_data")?;
    assert!(mcp_direct_sc.get("warnings").is_none(), "canonical MCP tool must omit `warnings`: {mcp_direct_sc}");

    let mcp_batch = call_tool(
        &mut mcp,
        "command_batch",
        json!({
            "atomic": true,
            "commands": [
                { "command_id": "table.paste", "params": { "sheet_id": "col1", "text": "10\t20\n11\t22\n12\t24" } },
                { "command_id": "stats.run", "params": { "sheet_id": "anova1", "source_sheet_id": "col1", "kind": "one_way_anova", "multiplicity": "tukey", "alpha": 0.05 } }
            ]
        }),
    )
    .map_err(|e| e.to_string())?;
    assert!(!mcp_batch.is_error);
    let mcp_batch_sc = mcp_batch.structured_content.as_ref().ok_or("missing structuredContent for command_batch")?;
    let mcp_batch_results = mcp_batch_sc["results"].as_array().ok_or("missing MCP batch results")?;
    for entry in mcp_batch_results {
        assert!(entry["outcome"].get("warnings").is_none(), "canonical MCP batch outcome must omit `warnings`: {entry}");
    }

    let mcp_deprecated =
        call_tool(&mut mcp, "command_run", json!({ "command_id": "sheet.rename", "params": { "id": "col1", "new_title": "Deprecated Rename" } }))
            .map_err(|e| e.to_string())?;
    assert!(mcp_deprecated.is_error, "retired alias on MCP command_run must fail");
    let mcp_dep_sc = mcp_deprecated.structured_content.as_ref().ok_or("missing structuredContent for deprecated MCP command")?;
    assert_eq!(mcp_dep_sc["code"], json!("bad_input"), "got: {mcp_dep_sc}");

    // 3. Direct `Session::execute_with_caller` across `Caller::Ui`, `Caller::Mcp`, and `Caller::Cli`.
    for caller in [Caller::Ui, Caller::Mcp, Caller::Cli] {
        let mut session = Session::new();
        let out1 = session
            .execute_with_caller(
                "sheet.createData",
                json!({ "sheet_id": "s1", "title": "Study", "kind": "column", "rows": 3, "cols": 2, "auto_graph": false }),
                caller,
                &cancel,
            )
            .map_err(|e| format!("{caller:?} createData failed: {e}"))?;
        assert!(out1.warnings.is_empty(), "{caller:?} createData warnings: {:?}", out1.warnings);

        let out2 = session
            .execute_with_caller("table.paste", json!({ "sheet_id": "s1", "text": "10\t20\n11\t22\n12\t24" }), caller, &cancel)
            .map_err(|e| format!("{caller:?} paste failed: {e}"))?;
        assert!(out2.warnings.is_empty(), "{caller:?} paste warnings: {:?}", out2.warnings);

        let out3 = session
            .execute_with_caller("stats.run", json!({ "sheet_id": "res1", "source_sheet_id": "s1", "kind": "welch_t" }), caller, &cancel)
            .map_err(|e| format!("{caller:?} stats.run failed: {e}"))?;
        assert!(out3.warnings.is_empty(), "{caller:?} stats.run warnings: {:?}", out3.warnings);
    }

    Ok(())
}

#[test]
fn cli_commands_lists_r23_unlink_and_user_equation_commands() -> Result<(), String> {
    let payload = CliHarness::run_ok_json(&["commands", "--json"])?;
    let cmds = payload["commands"].as_array().ok_or("missing commands array")?;
    for expected in [
        "table.unlinkCalculatedVariable",
        "fit.listUserEquations",
        "fit.getUserEquation",
        "fit.saveUserEquation",
        "fit.deleteUserEquation",
        "fit.cloneBuiltinEquation",
    ] {
        assert!(cmds.iter().any(|c| c["id"] == json!(expected)), "expected `{expected}` in `curvebook-cli commands --json`");
    }
    Ok(())
}

#[test]
fn cli_direct_user_equation_library_workflow_respects_workdir() -> Result<(), String> {
    let work = TempDir::new("r23-cli-eq")?;
    let work_str = work.path_str();

    // 1. Clone built-in equation directly via CLI.
    let cloned = CliHarness::run_ok_json(&[
        "fit.cloneBuiltinEquation",
        "--workdir",
        &work_str,
        "--builtin-id",
        "one_phase_decay",
        "--new-id",
        "cli_decay_custom",
        "--json",
    ])?;
    assert_eq!(cloned["ok"], json!(true));
    assert_eq!(cloned["result"]["saved"], json!(true));
    assert_eq!(cloned["result"]["equation"]["id"], json!("cli_decay_custom"));
    assert!(work.child("user_equations.json").exists(), "user_equations.json must reside inside --workdir");

    // 2. Save a custom equation with [Constraints] and [Transforms].
    let saved = CliHarness::run_ok_json(&[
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
    assert_eq!(saved["ok"], json!(true));
    assert_eq!(saved["result"]["equation"]["transforms_count"], json!(1));

    // 3. List & Get.
    let listed = CliHarness::run_ok_json(&["fit.listUserEquations", "--workdir", &work_str, "--json"])?;
    assert_eq!(listed["result"]["count"], json!(2));
    let got = CliHarness::run_ok_json(&["fit.getUserEquation", "--workdir", &work_str, "--id", "cli_decay_custom", "--json"])?;
    assert_eq!(got["result"]["equation"]["cloned_from_builtin"], json!("one_phase_decay"));

    // 4. Path escape rejected with exit code 2.
    let esc_out = CliHarness::run(&["fit.listUserEquations", "--workdir", &work_str, "--dir", "../outside", "--json"])?;
    assert_eq!(esc_out.status.code(), Some(2), "expected exit code 2 for --workdir escape");

    // 5. Delete.
    let deleted = CliHarness::run_ok_json(&["fit.deleteUserEquation", "--workdir", &work_str, "--id", "cli_mm_custom", "--json"])?;
    assert_eq!(deleted["result"]["deleted"], json!(true));
    Ok(())
}

#[test]
fn cli_run_script_executes_r23_analyses_unlink_and_chained_monte_carlo() -> Result<(), String> {
    let work = TempDir::new("r23-cli-run")?;
    let work_str = work.path_str();
    let script_path = work.child("r23_pipeline.json");
    let out_proj = work.child("r23_out.cbproj");
    let report_md = work.child("mc_methods.md");

    let script = json!([
        {
            "cmd": "sheet.createData",
                "params": {
                    "sheet_id": "mv-1",
                    "title": "Cohort",
                    "kind": "multiple_variables",
                    "rows": 3,
                    "cols": 2,
                    "variables": [
                        { "title": "Input", "role": "Continuous" },
                        { "title": "Derived", "role": "Continuous" }
                    ]
                }
            },
            {
                "cmd": "table.setCells",
                "params": {
                    "sheet_id": "mv-1",
                    "edits": [
                        { "row": 0, "col": 0, "value": 2.0 },
                        { "row": 1, "col": 0, "value": 4.0 },
                        { "row": 2, "col": 0, "value": 6.0 }
                    ]
                }
            },
            {
                "cmd": "table.setCalculatedVariable",
                "params": { "sheet_id": "mv-1", "col": 1, "formula": "= [Input] + 10" }
            },
            {
                "cmd": "table.unlinkCalculatedVariable",
                "params": { "sheet_id": "mv-1", "col": 1 }
            },
            {
                "cmd": "table.importCsv",
                "params": {
                    "sheet_id": "xy-1",
                    "title": "Decay",
                    "archetype": "xy",
                    "csv": "X,Y\n0,100\n1,61\n2,37\n3,23\n4,14\n5,9\n"
                }
            },
            {
                "cmd": "transform.run",
                "params": { "sheet_id": "res-deriv", "source_sheet_id": "xy-1", "kind": "curve_calculus", "operation": "first_derivative" }
            },
            {
                "cmd": "fit.run",
                "params": {
                    "sheet_id": "res-dist",
                    "source_sheet_id": "xy-1",
                    "kind": "nonlinear",
                    "plot_distribution": {
                        "family": "StudentT",
                        "parameters": [10.0],
                        "tail_shade": { "TwoTailed": { "lower": -2.228, "upper": 2.228 } }
                    }
                }
            },
            {
                "cmd": "transform.run",
                "params": {
                    "sheet_id": "sim-xy",
                    "source_sheet_id": "xy-1",
                    "kind": "simulate",
                    "seed": 42,
                    "row_count": 7,
                    "replicates": 1,
                    "x_min": 0.0,
                    "x_max": 6.0,
                    "equation_id": "one_phase_decay",
                    "parameters": { "Y0": 100.0, "Plateau": 10.0, "K": 0.5 },
                    "noise": { "Gaussian": { "sd": 2.0 } }
                }
            },
            {
                "cmd": "fit.run",
                "params": {
                    "sheet_id": "fit-sim",
                    "source_sheet_id": "sim-xy",
                    "equation_id": "one_phase_decay"
                }
            },
            {
                "cmd": "stats.run",
                "params": {
                    "sheet_id": "res-mc",
                    "source_sheet_id": "sim-xy",
                    "kind": "monte_carlo",
                    "seed": 99,
                    "iterations": 12,
                    "downstream_result_sheet_id": "fit-sim",
                    "tracked_scalars": [
                        { "label": "RateK", "parameter_key": "K", "data_set_index": 0 }
                    ],
                    "hit_rules": [
                        { "scalar_index": 0, "op": "Between", "threshold": 0.3, "upper_threshold": 0.7 }
                    ],
                    "exclude_flagged_fits": true
                }
            },
            {
                "cmd": "result.generateReport",
                "params": { "result_sheet_id": "res-mc", "format": "markdown", "path": "mc_methods.md" }
            },
            {
                "cmd": "project.save",
                "params": { "path": "r23_out.cbproj" }
            }
    ]);
    fs::write(&script_path, serde_json::to_string_pretty(&script).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;

    let run_out = CliHarness::run_ok_json(&["run", script_path.to_str().ok_or("script path")?, "--workdir", &work_str, "--json"])?;
    assert_eq!(run_out["ok"], json!(true));
    assert_eq!(run_out["commands_executed"], json!(12));
    assert!(out_proj.exists(), "expected output project file");
    let report = fs::read_to_string(&report_md).map_err(|e| e.to_string())?;
    assert!(report.contains("Monte Carlo"), "expected Monte Carlo prose in methods report:\n{report}");
    assert!(!report.contains("MonteCarloSimulation("), "methods report must not emit Debug formatting");
    Ok(())
}
