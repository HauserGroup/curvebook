//! Restart-persistence, multi-window sync, reset-clearing, and malformed-JSON resilience tests
//! for `ImportWizardSavedPreset` in `preferences.json` (`R34.8`).

use curvebook::desktop_host::{DesktopHostConfig, DesktopHostRuntime};
use curvebook_format::versioned::{PreferencesFile, load_preferences_file, save_preferences_file};
use curvebook_testkit::harness::TempDirGuard;
use curvebook_ui_egui::dialogs_canvas::{ImportThousandsSeparator, ImportWizardSavedPreset, WizardBlockReshape, WizardColumnSplitMode};
use curvebook_ui_egui::interaction::ViewportMetrics;
use curvebook_ui_egui::{ControlPostRequestContext, UiApp};

use crate::cli::LaunchConfig;

#[test]
fn import_wizard_preset_persists_across_restart_syncs_windows_and_clears_on_reset() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDirGuard::new("import-wizard-preset-restart")?;
    let app_paths = crate::paths_and_prefs::resolve_app_paths(None, Some(dir.path()))?;
    std::fs::create_dir_all(&app_paths.config_dir)?;
    let vp = ViewportMetrics::new(1280.0, 800.0, 1.0);
    let mut rt = DesktopHostRuntime::new(DesktopHostConfig { initial_viewport: vp, ..DesktopHostConfig::default() });
    let init_paths = app_paths.clone();
    let init_cfg = LaunchConfig::default();
    rt.set_window_preferences_init_hook(move |baseline_id, app| {
        crate::paths_and_prefs::configure_window_preferences_for_window(baseline_id, app, &init_paths, &init_cfg, false);
    });
    let persist_paths = app_paths.clone();
    rt.set_window_preferences_persist_hook(move |baseline_id, app| {
        crate::paths_and_prefs::persist_window_preferences_best_effort_for_window(baseline_id, app, &persist_paths, false);
    });

    let win1 = rt.open_window(None, vp)?;
    let win2 = rt.open_window(None, vp)?;
    assert!(rt.window(win1)?.app().saved_import_wizard_preset().is_none());

    let preset = ImportWizardSavedPreset {
        delimiter: ';',
        decimal_separator: ',',
        thousands_separator: ImportThousandsSeparator::Period,
        propagate_title_header: true,
        parse_asterisk_exclusions: false,
        encoding_name: String::from("Latin-1"),
        missing_tokens_draft: String::from("ND, BLQ"),
        filter_predicate_draft: String::from("KEEP"),
        placement_mode: curvebook_doc::PlacementMode::AppendRows,
        transpose: true,
        skip_contiguous_blanks: true,
        block_reshape: WizardBlockReshape::RowWrapBlock,
        plate_values_per_row_draft: String::from("6"),
        plate_rows_per_dataset_draft: String::from("4"),
        record_in_info_sheet: true,
        extract_info_metadata: true,
        add_floating_note: true,
        xlsx_skip_rows_draft: String::from("2"),
        xlsx_fill_merged_cells: true,
        split_filter_mode: WizardColumnSplitMode::MatchColumnValue,
        split_filter_col_draft: String::from("1"),
        row_match_equals_draft: String::from("Ctrl"),
        row_match_drop_column: false,
    };

    crate::serve_control_with_pref_persistence(rt.window_mut(win1)?, &app_paths, false, |app_ref, hook| {
        app_ref.set_saved_import_wizard_preset(Some(preset.clone()));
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

    // Sibling window receives synced preset on notify_preferences_changed.
    rt.notify_preferences_changed(win1);
    assert_eq!(rt.window(win2)?.app().saved_import_wizard_preset(), Some(&preset));

    // Persisted JSON keeps CURRENT_PREFERENCES_VERSION == 1 and contains no file paths or dataset data.
    let saved_file = load_preferences_file(&app_paths.preferences_file)?;
    assert_eq!(saved_file.version, curvebook_format::versioned::CURRENT_PREFERENCES_VERSION);
    let raw_preset = saved_file.extra.get("import_wizard_preset").expect("import_wizard_preset must be stored in preferences.json");
    let obj = raw_preset.as_object().expect("import_wizard_preset must be a JSON object");
    assert!(!obj.contains_key("file_path") && !obj.contains_key("raw_text") && !obj.contains_key("raw_source_draft"));
    rt.close_all_force()?;

    // Fresh app restart reloads exact preset.
    let mut reloaded = UiApp::new();
    crate::paths_and_prefs::configure_window_preferences(&mut reloaded, &app_paths, &LaunchConfig::default(), false);
    assert_eq!(reloaded.saved_import_wizard_preset(), Some(&preset));
    assert_eq!(reloaded.egui_views.import_wizard.wizard.saved_preset, Some(preset));

    // Clearing the preset removes `import_wizard_preset` from preferences.json on next save.
    reloaded.set_saved_import_wizard_preset(None);
    crate::paths_and_prefs::persist_window_preferences_best_effort(&reloaded, &app_paths, false);
    let cleared_file = load_preferences_file(&app_paths.preferences_file)?;
    assert!(!cleared_file.extra.contains_key("import_wizard_preset"));

    let mut after_clear = UiApp::new();
    crate::paths_and_prefs::configure_window_preferences(&mut after_clear, &app_paths, &LaunchConfig::default(), false);
    assert!(after_clear.saved_import_wizard_preset().is_none());
    Ok(())
}

#[test]
fn malformed_import_wizard_preset_in_preferences_warns_without_panicking() -> Result<(), Box<dyn std::error::Error>> {
    let dir = TempDirGuard::new("import-wizard-preset-malformed")?;
    let app_paths = crate::paths_and_prefs::resolve_app_paths(None, Some(dir.path()))?;
    std::fs::create_dir_all(&app_paths.config_dir)?;

    let mut prefs = PreferencesFile { theme: Some(String::from("dark")), ..PreferencesFile::default() };
    prefs.extra.insert(
        String::from("import_wizard_preset"),
        serde_json::json!({ "delimiter": ",", "decimal_separator": ",", "thousands_separator": "comma" }),
    );
    save_preferences_file(&app_paths.preferences_file, &prefs)?;

    let mut app = UiApp::new();
    crate::paths_and_prefs::configure_window_preferences(&mut app, &app_paths, &LaunchConfig::default(), false);
    assert!(app.saved_import_wizard_preset().is_none(), "conflicting/malformed preset must be ignored gracefully");
    assert_eq!(app.theme.mode, curvebook_ui_egui::UiThemeMode::Dark, "sibling valid preferences must still load");
    Ok(())
}
