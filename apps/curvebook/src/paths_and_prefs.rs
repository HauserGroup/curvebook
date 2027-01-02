#![forbid(unsafe_code)]

//! Platform/portable application paths, TrueType font validation, and versioned preference persistence.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use curvebook::desktop_host::DesktopHostRuntime;
use curvebook_format::versioned::{
    CURRENT_PREFERENCES_VERSION, MAX_PREFERENCES_FILE_BYTES, PreferencesFile, load_preferences_file, save_preferences_file,
};
use curvebook_text::{TrueTypeFontInfo, parse_truetype_font_info};
use curvebook_ui_egui::{
    BOOL_PREF_SPECS, DEFAULT_UI_SCALE, UiApp, UiThemeMode, WorkspaceLayoutPreferences, extract_descriptive_default_from_preferences_extra,
    extract_display_ppi_override_from_preferences_extra, extract_export_figure_default_from_preferences_extra,
    extract_import_wizard_preset_from_preferences_extra, extract_recent_items_from_preferences_extra, extract_ui_scale_from_preferences_extra,
    extract_workspace_layout_from_preferences_extra, load_bool_pref_specs, normalize_beta_gui_locale, normalize_locale,
    write_changed_bool_pref_specs, write_descriptive_default_to_preferences_extra, write_display_ppi_override_to_preferences_extra,
    write_export_figure_default_to_preferences_extra, write_import_wizard_preset_to_preferences_extra, write_recent_items_to_preferences_extra,
    write_ui_scale_to_preferences_extra, write_workspace_layout_to_preferences_extra,
};

use crate::cli::LaunchConfig;

pub(crate) const MAX_FONT_FILE_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AppPaths {
    pub(crate) portable: bool,
    pub(crate) config_dir: PathBuf,
    pub(crate) data_dir: PathBuf,
    pub(crate) preferences_file: PathBuf,
    pub(crate) shortcuts_file: PathBuf,
    pub(crate) recovery_dir: PathBuf,
}

#[cfg(test)]
pub(crate) fn configure_window_preferences(app: &mut UiApp, app_paths: &AppPaths, cfg: &LaunchConfig, no_prefs: bool) {
    configure_window_preferences_with_key(PreferenceBaselineKey::DirectPtr(std::ptr::from_ref(app) as usize), app, app_paths, cfg, no_prefs);
}

pub(crate) fn configure_window_preferences_for_window(baseline_id: u64, app: &mut UiApp, app_paths: &AppPaths, cfg: &LaunchConfig, no_prefs: bool) {
    configure_window_preferences_with_key(PreferenceBaselineKey::WindowId(baseline_id), app, app_paths, cfg, no_prefs);
}

fn configure_window_preferences_with_key(key: PreferenceBaselineKey, app: &mut UiApp, app_paths: &AppPaths, cfg: &LaunchConfig, no_prefs: bool) {
    if !no_prefs && let Err(err) = load_shortcut_preferences_with_key(key, app, app_paths) {
        eprintln!("curvebook preferences warning: {err}; using default preferences");
        app.shortcuts.reset_all();
    }
    if cfg.rulers {
        app.canvas_dialogs.rulers_visible = true;
    }
    app.sync_views();
}

#[cfg(test)]
pub(crate) fn persist_window_preferences_best_effort(app: &UiApp, app_paths: &AppPaths, no_prefs: bool) {
    persist_window_preferences_best_effort_with_key(PreferenceBaselineKey::DirectPtr(std::ptr::from_ref(app) as usize), app, app_paths, no_prefs);
}

pub(crate) fn persist_window_preferences_best_effort_for_window(baseline_id: u64, app: &UiApp, app_paths: &AppPaths, no_prefs: bool) {
    persist_window_preferences_best_effort_with_key(PreferenceBaselineKey::WindowId(baseline_id), app, app_paths, no_prefs);
}

fn persist_window_preferences_best_effort_with_key(key: PreferenceBaselineKey, app: &UiApp, app_paths: &AppPaths, no_prefs: bool) {
    if no_prefs {
        return;
    }
    match should_persist_preferences(app, app_paths) {
        Ok(true) => {
            if let Err(err) = save_shortcut_preferences_with_key(key, app, app_paths) {
                eprintln!("curvebook preferences warning: {err}; leaving preferences untouched");
            }
        }
        Ok(false) => {}
        Err(err) => {
            eprintln!("curvebook preferences warning: {err}; leaving preferences untouched");
        }
    }
}

