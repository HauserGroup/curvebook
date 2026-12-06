//! CLI input hardening, path/archive safety, FIFO/size limits, unpacked directory guards,
//! control-stream inspection bounding, and fail-closed write contracts.

use std::fs::{self, File};
use std::io::{BufReader, Cursor};
use std::path::Path;
use std::process::{Command, Output};
use std::time::Duration;

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, CellCoord, ChecklistItem, ChecklistStatus, ColumnDesignHint, ColumnTable, DataSheet, DescriptiveSpec,
    ProjectDocument, ResultCell, ResultScalarEntry, ResultSheet, ResultStatus, ResultTab, ResultTabKind, SheetId, SubcolumnMode, TableArchetype,
    XColumnMode, XyTable,
};
use curvebook_engine::{EngineError, Session};
use curvebook_format::{MAX_ARCHIVE_FILE_BYTES, MAX_CSV_FILE_BYTES, save_project_file};
use curvebook_mcp::{GuiSessionHost, McpServerState, call_tool, dispatch_json_value};
use curvebook_ui_egui::{ControlAuth, UiApp, dispatch_gui_action, serve_control_stream_with_quit};
use serde_json::{Value, json};

use super::common::{CliHarness, TempDir};

type BoxResult = Result<(), Box<dyn std::error::Error>>;

fn run_cli_output(args: &[&str]) -> Output {
    CliHarness::run(args).expect("run curvebook-cli")
}

fn assert_clean_failure(output: &Output, context: &str) -> Result<(), String> {
    let code = output.status.code().unwrap_or(-1);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    if !(1..=3).contains(&code) {
        return Err(format!("{context}: expected exit code 1..=3, got {code}; stdout={stdout}; stderr={stderr}"));
    }
    if stderr.contains("panicked at") || stdout.contains("panicked at") {
        return Err(format!("{context}: unexpected panic output: stderr={stderr}"));
    }
    Ok(())
}

