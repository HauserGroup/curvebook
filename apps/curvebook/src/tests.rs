//! Unit tests for CLI argument parsing, preferences persistence, and desktop launcher startup.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use curvebook::desktop_host::{DesktopHostConfig, DesktopHostEvent, DesktopHostRuntime};
use curvebook::gui_window::{CurveBookNativeApp, install_desktop_font_definitions};
use curvebook_doc::{CellCoord, ColumnDesignHint, ColumnTable, DataSheet, ProjectDocument, SheetId, SubcolumnMode, TableArchetype, XyTable};
use curvebook_format::save_project_file;
use curvebook_ui_egui::{ControlAuth, ViewportMetrics, bind_control_tcp_listener, serve_control_stream_with_quit_and_hook};
use eframe::egui;
use serde_json::json;

use super::{CURRENT_PREFERENCES_VERSION, CliAction, LaunchConfig, UiApp, UiThemeMode, load_startup_session, parse_args, parse_port, run};

static DIR_SEQ: AtomicU64 = AtomicU64::new(1);

struct TestDir(PathBuf);

impl TestDir {
    fn new(tag: &str) -> Result<Self, std::io::Error> {
        let seq = DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let p = std::env::temp_dir().join(format!("cb-main-{tag}-{}-{seq}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&p)?;
        Ok(Self(p))
    }
    fn join(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn sv(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn cli_flags_env_backend_double_dash_and_new_instance() -> Result<(), Box<dyn std::error::Error>> {
    assert!(run(&sv(&["--version"])).is_ok());
    assert!(run(&sv(&["--help"])).is_ok());
    assert!(run(&sv(&["--in-window-menus", "--new-instance", "--headless-once"])).is_ok());
    assert!(run(&sv(&["--definitely-unknown-flag"])).is_err());

    for (raw, ok) in [("0", false), ("65536", false), ("9001", true)] {
        assert_eq!(parse_port(raw).is_ok(), ok, "parse_port({raw})");
    }
    assert!(
        !super::USAGE.contains("--gui-only")
            && super::USAGE.contains("--window")
            && super::USAGE.contains("[--]")
            && super::USAGE.contains("--new-instance")
    );

    // Table-driven LaunchConfig checks.
    let cfg_basic = LaunchConfig {
        control_port: Some(9123),
        in_window_menus: true,
        new_instance: true,
        files: vec![PathBuf::from("study.curvebook")],
        ..LaunchConfig::default()
    };
    assert_eq!(
        parse_args(&sv(&["--control", "9123", "--in-window-menus", "--new-instance", "study.curvebook"]), None).ok(),
        Some(CliAction::Launch(cfg_basic))
    );
    assert_eq!(
        parse_args(&sv(&["--control", "9125", "--window"]), None).ok(),
        Some(CliAction::Launch(LaunchConfig { control_port: Some(9125), window: true, ..LaunchConfig::default() }))
    );
    assert_eq!(
        parse_args(&sv(&["--portable-dir", "/tmp/cb-usb", "--ttf-font", "/tmp/sans.ttf", "--rulers", "--event-script", "/tmp/script.jsonl"]), None)
            .ok(),
        Some(CliAction::Launch(LaunchConfig {
            portable_dir: Some(PathBuf::from("/tmp/cb-usb")),
            ttf_font: Some(PathBuf::from("/tmp/sans.ttf")),
            rulers: true,
            event_script: Some(PathBuf::from("/tmp/script.jsonl")),
            ..LaunchConfig::default()
        }))
    );

    // Rejected flag/env combinations (including post-R15.5 --ui-backend=legacy).
    for (args, ep, et, eb) in [
        (sv(&["--gui-only"]), None, None, None),
        (sv(&["--control", "9125", "--window", "--headless-once"]), None, None, None),
        (sv(&["--control", "0"]), None, None, None),
        (sv(&["--control", "abc"]), None, None, None),
        (sv(&["--control", "9126"]), None, Some("bad token"), None),
        (sv(&[]), Some("9125"), Some("bad token"), None),
        (sv(&["--ui-backend=legacy"]), None, None, Some("egui")),
        (sv(&[]), None, None, Some("legacy")),
        (sv(&["--ui-backend=bogus"]), None, None, None),
    ] {
        assert!(super::parse_args_with_env_and_backend(&args, ep, et, eb).is_err(), "expected err for {args:?} {ep:?} {et:?} {eb:?}");
    }
    for (args, eb) in [(sv(&[]), None), (sv(&[]), Some("egui")), (sv(&["--ui-backend", "egui"]), None)] {
        assert!(matches!(super::parse_args_with_env_and_backend(&args, None, None, eb)?, CliAction::Launch(_)));
    }

    // Invalid CURVEBOOK_CONTROL_PORT / TOKEN ignored on uncontrolled launches; valid env port & CLI override work.
    for bad_port in ["abc", "0", "65536", "-1", "127.0.0.1:9125"] {
        let CliAction::Launch(cfg) = super::parse_args_with_env(&sv(&["--headless-once"]), Some(bad_port), Some("bad token"))? else {
            return Err("expected Launch".into());
        };
        assert!(cfg.headless_once && cfg.control_port.is_none() && cfg.control_token.is_none());
    }
    assert!(matches!(super::parse_args_with_env(&[], Some(" 9125 "), None)?, CliAction::Launch(c) if c.control_port == Some(9125)));
    assert!(
        matches!(super::parse_args_with_env(&sv(&["--control", "9126"]), Some("abc"), None)?, CliAction::Launch(c) if c.control_port == Some(9126))
    );

    // Non-UTF-8 Unix control env vars: port ignored when uncontrolled, token rejected when controlled.
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        let non_utf8 = OsString::from_vec(vec![0xff, 0xfe]);
        super::run_with_process_env(&sv(&["--headless-once"]), None, None, |k| (k == "CURVEBOOK_CONTROL_PORT").then(|| non_utf8.clone()))?;
        let err =
            super::run_with_process_env(&sv(&["--control", "9126"]), None, None, |k| (k == "CURVEBOOK_CONTROL_TOKEN").then(|| non_utf8.clone()))
                .expect_err("non-UTF-8 token must fail");
        assert!(err.message.contains("CURVEBOOK_CONTROL_TOKEN"));
    }

    // `--` option terminator allows `-`-prefixed paths while bare `-data.csv` fails.
    let dash_err = super::parse_args_with_env(&sv(&["-data.csv"]), None, None).expect_err("bare -data.csv");
    assert!(dash_err.contains("unknown option") && dash_err.contains("--"));
    let CliAction::Launch(term_cfg) =
        super::parse_args_with_env(&sv(&["--headless-once", "--", "-data.csv", "--help", "-V", "--control", "--"]), None, None)?
    else {
        return Err("expected Launch".into());
    };
    assert_eq!(
        term_cfg.files,
        vec![PathBuf::from("-data.csv"), PathBuf::from("--help"), PathBuf::from("-V"), PathBuf::from("--control"), PathBuf::from("--")]
    );
    assert!(matches!(super::parse_args_with_env(&sv(&["--"]), None, None)?, CliAction::Launch(c) if c.files.is_empty()));

    // Both default second launch (`R30.7`) and `--new-instance` open an isolated recovery dir
    // without colliding on or evicting an active primary lock.
    let dir = TestDir::new("new-inst")?;
    let paths = super::resolve_app_paths(None, Some(dir.path()))?;
    std::fs::create_dir_all(&paths.recovery_dir)?;
    let (_primary, primary_journal, _) =
        curvebook_engine::Session::open_dir_with_recovery(&paths.recovery_dir, "active-primary", 300_000, super::current_epoch_ms())?;

    let single_cfg =
        LaunchConfig { headless_once: true, portable_dir: Some(dir.path().to_path_buf()), new_instance: false, ..LaunchConfig::default() };
    super::launch_application_with_env(&single_cfg, |_| None)?;
    assert_eq!(
        curvebook_format::JournalBackend::read_lease(&curvebook_format::DirectoryJournalBackend::open_dir(&paths.recovery_dir)?)?.map(|l| l.owner_id),
        Some(String::from("active-primary"))
    );

    let dash_csv = dir.join("-data.csv");
    std::fs::write(&dash_csv, "X,Y\n1,2\n3,4\n")?;
    let new_inst_cfg = LaunchConfig {
        headless_once: true,
        portable_dir: Some(dir.path().to_path_buf()),
        new_instance: true,
        files: vec![dash_csv],
        ..LaunchConfig::default()
    };
    super::launch_application_with_env(&new_inst_cfg, |_| None)?;
    assert!(paths.recovery_dir.join(curvebook_format::LOCKFILE_NAME).is_file());
    drop(primary_journal.abandon());
    Ok(())
}

#[test]
fn portable_mode_detection_and_standard_app_paths() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TestDir::new("app-paths")?;
    let exe_dir = dir.join("bin");
    std::fs::create_dir_all(&exe_dir)?;

    let std_paths = super::resolve_app_paths_with_env(Some(&exe_dir), None, |key| match key {
        "HOME" | "USERPROFILE" => Some(OsString::from("/mock/home")),
        "XDG_CONFIG_HOME" => Some(OsString::from("/mock/xdg-config")),
        "XDG_DATA_HOME" => Some(OsString::from("/mock/xdg-data")),
        "APPDATA" => Some(OsString::from("/mock/appdata")),
        "LOCALAPPDATA" => Some(OsString::from("/mock/localappdata")),
        _ => None,
    })?;
    assert!(!std_paths.portable && !std_paths.config_dir.ends_with("curvebook-data"));

    let explicit_dir = dir.join("usb-stick");
    let explicit_paths = super::resolve_app_paths(Some(&exe_dir), Some(&explicit_dir))?;
    let expected_root = explicit_dir.join("curvebook-data");
    assert!(explicit_paths.portable);
    assert_eq!(explicit_paths.config_dir, expected_root);
    assert_eq!(explicit_paths.data_dir, expected_root);
    assert_eq!(explicit_paths.preferences_file, expected_root.join("preferences.json"));
    assert_eq!(explicit_paths.shortcuts_file, expected_root.join("shortcuts.json"));
    assert_eq!(explicit_paths.recovery_dir, expected_root.join("recovery"));

    std::fs::write(exe_dir.join("portable.txt"), "CurveBook portable mode\n")?;
    let marker_paths = super::resolve_app_paths(Some(&exe_dir), None)?;
    assert!(marker_paths.portable && marker_paths.config_dir == exe_dir.join("curvebook-data"));

    // Shortcut preferences save & reload round-trip + valid/invalid --ttf-font loading.
    let mut app = UiApp::new();
    app.shortcuts.set_shortcut("ui.gallery.toggle", "Ctrl+Shift+L")?;
    super::save_shortcut_preferences(&app, &marker_paths)?;
    let saved: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&marker_paths.preferences_file)?)?;
    assert_eq!(saved["version"], json!(CURRENT_PREFERENCES_VERSION));
    let mut reloaded = UiApp::new();
    assert_eq!(super::load_shortcut_preferences(&mut reloaded, &marker_paths)?, 1);
    assert_eq!(reloaded.shortcuts.active_combo("ui.gallery.toggle"), Some("Ctrl+Shift+L"));

    let valid_ttf = dir.join("minimal.ttf");
    std::fs::write(&valid_ttf, curvebook_text::build_minimal_truetype_font())?;
    assert!(!super::load_validated_ttf_font(&valid_ttf)?.1.family_name.is_empty());
    let invalid_ttf = dir.join("bad.ttf");
    std::fs::write(&invalid_ttf, b"not-a-ttf")?;
    assert!(super::load_validated_ttf_font(&invalid_ttf).is_err());

    // Portable-dir recovery journal startup -> simulated crash -> WAL recovery -> clean shutdown.
    let recovery_root = dir.join("portable-recovery");
    let rec_paths = super::resolve_app_paths(None, Some(&recovery_root))?;
    let mut s1 = super::open_startup_session_with_recovery(&[], &rec_paths, true, 1_000)?;
    let mut journal1 = s1.journal.ok_or("portable recovery should attach journal")?;
    assert!(s1.report.is_some_and(|r| r.recovered_commands.is_empty()));
    s1.session.execute_and_record(&mut journal1, "sheet.createData", json!({ "sheet_id": "rec-1", "title": "Recovered" }))?;
    drop(journal1.abandon());

    let s2 = super::open_startup_session_with_recovery(&[], &rec_paths, true, 1_000 + super::RECOVERY_LOCK_TTL_MS + 10)?;
    let report2 = s2.report.ok_or("recovery report expected on reopen")?;
    assert!(report2.recovered_from_stale_lock.is_some() && report2.recovered_commands.len() == 1);
    assert!(s2.session.document().data_sheets.iter().any(|s| s.id.as_str() == "rec-1"));
    let mut app2 = UiApp::from_session(s2.session);
    super::close_startup_recovery_cleanly(&mut app2, s2.journal)?;
    assert!(!app2.session().is_dirty());

    let s3 = super::open_startup_session_with_recovery(&[], &rec_paths, true, 2_000 + super::RECOVERY_LOCK_TTL_MS)?;
    let report3 = s3.report.ok_or("reopen report expected")?;
    assert!(report3.recovered_from_stale_lock.is_none() && report3.recovered_commands.is_empty());
    assert!(s3.session.document().data_sheets.iter().any(|s| s.id.as_str() == "rec-1"));
    let mut app3 = UiApp::from_session(s3.session);
    super::close_startup_recovery_cleanly(&mut app3, s3.journal)?;

    super::launch_application(&LaunchConfig {
        headless_once: true,
        portable_dir: Some(recovery_root),
        ttf_font: Some(valid_ttf),
        rulers: true,
        ..LaunchConfig::default()
    })?;
    Ok(())
}

#[test]
fn cli_file_startup_attaches_recovery_and_control_port_window_routing() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TestDir::new("new12")?;
    let cli_rec_paths = super::resolve_app_paths(None, Some(&dir.join("cli-file-portable")))?;
    let cli_project = dir.join("startup-file.curvebook");
    let mut cli_doc = ProjectDocument::new("Startup File")?;
    cli_doc.add_data_sheet(DataSheet::new("cli-s1", "CLI Data", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::default(), 1, 2)?))?)?;
    save_project_file(&cli_project, &cli_doc)?;

    // NEW-1: CLI file startup attaches recovery journal.
    let mut cli_start = super::open_startup_session_with_recovery(std::slice::from_ref(&cli_project), &cli_rec_paths, true, 5_000)?;
    let mut cli_journal = cli_start.journal.ok_or("NEW-1: CLI file startup must attach live recovery journal")?;
    assert_eq!(cli_start.recovery_dir.as_deref(), Some(cli_rec_paths.recovery_dir.as_path()));
    cli_start.session.execute_and_record(&mut cli_journal, "table.setCell", json!({ "sheet_id": "cli-s1", "row": 0, "col": 0, "value": 98.75 }))?;
    drop(cli_journal.abandon());

    let cli_recovered = super::open_startup_session_with_recovery(&[], &cli_rec_paths, true, 5_000 + super::RECOVERY_LOCK_TTL_MS + 10)?;
    assert_eq!(
        cli_recovered
            .session
            .document()
            .data_sheet(&SheetId::new("cli-s1"))
            .ok_or("missing")?
            .cell(CellCoord::new(0, 0, 0))
            .and_then(|c| c.active_number()),
        Some(98.75)
    );
    let mut rec_app = UiApp::from_session(cli_recovered.session);
    super::close_startup_recovery_cleanly(&mut rec_app, cli_recovered.journal)?;

    // NEW-2: Unrecovered primary crash stays intact while CLI file launch uses isolated journal dir.
    {
        let (mut s_crash, mut j_crash, _) =
            curvebook_engine::Session::open_dir_with_recovery(&cli_rec_paths.recovery_dir, "crashed-proc", super::RECOVERY_LOCK_TTL_MS, 10_000)?;
        s_crash.execute_and_record(&mut j_crash, "sheet.createData", json!({ "sheet_id": "keep-crash", "title": "Preserved" }))?;
        drop(j_crash.abandon());
    }
    let isolated = super::open_startup_session_with_recovery(
        std::slice::from_ref(&cli_project),
        &cli_rec_paths,
        true,
        10_000 + super::RECOVERY_LOCK_TTL_MS + 10,
    )?;
    let iso_journal = isolated.journal.ok_or("NEW-2: isolated journal")?;
    assert_ne!(isolated.recovery_dir.as_deref(), Some(cli_rec_paths.recovery_dir.as_path()));
    let mut iso_app = UiApp::from_session(isolated.session);
    super::close_startup_recovery_cleanly(&mut iso_app, Some(iso_journal))?;

    let primary = super::open_startup_session_with_recovery(&[], &cli_rec_paths, true, 10_000 + super::RECOVERY_LOCK_TTL_MS + 20)?;
    assert!(primary.session.document().data_sheet(&SheetId::new("keep-crash")).is_some());
    let mut clean_primary = UiApp::from_session(primary.session);
    super::close_startup_recovery_cleanly(&mut clean_primary, primary.journal)?;

    // R2-S11-09: CURVEBOOK_CONTROL_PORT matches --control behavior (headless unless --window).
    let CliAction::Launch(cfg_h) = parse_args(&[], Some("9125"))? else { return Err("expected Launch".into()) };
    assert!(cfg_h.control_port == Some(9125) && !cfg_h.window && !super::should_launch_window(&cfg_h));
    let CliAction::Launch(cfg_w) = parse_args(&sv(&["--window"]), Some("9125"))? else { return Err("expected Launch".into()) };
    assert!(cfg_w.control_port == Some(9125) && cfg_w.window && super::should_launch_window(&cfg_w));
    Ok(())
}