pub(crate) fn persist_all_window_preferences(rt: &DesktopHostRuntime, app_paths: &AppPaths, no_prefs: bool) {
    let focused_id = rt.focused_window_id();
    for win_id in rt.window_ids() {
        if Some(win_id) != focused_id
            && let Ok(win) = rt.window(win_id)
        {
            persist_window_preferences_best_effort_for_window(win.preference_baseline_id(), win.app(), app_paths, no_prefs);
        }
    }
    if let Some(focused_id) = focused_id
        && let Ok(win) = rt.window(focused_id)
    {
        persist_window_preferences_best_effort_for_window(win.preference_baseline_id(), win.app(), app_paths, no_prefs);
    }
}

fn theme_mode_pref_str(mode: UiThemeMode) -> &'static str {
    match mode {
        UiThemeMode::Light => "light",
        UiThemeMode::Dark => "dark",
        UiThemeMode::HighContrast => "high-contrast",
    }
}

pub(crate) fn should_persist_preferences(app: &UiApp, paths: &AppPaths) -> Result<bool, String> {
    if paths.preferences_file.is_file() {
        return Ok(true);
    }
    if normalize_locale(&app.locale) != "en"
        || app.theme.mode != UiThemeMode::default()
        || (app.ui_scale() - DEFAULT_UI_SCALE).abs() > 0.001
        || app.saved_descriptive_default().is_some()
        || app.saved_export_figure_default().is_some()
        || app.saved_import_wizard_preset().is_some()
        || app.workspace_layout_preferences() != WorkspaceLayoutPreferences::default()
        || !app.recent_items().is_empty()
        || app.egui_views.center_stage.external_scientific_open_count > 0
        || app.egui_views.center_stage.external_default_handler_tip_at_open != Some(2)
        || BOOL_PREF_SPECS.iter().any(|spec| (spec.get)(app) != spec.default)
    {
        return Ok(true);
    }
    let raw = app.shortcuts.export_overrides_json()?;
    let map: BTreeMap<String, String> = serde_json::from_str(&raw).map_err(|err| err.to_string())?;
    Ok(!map.is_empty())
}

#[cfg(test)]
pub(crate) fn resolve_app_paths(exe_dir: Option<&Path>, explicit_portable: Option<&Path>) -> Result<AppPaths, String> {
    resolve_app_paths_with_env(exe_dir, explicit_portable, |_| None)
}

pub(crate) fn resolve_app_paths_with_env(
    exe_dir: Option<&Path>,
    explicit_portable: Option<&Path>,
    env_get: impl Fn(&str) -> Option<OsString>,
) -> Result<AppPaths, String> {
    if let Some(dir) = explicit_portable {
        return Ok(portable_app_paths(dir));
    }
    if let Some(raw_cfg) = env_get("CURVEBOOK_CONFIG_DIR").filter(|v| !v.to_string_lossy().trim().is_empty()) {
        let base = PathBuf::from(raw_cfg);
        return Ok(AppPaths {
            portable: false,
            preferences_file: base.join("preferences.json"),
            shortcuts_file: base.join("shortcuts.json"),
            recovery_dir: base.join("recovery"),
            config_dir: base.clone(),
            data_dir: base,
        });
    }
    if let Some(dir) = exe_dir
        && dir.join("portable.txt").is_file()
    {
        return Ok(portable_app_paths(dir));
    }

    let (config_dir, data_dir) = resolve_platform_standard_dirs(&env_get)?;
    Ok(AppPaths {
        portable: false,
        preferences_file: config_dir.join("preferences.json"),
        shortcuts_file: config_dir.join("shortcuts.json"),
        recovery_dir: data_dir.join("recovery"),
        config_dir,
        data_dir,
    })
}

pub(crate) fn portable_app_paths(base_dir: &Path) -> AppPaths {
    let root =
        if base_dir.file_name().is_some_and(|name| name == "curvebook-data") { base_dir.to_path_buf() } else { base_dir.join("curvebook-data") };
    AppPaths {
        portable: true,
        preferences_file: root.join("preferences.json"),
        shortcuts_file: root.join("shortcuts.json"),
        recovery_dir: root.join("recovery"),
        config_dir: root.clone(),
        data_dir: root,
    }
}

