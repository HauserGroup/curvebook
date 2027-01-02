use curvebook_pdf::PdfVersion;
use serde_json::json;

use super::{parse_batch_manifest, parse_manifest_exports};
use crate::error::CliError;
use crate::sandbox::{PathResolver, WorkdirGuard};

#[test]
fn manifest_exports_parse_pdf_version_and_enforce_workdir_on_ttf_font() {
    let dir = std::env::temp_dir().join(format!("cb_batch_parse_{}", std::process::id()));
    std::fs::create_dir_all(dir.join("fonts")).unwrap();
    let guard = WorkdirGuard::new(&dir).unwrap();
    let resolver = PathResolver::Sandboxed(guard);

    let valid = json!([
        { "format": "pdf", "out": "out/a.pdf", "pdf_version": "1.4", "ttf_font": "fonts/custom.ttf" },
        { "format": "pdf", "out": "out/b.pdf" }
    ]);
    let parsed = parse_manifest_exports(Some(&valid), &resolver).unwrap();
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0].pdf_version, PdfVersion::Pdf14);
    assert!(parsed[0].ttf_font_path.as_ref().is_some_and(|p| p.ends_with("fonts/custom.ttf")));
    assert_eq!(parsed[1].pdf_version, PdfVersion::Pdf17);
    assert!(parsed[1].ttf_font_path.is_none());

    let escape = json!([
        { "format": "pdf", "out": "out/esc.pdf", "ttf_font": "../outside.ttf" }
    ]);
    assert!(matches!(parse_manifest_exports(Some(&escape), &resolver), Err(CliError::PathEscape(_))));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn batch_manifest_rejects_unknown_fields_with_schema_error() {
    let dir = std::env::temp_dir().join(format!("cb_batch_strict_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let resolver = PathResolver::Sandboxed(WorkdirGuard::new(&dir).unwrap());

    let stale_export_kind = json!({
        "schema": "curvebook.batch.v1",
        "exports": [{ "kind": "results_csv", "sheet": "4PL Fit", "out": "out/params.txt" }]
    });
    let err = parse_batch_manifest(&stale_export_kind.to_string(), &resolver).err().unwrap();
    assert!(matches!(err, CliError::Schema(ref msg) if msg.contains("`kind`") && msg.contains("`format`")));

    let stale_input_mode = json!({
        "schema": "curvebook.batch.v1",
        "inputs": [{ "sheet": "Dose Response", "csv": "plates/plate_01.csv", "mode": "replace_data" }]
    });
    let err = parse_batch_manifest(&stale_input_mode.to_string(), &resolver).err().unwrap();
    assert!(matches!(err, CliError::Schema(ref msg) if msg.contains("`mode`")));

    let unknown_root = json!({
        "schema": "curvebook.batch.v1",
        "unexpected": true
    });
    assert!(matches!(parse_batch_manifest(&unknown_root.to_string(), &resolver), Err(CliError::Schema(_))));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn batch_manifest_rejects_legacy_and_future_schema_versions() {
    let dir = std::env::temp_dir().join(format!("cb_batch_legacy_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let resolver = PathResolver::Sandboxed(WorkdirGuard::new(&dir).unwrap());

    for bad_schema in ["lumencraft.batch.v1", "curvebook.batch.v2", "curvebook.batch.v0", ""] {
        let manifest = json!({
            "schema": bad_schema,
            "exports": []
        });
        let err = parse_batch_manifest(&manifest.to_string(), &resolver).err().unwrap();
        assert!(matches!(err, CliError::Schema(ref msg) if msg.contains("curvebook.batch.v1")), "unexpected error for `{bad_schema}`: {err:?}");
        if bad_schema == "curvebook.batch.v2" {
            assert!(
                matches!(err, CliError::Schema(ref msg) if msg.contains("schema v2") && msg.contains("https://curvebook.org")),
                "future batch manifest must report schema vN and direct user to curvebook.org: {err:?}"
            );
        }
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn batch_manifest_executes_project_merge_and_clear_origin_under_workdir() {
    let dir = std::env::temp_dir().join(format!("cb_batch_merge_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let make_proj = |title: &str, val: f64| {
        let mut doc = curvebook_doc::ProjectDocument::new(title).unwrap();
        let mut col = curvebook_doc::ColumnTable::new(curvebook_doc::ColumnDesignHint::UnpairedReplicates, 1, 2).unwrap();
        col.data_sets[0].cells = vec![vec![curvebook_doc::Cell::number(val)], vec![curvebook_doc::Cell::number(val + 1.0)]].into();
        doc.add_data_sheet(curvebook_doc::DataSheet::new("d1", title, curvebook_doc::TableArchetype::Column(col)).unwrap()).unwrap();
        doc
    };
    let base_path = dir.join("base.curvebook");
    let extra_path = dir.join("extra.curvebook");
    curvebook_format::save_project_file(&base_path, &make_proj("Base", 10.0)).unwrap();
    curvebook_format::save_project_file(&extra_path, &make_proj("Extra", 40.0)).unwrap();

    let resolver = PathResolver::Sandboxed(WorkdirGuard::new(&dir).unwrap());
    let manifest_json = json!({
        "schema": "curvebook.batch.v1",
        "project": "base.curvebook",
        "commands": [
            { "cmd": "project.merge", "params": { "path": "extra.curvebook", "merged_at": "unix:1700005000" } },
            { "cmd": "sheet.clearOrigin", "params": { "source_label": "extra.curvebook" } }
        ],
        "exports": []
    });
    let manifest = parse_batch_manifest(&manifest_json.to_string(), &resolver).unwrap();
    let (mut session, _) = super::open_manifest_base_session(&manifest, &resolver).unwrap();
    session.set_path_policy(curvebook_engine::ExternalPathPolicy::workdir(&dir).unwrap());
    let executed = super::execute_commands_with_budget(&mut session, manifest.commands, true, &super::RunBudget::default_budget()).unwrap();
    assert_eq!(executed.commands_executed, 2);
    assert_eq!(executed.results.len(), 2);
    assert_eq!(session.document().data_sheets.len(), 2);
    assert_eq!(session.document().data_sheets[1].title, "Extra");
    assert!(session.document().data_sheets.iter().all(|s| s.origin.is_none()));

    let escape_manifest = json!({
        "schema": "curvebook.batch.v1",
        "commands": [{ "cmd": "project.merge", "params": { "path": "../outside.curvebook" } }],
        "exports": []
    });
    assert!(matches!(parse_batch_manifest(&escape_manifest.to_string(), &resolver), Err(CliError::PathEscape(_))));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn rejects_limit_plus_one_commands_inputs_and_exports_before_side_effects() {
    use curvebook_doc::ErrorCode;

    let dir = std::env::temp_dir().join(format!("cb_batch_limits_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let resolver = PathResolver::Sandboxed(WorkdirGuard::new(&dir).unwrap());

    fn assert_resource_limit<T>(res: Result<T, CliError>, label: &str) {
        match res {
            Err(CliError::Engine(err)) => {
                assert_eq!(err.code, ErrorCode::ResourceLimit, "expected ResourceLimit for {label}, got {err:?}");
            }
            Err(other) => panic!("expected Engine(ResourceLimit) for {label}, got {other:?}"),
            Ok(_) => panic!("expected Engine(ResourceLimit) for {label}, got Ok"),
        }
    }

    // 1. JSON array script with MAX_SCRIPT_COMMANDS + 1 entries.
    let oversized_array = serde_json::Value::Array(vec![json!({ "cmd": "project.getSummary" }); super::MAX_SCRIPT_COMMANDS + 1]);
    assert_resource_limit(super::parse_script_commands(&oversized_array.to_string(), &resolver), "JSON array script");

    // 2. NDJSON script with MAX_SCRIPT_COMMANDS + 1 entries (the extra line is invalid JSON to prove it stops before parsing it).
    let mut ndjson = String::with_capacity((super::MAX_SCRIPT_COMMANDS + 1) * 32);
    for _ in 0..super::MAX_SCRIPT_COMMANDS {
        ndjson.push_str("{\"cmd\":\"project.getSummary\"}\n");
    }
    ndjson.push_str("{invalid json that must never be parsed\n");
    assert_resource_limit(super::parse_script_commands(&ndjson, &resolver), "NDJSON script");

    // 3. Manifest with MAX_BATCH_INPUTS + 1 inputs (uses escape paths to prove limit triggers before path resolution).
    let oversized_inputs = json!({
        "schema": "curvebook.batch.v1",
        "inputs": vec![json!({ "csv": "../outside.csv" }); super::MAX_BATCH_INPUTS + 1],
    });
    assert_resource_limit(parse_batch_manifest(&oversized_inputs.to_string(), &resolver), "manifest inputs");

    // 4. Manifest with MAX_SCRIPT_COMMANDS + 1 commands.
    let oversized_commands = json!({
        "schema": "curvebook.batch.v1",
        "commands": vec![json!({ "cmd": "project.getSummary" }); super::MAX_SCRIPT_COMMANDS + 1],
    });
    assert_resource_limit(parse_batch_manifest(&oversized_commands.to_string(), &resolver), "manifest commands");

    // 5. Manifest with MAX_BATCH_EXPORTS + 1 exports (uses escape paths to prove limit triggers before path resolution).
    let oversized_exports = json!({
        "schema": "curvebook.batch.v1",
        "exports": vec![json!({ "format": "csv", "out": "../outside.csv" }); super::MAX_BATCH_EXPORTS + 1],
    });
    assert_resource_limit(parse_batch_manifest(&oversized_exports.to_string(), &resolver), "manifest exports");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn bounds_retained_result_bytes_in_normal_and_json_modes() {
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;
    use std::time::{Duration, Instant};

    use curvebook_doc::ErrorCode;
    use curvebook_engine::Session;

    let dir = std::env::temp_dir().join(format!("cb_batch_retain_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let resolver = PathResolver::Sandboxed(WorkdirGuard::new(&dir).unwrap());

    let script = serde_json::Value::Array(vec![json!({ "cmd": "project.inspect" }); 5]);
    let commands = super::parse_script_commands(&script.to_string(), &resolver).unwrap();
    let tiny_budget = super::RunBudget::with_parts(Instant::now() + Duration::from_secs(60), Arc::new(AtomicBool::new(false)), 256);

    // Normal mode (retain_results = false) discards payloads and succeeds even with a tiny JSON byte budget.
    let mut normal_session = Session::new();
    let normal_exec = super::execute_commands_with_budget(&mut normal_session, commands.clone(), false, &tiny_budget).unwrap();
    assert_eq!(normal_exec.commands_executed, 5);
    assert!(normal_exec.results.is_empty());
    assert_eq!(normal_exec.retained_bytes, 0);

    // JSON mode (retain_results = true) fails closed with ResourceLimit once cumulative serialized bytes exceed max_result_bytes.
    let mut json_session = Session::new();
    let err = super::execute_commands_with_budget(&mut json_session, commands, true, &tiny_budget).err().unwrap();
    assert!(matches!(err, CliError::Engine(ref e) if e.code == ErrorCode::ResourceLimit), "expected ResourceLimit, got {err:?}");

    // Final pretty-printed JSON serialization also enforces the byte budget.
    let large_payload = json!({ "data": "x".repeat(512) });
    let ser_err = super::serialize_bounded_json_output(&large_payload, 256).err().unwrap();
    assert!(matches!(ser_err, CliError::Engine(ref e) if e.code == ErrorCode::ResourceLimit), "expected ResourceLimit, got {ser_err:?}");

    // Warning retention caps at MAX_RETAINED_WARNINGS plus one suppression summary line.
    let mut bounded_warnings = super::BoundedWarnings::default();
    for idx in 0..(super::MAX_RETAINED_WARNINGS + 10) {
        bounded_warnings.push_unique(format!("warning #{idx}"));
    }
    let warnings = bounded_warnings.into_vec();
    assert_eq!(warnings.len(), super::MAX_RETAINED_WARNINGS + 1);
    assert!(warnings.last().is_some_and(|w| w.contains("10 additional warning(s) suppressed")));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn shared_budget_cancels_commands_and_exports_immediately() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    use curvebook_doc::ErrorCode;
    use curvebook_engine::Session;

    let dir = std::env::temp_dir().join(format!("cb_batch_cancel_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let resolver = PathResolver::Sandboxed(WorkdirGuard::new(&dir).unwrap());

    let script = json!([
        { "cmd": "table.importCsv", "params": { "csv": "X,Y\n1,2\n3,4\n", "sheet_id": "d1", "archetype": "xy" } }
    ]);
    let commands = super::parse_script_commands(&script.to_string(), &resolver).unwrap();

    // 1. Expired deadline cancels before the first command executes and flips the shared AtomicBool.
    let expired_flag = Arc::new(AtomicBool::new(false));
    let expired_budget = super::RunBudget::with_parts(
        Instant::now().checked_sub(Duration::from_secs(1)).unwrap_or_else(Instant::now),
        Arc::clone(&expired_flag),
        super::MAX_RETAINED_RESULT_BYTES,
    );
    let mut session = Session::new();
    let err = super::execute_commands_with_budget(&mut session, commands.clone(), false, &expired_budget).err().unwrap();
    assert!(matches!(err, CliError::Engine(ref e) if e.code == ErrorCode::Cancelled), "expected Cancelled, got {err:?}");
    assert!(expired_flag.load(Ordering::Relaxed));
    assert!(session.document().data_sheets.is_empty());

    // 2. Shared cancellation token cancels mid-run before exports run, preventing any output files from being written.
    let shared_flag = Arc::new(AtomicBool::new(false));
    let shared_budget =
        super::RunBudget::with_parts(Instant::now() + Duration::from_secs(60), Arc::clone(&shared_flag), super::MAX_RETAINED_RESULT_BYTES);
    let mut live_session = Session::new();
    let executed = super::execute_commands_with_budget(&mut live_session, commands, false, &shared_budget).unwrap();
    assert_eq!(executed.commands_executed, 1);
    assert_eq!(live_session.document().data_sheets.len(), 1);

    let exports_json = json!([
        { "format": "csv", "out": "out/a.csv" },
        { "format": "csv", "out": "out/b.csv" }
    ]);
    let exports = parse_manifest_exports(Some(&exports_json), &resolver).unwrap();
    shared_flag.store(true, Ordering::Relaxed);
    let mut warnings = super::BoundedWarnings::default();
    let export_err = super::execute_batch_exports(
        live_session.document(),
        &curvebook_engine::ExternalPathPolicy::Unconstrained,
        &exports,
        true,
        &shared_budget,
        0,
        &mut warnings,
    )
    .err()
    .unwrap();
    assert!(matches!(export_err, CliError::Engine(ref e) if e.code == ErrorCode::Cancelled), "expected Cancelled, got {export_err:?}");
    assert!(!dir.join("out/a.csv").exists());
    assert!(!dir.join("out/b.csv").exists());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn workdir_enforces_containment_on_run_and_batch_source_files() {
    let root = std::env::temp_dir().join(format!("cb_source_workdir_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let workdir = root.join("wd");
    let outside = root.join("outside");
    std::fs::create_dir_all(workdir.join("sub")).unwrap();
    std::fs::create_dir_all(&outside).unwrap();

    let side_effect_script_out = workdir.join("should_not_exist_script.curvebook");
    let side_effect_batch_out = workdir.join("should_not_exist_batch.csv");

    // Valid outside script and batch manifest that would produce side effects inside --workdir if executed.
    let outside_script = outside.join("outside.ndjson");
    std::fs::write(&outside_script, format!("{}\n", json!({ "cmd": "project.save", "params": { "path": "should_not_exist_script.curvebook" } })))
        .unwrap();
    let outside_manifest = outside.join("outside_manifest.json");
    std::fs::write(
        &outside_manifest,
        serde_json::to_vec_pretty(&json!({
            "schema": "curvebook.batch.v1",
            "commands": [
                { "cmd": "table.importCsv", "params": { "csv": "X,Y\n1,2\n3,4\n", "sheet_id": "d1", "archetype": "xy" } }
            ],
            "exports": [
                { "format": "csv", "sheet": "d1", "out": "should_not_exist_batch.csv" }
            ]
        }))
        .unwrap(),
    )
    .unwrap();

    // Valid inside script and manifest under sub/.
    let inside_script = workdir.join("sub/inside.ndjson");
    std::fs::write(&inside_script, format!("{}\n", json!({ "cmd": "project.inspect" }))).unwrap();
    let inside_manifest = workdir.join("sub/inside_manifest.json");
    std::fs::write(
        &inside_manifest,
        serde_json::to_vec_pretty(&json!({
            "schema": "curvebook.batch.v1",
            "commands": [{ "cmd": "project.inspect" }],
            "exports": []
        }))
        .unwrap(),
    )
    .unwrap();

    let wd_str = workdir.display().to_string();

    // 1. Reject parent traversal and outside absolute paths for both `run` and `batch`.
    let mut bad_scripts = vec![String::from("../outside/outside.ndjson"), outside_script.display().to_string()];
    let mut bad_manifests = vec![String::from("../outside/outside_manifest.json"), outside_manifest.display().to_string()];

    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&outside_script, workdir.join("link_outside.ndjson")).unwrap();
        std::os::unix::fs::symlink(&outside_manifest, workdir.join("link_outside_manifest.json")).unwrap();
        bad_scripts.push(String::from("link_outside.ndjson"));
        bad_manifests.push(String::from("link_outside_manifest.json"));
    }

    for src in &bad_scripts {
        let err = super::run_script(&[src.clone(), String::from("--workdir"), wd_str.clone()]).err().unwrap();
        assert!(matches!(err, CliError::PathEscape(_)), "expected PathEscape for run `{src}`, got {err:?}");
        assert!(!side_effect_script_out.exists(), "side effect created for rejected script `{src}`");
    }
    for src in &bad_manifests {
        let err = super::run_batch(&[src.clone(), String::from("--workdir"), wd_str.clone()]).err().unwrap();
        assert!(matches!(err, CliError::PathEscape(_)), "expected PathEscape for batch `{src}`, got {err:?}");
        assert!(!side_effect_batch_out.exists(), "side effect created for rejected manifest `{src}`");
    }

    // 2. Inside-relative and inside-absolute paths continue to succeed under `--workdir`.
    for src in [String::from("sub/inside.ndjson"), inside_script.display().to_string()] {
        super::run_script(&[src.clone(), String::from("--workdir"), wd_str.clone()]).unwrap();
    }
    for src in [String::from("sub/inside_manifest.json"), inside_manifest.display().to_string()] {
        super::run_batch(&[src.clone(), String::from("--workdir"), wd_str.clone()]).unwrap();
    }

    let _ = std::fs::remove_dir_all(&root);
}

/// `CB-1117`: the deadline trips the shared cancellation flag on its own, without waiting for the next
/// between-step `check`, and dropping the watchdog before the deadline leaves the flag clear.
#[test]
fn deadline_watchdog_sets_cancelled_without_a_check_and_stops_on_drop() {
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;
    use std::time::{Duration, Instant};

    let expiring = super::RunBudget::with_parts(Instant::now() + Duration::from_millis(30), Arc::new(AtomicBool::new(false)), 256);
    let watchdog = expiring.start_deadline_watchdog();
    let waited_until = Instant::now() + Duration::from_secs(10);
    while !expiring.cancelled.load(std::sync::atomic::Ordering::Relaxed) && Instant::now() < waited_until {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(expiring.cancelled.load(std::sync::atomic::Ordering::Relaxed), "watchdog must set `cancelled` once the deadline passes");
    drop(watchdog);

    let generous = super::RunBudget::with_parts(Instant::now() + Duration::from_secs(60), Arc::new(AtomicBool::new(false)), 256);
    let started_drop = Instant::now();
    drop(generous.start_deadline_watchdog());
    assert!(started_drop.elapsed() < Duration::from_secs(2), "dropping DeadlineWatchdog must unblock and join promptly");
    assert!(!generous.cancelled.load(std::sync::atomic::Ordering::Relaxed), "dropping the watchdog must not cancel the run");
}

#[test]
fn batch_exports_accept_jpg_jpeg_cbtemplate_and_advanced_options() {
    use std::path::PathBuf;

    use curvebook_engine::services::DocumentExportFormat;
    use curvebook_pdf::PdfColorSpace;
    use curvebook_render::TiffCompression;

    use crate::cmd_convert::ExportFormat;

    let resolver = PathResolver::Unconstrained { base_dir: PathBuf::from(".") };
    let raw = json!([
        {
            "out": "fig.jpeg",
            "format": "jpeg",
            "grayscale": true,
            "jpeg_quality": 88,
            "width_px": 1024,
            "height_px": 768
        },
        {
            "out": "fig.svg",
            "format": "svg",
            "transparent_bg": true,
            "svg_precision": 5,
            "svg_outline_text": true
        },
        {
            "out": "fig.pdf",
            "format": "pdf",
            "pdf_color_space": "cmyk",
            "pdf_outline_text": true
        },
        {
            "out": "fig.tiff",
            "format": "tiff",
            "tiff_compression": "lzw"
        },
        {
            "out": "table.csv",
            "format": "csv",
            "tidy": false
        },
        {
            "out": "study.cbtemplate",
            "format": "cbtemplate"
        }
    ]);
    let exports = super::parse_manifest_exports(Some(&raw), &resolver).unwrap();
    assert_eq!(exports.len(), 6);
    assert_eq!(exports[0].format, ExportFormat::Document(DocumentExportFormat::Jpg));
    assert!(exports[0].advanced.grayscale);
    assert_eq!(exports[0].advanced.jpeg_quality, Some(88));
    assert_eq!(exports[0].advanced.width_px, Some(1024));
    assert_eq!(exports[0].advanced.height_px, Some(768));
    assert!(exports[1].advanced.transparent_bg);
    assert_eq!(exports[1].advanced.svg_precision, Some(5));
    assert!(exports[1].advanced.svg_outline_text);
    assert_eq!(exports[2].advanced.pdf_color_space, Some(PdfColorSpace::Cmyk));
    assert!(exports[2].advanced.pdf_outline_text);
    assert_eq!(exports[3].advanced.tiff_compression, Some(TiffCompression::Lzw));
    assert_eq!(exports[4].advanced.tidy, Some(false));
    assert_eq!(exports[5].format, ExportFormat::Cbtemplate);
}

#[test]
fn batch_info_set_note_uses_single_info_sheet_default() {
    use curvebook_doc::{InfoSheet, ProjectDocument};
    use curvebook_engine::Session;

    let mut doc = ProjectDocument::new("Batch Notes").unwrap();
    doc.add_info_sheet(InfoSheet::new_preseeded("info-1", "Study Notes").unwrap()).unwrap();
    let mut session = Session::from_document(doc);
    let commands =
        vec![super::ParsedCommand { index: 0, id: None, cmd: String::from("info.setNote"), params: json!({ "text": "Batch note content" }) }];
    let budget = super::RunBudget::default_budget();
    let executed = super::execute_commands_with_budget(&mut session, commands, false, &budget).unwrap();
    assert_eq!(executed.commands_executed, 1);
    assert_eq!(session.document().info_sheets[0].notes_markdown, "Batch note content");
}

#[test]
fn parse_runner_args_supports_posix_double_dash_separator() {
    let args = |xs: &[&str]| xs.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
    let usage = "usage: curvebook-cli batch <manifest> [--workdir <dir>] [--json]";

    let p1 = super::parse_runner_args(&args(&["--workdir", "/tmp/ws", "--", "-manifest.json"]), usage).unwrap();
    assert_eq!(p1.source_path, "-manifest.json");
    assert_eq!(p1.workdir.as_deref(), Some("/tmp/ws"));
    assert!(!p1.json);

    let p2 = super::parse_runner_args(&args(&["--", "--json"]), usage).unwrap();
    assert_eq!(p2.source_path, "--json");
    assert!(!p2.json);

    let p3 = super::parse_runner_args(&args(&["--json", "--", "-script.jsonl"]), usage).unwrap();
    assert_eq!(p3.source_path, "-script.jsonl");
    assert!(p3.json);

    let stdin = super::parse_runner_args(&args(&["-"]), usage).unwrap();
    assert_eq!(stdin.source_path, "-");

    assert!(super::parse_runner_args(&args(&["-manifest.json"]), usage).is_err());
}

#[test]
fn manifest_inputs_accept_a_replicate_count_and_refuse_other_values() {
    let dir = std::env::current_dir().unwrap();
    let resolver = PathResolver::Sandboxed(WorkdirGuard::new(&dir).unwrap());
    let parse = |replicates: serde_json::Value| {
        super::manifest::parse_manifest_inputs(Some(&json!([{ "csv": "a.csv", "kind": "xy", "replicates": replicates }])), &resolver)
    };
    assert_eq!(parse(json!(3)).unwrap()[0].replicates, Some(3));
    assert_eq!(parse(json!(null)).unwrap()[0].replicates, None);
    for bad in [json!(0), json!(2.5), json!("3"), json!(-1), json!(curvebook_doc::MAX_SUBCOLUMNS + 1)] {
        let Err(CliError::Schema(msg)) = parse(bad.clone()) else { panic!("{bad} must be a schema error") };
        assert!(msg.contains("inputs[0]`.replicates"), "{msg}");
    }
    let schema = curvebook_format::schemas::batch_v1_schema().to_string();
    assert!(schema.contains(&format!("\"maximum\":{}", curvebook_doc::MAX_SUBCOLUMNS)), "the published limit matches the parser");
}