#[test]
fn r1_s12_02_convert_json_validates_replicates_schema_and_accepts_valid_json() -> Result<(), String> {
    let dir = TempDir::new("json-validate")?;
    let mut base_doc = ProjectDocument::new("JSON Baseline").map_err(|e| e.to_string())?;
    let col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 2).map_err(|e| e.to_string())?;
    let mut ds = DataSheet::new("d1", "Control vs Treated", TableArchetype::Column(col)).map_err(|e| e.to_string())?;
    ds.set_cell(CellCoord::new(0, 0, 0), Cell::number(1.5)).map_err(|e| e.to_string())?;
    ds.set_cell(CellCoord::new(0, 1, 0), Cell::number(2.5)).map_err(|e| e.to_string())?;
    base_doc.add_data_sheet(ds).map_err(|e| e.to_string())?;

    // 1. Huge `RawReplicates` in JSON must return clean CLI exit 1..=3 with zero panic.
    let mut huge_doc = serde_json::to_value(&base_doc).map_err(|e| e.to_string())?;
    huge_doc["data_sheets"][0]["archetype"]["Column"]["subcolumn_mode"] = json!({ "RawReplicates": 400_000_000_000_000_000_u64 });
    let evil_json = dir.path().join("evil_replicates.json");
    let evil_out = dir.path().join("evil_out.csv");
    fs::write(&evil_json, serde_json::to_vec(&huge_doc).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let huge_res = CliHarness::run(&["convert", &evil_json.to_string_lossy(), &evil_out.to_string_lossy()])?;
    assert_clean_failure(&huge_res, "huge RawReplicates JSON")?;
    if evil_out.exists() {
        return Err(String::from("output CSV must not exist when evil_replicates.json is rejected"));
    }

    // 1b. Huge `RawReplicates` in `XyTable` `y_subcolumn_mode` and `x_mode` must fail cleanly without panic.
    let mut xy_doc = ProjectDocument::new("XY Replicates").map_err(|e| e.to_string())?;
    let xy = XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }, SubcolumnMode::Single, 1, 1)
        .map_err(|e| e.to_string())?;
    xy_doc.add_data_sheet(DataSheet::new("xy1", "XY", TableArchetype::Xy(xy)).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let mut xy_huge_y = serde_json::to_value(&xy_doc).map_err(|e| e.to_string())?;
    xy_huge_y["data_sheets"][0]["archetype"]["Xy"]["y_subcolumn_mode"] = json!({ "RawReplicates": 400_000_000_000_000_000_u64 });
    let xy_y_json = dir.path().join("evil_xy_y.json");
    fs::write(&xy_y_json, serde_json::to_vec(&xy_huge_y).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    assert_clean_failure(&CliHarness::run(&["convert", &xy_y_json.to_string_lossy(), &evil_out.to_string_lossy()])?, "huge XY y RawReplicates JSON")?;

    let mut xy_huge_x = serde_json::to_value(&xy_doc).map_err(|e| e.to_string())?;
    xy_huge_x["data_sheets"][0]["archetype"]["Xy"]["x_mode"] =
        json!({ "Numbers": { "subcolumn_mode": { "RawReplicates": 400_000_000_000_000_000_u64 } } });
    let xy_x_json = dir.path().join("evil_xy_x.json");
    fs::write(&xy_x_json, serde_json::to_vec(&xy_huge_x).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    assert_clean_failure(&CliHarness::run(&["convert", &xy_x_json.to_string_lossy(), &evil_out.to_string_lossy()])?, "huge XY x RawReplicates JSON")?;

    // 2. Zero `RawReplicates` must fail cleanly without panic.
    let mut zero_doc = serde_json::to_value(&base_doc).map_err(|e| e.to_string())?;
    zero_doc["data_sheets"][0]["archetype"]["Column"]["subcolumn_mode"] = json!({ "RawReplicates": 0 });
    let zero_json = dir.path().join("zero_replicates.json");
    fs::write(&zero_json, serde_json::to_vec(&zero_doc).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let zero_res = CliHarness::run(&["convert", &zero_json.to_string_lossy(), &evil_out.to_string_lossy()])?;
    assert_clean_failure(&zero_res, "zero RawReplicates JSON")?;

    // 3. Future `schema_version` must fail cleanly without panic.
    let mut future_doc = serde_json::to_value(&base_doc).map_err(|e| e.to_string())?;
    future_doc["schema_version"] = json!(999);
    let future_json = dir.path().join("future_schema.json");
    fs::write(&future_json, serde_json::to_vec(&future_doc).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let future_res = CliHarness::run(&["convert", &future_json.to_string_lossy(), &evil_out.to_string_lossy()])?;
    assert_clean_failure(&future_res, "future schema_version JSON")?;

    // 4. Top-level array JSON must fail cleanly without panic.
    let array_json = dir.path().join("array.json");
    fs::write(&array_json, b"[]").map_err(|e| e.to_string())?;
    let array_res = CliHarness::run(&["convert", &array_json.to_string_lossy(), &evil_out.to_string_lossy()])?;
    assert_clean_failure(&array_res, "top-level array JSON")?;

    // 5. Valid `.json` project still converts cleanly to `.csv`.
    let valid_json = dir.path().join("valid.json");
    let valid_out = dir.path().join("valid.csv");
    fs::write(&valid_json, serde_json::to_vec_pretty(&base_doc).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let ok_res = CliHarness::run(&["convert", &valid_json.to_string_lossy(), &valid_out.to_string_lossy()])?;
    if !ok_res.status.success() {
        return Err(format!("valid.json convert failed (code {:?}): stderr={}", ok_res.status.code(), String::from_utf8_lossy(&ok_res.stderr)));
    }
    let csv_body = fs::read_to_string(&valid_out).map_err(|e| format!("read valid.csv: {e}"))?;
    if !csv_body.contains("1.5") || !csv_body.contains("2.5") {
        return Err(format!("expected converted CSV to include data values, got:\n{csv_body}"));
    }

    Ok(())
}

fn create_sparse_file(path: &Path, byte_len: u64) -> BoxResult {
    let f = File::create(path)?;
    f.set_len(byte_len)?;
    Ok(())
}

fn run_cli_bounded(args: Vec<String>, timeout: Duration) -> Result<Output, String> {
    CliHarness::run_bounded(&args, timeout)
}

fn assert_json_error_code(out: &Output, expected_code: &str) -> BoxResult {
    assert!(
        !out.status.success(),
        "expected non-zero exit code, stdout={}, stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let parsed: Value = serde_json::from_slice(&out.stdout).map_err(|err| {
        format!(
            "failed to parse --json stdout error ({err}): stdout={}, stderr={}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    })?;
    assert_eq!(
        parsed.get("error").and_then(|e| e.get("code")).and_then(Value::as_str),
        Some(expected_code),
        "stdout={parsed}, stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn r1_x1_03_cli_rejects_fifos_and_symlinks_without_blocking() -> BoxResult {
    let dir = TempDir::new("fifo")?;
    let fifo_csv = dir.child("pipe.csv");
    assert!(Command::new("mkfifo").arg(&fifo_csv).status()?.success());
    let link_csv = dir.child("link.csv");
    std::os::unix::fs::symlink(&fifo_csv, &link_csv)?;

    let out_svg = dir.child("out.svg").display().to_string();
    let timeout = Duration::from_secs(20);

    for target in [&fifo_csv, &link_csv] {
        let out = run_cli_bounded(vec![String::from("convert"), target.display().to_string(), out_svg.clone(), String::from("--json")], timeout)?;
        assert!(!out.status.success());
    }

    let script_out = run_cli_bounded(vec![String::from("run"), fifo_csv.display().to_string(), String::from("--json")], timeout)?;
    assert!(!script_out.status.success());

    let manifest_path = dir.child("manifest.json");
    fs::write(
        &manifest_path,
        serde_json::to_string_pretty(&json!({
            "schema": "curvebook.batch.v1",
            "inputs": [{ "path": fifo_csv.display().to_string(), "sheet": "d1" }],
            "exports": []
        }))?,
    )?;
    let batch_out = run_cli_bounded(vec![String::from("batch"), manifest_path.display().to_string(), String::from("--json")], timeout)?;
    assert!(!batch_out.status.success());

    Ok(())
}

#[test]
fn r1_x1_03_cli_rejects_oversized_inputs_with_resource_limit() -> BoxResult {
    let dir = TempDir::new("oversized")?;
    let timeout = Duration::from_secs(20);

    let big_csv = dir.child("huge.csv");
    create_sparse_file(&big_csv, (MAX_CSV_FILE_BYTES as u64).saturating_add(1))?;
    let out_svg = dir.child("out.svg").display().to_string();
    let convert_out = run_cli_bounded(vec![String::from("convert"), big_csv.display().to_string(), out_svg, String::from("--json")], timeout)?;
    assert_json_error_code(&convert_out, "resource_limit")?;

    let big_script = dir.child("huge.jsonl");
    create_sparse_file(&big_script, (64 * 1024 * 1024_u64).saturating_add(1))?;
    let run_out = run_cli_bounded(vec![String::from("run"), big_script.display().to_string(), String::from("--json")], timeout)?;
    assert_json_error_code(&run_out, "resource_limit")?;

    let big_tpl = dir.child("huge.cbtemplate");
    create_sparse_file(&big_tpl, (MAX_ARCHIVE_FILE_BYTES as u64).saturating_add(1))?;
    let manifest_path = dir.child("manifest.json");
    fs::write(
        &manifest_path,
        serde_json::to_string_pretty(&json!({
            "schema": "curvebook.batch.v1",
            "template": big_tpl.display().to_string(),
            "exports": []
        }))?,
    )?;
    let batch_out = run_cli_bounded(vec![String::from("batch"), manifest_path.display().to_string(), String::from("--json")], timeout)?;
    assert_json_error_code(&batch_out, "resource_limit")?;

    Ok(())
}

fn cli_bin() -> &'static str {
    CliHarness::bin()
}

struct SharedUiAppHost {
    app: UiApp,
}

impl SharedUiAppHost {
    fn new() -> Self {
        Self { app: UiApp::new() }
    }
}

impl GuiSessionHost for SharedUiAppHost {
    fn call_gui(&mut self, method: &str, params: Value) -> Result<Value, EngineError> {
        dispatch_gui_action(&mut self.app, method, params)
    }

    fn hosted_session(&self) -> Option<&Session> {
        Some(self.app.session())
    }

    fn hosted_session_mut(&mut self) -> Option<&mut Session> {
        Some(self.app.session_mut())
    }

    fn sync_after_session_mutation(&mut self) {
        self.app.sync_views();
    }
}

#[test]
fn r2_s12_02_unpacked_dir_check_never_classifies_dot_or_plain_dirs() -> BoxResult {
    let dir = TempDir::new("unpacked-dir")?;
    let ws = dir.path().join("workspace");
    let sheets_dir = ws.join("sheets");
    fs::create_dir_all(&sheets_dir)?;
    let input_csv = dir.path().join("input.csv");
    fs::write(&input_csv, "X,Y\n1,10\n2,20\n")?;
    let assay_file = sheets_dir.join("raw_assay.csv");
    let notes_file = sheets_dir.join("notes.txt");
    fs::write(&assay_file, "A,B\n1,2\n")?;
    fs::write(&notes_file, "keep me\n")?;

    // `curvebook-cli convert input.csv ./workspace` must fail cleanly without touching `workspace/sheets/`.
    let convert_out: Output = Command::new(cli_bin()).args(["convert", &input_csv.display().to_string(), &ws.display().to_string()]).output()?;
    assert!(!convert_out.status.success(), "convert into non-.curvebook.d dir must fail");
    assert!(!ws.join("manifest.json").exists(), "manifest.json must not be created in plain dir");
    assert!(assay_file.is_file(), "sheets/raw_assay.csv must never be deleted");
    assert!(notes_file.is_file(), "sheets/notes.txt must never be deleted");

    // `curvebook-cli project.new --out .` inside `workspace` must fail cleanly without deleting `sheets/`.
    let direct_out: Output = Command::new(cli_bin()).current_dir(&ws).args(["project.new", "--out", "."]).output()?;
    assert!(!direct_out.status.success(), "project.new --out . must fail");
    assert!(!ws.join("manifest.json").exists(), "manifest.json must not be created in `.`");
    assert!(assay_file.is_file(), "sheets/raw_assay.csv must survive `project.new --out .`");

    // Explicit `.curvebook.d` suffix still succeeds cleanly.
    let valid_dir = dir.path().join("study.curvebook.d");
    let ok_out = Command::new(cli_bin()).args(["convert", &input_csv.display().to_string(), &valid_dir.display().to_string()]).output()?;
    assert!(ok_out.status.success(), "convert to .curvebook.d failed: {}", String::from_utf8_lossy(&ok_out.stderr));
    assert!(valid_dir.join("manifest.json").is_file());
    Ok(())
}

#[test]
fn r2_s12_05_cmd_convert_fails_closed_on_wrong_cbtemplate_archive_kind() -> BoxResult {
    let dir = TempDir::new("cbtemplate-kind")?;
    let mut doc = ProjectDocument::new("Archive With Data").map_err(|e| e.to_string())?;
    let ds = DataSheet::new("d1", "Table", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 1)?))?;
    doc.data_sheets.push(ds);

    // Save a Project archive, then copy its bytes to a `.cbtemplate` extension.
    let real_archive = dir.path().join("real.curvebook");
    save_project_file(&real_archive, &doc)?;
    let fake_tpl = dir.path().join("spoofed.cbtemplate");
    fs::copy(&real_archive, &fake_tpl)?;

    let out_csv = dir.path().join("out.csv");
    let res = Command::new(cli_bin()).args(["convert", &fake_tpl.display().to_string(), &out_csv.display().to_string()]).output()?;
    assert!(!res.status.success(), "converting a Project archive disguised as .cbtemplate must fail closed");
    assert!(!out_csv.exists(), "must not emit output CSV after archive-kind mismatch");
    Ok(())
}

#[test]
fn r2_s12_07_shared_ui_app_host_and_cli_resources_parity() -> BoxResult {
    let dir = TempDir::new("uiapp-host")?;
    let mut state = McpServerState::with_gui_host(Box::new(SharedUiAppHost::new()));
    state.set_workdir(Some(&dir.dir))?;

    let created =
        call_tool(&mut state, "command_run", json!({ "command_id": "sheet.createData", "params": { "sheet_id": "gui-shared", "kind": "Xy" } }))
            .map_err(|e| format!("{e}"))?;
    assert!(!created.is_error);
    let insp = call_tool(&mut state, "ui_inspect", json!({ "scope": "navigator" })).map_err(|e| format!("{e}"))?;
    assert!(!insp.is_error);
    let insp_sc = insp.structured_content.ok_or("missing structuredContent")?;
    let nav = insp_sc["navigator_sheets"].as_array().ok_or("missing navigator_sheets")?;
    assert!(nav.iter().any(|s| s["sheet_id"] == json!("gui-shared")), "UiApp did not see shared mutation: {insp_sc}");
    assert!(state.session().document().data_sheet(&SheetId::new("gui-shared")).is_some());

    let res =
        dispatch_json_value(json!({ "jsonrpc": "2.0", "id": 1, "method": "resources/read", "params": { "uri": "sheet://gui-shared" } }), &mut state)
            .ok_or("missing resources/read reply")?;
    assert!(res.get("error").is_none(), "resources/read failed on UiApp host: {res}");
    Ok(())
}

#[test]
fn r2_s12_08_cli_direct_u64_seed_readonly_workdir_parents_and_out_guard() -> BoxResult {
    let dir = TempDir::new("direct-cmd")?;
    let wd = dir.path().join("wd");
    fs::create_dir_all(&wd)?;
    let wd_str = wd.display().to_string();

    // 1. Valid `u64` seed > `i64::MAX` (`18446744073709551615 == u64::MAX`) succeeds on direct CLI command.
    let seed_out = Command::new(cli_bin())
        .args(["table.randomizeGroups", "--groups", "[\"Ctrl\",\"Tx\"]", "--subject-count", "6", "--seed", "18446744073709551615", "--json"])
        .output()?;
    assert!(seed_out.status.success(), "table.randomizeGroups with u64::MAX seed failed: stderr={}", String::from_utf8_lossy(&seed_out.stderr));
    let seed_json: Value = serde_json::from_slice(&seed_out.stdout)?;
    assert_eq!(seed_json["result"]["seed"], json!(u64::MAX));

    // 2. Non-writing `--workdir` command must NOT create missing parent directories from path params.
    let read_only_err =
        Command::new(cli_bin()).args(["project.open", "--path", "missing_parent/study.curvebook", "--workdir", &wd_str, "--json"]).output()?;
    assert!(!read_only_err.status.success());
    assert!(!wd.join("missing_parent").exists(), "read-only project.open under --workdir must never create missing_parent/");

    // 3. Direct `--out` export runs cleanly and produces valid archive inside `--workdir`.
    let out_res = Command::new(cli_bin())
        .args(["sheet.createData", "--kind", "Column", "--workdir", &wd_str, "--out", "nested_out/direct.curvebook", "--json"])
        .output()?;
    assert!(out_res.status.success(), "direct --out failed: {}", String::from_utf8_lossy(&out_res.stderr));
    assert!(wd.join("nested_out/direct.curvebook").is_file());
    Ok(())
}

#[test]
fn r020_cli_rejects_legacy_lumencraft_batch_and_archive_inputs() -> BoxResult {
    let dir = TempDir::new("legacy-reject")?;
    let wd = dir.path().join("wd");
    fs::create_dir_all(&wd)?;

    let legacy_manifest = wd.join("legacy_batch.json");
    fs::write(
        &legacy_manifest,
        serde_json::to_vec(&json!({
            "schema": "lumencraft.batch.v1",
            "exports": []
        }))?,
    )?;
    let batch_out =
        Command::new(cli_bin()).args(["batch", &legacy_manifest.display().to_string(), "--workdir", &wd.display().to_string(), "--json"]).output()?;
    assert_eq!(batch_out.status.code(), Some(2), "legacy lumencraft.batch.v1 must fail with exit 2");

    let csv_in = wd.join("in.csv");
    fs::write(&csv_in, "X,Y\n1,2\n")?;
    let out_cb = wd.join("out.curvebook");
    for fmt in ["lumencraft", "lumencraft.d", "lctemplate"] {
        let fmt_out =
            Command::new(cli_bin()).args(["convert", &csv_in.display().to_string(), &out_cb.display().to_string(), "--format", fmt]).output()?;
        assert_eq!(fmt_out.status.code(), Some(2), "legacy --format {fmt} must fail with exit 2");
    }

    let legacy_file = wd.join("old.lumencraft");
    fs::write(&legacy_file, b"legacy-payload")?;
    let info_out = Command::new(cli_bin()).args(["info", &legacy_file.display().to_string()]).output()?;
    assert!(!info_out.status.success(), "info on .lumencraft file must fail");

    let legacy_tpl = wd.join("old.lctemplate");
    fs::write(&legacy_tpl, b"legacy-tpl")?;
    let out_csv = wd.join("out.csv");
    let conv_out = Command::new(cli_bin()).args(["convert", &legacy_tpl.display().to_string(), &out_csv.display().to_string()]).output()?;
    assert!(!conv_out.status.success(), "convert on .lctemplate file must fail");
    Ok(())
}

#[test]
fn audit_70_cli_convert_export_and_batch_refuse_future_version_archive_targets() -> BoxResult {
    let dir = TempDir::new("audit70-future-target")?;
    let wd = dir.path().join("wd");
    fs::create_dir_all(&wd)?;

    let future_ver = u64::from(curvebook_doc::CURRENT_SCHEMA_VERSION) + 1;
    let build_future_archive = |title: &str| -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        let mut w = curvebook_format::zip::ZipWriter::new();
        let manifest = format!(
            r#"{{"format":"curvebook-archive","schema_version":{future_ver},"kind":"project","title":"{title}","document_crc32":0,"sheets":[]}}"#
        );
        let doc = format!(r#"{{"schema_version":{future_ver},"title":"{title}"}}"#);
        w.add_file("manifest.json", manifest.into_bytes())?;
        w.add_file("document.json", doc.into_bytes())?;
        Ok(w.finish()?)
    };

    let csv_in = wd.join("input.csv");
    fs::write(&csv_in, "X,Y\n1,2\n3,4\n")?;

    let mut current_doc = ProjectDocument::new("Current Source")?;
    let mut table = curvebook_doc::XyTable::new(curvebook_doc::SubcolumnMode::Single, 1, 2)?;
    table.x_cells[0][0] = curvebook_doc::Cell::number(1.0);
    table.data_sets[0].cells[0][0] = curvebook_doc::Cell::number(10.0);
    table.x_cells[1][0] = curvebook_doc::Cell::number(2.0);
    table.data_sets[0].cells[1][0] = curvebook_doc::Cell::number(20.0);
    current_doc.add_data_sheet(DataSheet::new("d1", "Source Data", TableArchetype::Xy(table))?)?;
    let current_proj = wd.join("source.curvebook");
    save_project_file(&current_proj, &current_doc)?;

    let target_convert = wd.join("target_convert.curvebook");
    let convert_bytes = build_future_archive("Future Convert")?;
    fs::write(&target_convert, &convert_bytes)?;

    let target_export = wd.join("target_export.curvebook");
    let export_bytes = build_future_archive("Future Export")?;
    fs::write(&target_export, &export_bytes)?;

    let target_batch = wd.join("target_batch.curvebook");
    let batch_bytes = build_future_archive("Future Batch")?;
    fs::write(&target_batch, &batch_bytes)?;

    // 1. `convert` writing `.curvebook` refuses future-version existing target and keeps bytes intact.
    let conv_out =
        Command::new(cli_bin()).args(["convert", &csv_in.display().to_string(), &target_convert.display().to_string(), "--json"]).output()?;
    assert_eq!(conv_out.status.code(), Some(1), "convert against future archive must exit 1: {}", String::from_utf8_lossy(&conv_out.stdout));
    let conv_json: Value = serde_json::from_slice(&conv_out.stdout)?;
    assert_eq!(conv_json["error"]["code"], json!("unsupported_version"));
    assert_eq!(fs::read(&target_convert)?, convert_bytes, "convert must leave future-version archive byte-for-byte intact");

    // 2. `export` writing `.curvebook` refuses future-version existing target and keeps bytes intact.
    let exp_out = Command::new(cli_bin())
        .args(["export", &current_proj.display().to_string(), "--out", &target_export.display().to_string(), "--json"])
        .output()?;
    assert_eq!(exp_out.status.code(), Some(1), "export against future archive must exit 1: {}", String::from_utf8_lossy(&exp_out.stdout));
    let exp_json: Value = serde_json::from_slice(&exp_out.stdout)?;
    assert_eq!(exp_json["error"]["code"], json!("unsupported_version"));
    assert_eq!(fs::read(&target_export)?, export_bytes, "export must leave future-version archive byte-for-byte intact");

    // 3. `batch` writing `.curvebook` refuses future-version existing target and keeps bytes intact.
    let manifest_path = wd.join("manifest.json");
    fs::write(
        &manifest_path,
        serde_json::to_vec_pretty(&json!({
            "schema": "curvebook.batch.v1",
            "project": "source.curvebook",
            "exports": [{ "format": "curvebook", "out": "target_batch.curvebook" }]
        }))?,
    )?;
    let batch_out =
        Command::new(cli_bin()).args(["batch", &manifest_path.display().to_string(), "--workdir", &wd.display().to_string(), "--json"]).output()?;
    assert_eq!(batch_out.status.code(), Some(1), "batch against future archive must exit 1: {}", String::from_utf8_lossy(&batch_out.stdout));
    let batch_json: Value = serde_json::from_slice(&batch_out.stdout)?;
    assert_eq!(batch_json["error"]["code"], json!("unsupported_version"));
    assert_eq!(fs::read(&target_batch)?, batch_bytes, "batch must leave future-version archive byte-for-byte intact");

    Ok(())
}

fn build_large_inspect_doc() -> ProjectDocument {
    let mut doc = ProjectDocument::new("Control Inspect Parity Doc").expect("new doc");

    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 250).expect("xy table");
    if let Some(ds0) = xy.data_sets.first_mut() {
        ds0.title = format!("LongSeries_{}", "X".repeat(320));
        for (r, (x_row, ds_row)) in xy.x_cells.iter_mut().zip(ds0.cells.iter_mut()).enumerate().take(250) {
            if let Some(x_cell) = x_row.first_mut() {
                *x_cell = Cell::number(r as f64);
            }
            if let Some(y_cell) = ds_row.first_mut() {
                *y_cell = Cell::text(format!("val_{r:03}_{}", "V".repeat(400)));
            }
        }
    }
    let big_ds = DataSheet::new("big_data", "Big Data Table", TableArchetype::Xy(xy)).expect("big_ds");
    doc.add_data_sheet(big_ds).expect("add big_data");

    let analysis = AnalysisSpec::new("big_result", "big_data", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).expect("analysis spec");
    let mut result = ResultSheet::new(analysis).expect("result sheet");
    result.status = ResultStatus::UpToDate;

    let tab0 = ResultTab {
        id: String::from("tab_rows"),
        title: String::from("Many Rows"),
        kind: ResultTabKind::MainSummary,
        column_headers: (0..10).map(|c| format!("C{c}")).collect(),
        row_labels: (0..180).map(|r| format!("R{r}")).collect(),
        rows: (0..180).map(|r| (0..10).map(|c| ResultCell::Number { value: (r * 10 + c) as f64, prefix: None, units: None }).collect()).collect(),
        footnotes: vec![],
    };
    result.tabs.push(tab0);

    let tab1 = ResultTab {
        id: String::from("tab_cols"),
        title: String::from("Many Cols"),
        kind: ResultTabKind::ParametersAndConfidenceIntervals,
        column_headers: (0..80).map(|c| format!("WideCol{c}")).collect(),
        row_labels: (0..25).map(|r| format!("Row{r}")).collect(),
        rows: (0..25).map(|r| (0..80).map(|c| ResultCell::Number { value: (r * 80 + c) as f64, prefix: None, units: None }).collect()).collect(),
        footnotes: vec![],
    };
    result.tabs.push(tab1);

    for t in 2..35 {
        result.tabs.push(ResultTab {
            id: format!("tab_{t}"),
            title: format!("Extra {t}"),
            kind: ResultTabKind::MainSummary,
            column_headers: vec![String::from("K"), String::from("V")],
            row_labels: vec![format!("row_{t}")],
            rows: vec![vec![ResultCell::Text(format!("k{t}")), ResultCell::Number { value: t as f64, prefix: None, units: None }]],
            footnotes: vec![],
        });
    }
    for c in 0..150 {
        result.checklist.push(ChecklistItem {
            assumption: format!("Check #{c}"),
            status: ChecklistStatus::Pass,
            diagnostic_metric: None,
            explanation: String::from("ok"),
            remediation: None,
        });
    }
    for s in 0..2200 {
        result.scalars.push(ResultScalarEntry { key: format!("scalar_{s:04}"), data_set_index: None, value: s as f64, units: None });
    }
    doc.add_result_sheet(result).expect("add big_result");
    doc
}

#[test]
fn fa_sec21_03_control_io_doc_inspect_bounds_data_and_results() {
    let mut app = UiApp::new();
    *app.session_mut() = Session::from_document(build_large_inspect_doc());

    let token = "audit-sec21-03-control-token-abcdef012345";
    let auth = ControlAuth::from_token(token).expect("valid token");

    let reqs = [
        json!({ "id": "auth", "method": "auth", "token": token }),
        json!({ "id": "data", "method": "doc.inspect", "params": { "sheet_id": "big_data", "include_cells": true } }),
        json!({ "id": "result", "method": "doc.inspect", "params": { "sheet_id": "big_result", "include_cells": true } }),
        json!({ "id": "summary", "method": "doc.inspect", "params": {} }),
        json!({ "id": "quit", "method": "app.quit", "params": {} }),
    ];
    let mut input = String::new();
    for req in reqs {
        input.push_str(&serde_json::to_string(&req).expect("serialize req"));
        input.push('\n');
    }

    let mut reader = BufReader::new(Cursor::new(input.into_bytes()));
    let mut output = Vec::new();
    let quit = serve_control_stream_with_quit(&mut app, &mut reader, &mut output, &auth).expect("serve control stream");
    assert!(quit, "expected app.quit to stop control stream");

    let out_str = String::from_utf8(output).expect("valid UTF-8 control responses");
    let responses: Vec<Value> =
        out_str.lines().filter(|l| !l.trim().is_empty()).map(|l| serde_json::from_str::<Value>(l).expect("parse response JSON")).collect();
    assert_eq!(responses.len(), 5, "expected 5 control responses");

    let data_resp = &responses[1];
    assert_eq!(data_resp["ok"], json!(true), "data response: {data_resp}");
    let data_res = &data_resp["result"];
    assert_eq!(data_res["rows"], json!(250));
    assert_eq!(data_res["csv_preview_truncated"], json!(true));
    let csv_preview = data_res["csv_preview"].as_str().expect("csv_preview");
    assert!(csv_preview.len() <= 65_536, "control_io csv_preview exceeded 64 KiB cap: {}", csv_preview.len());
    assert!(csv_preview.lines().count() <= 101, "control_io csv_preview exceeded 100 data rows: {}", csv_preview.lines().count());

    let result_resp = &responses[2];
    assert_eq!(result_resp["ok"], json!(true), "result response: {result_resp}");
    let res_obj = &result_resp["result"];
    assert_eq!(res_obj["tabs"], json!(35));
    assert_eq!(res_obj["tabs_truncated"], json!(true));
    let tabs = res_obj["tabs_data"].as_array().expect("tabs_data array");
    assert_eq!(tabs.len(), 32);
    assert!(tabs[0]["rows"].as_array().map(Vec::len).unwrap_or(999) <= 100);
    assert!(tabs[1]["column_headers"].as_array().map(Vec::len).unwrap_or(999) <= 64);
    assert_eq!(res_obj["checklist"], json!(150));
    assert_eq!(res_obj["checklist_truncated"], json!(true));
    assert_eq!(res_obj["checklist_entries"].as_array().map(Vec::len), Some(128));
    assert_eq!(res_obj["scalars"], json!(2200));
    assert_eq!(res_obj["scalars_truncated"], json!(true));
    assert_eq!(res_obj["scalars_data"].as_array().map(Vec::len), Some(2048));

    let summary_resp = &responses[3];
    assert_eq!(summary_resp["ok"], json!(true), "summary response: {summary_resp}");
    let result_sheets = summary_resp["result"]["result_sheets"].as_array().expect("result_sheets summary");
    assert_eq!(result_sheets.len(), 1);
    assert_eq!(result_sheets[0]["tabs"], json!(35));
    assert_eq!(result_sheets[0]["scalars"], json!(2200));
}

#[test]
fn fa_sec21_06_filesystem_write_commands_do_not_precreate_empty_dirs_on_failure() {
    let dir = TempDir::new("sec21-06").unwrap();
    let wd = dir.path().join("workdir");
    fs::create_dir_all(&wd).expect("create workdir");
    let wd_str = wd.display().to_string();

    // 1. Failing `run` command (`result.generateReport` on non-existent sheet_id) must NOT create `never_run/`.
    let script_path = dir.path().join("fail_run.ndjson");
    let script_line = json!({
        "command": "result.generateReport",
        "params": {
            "result_sheet_id": "missing_result",
            "path": "never_run/nested/report.md"
        }
    });
    fs::write(&script_path, format!("{script_line}\n")).expect("write run script");
    let script_str = script_path.display().to_string();
    let run_fail = run_cli_output(&["run", &script_str, "--workdir", &wd_str]);
    assert!(!run_fail.status.success(), "failing `run` must exit non-zero");
    assert!(!wd.join("never_run").exists(), "`run` prematurely created parent dir on failed command");

    // 2. Failing `batch` command (`export.svg` on non-existent graph) must NOT create `never_batch/`.
    let batch_fail_path = dir.path().join("fail_batch.json");
    let batch_fail = json!({
        "schema": "curvebook.batch.v1",
        "commands": [
            {
                "cmd": "export.svg",
                "params": {
                    "sheet_id": "missing_graph",
                    "path": "never_batch/nested/fig.svg"
                }
            }
        ],
        "exports": []
    });
    fs::write(&batch_fail_path, serde_json::to_vec_pretty(&batch_fail).expect("json")).expect("write fail batch");
    let batch_fail_str = batch_fail_path.display().to_string();
    let batch_out = run_cli_output(&["batch", &batch_fail_str, "--workdir", &wd_str]);
    assert!(!batch_out.status.success(), "failing `batch` must exit non-zero");
    assert!(!wd.join("never_batch").exists(), "`batch` prematurely created parent dir on failed command");

    // 3. Failing direct CLI command (`export.svg`) must NOT create `never_direct/`.
    let direct_fail = run_cli_output(&["export.svg", "--workdir", &wd_str, "--sheet-id", "missing_graph", "--path", "never_direct/nested/fig.svg"]);
    assert!(!direct_fail.status.success(), "failing direct CLI command must exit non-zero");
    assert!(!wd.join("never_direct").exists(), "direct command prematurely created parent dir on failed command");

    // 4. Successful `project.save` with alias `file_path` inside `--workdir` creates nested dir atomically on success.
    let batch_ok_path = dir.path().join("ok_batch.json");
    let batch_ok = json!({
        "schema": "curvebook.batch.v1",
        "commands": [
            {
                "cmd": "sheet.createData",
                "params": { "sheet_id": "tbl_ok", "title": "OK", "kind": "xy" }
            },
            {
                "cmd": "project.save",
                "params": { "file_path": "saved_ok/sub/out.curvebook" }
            }
        ],
        "exports": []
    });
    fs::write(&batch_ok_path, serde_json::to_vec_pretty(&batch_ok).expect("json")).expect("write ok batch");
    let batch_ok_str = batch_ok_path.display().to_string();
    let ok_out = run_cli_output(&["batch", &batch_ok_str, "--workdir", &wd_str]);
    assert!(
        ok_out.status.success(),
        "valid batch with nested project.save failed: stdout={}, stderr={}",
        String::from_utf8_lossy(&ok_out.stdout),
        String::from_utf8_lossy(&ok_out.stderr)
    );
    assert!(wd.join("saved_ok/sub/out.curvebook").is_file(), "valid project.save must atomically write nested archive");
}

#[test]
fn cli_write_guard_refuses_cross_format_overwrite_and_readonly_target() {
    let base = TempDir::new("cli-write-guard").expect("temp dir");
    let wd = base.child("workdir");
    fs::create_dir_all(&wd).expect("create workdir");
    let wd_str = wd.display().to_string();
    let project_path = wd.join("study.curvebook");

    // 1. Seed a valid saved project via CLI batch.
    let seed_batch = json!({
        "schema": "curvebook.batch.v1",
        "commands": [
            { "cmd": "sheet.createData", "params": { "sheet_id": "d1", "kind": "column", "rows": 2, "cols": 1 } },
            { "cmd": "table.setCells", "params": { "sheet_id": "d1", "edits": [{ "row": 0, "col": 0, "value": 10.0 }] } },
            { "cmd": "project.save", "params": { "path": "study.curvebook" } }
        ],
        "exports": []
    });
    let seed_script = base.child("seed.json");
    fs::write(&seed_script, serde_json::to_vec_pretty(&seed_batch).expect("json")).expect("write seed");
    let seed_out = run_cli_output(&["batch", &seed_script.display().to_string(), "--workdir", &wd_str]);
    assert!(seed_out.status.success(), "seed batch failed: {}", String::from_utf8_lossy(&seed_out.stderr));
    let original_bytes = fs::read(&project_path).expect("read study.curvebook");

    // 2. CLI `export` refuses overwriting a `.curvebook` archive with CSV.
    let cross_out = run_cli_output(&[
        "export",
        &project_path.display().to_string(),
        "--format",
        "csv",
        "--sheet",
        "d1",
        "--out",
        &project_path.display().to_string(),
    ]);
    assert!(!cross_out.status.success(), "CLI export must refuse overwriting .curvebook archive");
    assert_eq!(fs::read(&project_path).expect("read after refused export"), original_bytes);

    // 3. CLI `batch` refuses overwriting a read-only project file (CB-181).
    let mut perms = fs::metadata(&project_path).expect("metadata").permissions();
    perms.set_readonly(true);
    fs::set_permissions(&project_path, perms).expect("set readonly");

    let ro_batch = json!({
        "schema": "curvebook.batch.v1",
        "commands": [
            { "cmd": "project.open", "params": { "path": "study.curvebook" } },
            { "cmd": "table.setCells", "params": { "sheet_id": "d1", "edits": [{ "row": 1, "col": 0, "value": 20.0 }] } },
            { "cmd": "project.save", "params": { "path": "study.curvebook" } }
        ],
        "exports": []
    });
    let ro_script = base.child("ro.json");
    fs::write(&ro_script, serde_json::to_vec_pretty(&ro_batch).expect("json")).expect("write ro");
    let ro_out = run_cli_output(&["batch", &ro_script.display().to_string(), "--workdir", &wd_str]);
    assert!(!ro_out.status.success(), "CLI batch must refuse saving over read-only target");
    assert_eq!(fs::read(&project_path).expect("read after refused ro save"), original_bytes);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = fs::set_permissions(&project_path, fs::Permissions::from_mode(0o644));
    }
}
