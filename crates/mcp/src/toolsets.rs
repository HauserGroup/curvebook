//! Progressive MCP toolset discovery (`list_toolsets`, `enable_toolset`), `Effects`-derived tool
//! annotations, and deterministic `[a-z0-9_]` per-command tool mapping over `curvebook_engine::cmd`.

use std::collections::{BTreeSet, HashMap};
use std::sync::OnceLock;

use curvebook_engine::cmd::{CommandGroup, CommandSpec, Effects, registry};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::tools::{McpServerState, ToolCallError, ToolCallResult, ToolDefinition};

/// MCP tool behavioral annotations derived directly from engine [`Effects`].
///
/// Matches engine [`Effects`] semantics cleanly:
/// - `readOnlyHint`: `false` whenever the tool can mutate the document, alter UI/toolset state
///   (`CHANGES_UI_STATE`), discard data, write the filesystem, or launch processes.
/// - `destructiveHint`: `true` whenever `MAY_DISCARD_DATA` or `WRITES_FILESYSTEM` is set, because
///   file-writing tools can overwrite existing targets on disk.
/// - `idempotentHint`: mirrors `Effects::IDEMPOTENT`.
/// - `openWorldHint`: `true` when touching external filesystem paths or launching subprocesses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolAnnotations {
    #[serde(rename = "readOnlyHint")]
    pub read_only_hint: bool,
    #[serde(rename = "destructiveHint")]
    pub destructive_hint: bool,
    #[serde(rename = "idempotentHint")]
    pub idempotent_hint: bool,
    #[serde(rename = "openWorldHint")]
    pub open_world_hint: bool,
}

impl ToolAnnotations {
    /// Derive canonical MCP tool annotations from engine [`Effects`] flags.
    ///
    /// Both `CHANGES_UI_STATE` (`readOnlyHint: false`) and `WRITES_FILESYSTEM`
    /// (`destructiveHint: true` for potential overwrites) are propagated automatically via
    /// [`Effects::read_only_hint`] and [`Effects::destructive_hint`].
    #[must_use]
    pub const fn from_effects(effects: Effects) -> Self {
        Self {
            read_only_hint: effects.read_only_hint(),
            destructive_hint: effects.destructive_hint(),
            idempotent_hint: effects.contains(Effects::IDEMPOTENT),
            open_world_hint: effects.intersects(Effects::READS_FILESYSTEM.with(Effects::WRITES_FILESYSTEM).with(Effects::LAUNCHES_PROCESS)),
        }
    }
}

/// Normalize a dotted/camelCase engine command ID (e.g. `sheet.createData`, `table.setXCells`)
/// deterministically into a collision-free MCP tool identifier matching `[a-z0-9_]+`.
#[must_use]
pub fn command_id_to_mcp_tool_name(command_id: &str) -> String {
    let chars: Vec<char> = command_id.chars().collect();
    let mut out = String::with_capacity(command_id.len() + 8);
    let mut prev_kind: Option<CharKind> = None;

    for (idx, &ch) in chars.iter().enumerate() {
        if matches!(ch, '.' | '-' | '_') || !ch.is_ascii_alphanumeric() {
            if !out.is_empty() && !out.ends_with('_') {
                out.push('_');
            }
            prev_kind = Some(CharKind::Separator);
            continue;
        }

        if ch.is_ascii_uppercase() {
            let next_is_lower = chars.get(idx + 1).is_some_and(char::is_ascii_lowercase);
            let needs_sep = !out.is_empty()
                && !out.ends_with('_')
                && (matches!(prev_kind, Some(CharKind::LowerOrDigit)) || (matches!(prev_kind, Some(CharKind::Upper)) && next_is_lower));
            if needs_sep {
                out.push('_');
            }
            out.push(ch.to_ascii_lowercase());
            prev_kind = Some(CharKind::Upper);
        } else {
            out.push(ch.to_ascii_lowercase());
            prev_kind = Some(CharKind::LowerOrDigit);
        }
    }

    while out.ends_with('_') {
        out.pop();
    }
    out
}

#[derive(Copy, Clone)]
enum CharKind {
    Separator,
    LowerOrDigit,
    Upper,
}

/// Parse a [`CommandGroup`] name case-insensitively (`project`, `edit`, `sheet`, etc.).
pub fn parse_command_group(raw: &str) -> Result<CommandGroup, ToolCallError> {
    let needle = raw.trim();
    CommandGroup::all()
        .iter()
        .copied()
        .find(|group| group.as_str().eq_ignore_ascii_case(needle))
        .ok_or_else(|| ToolCallError::InvalidParams(format!("unknown command group toolset '{raw}'")))
}

