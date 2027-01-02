//! Cross-frontend `same-everywhere` parity guard across Engine, CLI Direct, CLI Batch, and MCP.
//!
//! Guards:
//! 1. Identical normalized `ProjectDocument`, analysis settings, scalar outputs, and CSV/JSON/SVG/PNG
//!    exports when executing the same multi-step scientific workflow via Engine `Session::execute`,
//!    CLI direct (`curvebook-cli <cmd>` using open-map flags + `--params-json`), CLI `batch`
//!    (`curvebook.batch.v1`), and MCP (`open_file` + `run_command`/`run_command_batch` + `export_file`).
//! 2. `cli_catalog.rs` and `batch_v1_schema()` parity against runtime CLI/batch parsers and committed
//!    `docs/schemas/batch-v1.schema.json`.
//! 3. Cross-surface refusal of inapplicable options, duplicate flags, conflicting canonical/deprecated
//!    aliases, extension mismatches, `--strict` on dirty native archives, and `bench --` separator.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use curvebook_doc::{AnalysisKind, AxisScale, CurveCalculusOp, ErrorCode, ProjectDocument, ResultStatus, SheetId, TableArchetype};
use curvebook_engine::Session;
use curvebook_format::schemas::{
    BATCH_MANIFEST_COMMAND_KEYS, BATCH_MANIFEST_EXPORT_KEYS, BATCH_MANIFEST_INPUT_KEYS, BATCH_MANIFEST_ROOT_KEYS, batch_v1_schema,
};
use curvebook_format::{BATCH_SCHEMA_V1, normalize_batch_manifest_v1_with_warnings, open_project_file, save_project_file};
use curvebook_mcp::{McpServerState, call_tool};
use serde_json::{Value, json};

use crate::common::{CliHarness, TempDir, TestResult};

const DOSE_CSV: &str = "Dose,Resp\n1,2.0\n2,4.1\n3,5.9\n4,8.2\n5,9.8\n";
const GROUPS_TSV: &str = "\"Ctrl, A\"\t\"Treat, B\"\n10.0\t15.0\n12.0\t18.0\n11.0\t17.0\n13.0\t19.0\n";

struct FrontendOutputs {
    doc: ProjectDocument,
    csv_bytes: Vec<u8>,
    json_val: Value,
    svg_bytes: Vec<u8>,
    png_dims: (u32, u32),
    tiff_meta: (u32, u32, u16),
}

fn png_dimensions(bytes: &[u8]) -> Result<(u32, u32), String> {
    if bytes.len() < 24 || &bytes[0..8] != b"\x89PNG\r\n\x1a\n" {
        return Err(format!("invalid PNG header ({} bytes)", bytes.len()));
    }
    let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    Ok((w, h))
}

fn tiff_dims_and_compression(bytes: &[u8]) -> Result<(u32, u32, u16), String> {
    if bytes.len() < 10 || &bytes[0..4] != b"II*\0" {
        return Err(format!("invalid little-endian TIFF header ({} bytes)", bytes.len()));
    }
    let ifd_off = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize;
    if bytes.len() < ifd_off + 2 {
        return Err(String::from("truncated TIFF IFD"));
    }
    let count = u16::from_le_bytes([bytes[ifd_off], bytes[ifd_off + 1]]) as usize;
    let mut width = None;
    let mut height = None;
    let mut compression = None;
    for i in 0..count {
        let pos = ifd_off + 2 + i * 12;
        if bytes.len() < pos + 12 {
            return Err(String::from("truncated TIFF IFD entry"));
        }
        let tag = u16::from_le_bytes([bytes[pos], bytes[pos + 1]]);
        let val_u32 = u32::from_le_bytes([bytes[pos + 8], bytes[pos + 9], bytes[pos + 10], bytes[pos + 11]]);
        let val_u16 = u16::from_le_bytes([bytes[pos + 8], bytes[pos + 9]]);
        match tag {
            256 => width = Some(val_u32),
            257 => height = Some(val_u32),
            259 => compression = Some(val_u16),
            _ => {}
        }
    }
    Ok((
        width.ok_or("TIFF missing ImageWidth tag")?,
        height.ok_or("TIFF missing ImageLength tag")?,
        compression.ok_or("TIFF missing Compression tag")?,
    ))
}

fn normalized_doc_summary(doc: &ProjectDocument) -> Result<Value, String> {
    let mut data_sheets = BTreeMap::new();
    for ds in &doc.data_sheets {
        data_sheets.insert(
            ds.id.as_str().to_owned(),
            json!({
                "kind": format!("{:?}", ds.kind()),
                "table": serde_json::to_value(&ds.archetype).map_err(|e| e.to_string())?,
            }),
        );
    }

    let mut info_constants = BTreeMap::new();
    for info in &doc.info_sheets {
        let mut pairs = BTreeMap::new();
        for c in &info.constants {
            pairs.insert(c.name.clone(), serde_json::to_value(&c.value).map_err(|e| e.to_string())?);
        }
        info_constants.insert(info.id.as_str().to_owned(), json!(pairs));
    }

    let mut results = BTreeMap::new();
    for rs in &doc.result_sheets {
        let mut scalars = BTreeMap::new();
        for s in &rs.scalars {
            // Round to 9 decimal places for cross-serialization stability.
            let val = if s.value.is_finite() { json!((s.value * 1e9).round() / 1e9) } else { json!(format!("{}", s.value)) };
            scalars.insert(s.key.clone(), val);
        }
        results.insert(
            rs.id.as_str().to_owned(),
            json!({
                "status": format!("{:?}", rs.status),
                "kind": serde_json::to_value(&rs.analysis.kind).map_err(|e| e.to_string())?,
                "scalars": scalars,
            }),
        );
    }

    let mut graphs = BTreeMap::new();
    for gs in &doc.graph_sheets {
        let x_scale = gs.spec.x_axis.segments.first().map(|seg| format!("{:?}", seg.scale));
        graphs.insert(
            gs.id.as_str().to_owned(),
            json!({
                "title": gs.title,
                "kind": format!("{:?}", gs.spec.kind),
                "x_scale": x_scale,
                "series_count": gs.spec.series.len(),
            }),
        );
    }

    Ok(json!({
        "data_sheets": data_sheets,
        "info_constants": info_constants,
        "results": results,
        "graphs": graphs,
    }))
}

