//! Parameter parsing, validation, and target-sheet resolution helpers for control commands.

use curvebook_doc::{ProjectDocument, SheetId};
use serde_json::Value;

use super::host_routing;

pub(crate) fn require_params_object_or_null(params: &Value, context: &str) -> Result<(), String> {
    if params.is_null() || params.is_object() { Ok(()) } else { Err(format!("{context} expects a JSON object `params`")) }
}

fn opt_field_entry<'a, 'b>(params: &'a Value, fields: &[&'b str]) -> Option<(&'b str, &'a Value)> {
    fields.iter().find_map(|&key| params.get(key).map(|val| (key, val)))
}

pub(crate) fn opt_bool_param(params: &Value, fields: &[&str]) -> Result<Option<bool>, String> {
    match opt_field_entry(params, fields) {
        None | Some((_, Value::Null)) => Ok(None),
        Some((_, Value::Bool(b))) => Ok(Some(*b)),
        Some((field, _)) => Err(format!("`{field}` must be a boolean")),
    }
}

pub(crate) fn opt_usize_param(params: &Value, fields: &[&str]) -> Result<Option<usize>, String> {
    match opt_field_entry(params, fields) {
        None | Some((_, Value::Null)) => Ok(None),
        Some((field, val)) => {
            let n = val.as_u64().ok_or_else(|| format!("`{field}` must be a non-negative integer"))?;
            usize::try_from(n).map(Some).map_err(|_| format!("`{field}` exceeds supported index range"))
        }
    }
}

pub(crate) fn opt_finite_f64_param(params: &Value, fields: &[&str]) -> Result<Option<f64>, String> {
    match opt_field_entry(params, fields) {
        None | Some((_, Value::Null)) => Ok(None),
        Some((field, val)) => {
            let n = val.as_f64().filter(|x| x.is_finite()).ok_or_else(|| format!("`{field}` must be a finite number"))?;
            Ok(Some(n))
        }
    }
}

pub(crate) fn opt_str_param<'a>(params: &'a Value, fields: &[&str]) -> Result<Option<&'a str>, String> {
    match opt_field_entry(params, fields) {
        None | Some((_, Value::Null)) => Ok(None),
        Some((field, val)) => val.as_str().map(Some).ok_or_else(|| format!("`{field}` must be a string")),
    }
}

pub(crate) fn opt_non_empty_str_param<'a>(params: &'a Value, fields: &[&str]) -> Result<Option<&'a str>, String> {
    match opt_str_param(params, fields)? {
        None => Ok(None),
        Some(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                let field = opt_field_entry(params, fields).map_or("param", |(name, _)| name);
                Err(format!("`{field}` must be a non-empty string"))
            } else {
                Ok(Some(trimmed))
            }
        }
    }
}

pub(crate) fn parse_selected_points_with_subcols(val: &Value, field: &str) -> Result<Vec<(usize, usize, Option<usize>)>, String> {
    let arr = val.as_array().ok_or_else(|| format!("`{field}` must be an array of `{{series_index, point_index}}` objects"))?;
    let mut pts = Vec::with_capacity(arr.len());
    for (idx, item) in arr.iter().enumerate() {
        let Some(obj) = item.as_object() else {
            return Err(format!("`{field}[{idx}]` must be an object with `series_index` and `point_index`"));
        };
        let s_u64 =
            obj.get("series_index").and_then(Value::as_u64).ok_or_else(|| format!("`{field}[{idx}].series_index` must be a non-negative integer"))?;
        let p_u64 =
            obj.get("point_index").and_then(Value::as_u64).ok_or_else(|| format!("`{field}[{idx}].point_index` must be a non-negative integer"))?;
        let s = usize::try_from(s_u64).map_err(|_| format!("`{field}[{idx}].series_index` exceeds usize"))?;
        let p = usize::try_from(p_u64).map_err(|_| format!("`{field}[{idx}].point_index` exceeds usize"))?;
        let subcol = match obj.get("subcol") {
            None | Some(Value::Null) => None,
            Some(v) => {
                let sc_u64 = v.as_u64().ok_or_else(|| format!("`{field}[{idx}].subcol` must be a non-negative integer or null"))?;
                Some(usize::try_from(sc_u64).map_err(|_| format!("`{field}[{idx}].subcol` exceeds usize"))?)
            }
        };
        pts.push((s, p, subcol));
    }
    Ok(pts)
}

pub(super) fn opt_u32_bounded_param(params: &Value, key: &str, min: u32, max: u32) -> Result<Option<u32>, String> {
    let Some(raw) = opt_usize_param(params, &[key])? else {
        return Ok(None);
    };
    let val = u32::try_from(raw).map_err(|_| format!("`{key}` exceeds u32 range"))?;
    if val < min || val > max {
        return Err(format!("`{key}` must be in {min}..={max} (got {val})"));
    }
    Ok(Some(val))
}