/// Compact an engine or tool JSON Schema for LLM token efficiency without changing validation semantics:
/// strips redundant nested `$schema` tags and collapses `anyOf: [<primitive>, {"type":"null"}]`
/// wrappers into `{"type": [<primitive>, "null"], ...}`.
#[must_use]
pub fn compact_json_schema(value: Value) -> Value {
    match value {
        Value::Object(mut obj) => {
            obj.remove("$schema");
            if let Some(any_of) = obj.get("anyOf").and_then(Value::as_array)
                && any_of.len() == 2
                && let Some(compacted) = collapse_nullable_any_of(any_of)
            {
                return compact_json_schema(Value::Object(compacted));
            }
            for val in obj.values_mut() {
                let taken = std::mem::replace(val, Value::Null);
                *val = compact_json_schema(taken);
            }
            Value::Object(obj)
        }
        Value::Array(items) => Value::Array(items.into_iter().map(compact_json_schema).collect()),
        other => other,
    }
}

fn collapse_nullable_any_of(items: &[Value]) -> Option<Map<String, Value>> {
    let first = items.first()?;
    let second = items.get(1)?;
    let inner = if is_null_type_only(second) {
        first.as_object()?
    } else if is_null_type_only(first) {
        second.as_object()?
    } else {
        return None;
    };
    if inner.contains_key("anyOf") || inner.contains_key("oneOf") || inner.contains_key("allOf") {
        return None;
    }
    let prim_type = inner.get("type")?.as_str()?;
    let mut merged = inner.clone();
    merged.remove("$schema");
    merged.insert(String::from("type"), json!([prim_type, "null"]));
    Some(merged)
}

fn is_null_type_only(val: &Value) -> bool {
    let Some(obj) = val.as_object() else {
        return false;
    };
    obj.get("type").and_then(Value::as_str) == Some("null") && obj.len() == 1
}

struct CommandToolEntry {
    spec: &'static CommandSpec,
    def: ToolDefinition,
}

struct CommandToolCache {
    entries: Vec<CommandToolEntry>,
    by_tool_name: HashMap<String, usize>,
    by_command_id: HashMap<&'static str, usize>,
}

fn command_tool_cache() -> &'static CommandToolCache {
    static CACHE: OnceLock<CommandToolCache> = OnceLock::new();
    CACHE.get_or_init(|| {
        let reg = registry();
        let mut entries = Vec::with_capacity(reg.len());
        let mut by_tool_name = HashMap::with_capacity(reg.len());
        let mut by_command_id = HashMap::with_capacity(reg.len());
        for spec in reg.specs() {
            let idx = entries.len();
            let def = build_command_tool_definition(spec);
            by_tool_name.insert(def.name.clone(), idx);
            by_command_id.insert(spec.id, idx);
            entries.push(CommandToolEntry { spec, def });
        }
        CommandToolCache { entries, by_tool_name, by_command_id }
    })
}

pub(crate) fn cached_gui_tools() -> &'static [ToolDefinition] {
    static GUI_TOOLS: OnceLock<Vec<ToolDefinition>> = OnceLock::new();
    GUI_TOOLS.get_or_init(crate::gui_tools::list_gui_tools).as_slice()
}

pub(crate) fn cached_command_tool_name(command_id: &str) -> Option<&'static str> {
    let cache = command_tool_cache();
    cache.by_command_id.get(command_id).and_then(|&idx| cache.entries.get(idx)).map(|e| e.def.name.as_str())
}

pub(crate) fn cached_command_input_schema(command_id: &str) -> Option<&'static Value> {
    let cache = command_tool_cache();
    cache.by_command_id.get(command_id).and_then(|&idx| cache.entries.get(idx)).map(|e| &e.def.input_schema)
}

pub(crate) fn append_enabled_command_tools(state: &McpServerState, out: &mut Vec<ToolDefinition>) {
    for entry in &command_tool_cache().entries {
        if state.is_toolset_enabled(entry.spec.group) {
            out.push(entry.def.clone());
        }
    }
}

const REPORT_INCLUDE_AUDIT_SUMMARY: &str =
    "Single-call Markdown summary of what ran, settings, sample sizes/exclusions, result tables, assumption checklist, and pre-flight audit notices";

