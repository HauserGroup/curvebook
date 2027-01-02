//! Versioned atomic User Equation Library persisted under `CURVEBOOK_CONFIG_DIR`.
//!
//! Provides load/save/list/get/delete/validate operations for user-defined curve-fitting DSL
//! equations (supporting `[Constraints]`, `[Transforms]`, `[InitialValues]`, `<A>` dataset
//! selectors, implicit equations, and 1st-order ODEs), plus a `"Clone built-in equation"` helper
//! generating valid editable DSL templates for every built-in equation in `curvebook-fit`.
//!
//! All disk writes use [`curvebook_platform::fs::write_atomic`] so the store file
//! (`user_equations.json`) is crash-safe and never partially written.

use std::fmt::Write as _;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use curvebook_doc::ErrorCode;
use curvebook_fit::{CompiledDslModel, EquationCategory, ParametricModel, get_builtin_model};
use curvebook_platform::{AtomicWriteGuard, ConfinedDir, FileFingerprint, PlatformError};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{EngineError, ExternalPathPolicy};

/// Current on-disk JSON schema version for the user equation library store.
pub const USER_EQUATION_LIBRARY_SCHEMA_VERSION: u32 = 1;

/// Canonical filename inside `CURVEBOOK_CONFIG_DIR`.
pub const USER_EQUATION_LIBRARY_FILE_NAME: &str = "user_equations.json";

/// Maximum file size permitted when reading or writing `user_equations.json` (`4 MiB`).
pub const MAX_USER_EQUATION_LIBRARY_BYTES: usize = 4 * 1024 * 1024;

/// Maximum number of saved user equations permitted in one store.
pub const MAX_USER_EQUATIONS: usize = 512;

/// Maximum optimistic compare-and-swap retry attempts on concurrent `user_equations.json` updates (`CB-1701`).
const MAX_STORE_CAS_RETRIES: usize = 16;

/// Maximum length of a user equation identifier slug in bytes.
pub const MAX_USER_EQUATION_ID_LEN: usize = 96;

/// Maximum length of a user equation display name or category in bytes.
pub const MAX_USER_EQUATION_NAME_LEN: usize = 160;

/// Maximum length of a user equation description in bytes.
pub const MAX_USER_EQUATION_DESC_LEN: usize = 2_048;

/// Maximum length of a single user equation's custom DSL source in bytes (`64 KiB`).
pub const MAX_USER_EQUATION_DSL_BYTES: usize = 64 * 1024;

/// One persisted user-defined equation entry in [`UserEquationStoreFile`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserEquationEntry {
    /// Canonical normalized identifier slug (lowercase ASCII alphanumerics and underscores).
    pub id: String,
    /// Human-readable equation title.
    pub name: String,
    /// User-defined or built-in equation category label.
    #[serde(default = "default_user_category")]
    pub category: String,
    /// Optional notes or citation text for this equation.
    #[serde(default)]
    pub description: String,
    /// Custom DSL source compiled by [`CompiledDslModel::compile`] (may include `[InitialValues]`,
    /// `[Constraints]`, and `[Transforms]` sections).
    pub dsl_source: String,
    /// Canonical built-in equation ID when created via [`clone_builtin_equation_template`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cloned_from_builtin: Option<String>,
    /// Ordered fitted parameter names extracted from compiling `dsl_source`.
    #[serde(default)]
    pub param_names: Vec<String>,
    /// Parameter names declared as mandatory constants (`PARAM = ?`) in `[Constraints]`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mandatory_constants: Vec<String>,
    /// Number of relational inequality constraints extracted from `[Constraints]`.
    #[serde(default)]
    pub relational_constraints_count: usize,
    /// Number of derived scalar rules extracted from `[Transforms]`.
    #[serde(default)]
    pub transforms_count: usize,
}

fn default_user_category() -> String {
    String::from("User Equations")
}

/// Versioned on-disk JSON envelope stored in `user_equations.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserEquationStoreFile {
    /// Schema format version (`1`).
    pub schema_version: u32,
    /// Saved user equation definitions sorted deterministically by `id`.
    #[serde(default)]
    pub equations: Vec<UserEquationEntry>,
}

impl Default for UserEquationStoreFile {
    fn default() -> Self {
        Self { schema_version: USER_EQUATION_LIBRARY_SCHEMA_VERSION, equations: Vec::new() }
    }
}

/// Request payload for saving or updating a user equation in [`UserEquationLibrary`].
#[derive(Debug, Clone)]
pub struct SaveUserEquationRequest {
    pub id: String,
    pub name: String,
    pub category: Option<String>,
    pub description: Option<String>,
    pub dsl_source: String,
    pub cloned_from_builtin: Option<String>,
    pub overwrite: bool,
}

/// Validation summary returned by [`validate_user_equation_dsl`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidatedUserEquation {
    pub id: String,
    pub param_names: Vec<String>,
    pub mandatory_constants: Vec<String>,
    pub relational_constraints_count: usize,
    pub transforms_count: usize,
    pub warnings: Vec<String>,
}

/// Atomic file-backed store for user-defined curve-fitting DSL equations.
#[derive(Debug, Clone)]
pub struct UserEquationLibrary {
    config_dir: PathBuf,
    path_policy: ExternalPathPolicy,
    store_in_write_root: bool,
}

impl UserEquationLibrary {
    /// Construct a library store rooted at an explicit configuration directory.
    #[must_use]
    pub fn new(config_dir: impl Into<PathBuf>) -> Self {
        Self { config_dir: config_dir.into(), path_policy: ExternalPathPolicy::Unconstrained, store_in_write_root: false }
    }

    /// Attach an [`ExternalPathPolicy`] confining reads and writes of `user_equations.json`.
    #[must_use]
    pub fn with_path_policy(mut self, policy: ExternalPathPolicy) -> Self {
        self.path_policy = policy;
        self
    }

    /// Mark that the default library store lives inside the policy's write root under disjoint
    /// [`ExternalPathPolicy::SplitRoots`] so reads and writes share one canonical store (`CB-1359`).
    #[must_use]
    pub(crate) const fn with_store_in_write_root(mut self, store_in_write_root: bool) -> Self {
        self.store_in_write_root = store_in_write_root;
        self
    }

    /// Borrow the active [`ExternalPathPolicy`] governing this library store.
    #[must_use]
    pub const fn path_policy(&self) -> &ExternalPathPolicy {
        &self.path_policy
    }

