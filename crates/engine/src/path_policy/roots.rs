//! Split read/write confinement roots (`--automation-read-root` / `--automation-write-root`)
//! for [`super::ExternalPathPolicy`].

use std::path::{Path, PathBuf};

use curvebook_doc::ErrorCode;
use curvebook_platform::{PlatformError, WorkdirGuard};
use serde_json::json;

use crate::EngineError;

/// Separate canonicalized root lists confining filesystem reads and writes independently.
///
/// An empty `read` list denies all external reads; an empty `write` list denies all external
/// writes (enabling strictly read-only automation sessions).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplitRootGuards {
    /// Allowed canonical directories for filesystem reads (`open_file`, imports, links, fonts).
    pub read: Vec<WorkdirGuard>,
    /// Allowed canonical directories for filesystem writes (`save_file`, exports, screenshots).
    pub write: Vec<WorkdirGuard>,
}

impl SplitRootGuards {
    /// Validate and canonicalize `read_roots` and `write_roots` into anchored [`WorkdirGuard`]s.
    ///
    /// # Errors
    /// Returns [`PlatformError`] if any configured root is missing, inaccessible, or not a directory.
    pub fn new(read_roots: &[PathBuf], write_roots: &[PathBuf]) -> Result<Self, PlatformError> {
        let mut read = Vec::with_capacity(read_roots.len());
        for dir in read_roots {
            read.push(WorkdirGuard::new(dir)?);
        }
        let mut write = Vec::with_capacity(write_roots.len());
        for dir in write_roots {
            write.push(WorkdirGuard::new(dir)?);
        }
        Ok(Self { read, write })
    }

    /// Select the [`WorkdirGuard`] that permits reading `raw_path`.
    ///
    /// For relative paths when multiple read roots are configured, prefers the first root where the
    /// target exists on disk, falling back to the first root that accepts the relative path.
    ///
    /// # Errors
    /// Returns [`EngineError`] with [`ErrorCode::PathEscape`] if no read root is configured or if
    /// `raw_path` escapes every configured read root.
    pub fn guard_for_read(&self, raw_path: &str) -> Result<&WorkdirGuard, EngineError> {
        if self.read.is_empty() {
            return Err(EngineError::with_code(
                ErrorCode::PathEscape,
                format!("external filesystem read `{raw_path}` is disabled (no --automation-read-root configured)"),
            )
            .with_remediation("Configure --automation-read-root <dir> to allow reading files from that directory.")
            .with_details(json!({ "path": raw_path })));
        }
        let is_relative = !Path::new(raw_path).is_absolute();
        let mut first_matching: Option<&WorkdirGuard> = None;
        for guard in &self.read {
            if let Ok(rel) = guard.relative_path(raw_path) {
                if !is_relative {
                    return Ok(guard);
                }
                if guard.root_dir().symlink_metadata_if_exists(&rel).ok().flatten().is_some() {
                    return Ok(guard);
                }
                if first_matching.is_none() {
                    first_matching = Some(guard);
                }
            }
        }
        first_matching.ok_or_else(|| {
            EngineError::with_code(ErrorCode::PathEscape, format!("path `{raw_path}` is outside all configured --automation-read-root directories"))
                .with_remediation("Supply a path that stays strictly inside a configured --automation-read-root directory.")
                .with_details(json!({ "path": raw_path }))
        })
    }

    /// Select the [`WorkdirGuard`] that permits writing `raw_path`.
    ///
    /// # Errors
    /// Returns [`EngineError`] with [`ErrorCode::PathEscape`] if no write root is configured or if
    /// `raw_path` escapes every configured write root.
    pub fn guard_for_write(&self, raw_path: &str) -> Result<&WorkdirGuard, EngineError> {
        if self.write.is_empty() {
            return Err(EngineError::with_code(
                ErrorCode::PathEscape,
                format!("external filesystem write `{raw_path}` is disabled (no --automation-write-root configured)"),
            )
            .with_remediation("Configure --automation-write-root <dir> to allow writing files into that directory.")
            .with_details(json!({ "path": raw_path })));
        }
        for guard in &self.write {
            if guard.resolve(raw_path).is_ok() {
                return Ok(guard);
            }
        }
        Err(EngineError::with_code(ErrorCode::PathEscape, format!("path `{raw_path}` is outside all configured --automation-write-root directories"))
            .with_remediation("Supply a path that stays strictly inside a configured --automation-write-root directory.")
            .with_details(json!({ "path": raw_path })))
    }

    /// Resolve `raw_path` inside the matching read root.
    ///
    /// # Errors
    /// Returns [`EngineError`] with [`ErrorCode::PathEscape`] if `raw_path` escapes all read roots.
    pub fn resolve_read(&self, raw_path: &str) -> Result<PathBuf, EngineError> {
        self.guard_for_read(raw_path)?.resolve(raw_path).map_err(EngineError::from)
    }

    /// Resolve `raw_path` inside the matching write root.
    ///
    /// # Errors
    /// Returns [`EngineError`] with [`ErrorCode::PathEscape`] if `raw_path` escapes all write roots.
    pub fn resolve_write(&self, raw_path: &str) -> Result<PathBuf, EngineError> {
        self.guard_for_write(raw_path)?.resolve(raw_path).map_err(EngineError::from)
    }