#[cfg(unix)]
pub(crate) fn current_unix_uid() -> Result<u32, String> {
    curvebook_platform::private_fs::current_unix_uid().map_err(|err| err.to_string())
}

#[cfg(unix)]
fn resolve_and_ensure_unix_private_fallback_root(env_get: &impl Fn(&str) -> Option<OsString>) -> Result<(u32, PathBuf), String> {
    let uid = current_unix_uid()?;
    let root = curvebook_platform::private_fs::resolve_unix_private_fallback_root(env_get).map_err(|err| err.to_string())?;
    let label = if env_get("XDG_RUNTIME_DIR").is_some_and(|v| !v.is_empty()) { "runtime directory" } else { "per-user fallback directory" };
    curvebook_platform::private_fs::ensure_unix_strict_private_dir(&root, uid, label).map_err(|err| err.to_string())?;
    Ok((uid, root))
}

fn resolve_platform_standard_dirs(env_get: &impl Fn(&str) -> Option<OsString>) -> Result<(PathBuf, PathBuf), String> {
    let nonempty_path = |key: &str| env_get(key).filter(|v| !v.is_empty()).map(PathBuf::from);

    #[cfg(target_os = "macos")]
    {
        if let Some(home) = nonempty_path("HOME") {
            let base = home.join("Library").join("Application Support").join("CurveBook");
            return Ok((base.clone(), base));
        }
        let (_uid, fallback_base) = resolve_and_ensure_unix_private_fallback_root(env_get)?;
        Ok((fallback_base.clone(), fallback_base))
    }
    #[cfg(target_os = "windows")]
    {
        let fallback_base = nonempty_path("USERPROFILE").map(|h| h.join("AppData").join("Roaming").join("CurveBook"));
        let config_dir = nonempty_path("APPDATA").map(|p| p.join("CurveBook")).or(fallback_base).ok_or_else(|| {
            String::from("cannot determine CurveBook config directory: APPDATA and USERPROFILE are unset (set CURVEBOOK_CONFIG_DIR or --portable)")
        })?;
        let data_dir = nonempty_path("LOCALAPPDATA").map(|p| p.join("CurveBook")).unwrap_or_else(|| config_dir.clone());
        Ok((config_dir, data_dir))
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let home = nonempty_path("HOME");
        let mut fallback: Option<(u32, PathBuf)> = None;
        let mut get_fallback = || -> Result<(u32, PathBuf), String> {
            if let Some(ref existing) = fallback {
                return Ok(existing.clone());
            }
            let resolved = resolve_and_ensure_unix_private_fallback_root(env_get)?;
            fallback = Some(resolved.clone());
            Ok(resolved)
        };
        let config_dir = if let Some(xdg) = nonempty_path("XDG_CONFIG_HOME").filter(|p| p.is_absolute()) {
            let uid = current_unix_uid()?;
            curvebook_platform::private_fs::verify_unix_dir(&xdg, uid, "XDG_CONFIG_HOME directory", false, 0o022).map_err(|err| err.to_string())?;
            xdg.join("curvebook")
        } else if let Some(home_dir) = home.as_ref() {
            home_dir.join(".config").join("curvebook")
        } else {
            let (uid, root) = get_fallback()?;
            let dir = root.join("config");
            curvebook_platform::private_fs::ensure_unix_strict_private_dir(&dir, uid, "per-user config fallback directory")
                .map_err(|err| err.to_string())?;
            dir
        };
        let data_dir = if let Some(xdg) = nonempty_path("XDG_DATA_HOME").filter(|p| p.is_absolute()) {
            let uid = current_unix_uid()?;
            curvebook_platform::private_fs::verify_unix_dir(&xdg, uid, "XDG_DATA_HOME directory", false, 0o022).map_err(|err| err.to_string())?;
            xdg.join("curvebook")
        } else if let Some(home_dir) = home.as_ref() {
            home_dir.join(".local").join("share").join("curvebook")
        } else {
            let (uid, root) = get_fallback()?;
            let dir = root.join("data");
            curvebook_platform::private_fs::ensure_unix_strict_private_dir(&dir, uid, "per-user data fallback directory")
                .map_err(|err| err.to_string())?;
            dir
        };
        Ok((config_dir, data_dir))
    }
}