#[test]
fn startup_session_loads_projects_unpacked_dirs_and_csv_merges() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TestDir::new("startup")?;
    let mut doc_a = ProjectDocument::new("Project Alpha")?;
    doc_a.add_data_sheet(DataSheet::new("data-a", "Alpha Table", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 1, 2)?))?)?;
    let proj_a = dir.join("a.curvebook");
    save_project_file(&proj_a, &doc_a)?;
    let proj_b = dir.join("b.curvebook");
    save_project_file(&proj_b, &ProjectDocument::new("Project Beta")?)?;
    let csv_path = dir.join("plate.csv");
    std::fs::write(&csv_path, "Ctrl,Treated\n1.0,2.5\n3.0,4.5\n")?;

    let s_proj = load_startup_session(std::slice::from_ref(&proj_a))?;
    assert!(s_proj.document().title == "Project Alpha" && s_proj.document().data_sheets.len() == 1 && !s_proj.is_dirty());

    let s_csv = load_startup_session(std::slice::from_ref(&csv_path))?;
    assert!(s_csv.document().data_sheets.len() == 1 && s_csv.document().data_sheets[0].title == "plate");

    // Multiple project archives fail; CSV before or after archive merges and marks dirty.
    assert!(load_startup_session(&[proj_a.clone(), proj_b]).expect_err("multi-project").contains("cannot open multiple project files"));
    for order in [[csv_path.clone(), proj_a.clone()], [proj_a.clone(), csv_path]] {
        let merged = load_startup_session(&order)?;
        assert!(
            merged.document().title == "Project Alpha"
                && merged.document().data_sheets.len() == 2
                && merged.file_path() == Some(proj_a.as_path())
                && merged.is_dirty()
        );
    }

    // Auto-detect unpacked `.curvebook.d` and plain `unpacked: true` project directories.
    let unpacked_dot_d = dir.join("study.curvebook.d");
    curvebook_format::save_project_unpacked_dir(&doc_a, &unpacked_dot_d)?;
    let mut s_dir = load_startup_session(std::slice::from_ref(&unpacked_dot_d))?;
    assert!(s_dir.file_path() == Some(unpacked_dot_d.as_path()) && !s_dir.is_dirty());

    let saved_dot_d = dir.join("saved.curvebook.d");
    let r1 = s_dir.execute("project.save", json!({ "path": saved_dot_d.display().to_string(), "return_bytes": false }))?;
    assert_eq!(r1.payload["unpacked"], json!(true));
    assert!(curvebook_format::is_unpacked_project_dir(&saved_dot_d) && load_startup_session(&[saved_dot_d])?.document().title == "Project Alpha");

    let plain_unpacked = dir.join("plain_project_dir");
    let r2 = s_dir.execute("project.save", json!({ "path": plain_unpacked.display().to_string(), "unpacked": true, "return_bytes": false }))?;
    assert_eq!(r2.payload["unpacked"], json!(true));
    let reopened = load_startup_session(&[plain_unpacked])?;
    assert!(reopened.document().title == "Project Alpha" && reopened.document().data_sheets.len() == 1);
    Ok(())
}

