//! CycloneDX SBOM and `.mcpb` bundle manifest validators.

use std::collections::BTreeMap;
use std::path::Path;

use crate::scan_util::read_non_symlink_regular_bytes;

use super::unpack::validate_safe_archive_member_path;
use super::{MAX_COMPLIANCE_TEXT_BYTES, SBOM_EXT};

pub(super) fn filename_sbom_version(asset_name: &str) -> Option<&str> {
    asset_name.strip_prefix("curvebook-").and_then(|r| r.strip_suffix(SBOM_EXT)).filter(|v| !v.trim().is_empty())
}

fn str_trim<'a>(m: &'a serde_json::Map<String, serde_json::Value>, k: &str) -> Option<&'a str> {
    m.get(k).and_then(serde_json::Value::as_str).map(str::trim).filter(|s| !s.is_empty())
}

pub(super) fn is_valid_cyclonedx_serial_number(s: &str) -> bool {
    let Some(uuid) = s.strip_prefix("urn:uuid:") else {
        return false;
    };
    let parts: Vec<&str> = uuid.split('-').collect();
    parts.len() == 5
        && parts.iter().map(|p| p.len()).eq([8, 4, 4, 4, 12])
        && parts.iter().all(|p| p.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f')))
}

pub(super) fn validate_cyclonedx_sbom_json(asset_name: &str, text: &str, expected_version: Option<&str>) -> Result<(), String> {
    let err = |msg: &str| format!("`{asset_name}`: {msg}");
    let val: serde_json::Value = serde_json::from_str(text).map_err(|e| err(&format!("invalid CycloneDX JSON: {e}")))?;
    let obj = val.as_object().ok_or_else(|| err("CycloneDX SBOM root must be a JSON object"))?;
    if obj.get("bomFormat").and_then(serde_json::Value::as_str) != Some("CycloneDX") {
        return Err(err("expected CycloneDX SBOM with `\"bomFormat\": \"CycloneDX\"`"));
    }
    if str_trim(obj, "specVersion").is_none() {
        return Err(err("CycloneDX SBOM is missing non-empty `specVersion`"));
    }
    if !str_trim(obj, "serialNumber").is_some_and(is_valid_cyclonedx_serial_number) {
        return Err(err("CycloneDX SBOM is missing valid `serialNumber` (`urn:uuid:...`) required by `actions/attest`"));
    }
    let components =
        obj.get("components").and_then(serde_json::Value::as_array).ok_or_else(|| err("CycloneDX SBOM is missing `components` array"))?;
    if components.is_empty() {
        return Err(err("CycloneDX SBOM has empty `components` array"));
    }
    // Map each component name to every declared version (`None` when missing/empty) so duplicates fail closed (`R0.36`).
    let mut comp_versions: BTreeMap<&str, Vec<Option<&str>>> = BTreeMap::new();
    for (idx, comp) in components.iter().enumerate() {
        let co = comp.as_object().ok_or_else(|| err(&format!("CycloneDX `components[{idx}]` must be a JSON object")))?;
        let name = str_trim(co, "name").ok_or_else(|| err(&format!("CycloneDX `components[{idx}]` is missing a non-empty string `name`")))?;
        comp_versions.entry(name).or_default().push(str_trim(co, "version"));
    }
    let meta_comp = obj
        .get("metadata")
        .and_then(|m| m.get("component"))
        .and_then(serde_json::Value::as_object)
        .ok_or_else(|| err("CycloneDX SBOM is missing `metadata.component` object"))?;
    let root_name = str_trim(meta_comp, "name").unwrap_or("");
    if root_name != "curvebook" {
        return Err(err(&format!("CycloneDX `metadata.component.name` must be `\"curvebook\"`, found `{root_name}`")));
    }
    let root_ver = str_trim(meta_comp, "version").ok_or_else(|| err("CycloneDX `metadata.component.version` is missing or empty"))?;
    semver::Version::parse(root_ver).map_err(|e| err(&format!("CycloneDX `metadata.component.version` `{root_ver}` is not valid SemVer: {e}")))?;
    if let Some(fv) = filename_sbom_version(asset_name).filter(|&v| v != root_ver) {
        return Err(err(&format!("CycloneDX `metadata.component.version` `{root_ver}` does not match SBOM filename version `{fv}`")));
    }
    if let Some(ev) = expected_version.map(str::trim).filter(|v| !v.is_empty() && *v != root_ver) {
        return Err(err(&format!("CycloneDX `metadata.component.version` `{root_ver}` does not match expected version `{ev}`")));
    }
    match comp_versions.get("curvebook-cli").map(Vec::as_slice).unwrap_or_default() {
        [] => Err(err("CycloneDX SBOM `components` is missing shipped binary component `curvebook-cli`")),
        [None] => Err(err("CycloneDX component `curvebook-cli` is missing a non-empty `version`")),
        [Some(ver)] if *ver != root_ver => {
            Err(err(&format!("CycloneDX component `curvebook-cli` version `{ver}` does not match root version `{root_ver}`")))
        }
        [Some(_)] => Ok(()),
        many => Err(err(&format!(
            "CycloneDX SBOM `components` lists shipped binary component `curvebook-cli` {} times; expected exactly one",
            many.len()
        ))),
    }
}

pub(super) fn validate_unpacked_mcpb(asset_name: &str, stage_dir: &Path, expected_version: Option<&str>) -> Result<(), String> {
    let label = format!("{asset_name}!manifest.json");
    let err = |msg: &str| format!("`{label}`: {msg}");
    let raw = read_non_symlink_regular_bytes(&stage_dir.join("manifest.json"), MAX_COMPLIANCE_TEXT_BYTES, &label)?;
    let text = String::from_utf8(raw).map_err(|_| format!("`{label}` is not valid UTF-8"))?;
    let val: serde_json::Value = serde_json::from_str(&text).map_err(|e| err(&format!("invalid JSON: {e}")))?;
    let obj = val.as_object().ok_or_else(|| err("root must be a JSON object"))?;
    if str_trim(obj, "manifest_version").is_none() {
        return Err(err("missing non-empty `manifest_version`"));
    }
    let name = str_trim(obj, "name").unwrap_or("");
    if name != "curvebook" {
        return Err(err(&format!("`name` must be `\"curvebook\"`, found `{name}`")));
    }
    let ver = str_trim(obj, "version").ok_or_else(|| err("missing non-empty `version`"))?;
    semver::Version::parse(ver).map_err(|e| err(&format!("`version` `{ver}` is not valid SemVer: {e}")))?;
    if let Some(ev) = expected_version.map(str::trim).filter(|v| !v.is_empty() && *v != ver) {
        return Err(err(&format!("`version` `{ver}` does not match expected version `{ev}`")));
    }
    let server = obj.get("server").and_then(serde_json::Value::as_object).ok_or_else(|| err("missing `server` object"))?;
    let server_type = str_trim(server, "type").unwrap_or("");
    if server_type != "binary" {
        return Err(err(&format!("`server.type` must be `\"binary\"`, found `{server_type}`")));
    }
    let entry_point = str_trim(server, "entry_point").ok_or_else(|| err("missing `server.entry_point`"))?;
    for (field, rel_raw) in [("server.entry_point", Some(entry_point)), ("icon", str_trim(obj, "icon"))] {
        if let Some(raw_rel) = rel_raw
            && !stage_dir.join(validate_safe_archive_member_path(asset_name, raw_rel)?).is_file()
        {
            return Err(format!("`{asset_name}`: `{field}` `{raw_rel}` not found in unpacked bundle"));
        }
    }
    Ok(())
}
