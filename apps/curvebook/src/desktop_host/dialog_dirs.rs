#![forbid(unsafe_code)]

//! Remembered last-used filesystem directories per native file-dialog role (`project`, `import`,
//! `export`), with symlink/existence validation and `preferences.json` persistence helpers.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::file_ops::native_export_spec_for_command;
use super::runtime::{DesktopHostRuntime, DialogDirectoriesPersistHook};
use super::{DesktopHostError, NativeFileDialogAdapter, NativeFileDialogKind, NativeFileDialogRequest};

/// Key under `PreferencesFile.extra` storing per-role remembered file-dialog directories.
pub const DIALOG_DIRECTORIES_PREF_KEY: &str = "dialog_directories";

/// Maximum UTF-8 byte length accepted for a single persisted dialog directory path.
pub const MAX_DIALOG_DIR_PATH_BYTES: usize = 4096;

/// Coarse native file-dialog role whose last-used directory is remembered independently.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DialogDirRole {
    /// Opening, saving, or merging `.curvebook` / `.curvebook.d` / `.cbtemplate` projects.
    Project,
    /// Importing tabular, interchange, or embedded image data files.
    Import,
    /// Exporting figures, tables, reports, or interchange archives.
    Export,
}

/// Persisted last-used directory paths keyed by [`DialogDirRole`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialogDirectoryPreferences {
    /// Last-used directory for project open/save/template dialogs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// Last-used directory for data/interchange/image import dialogs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub import: Option<String>,
    /// Last-used directory for figure/table/interchange export dialogs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub export: Option<String>,
}

impl DialogDirectoryPreferences {
    /// Return the stored directory string for `role`, if any.
    #[must_use]
    pub fn get(&self, role: DialogDirRole) -> Option<&str> {
        match role {
            DialogDirRole::Project => self.project.as_deref(),
            DialogDirRole::Import => self.import.as_deref(),
            DialogDirRole::Export => self.export.as_deref(),
        }
    }

    /// Update the stored directory for `role`, returning `true` if the value changed.
    pub fn set(&mut self, role: DialogDirRole, dir: Option<String>) -> bool {
        let sanitized = dir.and_then(|raw| sanitize_dialog_dir_string(&raw));
        let slot = match role {
            DialogDirRole::Project => &mut self.project,
            DialogDirRole::Import => &mut self.import,
            DialogDirRole::Export => &mut self.export,
        };
        if *slot == sanitized {
            return false;
        }
        *slot = sanitized;
        true
    }

    /// Return `true` when no role has a remembered directory.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.project.is_none() && self.import.is_none() && self.export.is_none()
    }
}

fn sanitize_dialog_dir_string(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_DIALOG_DIR_PATH_BYTES || trimmed.contains('\0') {
        return None;
    }
    Some(trimmed.to_owned())
}

/// Classify a [`NativeFileDialogRequest`] into its [`DialogDirRole`].
#[must_use]
pub fn classify_dialog_dir_role(req: &NativeFileDialogRequest) -> Option<DialogDirRole> {
    let cmd = req.command_id.as_str();
    match cmd {
        "project.open"
        | "file.open"
        | "project.merge"
        | "file.open_unpacked_dir"
        | "project.save"
        | "file.save"
        | "project.saveAs"
        | "file.save_as"
        | "project.saveTemplate"
        | "project.instantiateTemplate"
        | "ui.donor.browse" => Some(DialogDirRole::Project),
        "ui.import.data.open"
        | "table.importCsv"
        | "table.importPrism"
        | "table.importPzfx"
        | "table.importXlsx"
        | "graph.insertImage"
        | "layout.insertImage" => Some(DialogDirRole::Import),
        "project.exportPzfx" | "project.exportPrism" | "ui.export.pzfx.open" | "ui.export.archive.open" | "ui.export.allTablesCsv" => {
            Some(DialogDirRole::Export)
        }
        _ if native_export_spec_for_command(cmd).is_some() => Some(DialogDirRole::Export),
        _ => None,
    }
}

