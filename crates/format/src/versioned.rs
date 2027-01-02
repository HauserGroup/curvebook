//! Shared versioned-file migration framework, preferences persistence, and batch schema validation.

use std::collections::BTreeMap;
use std::path::Path;

use curvebook_doc::param_spellings::{
    canonical_batch_command_key, canonical_batch_export_key, canonical_batch_input_key, canonical_command_param_alias,
};
use curvebook_platform::{AtomicWriteGuard, ConfinedDir};
use serde::{Deserialize, Serialize};

use crate::error::FormatError;
pub use curvebook_format_core::archive::{VersionStep, upgrade};

/// Current persisted version of user preferences files.
pub const CURRENT_PREFERENCES_VERSION: u32 = 1;

/// Maximum byte length permitted when reading a user preferences JSON file from disk.
pub const MAX_PREFERENCES_FILE_BYTES: usize = 4 * 1024 * 1024;

/// Expected `schema` identifier for v1 headless batch manifests.
pub const BATCH_SCHEMA_V1: &str = "curvebook.batch.v1";

const LEGACY_BATCH_SCHEMA_PREFIX: &str = "lumencraft.batch.v";

const PREFERENCES_MIGRATION_STEPS: &[VersionStep] = &[VersionStep { from_version: 0, apply: migrate_preferences_v0_to_v1 }];

const _: () = assert!(PREFERENCES_MIGRATION_STEPS.len() == CURRENT_PREFERENCES_VERSION as usize);

fn default_preferences_version() -> u32 {
    CURRENT_PREFERENCES_VERSION
}

fn is_zero_u32(v: &u32) -> bool {
    *v == 0
}

const fn default_external_handler_tip_at() -> Option<u32> {
    Some(2)
}

fn is_default_external_handler_tip_at(v: &Option<u32>) -> bool {
    *v == default_external_handler_tip_at()
}

fn deserialize_null_default_shortcuts<'de, D>(deserializer: D) -> Result<BTreeMap<String, String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Option::<BTreeMap<String, String>>::deserialize(deserializer)?.unwrap_or_default())
}

/// Persisted user preferences payload (`preferences.json`) with forward-safe schema versioning.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PreferencesFile {
    /// Monotonically increasing preferences format version.
    #[serde(default = "default_preferences_version")]
    pub version: u32,
    /// Preferred BCP-47 locale tag, if explicitly overridden.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locale: Option<String>,
    /// Preferred UI theme name, if explicitly overridden.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
    /// User-customized command shortcut bindings keyed by action identifier.
    #[serde(default, deserialize_with = "deserialize_null_default_shortcuts")]
    pub shortcuts: BTreeMap<String, String>,
    /// Number of `.prism`/`.pzfx` files opened in CurveBook (saturating).
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub external_scientific_open_count: u32,
    /// Open count at which the default-handler tip may next appear (`None` = permanently dismissed;
    /// default `Some(2)` so the tip triggers on the 2nd `.prism`/`.pzfx` open, not the 1st).
    #[serde(default = "default_external_handler_tip_at", skip_serializing_if = "is_default_external_handler_tip_at")]
    pub external_default_handler_tip_at_open: Option<u32>,
    /// Preserved forward-compatible extension properties not modeled in the typed fields above.
    #[serde(flatten, default)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

impl Default for PreferencesFile {
    fn default() -> Self {
        Self {
            version: CURRENT_PREFERENCES_VERSION,
            locale: None,
            theme: None,
            shortcuts: BTreeMap::new(),
            external_scientific_open_count: 0,
            external_default_handler_tip_at_open: default_external_handler_tip_at(),
            extra: serde_json::Map::new(),
        }
    }
}

fn migrate_preferences_v0_to_v1(value: &mut serde_json::Value) -> Result<(), FormatError> {
    let Some(obj) = value.as_object_mut() else {
        return Err(FormatError::Json(String::from("preferences root payload must be a JSON object")));
    };
    obj.insert(String::from("version"), serde_json::Value::from(CURRENT_PREFERENCES_VERSION));
    Ok(())
}

fn extract_preferences_version(obj: &serde_json::Map<String, serde_json::Value>) -> Result<u32, FormatError> {
    let Some(ver_val) = obj.get("version") else {
        return Ok(0);
    };
    let Some(ver_u64) = ver_val.as_u64() else {
        return Err(FormatError::Json(String::from("preferences `version` must be a non-negative integer")));
    };
    Ok(u32::try_from(ver_u64).unwrap_or(u32::MAX))
}