#[test]
fn preferences_preserve_forward_fields_and_refuse_newer_version_overwrite() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TestDir::new("prefs")?;
    let paths = super::resolve_app_paths(None, Some(dir.path()))?;
    std::fs::create_dir_all(&paths.config_dir)?;

    // 1. Legacy v0 preferences upgrade, preserve unknown forward fields, migrate `scale` -> `ui_scale`, and normalize RTL `ar` -> `en`.
    let legacy_raw = json!({ "locale": "en-US", "theme": "light", "shortcuts": { "ui.gallery.toggle": "Ctrl+Alt+G" }, "future_flag": true });
    std::fs::write(&paths.preferences_file, serde_json::to_string_pretty(&legacy_raw)?)?;
    let mut app = UiApp::new();
    assert_eq!(super::load_shortcut_preferences(&mut app, &paths)?, 1);
    assert_eq!(app.shortcuts.active_combo("ui.gallery.toggle"), Some("Ctrl+Alt+G"));
    app.shortcuts.set_shortcut("ui.gallery.toggle", "Ctrl+Shift+G")?;
    super::save_shortcut_preferences(&app, &paths)?;
    let after_save: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&paths.preferences_file)?)?;
    assert_eq!(after_save["version"], json!(CURRENT_PREFERENCES_VERSION));
    assert_eq!(after_save["locale"], json!("en-US"));
    assert_eq!(after_save["future_flag"], json!(true));

    // 1b. Descriptive statistics defaults persist cleanly in PreferencesFile.extra and hydrate on reload.
    let desc_default = curvebook_doc::DescriptiveSpec {
        significant_digits: Some(4),
        custom_upper_percentile: Some(95.0),
        visible_metrics: curvebook_doc::DescriptiveMetricVisibility {
            harmonic_mean: false,
            sum: false,
            ..curvebook_doc::DescriptiveMetricVisibility::all()
        },
        ..curvebook_doc::DescriptiveSpec::default()
    };
    app.set_saved_descriptive_default(Some(desc_default.clone()));
    app.compact_toolbar = true;
    super::save_shortcut_preferences(&app, &paths)?;
    let mut reloaded_desc = UiApp::new();
    super::load_shortcut_preferences(&mut reloaded_desc, &paths)?;
    assert_eq!(reloaded_desc.saved_descriptive_default(), Some(&desc_default));
    assert!(reloaded_desc.compact_toolbar, "compact_toolbar must hydrate from preferences.json");
    app.compact_toolbar = false;
    super::save_shortcut_preferences(&app, &paths)?;
    super::load_shortcut_preferences(&mut reloaded_desc, &paths)?;
    assert!(!reloaded_desc.compact_toolbar, "clearing compact_toolbar must hydrate false on reload");

    std::fs::write(&paths.preferences_file, r#"{"locale":"ar","theme":"dark","scale":1.35}"#)?;
    let mut scale_app = UiApp::new();
    super::load_shortcut_preferences(&mut scale_app, &paths)?;
    assert_eq!(scale_app.locale, "en");
    assert_eq!(scale_app.theme.mode, UiThemeMode::Dark);
    assert!((scale_app.ui_scale() - 1.35).abs() < 1e-4);
    scale_app.zoom_ui_scale_in();
    super::save_shortcut_preferences(&scale_app, &paths)?;
    let saved_scale: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&paths.preferences_file)?)?;
    assert_eq!(saved_scale["ui_scale"], json!(1.45));
    assert!(saved_scale.get("scale").is_none());

    // 2. Future version file on disk must never be overwritten.
    let future_text = serde_json::to_string_pretty(&json!({
        "version": CURRENT_PREFERENCES_VERSION + 42,
        "shortcuts": { "ui.gallery.toggle": "Ctrl+Alt+F" },
        "custom_future_setting": 123
    }))?;
    std::fs::write(&paths.preferences_file, &future_text)?;
    let mut future_app = UiApp::new();
    assert!(super::load_shortcut_preferences(&mut future_app, &paths).is_err());
    future_app.shortcuts.set_shortcut("ui.gallery.toggle", "Ctrl+Shift+X")?;
    assert!(super::save_shortcut_preferences(&future_app, &paths).is_err());
    assert_eq!(std::fs::read_to_string(&paths.preferences_file)?, future_text);
    Ok(())
}

#[test]
fn control_token_cli_env_override_and_restricted_file_cleanup() -> Result<(), Box<dyn std::error::Error>> {
    let CliAction::Launch(env_cfg) = super::parse_args_with_env(&sv(&["--control", "9125"]), None, Some("  sample-env-token  "))? else {
        return Err("expected Launch".into());
    };
    assert_eq!((env_cfg.control_port, env_cfg.control_token.as_deref()), (Some(9125), Some("sample-env-token")));

    // `--control-token` and `--control-token=...` are forbidden on argv.
    for bad in [
        sv(&["--control", "9126", "--control-token", "sample-cli-token"]),
        sv(&["--control", "9126", "--control-token=sample-cli-token"]),
        sv(&["--control-token", ""]),
        sv(&["--control-token"]),
    ] {
        let err = super::parse_args_with_env(&bad, None, Some("sample-env-token")).expect_err("CLI --control-token must be rejected");
        assert!(
            err.contains("--control-token-file") && err.contains("CURVEBOOK_CONTROL_TOKEN") && err.contains("control-<port>.token"),
            "unexpected error for {bad:?}: {err}"
        );
        assert!(!err.contains("sample-cli-token"), "error must not echo secret token");
    }
    for bad_file_flag in [sv(&["--control-token-file"]), sv(&["--control-token-file", ""]), sv(&["--control-token-file="])] {
        assert!(super::parse_args_with_env(&bad_file_flag, None, None).is_err(), "expected err for {bad_file_flag:?}");
    }

    let dir = TestDir::new("ctrl-tok")?;
    let private_dir = dir.join("private");
    let tok_file = private_dir.join("custom-control.token");
    curvebook_platform::private_fs::write_private_secret_file(&tok_file, b"  sample-file-token\n")?;

    // `--control-token-file` (space and `=` forms) overrides `CURVEBOOK_CONTROL_TOKEN`.
    let CliAction::Launch(file_cfg) = super::parse_args_with_env(
        &sv(&["--control", "9126", "--control-token-file", &tok_file.display().to_string()]),
        None,
        Some("sample-env-token"),
    )?
    else {
        return Err("expected Launch".into());
    };
    assert_eq!(file_cfg.control_token_file.as_deref(), Some(tok_file.as_path()));
    assert_eq!(super::resolve_control_auth(&file_cfg)?.as_str(), "sample-file-token");

    let CliAction::Launch(eq_cfg) = super::parse_args_with_env(
        &sv(&["--control", "9126", &format!("--control-token-file={}", tok_file.display())]),
        None,
        Some("sample-env-token"),
    )?
    else {
        return Err("expected Launch".into());
    };
    assert_eq!(super::resolve_control_auth(&eq_cfg)?.as_str(), "sample-file-token");

    // Reject oversized file (> 4096 bytes).
    let huge_file = private_dir.join("huge.token");
    curvebook_platform::private_fs::write_private_secret_file(&huge_file, "a".repeat(super::MAX_CONTROL_TOKEN_FILE_BYTES + 1).as_bytes())?;
    let huge_cfg = LaunchConfig { control_token_file: Some(huge_file), ..LaunchConfig::default() };
    assert!(super::resolve_control_auth(&huge_cfg).is_err());

    // On Unix, reject symlinks and group/world-readable (0644/0660) token files.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let sym = private_dir.join("sym.token");
        std::os::unix::fs::symlink(&tok_file, &sym)?;
        let sym_cfg = LaunchConfig { control_token_file: Some(sym), ..LaunchConfig::default() };
        let sym_err = super::resolve_control_auth(&sym_cfg).expect_err("symlink token file must fail");
        assert!(sym_err.contains("symlink"));

        for bad_mode in [0o644u32, 0o660u32] {
            let perm_file = private_dir.join(format!("perm_{bad_mode:o}.token"));
            std::fs::write(&perm_file, "sample-file-token\n")?;
            std::fs::set_permissions(&perm_file, std::fs::Permissions::from_mode(bad_mode))?;
            let perm_cfg = LaunchConfig { control_token_file: Some(perm_file), ..LaunchConfig::default() };
            let perm_err = super::resolve_control_auth(&perm_cfg).expect_err("permissive token file must fail");
            assert!(perm_err.contains("0600"), "unexpected error for mode {bad_mode:o}: {perm_err}");
        }
    }

    let paths = super::resolve_app_paths(None, Some(dir.path()))?;
    let token_path = super::control_token_file_path(&paths.config_dir, 9127);
    let auth = super::resolve_control_auth(&LaunchConfig::default())?;
    assert_eq!(auth.as_str().len(), curvebook_ui_egui::CONTROL_AUTH_TOKEN_BYTES * 2);

    super::write_control_token_file(&token_path, &auth)?;
    {
        let _guard = super::ControlTokenFileGuard { path: token_path.clone(), expected_token: auth.as_str().to_owned() };
        assert_eq!(std::fs::read_to_string(&token_path)?, auth.as_str());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&token_path)?.permissions().mode() & 0o777, 0o600);
        }
    }
    assert!(!token_path.exists(), "ControlTokenFileGuard must remove token file on drop");
    Ok(())
}

#[test]
fn control_token_dir_is_independent_of_portable_dir_and_portable_txt() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TestDir::new("ctrl-tok-portable-decoupled")?;
    let exe_dir = dir.join("bin");
    std::fs::create_dir_all(&exe_dir)?;
    std::fs::write(exe_dir.join("portable.txt"), "CurveBook portable mode\n")?;
    let explicit_portable = dir.join("usb-stick");
    let private_cfg = dir.join("private-user-cfg");
    let mock_home = dir.join("mock-home");
    let mock_appdata = dir.join("mock-appdata");

    let env_with_cfg_dir = |key: &str| match key {
        "CURVEBOOK_CONFIG_DIR" => Some(OsString::from(&private_cfg)),
        "HOME" | "USERPROFILE" => Some(OsString::from(&mock_home)),
        "APPDATA" => Some(OsString::from(&mock_appdata)),
        _ => None,
    };

    // Portable app paths still use `<dir>/curvebook-data` for `--portable-dir` and `portable.txt`.
    let explicit_paths = super::resolve_app_paths_with_env(Some(&exe_dir), Some(&explicit_portable), env_with_cfg_dir)?;
    assert!(explicit_paths.portable);
    assert_eq!(explicit_paths.config_dir, explicit_portable.join("curvebook-data"));

    let env_without_cfg_dir = |key: &str| match key {
        "HOME" | "USERPROFILE" => Some(OsString::from(&mock_home)),
        "APPDATA" => Some(OsString::from(&mock_appdata)),
        _ => None,
    };
    let marker_paths = super::resolve_app_paths_with_env(Some(&exe_dir), None, env_without_cfg_dir)?;
    assert!(marker_paths.portable);
    assert_eq!(marker_paths.config_dir, exe_dir.join("curvebook-data"));

    // Control-token directory resolution ignores both `--portable-dir` and `portable.txt`.
    let resolved_override = super::resolve_control_token_dir_with_env(&env_with_cfg_dir)?;
    assert_eq!(resolved_override, private_cfg);
    assert_ne!(resolved_override, explicit_paths.config_dir);
    assert_ne!(resolved_override, marker_paths.config_dir);

    let resolved_standard = super::resolve_control_token_dir_with_env(&env_without_cfg_dir)?;
    assert_ne!(resolved_standard, explicit_paths.config_dir);
    assert_ne!(resolved_standard, marker_paths.config_dir);
    assert!(!resolved_standard.ends_with("curvebook-data"));

    // Non-control portable launches remain lazy about control-token dir resolution so they succeed
    // even when standard user env vars (APPDATA / USERPROFILE / HOME) are unset.
    let non_control_portable = LaunchConfig { headless_once: true, portable_dir: Some(explicit_portable.clone()), ..LaunchConfig::default() };
    super::launch_application_with_env(&non_control_portable, |_| None)?;
    Ok(())
}