pub(crate) fn load_validated_ttf_font(path: &Path) -> Result<(Vec<u8>, TrueTypeFontInfo), String> {
    let bytes = curvebook_platform::fs::read_regular_file_bytes(path, MAX_FONT_FILE_BYTES)
        .map_err(|err| format!("failed to read --ttf-font `{}`: {err}", path.display()))?;
    let info = parse_truetype_font_info(&bytes).map_err(|err| format!("invalid --ttf-font `{}`: {err}", path.display()))?;
    Ok((bytes, info))
}

#[derive(Debug, Clone, PartialEq)]
struct PreferenceBaseline {
    locale: String,
    theme: UiThemeMode,
    ui_scale: f32,
    display_ppi_override: Option<f64>,
    shortcuts: BTreeMap<String, String>,
    descriptive_default_json: Option<serde_json::Value>,
    export_figure_default_json: Option<serde_json::Value>,
    import_wizard_preset_json: Option<serde_json::Value>,
    workspace_layout: WorkspaceLayoutPreferences,
    recent_items: curvebook_ui_egui::RecentItemsPreferences,
    external_scientific_open_count: u32,
    external_default_handler_tip_at_open: Option<u32>,
    bool_prefs: BTreeMap<&'static str, bool>,
}

impl PreferenceBaseline {
    fn from_app(app: &UiApp) -> Self {
        let shortcuts = app
            .shortcuts
            .export_overrides_json()
            .ok()
            .and_then(|raw| serde_json::from_str::<BTreeMap<String, String>>(&raw).ok())
            .unwrap_or_default();
        Self {
            locale: normalize_locale(&app.locale).to_owned(),
            theme: app.theme.mode,
            ui_scale: app.ui_scale(),
            display_ppi_override: app.display_ppi_override(),
            shortcuts,
            descriptive_default_json: app.saved_descriptive_default().and_then(|v| serde_json::to_value(v).ok()),
            export_figure_default_json: app.saved_export_figure_default().and_then(|v| serde_json::to_value(v).ok()),
            import_wizard_preset_json: app.saved_import_wizard_preset().and_then(|v| serde_json::to_value(v).ok()),
            workspace_layout: app.workspace_layout_preferences(),
            recent_items: app.recent_items().clone(),
            external_scientific_open_count: app.egui_views.center_stage.external_scientific_open_count,
            external_default_handler_tip_at_open: app.egui_views.center_stage.external_default_handler_tip_at_open,
            bool_prefs: BOOL_PREF_SPECS.iter().map(|spec| (spec.key, (spec.get)(app))).collect(),
        }
    }