fn run_engine_workflow(dir: &Path) -> Result<FrontendOutputs, String> {
    let mut session = Session::new_without_undo();
    let steps: Vec<(&str, Value)> = vec![
        ("table.importCsv", json!({ "sheet_id": "xy_1", "archetype": "xy", "csv": DOSE_CSV })),
        ("table.importCsv", json!({ "sheet_id": "col_1", "archetype": "column", "csv": GROUPS_TSV, "delimiter": "\t" })),
        ("table.setCell", json!({ "sheet_id": "xy_1", "row": 0, "col": 0, "value": 2.1 })),
        ("info.create", json!({ "sheet_id": "info_1", "title": "Study Info" })),
        ("info.setConstant", json!({ "sheet_id": "info_1", "name": "Batch", "value": "Lot-42" })),
        // Decision D6: omitted `sheet_id` targets the sole InfoSheet identically across all frontends.
        ("info.setConstant", json!({ "name": "Operator", "value": "Ada" })),
        (
            "stats.run",
            json!({ "sheet_id": "res_welch", "source_sheet_id": "col_1", "kind": "welch_t", "confidence_percent": 99.0, "two_tailed": false }),
        ),
        (
            "fit.run",
            json!({
                "sheet_id": "res_fit",
                "source_sheet_id": "xy_1",
                "kind": "linear",
                "deming_model_ii": true,
                "deming_error": { "VarianceRatio": { "lambda": 2.0 } }
            }),
        ),
        ("transform.run", json!({ "sheet_id": "res_deriv", "source_sheet_id": "xy_1", "kind": "curve_calculus", "operation": "first_derivative" })),
        ("analysis.updateParams", json!({ "sheet_id": "res_deriv", "operation": "second_derivative" })),
        ("graph.create", json!({ "sheet_id": "g_1", "data_sheet_id": "xy_1", "title": "Dose Response" })),
        ("graph.setAxes", json!({ "sheet_id": "g_1", "x_axis": { "scale": "log10" } })),
    ];
    for (cmd, params) in steps {
        session.execute(cmd, params).map_err(|e| format!("engine `{cmd}`: {e}"))?;
    }

    // Export via real Engine commands (all defaults: 300 DPI PNG/TIFF, Deflate TIFF, precision 3 SVG).
    let csv_out = dir.join("engine_welch.csv");
    let json_out = dir.join("engine_fit.json");
    let svg_out = dir.join("engine_g1.svg");
    let png_out = dir.join("engine_g1.png");
    let tiff_out = dir.join("engine_g1.tiff");
    session
        .execute("analysis.exportCsv", json!({ "sheet_id": "res_welch", "path": CliHarness::path_str(&csv_out)? }))
        .map_err(|e| format!("engine analysis.exportCsv: {e}"))?;
    session
        .execute("analysis.exportJson", json!({ "sheet_id": "res_fit", "path": CliHarness::path_str(&json_out)? }))
        .map_err(|e| format!("engine analysis.exportJson: {e}"))?;
    session
        .execute("export.svg", json!({ "sheet_id": "g_1", "path": CliHarness::path_str(&svg_out)? }))
        .map_err(|e| format!("engine export.svg: {e}"))?;
    session
        .execute("export.png", json!({ "sheet_id": "g_1", "path": CliHarness::path_str(&png_out)? }))
        .map_err(|e| format!("engine export.png: {e}"))?;
    session
        .execute("export.tiff", json!({ "sheet_id": "g_1", "path": CliHarness::path_str(&tiff_out)? }))
        .map_err(|e| format!("engine export.tiff: {e}"))?;

    let doc = session.document().clone();
    let csv_bytes = fs::read(&csv_out).map_err(|e| e.to_string())?;
    let json_val: Value = serde_json::from_slice(&fs::read(&json_out).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let svg_bytes = fs::read(&svg_out).map_err(|e| e.to_string())?;
    let png_dims = png_dimensions(&fs::read(&png_out).map_err(|e| e.to_string())?)?;
    let tiff_meta = tiff_dims_and_compression(&fs::read(&tiff_out).map_err(|e| e.to_string())?)?;
    save_project_file(&dir.join("engine.curvebook"), &doc).map_err(|e| e.to_string())?;
    Ok(FrontendOutputs { doc, csv_bytes, json_val, svg_bytes, png_dims, tiff_meta })
}

fn run_cli_direct_workflow(dir: &Path) -> Result<FrontendOutputs, String> {
    let wd = CliHarness::path_str(dir)?;
    let dose_path = dir.join("dose.csv");
    let groups_path = dir.join("groups.tsv");
    fs::write(&dose_path, DOSE_CSV).map_err(|e| e.to_string())?;
    fs::write(&groups_path, GROUPS_TSV).map_err(|e| e.to_string())?;
    let proj = "direct.curvebook";

    // Step 1: import CSV into new project
    CliHarness::run_ok_json(&[
        "table.importCsv",
        "--workdir",
        wd,
        "--out",
        proj,
        "--sheet-id",
        "xy_1",
        "--archetype",
        "xy",
        "--path",
        "dose.csv",
        "--json",
    ])?;
    // Step 2: import TSV with explicit tab delimiter
    CliHarness::run_ok_json(&[
        "table.importCsv",
        "--workdir",
        wd,
        "--in",
        proj,
        "--out",
        proj,
        "--sheet-id",
        "col_1",
        "--archetype",
        "column",
        "--path",
        "groups.tsv",
        "--delimiter",
        "tab",
        "--json",
    ])?;
    // Step 3: edit cell
    CliHarness::run_ok_json(&[
        "table.setCell",
        "--workdir",
        wd,
        "--in",
        proj,
        "--out",
        proj,
        "--sheet-id",
        "xy_1",
        "--row",
        "0",
        "--col",
        "0",
        "--value",
        "2.1",
        "--json",
    ])?;
    // Step 4: info sheet & constant
    CliHarness::run_ok_json(&[
        "info.create",
        "--workdir",
        wd,
        "--in",
        proj,
        "--out",
        proj,
        "--sheet-id",
        "info_1",
        "--title",
        "Study Info",
        "--json",
    ])?;
    CliHarness::run_ok_json(&[
        "info.setConstant",
        "--workdir",
        wd,
        "--in",
        proj,
        "--out",
        proj,
        "--sheet-id",
        "info_1",
        "--name",
        "Batch",
        "--value",
        "Lot-42",
        "--json",
    ])?;
    // Decision D6: omitted `--sheet-id` targets the sole InfoSheet via Engine.
    CliHarness::run_ok_json(&["info.setConstant", "--workdir", wd, "--in", proj, "--out", proj, "--name", "Operator", "--value", "Ada", "--json"])?;
    // Step 5: open-map flags on stats.run!
    CliHarness::run_ok_json(&[
        "stats.run",
        "--workdir",
        wd,
        "--in",
        proj,
        "--out",
        proj,
        "--sheet-id",
        "res_welch",
        "--source-sheet-id",
        "col_1",
        "--kind",
        "welch_t",
        "--confidence-percent",
        "99.0",
        "--no-two-tailed",
        "--json",
    ])?;
    // Step 6: --params-json on fit.run!
    CliHarness::run_ok_json(&[
        "fit.run",
        "--workdir",
        wd,
        "--in",
        proj,
        "--out",
        proj,
        "--params-json",
        r#"{"sheet_id":"res_fit","source_sheet_id":"xy_1","kind":"linear","deming_model_ii":true,"deming_error":{"VarianceRatio":{"lambda":2.0}}}"#,
        "--json",
    ])?;
    // Step 7: open-map flags on transform.run + analysis.updateParams with `operation` (no `kind`)!
    CliHarness::run_ok_json(&[
        "transform.run",
        "--workdir",
        wd,
        "--in",
        proj,
        "--out",
        proj,
        "--sheet-id",
        "res_deriv",
        "--source-sheet-id",
        "xy_1",
        "--kind",
        "curve_calculus",
        "--operation",
        "first_derivative",
        "--json",
    ])?;
    CliHarness::run_ok_json(&[
        "analysis.updateParams",
        "--workdir",
        wd,
        "--in",
        proj,
        "--out",
        proj,
        "--sheet-id",
        "res_deriv",
        "--operation",
        "second_derivative",
        "--json",
    ])?;
    // Step 8: graph.create + open-map graph.setAxes!
    CliHarness::run_ok_json(&[
        "graph.create",
        "--workdir",
        wd,
        "--in",
        proj,
        "--out",
        proj,
        "--sheet-id",
        "g_1",
        "--data-sheet-id",
        "xy_1",
        "--title",
        "Dose Response",
        "--json",
    ])?;
    CliHarness::run_ok_json(&[
        "graph.setAxes",
        "--workdir",
        wd,
        "--in",
        proj,
        "--out",
        proj,
        "--sheet-id",
        "g_1",
        "--x-axis",
        r#"{"scale":"log10"}"#,
        "--json",
    ])?;

    let proj_abs = dir.join(proj);
    let proj_str = CliHarness::path_str(&proj_abs)?;
    let csv_out = dir.join("direct_welch.csv");
    let json_out = dir.join("direct_fit.json");
    let svg_out = dir.join("direct_g1.svg");
    let png_out = dir.join("direct_g1.png");
    let tiff_out = dir.join("direct_g1.tiff");
    CliHarness::run_ok_json(&["export", proj_str, CliHarness::path_str(&csv_out)?, "--sheet", "res_welch", "--json"])?;
    CliHarness::run_ok_json(&["export", proj_str, CliHarness::path_str(&json_out)?, "--sheet", "res_fit", "--json"])?;
    CliHarness::run_ok_json(&["export", proj_str, CliHarness::path_str(&svg_out)?, "--sheet", "g_1", "--json"])?;
    CliHarness::run_ok_json(&["export", proj_str, CliHarness::path_str(&png_out)?, "--sheet", "g_1", "--json"])?;
    CliHarness::run_ok_json(&["export", proj_str, CliHarness::path_str(&tiff_out)?, "--sheet", "g_1", "--json"])?;

    let doc = open_project_file(&proj_abs).map_err(|e| e.to_string())?;
    let csv_bytes = fs::read(&csv_out).map_err(|e| e.to_string())?;
    let json_val: Value = serde_json::from_slice(&fs::read(&json_out).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let svg_bytes = fs::read(&svg_out).map_err(|e| e.to_string())?;
    let png_dims = png_dimensions(&fs::read(&png_out).map_err(|e| e.to_string())?)?;
    let tiff_meta = tiff_dims_and_compression(&fs::read(&tiff_out).map_err(|e| e.to_string())?)?;
    Ok(FrontendOutputs { doc, csv_bytes, json_val, svg_bytes, png_dims, tiff_meta })
}

fn run_batch_workflow(dir: &Path) -> Result<FrontendOutputs, String> {
    let wd = CliHarness::path_str(dir)?;
    fs::write(dir.join("dose.csv"), DOSE_CSV).map_err(|e| e.to_string())?;
    fs::write(dir.join("groups.tsv"), GROUPS_TSV).map_err(|e| e.to_string())?;

    // Uses `tsv` key WITHOUT explicit delimiter (verifies #52 #16 auto-tab delimiter)
    // and `strict: true` on exports (verifies #52 #15 `strict` accepted in schema & manifest).
    let manifest = json!({
        "schema": BATCH_SCHEMA_V1,
        "inputs": [
            { "csv": "dose.csv", "sheet": "xy_1", "kind": "xy" },
            { "tsv": "groups.tsv", "sheet": "col_1", "kind": "column" }
        ],
        "commands": [
            { "cmd": "table.setCell", "params": { "sheet_id": "xy_1", "row": 0, "col": 0, "value": 2.1 } },
            { "cmd": "info.create", "params": { "sheet_id": "info_1", "title": "Study Info" } },
            { "cmd": "info.setConstant", "params": { "sheet_id": "info_1", "name": "Batch", "value": "Lot-42" } },
            { "cmd": "info.setConstant", "params": { "name": "Operator", "value": "Ada" } },
            { "cmd": "stats.run", "params": { "sheet_id": "res_welch", "source_sheet_id": "col_1", "kind": "welch_t", "confidence_percent": 99.0, "two_tailed": false } },
            { "cmd": "fit.run", "params": { "sheet_id": "res_fit", "source_sheet_id": "xy_1", "kind": "linear", "deming_model_ii": true, "deming_error": { "VarianceRatio": { "lambda": 2.0 } } } },
            { "cmd": "transform.run", "params": { "sheet_id": "res_deriv", "source_sheet_id": "xy_1", "kind": "curve_calculus", "operation": "first_derivative" } },
            { "cmd": "analysis.updateParams", "params": { "sheet_id": "res_deriv", "operation": "second_derivative" } },
            { "cmd": "graph.create", "params": { "sheet_id": "g_1", "data_sheet_id": "xy_1", "title": "Dose Response" } },
            { "cmd": "graph.setAxes", "params": { "sheet_id": "g_1", "x_axis": { "scale": "log10" } } }
        ],
        "exports": [
            { "out": "batch.curvebook", "strict": true },
            { "out": "batch_welch.csv", "sheet": "res_welch", "strict": true },
            { "out": "batch_fit.json", "sheet": "res_fit", "strict": true },
            { "out": "batch_g1.svg", "sheet": "g_1", "strict": true },
            { "out": "batch_g1.png", "sheet": "g_1" },
            { "out": "batch_g1.tiff", "sheet": "g_1" }
        ]
    });
    let manifest_path = dir.join("workflow.batch.json");
    fs::write(&manifest_path, serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let out = CliHarness::run_ok_json(&["batch", CliHarness::path_str(&manifest_path)?, "--workdir", wd, "--json"])?;
    assert_eq!(out["ok"], json!(true));
    assert_eq!(out["exports_written"], json!(6));

    let doc = open_project_file(&dir.join("batch.curvebook")).map_err(|e| e.to_string())?;
    let csv_bytes = fs::read(dir.join("batch_welch.csv")).map_err(|e| e.to_string())?;
    let json_val: Value = serde_json::from_slice(&fs::read(dir.join("batch_fit.json")).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let svg_bytes = fs::read(dir.join("batch_g1.svg")).map_err(|e| e.to_string())?;
    let png_dims = png_dimensions(&fs::read(dir.join("batch_g1.png")).map_err(|e| e.to_string())?)?;
    let tiff_meta = tiff_dims_and_compression(&fs::read(dir.join("batch_g1.tiff")).map_err(|e| e.to_string())?)?;
    Ok(FrontendOutputs { doc, csv_bytes, json_val, svg_bytes, png_dims, tiff_meta })
}

fn mcp_ok(state: &mut McpServerState, tool: &str, args: Value) -> Result<Value, String> {
    let res = call_tool(state, tool, args).map_err(|e| format!("MCP `{tool}` error: {e:?}"))?;
    if res.is_error {
        return Err(format!("MCP `{tool}` returned is_error: {:?}", res.structured_content));
    }
    Ok(res.structured_content.unwrap_or(Value::Null))
}

fn run_mcp_workflow(dir: &Path) -> Result<FrontendOutputs, String> {
    fs::write(dir.join("dose.csv"), DOSE_CSV).map_err(|e| e.to_string())?;
    fs::write(dir.join("groups.tsv"), GROUPS_TSV).map_err(|e| e.to_string())?;
    let mut state = McpServerState::with_workdir(dir).map_err(|e| format!("mcp workdir: {e}"))?;

    mcp_ok(&mut state, "open_file", json!({ "path": "dose.csv", "sheet_id": "xy_1", "target_kind": "xy" }))?;
    mcp_ok(&mut state, "open_file", json!({ "path": "groups.tsv", "append": true, "sheet_id": "col_1", "target_kind": "column" }))?;
    mcp_ok(
        &mut state,
        "run_command_batch",
        json!({
            "atomic": true,
            "commands": [
                { "command_id": "table.setCell", "params": { "sheet_id": "xy_1", "row": 0, "col": 0, "value": 2.1 } },
                { "command_id": "info.create", "params": { "sheet_id": "info_1", "title": "Study Info" } },
                { "command_id": "info.setConstant", "params": { "sheet_id": "info_1", "name": "Batch", "value": "Lot-42" } },
                { "command_id": "info.setConstant", "params": { "name": "Operator", "value": "Ada" } },
                { "command_id": "stats.run", "params": { "sheet_id": "res_welch", "source_sheet_id": "col_1", "kind": "welch_t", "confidence_percent": 99.0, "two_tailed": false } },
                { "command_id": "fit.run", "params": { "sheet_id": "res_fit", "source_sheet_id": "xy_1", "kind": "linear", "deming_model_ii": true, "deming_error": { "VarianceRatio": { "lambda": 2.0 } } } },
                { "command_id": "transform.run", "params": { "sheet_id": "res_deriv", "source_sheet_id": "xy_1", "kind": "curve_calculus", "operation": "first_derivative" } },
                { "command_id": "analysis.updateParams", "params": { "sheet_id": "res_deriv", "operation": "second_derivative" } },
                { "command_id": "graph.create", "params": { "sheet_id": "g_1", "data_sheet_id": "xy_1", "title": "Dose Response" } },
                { "command_id": "graph.setAxes", "params": { "sheet_id": "g_1", "x_axis": { "scale": "log10" } } }
            ]
        }),
    )?;

    mcp_ok(&mut state, "export_file", json!({ "format": "csv", "sheet_id": "res_welch", "output_path": "mcp_welch.csv" }))?;
    mcp_ok(&mut state, "export_file", json!({ "format": "json", "sheet_id": "res_fit", "output_path": "mcp_fit.json" }))?;
    mcp_ok(&mut state, "export_file", json!({ "format": "svg", "sheet_id": "g_1", "output_path": "mcp_g1.svg" }))?;
    mcp_ok(&mut state, "export_file", json!({ "format": "png", "sheet_id": "g_1", "output_path": "mcp_g1.png" }))?;
    mcp_ok(&mut state, "export_file", json!({ "format": "tiff", "sheet_id": "g_1", "output_path": "mcp_g1.tiff" }))?;

    let doc = state.session().document().clone();
    let csv_bytes = fs::read(dir.join("mcp_welch.csv")).map_err(|e| e.to_string())?;
    let json_val: Value = serde_json::from_slice(&fs::read(dir.join("mcp_fit.json")).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let svg_bytes = fs::read(dir.join("mcp_g1.svg")).map_err(|e| e.to_string())?;
    let png_dims = png_dimensions(&fs::read(dir.join("mcp_g1.png")).map_err(|e| e.to_string())?)?;
    let tiff_meta = tiff_dims_and_compression(&fs::read(dir.join("mcp_g1.tiff")).map_err(|e| e.to_string())?)?;
    Ok(FrontendOutputs { doc, csv_bytes, json_val, svg_bytes, png_dims, tiff_meta })
}

#[test]
fn workflow_same_everywhere_engine_cli_batch_mcp() -> TestResult {
    let eng_dir = TempDir::new("parity-engine")?;
    let cli_dir = TempDir::new("parity-cli")?;
    let batch_dir = TempDir::new("parity-batch")?;
    let mcp_dir = TempDir::new("parity-mcp")?;

    let eng = run_engine_workflow(eng_dir.path())?;
    let cli = run_cli_direct_workflow(cli_dir.path())?;
    let batch = run_batch_workflow(batch_dir.path())?;
    let mcp = run_mcp_workflow(mcp_dir.path())?;

    // Verify comma-bearing TSV header remained intact as 2 columns (`Ctrl, A` and `Treat, B`).
    let col_sheet = batch.doc.data_sheet(&SheetId::new("col_1")).ok_or("missing col_1 in batch doc")?;
    let TableArchetype::Column(col_table) = &col_sheet.archetype else {
        return Err(format!("expected Column table for col_1, got {:?}", col_sheet.kind()));
    };
    let titles: Vec<&str> = col_table.data_sets.iter().map(|ds| ds.title.as_str()).collect();
    assert_eq!(titles, vec!["Ctrl, A", "Treat, B"]);
    // Verify open-map graph.setAxes persisted Log10 scale across all frontends.
    let graph = cli.doc.graph_sheet(&SheetId::new("g_1")).ok_or("missing g_1 in cli doc")?;
    assert_eq!(graph.spec.x_axis.segments.first().map(|s| s.scale), Some(AxisScale::Log10));
    // Verify `analysis.updateParams` without `kind` preserved `operation` in batch normalization
    // and updated `res_deriv` to `SecondDerivative` across every frontend.
    let deriv_sheet = batch.doc.result_sheet(&SheetId::new("res_deriv")).ok_or("missing res_deriv in batch doc")?;
    let AnalysisKind::CurveCalculus(deriv_spec) = &deriv_sheet.analysis.kind else {
        return Err(format!("expected CurveCalculus for res_deriv, got {:?}", deriv_sheet.analysis.kind));
    };
    assert_eq!(deriv_spec.operation, CurveCalculusOp::SecondDerivative);

    // Also verify batch normalization preserves `operation`, `preset`, and `iterations` on
    // kind-less `analysis.updateParams` (both flat and nested `params`) and PascalCase kinds.
    let mut norm_probe = json!({
        "schema": BATCH_SCHEMA_V1,
        "commands": [
            { "cmd": "transform.run", "params": { "sheet_id": "rb", "source_sheet_id": "xy_1", "kind": "RemoveBaseline", "operation": "Difference" } },
            { "cmd": "stats.run", "params": { "sheet_id": "mc", "source_sheet_id": "xy_1", "kind": "MonteCarloSimulation", "iterations": 100 } },
            { "cmd": "analysis.updateParams", "params": { "sheet_id": "rb", "operation": "Ratio" } },
            { "cmd": "analysis.updateParams", "params": { "sheet_id": "mc", "params": { "iterations": 250 } } }
        ]
    });
    let norm_warnings = normalize_batch_manifest_v1_with_warnings(&mut norm_probe).map_err(|e| e.to_string())?;
    assert!(norm_warnings.is_empty(), "expected zero alias warnings, got {norm_warnings:?}");
    assert_eq!(norm_probe["commands"][0]["params"]["operation"], json!("Difference"));
    assert_eq!(norm_probe["commands"][1]["params"]["iterations"], json!(100));
    assert_eq!(norm_probe["commands"][2]["params"]["operation"], json!("Ratio"));
    assert_eq!(norm_probe["commands"][3]["params"]["params"]["iterations"], json!(250));

    let eng_summary = normalized_doc_summary(&eng.doc)?;
    // Decision D6: omitted-sheet_id `info.setConstant` wrote `Operator = Ada` on `info_1`.
    assert_eq!(eng_summary["info_constants"]["info_1"]["Operator"], json!({ "Text": "Ada" }));
    // Decision D4: default 252x180 pt PNG & TIFF exports use 300 DPI (1050x750 px) + Deflate (tag 8).
    assert_eq!(eng.png_dims, (1050, 750), "default PNG dimensions must reflect 300 DPI");
    assert_eq!(eng.tiff_meta, (1050, 750, 8), "default TIFF must use 300 DPI + Deflate (tag 8)");
    for (label, other) in [("cli_direct", &cli), ("cli_batch", &batch), ("mcp", &mcp)] {
        let other_summary = normalized_doc_summary(&other.doc)?;
        assert_eq!(other_summary, eng_summary, "document parity mismatch for {label}");
        assert_eq!(other.csv_bytes, eng.csv_bytes, "CSV export parity mismatch for {label}");
        assert_eq!(other.json_val, eng.json_val, "JSON export parity mismatch for {label}");
        assert_eq!(other.svg_bytes, eng.svg_bytes, "SVG export parity mismatch for {label}");
        assert_eq!(other.png_dims, eng.png_dims, "default PNG dimension parity mismatch for {label}");
        assert_eq!(other.tiff_meta, eng.tiff_meta, "default TIFF dimension/compression parity mismatch for {label}");
    }
    Ok(())
}

#[test]
fn cli_catalog_and_batch_schema_match_parsers() -> TestResult {
    // 1. Every `convert`/`export` flag accepted by runtime must be documented in `--help`.
    let required_export_flags = [
        "--out",
        "--format",
        "--experimental",
        "--sheet",
        "--xlsx-sheets",
        "--xlsx-range",
        "--xlsx-skip-rows",
        "--xlsx-fill-merged",
        "--xlsx-split-by-column",
        "--xlsx-row-match",
        "--xlsx-extract-preamble",
        "--xlsx-no-header",
        "--dpi",
        "--width-px",
        "--height-px",
        "--transparent-bg",
        "--grayscale",
        "--jpeg-quality",
        "--tiff-compression",
        "--svg-precision",
        "--svg-outline-text",
        "--pdf-color-space",
        "--pdf-version",
        "--pdf-outline-text",
        "--ttf-font",
        "--tidy",
        "--no-tidy",
        "--strict",
        "--json",
    ];
    for sub in ["convert", "export"] {
        let help = CliHarness::run_ok(&["help", sub], None)?;
        for flag in required_export_flags {
            assert!(help.contains(flag), "`help {sub}` missing documented flag `{flag}`:\n{help}");
        }
        assert!(help.contains("cbtemplate") && help.contains("jpg"), "`help {sub}` --format missing cbtemplate/jpg");
    }

    // 2. `info --help` must not falsely claim `.csv` or `.tsv` support (cmd_info sets allow_delimited = false).
    let info_help = CliHarness::run_ok(&["help", "info"], None)?;
    assert!(!info_help.contains(".csv"), "`help info` must not claim `.csv` support:\n{info_help}");
    assert!(!info_help.contains(".tsv"), "`help info` must not claim `.tsv` support:\n{info_help}");

    // 3. `direct-command --help` documents `--params-json`.
    let direct_help = CliHarness::run_ok(&["help", "direct-command"], None)?;
    assert!(direct_help.contains("--params-json"), "`help direct-command` missing `--params-json`:\n{direct_help}");

    // 4. `batch_v1_schema()` properties match key inventories 1-to-1 and include `strict`.
    let schema = batch_v1_schema();
    assert!(BATCH_MANIFEST_EXPORT_KEYS.contains(&"strict"), "BATCH_MANIFEST_EXPORT_KEYS must include `strict`");
    let root_keys: BTreeSet<&str> = schema["properties"].as_object().ok_or("root props")?.keys().map(String::as_str).collect();
    assert_eq!(root_keys, BATCH_MANIFEST_ROOT_KEYS.iter().copied().collect());
    for (def_name, expected) in
        [("BatchInput", BATCH_MANIFEST_INPUT_KEYS), ("BatchCommand", BATCH_MANIFEST_COMMAND_KEYS), ("BatchExport", BATCH_MANIFEST_EXPORT_KEYS)]
    {
        let actual: BTreeSet<&str> = schema["$defs"][def_name]["properties"].as_object().ok_or(def_name)?.keys().map(String::as_str).collect();
        assert_eq!(actual, expected.iter().copied().collect(), "schema mismatch for {def_name}");
    }

    // 5. Committed `docs/schemas/batch-v1.schema.json` matches `batch_v1_schema()`.
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().and_then(Path::parent).ok_or("repo root")?;
    let on_disk_raw = fs::read_to_string(repo_root.join("docs/schemas/batch-v1.schema.json")).map_err(|e| e.to_string())?;
    let on_disk: Value = serde_json::from_str(&on_disk_raw).map_err(|e| e.to_string())?;
    assert_eq!(on_disk, schema, "docs/schemas/batch-v1.schema.json is out of sync with batch_v1_schema()");
    Ok(())
}

#[test]
fn cross_surface_inapplicable_and_duplicate_option_refusals() -> TestResult {
    let dir = TempDir::new("parity-refusals")?;
    let wd = CliHarness::path_str(dir.path())?;
    fs::write(dir.child("data.csv"), DOSE_CSV).map_err(|e| e.to_string())?;

    // Build a project with one Dirty result sheet so `--strict` / `strict: true` refuses native archives.
    let mut dirty_session = Session::new_without_undo();
    dirty_session.execute("table.importCsv", json!({ "sheet_id": "d1", "archetype": "xy", "csv": DOSE_CSV })).map_err(|e| e.to_string())?;
    dirty_session.execute("stats.run", json!({ "sheet_id": "r1", "source_sheet_id": "d1", "kind": "descriptive" })).map_err(|e| e.to_string())?;
    dirty_session.execute("graph.create", json!({ "sheet_id": "g1", "data_sheet_id": "d1", "title": "G1" })).map_err(|e| e.to_string())?;
    let mut dirty_doc = dirty_session.document().clone();
    dirty_doc.result_sheets[0].status = ResultStatus::Dirty;
    let dirty_path = dir.child("dirty.curvebook");
    save_project_file(&dirty_path, &dirty_doc).map_err(|e| e.to_string())?;
    let dirty_str = CliHarness::path_str(&dirty_path)?;

    // 1. `--strict` on native archive refuses dirty project before writing bytes (CLI & Batch).
    let strict_cli_out = dir.child("strict_copy.curvebook");
    let res = CliHarness::run(&["convert", dirty_str, CliHarness::path_str(&strict_cli_out)?, "--strict", "--json"])?;
    assert_eq!(res.status.code(), Some(1), "strict native archive convert must fail: {}", String::from_utf8_lossy(&res.stdout));
    let payload: Value = serde_json::from_slice(&res.stdout).map_err(|e| e.to_string())?;
    assert_eq!(payload["error"]["code"], json!(ErrorCode::Conflict.as_str()));
    assert!(!strict_cli_out.exists(), "strict native archive must write zero bytes");

    let strict_batch = dir.child("strict_lossy.batch.json");
    fs::write(
        &strict_batch,
        serde_json::to_vec_pretty(&json!({
            "schema": BATCH_SCHEMA_V1,
            "project": "dirty.curvebook",
            "exports": [{ "out": "strict_batch.pzfx", "strict": true }]
        }))
        .map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let res_b = CliHarness::run(&["batch", CliHarness::path_str(&strict_batch)?, "--workdir", wd, "--json"])?;
    assert_eq!(res_b.status.code(), Some(1), "strict lossy batch export must fail: {}", String::from_utf8_lossy(&res_b.stdout));
    let payload_b: Value = serde_json::from_slice(&res_b.stdout).map_err(|e| e.to_string())?;
    assert_eq!(payload_b["error"]["code"], json!(ErrorCode::Conflict.as_str()));
    assert!(!dir.child("strict_batch.pzfx").exists(), "strict batch refusal must write zero bytes");

    // 2. Batch fail-fast refusals: whole-project `sheet` (JSON wording), explicit `false` on
    //    inapplicable booleans (incl. D8a-1 `transparent_bg: false`), duplicate canonical +
    //    deprecated aliases, and mismatched format/ext.
    let bad_manifests: [(&str, Value, &str); 11] = [
        (
            "whole_proj_sheet",
            json!({ "schema": BATCH_SCHEMA_V1, "project": "dirty.curvebook", "exports": [{ "out": "whole.curvebook", "sheet": "d1" }] }),
            "`sheet`",
        ),
        (
            "transparent_bg_false_pdf",
            json!({ "schema": BATCH_SCHEMA_V1, "project": "dirty.curvebook", "exports": [{ "out": "g.pdf", "transparent_bg": false }] }),
            "transparent_bg",
        ),
        (
            "transparent_bg_false_jpg",
            json!({ "schema": BATCH_SCHEMA_V1, "project": "dirty.curvebook", "exports": [{ "out": "g.jpg", "transparent_bg": false }] }),
            "transparent_bg",
        ),
        (
            "grayscale_false_svg",
            json!({ "schema": BATCH_SCHEMA_V1, "project": "dirty.curvebook", "exports": [{ "out": "g.svg", "grayscale": false }] }),
            "grayscale",
        ),
        (
            "svg_outline_false_png",
            json!({ "schema": BATCH_SCHEMA_V1, "project": "dirty.curvebook", "exports": [{ "out": "g.png", "svg_outline_text": false }] }),
            "svg_outline_text",
        ),
        (
            "pdf_outline_false_svg",
            json!({ "schema": BATCH_SCHEMA_V1, "project": "dirty.curvebook", "exports": [{ "out": "g.svg", "pdf_outline_text": false }] }),
            "pdf_outline_text",
        ),
        ("dup_input_path", json!({ "schema": BATCH_SCHEMA_V1, "inputs": [{ "csv": "data.csv", "path": "data.csv" }] }), "both"),
        (
            "dup_export_out",
            json!({ "schema": BATCH_SCHEMA_V1, "project": "dirty.curvebook", "exports": [{ "out": "a.svg", "path": "b.svg" }] }),
            "both",
        ),
        (
            "dup_cmd_alias",
            json!({ "schema": BATCH_SCHEMA_V1, "commands": [{ "cmd": "project.inspect", "command": "project.inspect" }] }),
            "conflicting duplicate",
        ),
        (
            "dup_sheet_alias",
            json!({ "schema": BATCH_SCHEMA_V1, "inputs": [{ "csv": "data.csv", "sheet": "d1", "sheetId": "d2" }] }),
            "conflicting duplicate",
        ),
        (
            "format_ext_mismatch",
            json!({ "schema": BATCH_SCHEMA_V1, "project": "dirty.curvebook", "exports": [{ "format": "svg", "out": "wrong.png" }] }),
            "does not match",
        ),
    ];
    for (label, manifest, expected_substr) in bad_manifests {
        let p = dir.child(&format!("bad_{label}.json"));
        fs::write(&p, serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        let out = CliHarness::run(&["batch", CliHarness::path_str(&p)?, "--workdir", wd, "--json"])?;
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert_eq!(out.status.code(), Some(2), "{label}: expected exit 2, got {:?}\n{stdout}", out.status.code());
        assert!(stdout.contains(expected_substr), "{label}: expected `{expected_substr}` in {stdout}");
        if label == "whole_proj_sheet" {
            assert!(!stdout.contains("--sheet"), "batch JSON error must not say `--sheet`: {stdout}");
        }
    }

    // 3. CLI `convert`/`export` duplicate flags & explicit `--format` extension mismatch.
    let bad_cli_exports: [(&str, Vec<&str>, &str); 5] = [
        ("dup_format", vec!["export", dirty_str, "out.svg", "--format", "svg", "--format", "png", "--json"], "duplicate flag"),
        ("tidy_conflict", vec!["export", dirty_str, "out.csv", "--tidy", "--no-tidy", "--json"], "duplicate flag"),
        ("dup_dpi", vec!["export", dirty_str, "out.png", "--dpi", "144", "--dpi", "300", "--json"], "duplicate flag"),
        ("dup_pdf_ver", vec!["export", dirty_str, "out.pdf", "--pdf-version", "1.4", "--pdf-version", "1.7", "--json"], "duplicate flag"),
        ("ext_mismatch", vec!["export", dirty_str, "wrong.png", "--format", "svg", "--json"], "does not match"),
    ];
    for (label, args, expected_substr) in bad_cli_exports {
        let out = CliHarness::run(&args)?;
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert_eq!(out.status.code(), Some(2), "{label}: expected exit 2, got {:?}\n{stdout}", out.status.code());
        assert!(stdout.contains(expected_substr), "{label}: expected `{expected_substr}` in {stdout}");
    }

    // 4. CLI direct refusals: duplicate non-array flag, `--no-<flag>=false` double-negation,
    //    duplicate key across `--params-json` and `--<flag>`.
    let bad_direct: [(&str, Vec<&str>, &str); 4] = [
        ("dup_scalar_flag", vec!["sheet.createData", "--sheet-id", "a", "--sheet-id", "b", "--kind", "xy", "--json"], "duplicate flag"),
        (
            "negated_inline_val",
            vec!["sheet.createData", "--sheet-id", "a", "--kind", "xy", "--no-auto-graph=false", "--json"],
            "does not take a value",
        ),
        (
            "params_json_flag_dup",
            vec!["sheet.createData", "--params-json", r#"{"sheet_id":"a","kind":"xy"}"#, "--sheet-id", "b", "--json"],
            "duplicate parameter",
        ),
        (
            "open_map_negated_inline_val",
            vec!["fit.run", "--in", dirty_str, "--sheet-id", "f1", "--source-sheet-id", "d1", "--kind", "linear", "--no-deming=false", "--json"],
            "does not take a value",
        ),
    ];
    for (label, args, expected_substr) in bad_direct {
        let out = CliHarness::run(&args)?;
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert_eq!(out.status.code(), Some(2), "{label}: expected exit 2, got {:?}\n{stdout}", out.status.code());
        assert!(stdout.contains(expected_substr), "{label}: expected `{expected_substr}` in {stdout}");
    }

    // 5. `bench -- -dash.curvebook` accepts POSIX `--` separator.
    let dash_proj = dir.child("-dash-study.curvebook");
    save_project_file(&dash_proj, dirty_session.document()).map_err(|e| e.to_string())?;
    let bench_out = CliHarness::run_ok_json(&["bench", "--json", "--", CliHarness::path_str(&dash_proj)?])?;
    assert_eq!(bench_out["ok"], json!(true));
    Ok(())
}

#[test]
fn width_only_raster_export_infers_print_resolution_on_each_frontend() -> TestResult {
    use curvebook_doc::{LayoutSheet, LayoutSpec, PageOrientation, PhysicalUnit};

    let dir = TempDir::new("raster-print-resolution")?;
    let wd = CliHarness::path_str(dir.path())?;
    let source = dir.child("source.curvebook");
    let mut doc = ProjectDocument::default();
    let spec =
        LayoutSpec { width: 288.0, height: 144.0, unit: PhysicalUnit::Points, orientation: PageOrientation::Landscape, ..LayoutSpec::default() };
    let layout = LayoutSheet::new("paper", "Paper", spec).map_err(|err| err.to_string())?;
    doc.add_layout_sheet(layout).map_err(|err| err.to_string())?;
    save_project_file(&source, &doc).map_err(|err| err.to_string())?;

    let engine_out = dir.child("engine.png");
    Session::from_document(doc)
        .execute("export.png", json!({ "sheet_id": "paper", "width_px": 360, "path": engine_out }))
        .map_err(|err| err.to_string())?;
    CliHarness::run_ok_json(&[
        "export",
        CliHarness::path_str(&source)?,
        CliHarness::path_str(&dir.child("cli.png"))?,
        "--sheet",
        "paper",
        "--width-px",
        "360",
        "--json",
    ])?;

    let manifest = json!({
        "schema": BATCH_SCHEMA_V1,
        "project": "source.curvebook",
        "exports": [{ "out": "batch.png", "sheet": "paper", "width_px": 360 }]
    });
    let batch = dir.child("batch.json");
    fs::write(&batch, manifest.to_string()).map_err(|err| err.to_string())?;
    CliHarness::run_ok_json(&["batch", CliHarness::path_str(&batch)?, "--workdir", wd, "--json"])?;

    let mut state = McpServerState::with_workdir(dir.path()).map_err(|err| err.to_string())?;
    mcp_ok(&mut state, "open_file", json!({ "path": "source.curvebook" }))?;
    mcp_ok(&mut state, "export_file", json!({ "format": "png", "sheet_id": "paper", "width_px": 360, "output_path": "mcp.png" }))?;

    let mut densities = BTreeMap::new();
    for file in ["engine.png", "cli.png", "batch.png", "mcp.png"] {
        let bytes = fs::read(dir.child(file)).map_err(|err| err.to_string())?;
        assert_eq!(png_dimensions(&bytes)?, (360, 180), "{file}");
        let chunk = bytes.windows(17).find(|chunk| chunk.starts_with(b"\x00\x00\x00\x09pHYs")).ok_or("missing PNG pHYs")?;
        let x = u32::from_be_bytes(chunk[8..12].try_into().map_err(|_| "invalid X density")?);
        let y = u32::from_be_bytes(chunk[12..16].try_into().map_err(|_| "invalid Y density")?);
        densities.insert(file, (x, y, chunk[16]));
    }
    let expected = (90.0_f64 / 0.0254).round() as u32;
    assert!(densities.values().all(|&density| density == (expected, expected, 1)), "90 DPI expected for a 4-inch canvas: {densities:?}");
    Ok(())
}