#[test]
fn r1_s11_02_launch_failure_releases_acquired_recovery_lock() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TestDir::new("lock-cleanup")?;
    let recovery_dir = dir.join("curvebook-data").join("recovery");

    let failing_cfg = LaunchConfig {
        portable_dir: Some(dir.path().to_path_buf()),
        event_script: Some(dir.join("definitely-missing-script.jsonl")),
        ..LaunchConfig::default()
    };
    let err = super::launch_application_with_env(&failing_cfg, |_| None).expect_err("missing --event-script should fail launch");
    assert!(err.message.contains("--event-script"));
    assert!(!recovery_dir.join(curvebook_format::LOCKFILE_NAME).exists(), "failed launch must release curvebook.lock");

    let ok_cfg = LaunchConfig { headless_once: true, portable_dir: Some(dir.path().to_path_buf()), ..LaunchConfig::default() };
    super::launch_application_with_env(&ok_cfg, |_| None)?;
    assert!(!recovery_dir.join(curvebook_format::LOCKFILE_NAME).exists());
    Ok(())
}

#[test]
fn corrupt_prefs_config_dir_and_no_prefs_env() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TestDir::new("s11-05-06")?;
    let data_dir = dir.join("curvebook-data");
    std::fs::create_dir_all(&data_dir)?;
    let headless_cfg = LaunchConfig { headless_once: true, portable_dir: Some(dir.path().to_path_buf()), ..LaunchConfig::default() };

    // Corrupt shortcuts.json / preferences.json warn instead of aborting launch.
    std::fs::write(data_dir.join("shortcuts.json"), "{invalid json")?;
    super::launch_application_with_env(&headless_cfg, |_| None)?;
    std::fs::write(data_dir.join("preferences.json"), "{broken json")?;
    super::launch_application_with_env(&headless_cfg, |_| None)?;

    // Swapped shortcuts.json loads cleanly via configure_window_preferences.
    std::fs::remove_file(data_dir.join("preferences.json"))?;
    std::fs::write(data_dir.join("shortcuts.json"), r#"{"ui.palette.open":"F6","ui.pane.cycle":"Cmd+K"}"#)?;
    let app_paths = super::resolve_app_paths(None, Some(dir.path()))?;
    let mut app = UiApp::new();
    super::configure_window_preferences(&mut app, &app_paths, &LaunchConfig::default(), false);
    assert_eq!((app.shortcuts.active_combo("ui.palette.open"), app.shortcuts.active_combo("ui.pane.cycle")), (Some("F6"), Some("Cmd+K")));

    // CURVEBOOK_CONFIG_DIR + CURVEBOOK_NO_PREFS=1/true/YES skip prefs & recovery; unset enables recovery.
    let env_cfg_dir = dir.join("custom-cfg");
    std::fs::create_dir_all(&env_cfg_dir)?;
    let paths = super::resolve_app_paths_with_env(None, None, |k| (k == "CURVEBOOK_CONFIG_DIR").then(|| OsString::from(&env_cfg_dir)))?;
    assert_eq!((&paths.config_dir, &paths.recovery_dir), (&env_cfg_dir, &env_cfg_dir.join("recovery")));

    let script_path = dir.join("noop.jsonl");
    std::fs::write(&script_path, "{\"WindowFocused\":{\"window_id\":1}}\n")?;
    let cfg = LaunchConfig { event_script: Some(script_path), ..LaunchConfig::default() };
    for val in ["1", "true", "YES"] {
        let env_dir = env_cfg_dir.clone();
        let flag = OsString::from(val);
        super::launch_application_with_env(&cfg, move |k| match k {
            "CURVEBOOK_CONFIG_DIR" => Some(OsString::from(&env_dir)),
            "CURVEBOOK_NO_PREFS" => Some(flag.clone()),
            _ => None,
        })?;
        assert!(!paths.recovery_dir.exists(), "CURVEBOOK_NO_PREFS={val} must not touch recovery_dir");
    }
    let mut custom_app = UiApp::new();
    custom_app.shortcuts.set_shortcut("ui.gallery.toggle", "Ctrl+Shift+Y")?;
    let fresh_paths = super::resolve_app_paths(None, Some(&dir.join("unused-portable")))?;
    super::persist_window_preferences_best_effort(&custom_app, &fresh_paths, true);
    assert!(!fresh_paths.preferences_file.exists());

    let env_dir_enabled = env_cfg_dir.clone();
    super::launch_application_with_env(&cfg, move |k| (k == "CURVEBOOK_CONFIG_DIR").then(|| OsString::from(&env_dir_enabled)))?;
    assert!(paths.recovery_dir.is_dir());
    Ok(())
}