impl PreferencesFile {
    /// Validate or normalize preferences fields according to `mode`.
    pub fn validate_with_mode(&mut self, mode: curvebook_doc::ValidationMode, warnings: &mut Vec<String>) -> Result<(), FormatError> {
        if self.version > CURRENT_PREFERENCES_VERSION || self.version == 0 {
            return Err(FormatError::UnsupportedSchemaVersion { version: self.version, max_supported: CURRENT_PREFERENCES_VERSION });
        }
        if mode == curvebook_doc::ValidationMode::Normalize {
            if let Some(locale) = &self.locale
                && locale.trim().is_empty()
            {
                self.locale = None;
                warnings.push(String::from("cleared blank preferences `locale` override"));
            }
            if let Some(theme) = &self.theme
                && theme.trim().is_empty()
            {
                self.theme = None;
                warnings.push(String::from("cleared blank preferences `theme` override"));
            }
        }
        Ok(())
    }
}

/// Parse, migrate, and normalize a JSON string containing a [`PreferencesFile`], returning warnings.
pub fn parse_preferences_json_with_warnings(raw: &str) -> Result<(PreferencesFile, Vec<String>), FormatError> {
    if raw.len() > MAX_PREFERENCES_FILE_BYTES {
        return Err(FormatError::FileTooLarge {
            path: String::from("preferences.json"),
            actual_bytes: Some(raw.len() as u64),
            limit_bytes: MAX_PREFERENCES_FILE_BYTES,
        });
    }
    let value: serde_json::Value = serde_json::from_str(raw).map_err(|err| FormatError::json_context("preferences JSON", &err))?;
    let Some(obj) = value.as_object() else {
        return Err(FormatError::Json(String::from("preferences root payload must be a JSON object")));
    };
    let from_version = extract_preferences_version(obj)?;
    let upgraded = upgrade(value, from_version, 0, CURRENT_PREFERENCES_VERSION, PREFERENCES_MIGRATION_STEPS)?;
    let mut prefs: PreferencesFile = serde_json::from_value(upgraded).map_err(|err| FormatError::json_context("preferences JSON", &err))?;
    let mut warnings = Vec::new();
    prefs.validate_with_mode(curvebook_doc::ValidationMode::Normalize, &mut warnings)?;
    Ok((prefs, warnings))
}

/// Parse and migrate a JSON string containing a [`PreferencesFile`].
///
/// Unversioned objects (`"version"` omitted) are treated as v0 and migrated forward to v1.
/// Payloads declaring `version > CURRENT_PREFERENCES_VERSION` are rejected with
/// [`FormatError::UnsupportedSchemaVersion`].
pub fn parse_preferences_json(raw: &str) -> Result<PreferencesFile, FormatError> {
    parse_preferences_json_with_warnings(raw).map(|(prefs, _)| prefs)
}

/// Load and migrate a [`PreferencesFile`] strictly beneath an anchored [`ConfinedDir`].
///
/// Returns `Ok(None)` when `file_name` does not exist. Refuses symbolic links and non-regular
/// files with [`FormatError::Io`].
pub fn load_preferences_in_dir(dir: &ConfinedDir, file_name: &Path) -> Result<Option<PreferencesFile>, FormatError> {
    if let Some(meta) = dir.symlink_metadata_if_exists(file_name)?
        && (meta.is_symlink || !meta.is_file)
    {
        return Err(FormatError::Io(format!("refusing symlink or non-regular preferences file `{}`", dir.display_root().join(file_name).display())));
    }
    let Some(bytes) = dir.read_regular_file_bytes_if_exists(file_name, MAX_PREFERENCES_FILE_BYTES)? else {
        return Ok(None);
    };
    let raw = String::from_utf8(bytes)
        .map_err(|err| FormatError::Io(format!("decode UTF-8 preferences file `{}`: {err}", dir.display_root().join(file_name).display())))?;
    parse_preferences_json(&raw).map(Some)
}

