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

    fn validate_generic_param_key(&self, raw_path: &str) -> Result<Option<PathBuf>, EngineError> {
        if Path::new(raw_path).is_absolute() {
            return self.resolve_read(raw_path).or_else(|_| self.resolve_write(raw_path)).map(Some);
        }
        // Keep relative generic keys (`"path"`, `"dir"`, ...) un-rewritten so downstream typed
        // read/write handlers resolve them against the appropriate directional root (`CB-1252`).
        match (self.resolve_read(raw_path), self.resolve_write(raw_path)) {
            (Ok(_), _) | (_, Ok(_)) => Ok(None),
            (Err(read_err), Err(write_err)) => Err(if self.read.is_empty() { write_err } else { read_err }),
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
    matches!(
        key,
        "source_path"
            | "donor_path"
            | "donorPath"
            | "input_path"
            | "ttf_font"
            | "font_path"
            | "authorized_external_paths"
            | "csv_path"
            | "template_path"
    )
}

#[derive(Clone, Copy)]
enum ParamSanitizeDirection {
    ByKey,
    ReadOnly,
}

impl super::ExternalPathPolicy {
    /// Recursively validate and sanitize any filesystem-path keys in `val` (matching
    /// [`super::PATH_PARAM_KEYS`]) against this policy (`CB-1296`, `CB-1252`).
    ///
    /// Under [`Self::SplitRoots`], unambiguously write-named keys resolve against write roots,
    /// read-named keys resolve against read roots, and generic relative keys (`"path"`, `"dir"`,
    /// ...) are validated against configured roots without rewriting them into read roots so
    /// downstream directional command enforcement resolves them accurately.
    ///
    /// # Errors
    /// Returns [`EngineError`] with [`ErrorCode::PathEscape`] if a path escapes confinement or
    /// external access is disabled, or [`ErrorCode::BadInput`] for invalid/non-string path values.
    pub fn sanitize_json_params(&self, val: &mut serde_json::Value) -> Result<(), EngineError> {
        if !self.is_constrained() {
            return Ok(());
        }
        sanitize_param_value_with_dir(self, val, ParamSanitizeDirection::ByKey)
    }

    pub(crate) fn enforce_path_string_read(&self, key: &str, raw: &mut String) -> Result<(), EngineError> {
        self.enforce_path_string_directional(key, raw, false)
    }

    pub(crate) fn enforce_path_string_write(&self, key: &str, raw: &mut String) -> Result<(), EngineError> {
        self.enforce_path_string_directional(key, raw, true)
    }

    pub(crate) fn enforce_opt_path_string_read(&self, key: &str, raw: &mut Option<String>) -> Result<(), EngineError> {
        if let Some(s) = raw.as_mut() {
            self.enforce_path_string_read(key, s)?;
        }
        Ok(())
    }

    pub(crate) fn enforce_opt_path_string_write(&self, key: &str, raw: &mut Option<String>) -> Result<(), EngineError> {
        if let Some(s) = raw.as_mut() {
            self.enforce_path_string_write(key, s)?;
        }
        Ok(())
    }

    pub(crate) fn enforce_opt_value_paths_read(&self, val: &mut Option<serde_json::Value>) -> Result<(), EngineError> {
        if !self.is_constrained() {
            return Ok(());
        }
        if let Some(v) = val.as_mut() {
            sanitize_param_value_with_dir(self, v, ParamSanitizeDirection::ReadOnly)?;
        }
        Ok(())
    }

    fn enforce_path_string_directional(&self, key: &str, raw: &mut String, is_write: bool) -> Result<(), EngineError> {
        if !self.is_constrained() {
            return Ok(());
        }
        super::validate_raw_path(raw, key)?;
        match self {
            Self::Unconstrained => Ok(()),
            Self::RejectExternal => Err(super::reject_external_err(raw)),
            Self::Workdir(guard) => {
                let resolved = guard.resolve(raw)?;
                *raw = resolved.to_string_lossy().into_owned();
                Ok(())
            }
            Self::SplitRoots(roots) => {
                let resolved = if is_write { roots.resolve_write(raw)? } else { roots.resolve_read(raw)? };
                *raw = resolved.to_string_lossy().into_owned();
                Ok(())
            }
        }
    }

    /// Return `Ok(true)` when `raw_path` resolves to an existing directory under write-root
    /// confinement (`guard_for_write`) subject to this policy (`CB-1302`).
    ///
    /// # Errors
    /// Returns [`EngineError`] with [`ErrorCode::PathEscape`] if `raw_path` escapes write
    /// confinement or external writes are disabled, or [`ErrorCode::BadInput`] for invalid paths.
    pub fn is_write_dir(&self, raw_path: &str) -> Result<bool, EngineError> {
        super::validate_raw_path(raw_path, "path")?;
        Self::probe_is_dir_via_guard(self.guard_for_write(raw_path)?, raw_path)
    }

    /// Return `Ok(true)` when `raw_path` names an existing unpacked `.curvebook.d` directory under
    /// write-root confinement (`guard_for_write`) subject to this policy (`CB-1302`).
    ///
    /// # Errors
    /// Returns [`EngineError`] with [`ErrorCode::PathEscape`] if `raw_path` escapes write
    /// confinement or external writes are disabled, or [`ErrorCode::BadInput`] for invalid paths.
    pub fn is_unpacked_write_project_dir(&self, raw_path: &str) -> Result<bool, EngineError> {
        super::validate_raw_path(raw_path, "path")?;
        Self::probe_unpacked_dir_via_guard(self.guard_for_write(raw_path)?, raw_path)
    }

    /// Return `Ok(true)` when `raw_path` refers to an unpacked `.curvebook.d` project destination
    /// under write-root confinement (`guard_for_write`) subject to this policy (`CB-1302`).
    ///
    /// # Errors
    /// Returns [`EngineError`] with [`ErrorCode::PathEscape`] if `raw_path` escapes write
    /// confinement or external writes are disabled, or [`ErrorCode::BadInput`] for invalid paths.
    pub fn is_unpacked_write_project_path(&self, raw_path: &str) -> Result<bool, EngineError> {
        if self.is_unpacked_write_project_dir(raw_path)? {
            return Ok(true);
        }
        Ok(super::has_unpacked_dir_suffix(Path::new(raw_path)))
    }

    pub(super) fn probe_is_dir_via_guard(guard_opt: Option<&WorkdirGuard>, raw_path: &str) -> Result<bool, EngineError> {
        match guard_opt {
            Some(guard) => guard.is_dir(raw_path).map_err(EngineError::from),
            None => Ok(Path::new(raw_path).is_dir()),
        }
    }

    pub(super) fn probe_unpacked_dir_via_guard(guard_opt: Option<&WorkdirGuard>, raw_path: &str) -> Result<bool, EngineError> {
        match guard_opt {
            Some(guard) => match guard.open_dir(raw_path) {
                Ok(dir) => Ok(curvebook_format::is_unpacked_project_dir_in(&dir)),
                Err(err @ PlatformError::PathEscape { .. }) => Err(EngineError::from(err)),
                Err(_) => Ok(false),
            },
            None => Ok(curvebook_format::is_unpacked_project_dir(Path::new(raw_path))),
        }
    }
}

pub(super) fn sanitize_param_value(policy: &super::ExternalPathPolicy, val: &mut serde_json::Value) -> Result<(), EngineError> {
    sanitize_param_value_with_dir(policy, val, ParamSanitizeDirection::ByKey)
}

fn sanitize_param_value_with_dir(
    policy: &super::ExternalPathPolicy,
    val: &mut serde_json::Value,
    dir: ParamSanitizeDirection,
) -> Result<(), EngineError> {
    match val {
        serde_json::Value::Object(map) => {
            for (key, child) in map.iter_mut() {
                if super::PATH_PARAM_KEYS.contains(&key.as_str()) {
                    sanitize_path_field_with_dir(policy, key, child, dir)?;
                } else {
                    sanitize_param_value_with_dir(policy, child, dir)?;
                }
            }
            Ok(())
        }
        serde_json::Value::Array(items) => {
            for item in items {
                sanitize_param_value_with_dir(policy, item, dir)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

pub(super) fn sanitize_path_field(policy: &super::ExternalPathPolicy, key: &str, val: &mut serde_json::Value) -> Result<(), EngineError> {
    sanitize_path_field_with_dir(policy, key, val, ParamSanitizeDirection::ByKey)
}

fn sanitize_path_field_with_dir(
    policy: &super::ExternalPathPolicy,
    key: &str,
    val: &mut serde_json::Value,
    dir: ParamSanitizeDirection,
) -> Result<(), EngineError> {
    match val {
        serde_json::Value::Null => Ok(()),
        serde_json::Value::String(raw) => match (dir, policy) {
            (ParamSanitizeDirection::ReadOnly, _) => policy.enforce_path_string_read(key, raw),
            (ParamSanitizeDirection::ByKey, super::ExternalPathPolicy::SplitRoots(roots)) => {
                super::validate_raw_path(raw, key)?;
                if is_write_param_key(key) {
                    let resolved = roots.resolve_write(raw)?;
                    *raw = resolved.to_string_lossy().into_owned();
                } else if is_read_param_key(key) {
                    let resolved = roots.resolve_read(raw)?;
                    *raw = resolved.to_string_lossy().into_owned();
                } else if let Some(resolved) = roots.validate_generic_param_key(raw)? {
                    *raw = resolved.to_string_lossy().into_owned();
                }
                Ok(())
            }
            (ParamSanitizeDirection::ByKey, _) => policy.enforce_path_string(key, raw),
        },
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

    #[test]
    fn sanitize_json_params_preserves_relative_generic_keys_and_enforces_write_probes() {
        let base = std::env::temp_dir().join(format!("cb-split-roots-sanitize-{}", std::process::id()));
        let read_dir = base.join("raw");
        let write_dir = base.join("out");
        let unpacked_write = write_dir.join("study.curvebook.d");
        let plain_write_dir = write_dir.join("plain");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&read_dir).unwrap();
        std::fs::create_dir_all(&plain_write_dir).unwrap();
        curvebook_format::save_project_unpacked_dir(&curvebook_doc::ProjectDocument::new("Probe").unwrap(), &unpacked_write).unwrap();

        let policy = ExternalPathPolicy::split_roots(std::slice::from_ref(&read_dir), std::slice::from_ref(&write_dir)).unwrap();

        // Generic relative `"path"` stays relative under SplitRoots rather than rewriting into read root.
        let mut generic_rel = json!({ "path": "figure.svg", "nested": [{ "dir": "sub" }] });
        policy.sanitize_json_params(&mut generic_rel).unwrap();
        assert_eq!(generic_rel["path"], json!("figure.svg"));
        assert_eq!(generic_rel["nested"][0]["dir"], json!("sub"));

        // Traversal on generic relative `"path"` still fails with PathEscape.
        let mut bad_rel = json!({ "path": "../escape.svg" });
        assert_eq!(policy.sanitize_json_params(&mut bad_rel).unwrap_err().code, ErrorCode::PathEscape);

        // Write-named key resolves strictly into write root and rejects read root.
        let mut good_write = json!({ "output_path": "out.svg" });
        policy.sanitize_json_params(&mut good_write).unwrap();
        assert!(std::path::Path::new(good_write["output_path"].as_str().unwrap()).starts_with(write_dir.canonicalize().unwrap()));
        let mut bad_write = json!({ "output_path": read_dir.join("nope.svg").to_string_lossy() });
        assert_eq!(policy.sanitize_json_params(&mut bad_write).unwrap_err().code, ErrorCode::PathEscape);

        // Write-scoped probes succeed on write-root dirs and fail on read-root dirs.
        assert!(policy.is_write_dir(&plain_write_dir.to_string_lossy()).unwrap());
        assert!(policy.is_unpacked_write_project_dir(&unpacked_write.to_string_lossy()).unwrap());
        assert!(policy.is_unpacked_write_project_path(&write_dir.join("new.curvebook.d").to_string_lossy()).unwrap());
        assert_eq!(policy.is_write_dir(&read_dir.to_string_lossy()).unwrap_err().code, ErrorCode::PathEscape);
        assert_eq!(policy.is_unpacked_write_project_path(&read_dir.join("bad.curvebook").to_string_lossy()).unwrap_err().code, ErrorCode::PathEscape);

        let _ = std::fs::remove_dir_all(&base);
    }
}