    /// Resolve a JSON parameter field under split roots using key semantics: write-named keys check
    /// write roots, read-named keys check read roots, and generic `path` keys accept whichever root
    /// matches (actual read/write I/O choke points enforce the directional root).
    pub fn resolve_param_key(&self, key: &str, raw_path: &str) -> Result<PathBuf, EngineError> {
        if is_write_param_key(key) {
            self.resolve_write(raw_path)
        } else if is_read_param_key(key) {
            self.resolve_read(raw_path)
        } else {
            self.resolve_read(raw_path).or_else(|_| self.resolve_write(raw_path))
        }
    }
}

/// Whether a JSON parameter key unambiguously designates an output/write destination.
#[must_use]
pub fn is_write_param_key(key: &str) -> bool {
    matches!(
        key,
        "output_path"
            | "outputPath"
            | "output"
            | "out_path"
            | "dest_path"
            | "destination"
            | "destination_path"
            | "destinationPath"
            | "target_path"
            | "save_path"
    )
}

/// Whether a JSON parameter key unambiguously designates an input/read source.
#[must_use]
pub fn is_read_param_key(key: &str) -> bool {
    matches!(key, "source_path" | "input_path" | "ttf_font" | "font_path" | "authorized_external_paths" | "csv_path" | "template_path")
}

pub(super) fn sanitize_param_value(policy: &super::ExternalPathPolicy, val: &mut serde_json::Value) -> Result<(), EngineError> {
    match val {
        serde_json::Value::Object(map) => {
            for (key, child) in map.iter_mut() {
                if super::PATH_PARAM_KEYS.contains(&key.as_str()) {
                    sanitize_path_field(policy, key, child)?;
                } else {
                    sanitize_param_value(policy, child)?;
                }
            }
            Ok(())
        }
        serde_json::Value::Array(items) => {
            for item in items {
                sanitize_param_value(policy, item)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

pub(super) fn sanitize_path_field(policy: &super::ExternalPathPolicy, key: &str, val: &mut serde_json::Value) -> Result<(), EngineError> {
    match val {
        serde_json::Value::Null => Ok(()),
        serde_json::Value::String(raw) => policy.enforce_path_string(key, raw),
        _ => Err(EngineError::with_code(ErrorCode::BadInput, format!("parameter `{key}` must be a string path"))),
    }
}

#[cfg(test)]
mod tests {
    use super::super::{ExternalPathPolicy, WriteGuardContext, WriteTargetKind};
    use super::*;

    #[test]
    fn split_roots_separate_read_and_write_confinement() {
        let base = std::env::temp_dir().join(format!("cb-split-roots-engine-{}", std::process::id()));
        let read_dir = base.join("raw_data");
        let write_dir = base.join("outputs");
        let outside_dir = base.join("outside");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&read_dir).unwrap();
        std::fs::create_dir_all(&write_dir).unwrap();
        std::fs::create_dir_all(&outside_dir).unwrap();

        let input_file = read_dir.join("assay.csv");
        std::fs::write(&input_file, b"x,y\n1,2\n").unwrap();
        let outside_file = outside_dir.join("secret.csv");
        std::fs::write(&outside_file, b"secret").unwrap();

        let policy = ExternalPathPolicy::split_roots(std::slice::from_ref(&read_dir), std::slice::from_ref(&write_dir)).unwrap();

        // Reading inside read_dir succeeds.
        let bytes = policy.read_binary_file(&input_file.to_string_lossy(), "csv", 1024).unwrap();
        assert_eq!(bytes, b"x,y\n1,2\n");

        // Writing inside read_dir is rejected with PathEscape.
        let write_in_read = read_dir.join("overwrite.csv");
        let err = policy
            .write_guarded_bytes(&write_in_read.to_string_lossy(), b"bad", WriteTargetKind::Export("csv"), &WriteGuardContext::default())
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::PathEscape);

        // Writing inside write_dir succeeds.
        let output_file = write_dir.join("figure.svg");
        let _ = policy
            .write_guarded_bytes(&output_file.to_string_lossy(), b"<svg/>", WriteTargetKind::Export("svg"), &WriteGuardContext::default())
            .unwrap();
        assert_eq!(std::fs::read(&output_file).unwrap(), b"<svg/>");

        // Reading inside write_dir (not a read root) fails with PathEscape.
        let err = policy.read_binary_file(&output_file.to_string_lossy(), "svg", 1024).unwrap_err();
        assert_eq!(err.code, ErrorCode::PathEscape);

        // Reading outside both roots and parent traversal fail with PathEscape.
        assert_eq!(policy.read_binary_file(&outside_file.to_string_lossy(), "csv", 1024).unwrap_err().code, ErrorCode::PathEscape);
        assert_eq!(policy.read_binary_file("../outside/secret.csv", "csv", 1024).unwrap_err().code, ErrorCode::PathEscape);

        // Read-only session (no write roots) permits reads and rejects all writes.
        let ro_policy = ExternalPathPolicy::split_roots(std::slice::from_ref(&read_dir), &[]).unwrap();
        assert_eq!(ro_policy.read_binary_file(&input_file.to_string_lossy(), "csv", 1024).unwrap(), b"x,y\n1,2\n");
        let ro_err = ro_policy
            .write_guarded_bytes(&output_file.to_string_lossy(), b"nope", WriteTargetKind::Export("svg"), &WriteGuardContext::default())
            .unwrap_err();
        assert_eq!(ro_err.code, ErrorCode::PathEscape);

        let _ = std::fs::remove_dir_all(&base);
    }
}