fn ensure_existing_preferences_not_newer_in_dir(dir: &ConfinedDir, file_name: &Path) -> Result<(), FormatError> {
    if let Some(meta) = dir.symlink_metadata_if_exists(file_name)?
        && (meta.is_symlink || !meta.is_file)
    {
        return Err(FormatError::Io(format!("refusing symlink or non-regular preferences file `{}`", dir.display_root().join(file_name).display())));
    }
    let Some(bytes) = dir.read_regular_file_bytes_if_exists(file_name, MAX_PREFERENCES_FILE_BYTES)? else {
        return Ok(());
    };
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
        return Ok(());
    };
    let Some(obj) = value.as_object() else {
        return Ok(());
    };
    let existing_version = extract_preferences_version(obj)?;
    if existing_version > CURRENT_PREFERENCES_VERSION {
        return Err(FormatError::UnsupportedSchemaVersion { version: existing_version, max_supported: CURRENT_PREFERENCES_VERSION });
    }
    Ok(())
}

/// Atomically persist a [`PreferencesFile`] strictly beneath an anchored [`ConfinedDir`].
///
/// Refuses symlinks, non-regular targets, and overwriting an existing preferences file whose
/// `version` exceeds [`CURRENT_PREFERENCES_VERSION`].
pub fn save_preferences_in_dir(dir: &ConfinedDir, file_name: &Path, prefs: &PreferencesFile) -> Result<(), FormatError> {
    if prefs.version > CURRENT_PREFERENCES_VERSION {
        return Err(FormatError::UnsupportedSchemaVersion { version: prefs.version, max_supported: CURRENT_PREFERENCES_VERSION });
    }
    ensure_existing_preferences_not_newer_in_dir(dir, file_name)?;

    let mut normalized = prefs.clone();
    if normalized.version == 0 {
        normalized.version = CURRENT_PREFERENCES_VERSION;
    }
    let bytes = serde_json::to_vec_pretty(&normalized)?;
    dir.write_atomic_guarded(file_name, &bytes, &AtomicWriteGuard::default())?;
    Ok(())
}

fn split_preferences_parent_and_name(path: &Path) -> Result<(&Path, &Path), FormatError> {
    let file_name = path.file_name().ok_or_else(|| FormatError::Io(format!("preferences path `{}` has no file name", path.display())))?;
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
    Ok((parent, Path::new(file_name)))
}

/// Load and migrate a [`PreferencesFile`] from disk.
pub fn load_preferences_file(path: &Path) -> Result<PreferencesFile, FormatError> {
    let (parent, file_name) = split_preferences_parent_and_name(path)?;
    let dir = ConfinedDir::open_ambient(parent)?;
    load_preferences_in_dir(&dir, file_name)?.ok_or_else(|| FormatError::Io(format!("preferences file `{}` not found", path.display())))
}

/// Atomically persist a [`PreferencesFile`] to disk.
///
/// Refuses to overwrite an existing on-disk preferences file whose `version` exceeds
/// [`CURRENT_PREFERENCES_VERSION`], returning [`FormatError::UnsupportedSchemaVersion`].
pub fn save_preferences_file(path: &Path, prefs: &PreferencesFile) -> Result<(), FormatError> {
    if prefs.version > CURRENT_PREFERENCES_VERSION {
        return Err(FormatError::UnsupportedSchemaVersion { version: prefs.version, max_supported: CURRENT_PREFERENCES_VERSION });
    }
    let (parent, file_name) = split_preferences_parent_and_name(path)?;
    let dir = ConfinedDir::create_ambient_dir_all_and_open(parent)?;
    save_preferences_in_dir(&dir, file_name, prefs)
}