fn build_command_tool_definition(spec: &'static CommandSpec) -> ToolDefinition {
    let mut description = if spec.summary.trim().is_empty() {
        format!("[{}] {}", spec.id, spec.label)
    } else {
        format!("[{}] {} — {}", spec.id, spec.label, spec.summary)
    };
    let mut input_schema = compact_json_schema((spec.input_schema)());
    if spec.id == "result.generateReport" {
        description = format!("[{}] {} — {REPORT_INCLUDE_AUDIT_SUMMARY} (pass `include_audit: true`).", spec.id, spec.label);
        if let Some(prop) = input_schema
            .get_mut("properties")
            .and_then(Value::as_object_mut)
            .and_then(|props| props.get_mut("include_audit"))
            .and_then(Value::as_object_mut)
        {
            prop.insert(String::from("description"), Value::String(format!("{REPORT_INCLUDE_AUDIT_SUMMARY} (default: false).")));
        }
    }
    ToolDefinition {
        name: command_id_to_mcp_tool_name(spec.id),
        title: Some(spec.label.to_owned()),
        description,
        input_schema,
        output_schema: None,
        annotations: ToolAnnotations::from_effects(spec.effects),
    }
}

/// Convert a static [`CommandSpec`] into a full per-command MCP [`ToolDefinition`].
#[must_use]
pub fn command_spec_to_tool_definition(spec: &'static CommandSpec) -> ToolDefinition {
    let cache = command_tool_cache();
    if let Some(&idx) = cache.by_command_id.get(spec.id)
        && let Some(entry) = cache.entries.get(idx)
    {
        return entry.def.clone();
    }
    build_command_tool_definition(spec)
}

/// Return all per-command [`ToolDefinition`] entries belonging to `group`.
#[must_use]
pub fn list_tools_for_group(group: CommandGroup) -> Vec<ToolDefinition> {
    command_tool_cache().entries.iter().filter(|entry| entry.spec.group == group).map(|entry| entry.def.clone()).collect()
}

/// Look up an engine [`CommandSpec`] by its normalized `[a-z0-9_]` MCP tool name in `O(1)`.
#[must_use]
pub fn find_command_spec_by_tool_name(tool_name: &str) -> Option<&'static CommandSpec> {
    let cache = command_tool_cache();
    cache.by_tool_name.get(tool_name).and_then(|&idx| cache.entries.get(idx)).map(|entry| entry.spec)
}

/// JSON Schema array of valid [`CommandGroup`] identifiers for tool definitions.
#[must_use]
pub fn group_enum_json() -> Value {
    let values: Vec<Value> = CommandGroup::all().iter().map(|g| Value::String(g.as_str().to_owned())).collect();
    Value::Array(values)
}