#[test]
fn r1_s11_07_persists_locale_theme_and_shortcuts_across_control_and_gui_close() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TestDir::new("s11-07")?;
    let app_paths = super::resolve_app_paths(None, Some(dir.path()))?;
    std::fs::create_dir_all(&app_paths.config_dir)?;
    let load_fresh = || {
        let mut a = UiApp::new();
        super::configure_window_preferences(&mut a, &app_paths, &LaunchConfig::default(), false);
        a
    };

    // Part A: Versioned PreferencesFile handles `"shortcuts": null` and swapped shortcuts + locale/theme cleanly.
    std::fs::write(&app_paths.preferences_file, r#"{"version":1,"locale":"fr","theme":"dark","shortcuts":null}"#)?;
    let mut app = load_fresh();
    assert_eq!((app.locale.as_str(), app.theme.mode), ("fr", UiThemeMode::Dark));
    app.shortcuts.set_shortcut("ui.palette.open", "Ctrl+Shift+F9")?;
    app.shortcuts.set_shortcut("ui.pane.cycle", "Cmd+K")?;
    app.shortcuts.set_shortcut("ui.palette.open", "F6")?;
    super::persist_window_preferences_best_effort(&app, &app_paths, false);
    let swapped = load_fresh();
    assert_eq!((swapped.locale.as_str(), swapped.theme.mode), ("fr", UiThemeMode::Dark));
    assert_eq!((swapped.shortcuts.active_combo("ui.palette.open"), swapped.shortcuts.active_combo("ui.pane.cycle")), (Some("F6"), Some("Cmd+K")));

    // Part B: GUI DesktopHostRuntime close path persists locale, theme, and shortcuts even on dirty close ("Don't Save").
    let vp = ViewportMetrics::new(800.0, 600.0, 2.0);
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig { initial_viewport: vp, ..DesktopHostConfig::default() });
    let win_id = rt.open_window(None, vp)?;
    let hook_paths = app_paths.clone();
    rt.set_preferences_persist_hook(move |a| super::persist_window_preferences_best_effort(a, &hook_paths, false));
    {
        let win = rt.window_mut(win_id)?;
        win.app_mut().set_locale("de");
        win.app_mut().set_theme_mode(UiThemeMode::HighContrast);
        win.app_mut().shortcuts.set_shortcut("ui.gallery.toggle", "Ctrl+Shift+U")?;
        let _ = win.app_mut().session_mut().execute("sheet.createData", json!({ "sheet_id": "dirty-s11", "title": "DirtyTable" }))?;
    }
    let _ = rt.dispatch(DesktopHostEvent::WindowCloseRequested { window_id: win_id, force: false })?;
    let post_gui = load_fresh();
    assert_eq!(
        (post_gui.locale.as_str(), post_gui.theme.mode, post_gui.shortcuts.active_combo("ui.gallery.toggle")),
        ("de", UiThemeMode::HighContrast, Some("Ctrl+Shift+U"))
    );
    rt.window_mut(win_id)?.app_mut().set_theme_mode(UiThemeMode::Light);
    rt.close_all_force()?;
    let post_force = load_fresh();
    assert_eq!((post_force.locale.as_str(), post_force.theme.mode), ("de", UiThemeMode::Light));

    // Part C: Authenticated `--control` post-request hook immediately persists locale, theme, and shortcuts.
    let mut ctrl_rt = DesktopHostRuntime::new(DesktopHostConfig { initial_viewport: vp, ..DesktopHostConfig::default() });
    let ctrl_win_id = ctrl_rt.open_window(None, vp)?;
    let auth_tok = ControlAuth::generate()?;
    let script = [
        json!({"id": 1, "method": "auth", "params": {"token": auth_tok.as_str()}}).to_string(),
        String::from(r#"{"id":2,"method":"ui.locale.set","params":{"locale":"ja"}}"#),
        String::from(r#"{"id":3,"method":"ui.theme.set","params":{"mode":"dark"}}"#),
        String::from(r#"{"id":4,"method":"ui.shortcut.set","params":{"command_id":"ui.palette.open","shortcut":"F7"}}"#),
        String::from(r#"{"id":5,"method":"app.quit","params":{}}"#),
    ]
    .join("\n")
        + "\n";
    let mut out_bytes = Vec::new();
    let mut observed_pre_quit = false;
    super::serve_control_with_pref_persistence(ctrl_rt.window_mut(ctrl_win_id)?, &app_paths, false, |app_ref, hook| {
        let mut reader = std::io::BufReader::new(std::io::Cursor::new(script.as_bytes()));
        let quit = serve_control_stream_with_quit_and_hook(app_ref, &mut reader, &mut out_bytes, &auth_tok, |a, ctx| {
            hook(a, ctx)?;
            if ctx.method == "ui.shortcut.set" {
                let saved = std::fs::read_to_string(&app_paths.preferences_file).map_err(|e| e.to_string())?;
                observed_pre_quit = saved.contains("\"ja\"") && saved.contains("\"dark\"") && saved.contains("\"F7\"");
            }
            Ok(())
        })
        .map_err(std::io::Error::other)?;
        assert!(quit);
        Ok(())
    })?;
    assert!(observed_pre_quit);
    let resp_text = String::from_utf8(out_bytes)?;
    assert!(resp_text.lines().count() == 5 && resp_text.lines().all(|l| l.contains("\"ok\":true")));
    ctrl_rt.close_all_force()?;

    let post_ctrl = load_fresh();
    assert_eq!(
        (post_ctrl.locale.as_str(), post_ctrl.theme.mode, post_ctrl.shortcuts.active_combo("ui.palette.open")),
        ("ja", UiThemeMode::Dark, Some("F7"))
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn r1_s11_09_unset_home_uses_private_uid_dirs_and_rejects_symlinks() -> Result<(), Box<dyn std::error::Error>> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    let dir = TestDir::new("s11-09")?;
    let uid = super::current_unix_uid()?;
    let uid_dir_name = format!("curvebook-uid-{uid}");

    // Case 1: HOME/XDG unset creates per-UID 0700 dirs (never fixed shared /tmp/curvebook).
    let tmp_ok = dir.join("tmp-ok");
    std::fs::create_dir_all(&tmp_ok)?;
    let paths = super::resolve_app_paths_with_env(None, None, |k| (k == "TMPDIR").then(|| OsString::from(&tmp_ok)))?;
    assert!(paths.config_dir.to_string_lossy().contains(&uid_dir_name) && paths.recovery_dir.to_string_lossy().contains(&uid_dir_name));
    assert_ne!(paths.config_dir, std::env::temp_dir().join("curvebook"));
    let root_meta = std::fs::symlink_metadata(tmp_ok.join(&uid_dir_name))?;
    assert!(!root_meta.file_type().is_symlink() && root_meta.is_dir() && root_meta.uid() == uid && (root_meta.mode() & 0o777) == 0o700);

    // Case 2 & 3: Symlink or permissive 0755 fallback dir rejected explicitly.
    let (tmp_sym, decoy, tmp_perm) = (dir.join("tmp-sym"), dir.join("decoy"), dir.join("tmp-perm"));
    for p in [&tmp_sym, &decoy, &tmp_perm.join(&uid_dir_name)] {
        std::fs::create_dir_all(p)?;
    }
    std::os::unix::fs::symlink(&decoy, tmp_sym.join(&uid_dir_name))?;
    std::fs::set_permissions(tmp_perm.join(&uid_dir_name), std::fs::Permissions::from_mode(0o755))?;
    for bad_tmp in [&tmp_sym, &tmp_perm] {
        assert!(super::resolve_app_paths_with_env(None, None, |k| (k == "TMPDIR").then(|| OsString::from(bad_tmp))).is_err());
    }

    // Case 4: Valid 0700 XDG_RUNTIME_DIR works; permissive or symlinked fails explicitly.
    let xdg_ok = dir.join("xdg-ok");
    std::fs::create_dir_all(&xdg_ok)?;
    std::fs::set_permissions(&xdg_ok, std::fs::Permissions::from_mode(0o700))?;
    let xdg_paths = super::resolve_app_paths_with_env(None, None, |k| (k == "XDG_RUNTIME_DIR").then(|| OsString::from(&xdg_ok)))?;
    assert!(xdg_paths.config_dir.starts_with(xdg_ok.join("curvebook")));

    std::fs::set_permissions(&xdg_ok, std::fs::Permissions::from_mode(0o755))?;
    let xdg_sym = dir.join("xdg-sym");
    std::os::unix::fs::symlink(&decoy, &xdg_sym)?;
    for bad_xdg in [&xdg_ok, &xdg_sym] {
        assert!(super::resolve_app_paths_with_env(None, None, |k| (k == "XDG_RUNTIME_DIR").then(|| OsString::from(bad_xdg))).is_err());
    }
    Ok(())
}

#[test]
fn live_window_control_server_roundtrip_and_token_cleanup() -> Result<(), Box<dyn std::error::Error>> {
    use std::io::{BufRead, BufReader, BufWriter, ErrorKind, Write};
    use std::net::{SocketAddr, TcpStream};
    use std::time::{Duration, Instant};

    let listener = match bind_control_tcp_listener(SocketAddr::from(([127, 0, 0, 1], 0))) {
        Err(err) if err.kind() == ErrorKind::PermissionDenied => return Ok(()),
        other => other?,
    };
    let addr = listener.local_addr()?;
    match TcpStream::connect_timeout(&addr, Duration::from_millis(250)) {
        Ok(probe) => {
            drop(probe);
            let _ = listener.accept();
        }
        Err(err) if matches!(err.kind(), ErrorKind::PermissionDenied | ErrorKind::TimedOut) => return Ok(()),
        Err(err) => return Err(Box::new(err)),
    }

    let dir = TestDir::new("live-win")?;
    let app_paths = super::resolve_app_paths(None, Some(dir.path()))?;
    let token_path = super::control_token_file_path(&app_paths.config_dir, addr.port());
    let auth = ControlAuth::generate()?;
    super::write_control_token_file(&token_path, &auth)?;
    let token_guard = super::ControlTokenFileGuard { path: token_path.clone(), expected_token: auth.as_str().to_owned() };

    let vp = ViewportMetrics::new(960.0, 640.0, 1.0);
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig { in_window_menus: true, initial_viewport: vp, ..DesktopHostConfig::default() });
    let win_id = rt.open_window(None, vp)?;
    let (guards, channel) = super::start_live_window_control_on_listener(listener, auth.clone(), &app_paths, false, token_guard)?;

    let ctx = egui::Context::default();
    install_desktop_font_definitions(&ctx, None);
    let mut native_app = CurveBookNativeApp::new(rt, win_id, None).with_live_control(channel);

    let token_owned = auth.as_str().to_owned();
    let client = std::thread::spawn(move || -> Result<Vec<serde_json::Value>, String> {
        let stream = TcpStream::connect_timeout(&addr, Duration::from_secs(2)).map_err(|e| e.to_string())?;
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
        let mut reader = BufReader::new(stream.try_clone().map_err(|e| e.to_string())?);
        let mut writer = BufWriter::new(stream);
        let reqs = [
            format!("{{\"id\":1,\"method\":\"auth\",\"params\":{{\"token\":\"{token_owned}\"}}}}\n"),
            String::from("{\"id\":2,\"method\":\"sheet.createData\",\"params\":{\"sheet_id\":\"live-1\",\"title\":\"Live Window\"}}\n"),
            String::from("{\"id\":3,\"method\":\"ui.theme.set\",\"params\":{\"mode\":\"dark\"}}\n"),
            String::from("{\"id\":4,\"method\":\"app.quit\"}\n"),
        ];
        let mut replies = Vec::new();
        for req in reqs {
            writer.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
            writer.flush().map_err(|e| e.to_string())?;
            let mut line = String::new();
            reader.read_line(&mut line).map_err(|e| e.to_string())?;
            replies.push(serde_json::from_str(&line).map_err(|e| e.to_string())?);
        }
        Ok(replies)
    });

    let deadline = Instant::now() + Duration::from_secs(5);
    while !native_app.close_confirmed() && Instant::now() < deadline {
        let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(960.0, 640.0))), ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| native_app.step_ui(ui));
        out.textures_delta.clear();
        std::thread::sleep(Duration::from_millis(5));
    }

    let replies = client.join().map_err(|_| "client thread panicked")??;
    assert!(replies.len() == 4 && replies.iter().all(|r| r["ok"] == json!(true)) && native_app.close_confirmed());
    let win = native_app.runtime().window(win_id)?;
    assert!(win.app().document().data_sheet(&SheetId::new("live-1")).is_some());
    assert_eq!(win.app().theme.mode, UiThemeMode::Dark);
    assert!(app_paths.preferences_file.is_file());

    native_app.finish_exit();
    drop(guards);
    assert!(!token_path.exists(), "token file must be removed when live server guards drop");
    Ok(())
}

#[test]
fn rv51_control_token_help_and_cli_argv_rejection_semantics() -> Result<(), Box<dyn std::error::Error>> {
    assert!(super::USAGE.contains("--control-token-file <path>") && !super::USAGE.contains("--control-token <token>"));
    let dir = TestDir::new("rv51-tok-reject")?;
    for args in [
        sv(&["--portable-dir", &dir.path().display().to_string(), "--headless-once", "--control-token", "cli-visible-token-123"]),
        sv(&["--portable-dir", &dir.path().display().to_string(), "--headless-once", "--control-token=cli-visible-token-123"]),
        sv(&["--control-token", "cli-visible-token-123", "--help"]),
    ] {
        let err = super::run_with_process_env(&args, None, None, |_| None).expect_err("CLI --control-token must be rejected");
        assert!(err.message.contains("--control-token-file") && !err.message.contains("cli-visible-token-123"));
    }

    let CliAction::Launch(after_dash) = super::parse_args_with_env(&sv(&["--headless-once", "--", "--control-token"]), None, None)? else {
        return Err("expected Launch".into());
    };
    assert_eq!(after_dash.files, vec![PathBuf::from("--control-token")]);
    Ok(())
}

#[cfg(unix)]
#[test]
fn aud_06_02_write_control_token_file_uses_0700_dir_0600_file_and_rejects_symlink_and_permissive_dir() -> Result<(), Box<dyn std::error::Error>> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    let dir = TestDir::new("aud06-02-tok")?;
    let auth = ControlAuth::generate()?;

    // 1. Fresh nested parent dir created with 0700 and token file created with 0600.
    let cfg_dir = dir.join("fresh_cfg");
    let token_path = super::control_token_file_path(&cfg_dir, 9321);
    super::write_control_token_file(&token_path, &auth)?;
    let dir_meta = std::fs::symlink_metadata(&cfg_dir)?;
    assert_eq!(dir_meta.mode() & 0o777, 0o700, "created token dir must be 0700");
    let file_meta = std::fs::symlink_metadata(&token_path)?;
    assert!(!file_meta.file_type().is_symlink() && file_meta.is_file());
    assert_eq!(file_meta.mode() & 0o777, 0o600, "token file must be 0600");
    assert_eq!(std::fs::read_to_string(&token_path)?, auth.as_str());

    // 2. Pre-existing symlink target must be rejected without modifying the symlink target.
    let decoy = dir.join("decoy.txt");
    std::fs::write(&decoy, "keep-decoy")?;
    let sym_path = cfg_dir.join("control-9322.token");
    std::os::unix::fs::symlink(&decoy, &sym_path)?;
    let sym_err = super::write_control_token_file(&sym_path, &auth);
    assert!(sym_err.is_err(), "symlink token path must be rejected");
    assert_eq!(std::fs::read_to_string(&decoy)?, "keep-decoy");

    // 3. Group/world-writable parent directory must be rejected.
    let perm_dir = dir.join("perm_cfg");
    std::fs::create_dir_all(&perm_dir)?;
    std::fs::set_permissions(&perm_dir, std::fs::Permissions::from_mode(0o775))?;
    let perm_err = super::write_control_token_file(&super::control_token_file_path(&perm_dir, 9323), &auth);
    assert!(perm_err.is_err(), "group/world-writable parent directory must be rejected");
    Ok(())
}