/// Validate that a batch manifest JSON object declares `"schema": "curvebook.batch.v1"`.
pub fn validate_batch_manifest_version(value: &serde_json::Value) -> Result<(), FormatError> {
    let Some(obj) = value.as_object() else {
        return Err(FormatError::Json(String::from("batch manifest root payload must be a JSON object")));
    };
    let Some(schema_val) = obj.get("schema") else {
        return Err(FormatError::UnsupportedFormat { reason: format!("missing required batch `schema` (expected `{BATCH_SCHEMA_V1}`)") });
    };
    let Some(schema_str) = schema_val.as_str() else {
        return Err(FormatError::UnsupportedFormat { reason: format!("batch `schema` must be string `{BATCH_SCHEMA_V1}`") });
    };
    if schema_str == BATCH_SCHEMA_V1 {
        return Ok(());
    }
    if schema_str.starts_with(LEGACY_BATCH_SCHEMA_PREFIX) {
        return Err(FormatError::UnsupportedFormat {
            reason: format!("legacy LumenCraft batch schema `{schema_str}` is not supported; expected `{BATCH_SCHEMA_V1}`"),
        });
    }
    if let Some(ver_suffix) = schema_str.strip_prefix("curvebook.batch.v")
        && !ver_suffix.is_empty()
        && ver_suffix.bytes().all(|b| b.is_ascii_digit())
        && (ver_suffix == "0" || !ver_suffix.starts_with('0'))
        && let Ok(version) = ver_suffix.parse::<u32>()
        && version != 1
    {
        return Err(FormatError::UnsupportedSchemaVersion { version, max_supported: 1 });
    }
    Err(FormatError::UnsupportedFormat { reason: format!("unsupported batch manifest schema `{schema_str}` (expected `{BATCH_SCHEMA_V1}`)") })
}

const JOURNAL_MIGRATION_STEPS: &[VersionStep] = &[VersionStep { from_version: 1, apply: migrate_journal_command_v1_to_v2 }];

fn extract_object_kind(obj: &serde_json::Map<String, serde_json::Value>) -> Option<&str> {
    obj.get("kind").and_then(serde_json::Value::as_str)
}

fn rename_key_if_present(obj: &mut serde_json::Map<String, serde_json::Value>, old_key: &str, canonical_key: &str) -> Option<(String, String)> {
    if old_key == canonical_key || !obj.contains_key(old_key) {
        return None;
    }
    let moved = obj.remove(old_key);
    if !obj.contains_key(canonical_key)
        && let Some(val) = moved
    {
        obj.insert(canonical_key.to_owned(), val);
    }
    Some((old_key.to_owned(), canonical_key.to_owned()))
}

fn rename_key_if_present_strict(
    obj: &mut serde_json::Map<String, serde_json::Value>,
    old_key: &str,
    canonical_key: &str,
) -> Result<Option<(String, String)>, FormatError> {
    if old_key == canonical_key || !obj.contains_key(old_key) {
        return Ok(None);
    }
    if obj.contains_key(canonical_key) {
        return Err(FormatError::Json(format!("conflicting duplicate fields `{old_key}` and `{canonical_key}` (provide only `{canonical_key}`)")));
    }
    if let Some(val) = obj.remove(old_key) {
        obj.insert(canonical_key.to_owned(), val);
    }
    Ok(Some((old_key.to_owned(), canonical_key.to_owned())))
}