/// Validate that `dir` is an existing non-symlink directory on disk, returning `Some(dir)` only
/// when safe to pass as `NativeFileDialogRequest::initial_directory`.
#[must_use]
pub fn resolve_existing_non_symlink_dir(dir: &str) -> Option<String> {
    let clean = sanitize_dialog_dir_string(dir)?;
    let meta = std::fs::symlink_metadata(&clean).ok()?;
    if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
        return None;
    }
    Some(clean)
}

/// Extract [`DialogDirectoryPreferences`] from `PreferencesFile.extra["dialog_directories"]`.
///
/// Empty, NUL-containing, or overly long (`> MAX_DIALOG_DIR_PATH_BYTES`) entries are ignored.
///
/// # Errors
/// Returns an error string when `extra["dialog_directories"]` is present but not a JSON object.
pub fn extract_dialog_directories_from_preferences_extra(extra: &Map<String, Value>) -> Result<DialogDirectoryPreferences, String> {
    let Some(val) = extra.get(DIALOG_DIRECTORIES_PREF_KEY) else {
        return Ok(DialogDirectoryPreferences::default());
    };
    let Some(obj) = val.as_object() else {
        return Err(String::from("expected JSON object for `dialog_directories`"));
    };
    let read_opt = |key: &str| obj.get(key).and_then(Value::as_str).and_then(sanitize_dialog_dir_string);
    Ok(DialogDirectoryPreferences { project: read_opt("project"), import: read_opt("import"), export: read_opt("export") })
}

/// Write `dirs` into `PreferencesFile.extra["dialog_directories"]` (removing the key when empty).
pub fn write_dialog_directories_to_preferences_extra(extra: &mut Map<String, Value>, dirs: &DialogDirectoryPreferences) {
    let normalized = DialogDirectoryPreferences {
        project: dirs.project.as_deref().and_then(sanitize_dialog_dir_string),
        import: dirs.import.as_deref().and_then(sanitize_dialog_dir_string),
        export: dirs.export.as_deref().and_then(sanitize_dialog_dir_string),
    };
    if normalized.is_empty() {
        extra.remove(DIALOG_DIRECTORIES_PREF_KEY);
    } else if let Ok(value) = serde_json::to_value(&normalized) {
        extra.insert(String::from(DIALOG_DIRECTORIES_PREF_KEY), value);
    }
}

fn remembered_dir_from_picked_path(kind: NativeFileDialogKind, command_id: &str, picked: &Path) -> Option<String> {
    let candidate = if kind == NativeFileDialogKind::PickFolder && command_id != "file.open_unpacked_dir" {
        picked
    } else {
        picked.parent().filter(|p| !p.as_os_str().is_empty())?
    };
    let raw = candidate.to_string_lossy();
    resolve_existing_non_symlink_dir(raw.as_ref())
}

impl DesktopHostRuntime {
    /// Seed remembered per-role native file-dialog directories loaded from `preferences.json`.
    pub fn set_dialog_directories(&mut self, dirs: DialogDirectoryPreferences) {
        self.dialog_directories = dirs;
    }

    /// Inspect the current in-memory remembered per-role native file-dialog directories.
    #[must_use]
    pub fn dialog_directories(&self) -> &DialogDirectoryPreferences {
        &self.dialog_directories
    }

    /// Install a callback invoked whenever a successful native file-dialog pick updates a role's
    /// remembered directory.
    pub fn set_dialog_directories_persist_hook<F>(&mut self, hook: F)
    where
        F: FnMut(&DialogDirectoryPreferences) + 'static,
    {
        self.dialog_directories_persist_hook = Some(DialogDirectoriesPersistHook(Box::new(hook)));
    }

    /// Populate `req.initial_directory` from the remembered directory for `req`'s role when no
    /// explicit `initial_directory` was provided and the remembered path still exists as a
    /// non-symlink directory.
    pub(super) fn apply_remembered_dialog_dir(&self, req: &mut NativeFileDialogRequest) {
        if req.initial_directory.is_some() {
            return;
        }
        let Some(role) = classify_dialog_dir_role(req) else {
            return;
        };
        if let Some(saved) = self.dialog_directories.get(role) {
            req.initial_directory = resolve_existing_non_symlink_dir(saved);
        }
    }

