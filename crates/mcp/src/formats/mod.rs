//! Unified `FormatRegistry` adapters, `WorkdirGuard` path containment, atomic disk persistence,
//! figure rasterization/vector export, and `open_file`/`save_file`/`export`/`render_preview` handlers.
//!
//! # Filesystem Trust Boundary (`--workdir` vs. Unconstrained Mode)
//!
//! MCP file operations (`open_file`, `save_file`, `export`, engine command path parameters via
//! `sanitize_command_params`, and stored external data-link refreshes) operate in one of two
//! explicit path-policy modes configured on [`McpServerState`]:
//!
//! 1. **Unconstrained local-user mode (default when `--workdir` is omitted):** Intended for trusted
//!    local automation running with the invoking OS user's full privileges (including live-attached
//!    `--control-port` sessions). Relative and absolute host paths anywhere readable/writable by
//!    that OS user are accepted (still enforcing non-empty paths, NUL-byte rejection, regular-file
//!    checks, input size caps, refuse-newer archive guards, and crash-safe atomic writes via
//!    `curvebook_platform::fs::write_atomic`). Because an MCP client in unconstrained mode can
//!    atomically overwrite any user-writable destination file via `save_file` or `export`, both
//!    tools report `destructiveHint: true` and **only attach unconstrained MCP servers to trusted
//!    local agents**.
//! 2. **Sandboxed workdir mode (`--workdir <dir>` / [`McpServerState::with_workdir`]):** Applies
//!    strictly to headless and in-process `GuiSessionHost` modes (cannot be combined with
//!    `--control-port`, because `--workdir` cannot confine a live-attached desktop host). Enforces
//!    a hard containment boundary via `curvebook_platform::WorkdirGuard`. Every input, output,
//!    command parameter, and linked-file path must canonicalize strictly within `<dir>`; absolute
//!    paths outside `<dir>`, `..` parent-directory traversals, and symlinks resolving outside
//!    `<dir>` are rejected with `ErrorCode::PathEscape`. Untrusted or semi-trusted MCP clients
//!    must always be launched with `--workdir <dir>`.

mod export;
mod open;
mod save;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use curvebook_doc::ErrorCode;
use curvebook_engine::{EngineError, ExternalPathPolicy, WriteTargetKind};
use serde_json::{Map, Value, json};

use crate::errors;
use crate::tools::{McpLogLevel, McpServerState, ToolCallError, ToolCallResult};

pub(crate) use export::{handle_export, handle_render_preview};
pub(crate) use open::handle_open_file;
pub(crate) use save::handle_save_file;

/// Maximum raw artifact byte size returned inline by MCP `export` when `output_path` is omitted (6 MiB).
pub const MAX_INLINE_EXPORT_BYTES: usize = 6 * 1024 * 1024;

pub(super) const MAX_LIVE_INLINE_ARCHIVE_BYTES: usize = ((crate::tools::MAX_CONTROL_RESPONSE_BYTES - 65_536) / 4) * 3;
pub(super) const MAX_LIVE_INLINE_CSV_BYTES: usize = 8 * 1024 * 1024;

const EXTRA_PATH_PARAM_KEYS: &[&str] =
    &["dir", "directory", "destination_path", "destinationPath", "unpacked_dir", "unpackedDir", "output_path", "outputPath"];

fn is_mcp_path_param_key(key: &str) -> bool {
    if curvebook_platform::path_guard::PATH_PARAM_KEYS.contains(&key) {
        return true;
    }
    EXTRA_PATH_PARAM_KEYS.contains(&key)
}

fn reject_external_err(raw_path: &str) -> EngineError {
    EngineError::with_code(
        ErrorCode::PathEscape,
        format!("external filesystem access to `{raw_path}` is disabled by ExternalPathPolicy::RejectExternal"),
    )
    .with_remediation("Supply inline payload bytes or remove RejectExternal policy.")
}