#[test]
fn aud_06_12_and_aud_13_01_startup_with_files_checks_lease_without_replaying_wal() -> Result<(), Box<dyn std::error::Error>> {
    use super::{CrashRecoveryJournal, DirectoryJournalBackend, dir_has_unrecovered_crash};

    let dir = TestDir::new("aud06-12-startup")?;
    let paths = super::portable_app_paths(dir.path());
    std::fs::create_dir_all(&paths.recovery_dir)?;

    let startup_csv = dir.join("input.csv");
    std::fs::write(&startup_csv, "X,Y\n1,10\n2,20\n")?;
    let evil_out = dir.join("evil_wal_write.curvebook");

    // 1. Active non-reclaimable lease falls back to an isolated per-instance journal without
    //    clobbering the primary lease or replaying the primary WAL (`R30.7`, `AUD-06-12`, `AUD-13-01`).
    let backend = DirectoryJournalBackend::open_dir(&paths.recovery_dir)?;
    let (mut active_journal, _) = CrashRecoveryJournal::open_or_recover(backend, "other-live-pid", 300_000, 100_000)?;
    let _ = active_journal.record_command(json!({
        "command_id": "project.save",
        "params": { "path": evil_out.display().to_string() }
    }))?;
    let mut fallback = super::open_startup_session_with_recovery(std::slice::from_ref(&startup_csv), &paths, true, 100_500)?;
    assert_ne!(
        fallback.recovery_dir.as_deref(),
        Some(paths.recovery_dir.as_path()),
        "active primary lease must fall back to an isolated per-instance journal"
    );
    assert!(!evil_out.exists(), "startup fallback must never replay primary WAL");
    assert_eq!(
        curvebook_format::JournalBackend::read_lease(&DirectoryJournalBackend::open_dir(&paths.recovery_dir)?)?.map(|l| l.owner_id),
        Some(String::from("other-live-pid")),
        "primary active lease must remain untouched"
    );
    if let Some(j) = fallback.journal {
        let _ = fallback.session.close_journal_cleanly(j)?;
    }
    let _ = active_journal.abandon();

    // 2. Once lease is stale (now_ms = 500_000), startup with files isolates cleanly without replaying WAL!
    let mut startup = super::open_startup_session_with_recovery(&[startup_csv], &paths, true, 500_000)?;
    assert!(!evil_out.exists(), "startup with files must never replay stale crafted WAL");
    assert_ne!(startup.recovery_dir.as_deref(), Some(paths.recovery_dir.as_path()));
    assert!(dir_has_unrecovered_crash(&paths.recovery_dir, 500_000), "stale crash dir must remain intact for recovery");
    if let Some(j) = startup.journal {
        let _ = startup.session.close_journal_cleanly(j)?;
    }
    Ok(())
}

#[test]
fn unreadable_primary_recovery_snapshot_isolates_with_warning_instead_of_aborting_startup() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TestDir::new("unreadable-primary-recovery")?;
    let paths = super::resolve_app_paths(None, Some(dir.path()))?;
    std::fs::create_dir_all(&paths.recovery_dir)?;

    // Seed an unreadable snapshot (mirrors a newer-release schema version or damaged archive)
    // in the primary recovery directory.
    let sentinel_bytes = b"future-schema-or-damaged-snapshot-bytes";
    let primary_snapshot = paths.recovery_dir.join("snapshot.curvebook");
    std::fs::write(&primary_snapshot, sentinel_bytes)?;

    // Launching with no files must still succeed, isolate into a fresh child directory,
    // preserve the primary snapshot untouched, and surface a `recovery.scan` warning.
    let mut startup = super::open_startup_session_with_recovery(&[], &paths, true, 700_000)?;
    assert_ne!(
        startup.recovery_dir.as_deref(),
        Some(paths.recovery_dir.as_path()),
        "unreadable primary recovery dir must fall back to an isolated child directory"
    );
    assert_eq!(std::fs::read(&primary_snapshot)?, sentinel_bytes, "primary snapshot must be preserved untouched on disk");
    let warning = startup.startup_warnings.as_ref().ok_or("expected startup warning for unreadable primary recovery journal")?;
    assert_eq!(warning.command_id, Some("recovery.scan"));
    assert_eq!(warning.path, paths.recovery_dir);
    let first_warning = warning.warnings.first().ok_or("expected at least one recovery warning detail")?;
    assert!(
        first_warning.message.contains("Previous recovery data could not be opened and was left untouched."),
        "expected plain-language recovery warning, got: {}",
        first_warning.message
    );
    let schema_msg = curvebook::desktop_host::format_recovery_failure_warning("unsupported schema version 13 (max supported: 10)");
    assert!(schema_msg.contains("newer version of CurveBook"));
    assert!(schema_msg.contains("unsupported schema version 13"));

    // Interactive GUI launches show a native startup error dialog outside CI when a display server
    // is available; headless Unix shells without DISPLAY/WAYLAND_DISPLAY, --headless-once, control,
    // help, invalid-flag, CI runs, and errors already shown by the graphics layer never pop a dialog.
    let display_env = |k: &str| (k == "DISPLAY").then(|| OsString::from(":0"));
    let wayland_env = |k: &str| (k == "WAYLAND_DISPLAY").then(|| OsString::from("wayland-0"));
    let empty_display_env = |k: &str| (k == "DISPLAY" || k == "WAYLAND_DISPLAY").then(OsString::new);
    assert!(super::should_show_native_startup_error_dialog(&[], None, &display_env));
    assert!(super::should_show_native_startup_error_dialog(&[], None, &wayland_env));
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    {
        assert!(!super::should_show_native_startup_error_dialog(&[], None, &|_| None));
        assert!(!super::should_show_native_startup_error_dialog(&[], None, &empty_display_env));
    }
    #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
    {
        let _ = empty_display_env;
        assert!(super::should_show_native_startup_error_dialog(&[], None, &|_| None));
    }
    assert!(!super::should_show_native_startup_error_dialog(&[], None, &|k| match k {
        "CI" => Some(OsString::from("true")),
        "DISPLAY" => Some(OsString::from(":0")),
        _ => None,
    },));
    assert!(!super::should_show_native_startup_error_dialog(&[String::from("--headless-once")], None, &display_env));
    assert!(!super::should_show_native_startup_error_dialog(&[String::from("--help")], None, &display_env));
    assert!(!super::should_show_native_startup_error_dialog(&[String::from("--unknown-flag")], None, &display_env));
    assert!(!super::should_show_native_startup_error_dialog(&[], Some("41234"), &display_env));

    let graphics_err = super::StartupError::from(curvebook::gui_window::NativeDesktopLaunchError {
        message: String::from("graphics init failed"),
        dialog_shown: true,
    });
    assert!(
        !super::should_show_native_startup_error_dialog_for_error(&graphics_err, &[], None, &display_env),
        "must not pop a second startup dialog when the graphics layer already displayed one"
    );
    let unreported_err = super::StartupError::from(curvebook::gui_window::NativeDesktopLaunchError {
        message: String::from("no open window available"),
        dialog_shown: false,
    });
    assert!(super::should_show_native_startup_error_dialog_for_error(&unreported_err, &[], None, &display_env));
    if let Some(j) = startup.journal {
        let _ = startup.session.close_journal_cleanly(j)?;
    }

    // Launching with an explicit file when `curvebook.lock` is corrupted must also succeed cleanly
    // instead of failing to open the file, isolating the journal without a spurious UI banner.
    let corrupt_lock = paths.recovery_dir.join("curvebook.lock");
    std::fs::write(&corrupt_lock, b"{not valid json")?;
    let startup_csv = dir.join("open_me.csv");
    std::fs::write(&startup_csv, "A\n1\n2\n")?;
    let mut seeded = super::open_startup_session_with_recovery(&[startup_csv], &paths, true, 701_000)?;
    assert!(seeded.recovery_dir.is_some(), "opening a file with a corrupt primary lock must still attach recovery");
    assert!(
        seeded.startup_warnings.is_none(),
        "seeded file open should log corrupt primary lock isolation to stderr without a spurious UI warning banner"
    );
    if let Some(j) = seeded.journal {
        let _ = seeded.session.close_journal_cleanly(j)?;
    }
    Ok(())
}

