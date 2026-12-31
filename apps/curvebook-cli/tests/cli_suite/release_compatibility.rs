//! R14.8 release archive and batch command compatibility.

use std::{error::Error, fs, time::Duration};

use curvebook_doc::{AnalysisKind, CellCoord, LayoutItem, ResultStatus, SheetId};
use curvebook_engine::{ExternalPathPolicy, Session};
use serde_json::json;

use super::common::{CliHarness, TempDir, assert_close};

const PROJECT: &[u8] = include_bytes!("../fixtures/release_compatibility/release-compatibility.curvebook");
const BATCH: &[u8] = include_bytes!("../fixtures/release_compatibility/batch.json");

fn open_project(dir: &TempDir, name: &str) -> Result<Session, Box<dyn Error>> {
    let mut session = Session::new();
    session.set_path_policy(ExternalPathPolicy::workdir(dir.path())?);
    session.execute("project.open", json!({ "path": name }))?;
    Ok(session)
}

fn check_project(session: &Session, expected_slope: f64) -> Result<(), Box<dyn Error>> {
    let doc = session.document();
    let data = doc.data_sheet(&SheetId::new("measurements")).ok_or("missing measurements")?;
    let fit = doc.result_sheet(&SheetId::new("calibration-fit")).ok_or("missing fit")?;
    let graph = doc.graph_sheet(&SheetId::new("calibration-graph")).ok_or("missing graph")?;
    let layout = doc.layout_sheet(&SheetId::new("figure")).ok_or("missing layout")?;

    let coord = CellCoord { row: 3, col: 0, subcol: 0 };
    let cell = data.cell(coord).ok_or("missing excluded measurement")?;
    assert!(cell.excluded);
    assert_eq!(cell.value.finite_f64(), Some(100.0));
    let note = data.exclusion_note(coord).ok_or("missing exclusion audit note")?;
    assert_eq!(note.reason_tag, "instrument_fault");
    assert_eq!(note.note, "Instrument saturated during this measurement.");

    assert!(matches!(&fit.analysis.kind, AnalysisKind::LinearRegression(_)));
    assert_eq!(fit.analysis.source_sheet_id.as_ref(), Some(&data.id));
    assert_eq!(fit.status, ResultStatus::UpToDate);
    assert_close(fit.lookup_scalar("Slope", None).ok_or("missing fitted slope")?, expected_slope, 1e-9, "calibration slope")?;

    assert_eq!(graph.spec.primary_source_sheet_id, data.id);
    let series = graph.spec.series.first().ok_or("missing graph series")?;
    let overlay = series.regression_overlay.as_ref().ok_or("missing fit overlay")?;
    assert_eq!(overlay.result_sheet_id, fit.id);
    assert!(overlay.show_confidence_band);
    assert!(matches!(
        layout.spec.items.as_slice(),
        [LayoutItem::LiveGraph { graph_sheet_id, .. }, LayoutItem::LiveTable { source_sheet_id, .. }]
            if graph_sheet_id == &graph.id && source_sheet_id == &fit.id
    ));
    Ok(())
}

#[test]
fn release_project_opens_recalculates_and_round_trips_and_batch_replays() -> Result<(), Box<dyn Error>> {
    // Excluding x=3, the least-squares denominator sum((x - mean(x))^2) is 86/5.
    // The centered cross-product is 173/5, then 212/5 after changing y at x=5 to 14.
    let dir = TempDir::new("release_compatibility")?;
    let original = dir.child("original.curvebook");
    fs::write(&original, PROJECT)?;
    let mut opened = open_project(&dir, "original.curvebook")?;
    check_project(&opened, 173.0 / 86.0)?;

    let batch = dir.child("batch.json");
    fs::write(&batch, BATCH)?;
    let args = ["batch", CliHarness::path_str(&batch)?, "--workdir", CliHarness::path_str(dir.path())?].map(str::to_owned);
    let output = CliHarness::run_bounded(&args, Duration::from_secs(30))?;
    assert!(output.status.success(), "batch replay failed: {}", String::from_utf8_lossy(&output.stderr));
    check_project(&open_project(&dir, "release-compatibility.curvebook")?, 173.0 / 86.0)?;

    opened.execute("table.setCell", json!({ "sheet_id": "measurements", "row": 5, "col": 0, "value": 14 }))?;
    check_project(&opened, 212.0 / 86.0)?;
    opened.execute("project.save", json!({ "path": "edited.curvebook" }))?;
    let reopened = open_project(&dir, "edited.curvebook")?;
    assert_eq!(reopened.document(), opened.document());
    assert_eq!(fs::read(original)?, PROJECT, "saving the edited copy must leave the original archive intact");
    Ok(())
}