fn enforce_path_keys_recursive(policy: &ExternalPathPolicy, value: &mut Value) -> Result<(), EngineError> {
    match value {
        Value::Object(map) => {
            for (k, v) in map.iter_mut() {
                if is_mcp_path_param_key(k) {
                    if let Some(raw) = v.as_str() {
                        if !raw.trim().is_empty() {
                            if raw.contains('\0') {
                                return Err(EngineError::with_code(ErrorCode::BadInput, "path must not contain NUL bytes"));
                            }
                            match policy {
                                ExternalPathPolicy::RejectExternal => return Err(reject_external_err(raw)),
                                ExternalPathPolicy::Workdir(guard) => {
                                    let resolved = guard.resolve(raw).map_err(EngineError::from)?;
                                    *v = Value::String(resolved.to_string_lossy().into_owned());
                                }
                                ExternalPathPolicy::Unconstrained => {}
                            }
                        }
                    } else if !v.is_null() {
                        enforce_path_keys_recursive(policy, v)?;
                    }
                } else {
                    enforce_path_keys_recursive(policy, v)?;
                }
            }
        }
        Value::Array(items) => {
            for item in items.iter_mut() {
                enforce_path_keys_recursive(policy, item)?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// Resolve `raw_path` against the active filesystem trust boundary on `state`.
///
/// - When [`McpServerState::workdir_guard`] is configured (`--workdir <dir>`), `raw_path` is
///   confined strictly inside that canonical root via `WorkdirGuard::resolve`, returning
///   [`ErrorCode::PathEscape`] if `raw_path`, `..` components, or symlinks escape `<dir>`.
/// - When no `WorkdirGuard` is configured (including live `--control-port` sessions, which
///   cannot be combined with `--workdir`), `raw_path` may be any non-empty, NUL-free relative or
///   absolute path accessible to the current OS user; relative paths are resolved against
///   [`std::env::current_dir`] so live-attached desktop processes receive the exact same absolute
///   path as the MCP server regardless of CWD differences. Callers writing to the returned path
///   (such as `save_file` and `export`) atomically overwrite any user-writable destination file.
pub(crate) fn resolve_mcp_path(state: &McpServerState, raw_path: &str) -> Result<PathBuf, EngineError> {
    if raw_path.trim().is_empty() {
        return Err(EngineError::with_code(ErrorCode::BadInput, "path must not be empty"));
    }
    if raw_path.contains('\0') {
        return Err(EngineError::with_code(ErrorCode::BadInput, "path must not contain NUL bytes"));
    }
    let policy = state.effective_path_policy();
    if policy == ExternalPathPolicy::RejectExternal {
        return Err(reject_external_err(raw_path));
    }
    if let ExternalPathPolicy::Workdir(guard) = policy {
        return guard.resolve(raw_path).map_err(EngineError::from);
    }
    let path = PathBuf::from(raw_path);
    if path.is_relative() {
        let cwd = std::env::current_dir()
            .map_err(|err| EngineError::with_code(ErrorCode::IoError, format!("failed to determine current working directory: {err}")))?;
        Ok(cwd.join(path))
    } else {
        Ok(path)
    }
}

/// Sanitize recursive path keys inside engine command JSON payloads under active `WorkdirGuard` or
/// `ExternalPathPolicy::RejectExternal` (`AUD-13-03`, `AUD-13-23`).
pub(crate) fn sanitize_command_params(state: &McpServerState, params: &mut Value) -> Result<(), EngineError> {
    let policy = state.effective_path_policy();
    match policy {
        ExternalPathPolicy::Unconstrained => Ok(()),
        ExternalPathPolicy::RejectExternal => enforce_path_keys_recursive(&policy, params),
        ExternalPathPolicy::Workdir(ref guard) => {
            curvebook_platform::PathResolver::Sandboxed(guard.clone()).sanitize_params(params).map_err(EngineError::from)?;
            enforce_path_keys_recursive(&policy, params)
        }
    }
}

pub(super) fn check_not_cancelled(state: &McpServerState, tool_name: &str) -> Option<ToolCallResult> {
    if state.current_cancel_token().load(Ordering::Acquire) {
        Some(errors::result_from_code(ErrorCode::Cancelled, format!("{tool_name} cancelled before execution")))
    } else {
        None
    }
}

pub(super) fn emit_warning_log_from_result(state: &mut McpServerState, logger: &str, tool: &str, format_id: Option<&str>, result: &ToolCallResult) {
    if result.is_error {
        return;
    }
    let Some(warnings) = result.structured_content.as_ref().and_then(|v| v.get("warnings")) else {
        return;
    };
    if !warnings.as_array().is_some_and(|items| !items.is_empty()) {
        return;
    }
    let mut data = Map::new();
    data.insert(String::from("tool"), json!(tool));
    if let Some(fmt) = format_id {
        data.insert(String::from("format"), json!(fmt));
    }
    data.insert(String::from("warnings"), warnings.clone());
    state.emit_log(McpLogLevel::Warning, logger, Value::Object(data));
}

pub(super) fn has_unpacked_dir_suffix(path: &Path) -> bool {
    path.file_name().and_then(std::ffi::OsStr::to_str).is_some_and(|name| name.to_ascii_lowercase().ends_with(".curvebook.d"))
}

pub(super) fn lower_extension(path: &Path) -> Option<String> {
    path.extension().and_then(std::ffi::OsStr::to_str).map(str::to_ascii_lowercase)
}

pub(super) fn extension_matches_format(path: &Path, format_id: &str) -> bool {
    let norm_fmt = format_id.trim().trim_start_matches('.').to_ascii_lowercase();
    if norm_fmt == "curvebook.d" {
        return has_unpacked_dir_suffix(path);
    }
    let Some(ext) = lower_extension(path) else {
        return false;
    };
    match norm_fmt.as_str() {
        "tiff" => matches!(ext.as_str(), "tiff" | "tif"),
        "jpg" => matches!(ext.as_str(), "jpg" | "jpeg"),
        "csv" => matches!(ext.as_str(), "csv" | "txt"),
        "tsv" => matches!(ext.as_str(), "tsv" | "txt"),
        other => ext == other,
    }
}

pub(super) fn validate_extension_matches_format(op: &str, path: &Path, format_id: &str) -> Result<(), ToolCallError> {
    if extension_matches_format(path, format_id) {
        return Ok(());
    }
    Err(ToolCallError::InvalidParams(format!("{op} destination path '{}' extension does not match explicit format '{format_id}'", path.display())))
}

pub(super) fn validate_inferred_save_extension(policy: &ExternalPathPolicy, path: &Path) -> Result<Result<(), ToolCallResult>, ToolCallError> {
    let raw = path.to_string_lossy();
    match policy.is_unpacked_project_path(&raw) {
        Ok(true) => return Ok(Ok(())),
        Ok(false) => {}
        Err(err) => return Ok(Err(errors::result_from_engine_error(&err))),
    }
    if let Some(ext) = lower_extension(path)
        && !matches!(ext.as_str(), "curvebook" | "cbtemplate" | "pzfx" | "prism")
    {
        return Err(ToolCallError::InvalidParams(format!(
            "save_file path '{}' has non-project extension '.{ext}'; use `export` for data/figure formats or save to `.curvebook`/`.cbtemplate`/`.curvebook.d`",
            path.display()
        )));
    }
    Ok(Ok(()))
}

pub(super) fn guard_non_project_write_target(
    state: &McpServerState,
    dest: &Path,
    format_id: &'static str,
    active_override: Option<&Path>,
) -> Result<(), ToolCallResult> {
    let policy = state.effective_path_policy();
    let kind = if format_id == "cbtemplate" { WriteTargetKind::TemplateArchive } else { WriteTargetKind::Export(format_id) };
    let active = active_override.or_else(|| if state.control_port().is_none() { state.session().file_path() } else { None });
    let dest_str = dest.to_string_lossy();
    policy.guard_non_project_write_target(&dest_str, kind, active).map_err(|err| errors::result_from_engine_error(&err))
}