    /// Resolve the default configuration directory from `CURVEBOOK_CONFIG_DIR` or OS standard paths.
    ///
    /// # Errors
    /// Returns [`EngineError`] with [`ErrorCode::IoError`] if no configuration directory can be
    /// determined from the environment.
    pub fn default_config_dir() -> Result<PathBuf, EngineError> {
        if let Some(raw) = std::env::var_os("CURVEBOOK_CONFIG_DIR")
            && !raw.is_empty()
        {
            return Ok(PathBuf::from(raw));
        }
        #[cfg(target_os = "macos")]
        {
            if let Some(home) = std::env::var_os("HOME").filter(|h| !h.is_empty()) {
                return Ok(PathBuf::from(home).join("Library").join("Application Support").join("CurveBook"));
            }
        }
        #[cfg(target_os = "windows")]
        {
            if let Some(appdata) = std::env::var_os("APPDATA").filter(|p| !p.is_empty()) {
                return Ok(PathBuf::from(appdata).join("CurveBook"));
            }
            if let Some(profile) = std::env::var_os("USERPROFILE").filter(|p| !p.is_empty()) {
                return Ok(PathBuf::from(profile).join("AppData").join("Roaming").join("CurveBook"));
            }
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME").filter(|p| !p.is_empty()) {
                return Ok(PathBuf::from(xdg).join("curvebook"));
            }
            if let Some(home) = std::env::var_os("HOME").filter(|h| !h.is_empty()) {
                return Ok(PathBuf::from(home).join(".config").join("curvebook"));
            }
        }
        Err(EngineError::with_code(ErrorCode::IoError, "cannot resolve CurveBook configuration directory (set `CURVEBOOK_CONFIG_DIR`)"))
    }

    /// Open the default user equation library under `CURVEBOOK_CONFIG_DIR` (or OS config dir).
    ///
    /// # Errors
    /// Returns [`EngineError`] if the configuration directory cannot be resolved.
    pub fn open_default() -> Result<Self, EngineError> {
        Ok(Self::new(Self::default_config_dir()?))
    }

    /// Configuration directory backing this library.
    #[must_use]
    pub fn config_dir(&self) -> &Path {
        &self.config_dir
    }

    /// Full path to `user_equations.json`.
    #[must_use]
    pub fn store_path(&self) -> PathBuf {
        self.config_dir.join(USER_EQUATION_LIBRARY_FILE_NAME)
    }

    /// Validate that `user_equations.json` complies with `self.path_policy` and is not a symlink.
    ///
    /// # Errors
    /// Returns [`EngineError`] with [`ErrorCode::PathEscape`] if external access is disallowed,
    /// `user_equations.json` is a symlink, or the resolved path escapes workdir confinement.
    pub fn validate_store_path(&self) -> Result<PathBuf, EngineError> {
        self.resolve_store_path()
    }

    pub(crate) fn validate_store_path_for_direction(&self, is_write: bool) -> Result<PathBuf, EngineError> {
        self.resolve_store_path_with_direction(Some(is_write || self.store_in_write_root))
    }

    fn resolve_store_path(&self) -> Result<PathBuf, EngineError> {
        self.resolve_store_path_with_direction(None)
    }

    fn resolve_store_path_with_direction(&self, is_write: Option<bool>) -> Result<PathBuf, EngineError> {
        let candidate = self.store_path();
        let raw = candidate.to_str().ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, "user equation library path must be valid UTF-8"))?;
        match &self.path_policy {
            ExternalPathPolicy::RejectExternal => Err(EngineError::with_code(
                ErrorCode::PathEscape,
                "external filesystem access to the user equation library is disabled by session path policy",
            )),
            ExternalPathPolicy::Workdir(guard) => {
                reject_symlink_store_file(&candidate)?;
                let resolved = guard.resolve(raw)?;
                reject_symlink_store_file(&resolved)?;
                Ok(resolved)
            }
            ExternalPathPolicy::SplitRoots(roots) => {
                reject_symlink_store_file(&candidate)?;
                let resolved = match is_write {
                    Some(true) => roots.resolve_write(raw)?,
                    Some(false) => roots.resolve_read(raw)?,
                    None => roots.resolve_read(raw).or_else(|_| roots.resolve_write(raw))?,
                };
                reject_symlink_store_file(&resolved)?;
                Ok(resolved)
            }
            ExternalPathPolicy::Unconstrained => {
                reject_symlink_store_file(&candidate)?;
                Ok(candidate)
            }
        }
    }

    /// Load the versioned store file from disk, returning an empty v1 store when absent.
    ///
    /// # Errors
    /// Returns [`EngineError`] on path-policy/symlink violation, I/O error, oversized file,
    /// invalid JSON, or unsupported version.
    pub fn load_store(&self) -> Result<UserEquationStoreFile, EngineError> {
        Ok(self.load_store_with_direction(false)?.0)
    }

    fn load_store_with_direction(&self, for_write_update: bool) -> Result<(UserEquationStoreFile, FileFingerprint), EngineError> {
        let use_write_root = for_write_update || self.store_in_write_root;
        let path = self.resolve_store_path_with_direction(Some(use_write_root))?;
        let raw = path.to_str().ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, "user equation library path must be valid UTF-8"))?;
        let guard_opt = if use_write_root { self.path_policy.guard_for_write(raw)? } else { self.path_policy.guard_for_read(raw)? };
        let bytes_opt = match guard_opt {
            Some(guard) => {
                let rel = guard.relative_path(raw)?;
                read_confined_store_bytes(guard.root_dir(), &rel, &path)?
            }
            None => {
                let (parent, file_name) = split_store_parent_and_name(&path)?;
                match open_ambient_store_parent(parent, false)? {
                    Some(confined) => read_confined_store_bytes(&confined, file_name, &path)?,
                    None => None,
                }
            }
        };
        let Some(bytes) = bytes_opt else {
            return Ok((UserEquationStoreFile::default(), FileFingerprint::absent_sentinel()));
        };
        let loaded_fp = FileFingerprint::from_bytes_without_metadata(&bytes);
        let mut store: UserEquationStoreFile = serde_json::from_slice(&bytes).map_err(|err| {
            EngineError::with_code(ErrorCode::BadInput, format!("corrupt user equation library `{}`: {err}", path.display()))
                .with_remediation("Repair or remove the corrupted `user_equations.json` store.")
        })?;
        if store.schema_version == 0 || store.schema_version > USER_EQUATION_LIBRARY_SCHEMA_VERSION {
            return Err(EngineError::with_code(
                ErrorCode::UnsupportedVersion,
                format!(
                    "unsupported user equation library schema version {} (max supported: {USER_EQUATION_LIBRARY_SCHEMA_VERSION})",
                    store.schema_version
                ),
            ));
        }
        store.equations.sort_by(|a, b| a.id.cmp(&b.id));
        Ok((store, loaded_fp))
    }

    /// Persist `store` atomically to `user_equations.json` only if the on-disk file still matches
    /// `expected_fp` (`CB-1701`). Returns `Ok(true)` if written, or `Ok(false)` on concurrent change.
    fn persist_store_if_unchanged(&self, store: &mut UserEquationStoreFile, expected_fp: FileFingerprint) -> Result<bool, EngineError> {
        store.schema_version = USER_EQUATION_LIBRARY_SCHEMA_VERSION;
        store.equations.sort_by(|a, b| a.id.cmp(&b.id));
        let bytes = serde_json::to_vec_pretty(store)
            .map_err(|err| EngineError::with_code(ErrorCode::InternalError, format!("failed serializing user equations: {err}")))?;
        if bytes.len() > MAX_USER_EQUATION_LIBRARY_BYTES {
            return Err(EngineError::with_code(
                ErrorCode::ResourceLimit,
                format!(
                    "user equation library serialized size ({} bytes) exceeds maximum limit ({MAX_USER_EQUATION_LIBRARY_BYTES} bytes)",
                    bytes.len()
                ),
            )
            .with_remediation("Remove unused user equations or shorten equation DSL/descriptions before saving."));
        }
        let write_guard = AtomicWriteGuard::default().with_expected_fingerprint(Some(expected_fp));
        let path = self.resolve_store_path_with_direction(Some(true))?;
        let raw = path.to_str().ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, "user equation library path must be valid UTF-8"))?;
        match self.path_policy.guard_for_write(raw)? {
            Some(guard) => {
                let rel = guard.relative_path(raw)?;
                write_confined_store_bytes(guard.root_dir(), &rel, &path, &bytes, &write_guard)
            }
            None => {
                let (parent, file_name) = split_store_parent_and_name(&path)?;
                let Some(confined) = open_ambient_store_parent(parent, true)? else {
                    return Err(EngineError::with_code(ErrorCode::IoError, format!("failed creating config dir `{}`", parent.display())));
                };
                write_confined_store_bytes(&confined, file_name, &path, &bytes, &write_guard)
            }
        }
    }

    /// List all saved user equations in deterministic `id` order.
    ///
    /// # Errors
    /// Returns [`EngineError`] if loading the store fails.
    pub fn list(&self) -> Result<Vec<UserEquationEntry>, EngineError> {
        Ok(self.load_store()?.equations)
    }

    /// Look up one saved user equation by canonical or normalized identifier.
    ///
    /// # Errors
    /// Returns [`EngineError`] if loading the store fails.
    pub fn get(&self, raw_id: &str) -> Result<Option<UserEquationEntry>, EngineError> {
        let norm = normalize_user_equation_id(raw_id);
        if norm.is_empty() {
            return Ok(None);
        }
        Ok(self.load_store()?.equations.into_iter().find(|e| e.id == norm))
    }

    /// Validate and atomically save (or update when `overwrite == true`) a user equation.
    ///
    /// # Errors
    /// Returns [`EngineError`] on invalid ID/name/DSL, collision with a built-in equation ID,
    /// duplicate user ID when `overwrite == false`, capacity limit exceeded, or I/O failure.
    pub fn save(&self, req: SaveUserEquationRequest) -> Result<UserEquationEntry, EngineError> {
        let id = validate_user_equation_id(&req.id)?;
        if get_builtin_model(&id).is_some() {
            return Err(EngineError::with_code(
                ErrorCode::Conflict,
                format!("user equation id `{id}` collides with a built-in equation; choose a distinct id (for example `{id}_custom`)"),
            )
            .with_details(json!({ "id": id })));
        }
        let name = validate_non_empty_text("name", &req.name, MAX_USER_EQUATION_NAME_LEN)?;
        let category = match req.category {
            Some(raw) if !raw.trim().is_empty() => Some(validate_non_empty_text("category", &raw, MAX_USER_EQUATION_NAME_LEN)?),
            _ => None,
        };
        let description = match req.description {
            Some(raw) => {
                let trimmed = raw.trim();
                if trimmed.len() > MAX_USER_EQUATION_DESC_LEN {
                    return Err(EngineError::with_code(
                        ErrorCode::BadInput,
                        format!("`description` exceeds maximum length ({MAX_USER_EQUATION_DESC_LEN} bytes)"),
                    ));
                }
                Some(trimmed.to_owned())
            }
            None => None,
        };

        let cloned_from_builtin = match req.cloned_from_builtin {
            Some(raw) => {
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    None
                } else if trimmed.len() > MAX_USER_EQUATION_ID_LEN {
                    return Err(EngineError::with_code(
                        ErrorCode::BadInput,
                        format!("`cloned_from_builtin` exceeds maximum length ({MAX_USER_EQUATION_ID_LEN} bytes)"),
                    ));
                } else {
                    Some(trimmed.to_owned())
                }
            }
            None => None,
        };

        let validated = validate_user_equation_dsl(&id, &req.dsl_source)?;
        let dsl_trimmed = req.dsl_source.trim().to_owned();
        for _ in 0..MAX_STORE_CAS_RETRIES {
            let (mut store, loaded_fp) = self.load_store_with_direction(true)?;
            // Overwriting keeps whatever the caller did not mention.
            let previous = store.equations.iter().find(|e| e.id == id).cloned();
            let entry = UserEquationEntry {
                id: id.clone(),
                name: name.clone(),
                category: category.clone().or_else(|| previous.as_ref().map(|p| p.category.clone())).unwrap_or_else(default_user_category),
                description: description.clone().or_else(|| previous.as_ref().map(|p| p.description.clone())).unwrap_or_default(),
                dsl_source: dsl_trimmed.clone(),
                cloned_from_builtin: cloned_from_builtin.clone().or_else(|| previous.and_then(|p| p.cloned_from_builtin)),
                param_names: validated.param_names.clone(),
                mandatory_constants: validated.mandatory_constants.clone(),
                relational_constraints_count: validated.relational_constraints_count,
                transforms_count: validated.transforms_count,
            };

            if let Some(slot) = store.equations.iter_mut().find(|e| e.id == id) {
                if !req.overwrite {
                    return Err(EngineError::with_code(
                        ErrorCode::AlreadyExists,
                        format!("user equation `{id}` already exists; pass `overwrite: true` to replace it"),
                    )
                    .with_remediation("Choose a unique `id` or pass `overwrite: true`.")
                    .with_details(json!({ "id": id })));
                }
                *slot = entry.clone();
            } else {
                if store.equations.len() >= MAX_USER_EQUATIONS {
                    return Err(EngineError::with_code(
                        ErrorCode::ResourceLimit,
                        format!("user equation library reached maximum capacity ({MAX_USER_EQUATIONS} equations)"),
                    ));
                }
                store.equations.push(entry.clone());
            }
            if self.persist_store_if_unchanged(&mut store, loaded_fp)? {
                return Ok(entry);
            }
        }
        Err(EngineError::with_code(ErrorCode::Conflict, format!("user equation library changed concurrently while saving `{id}`; please retry"))
            .with_retryable(true))
    }

    /// Atomically remove a saved user equation by ID. Returns `true` if an entry was removed.
    ///
    /// # Errors
    /// Returns [`EngineError`] on invalid ID or I/O failure.
    pub fn delete(&self, raw_id: &str) -> Result<bool, EngineError> {
        let id = validate_user_equation_id(raw_id)?;
        for _ in 0..MAX_STORE_CAS_RETRIES {
            let (mut store, loaded_fp) = self.load_store_with_direction(true)?;
            let before = store.equations.len();
            store.equations.retain(|e| e.id != id);
            let removed = store.equations.len() < before;
            if !removed {
                return Ok(false);
            }
            if self.persist_store_if_unchanged(&mut store, loaded_fp)? {
                return Ok(true);
            }
        }
        Err(EngineError::with_code(ErrorCode::Conflict, format!("user equation library changed concurrently while deleting `{id}`; please retry"))
            .with_retryable(true))
    }

    /// Clone any built-in equation into an editable DSL template and immediately persist it.
    ///
    /// # Errors
    /// Returns [`EngineError`] if the built-in ID does not exist, template compilation fails, or
    /// saving fails.
    pub fn clone_builtin_and_save(
        &self,
        builtin_id: &str,
        new_id: Option<&str>,
        new_name: Option<&str>,
        overwrite: bool,
    ) -> Result<UserEquationEntry, EngineError> {
        let template = clone_builtin_equation_template(builtin_id, new_id, new_name)?;
        self.save(SaveUserEquationRequest {
            id: template.id,
            name: template.name,
            category: Some(template.category),
            description: Some(template.description),
            dsl_source: template.dsl_source,
            cloned_from_builtin: template.cloned_from_builtin,
            overwrite,
        })
    }
}

