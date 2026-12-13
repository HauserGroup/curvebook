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
    DEFAULT_UI_SCALE, UiApp, UiThemeMode, WorkspaceLayoutPreferences, extract_compact_toolbar_from_preferences_extra,
    extract_descriptive_default_from_preferences_extra, extract_export_figure_default_from_preferences_extra,
    extract_recent_items_from_preferences_extra, extract_ui_scale_from_preferences_extra, extract_workspace_layout_from_preferences_extra,
    normalize_beta_gui_locale, normalize_locale, write_compact_toolbar_to_preferences_extra, write_descriptive_default_to_preferences_extra,
    write_export_figure_default_to_preferences_extra, write_recent_items_to_preferences_extra, write_ui_scale_to_preferences_extra,
    write_workspace_layout_to_preferences_extra,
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
        || app.workspace_layout_preferences() != WorkspaceLayoutPreferences::default()
        || !app.recent_items().is_empty()
        || app.compact_toolbar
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
    use std::os::unix::fs::MetadataExt;
    static CACHED_UID: std::sync::OnceLock<Result<u32, String>> = std::sync::OnceLock::new();
    CACHED_UID
        .get_or_init(|| {
            if let Ok(meta) = std::fs::metadata("/proc/self") {
                return Ok(meta.uid());
            }
            for bin in ["/usr/bin/id", "/bin/id", "id"] {
                if let Ok(output) = curvebook_platform::ProcessCommand::new(bin).arg("-u").run()
                    && output.success
                {
                    let text = String::from_utf8_lossy(&output.stdout);
                    if let Ok(uid) = text.trim().parse::<u32>() {
                        return Ok(uid);
                    }
                }
            }
            Err(String::from("unable to resolve current OS UID for private user directory fallback"))
        })
        .clone()
}

#[cfg(unix)]
fn verify_private_existing_dir(path: &Path, expected_uid: u32, label: &str) -> Result<(), String> {
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::symlink_metadata(path).map_err(|err| format!("failed to inspect {label} `{}`: {err}", path.display()))?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(format!("refusing unsafe non-directory or symlink {label} `{}`", path.display()));
    }
    if meta.uid() != expected_uid {
        return Err(format!("refusing {label} `{}` owned by uid {} (expected uid {expected_uid})", path.display(), meta.uid()));
    }
    if (meta.mode() & 0o077) != 0 {
        return Err(format!("refusing {label} `{}` with group/world permissions {:04o} (must be private 0700)", path.display(), meta.mode() & 0o777));
    }
    Ok(())
}

#[cfg(unix)]
fn ensure_private_uid_dir(path: &Path, expected_uid: u32, label: &str) -> Result<(), String> {
    use std::os::unix::fs::DirBuilderExt;
    match std::fs::symlink_metadata(path) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            let mut builder = std::fs::DirBuilder::new();
            builder.mode(0o700);
            match builder.create(path) {
                Ok(()) => {}
                Err(create_err) if create_err.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(create_err) => {
                    return Err(format!("failed to create private {label} `{}`: {create_err}", path.display()));
                }
            }
        }
        Err(err) => return Err(format!("failed to inspect {label} `{}`: {err}", path.display())),
        Ok(_) => {}
    }
    verify_private_existing_dir(path, expected_uid, label)
}

#[cfg(unix)]
fn resolve_unix_private_fallback_root(env_get: &impl Fn(&str) -> Option<OsString>) -> Result<(u32, PathBuf), String> {
    let uid = current_unix_uid()?;
    if let Some(raw_xdg_rt) = env_get("XDG_RUNTIME_DIR").filter(|v| !v.is_empty()) {
        let rt_dir = PathBuf::from(raw_xdg_rt);
        verify_private_existing_dir(&rt_dir, uid, "XDG_RUNTIME_DIR")?;
        let app_root = rt_dir.join("curvebook");
        ensure_private_uid_dir(&app_root, uid, "runtime directory")?;
        return Ok((uid, app_root));
    }
    let tmp_base = env_get("TMPDIR").filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let uid_root = tmp_base.join(format!("curvebook-uid-{uid}"));
    ensure_private_uid_dir(&uid_root, uid, "per-user fallback directory")?;
    Ok((uid, uid_root))
}