/// Build the structured response for the `list_toolsets` MCP tool.
pub fn handle_list_toolsets(state: &McpServerState, args: &Map<String, Value>) -> Result<ToolCallResult, ToolCallError> {
    crate::gui_tools::reject_unknown_args("list_toolsets", args, &["include_tools", "group", "detail"])?;
    let include_tools = crate::tools::optional_bool(args, "include_tools")?.unwrap_or(true);
    let group_filter = match crate::tools::optional_non_empty_str(args, "group")? {
        Some(raw) => Some(parse_command_group(&raw)?),
        None => None,
    };
    let detail = match crate::tools::optional_non_empty_str(args, "detail")? {
        Some(raw) => {
            let lower = raw.to_ascii_lowercase();
            match lower.as_str() {
                "compact" | "full" => lower,
                _ => {
                    return Err(ToolCallError::InvalidParams(format!("unsupported list_toolsets detail '{raw}'; expected 'compact' or 'full'")));
                }
            }
        }
        None => String::from("compact"),
    };
    let full_detail = detail == "full";
    if !include_tools && full_detail {
        return Err(ToolCallError::InvalidParams(String::from("`detail: \"full\"` applies only when `include_tools` is true")));
    }

    let reg = registry();
    let enabled = state.enabled_toolsets();
    let mut toolsets = Vec::with_capacity(CommandGroup::all().len());

    for &group in CommandGroup::all() {
        if group_filter.is_some_and(|target| group != target) {
            continue;
        }
        let specs = reg.specs_by_group(group);
        let command_count = specs.len();
        let mut group_obj = serde_json::Map::new();
        group_obj.insert(String::from("group"), Value::String(group.as_str().to_owned()));
        group_obj.insert(String::from("title"), Value::String(group.title().to_owned()));
        group_obj.insert(String::from("enabled"), Value::Bool(enabled.contains(&group)));
        group_obj.insert(String::from("command_count"), json!(command_count));
        if include_tools {
            let tools: Vec<Value> = specs
                .iter()
                .map(|spec| {
                    let tool_name = cached_command_tool_name(spec.id);
                    if full_detail {
                        json!({
                            "name": tool_name.map_or_else(|| command_id_to_mcp_tool_name(spec.id), str::to_owned),
                            "command_id": spec.id,
                            "label": spec.label,
                            "summary": spec.summary,
                            "annotations": ToolAnnotations::from_effects(spec.effects),
                        })
                    } else {
                        json!({
                            "name": tool_name.map_or_else(|| command_id_to_mcp_tool_name(spec.id), str::to_owned),
                            "command_id": spec.id,
                            "summary": spec.summary,
                        })
                    }
                })
                .collect();
            group_obj.insert(String::from("tools"), Value::Array(tools));
        }
        toolsets.push(Value::Object(group_obj));
    }

    let gui_list = cached_gui_tools();
    let mut gui_obj = serde_json::Map::new();
    gui_obj.insert(String::from("group"), Value::String(String::from("gui")));
    gui_obj.insert(String::from("title"), Value::String(String::from("GUI Automation")));
    gui_obj.insert(String::from("enabled"), Value::Bool(state.is_gui_toolset_enabled()));
    gui_obj.insert(String::from("tool_count"), json!(gui_list.len()));
    if include_tools && group_filter.is_none() {
        let gui_summaries: Vec<Value> = gui_list
            .iter()
            .map(|tool| {
                if full_detail {
                    json!({
                        "name": tool.name,
                        "description": tool.description,
                        "annotations": tool.annotations,
                    })
                } else {
                    json!({
                        "name": tool.name,
                        "annotations": tool.annotations,
                    })
                }
            })
            .collect();
        gui_obj.insert(String::from("tools"), Value::Array(gui_summaries));
    }

    let mut enabled_groups: Vec<&'static str> = enabled.iter().copied().map(CommandGroup::as_str).collect();
    if state.is_gui_toolset_enabled() {
        enabled_groups.push("gui");
    }
    ToolCallResult::ok_json(&json!({
        "toolsets": toolsets,
        "gui_toolset": Value::Object(gui_obj),
        "enabled_groups": enabled_groups,
        "total_engine_commands": reg.len(),
    }))
}

/// Handle the `enable_toolset` MCP tool, emitting `notifications/tools/list_changed` when enabled
/// groups change.
pub fn handle_enable_toolset(state: &mut McpServerState, args: &Map<String, Value>) -> Result<ToolCallResult, ToolCallError> {
    crate::gui_tools::reject_unknown_args("enable_toolset", args, &["group", "groups", "enabled"])?;
    let enable_flag = crate::tools::optional_bool(args, "enabled")?.unwrap_or(true);
    let requested = collect_requested_groups(args)?;

    let mut any_changed = false;
    let mut target_names = Vec::with_capacity(requested.groups.len() + usize::from(requested.include_gui));
    for group in requested.groups {
        if state.set_toolset_enabled(group, enable_flag) {
            any_changed = true;
        }
        target_names.push(group.as_str());
    }
    if requested.include_gui {
        if state.set_gui_toolset_enabled(enable_flag) {
            any_changed = true;
        }
        target_names.push("gui");
    }

    if any_changed {
        state.queue_tools_list_changed();
    }

    let mut enabled_groups: Vec<&'static str> = state.enabled_toolsets().iter().copied().map(CommandGroup::as_str).collect();
    if state.is_gui_toolset_enabled() {
        enabled_groups.push("gui");
    }
    ToolCallResult::ok_json(&json!({
        "changed": any_changed,
        "enabled": enable_flag,
        "requested_groups": target_names,
        "enabled_groups": enabled_groups,
    }))
}

struct RequestedToolsets {
    groups: Vec<CommandGroup>,
    include_gui: bool,
}

fn push_group_token(raw: &str, selected: &mut BTreeSet<CommandGroup>, include_gui: &mut bool) -> Result<(), ToolCallError> {
    let trimmed = raw.trim();
    if trimmed.eq_ignore_ascii_case("all") {
        for &group in CommandGroup::all() {
            selected.insert(group);
        }
    } else if trimmed.eq_ignore_ascii_case("gui") {
        *include_gui = true;
    } else {
        selected.insert(parse_command_group(trimmed)?);
    }
    Ok(())
}