fn split_store_parent_and_name(path: &Path) -> Result<(&Path, &Path), EngineError> {
    let file_name = path
        .file_name()
        .ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, format!("user equation library path `{}` has no file name", path.display())))?;
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
    Ok((parent, Path::new(file_name)))
}

fn open_ambient_store_parent(parent: &Path, create: bool) -> Result<Option<ConfinedDir>, EngineError> {
    let escape = || {
        EngineError::with_code(
            ErrorCode::PathEscape,
            format!("user equation library directory `{}` must be a non-symlink directory", parent.display()),
        )
    };
    match std::fs::symlink_metadata(parent) {
        Ok(meta) if meta.file_type().is_symlink() || !meta.file_type().is_dir() => Err(escape()),
        Ok(_) => Ok(Some(ConfinedDir::open_ambient(parent)?)),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(create.then(|| ConfinedDir::create_ambient_dir_all_and_open(parent)).transpose()?),
        Err(err) if err.kind() == ErrorKind::NotADirectory => Err(escape()),
        Err(err) => Err(EngineError::with_code(
            ErrorCode::IoError,
            format!("failed inspecting user equation library directory `{}`: {err}", parent.display()),
        )),
    }
}

fn reject_confined_symlink(dir: &ConfinedDir, rel: &Path, display_path: &Path) -> Result<(), EngineError> {
    if let Some(meta) = dir.symlink_metadata_if_exists(rel)?
        && meta.is_symlink
    {
        return Err(EngineError::with_code(
            ErrorCode::PathEscape,
            format!("user equation library store `{}` must not be a symbolic link", display_path.display()),
        ));
    }
    Ok(())
}