fn resolve_platform_standard_dirs(env_get: &impl Fn(&str) -> Option<OsString>) -> Result<(PathBuf, PathBuf), String> {
    let nonempty_path = |key: &str| env_get(key).filter(|v| !v.is_empty()).map(PathBuf::from);

    #[cfg(target_os = "macos")]
    {
        if let Some(home) = nonempty_path("HOME") {
            let base = home.join("Library").join("Application Support").join("CurveBook");
            return Ok((base.clone(), base));
        }
        let (_uid, fallback_base) = resolve_unix_private_fallback_root(env_get)?;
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
            let resolved = resolve_unix_private_fallback_root(env_get)?;
            fallback = Some(resolved.clone());
            Ok(resolved)
        };
        let config_dir = match nonempty_path("XDG_CONFIG_HOME")
            .map(|p| p.join("curvebook"))
            .or_else(|| home.as_ref().map(|h| h.join(".config").join("curvebook")))
        {
            Some(dir) => dir,
            None => {
                let (uid, root) = get_fallback()?;
                let dir = root.join("config");
                ensure_private_uid_dir(&dir, uid, "per-user config fallback directory")?;
                dir
            }
        };
        let data_dir = match nonempty_path("XDG_DATA_HOME")
            .map(|p| p.join("curvebook"))
            .or_else(|| home.as_ref().map(|h| h.join(".local").join("share").join("curvebook")))
        {
            Some(dir) => dir,
            None => {
                let (uid, root) = get_fallback()?;
                let dir = root.join("data");
                ensure_private_uid_dir(&dir, uid, "per-user data fallback directory")?;
                dir
            }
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
    shortcuts: BTreeMap<String, String>,
    descriptive_default_json: Option<serde_json::Value>,
    export_figure_default_json: Option<serde_json::Value>,
    workspace_layout: WorkspaceLayoutPreferences,
    recent_items: curvebook_ui_egui::RecentItemsPreferences,
    compact_toolbar: bool,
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
            shortcuts,
            descriptive_default_json: app.saved_descriptive_default().and_then(|v| serde_json::to_value(v).ok()),
            export_figure_default_json: app.saved_export_figure_default().and_then(|v| serde_json::to_value(v).ok()),
            workspace_layout: app.workspace_layout_preferences(),
            recent_items: app.recent_items().clone(),
            compact_toolbar: app.compact_toolbar,
        }
    }

    fn default_app() -> Self {
        Self {
            locale: String::from("en"),
            theme: UiThemeMode::default(),
            ui_scale: DEFAULT_UI_SCALE,
            shortcuts: BTreeMap::new(),
            descriptive_default_json: None,
            export_figure_default_json: None,
            workspace_layout: WorkspaceLayoutPreferences::default(),
            recent_items: curvebook_ui_egui::RecentItemsPreferences::default(),
            compact_toolbar: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum PreferenceBaselineKey {
    WindowId(u64),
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
        match extract_compact_toolbar_from_preferences_extra(&prefs.extra) {
            Ok(compact) => app.compact_toolbar = compact,
            Err(err) => {
                eprintln!("curvebook preferences warning: ignoring invalid compact_toolbar in `{}`: {err}", paths.preferences_file.display());
            }
        }
        if prefs.shortcuts.is_empty() {
            return Ok(0);
        }
        let text = serde_json::to_string(&prefs.shortcuts).map_err(|err| err.to_string())?;
        return app.shortcuts.import_overrides_json(&text);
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
    if shortcuts != baseline.shortcuts {
        prefs.shortcuts = shortcuts;
    }
    if (app.ui_scale() - baseline.ui_scale).abs() > 0.001 || !prefs.extra.contains_key("ui_scale") {
        write_ui_scale_to_preferences_extra(&mut prefs.extra, app.ui_scale());
    }
    let cur_desc = app.saved_descriptive_default().and_then(|v| serde_json::to_value(v).ok());
    if cur_desc != baseline.descriptive_default_json {
        write_descriptive_default_to_preferences_extra(&mut prefs.extra, app.saved_descriptive_default());
    }
    let cur_export = app.saved_export_figure_default().and_then(|v| serde_json::to_value(v).ok());
    if cur_export != baseline.export_figure_default_json {
        write_export_figure_default_to_preferences_extra(&mut prefs.extra, app.saved_export_figure_default());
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
    if app.compact_toolbar != baseline.compact_toolbar {
        write_compact_toolbar_to_preferences_extra(&mut prefs.extra, app.compact_toolbar);
    }
    save_preferences_file(&paths.preferences_file, &prefs)
        .map_err(|err| format!("failed to write preferences `{}`: {err}", paths.preferences_file.display()))?;
    record_preference_baseline(key, app, paths);
    Ok(())
}