fn collect_requested_groups(args: &Map<String, Value>) -> Result<RequestedToolsets, ToolCallError> {
    let mut selected = BTreeSet::new();
    let mut include_gui = false;

    if let Some(single) = crate::tools::optional_non_empty_str(args, "group")? {
        push_group_token(&single, &mut selected, &mut include_gui)?;
    }

    if let Some(raw_arr) = args.get("groups")
        && !raw_arr.is_null()
    {
        let arr = raw_arr.as_array().ok_or_else(|| ToolCallError::InvalidParams(String::from("parameter \"groups\" must be an array")))?;
        if arr.is_empty() {
            return Err(ToolCallError::InvalidParams(String::from("parameter \"groups\" must not be empty")));
        }
        for (idx, item) in arr.iter().enumerate() {
            let s = item.as_str().ok_or_else(|| ToolCallError::InvalidParams(format!("groups[{idx}] must be a string")))?;
            push_group_token(s, &mut selected, &mut include_gui)?;
        }
    }

    if selected.is_empty() && !include_gui {
        return Err(ToolCallError::InvalidParams(String::from("enable_toolset requires \"group\" or non-empty \"groups\"")));
    }

    Ok(RequestedToolsets { groups: selected.into_iter().collect(), include_gui })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_effects_maps_ui_state_and_filesystem_writes_to_worst_case_annotations() {
        let read_only = ToolAnnotations::from_effects(Effects::NONE.with(Effects::IDEMPOTENT));
        assert!(read_only.read_only_hint);
        assert!(!read_only.destructive_hint);
        assert!(read_only.idempotent_hint);
        assert!(!read_only.open_world_hint);

        let ui_only = ToolAnnotations::from_effects(Effects::CHANGES_UI_STATE.with(Effects::IDEMPOTENT));
        assert!(!ui_only.read_only_hint);
        assert!(!ui_only.destructive_hint);
        assert!(ui_only.idempotent_hint);
        assert!(!ui_only.open_world_hint);

        let fs_write = ToolAnnotations::from_effects(Effects::WRITES_FILESYSTEM.with(Effects::IDEMPOTENT));
        assert!(!fs_write.read_only_hint);
        assert!(fs_write.destructive_hint);
        assert!(fs_write.idempotent_hint);
        assert!(fs_write.open_world_hint);
    }

    #[test]
    fn list_toolsets_exposes_accurate_worst_case_gui_tool_annotations() {
        let state = McpServerState::new();
        let res = handle_list_toolsets(&state, &Map::new()).expect("list_toolsets");
        let text = match res.content.first() {
            Some(crate::tools::ContentBlock::Text { text }) => text,
            other => panic!("unexpected list_toolsets content: {other:?}"),
        };
        let parsed: Value = serde_json::from_str(text).expect("list_toolsets JSON");
        let gui_tools = parsed["gui_toolset"]["tools"].as_array().expect("gui tools array");
        assert_eq!(gui_tools.len(), 7);

        let by_name: std::collections::BTreeMap<&str, &Value> =
            gui_tools.iter().map(|entry| (entry["name"].as_str().expect("gui tool name"), &entry["annotations"])).collect();

        assert_eq!(by_name["ui_inspect"], &json!({ "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false }));
        assert_eq!(
            by_name["ui_screenshot"],
            &json!({ "readOnlyHint": false, "destructiveHint": true, "idempotentHint": true, "openWorldHint": true })
        );
        assert_eq!(
            by_name["ui_pointer_gesture"],
            &json!({ "readOnlyHint": false, "destructiveHint": true, "idempotentHint": false, "openWorldHint": true })
        );
        assert_eq!(
            by_name["ui_type_text"],
            &json!({ "readOnlyHint": false, "destructiveHint": true, "idempotentHint": false, "openWorldHint": true })
        );
        assert_eq!(
            by_name["ui_press_key"],
            &json!({ "readOnlyHint": false, "destructiveHint": true, "idempotentHint": false, "openWorldHint": true })
        );
        assert_eq!(
            by_name["ui_invoke_menu"],
            &json!({ "readOnlyHint": false, "destructiveHint": true, "idempotentHint": false, "openWorldHint": true })
        );
        assert_eq!(
            by_name["ui_switch_tab"],
            &json!({ "readOnlyHint": false, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false })
        );
    }
}