fn read_confined_store_bytes(dir: &ConfinedDir, rel: &Path, display_path: &Path) -> Result<Option<Vec<u8>>, EngineError> {
    reject_confined_symlink(dir, rel, display_path)?;
    Ok(dir.read_regular_file_bytes_if_exists(rel, MAX_USER_EQUATION_LIBRARY_BYTES)?)
}

fn write_confined_store_bytes(
    dir: &ConfinedDir,
    rel: &Path,
    display_path: &Path,
    bytes: &[u8],
    write_guard: &AtomicWriteGuard,
) -> Result<bool, EngineError> {
    reject_confined_symlink(dir, rel, display_path)?;
    match dir.write_atomic_guarded(rel, bytes, write_guard) {
        Ok(_) => Ok(true),
        Err(PlatformError::ModifiedExternally { .. }) => Ok(false),
        Err(err) => Err(EngineError::from(err)),
    }
}

fn reject_symlink_store_file(path: &Path) -> Result<(), EngineError> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => {
            Err(EngineError::with_code(ErrorCode::PathEscape, format!("refusing to follow symlinked user equation library `{}`", path.display()))
                .with_remediation("Replace the symlink with a regular `user_equations.json` file inside the allowed directory."))
        }
        Ok(_) => Ok(()),
        Err(err) if matches!(err.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => Ok(()),
        Err(err) => Err(EngineError::with_code(ErrorCode::IoError, format!("failed inspecting user equation library `{}`: {err}", path.display()))),
    }
}

/// Normalize a user equation ID into canonical lowercase snake_case.
#[must_use]
pub fn normalize_user_equation_id(raw: &str) -> String {
    raw.trim().to_ascii_lowercase().replace(['-', ' '], "_")
}

