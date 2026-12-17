//! Failure screenshot resolution and atomic-safe output for uncompleted [`WorkflowRun`] drops.
#![allow(dead_code)]

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// Resolve the failure screenshot output directory from `CURVEBOOK_WF_FAILURE_DIR` / `CI` env values.
#[must_use]
pub fn resolve_failure_dump_dir(wf_dir: Option<&OsStr>, ci: Option<&OsStr>) -> Option<PathBuf> {
    if let Some(dir) = wf_dir {
        return (!dir.is_empty()).then(|| PathBuf::from(dir));
    }
    ci.is_some_and(|v| !v.is_empty() && v != "0" && v != "false").then(|| PathBuf::from("target/workflow-failures"))
}

/// Sanitize a workflow ID into a safe single-component filename stem.
#[must_use]
pub fn sanitize_wf_id(wf_id: &str) -> String {
    let s: String = wf_id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    if s.is_empty() { String::from("workflow") } else { s }
}

/// Resolve the concrete failure dump directory for [`Drop`], anchoring relative `CI` paths under
/// `$CARGO_TARGET_DIR/workflow-failures` or `<workspace_root>/target/workflow-failures`.
#[must_use]
pub fn resolve_effective_failure_dump_dir(override_dir: Option<&PathBuf>) -> Option<PathBuf> {
    if let Some(dir) = override_dir {
        return Some(dir.clone());
    }
    let wf = std::env::var_os("CURVEBOOK_WF_FAILURE_DIR");
    let ci = std::env::var_os("CI");
    let resolved = resolve_failure_dump_dir(wf.as_deref(), ci.as_deref())?;
    if resolved.is_relative() && wf.is_none() {
        if let Some(target_dir) = std::env::var_os("CARGO_TARGET_DIR").filter(|v| !v.is_empty()) {
            return Some(PathBuf::from(target_dir).join("workflow-failures"));
        }
        if let Some(ws_root) = Path::new(env!("CARGO_MANIFEST_DIR")).parent().and_then(Path::parent) {
            return Some(ws_root.join(resolved));
        }
    }
    Some(resolved)
}

/// Persist `png` to `dir/<sanitized_wf_id>.failure.png`, creating `dir` if needed.
pub fn write_failure_png(dir: &Path, wf_id: &str, png: &[u8]) {
    if std::fs::create_dir_all(dir).is_ok() {
        let path = dir.join(format!("{}.failure.png", sanitize_wf_id(wf_id)));
        if std::fs::write(&path, png).is_ok() {
            eprintln!("WorkflowRun `{wf_id}` failure screenshot saved to {}", path.display());
        }
    }
}