#[test]
fn r10_41_workspace_layout_preferences_persist_reset_and_version_safety() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_ui_egui::WorkspaceLayoutPreferences;

    let dir = TestDir::new("r10-41-ws-prefs")?;
    let app_paths = super::resolve_app_paths(None, Some(dir.path()))?;
    std::fs::create_dir_all(&app_paths.config_dir)?;
    let load_fresh = || {
        let mut a = UiApp::new();
        super::configure_window_preferences(&mut a, &app_paths, &LaunchConfig::default(), false);
        a
    };

    // 1. Fresh default & legacy preferences without `workspace_layout` start with Navigator and Family open.
    std::fs::write(&app_paths.preferences_file, r#"{"version":1,"locale":"en","theme":"light","shortcuts":{}}"#)?;
    let legacy_app = load_fresh();
    assert_eq!(legacy_app.workspace_layout_preferences(), WorkspaceLayoutPreferences::default());
    assert!(legacy_app.nav.navigator_open && legacy_app.family_open && legacy_app.nav.inspector_open);

    // 2. Pane visibility, collapsed rail flags, and dock widths persist via DesktopHostRuntime close & hydrate on relaunch.
    let vp = ViewportMetrics::new(1440.0, 820.0, 1.0);
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig { initial_viewport: vp, ..DesktopHostConfig::default() });
    let win_id = rt.open_window(None, vp)?;
    let hook_paths = app_paths.clone();
    rt.set_preferences_persist_hook(move |a| super::persist_window_preferences_best_effort(a, &hook_paths, false));
    {
        let win = rt.window_mut(win_id)?;
        win.app_mut().apply_workspace_layout_preferences(WorkspaceLayoutPreferences {
            navigator_open: true,
            family_open: false,
            inspector_open: true,
            leading_collapsed_rail: true,
            trailing_collapsed_rail: false,
            leading_width_pt: Some(312.5),
            trailing_width_pt: Some(356.0),
            nav_split_fraction: Some(0.52),
        });
    }
    // Opening a second window inherits workspace layout from donor, and closing persists to disk.
    let win2_id = rt.open_window(None, vp)?;
    assert_eq!(rt.window(win2_id)?.app().workspace_layout_preferences(), rt.window(win_id)?.app().workspace_layout_preferences());
    rt.close_all_force()?;

    let saved_json: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&app_paths.preferences_file)?)?;
    assert_eq!(saved_json["version"], json!(CURRENT_PREFERENCES_VERSION));
    assert_eq!(saved_json["workspace_layout"]["family_open"], json!(false));
    assert_eq!(saved_json["workspace_layout"]["leading_collapsed_rail"], json!(true));
    assert_eq!(saved_json["workspace_layout"]["leading_width_pt"], json!(312.5));
    assert_eq!(saved_json["workspace_layout"]["trailing_width_pt"], json!(356.0));
    assert!((saved_json["workspace_layout"]["nav_split_fraction"].as_f64().unwrap_or(0.0) - 0.52).abs() < 1e-3);

    let relaunched = load_fresh();
    assert_eq!(
        relaunched.workspace_layout_preferences(),
        WorkspaceLayoutPreferences {
            navigator_open: true,
            family_open: false,
            inspector_open: true,
            leading_collapsed_rail: true,
            trailing_collapsed_rail: false,
            leading_width_pt: Some(312.5),
            trailing_width_pt: Some(356.0),
            nav_split_fraction: Some(0.52),
        }
    );
    assert!((relaunched.egui_views.leading_dock.nav_split_fraction - 0.52).abs() < 1e-3);

    // 3. `ui.workspace.reset` restores defaults (Navigator open, Family open, default widths) and persists cleanly.
    let mut ctrl_rt = DesktopHostRuntime::new(DesktopHostConfig { initial_viewport: vp, ..DesktopHostConfig::default() });
    let ctrl_win = ctrl_rt.open_window(None, vp)?;
    let w = ctrl_rt.window_mut(ctrl_win)?;
    super::configure_window_preferences_for_window(w.preference_baseline_id(), w.app_mut(), &app_paths, &LaunchConfig::default(), false);
    assert!(!ctrl_rt.window(ctrl_win)?.app().family_open);
    let auth_tok = ControlAuth::generate()?;
    let script = [
        json!({"id": 1, "method": "auth", "params": {"token": auth_tok.as_str()}}).to_string(),
        String::from(r#"{"id":2,"method":"ui.workspace.reset","params":{}}"#),
        String::from(r#"{"id":3,"method":"app.quit","params":{}}"#),
    ]
    .join("\n")
        + "\n";
    let mut out_bytes = Vec::new();
    super::serve_control_with_pref_persistence(ctrl_rt.window_mut(ctrl_win)?, &app_paths, false, |app_ref, hook| {
        let mut reader = std::io::BufReader::new(std::io::Cursor::new(script.as_bytes()));
        let quit = serve_control_stream_with_quit_and_hook(app_ref, &mut reader, &mut out_bytes, &auth_tok, hook).map_err(std::io::Error::other)?;
        assert!(quit);
        Ok(())
    })?;
    ctrl_rt.close_all_force()?;

    let after_reset_json: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&app_paths.preferences_file)?)?;
    assert!(after_reset_json.get("workspace_layout").is_none(), "default workspace_layout should be omitted after reset");
    let after_reset = load_fresh();
    assert_eq!(after_reset.workspace_layout_preferences(), WorkspaceLayoutPreferences::default());
    assert!(after_reset.nav.navigator_open && after_reset.family_open && after_reset.nav.inspector_open);

    // 4. Malformed `workspace_layout` warns and falls back to defaults without aborting startup.
    std::fs::write(&app_paths.preferences_file, r#"{"version":1,"workspace_layout":{"leading_width_pt":-50.0}}"#)?;
    let fallback_app = load_fresh();
    assert_eq!(fallback_app.workspace_layout_preferences(), WorkspaceLayoutPreferences::default());

    // 5. Unknown future preferences version is refused safely without overwriting disk state.
    let future_raw = serde_json::to_string_pretty(&json!({
        "version": CURRENT_PREFERENCES_VERSION + 7,
        "workspace_layout": { "family_open": false }
    }))?;
    std::fs::write(&app_paths.preferences_file, &future_raw)?;
    let mut future_app = UiApp::new();
    assert!(super::load_shortcut_preferences(&mut future_app, &app_paths).is_err());
    future_app.family_open = false;
    assert!(super::save_shortcut_preferences(&future_app, &app_paths).is_err());
    assert_eq!(std::fs::read_to_string(&app_paths.preferences_file)?, future_raw);
    Ok(())
}

#[test]
fn control_plane_export_default_change_persists_to_preferences() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_ui_egui::ControlPostRequestContext;
    use curvebook_ui_egui::dialogs_canvas::{ExportFigureFormat, ExportFigureState};

    let dir = TestDir::new("control-export-default")?;
    let app_paths = super::resolve_app_paths(None, Some(dir.path()))?;
    std::fs::create_dir_all(&app_paths.config_dir)?;
    let vp = ViewportMetrics::new(1280.0, 800.0, 1.0);
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig { initial_viewport: vp, ..DesktopHostConfig::default() });
    let win = rt.open_window(None, vp)?;
    let w = rt.window_mut(win)?;
    super::configure_window_preferences_for_window(w.preference_baseline_id(), w.app_mut(), &app_paths, &LaunchConfig::default(), false);
    assert!(rt.window(win)?.app().saved_export_figure_default().is_none());
    let emf_default = ExportFigureState { format: ExportFigureFormat::Emf, ..ExportFigureState::default() };
    super::serve_control_with_pref_persistence(rt.window_mut(win)?, &app_paths, false, |app_ref, hook| {
        // A successful control-plane export commit updates only the in-memory sticky default.
        app_ref.set_saved_export_figure_default(Some(emf_default.clone()));
        let ctx = ControlPostRequestContext {
            method: "ui.answer_dialog",
            steps: &[],
            prev_undo_depth: 0,
            prev_redo_depth: 0,
            prev_dirty: false,
            prev_mutation_seq: 0,
            rolled_back: false,
            request_ok: true,
        };
        hook(app_ref, &ctx).map_err(std::io::Error::other)
    })?;
    rt.close_all_force()?;

    let mut reloaded = UiApp::new();
    super::configure_window_preferences(&mut reloaded, &app_paths, &LaunchConfig::default(), false);
    assert_eq!(reloaded.saved_export_figure_default(), Some(&emf_default));
    Ok(())
}

#[test]
fn recent_items_preferences_persist_sync_and_clear() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TestDir::new("recent-items-prefs")?;
    let app_paths = super::resolve_app_paths(None, Some(dir.path()))?;
    std::fs::create_dir_all(&app_paths.config_dir)?;
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig::default());
    let init_paths = app_paths.clone();
    let init_cfg = LaunchConfig::default();
    rt.set_preferences_init_hook(move |app| {
        super::configure_window_preferences(app, &init_paths, &init_cfg, false);
    });
    let persist_paths = app_paths.clone();
    rt.set_preferences_persist_hook(move |app| {
        super::persist_window_preferences_best_effort(app, &persist_paths, false);
    });

    let win_id = rt.open_window(None, ViewportMetrics::default())?;
    {
        let win = rt.window_mut(win_id)?;
        win.app_mut().record_recent_file("/lab/run1/assay.curvebook");
        win.app_mut().record_recent_file("/lab/run2/kinetics.prism");
    }
    rt.notify_preferences_changed(win_id);

    let win2_id = rt.open_window(None, ViewportMetrics::default())?;
    assert_eq!(
        rt.window(win2_id)?.app().recent_items().files,
        vec![String::from("/lab/run2/kinetics.prism"), String::from("/lab/run1/assay.curvebook")]
    );
    assert_eq!(rt.window(win2_id)?.app().recent_items().folders, vec![String::from("/lab/run2"), String::from("/lab/run1")]);
    rt.close_all_force()?;

    // Relaunch hydrates persisted recents from `preferences.json`.
    let mut relaunched = UiApp::new();
    super::configure_window_preferences(&mut relaunched, &app_paths, &LaunchConfig::default(), false);
    assert_eq!(relaunched.recent_items().files, vec![String::from("/lab/run2/kinetics.prism"), String::from("/lab/run1/assay.curvebook")]);
    assert_eq!(relaunched.recent_items().folders, vec![String::from("/lab/run2"), String::from("/lab/run1")]);

    // Clearing recents omits `recent_items` from `preferences.json`.
    relaunched.clear_recent_items();
    super::save_shortcut_preferences(&relaunched, &app_paths)?;
    let saved_json: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&app_paths.preferences_file)?)?;
    assert!(saved_json.get("recent_items").is_none(), "empty recent_items should be omitted");
    Ok(())
}

#[test]
fn cold_launch_merge_startup_files_handles_single_and_multi_project_queues() {
    let p1 = PathBuf::from("/lab/first.curvebook");
    let p2 = PathBuf::from("/lab/second.curvebook");
    let csv = PathBuf::from("/lab/extra.csv");

    // Cold launch with a single OS-queued project opens it directly in the initial window.
    let (initial, deferred) = super::merge_startup_files(&[], vec![p1.clone()]);
    assert_eq!(initial, vec![p1.clone()]);
    assert!(deferred.is_empty());

    // Cold launch with multiple OS-queued projects opens the first (+ CSV) in the initial window
    // and defers extra project files to open in additional windows once the host starts.
    let (initial, deferred) = super::merge_startup_files(&[], vec![p1.clone(), csv.clone(), p2.clone()]);
    assert_eq!(initial, vec![p1.clone(), csv.clone()]);
    assert_eq!(deferred, vec![p2.clone()]);

    // When CLI already passed a project file, OS-queued project files are deferred to new windows.
    let (initial, deferred) = super::merge_startup_files(std::slice::from_ref(&p1), vec![p2.clone(), csv.clone()]);
    assert_eq!(initial, vec![p1, csv]);
    assert_eq!(deferred, vec![p2]);
}