/// Validate a canonical user equation identifier slug.
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::BadInput`] if empty, oversized, or containing
/// disallowed characters.
pub fn validate_user_equation_id(raw: &str) -> Result<String, EngineError> {
    let norm = normalize_user_equation_id(raw);
    if norm.is_empty() {
        return Err(EngineError::with_code(ErrorCode::BadInput, "user equation `id` must not be empty"));
    }
    if norm.len() > MAX_USER_EQUATION_ID_LEN {
        return Err(EngineError::with_code(
            ErrorCode::BadInput,
            format!("user equation `id` exceeds maximum length ({MAX_USER_EQUATION_ID_LEN} bytes)"),
        ));
    }
    if !norm.bytes().next().is_some_and(|b| b.is_ascii_alphabetic())
        || !norm.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    {
        return Err(EngineError::with_code(
            ErrorCode::BadInput,
            format!("invalid user equation `id` `{raw}`: must start with an ASCII letter and contain only letters, digits, `_`, or `-`"),
        ));
    }
    Ok(norm)
}

fn validate_non_empty_text(field: &str, raw: &str, max_bytes: usize) -> Result<String, EngineError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(EngineError::with_code(ErrorCode::BadInput, format!("`{field}` must not be empty")));
    }
    if trimmed.len() > max_bytes {
        return Err(EngineError::with_code(ErrorCode::BadInput, format!("`{field}` exceeds maximum length ({max_bytes} bytes)")));
    }
    Ok(trimmed.to_owned())
}

/// Compile and validate a custom DSL source string (including `[InitialValues]`, `[Constraints]`,
/// and `[Transforms]` sections) via [`CompiledDslModel::compile`].
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::BadInput`] containing syntax/line/column diagnostics
/// if compilation fails.
pub fn validate_user_equation_dsl(id: &str, dsl_source: &str) -> Result<ValidatedUserEquation, EngineError> {
    let trimmed = dsl_source.trim();
    if trimmed.is_empty() {
        return Err(EngineError::with_code(ErrorCode::BadInput, "`dsl_source` must not be empty"));
    }
    if trimmed.len() > MAX_USER_EQUATION_DSL_BYTES {
        return Err(EngineError::with_code(
            ErrorCode::BadInput,
            format!("`dsl_source` exceeds maximum length ({MAX_USER_EQUATION_DSL_BYTES} bytes)"),
        ));
    }
    let compiled = CompiledDslModel::compile(id, trimmed).map_err(|err| {
        EngineError::with_code(ErrorCode::BadInput, format!("invalid custom equation DSL for `{id}`: {err}"))
            .with_remediation("Check equation syntax, `[Constraints]`, `[Transforms]`, and `[InitialValues]` sections.")
    })?;
    let transforms_count = count_dsl_transform_assignments(trimmed);
    let warnings = compiled.warnings().iter().map(|w| w.message.clone()).collect();
    Ok(ValidatedUserEquation {
        id: id.to_owned(),
        param_names: compiled.param_names().to_vec(),
        mandatory_constants: compiled.mandatory_constant_params().to_vec(),
        relational_constraints_count: compiled.default_relational_constraints().len(),
        transforms_count,
        warnings,
    })
}

/// Count valid assignment statements inside `[Transforms]` / `[Derived Scalars]` sections of a
/// DSL source string already validated by [`CompiledDslModel::compile`].
///
/// Matches `curvebook_fit::dsl` logical-line continuation (`\`), `#`/`;` comment stripping, and
/// section-header aliases without evaluating expressions at a probe point (avoiding undercounting
/// transforms like `1 / (KFast - KSlow)` or `ln(Top - Bottom)` that are non-finite at `[1.0; k]`).
fn count_dsl_transform_assignments(source: &str) -> usize {
    let mut logical_lines: Vec<String> = Vec::new();
    let mut pending: Option<String> = None;
    for raw_line in source.lines() {
        let trimmed_end = raw_line.trim_end();
        let is_cont = trimmed_end.strip_suffix('\\').filter(|prefix| !prefix.contains('#') && !prefix.contains(';'));
        if let Some(code_prefix) = is_cont {
            if let Some(ref mut buf) = pending {
                buf.push(' ');
                buf.push_str(code_prefix.trim());
            } else {
                pending = Some(code_prefix.trim_end().to_owned());
            }
        } else if let Some(mut buf) = pending.take() {
            buf.push(' ');
            buf.push_str(raw_line.trim_start());
            logical_lines.push(buf);
        } else {
            logical_lines.push(raw_line.to_owned());
        }
    }
    if let Some(buf) = pending.take() {
        logical_lines.push(buf);
    }

    let mut in_transforms = false;
    let mut count = 0_usize;
    for raw_line in &logical_lines {
        let trimmed = raw_line.trim();
        let without_comment = trimmed
            .split_once('#')
            .into_iter()
            .chain(trimmed.split_once(';'))
            .min_by_key(|(before, _)| before.len())
            .map_or(trimmed, |(before, _)| before.trim());
        if without_comment.is_empty() {
            continue;
        }
        if let Some(inner_raw) = without_comment.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            let norm: String =
                inner_raw.chars().filter(|c| !c.is_ascii_whitespace() && *c != '_' && *c != '-').flat_map(char::to_lowercase).collect();
            in_transforms = matches!(norm.as_str(), "transforms" | "transform" | "derived" | "derivedscalars");
            continue;
        }
        if in_transforms {
            count = count.saturating_add(1);
        }
    }
    count
}