fn normalize_command_params_recursive(
    command_id: &str,
    path: &mut Vec<String>,
    kind: Option<&str>,
    val: &mut serde_json::Value,
    hits: &mut Vec<(String, String)>,
    strict_conflicts: bool,
) -> Result<(), FormatError> {
    match val {
        serde_json::Value::Object(obj) => {
            let path_refs: Vec<&str> = path.iter().map(String::as_str).collect();
            // Upgrade any retired `"kind"` discriminant alias (e.g. `graph.addAnnotation`
            // `"type" -> "kind"`) before reading `local_kind`, so sibling kind-dependent aliases
            // (such as `"color" -> "stroke_color"` on `shape` annotations) resolve in one pass.
            let pre_keys: Vec<String> = obj.keys().cloned().collect();
            for key in pre_keys {
                if canonical_command_param_alias(command_id, &path_refs, kind, &key) == Some("kind") {
                    let pair =
                        if strict_conflicts { rename_key_if_present_strict(obj, &key, "kind")? } else { rename_key_if_present(obj, &key, "kind") };
                    if let Some(pair) = pair {
                        hits.push(pair);
                    }
                }
            }
            let local_kind = extract_object_kind(obj).map(str::to_owned);
            let eff_kind = local_kind.as_deref().or(kind);
            let keys: Vec<String> = obj.keys().cloned().collect();
            for key in keys {
                if let Some(canonical) = canonical_command_param_alias(command_id, &path_refs, eff_kind, &key) {
                    let pair = if strict_conflicts {
                        rename_key_if_present_strict(obj, &key, canonical)?
                    } else {
                        rename_key_if_present(obj, &key, canonical)
                    };
                    if let Some(pair) = pair {
                        hits.push(pair);
                    }
                }
            }
            let next_keys: Vec<String> = obj.keys().cloned().collect();
            for child_key in next_keys {
                if let Some(child_val) = obj.get_mut(&child_key) {
                    path.push(child_key);
                    normalize_command_params_recursive(command_id, path, eff_kind, child_val, hits, strict_conflicts)?;
                    path.pop();
                }
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                normalize_command_params_recursive(command_id, path, kind, item, hits, strict_conflicts)?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// Normalize deprecated parameter spellings in a command's `params` JSON object in place,
/// returning `(deprecated_key, canonical_key)` replacements applied.
pub fn normalize_command_params_in_place(command_id: &str, params: &mut serde_json::Value) -> Vec<(String, String)> {
    let mut hits = Vec::new();
    let mut path = Vec::new();
    let _ = normalize_command_params_recursive(command_id, &mut path, None, params, &mut hits, false);
    hits
}

fn normalize_command_params_strict(command_id: &str, params: &mut serde_json::Value) -> Result<Vec<(String, String)>, FormatError> {
    let mut hits = Vec::new();
    let mut path = Vec::new();
    normalize_command_params_recursive(command_id, &mut path, None, params, &mut hits, true)?;
    Ok(hits)
}

fn migrate_journal_command_v1_to_v2(command_json: &mut serde_json::Value) -> Result<(), FormatError> {
    let Some(obj) = command_json.as_object_mut() else {
        return Ok(());
    };
    // Only upgrade CurveBook command envelopes (`{ "command_id" | "id" | "command": "<area>.<cmd>", "params": ... }`);
    // arbitrary non-command payloads stored by recovery unit tests stay untouched.
    let cmd_str = obj
        .get("command_id")
        .or_else(|| obj.get("command"))
        .or_else(|| obj.get("id"))
        .and_then(serde_json::Value::as_str)
        .filter(|s| s.contains('.'))
        .map(str::to_owned);
    let Some(command_id) = cmd_str else {
        return Ok(());
    };
    if !obj.contains_key("command_id") {
        if obj.get("command").and_then(serde_json::Value::as_str).is_some() {
            let _ = rename_key_if_present(obj, "command", "command_id");
        } else if obj.get("id").and_then(serde_json::Value::as_str).is_some() {
            let _ = rename_key_if_present(obj, "id", "command_id");
        }
    }
    if let Some(params) = obj.get_mut("params") {
        let _ = normalize_command_params_in_place(&command_id, params);
    }
    Ok(())
}

/// Upgrade a CRC-verified `ops.journal` `command_json` payload from `from_version` to `to_version`.
pub(crate) fn upgrade_journal_command_json(value: serde_json::Value, from_version: u32, to_version: u32) -> Result<serde_json::Value, FormatError> {
    upgrade(value, from_version, 1, to_version, JOURNAL_MIGRATION_STEPS)
}

fn normalize_manifest_section(
    arr: Option<&mut serde_json::Value>,
    section_name: &str,
    resolver: fn(&str) -> Option<&'static str>,
    warnings: &mut Vec<String>,
) -> Result<(), FormatError> {
    let Some(items) = arr.and_then(serde_json::Value::as_array_mut) else {
        return Ok(());
    };
    for (idx, item) in items.iter_mut().enumerate() {
        let Some(obj) = item.as_object_mut() else {
            continue;
        };
        let keys: Vec<String> = obj.keys().cloned().collect();
        for key in keys {
            if let Some(canonical) = resolver(&key)
                && let Some((old, canon)) = rename_key_if_present_strict(obj, &key, canonical)
                    .map_err(|err| FormatError::Json(format!("batch manifest `{section_name}[{idx}]`: {err}")))?
            {
                warnings.push(format!("batch manifest `{section_name}[{idx}].{old}` is deprecated; use `{canon}` instead"));
            }
        }
    }
    Ok(())
}

/// Upgrade deprecated section keys and command parameter aliases inside a `curvebook.batch.v1`
/// manifest in place, returning human-readable deprecation notices for any upgraded fields.
pub fn normalize_batch_manifest_v1_with_warnings(manifest: &mut serde_json::Value) -> Result<Vec<String>, FormatError> {
    validate_batch_manifest_version(manifest)?;
    let Some(root) = manifest.as_object_mut() else {
        return Err(FormatError::Json(String::from("batch manifest root payload must be a JSON object")));
    };

    let mut warnings = Vec::new();
    normalize_manifest_section(root.get_mut("inputs"), "inputs", canonical_batch_input_key, &mut warnings)?;
    normalize_manifest_section(root.get_mut("exports"), "exports", canonical_batch_export_key, &mut warnings)?;
    normalize_manifest_section(root.get_mut("commands"), "commands", canonical_batch_command_key, &mut warnings)?;

    if let Some(commands) = root.get_mut("commands").and_then(serde_json::Value::as_array_mut) {
        for (idx, entry) in commands.iter_mut().enumerate() {
            let Some(obj) = entry.as_object_mut() else {
                continue;
            };
            let Some(cmd_id) = obj.get("cmd").and_then(serde_json::Value::as_str).map(str::to_owned) else {
                continue;
            };
            if let Some(params) = obj.get_mut("params") {
                for (old, canon) in normalize_command_params_strict(&cmd_id, params)
                    .map_err(|err| FormatError::Json(format!("batch manifest `commands[{idx}]` (`{cmd_id}`): {err}")))?
                {
                    warnings.push(format!("batch manifest `commands[{idx}]` (`{cmd_id}`) parameter `{old}` is deprecated; use `{canon}` instead"));
                }
            }
        }
    }

    Ok(warnings)
}

/// Upgrade deprecated section keys and command parameter aliases inside a `curvebook.batch.v1`
/// manifest in place without returning deprecation notices.
pub fn normalize_batch_manifest_v1(manifest: &mut serde_json::Value) -> Result<(), FormatError> {
    normalize_batch_manifest_v1_with_warnings(manifest).map(|_| ())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use curvebook_platform::ConfinedDir;
    use curvebook_testkit::harness::TempDirGuard;
    use serde_json::json;

    use super::{
        BATCH_SCHEMA_V1, CURRENT_PREFERENCES_VERSION, MAX_PREFERENCES_FILE_BYTES, PreferencesFile, load_preferences_file, load_preferences_in_dir,
        normalize_batch_manifest_v1_with_warnings, parse_preferences_json_with_warnings, save_preferences_file, save_preferences_in_dir,
    };
    use crate::FormatError;

    #[test]
    fn preferences_round_trip_external_default_handler_tip_state() {
        let legacy = super::parse_preferences_json(r#"{"version":1,"theme":"dark"}"#).expect("parse legacy prefs");
        assert_eq!(legacy.external_scientific_open_count, 0);
        assert_eq!(legacy.external_default_handler_tip_at_open, Some(2));
        let serialized_default = serde_json::to_string(&legacy).expect("serialize default");
        assert!(
            !serialized_default.contains("external_scientific_open_count") && !serialized_default.contains("external_default_handler_tip_at_open"),
            "default values must be omitted from JSON: {serialized_default}"
        );

        let mut snoozed = legacy;
        snoozed.external_scientific_open_count = 2;
        snoozed.external_default_handler_tip_at_open = Some(7);
        let serialized_snoozed = serde_json::to_string(&snoozed).expect("serialize snoozed");
        let rt_snoozed = super::parse_preferences_json(&serialized_snoozed).expect("round trip snoozed");
        assert_eq!(rt_snoozed.external_scientific_open_count, 2);
        assert_eq!(rt_snoozed.external_default_handler_tip_at_open, Some(7));

        let mut dismissed = snoozed;
        dismissed.external_default_handler_tip_at_open = None;
        let serialized_dismissed = serde_json::to_string(&dismissed).expect("serialize dismissed");
        assert!(serialized_dismissed.contains(r#""external_default_handler_tip_at_open":null"#), "got {serialized_dismissed}");
        let rt_dismissed = super::parse_preferences_json(&serialized_dismissed).expect("round trip dismissed");
        assert_eq!(rt_dismissed.external_default_handler_tip_at_open, None);
    }

    #[test]
    fn parse_preferences_json_enforces_max_file_bytes_guard() {
        let oversized = format!(r#"{{"version":1,"theme":"{}"}}"#, "a".repeat(MAX_PREFERENCES_FILE_BYTES));
        assert!(oversized.len() > MAX_PREFERENCES_FILE_BYTES);
        let err = parse_preferences_json_with_warnings(&oversized).unwrap_err();
        assert!(
            matches!(err, FormatError::FileTooLarge { limit_bytes, .. } if limit_bytes == MAX_PREFERENCES_FILE_BYTES),
            "expected FileTooLarge, got {err:?}"
        );
    }

    #[test]
    fn confined_preferences_roundtrip_missing_and_future_version_guard() -> Result<(), Box<dyn std::error::Error>> {
        let tmp = TempDirGuard::new("versioned-prefs-confined")?;
        let dir = ConfinedDir::open_ambient(tmp.path())?;
        let rel = Path::new("preferences.json");

        assert_eq!(load_preferences_in_dir(&dir, rel)?, None);

        let prefs = PreferencesFile { theme: Some(String::from("dark")), locale: Some(String::from("de")), ..PreferencesFile::default() };
        save_preferences_in_dir(&dir, rel, &prefs)?;
        let loaded = load_preferences_in_dir(&dir, rel)?.ok_or("expected saved preferences")?;
        assert_eq!(loaded.theme.as_deref(), Some("dark"));
        assert_eq!(loaded.locale.as_deref(), Some("de"));

        std::fs::write(tmp.path().join(rel), format!(r#"{{"version":{}}}"#, CURRENT_PREFERENCES_VERSION + 1))?;
        let err = save_preferences_in_dir(&dir, rel, &prefs).unwrap_err();
        assert!(matches!(err, FormatError::UnsupportedSchemaVersion { .. }), "expected UnsupportedSchemaVersion, got {err:?}");
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn confined_preferences_refuses_symlinks_without_clobbering_target() -> Result<(), Box<dyn std::error::Error>> {
        use std::os::unix::fs::symlink;

        let tmp = TempDirGuard::new("versioned-prefs-symlink")?;
        let outside = tmp.path().join("outside");
        let cfg = tmp.path().join("cfg");
        std::fs::create_dir_all(&outside)?;
        std::fs::create_dir_all(&cfg)?;
        let victim = outside.join("victim.json");
        std::fs::write(&victim, br#"{"version":1,"theme":"dark"}"#)?;
        let link = cfg.join("preferences.json");
        symlink(&victim, &link)?;

        let dir = ConfinedDir::open_ambient(&cfg)?;
        let rel = Path::new("preferences.json");
        assert!(load_preferences_in_dir(&dir, rel).is_err(), "load_preferences_in_dir must refuse symlink");
        assert!(save_preferences_in_dir(&dir, rel, &PreferencesFile::default()).is_err(), "save_preferences_in_dir must refuse symlink");
        assert!(load_preferences_file(&link).is_err(), "load_preferences_file must refuse symlink");
        assert!(save_preferences_file(&link, &PreferencesFile::default()).is_err(), "save_preferences_file must refuse symlink");
        assert_eq!(std::fs::read(&victim)?, br#"{"version":1,"theme":"dark"}"#);
        Ok(())
    }

    #[test]
    fn normalize_batch_manifest_refuses_duplicate_canonical_and_deprecated_aliases() {
        let mut dup_input = json!({
            "schema": BATCH_SCHEMA_V1,
            "inputs": [{ "csv": "a.csv", "sheet": "d1", "sheetId": "d2" }]
        });
        let err_in = normalize_batch_manifest_v1_with_warnings(&mut dup_input).unwrap_err();
        assert!(err_in.to_string().contains("conflicting duplicate"), "got {err_in}");

        let mut dup_cmd = json!({
            "schema": BATCH_SCHEMA_V1,
            "commands": [{ "cmd": "sheet.rename", "command": "sheet.rename", "params": { "sheet_id": "d1", "title": "T" } }]
        });
        let err_cmd = normalize_batch_manifest_v1_with_warnings(&mut dup_cmd).unwrap_err();
        assert!(err_cmd.to_string().contains("conflicting duplicate"), "got {err_cmd}");

        let mut dup_param = json!({
            "schema": BATCH_SCHEMA_V1,
            "commands": [{ "cmd": "sheet.rename", "params": { "sheet_id": "d1", "id": "d2", "title": "T" } }]
        });
        let err_param = normalize_batch_manifest_v1_with_warnings(&mut dup_param).unwrap_err();
        assert!(err_param.to_string().contains("conflicting duplicate"), "got {err_param}");
    }
}