#[test]
fn power_achieved_power_batch_extraction_hook_and_conflicting_alias_refusal() -> Result<(), Box<dyn Error>> {
    use curvebook_doc::{AnalysisKind, PowerAnalysisSpec, PowerEffectSpec, PowerSolveTarget, PowerTailMode, PowerTestFamily};

    let dir = TempDir::new("power_key_compat")?;
    let wd = CliHarness::path_str(dir.path())?;
    let power_spec = PowerAnalysisSpec {
        family: PowerTestFamily::TwoSampleUnpairedT,
        solve_target: PowerSolveTarget::SampleSize,
        tail_mode: PowerTailMode::TwoSided,
        alpha: 0.05,
        target_power: Some(0.80),
        effect: PowerEffectSpec::Standardized(0.8),
        ..PowerAnalysisSpec::default()
    };
    let manifest = json!({
        "schema": "curvebook.batch.v1",
        "commands": [
            { "cmd": "sheet.createData", "params": { "sheet_id": "src-xy", "title": "Seed", "kind": "xy", "cols": 1, "rows": 2 } },
            { "cmd": "analysis.run", "params": { "sheet_id": "power-1", "source_sheet_id": "src-xy", "kind": serde_json::to_value(AnalysisKind::PowerAnalysis(power_spec))? } },
            { "cmd": "graph.create", "params": { "sheet_id": "g-power", "data_sheet_id": "src-xy", "kind": "xy", "title": "Power={{result:power-1:AchievedPower}}" } },
            { "cmd": "project.save", "params": { "path": "power-compat.curvebook" } }
        ],
        "exports": [
            { "format": "json", "sheet": "power-1", "out": "power-1.json" },
            { "format": "json", "sheet": "power-1", "out": "power-1-copy.json" }
        ]
    });
    let batch_path = dir.child("power-batch.json");
    fs::write(&batch_path, serde_json::to_string_pretty(&manifest)?)?;
    let args = ["batch", CliHarness::path_str(&batch_path)?, "--workdir", wd].map(str::to_owned);
    let out = CliHarness::run_bounded(&args, Duration::from_secs(30))?;
    assert!(out.status.success(), "power batch failed: {}", String::from_utf8_lossy(&out.stderr));

    // Re-export matches identically.
    let export_a = fs::read_to_string(dir.child("power-1.json"))?;
    let export_b = fs::read_to_string(dir.child("power-1-copy.json"))?;
    assert_eq!(export_a, export_b, "repeated JSON export must be byte-identical");

    // Extract scalars via `curvebook-cli info --json`.
    let archive_path = dir.child("power-compat.curvebook");
    let (info, _) = CliHarness::run_checked_json(&["info", CliHarness::path_str(&archive_path)?, "--json"])?;
    let res_list = info["analyses"].as_array().ok_or("info JSON missing analyses")?;
    let power_res = res_list.iter().find(|r| r["id"] == json!("power-1")).ok_or("info JSON missing power-1")?;
    let achieved_val = power_res["scalars"]["AchievedPower"].as_f64().ok_or("missing scalars.AchievedPower")?;
    assert!((0.80..=1.0).contains(&achieved_val));
    let entries = power_res["scalar_entries"].as_array().ok_or("missing scalar_entries")?;
    let achieved_entries = entries.iter().filter(|e| e["key"] == json!("AchievedPower")).count();
    assert_eq!(achieved_entries, 1, "AchievedPower must not be duplicated in scalar_entries");

    // Saved inline hook in graph title stays intact on reopen and resolves cleanly.
    let opened = open_project(&dir, "power-compat.curvebook")?;
    let graph = opened.document().graph_sheet(&SheetId::new("g-power")).ok_or("missing g-power")?;
    assert_eq!(graph.spec.title, "Power={{result:power-1:AchievedPower}}");
    let resolved = curvebook_chart::scales::resolve_template_hooks(&graph.spec.title, opened.document(), Some(&SheetId::new("src-xy")));
    assert!(resolved.starts_with("Power=") && !resolved.contains("{{"), "hook did not resolve: {resolved}");

    // Conflicting duplicate alias + canonical keys inside `curvebook.batch.v1` must be rejected.
    let conflict_manifest = json!({
        "schema": "curvebook.batch.v1",
        "commands": [
            { "cmd": "sheet.rename", "params": { "id": "src-xy", "sheet_id": "src-xy", "title": "Renamed" } }
        ]
    });
    let conflict_path = dir.child("conflict-batch.json");
    fs::write(&conflict_path, serde_json::to_string_pretty(&conflict_manifest)?)?;
    let conflict_args = ["batch", CliHarness::path_str(&conflict_path)?, "--workdir", wd].map(str::to_owned);
    let conflict_out = CliHarness::run_bounded(&conflict_args, Duration::from_secs(30))?;
    assert!(!conflict_out.status.success(), "conflicting alias+canonical batch manifest must fail");
    let stderr = String::from_utf8_lossy(&conflict_out.stderr);
    assert!(stderr.contains("conflicting duplicate fields"), "unexpected stderr: {stderr}");
    Ok(())
}