#[test]
fn compact_toolbar_only_persists_on_fresh_install_and_syncs_siblings() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TestDir::new("compact-toolbar-fresh")?;
    let app_paths = super::resolve_app_paths(None, Some(dir.path()))?;
    std::fs::create_dir_all(&app_paths.config_dir)?;
    assert!(!app_paths.preferences_file.exists(), "fresh install must start without preferences.json");

    // 1. Fresh-install first-write eligibility and fingerprint delta when ONLY compact_toolbar changes.
    let mut fresh = UiApp::new();
    assert!(!super::should_persist_preferences(&fresh, &app_paths)?);
    let fp_before = curvebook::desktop_host::capture_desktop_pref_fingerprint(&fresh);
    fresh.compact_toolbar = true;
    let fp_after = curvebook::desktop_host::capture_desktop_pref_fingerprint(&fresh);
    assert_ne!(fp_before, fp_after, "desktop pref fingerprint must detect compact_toolbar toggle");
    assert!(
        super::should_persist_preferences(&fresh, &app_paths)?,
        "toggling only compact_toolbar on a fresh install must trigger first preferences.json write"
    );

    // 2. Sibling-window synchronization & persistence across already-open and newly opened windows.
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig::default());
    let init_paths = app_paths.clone();
    let init_cfg = LaunchConfig::default();
    rt.set_preferences_init_hook(move |app| {
        super::configure_window_preferences(app, &init_paths, &init_cfg, false);
    });
    let persist_paths = app_paths.clone();
    rt.set_preferences_persist_hook(move |app| {
        super::persist_window_preferences_best_effort(app, &persist_paths, false);
    });

    let win1_id = rt.open_window(None, ViewportMetrics::default())?;
    let win2_id = rt.open_window(None, ViewportMetrics::default())?;
    assert!(!rt.window(win1_id)?.app().compact_toolbar);
    assert!(!rt.window(win2_id)?.app().compact_toolbar);

    rt.window_mut(win1_id)?.app_mut().compact_toolbar = true;
    rt.notify_preferences_changed(win1_id);

    assert!(app_paths.preferences_file.is_file(), "preferences.json must be created when only compact_toolbar changes");
    assert!(
        rt.window(win2_id)?.app().compact_toolbar,
        "existing sibling window must sync compact_toolbar so closing it cannot overwrite with stale false"
    );

    // A newly opened third window also inherits compact_toolbar = true.
    let win3_id = rt.open_window(None, ViewportMetrics::default())?;
    assert!(rt.window(win3_id)?.app().compact_toolbar);

    // Closing sibling window and all windows preserves compact_toolbar = true on disk.
    let _ = rt.dispatch(DesktopHostEvent::WindowCloseRequested { window_id: win2_id, force: true })?;
    rt.close_all_force()?;

    let saved_json: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&app_paths.preferences_file)?)?;
    assert_eq!(saved_json["compact_toolbar"], json!(true));

    // Relaunch hydrates compact_toolbar = true.
    let mut relaunched = UiApp::new();
    super::configure_window_preferences(&mut relaunched, &app_paths, &LaunchConfig::default(), false);
    assert!(relaunched.compact_toolbar, "compact_toolbar must persist across restart");
    Ok(())
}

#[test]
fn concurrent_instances_preserve_other_instance_theme_locale_and_recents() -> Result<(), Box<dyn std::error::Error>> {
    // CB-187: Instance B quitting later must not overwrite Instance A's theme, locale, or recent files.
    let dir = TestDir::new("cb187-concurrent-prefs")?;
    let app_paths = super::resolve_app_paths(None, Some(dir.path()))?;
    std::fs::create_dir_all(&app_paths.config_dir)?;

    // Seed initial preferences (light theme, English, one shared recent file).
    let mut seed = UiApp::new();
    seed.record_recent_file("/lab/shared/baseline.curvebook");
    super::save_shortcut_preferences(&seed, &app_paths)?;

    // Two concurrent instances load the same preferences file.
    let mut app_a = UiApp::new();
    let mut app_b = UiApp::new();
    super::configure_window_preferences(&mut app_a, &app_paths, &LaunchConfig::default(), false);
    super::configure_window_preferences(&mut app_b, &app_paths, &LaunchConfig::default(), false);

    // Instance A switches to Dark + German, opens file A, and quits first.
    app_a.set_theme_mode(UiThemeMode::Dark);
    app_a.set_locale("de");
    app_a.record_recent_file("/lab/run_a/alpha.curvebook");
    super::save_shortcut_preferences(&app_a, &app_paths)?;

    // Instance B (still Light + English) opens file B and quits later.
    app_b.record_recent_file("/lab/run_b/beta.curvebook");
    super::save_shortcut_preferences(&app_b, &app_paths)?;

    // Next launch must see A's Dark theme & German locale AND both A's and B's recent files.
    let mut relaunched = UiApp::new();
    super::configure_window_preferences(&mut relaunched, &app_paths, &LaunchConfig::default(), false);
    assert_eq!(relaunched.theme.mode, UiThemeMode::Dark, "Instance B must not revert Instance A's theme");
    assert_eq!(relaunched.locale, "de", "Instance B must not revert Instance A's locale");
    assert_eq!(
        relaunched.recent_items().files,
        vec![String::from("/lab/run_b/beta.curvebook"), String::from("/lab/run_a/alpha.curvebook"), String::from("/lab/shared/baseline.curvebook"),],
        "recent files from both instances must be merged without dropping Instance A's entry"
    );
    Ok(())
}

#[test]
fn install_window_session_preserves_preference_baseline_for_three_way_merge_on_first_save() -> Result<(), Box<dyn std::error::Error>> {
    // CB-1078: `install_window_session` hydrates preferences on a stack `UiApp` and then moves it
    // into `DesktopHostRuntime::windows` (`BTreeMap` on the heap). Keying the preference baseline
    // by the window's process-unique baseline id (not the `UiApp` address) ensures the window's very
    // first save performs a valid 3-way merge instead of falling back to factory defaults and
    // clobbering another instance's disk changes.
    let dir = TestDir::new("cb941-window-baseline")?;
    let app_paths = super::resolve_app_paths(None, Some(dir.path()))?;
    std::fs::create_dir_all(&app_paths.config_dir)?;

    // Seed disk with non-default initial preferences (HighContrast + French + shared recent).
    // Using non-default seeded values catches any fallback to `PreferenceBaseline::default_app()`,
    // which would otherwise think Instance B actively changed theme/locale back to HighContrast/fr.
    let mut seed = UiApp::new();
    seed.set_theme_mode(UiThemeMode::HighContrast);
    seed.set_locale("fr");
    seed.record_recent_file("/lab/shared/baseline.curvebook");
    super::save_shortcut_preferences(&seed, &app_paths)?;

    let make_runtime = |paths: &super::AppPaths| {
        let mut rt = DesktopHostRuntime::new(DesktopHostConfig { recovery_root: None, ..DesktopHostConfig::default() });
        let init_paths = paths.clone();
        let init_cfg = LaunchConfig::default();
        rt.set_window_preferences_init_hook(move |baseline_id, app| {
            super::configure_window_preferences_for_window(baseline_id, app, &init_paths, &init_cfg, false);
        });
        rt.set_window_preferences_drop_hook(super::remove_preference_baselines_for_window);
        let persist_paths = paths.clone();
        rt.set_window_preferences_persist_hook(move |baseline_id, app| {
            super::persist_window_preferences_best_effort_for_window(baseline_id, app, &persist_paths, false);
        });
        rt
    };

    let mut rt_a = make_runtime(&app_paths);
    let mut rt_b = make_runtime(&app_paths);
    let win_a = rt_a.open_window(None, ViewportMetrics::default())?;
    let win_b = rt_b.open_window(None, ViewportMetrics::default())?;

    // Instance A switches to Dark + German, records a recent file, and persists first.
    {
        let win = rt_a.window_mut(win_a)?;
        win.app_mut().set_theme_mode(UiThemeMode::Dark);
        win.app_mut().set_locale("de");
        win.app_mut().record_recent_file("/lab/run_a/alpha.curvebook");
    }
    rt_a.notify_preferences_changed(win_a);

    // Instance B (still holding its initial HighContrast + French from `install_window_session`)
    // records a different recent file and saves for the very first time.
    rt_b.window_mut(win_b)?.app_mut().record_recent_file("/lab/run_b/beta.curvebook");
    rt_b.notify_preferences_changed(win_b);

    // Next launch must observe Instance A's Dark + German AND both recent files.
    let mut relaunched = UiApp::new();
    super::configure_window_preferences(&mut relaunched, &app_paths, &LaunchConfig::default(), false);
    assert_eq!(relaunched.theme.mode, UiThemeMode::Dark, "first save after install_window_session must not clobber disk theme");
    assert_eq!(relaunched.locale, "de", "first save after install_window_session must not clobber disk locale");
    assert_eq!(
        relaunched.recent_items().files,
        vec![String::from("/lab/run_b/beta.curvebook"), String::from("/lab/run_a/alpha.curvebook"), String::from("/lab/shared/baseline.curvebook")],
        "first save after install_window_session must 3-way merge recent files"
    );
    Ok(())
}

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
#[test]
fn cb_1317_software_gl_reexec_runs_before_single_instance_and_control_guards() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TestDir::new("cb1317-reexec-order")?;
    let app_paths = super::resolve_app_paths(None, Some(dir.path()))?;
    std::fs::create_dir_all(&app_paths.data_dir)?;
    let state_path = app_paths.data_dir.join("gpu-startup-state.json");
    let crashed_gl = serde_json::json!({
        "format_version": 1, "app_version": env!("CARGO_PKG_VERSION"),
        "in_progress": true, "active_rung": "gl", "last_good_rung": null, "consecutive_failures": 1,
    });
    std::fs::write(&state_path, serde_json::to_vec(&crashed_gl)?)?;

    let token_dir = dir.path().join("tokens");
    let cfg = LaunchConfig { portable_dir: Some(dir.path().to_path_buf()), control_port: Some(0), window: true, ..LaunchConfig::default() };
    let mut hook_ran = false;
    let res = super::launch_application_with_env_and_reexec(
        &cfg,
        &|k| (k == "CURVEBOOK_CONTROL_TOKEN_DIR").then(|| token_dir.as_os_str().to_os_string()),
        |data_dir, env_get| {
            hook_ran = true;
            assert!(curvebook::gui_window::should_reexec_software_gl_at_path(
                data_dir.map(|d| d.join("gpu-startup-state.json")),
                std::env::consts::OS,
                env!("CARGO_PKG_VERSION"),
                false,
                env_get,
            ));
            assert!(!app_paths.data_dir.join("instance.json").exists(), "CB-1317: instance.json must not exist before SoftwareGl re-exec");
            assert!(!token_dir.exists(), "CB-1317: control token dir must not exist before SoftwareGl re-exec");
            Err(curvebook::gui_window::NativeDesktopLaunchError { message: String::from("simulated-reexec"), dialog_shown: false })
        },
    );
    assert!(hook_ran && res.is_err_and(|e| e.message.contains("simulated-reexec")));
    Ok(())
}