    pub(super) fn record_picked_dialog_path(&mut self, role: DialogDirRole, kind: NativeFileDialogKind, command_id: &str, picked: &Path) {
        let Some(dir_str) = remembered_dir_from_picked_path(kind, command_id, picked) else {
            return;
        };
        if self.dialog_directories.set(role, Some(dir_str))
            && let Some(mut hook) = self.dialog_directories_persist_hook.take()
        {
            (hook.0)(&self.dialog_directories);
            self.dialog_directories_persist_hook = Some(hook);
        }
    }

    /// Populate `initial_directory`, invoke `adapter.pick`, and remember the chosen directory for
    /// the request's [`DialogDirRole`] on a successful pick.
    pub(super) fn pick_file_dialog(
        &mut self,
        adapter: &dyn NativeFileDialogAdapter,
        mut req: NativeFileDialogRequest,
    ) -> Result<Option<PathBuf>, DesktopHostError> {
        let role = classify_dialog_dir_role(&req);
        self.apply_remembered_dialog_dir(&mut req);
        let picked = adapter.pick(&req).map_err(DesktopHostError::InvalidInput)?;
        if let (Some(role), Some(path)) = (role, picked.as_ref()) {
            self.record_picked_dialog_path(role, req.kind, &req.command_id, path);
        }
        Ok(picked)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;

    use curvebook_platform::sync::Mutex;

    use super::*;
    use crate::desktop_host::file_ops::file_dialog_req;
    use crate::desktop_host::{DesktopHostConfig, DesktopHostRuntime};

    #[derive(Debug)]
    struct CapturingAdapter {
        seen: Arc<Mutex<Vec<NativeFileDialogRequest>>>,
        next_pick: Arc<Mutex<Option<PathBuf>>>,
    }

    impl NativeFileDialogAdapter for CapturingAdapter {
        fn pick(&self, request: &NativeFileDialogRequest) -> Result<Option<PathBuf>, String> {
            self.seen.lock().expect("lock seen").push(request.clone());
            Ok(self.next_pick.lock().expect("lock pick").take())
        }
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "cb-dialog-dirs-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())
        ));
        std::fs::create_dir_all(&dir).expect("mkdir");
        dir
    }

    #[test]
    fn classify_dialog_dir_role_covers_project_import_and_export_commands() {
        let req = |cmd: &str, kind: NativeFileDialogKind| file_dialog_req(cmd, kind, "Filter", &[], None);

        for cmd in ["project.open", "file.open", "project.save", "project.saveAs", "project.saveTemplate", "ui.donor.browse"] {
            assert_eq!(classify_dialog_dir_role(&req(cmd, NativeFileDialogKind::OpenFile)), Some(DialogDirRole::Project), "cmd={cmd}");
        }
        for cmd in ["ui.import.data.open", "table.importCsv", "table.importXlsx", "table.importPzfx", "table.importPrism", "graph.insertImage"] {
            assert_eq!(classify_dialog_dir_role(&req(cmd, NativeFileDialogKind::OpenFile)), Some(DialogDirRole::Import), "cmd={cmd}");
        }
        for cmd in [
            "export.svg",
            "export.pdf",
            "export.png",
            "export.docx",
            "export.pptx",
            "table.exportCsv",
            "project.exportPzfx",
            "project.exportPrism",
            "ui.export.allTablesCsv",
        ] {
            assert_eq!(classify_dialog_dir_role(&req(cmd, NativeFileDialogKind::SaveFile)), Some(DialogDirRole::Export), "cmd={cmd}");
        }
        assert_eq!(classify_dialog_dir_role(&req("unknown.cmd", NativeFileDialogKind::OpenFile)), None);
    }

    #[test]
    fn initial_directory_populates_for_existing_dir_and_falls_back_when_deleted_or_symlinked() {
        let root = temp_dir("populate");
        let proj_dir = root.join("projects");
        let import_dir = root.join("imports");
        let missing_dir = root.join("unmounted");
        std::fs::create_dir_all(&proj_dir).expect("mkdir projects");
        std::fs::create_dir_all(&import_dir).expect("mkdir imports");

        let mut rt = DesktopHostRuntime::new(DesktopHostConfig::default());
        rt.set_dialog_directories(DialogDirectoryPreferences {
            project: Some(proj_dir.to_string_lossy().into_owned()),
            import: Some(missing_dir.to_string_lossy().into_owned()),
            export: None,
        });

        let seen = Arc::new(Mutex::new(Vec::new()));
        let next_pick = Arc::new(Mutex::new(Some(import_dir.join("data.csv"))));
        let adapter = CapturingAdapter { seen: Arc::clone(&seen), next_pick: Arc::clone(&next_pick) };

        let persisted = Arc::new(Mutex::new(Vec::<DialogDirectoryPreferences>::new()));
        let persisted_cb = Arc::clone(&persisted);
        rt.set_dialog_directories_persist_hook(move |dirs| {
            persisted_cb.lock().expect("lock persisted").push(dirs.clone());
        });

        // 1. Missing/unmounted import dir falls back to initial_directory = None, and picking a file updates import role.
        let import_req = file_dialog_req("table.importCsv", NativeFileDialogKind::OpenFile, "CSV", &["csv"], None);
        let picked = rt.pick_file_dialog(&adapter, import_req).expect("pick import");
        assert_eq!(picked, Some(import_dir.join("data.csv")));
        assert_eq!(seen.lock().expect("seen")[0].initial_directory, None, "deleted/unmounted dir must fall back to None");
        assert_eq!(rt.dialog_directories().import.as_deref(), Some(import_dir.to_string_lossy().as_ref()));
        assert_eq!(persisted.lock().expect("persisted").len(), 1);

        // 2. Existing project dir populates initial_directory cleanly.
        let proj_req = file_dialog_req("project.open", NativeFileDialogKind::OpenFile, "Project", &["curvebook"], None);
        let _ = rt.pick_file_dialog(&adapter, proj_req).expect("pick project");
        assert_eq!(seen.lock().expect("seen")[1].initial_directory.as_deref(), Some(proj_dir.to_string_lossy().as_ref()));

        // 3. Deleting proj_dir afterwards falls back to None on next open.
        std::fs::remove_dir_all(&proj_dir).expect("remove projects");
        let proj_req2 = file_dialog_req("project.open", NativeFileDialogKind::OpenFile, "Project", &["curvebook"], None);
        let _ = rt.pick_file_dialog(&adapter, proj_req2).expect("pick project after delete");
        assert_eq!(seen.lock().expect("seen")[2].initial_directory, None);

        // 4. Symlinked directory is refused and falls back to None.
        #[cfg(unix)]
        {
            let link_dir = root.join("symlink_export");
            std::os::unix::fs::symlink(&import_dir, &link_dir).expect("symlink dir");
            rt.set_dialog_directories(DialogDirectoryPreferences {
                project: None,
                import: None,
                export: Some(link_dir.to_string_lossy().into_owned()),
            });
            let export_req = file_dialog_req("export.svg", NativeFileDialogKind::SaveFile, "SVG", &["svg"], None);
            let _ = rt.pick_file_dialog(&adapter, export_req).expect("pick export");
            assert_eq!(seen.lock().expect("seen").last().expect("last").initial_directory, None, "symlinked dir must fall back to None");
        }

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn preferences_extra_extract_and_write_ignores_empty_and_oversized_paths() {
        let mut extra = Map::new();
        let oversized = "a".repeat(MAX_DIALOG_DIR_PATH_BYTES + 1);
        extra.insert(
            String::from(DIALOG_DIRECTORIES_PREF_KEY),
            serde_json::json!({
                "project": "  /data/projects  ",
                "import": "",
                "export": oversized,
            }),
        );
        let extracted = extract_dialog_directories_from_preferences_extra(&extra).expect("extract");
        assert_eq!(extracted.project.as_deref(), Some("/data/projects"));
        assert_eq!(extracted.import, None);
        assert_eq!(extracted.export, None);

        let mut out = Map::new();
        write_dialog_directories_to_preferences_extra(&mut out, &extracted);
        let roundtrip = extract_dialog_directories_from_preferences_extra(&out).expect("roundtrip");
        assert_eq!(roundtrip, extracted);

        write_dialog_directories_to_preferences_extra(&mut out, &DialogDirectoryPreferences::default());
        assert!(!out.contains_key(DIALOG_DIRECTORIES_PREF_KEY));
    }
}