pub(super) fn opt_u16_bounded_param(params: &Value, key: &str, min: u16, max: u16) -> Result<Option<u16>, String> {
    let Some(raw) = opt_u32_bounded_param(params, key, u32::from(min), u32::from(max))? else {
        return Ok(None);
    };
    u16::try_from(raw).map(Some).map_err(|_| format!("`{key}` out of range"))
}

pub(super) fn resolve_target_sheet_matching(
    doc: &ProjectDocument,
    params: &Value,
    extra_keys: &[&str],
    kind_label: &str,
    validate_explicit: bool,
    matches_kind: impl Fn(&ProjectDocument, &SheetId) -> bool,
    first_fallback: impl Fn(&ProjectDocument) -> Option<SheetId>,
) -> Result<SheetId, String> {
    let explicit = if let Some(raw) = opt_non_empty_str_param(params, extra_keys)? {
        Some(SheetId::try_new(raw).map_err(|e| e.to_string())?)
    } else {
        resolve_sheet_id_param(params)?
    };
    if let Some(id) = explicit {
        if !validate_explicit || matches_kind(doc, &id) {
            return Ok(id);
        }
        return Err(format!("{kind_label} `{}` not found", id.as_str()));
    }
    if let Some(active) = doc.active_sheet_id.as_ref().filter(|id| matches_kind(doc, id)) {
        return Ok(active.clone());
    }
    first_fallback(doc).ok_or_else(|| format!("no {kind_label} available"))
}

pub(super) fn resolve_target_data_id(doc: &ProjectDocument, params: &Value) -> Result<SheetId, String> {
    resolve_target_sheet_matching(
        doc,
        params,
        &["source_sheet_id"],
        "data sheet",
        true,
        |d, id| d.data_sheet(id).is_some(),
        |d| d.data_sheets.first().map(|s| s.id.clone()),
    )
}

pub(super) fn resolve_target_graph_id(doc: &ProjectDocument, params: &Value) -> Result<SheetId, String> {
    resolve_target_sheet_matching(
        doc,
        params,
        &[],
        "graph sheet",
        true,
        |d, id| d.graph_sheet(id).is_some(),
        |d| d.graph_sheets.first().map(|g| g.id.clone()),
    )
}

pub(super) fn resolve_target_layout_id(doc: &ProjectDocument, params: &Value) -> Result<SheetId, String> {
    resolve_target_sheet_matching(
        doc,
        params,
        &[],
        "layout sheet",
        true,
        |d, id| d.layout_sheet(id).is_some(),
        |d| d.layout_sheets.first().map(|l| l.id.clone()),
    )
}

pub(super) fn resolve_target_result_sheet_id(doc: &ProjectDocument, params: &Value) -> Result<SheetId, String> {
    resolve_target_sheet_matching(
        doc,
        params,
        &["result_sheet_id"],
        "result sheet",
        true,
        |d, id| d.result_sheet(id).is_some(),
        |d| d.result_sheets.first().map(|r| r.id.clone()),
    )
}

pub(super) fn resolve_renderable_sheet_id(doc: &ProjectDocument, params: &Value) -> Result<SheetId, String> {
    resolve_target_sheet_matching(
        doc,
        params,
        &[],
        "graph or layout sheet",
        true,
        host_routing::is_renderable_sheet,
        host_routing::resolve_renderable_sheet_id,
    )
}

pub(crate) fn parse_bounded_u32(raw: Option<&Value>, default: u32, min: u32, max: u32, field: &str) -> Result<u32, String> {
    let Some(val) = raw.filter(|v| !v.is_null()) else {
        return Ok(default);
    };
    let Some(n) = val.as_u64() else {
        return Err(format!("`{field}` must be a positive integer"));
    };
    let parsed = u32::try_from(n).map_err(|_| format!("`{field}` exceeds supported u32 range"))?;
    if !(min..=max).contains(&parsed) {
        return Err(format!("`{field}` ({parsed}) must be within {min}..={max}"));
    }
    Ok(parsed)
}

pub(super) fn extract_command_id(params: &Value) -> Result<String, String> {
    if !params.is_object() {
        return Err(String::from("command descriptor must be a JSON object with 'command' or 'command_id'"));
    }
    opt_non_empty_str_param(params, &["command", "command_id"])?
        .map(ToOwned::to_owned)
        .ok_or_else(|| String::from("missing non-empty 'command' or 'command_id' field"))
}

pub(super) fn extract_nested_params(params: &Value) -> Value {
    params.as_object().map_or(Value::Null, host_routing::extract_nested_params_like_control_io)
}

pub(super) fn resolve_sheet_id_param(params: &Value) -> Result<Option<SheetId>, String> {
    let Some(val) = params.get("sheet_id").or_else(|| params.get("sheetId")).filter(|v| !v.is_null()) else {
        return Ok(None);
    };
    let Some(raw) = val.as_str().map(str::trim).filter(|s| !s.is_empty()) else {
        return Err(String::from("'sheet_id'/'sheetId' must be a non-empty string"));
    };
    SheetId::try_new(raw).map(Some).map_err(|err| err.to_string())
}