    fn default_app() -> Self {
        Self {
            locale: String::from("en"),
            theme: UiThemeMode::default(),
            ui_scale: DEFAULT_UI_SCALE,
            display_ppi_override: None,
            shortcuts: BTreeMap::new(),
            descriptive_default_json: None,
            export_figure_default_json: None,
            import_wizard_preset_json: None,
            workspace_layout: WorkspaceLayoutPreferences::default(),
            recent_items: curvebook_ui_egui::RecentItemsPreferences::default(),
            external_scientific_open_count: 0,
            external_default_handler_tip_at_open: Some(2),
            bool_prefs: BOOL_PREF_SPECS.iter().map(|spec| (spec.key, spec.default)).collect(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum PreferenceBaselineKey {
    WindowId(u64),
    #[cfg(test)]
    DirectPtr(usize),
}

fn preference_baselines() -> &'static curvebook_platform::sync::Mutex<std::collections::HashMap<(PreferenceBaselineKey, PathBuf), PreferenceBaseline>>
{
    static BASELINES: std::sync::OnceLock<
        curvebook_platform::sync::Mutex<std::collections::HashMap<(PreferenceBaselineKey, PathBuf), PreferenceBaseline>>,
    > = std::sync::OnceLock::new();
    BASELINES.get_or_init(|| curvebook_platform::sync::Mutex::new(std::collections::HashMap::new()))
}

fn record_preference_baseline(key: PreferenceBaselineKey, app: &UiApp, paths: &AppPaths) {
    let map_key = (key, paths.preferences_file.clone());
    if let Ok(mut map) = preference_baselines().lock() {
        map.insert(map_key, PreferenceBaseline::from_app(app));
    }
}

fn get_preference_baseline(key: PreferenceBaselineKey, paths: &AppPaths) -> PreferenceBaseline {
    let map_key = (key, paths.preferences_file.clone());
    preference_baselines().lock().ok().and_then(|map| map.get(&map_key).cloned()).unwrap_or_else(PreferenceBaseline::default_app)
}

pub(crate) fn remove_preference_baselines_for_window(baseline_id: u64) {
    let target = PreferenceBaselineKey::WindowId(baseline_id);
    if let Ok(mut map) = preference_baselines().lock() {
        map.retain(|(key, _), _| *key != target);
    }
}

pub(crate) fn window_preferences_differ_from_baseline(baseline_id: u64, app: &UiApp, paths: &AppPaths) -> bool {
    let key = PreferenceBaselineKey::WindowId(baseline_id);
    PreferenceBaseline::from_app(app) != get_preference_baseline(key, paths)
}

fn merge_recent_list(disk: &[String], baseline: &[String], current: &[String]) -> Vec<String> {
    let mut merged: Vec<String> = Vec::new();
    // 1. Items newly added or promoted by this instance come first (most recently used).
    for (cur_idx, item) in current.iter().enumerate() {
        let base_idx = baseline.iter().position(|b| b == item);
        let promoted = match base_idx {
            None => true,
            Some(bi) => cur_idx < bi,
        };
        if promoted && !merged.iter().any(|m| m == item) {
            merged.push(item.clone());
        }
    }
    // 2. Preserve items written by other instances on disk (skipping any explicitly removed here).
    for item in disk {
        let explicitly_removed = baseline.iter().any(|b| b == item) && !current.iter().any(|c| c == item);
        if !explicitly_removed && !merged.iter().any(|m| m == item) {
            merged.push(item.clone());
        }
    }
    // 3. Append any remaining items from `current` not yet included.
    for item in current {
        if !merged.iter().any(|m| m == item) {
            merged.push(item.clone());
        }
    }
    merged
}

#[cfg(test)]
pub(crate) fn load_shortcut_preferences(app: &mut UiApp, paths: &AppPaths) -> Result<usize, String> {
    load_shortcut_preferences_with_key(PreferenceBaselineKey::DirectPtr(std::ptr::from_ref(app) as usize), app, paths)
}

fn load_shortcut_preferences_with_key(key: PreferenceBaselineKey, app: &mut UiApp, paths: &AppPaths) -> Result<usize, String> {
    let loaded = load_shortcut_preferences_inner(app, paths)?;
    record_preference_baseline(key, app, paths);
    Ok(loaded)
}

fn load_shortcut_preferences_inner(app: &mut UiApp, paths: &AppPaths) -> Result<usize, String> {
    if paths.preferences_file.is_file() {
        let prefs = load_preferences_file(&paths.preferences_file)
            .map_err(|err| format!("failed to load preferences `{}`: {err}", paths.preferences_file.display()))?;
        if let Some(ref raw_locale) = prefs.locale {
            let trimmed = raw_locale.trim();
            if !trimmed.is_empty() {
                app.set_locale(normalize_beta_gui_locale(trimmed));
            }
        }
        if let Some(ref raw_theme) = prefs.theme {
            match curvebook::desktop_host::parse_theme_mode(raw_theme) {
                Ok(mode) => app.set_theme_mode(mode),
                Err(err) => {
                    eprintln!("curvebook preferences warning: ignoring invalid theme in `{}`: {err}", paths.preferences_file.display());
                }
            }
        }
        match extract_ui_scale_from_preferences_extra(&prefs.extra) {
            Ok(Some(scale)) => {
                let _ = app.set_ui_scale(scale);
            }
            Ok(None) => {}
            Err(err) => {
                eprintln!("curvebook preferences warning: ignoring invalid ui_scale in `{}`: {err}", paths.preferences_file.display());
            }
        }
        match extract_display_ppi_override_from_preferences_extra(&prefs.extra) {
            Ok(ppi) => {
                let _ = app.set_display_ppi_override(ppi);
            }
            Err(err) => {
                eprintln!("curvebook preferences warning: ignoring invalid display_ppi_override in `{}`: {err}", paths.preferences_file.display());
            }
        }
        match extract_descriptive_default_from_preferences_extra(&prefs.extra) {
            Ok(spec) => app.set_saved_descriptive_default(spec),
            Err(err) => {
                eprintln!(
                    "curvebook preferences warning: ignoring invalid descriptive_stats_default in `{}`: {err}",
                    paths.preferences_file.display()
                );
            }
        }
        match extract_export_figure_default_from_preferences_extra(&prefs.extra) {
            Ok(state) => app.set_saved_export_figure_default(state),
            Err(err) => {
                eprintln!("curvebook preferences warning: ignoring invalid export_figure_default in `{}`: {err}", paths.preferences_file.display());
            }
        }
        match extract_import_wizard_preset_from_preferences_extra(&prefs.extra) {
            Ok(preset) => app.set_saved_import_wizard_preset(preset),
            Err(err) => {
                eprintln!("curvebook preferences warning: ignoring invalid import_wizard_preset in `{}`: {err}", paths.preferences_file.display());
            }
        }
        match extract_workspace_layout_from_preferences_extra(&prefs.extra) {
            Ok(Some(layout_prefs)) => app.apply_workspace_layout_preferences(layout_prefs),
            Ok(None) => {}
            Err(err) => {
                eprintln!("curvebook preferences warning: ignoring invalid workspace_layout in `{}`: {err}", paths.preferences_file.display());
            }
        }
        match extract_recent_items_from_preferences_extra(&prefs.extra) {
            Ok(Some(recent_items)) => app.set_recent_items(recent_items),
            Ok(None) => {}
            Err(err) => {
                eprintln!("curvebook preferences warning: ignoring invalid recent_items in `{}`: {err}", paths.preferences_file.display());
            }
        }
        for (key, err) in load_bool_pref_specs(app, &prefs.extra) {
            eprintln!("curvebook preferences warning: ignoring invalid {key} in `{}`: {err}", paths.preferences_file.display());
        }
        app.egui_views.center_stage.external_scientific_open_count = prefs.external_scientific_open_count;
        app.egui_views.center_stage.external_default_handler_tip_at_open = prefs.external_default_handler_tip_at_open;
        if !prefs.shortcuts.is_empty() {
            let text = serde_json::to_string(&prefs.shortcuts).map_err(|err| err.to_string())?;
            return app.shortcuts.import_overrides_json(&text);
        }
        if prefs.extra.contains_key(SHORTCUTS_RESET_KEY) {
            return Ok(0);
        }
    }
    if paths.shortcuts_file.is_file() {
        let raw = curvebook_platform::fs::read_regular_file_utf8(&paths.shortcuts_file, MAX_PREFERENCES_FILE_BYTES)
            .map_err(|err| format!("failed to read shortcuts file `{}`: {err}", paths.shortcuts_file.display()))?;
        return app.shortcuts.import_overrides_json(&raw);
    }
    Ok(0)
}

#[cfg(test)]
pub(crate) fn save_shortcut_preferences(app: &UiApp, paths: &AppPaths) -> Result<(), String> {
    save_shortcut_preferences_with_key(PreferenceBaselineKey::DirectPtr(std::ptr::from_ref(app) as usize), app, paths)
}

/// Preference recorded once the user has cleared all shortcut overrides.
const SHORTCUTS_RESET_KEY: &str = "shortcuts_reset";

fn save_shortcut_preferences_with_key(key: PreferenceBaselineKey, app: &UiApp, paths: &AppPaths) -> Result<(), String> {
    let mut prefs = if paths.preferences_file.is_file() {
        load_preferences_file(&paths.preferences_file)
            .map_err(|err| format!("failed to read existing preferences `{}`: {err}", paths.preferences_file.display()))?
    } else {
        PreferencesFile::default()
    };
    let baseline = get_preference_baseline(key, paths);

    let current_locale = normalize_locale(&app.locale);
    if current_locale != baseline.locale || (prefs.locale.is_none() && current_locale != "en") {
        prefs.locale = Some(current_locale.to_owned());
    }

    let current_theme = app.theme.mode;
    if current_theme != baseline.theme || (prefs.theme.is_none() && current_theme != UiThemeMode::default()) {
        prefs.theme = Some(theme_mode_pref_str(current_theme).to_owned());
    }

    let raw_shortcuts = app.shortcuts.export_overrides_json()?;
    let shortcuts: BTreeMap<String, String> = serde_json::from_str(&raw_shortcuts).map_err(|err| err.to_string())?;
    prefs.version = CURRENT_PREFERENCES_VERSION;
    if shortcuts != baseline.shortcuts || (prefs.shortcuts.is_empty() && !shortcuts.is_empty()) {
        prefs.shortcuts = shortcuts;
        // An empty map alone means "nothing saved yet" and falls back to a standalone shortcuts file.
        if prefs.shortcuts.is_empty() {
            prefs.extra.insert(String::from(SHORTCUTS_RESET_KEY), serde_json::Value::Bool(true));
        } else {
            prefs.extra.remove(SHORTCUTS_RESET_KEY);
        }
    }
    if (app.ui_scale() - baseline.ui_scale).abs() > 0.001 || !prefs.extra.contains_key("ui_scale") {
        write_ui_scale_to_preferences_extra(&mut prefs.extra, app.ui_scale());
    }
    if app.display_ppi_override() != baseline.display_ppi_override {
        write_display_ppi_override_to_preferences_extra(&mut prefs.extra, app.display_ppi_override());
    }
    let cur_desc = app.saved_descriptive_default().and_then(|v| serde_json::to_value(v).ok());
    if cur_desc != baseline.descriptive_default_json {
        write_descriptive_default_to_preferences_extra(&mut prefs.extra, app.saved_descriptive_default());
    }
    let cur_export = app.saved_export_figure_default().and_then(|v| serde_json::to_value(v).ok());
    if cur_export != baseline.export_figure_default_json {
        write_export_figure_default_to_preferences_extra(&mut prefs.extra, app.saved_export_figure_default());
    }
    let cur_import_preset = app.saved_import_wizard_preset().and_then(|v| serde_json::to_value(v).ok());
    if cur_import_preset != baseline.import_wizard_preset_json {
        write_import_wizard_preset_to_preferences_extra(&mut prefs.extra, app.saved_import_wizard_preset());
    }
    if app.workspace_layout_preferences() != baseline.workspace_layout {
        write_workspace_layout_to_preferences_extra(&mut prefs.extra, app.workspace_layout_preferences());
    }
    let disk_recent = extract_recent_items_from_preferences_extra(&prefs.extra).ok().flatten().unwrap_or_default();
    let merged_recent = curvebook_ui_egui::RecentItemsPreferences {
        files: merge_recent_list(&disk_recent.files, &baseline.recent_items.files, &app.recent_items().files),
        folders: merge_recent_list(&disk_recent.folders, &baseline.recent_items.folders, &app.recent_items().folders),
    };
    write_recent_items_to_preferences_extra(&mut prefs.extra, &merged_recent);
    write_changed_bool_pref_specs(app, &baseline.bool_prefs, &mut prefs.extra);
    let cur_open_count = app.egui_views.center_stage.external_scientific_open_count;
    if cur_open_count != baseline.external_scientific_open_count {
        prefs.external_scientific_open_count = prefs.external_scientific_open_count.max(cur_open_count);
    }
    let cur_tip_at = app.egui_views.center_stage.external_default_handler_tip_at_open;
    if cur_tip_at != baseline.external_default_handler_tip_at_open {
        prefs.external_default_handler_tip_at_open = cur_tip_at;
    }
    save_preferences_file(&paths.preferences_file, &prefs)
        .map_err(|err| format!("failed to write preferences `{}`: {err}", paths.preferences_file.display()))?;
    record_preference_baseline(key, app, paths);
    Ok(())
}

#[cfg(all(test, unix, not(target_os = "macos")))]
mod xdg_tests {
    use std::ffi::OsString;
    use std::path::PathBuf;

    #[test]
    fn resolve_platform_standard_dirs_ignores_relative_xdg_paths() {
        let (cfg, data) = super::resolve_platform_standard_dirs(&|key| match key {
            "XDG_CONFIG_HOME" => Some(OsString::from("relative/config")),
            "XDG_DATA_HOME" => Some(OsString::from("./relative/data")),
            "HOME" => Some(OsString::from("/opt/researcher")),
            _ => None,
        })
        .expect("relative XDG vars should fall back to HOME");
        assert_eq!(cfg, PathBuf::from("/opt/researcher/.config/curvebook"));
        assert_eq!(data, PathBuf::from("/opt/researcher/.local/share/curvebook"));
    }
}

#[cfg(test)]
mod shortcuts_persistence_tests {
    use curvebook_format::versioned::{PreferencesFile, load_preferences_file, save_preferences_file};
    use curvebook_ui_egui::{UiApp, UiThemeMode};

    use super::{load_shortcut_preferences, resolve_app_paths, save_shortcut_preferences};

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "cb-prefs-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())
        ));
        std::fs::create_dir_all(&dir).expect("create temp prefs dir");
        dir
    }

    #[test]
    fn shortcuts_json_survives_first_preferences_save_and_loads_when_prefs_has_no_shortcuts() {
        // Case 1: New machine with only shortcuts.json copied in -> saved into preferences.json
        // even when shortcuts are not modified during the first session (CB-1987).
        let dir1 = temp_dir("new-machine");
        let paths1 = resolve_app_paths(None, Some(&dir1)).expect("resolve portable paths");
        std::fs::create_dir_all(&paths1.config_dir).expect("create config dir");
        std::fs::write(&paths1.shortcuts_file, r#"{"ui.palette.open":"F6","ui.pane.cycle":"Cmd+K"}"#).expect("write shortcuts.json");

        let mut app1 = UiApp::new();
        assert_eq!(load_shortcut_preferences(&mut app1, &paths1).expect("load shortcuts.json"), 2);
        assert_eq!(app1.shortcuts.active_combo("ui.palette.open"), Some("F6"));
        app1.set_theme_mode(UiThemeMode::Dark);
        save_shortcut_preferences(&app1, &paths1).expect("first save creates preferences.json");

        let saved1 = load_preferences_file(&paths1.preferences_file).expect("read saved preferences.json");
        assert_eq!(saved1.shortcuts.get("ui.palette.open").map(String::as_str), Some("F6"));
        assert_eq!(saved1.shortcuts.get("ui.pane.cycle").map(String::as_str), Some("Cmd+K"));

        // Removing shortcuts.json afterwards must still load the persisted shortcuts on next launch.
        std::fs::remove_file(&paths1.shortcuts_file).expect("remove standalone shortcuts.json");
        let mut app1_reopened = UiApp::new();
        assert_eq!(load_shortcut_preferences(&mut app1_reopened, &paths1).expect("reload preferences.json"), 2);
        assert_eq!(app1_reopened.shortcuts.active_combo("ui.palette.open"), Some("F6"));
        assert_eq!(app1_reopened.theme.mode, UiThemeMode::Dark);
        let _ = std::fs::remove_dir_all(&dir1);

        // Case 2: Machine already has preferences.json with empty shortcuts and user copies shortcuts.json.
        let dir2 = temp_dir("existing-prefs");
        let paths2 = resolve_app_paths(None, Some(&dir2)).expect("resolve portable paths");
        std::fs::create_dir_all(&paths2.config_dir).expect("create config dir");
        let existing_prefs = PreferencesFile { theme: Some(String::from("dark")), ..PreferencesFile::default() };
        save_preferences_file(&paths2.preferences_file, &existing_prefs).expect("seed preferences.json");
        std::fs::write(&paths2.shortcuts_file, r#"{"ui.palette.open":"F7"}"#).expect("write shortcuts.json");

        let mut app2 = UiApp::new();
        assert_eq!(load_shortcut_preferences(&mut app2, &paths2).expect("load fallback shortcuts.json"), 1);
        assert_eq!(app2.theme.mode, UiThemeMode::Dark);
        assert_eq!(app2.shortcuts.active_combo("ui.palette.open"), Some("F7"));
        save_shortcut_preferences(&app2, &paths2).expect("persist imported shortcuts");
        let saved2 = load_preferences_file(&paths2.preferences_file).expect("read updated preferences.json");
        assert_eq!(saved2.shortcuts.get("ui.palette.open").map(String::as_str), Some("F7"));
        let _ = std::fs::remove_dir_all(&dir2);
    }

    #[test]
    fn reset_all_shortcuts_survives_relaunch_with_a_standalone_shortcuts_file() {
        let dir = temp_dir("reset-all");
        let paths = resolve_app_paths(None, Some(&dir)).expect("resolve portable paths");
        std::fs::create_dir_all(&paths.config_dir).expect("create config dir");
        std::fs::write(&paths.shortcuts_file, r#"{"ui.palette.open":"F7"}"#).expect("write shortcuts.json");

        let mut app = UiApp::new();
        assert_eq!(load_shortcut_preferences(&mut app, &paths).expect("load shortcuts.json"), 1);
        app.shortcuts.reset_all();
        save_shortcut_preferences(&app, &paths).expect("save reset");

        let mut relaunched = UiApp::new();
        assert_eq!(load_shortcut_preferences(&mut relaunched, &paths).expect("reload"), 0);
        assert_ne!(relaunched.shortcuts.active_combo("ui.palette.open"), Some("F7"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