/// Clone any built-in equation from `curvebook-fit` into a compilable, editable
/// [`UserEquationEntry`] template without modifying the disk store.
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::NotFound`] if `builtin_id` is unknown, or
/// [`ErrorCode::BadInput`] if `new_id` / `new_name` is invalid.
pub fn clone_builtin_equation_template(builtin_id: &str, new_id: Option<&str>, new_name: Option<&str>) -> Result<UserEquationEntry, EngineError> {
    let model = get_builtin_model(builtin_id).ok_or_else(|| {
        EngineError::with_code(ErrorCode::NotFound, format!("built-in equation `{builtin_id}` not found"))
            .with_remediation("Pass a canonical built-in equation ID from the equation library.")
    })?;
    let canonical = model.id().to_owned();
    let default_id = format!("{canonical}_custom");
    let id = validate_user_equation_id(new_id.unwrap_or(&default_id))?;
    if get_builtin_model(&id).is_some() {
        return Err(EngineError::with_code(
            ErrorCode::Conflict,
            format!("cloned equation id `{id}` collides with a built-in equation; choose a distinct id"),
        ));
    }
    let default_name = format!("{} (Custom)", model.name());
    let name = validate_non_empty_text("name", new_name.unwrap_or(&default_name), MAX_USER_EQUATION_NAME_LEN)?;
    let dsl_source = builtin_model_to_dsl_template(&*model);
    let validated = validate_user_equation_dsl(&id, &dsl_source)?;

    Ok(UserEquationEntry {
        id,
        name,
        category: equation_category_label(model.category()).to_owned(),
        description: format!("Editable custom DSL template cloned from built-in equation `{canonical}` ({}).", model.name()),
        dsl_source,
        cloned_from_builtin: Some(canonical),
        param_names: validated.param_names,
        mandatory_constants: validated.mandatory_constants,
        relational_constraints_count: validated.relational_constraints_count,
        transforms_count: validated.transforms_count,
    })
}

fn equation_category_label(cat: EquationCategory) -> &'static str {
    match cat {
        EquationCategory::DoseResponseStimulation => "Dose-Response - Stimulation",
        EquationCategory::DoseResponseInhibition => "Dose-Response - Inhibition",
        EquationCategory::ReceptorBinding => "Receptor Binding",
        EquationCategory::EnzymeKinetics => "Enzyme Kinetics",
        EquationCategory::Exponential => "Exponential",
        EquationCategory::Growth => "Growth",
        EquationCategory::Gaussian => "Gaussian",
        EquationCategory::Peak => "Peak",
        EquationCategory::SineWave => "Sine Wave",
        EquationCategory::StandardCurve => "Standard Curve",
        EquationCategory::Polynomial => "Polynomial",
        EquationCategory::Radiobiology => "Radiobiology",
        EquationCategory::NistBenchmark => "NIST Benchmark",
        EquationCategory::UserDefined => "User Equations",
    }
}

/// Generate a valid, editable DSL template matching a built-in [`ParametricModel`].
fn builtin_model_to_dsl_template(model: &dyn ParametricModel) -> String {
    let formula = curvebook_fit::builtin_equation_formula(model.id());
    let body = formula.as_ref().map_or_else(|| generic_fallback_dsl(model), |f| f.dsl_body.clone());
    let mut out = String::new();
    let _ = writeln!(out, "# Cloned from built-in equation: {} (`{}`)", model.name(), model.id());
    let _ = writeln!(out, "{body}");

    let bounds = model.default_bounds();
    let rels = model.default_relational_constraints();
    let mandatory = model.mandatory_constant_params();
    let mut constraint_lines: Vec<String> = Vec::new();
    for (pname, (lo, hi)) in model.param_names().iter().zip(bounds.iter()) {
        match (*lo, *hi) {
            (Some(l), Some(h)) if l.is_finite() && h.is_finite() => {
                constraint_lines.push(format!("{l} <= {pname} <= {h}"));
            }
            (Some(l), None) if l.is_finite() => {
                constraint_lines.push(format!("{pname} >= {l}"));
            }
            (None, Some(h)) if h.is_finite() => {
                constraint_lines.push(format!("{pname} <= {h}"));
            }
            _ => {}
        }
    }
    for rel in &rels {
        let op = match rel.op {
            curvebook_doc::RelationalConstraintOp::GreaterThan => ">",
            curvebook_doc::RelationalConstraintOp::GreaterOrEqual => ">=",
            curvebook_doc::RelationalConstraintOp::LessThan => "<",
            curvebook_doc::RelationalConstraintOp::LessOrEqual => "<=",
        };
        if rel.margin == 0.0 {
            constraint_lines.push(format!("{} {op} {}", rel.lhs_param, rel.rhs_param));
        } else {
            constraint_lines.push(format!("{} - {} {op} {}", rel.lhs_param, rel.rhs_param, rel.margin));
        }
    }
    for m in mandatory {
        constraint_lines.push(format!("{m} = ?"));
    }
    if !constraint_lines.is_empty() {
        let _ = writeln!(out, "\n[Constraints]");
        for line in constraint_lines {
            let _ = writeln!(out, "{line}");
        }
    }

    if let Some(transforms) = formula.and_then(|f| f.dsl_transforms) {
        let _ = writeln!(out, "\n[Transforms]\n{transforms}");
    }
    out.trim_end().to_owned()
}

fn generic_fallback_dsl(model: &dyn ParametricModel) -> String {
    let terms: Vec<String> = model.param_names().iter().enumerate().map(|(i, p)| if i == 0 { p.clone() } else { format!("{p} * X^{i}") }).collect();
    if terms.is_empty() { String::from("Y = X") } else { format!("Y = {}", terms.join(" + ")) }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use curvebook_fit::list_builtin_equations;

    use super::*;

    #[test]
    fn every_builtin_equation_clones_into_compilable_dsl_with_exact_parameters() {
        let builtins = list_builtin_equations();
        assert!(!builtins.is_empty());
        let mut errors = Vec::new();
        for eq in &builtins {
            match clone_builtin_equation_template(&eq.id, None, None) {
                Err(err) => errors.push(format!("{}: clone error: {err}", eq.id)),
                Ok(cloned) => match CompiledDslModel::compile(&cloned.id, &cloned.dsl_source) {
                    Err(err) => errors.push(format!("{}: compile error: {err}\n{}", eq.id, cloned.dsl_source)),
                    Ok(compiled) => {
                        let expected: BTreeSet<String> = eq.param_names.iter().cloned().collect();
                        let actual: BTreeSet<String> = compiled.param_names().iter().cloned().collect();
                        if actual != expected {
                            errors.push(format!("{}: expected {expected:?}, got {actual:?}", eq.id));
                        }
                    }
                },
            }
        }
        assert!(errors.is_empty(), "built-in clone mismatches:\n{}", errors.join("\n"));
    }

    #[test]
    fn one_phase_association_clone_uses_positive_span_and_halftime() {
        let cloned = clone_builtin_equation_template("one_phase_association", None, None).expect("clone one_phase_association");
        assert!(cloned.dsl_source.contains("HalfTime = ln(2) / K"), "missing HalfTime in:\n{}", cloned.dsl_source);
        assert!(cloned.dsl_source.contains("Span = Plateau - Y0"), "wrong Span sign in:\n{}", cloned.dsl_source);
        assert_eq!(cloned.transforms_count, 3);

        let decay = clone_builtin_equation_template("one_phase_decay", None, None).expect("clone one_phase_decay");
        assert!(decay.dsl_source.contains("HalfLife = ln(2) / K"));
        assert!(decay.dsl_source.contains("Span = Y0 - Plateau"));
        assert_eq!(decay.transforms_count, 3);
    }

    #[test]
    fn transforms_count_counts_all_valid_transforms_even_when_singular_at_unit_params() {
        let dsl = "\
Y = Bottom + (Top - Bottom) * (0.5 * exp(-KFast * X) + 0.5 * exp(-KSlow * X))
[Constraints]
KFast > KSlow
[Transforms]
# Comments and blank lines should not be counted
InvDiff = 1 / (KFast - KSlow)
LogSpan = ln(Top - Bottom)
Ratio = \\
    KFast / KSlow ; inline comment
";
        let validated = validate_user_equation_dsl("unit_singular_transforms", dsl).expect("valid DSL");
        assert_eq!(validated.transforms_count, 3);
        assert_eq!(validated.relational_constraints_count, 1);
    }

    #[test]
    fn save_rejects_oversized_fields_and_4mib_store_overflow_without_bricking_existing_store() {
        let dir = std::env::temp_dir().join(format!("curvebook-eqlib-de6-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        let lib = UserEquationLibrary::new(&dir);

        // Seed one valid equation on disk first.
        lib.save(SaveUserEquationRequest {
            id: String::from("seed_linear"),
            name: String::from("Seed Linear"),
            category: None,
            description: None,
            dsl_source: String::from("Y = A * X + B"),
            cloned_from_builtin: None,
            overwrite: true,
        })
        .expect("seed save");

        // 1. Oversized `cloned_from_builtin` is rejected cleanly before writing.
        let err_clone = lib
            .save(SaveUserEquationRequest {
                id: String::from("bad_clone"),
                name: String::from("Bad Clone"),
                category: None,
                description: None,
                dsl_source: String::from("Y = A * X + B"),
                cloned_from_builtin: Some("x".repeat(MAX_USER_EQUATION_ID_LEN + 1)),
                overwrite: false,
            })
            .expect_err("oversized cloned_from_builtin must fail");
        assert_eq!(err_clone.code, ErrorCode::BadInput);

        // 2. Oversized `dsl_source` is rejected cleanly before writing.
        let big_comment = format!("Y = A * X + B\n# {}", "c".repeat(MAX_USER_EQUATION_DSL_BYTES));
        let err_dsl = lib
            .save(SaveUserEquationRequest {
                id: String::from("bad_dsl"),
                name: String::from("Bad DSL"),
                category: None,
                description: None,
                dsl_source: big_comment,
                cloned_from_builtin: None,
                overwrite: false,
            })
            .expect_err("oversized dsl_source must fail");
        assert_eq!(err_dsl.code, ErrorCode::BadInput);

        // 3. Cumulative serialized store > MAX_USER_EQUATION_LIBRARY_BYTES fails BEFORE write_atomic.
        let mut store = lib.load_store().expect("load seed store");
        let pad_dsl = format!("Y = A * X + B\n# {}", "p".repeat(60_000));
        let proto = store.equations[0].clone();
        store.equations.clear();
        for idx in 0..75 {
            let mut e = proto.clone();
            e.id = format!("big_eq_{idx:03}");
            e.dsl_source = pad_dsl.clone();
            store.equations.push(e);
        }
        let err_cap =
            lib.persist_store_if_unchanged(&mut store, FileFingerprint::absent_sentinel()).expect_err("store > 4 MiB must fail before write");
        assert_eq!(err_cap.code, ErrorCode::ResourceLimit);

        // Original on-disk store remains readable and intact.
        let listed = lib.list().expect("existing store must stay loadable");
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, "seed_linear");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_store_file_is_rejected_for_read_and_write() {
        use std::os::unix::fs::symlink;

        let root = std::env::temp_dir().join(format!("curvebook-eqlib-de1-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let workdir = root.join("work");
        let outside = root.join("outside");
        std::fs::create_dir_all(&workdir).expect("mkdir work");
        std::fs::create_dir_all(&outside).expect("mkdir outside");

        let outside_existing = outside.join("secret.json");
        std::fs::write(&outside_existing, r#"{"schema_version":1,"equations":[]}"#).expect("write secret");
        symlink(&outside_existing, workdir.join(USER_EQUATION_LIBRARY_FILE_NAME)).expect("symlink existing");

        let policy = ExternalPathPolicy::workdir(&workdir).expect("workdir policy");
        let lib = UserEquationLibrary::new(&workdir).with_path_policy(policy.clone());

        assert_eq!(lib.list().expect_err("list must reject symlink").code, ErrorCode::PathEscape);
        assert_eq!(
            lib.save(SaveUserEquationRequest {
                id: String::from("esc_eq"),
                name: String::from("Escape"),
                category: None,
                description: None,
                dsl_source: String::from("Y = A * X + B"),
                cloned_from_builtin: None,
                overwrite: true,
            })
            .expect_err("save must reject symlink")
            .code,
            ErrorCode::PathEscape
        );
        assert_eq!(std::fs::read_to_string(&outside_existing).expect("read secret"), r#"{"schema_version":1,"equations":[]}"#);

        // Dangling symlink pointing outside workdir must also be refused without creating the outside file.
        std::fs::remove_file(workdir.join(USER_EQUATION_LIBRARY_FILE_NAME)).expect("rm old symlink");
        let outside_dangling = outside.join("never_create.json");
        symlink(&outside_dangling, workdir.join(USER_EQUATION_LIBRARY_FILE_NAME)).expect("symlink dangling");
        assert_eq!(lib.list().expect_err("list must reject dangling symlink").code, ErrorCode::PathEscape);
        assert_eq!(
            lib.save(SaveUserEquationRequest {
                id: String::from("esc_dangling"),
                name: String::from("Escape Dangling"),
                category: None,
                description: None,
                dsl_source: String::from("Y = A * X + B"),
                cloned_from_builtin: None,
                overwrite: true,
            })
            .expect_err("save must reject dangling symlink")
            .code,
            ErrorCode::PathEscape
        );
        assert!(!outside_dangling.exists(), "dangling symlink target must never be created");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn read_store_bytes_no_symlink_delegates_to_platform_o_nofollow() {
        use std::os::unix::fs::symlink;

        use curvebook_platform::fs::read_regular_file_bytes_no_symlink_if_exists;

        let root = std::env::temp_dir().join(format!("curvebook-eqlib-nofollow-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("mkdir root");
        let target = root.join("target.json");
        std::fs::write(&target, br#"{"schema_version":1,"equations":[]}"#).expect("write target");
        let link = root.join("link.json");
        symlink(&target, &link).expect("create symlink");

        let direct_bytes =
            read_regular_file_bytes_no_symlink_if_exists(&target, MAX_USER_EQUATION_LIBRARY_BYTES).expect("regular file read succeeds");
        assert!(direct_bytes.is_some());
        let err: EngineError =
            read_regular_file_bytes_no_symlink_if_exists(&link, MAX_USER_EQUATION_LIBRARY_BYTES).expect_err("O_NOFOLLOW must reject symlink").into();
        assert_eq!(err.code, ErrorCode::PathEscape);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn ambient_symlinked_store_file_and_parent_dir_are_rejected_without_clobbering_target() {
        use std::os::unix::fs::symlink;

        let root = std::env::temp_dir().join(format!("curvebook-eqlib-ambient-confined-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (real_dir, outside) = (root.join("real"), root.join("outside"));
        std::fs::create_dir_all(&real_dir).expect("mkdir real");
        std::fs::create_dir_all(&outside).expect("mkdir outside");

        let sentinel = r#"{"schema_version":1,"equations":[]}"#;
        let (outside_file, outside_store) = (outside.join("secret.json"), outside.join(USER_EQUATION_LIBRARY_FILE_NAME));
        std::fs::write(&outside_file, sentinel).expect("write outside secret");
        std::fs::write(&outside_store, sentinel).expect("write outside store");

        let assert_path_escape = |lib: &UserEquationLibrary, label: &str| {
            assert_eq!(lib.list().expect_err(&format!("list {label}")).code, ErrorCode::PathEscape);
            assert_eq!(
                lib.save(SaveUserEquationRequest {
                    id: String::from("amb_esc"),
                    name: String::from("Ambient Escape"),
                    category: None,
                    description: None,
                    dsl_source: String::from("Y = A * X + B"),
                    cloned_from_builtin: None,
                    overwrite: true,
                })
                .expect_err(&format!("save {label}"))
                .code,
                ErrorCode::PathEscape
            );
            let mut store = UserEquationStoreFile::default();
            assert_eq!(
                lib.persist_store_if_unchanged(&mut store, FileFingerprint::absent_sentinel()).expect_err(&format!("persist {label}")).code,
                ErrorCode::PathEscape
            );
        };

        // 1. Ambient symlinked store file inside real directory.
        symlink(&outside_file, real_dir.join(USER_EQUATION_LIBRARY_FILE_NAME)).expect("symlink file");
        assert_path_escape(&UserEquationLibrary::new(&real_dir), "symlinked file");
        assert_eq!(std::fs::read_to_string(&outside_file).expect("read outside secret"), sentinel);

        // 2. Ambient symlinked parent directory.
        let link_dir = root.join("link_dir");
        symlink(&outside, &link_dir).expect("symlink parent dir");
        assert_path_escape(&UserEquationLibrary::new(&link_dir), "symlinked parent");
        assert_eq!(std::fs::read_to_string(&outside_store).expect("read outside store"), sentinel);

        // 3. Ambient non-directory parent (regular file).
        let not_a_dir = root.join("not_a_dir");
        std::fs::write(&not_a_dir, "plain").expect("write regular file");
        assert_path_escape(&UserEquationLibrary::new(&not_a_dir), "non-dir parent");
        assert_eq!(std::fs::read_to_string(&not_a_dir).expect("read non-dir file"), "plain");

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn cloned_concentration_builtins_evaluate_at_zero_concentration() {
        use curvebook_fit::{CompiledDslModel, ParametricModel, get_builtin_model};

        let concentration_ids = [
            "agonist_vs_response_3pl",
            "agonist_vs_response_4pl",
            "agonist_vs_response_normalized",
            "agonist_vs_response_normalized_var",
            "agonist_vs_response_5pl",
            "biphasic_dose_response_conc",
            "agonist_vs_response_ecf",
            "operational_model_agonist_conc",
            "operational_model_depletion_conc",
            "inhibitor_vs_response_3pl",
            "inhibitor_vs_response_4pl",
            "inhibitor_vs_response_normalized",
            "inhibitor_vs_response_normalized_var",
        ];
        for id in concentration_ids {
            let entry = clone_builtin_equation_template(id, None, None).unwrap_or_else(|e| panic!("clone {id}: {e:?}"));
            let cloned = CompiledDslModel::compile(&entry.id, &entry.dsl_source).unwrap_or_else(|e| panic!("compile {id}: {e:?}"));
            let builtin = get_builtin_model(id).unwrap_or_else(|| panic!("missing builtin {id}"));
            let params: Vec<f64> = builtin
                .param_names()
                .iter()
                .map(|name| match name.as_str() {
                    "Bottom" => 5.0,
                    "Top" | "Emax" => 100.0,
                    "Basal" => 10.0,
                    "EC50" | "IC50" | "EC50_1" | "ECF" | "KA" | "KB" => 2.0,
                    "EC50_2" => 20.0,
                    "HillSlope" | "nH1" | "nH2" | "n" => 1.5,
                    "F" => 50.0,
                    "Frac" => 0.4,
                    "Tau" => 3.0,
                    _ => 1.0,
                })
                .collect();
            let y_builtin = builtin.eval(&[0.0], &params, 0).unwrap_or_else(|| panic!("{id} builtin eval(0)"));
            let y_cloned = cloned.eval(&[0.0], &params, 0).unwrap_or_else(|| panic!("{id} cloned eval(0) returned None"));
            assert!((y_cloned - y_builtin).abs() <= 1e-10 * y_builtin.abs().max(1.0), "{id} at X=0: cloned={y_cloned} vs builtin={y_builtin}");
        }
    }

    #[test]
    fn concurrent_saves_preserve_both_equations_via_cas_retry() {
        // CB-1701: concurrent saves to the same user_equations.json must reload & retry instead of
        // silently dropping one writer's equation.
        let dir = std::env::temp_dir().join(format!(
            "cb-eq-cas-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
        let mut handles = Vec::new();
        for idx in 0..2 {
            let dir_c = dir.clone();
            let b = std::sync::Arc::clone(&barrier);
            handles.push(std::thread::spawn(move || {
                let lib = UserEquationLibrary::new(dir_c);
                b.wait();
                for k in 0..4 {
                    lib.save(SaveUserEquationRequest {
                        id: format!("eq_t{idx}_{k}"),
                        name: format!("Eq T{idx} {k}"),
                        category: None,
                        description: None,
                        dsl_source: String::from("Y = A * X + B"),
                        cloned_from_builtin: None,
                        overwrite: true,
                    })
                    .unwrap();
                }
            }));
        }
        for h in handles {
            h.join().unwrap();
        }
        let listed = UserEquationLibrary::new(dir.clone()).list().unwrap();
        assert_eq!(listed.len(), 8, "all 8 concurrent equations must be preserved; got {:?}", listed.iter().map(|e| &e.id).collect::<Vec<_>>());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
