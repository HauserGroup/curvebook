//! MCP tool catalog definitions and `command_list` discovery handler.

use std::sync::OnceLock;

use curvebook_engine::cmd::{Effects, registry};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::{McpServerState, ToolCallError, ToolCallResult, ToolDefinition, deserialize_args, live_control, trim_opt_non_empty};
use crate::toolsets::{self, ToolAnnotations, command_id_to_mcp_tool_name, group_enum_json, parse_command_group};
use crate::ui_catalog::UI_COMMANDS;

/// Return the default core MCP tool definitions (including progressive toolset discovery tools).
#[must_use]
pub fn list_tools() -> Vec<ToolDefinition> {
    static CORE_TOOLS: OnceLock<Vec<ToolDefinition>> = OnceLock::new();
    CORE_TOOLS.get_or_init(build_core_tools).clone()
}

fn build_core_tools() -> Vec<ToolDefinition> {
    let mut group_enum = vec![Value::String(String::from("all"))];
    if let Value::Array(items) = group_enum_json() {
        group_enum.extend(items);
    }
    group_enum.push(Value::String(String::from("gui")));

    let groups_item_enum = group_enum.clone();

    vec![
        ToolDefinition {
            name: String::from("create_project"),
            title: Some(String::from("Create or Reset Project")),
            description: String::from(concat!(
                "Create a new blank project, closing and discarding any active in-memory project and unsaved edits (pass `discard_unsaved: false` to refuse when the active project has unsaved changes). Use to start from scratch or close/reset the current session without loading a file; prefer `open_file` to load an existing project or external data file. Returns `{ created, title, file_path, dirty, total_sheet_count, discarded_unsaved }`. Docs: https://curvebook.org/manual/v",
                env!("CARGO_PKG_VERSION_MAJOR"),
                ".",
                env!("CARGO_PKG_VERSION_MINOR"),
                "/registry/mcp-tools.html#mcp-tool-create_project.",
            )),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "title": { "type": "string", "description": "Title for the new blank project (defaults to 'Untitled Project')." },
                    "discard_unsaved": { "type": "boolean", "description": "Allow replacing the active project when it has unsaved changes (default: true; pass false to fail with `conflict` instead of discarding unsaved edits)." }
                },
                "additionalProperties": false
            }),
            output_schema: Some(json!({
                "type": "object",
                "required": ["created", "title", "dirty", "total_sheet_count", "discarded_unsaved"],
                "properties": {
                    "created": { "type": "boolean" },
                    "title": { "type": "string" },
                    "file_path": { "type": ["string", "null"] },
                    "dirty": { "type": "boolean" },
                    "total_sheet_count": { "type": "integer" },
                    "discarded_unsaved": { "type": "boolean" },
                    "mode": { "type": "string" },
                    "control_port": { "type": "integer" }
                },
                "additionalProperties": true
            })),
            annotations: ToolAnnotations::from_effects(Effects::MUTATES_DOCUMENT.with(Effects::MAY_DISCARD_DATA)),
        },
        ToolDefinition {
            name: String::from("inspect_project"),
            title: Some(String::from("Inspect Project or Sheet")),
            description: String::from(concat!(
                "Read-only inspection of the active project or a single sheet; never mutates project or dirty state. Call without `sheet_id` first to discover sheet IDs and metadata, then pass `sheet_id` for sheet details or bounded cell/tab previews. Prefer over `sheet://`/`result://` resources for filtered overviews, bounded previews, or live-attach desktop snapshots. Docs: https://curvebook.org/manual/v",
                env!("CARGO_PKG_VERSION_MAJOR"),
                ".",
                env!("CARGO_PKG_VERSION_MINOR"),
                "/registry/mcp-tools.html#mcp-tool-inspect_project.",
            )),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "sheet_id": { "type": "string", "description": "Specific sheet ID to inspect (obtain from an overview call with `sheet_id` omitted); omit for a project overview." },
                    "include_cells": { "type": "boolean", "description": "Include CSV cell preview, ResultSheet tabs/checklist, or full graph/layout spec when `sheet_id` is set (valid only when `sheet_id` is provided; default: false)." },
                    "detail": { "type": "string", "enum": ["compact", "standard", "full"], "description": "Response verbosity: 'compact' omits large scalar arrays/specs, 'standard' (default) returns bounded summaries, 'full' includes full specs and null metadata." },
                    "sections": { "type": "array", "items": { "type": "string", "enum": ["data", "info", "analyses", "graphs", "layouts", "variables", "hooks"] }, "description": "Project overview sections to include (valid only when `sheet_id` is omitted; defaults to all sections)." },
                    "tab_id": { "type": "string", "description": "Filter a single ResultSheet inspection to one ResultTab ID (obtain from inspecting that ResultSheet with `include_cells: true`; implies `include_cells: true`)." },
                    "max_rows": { "type": "integer", "minimum": 1, "maximum": 100, "description": "Maximum CSV preview rows or ResultTab rows returned per single-sheet inspection (1..=100, default: 100)." },
                    "max_scalars": { "type": "integer", "minimum": 1, "maximum": 2048, "description": "Maximum scalar entries returned per ResultSheet (1..=2048, default: 2048)." }
                },
                "additionalProperties": false
            }),
            output_schema: Some(json!({
                "type": "object",
                "properties": {
                    "title": { "type": "string" },
                    "schema_version": { "type": "integer" },
                    "file_path": { "type": ["string", "null"] },
                    "dirty": { "type": "boolean" },
                    "total_sheet_count": { "type": "integer" },
                    "active_sheet_id": { "type": ["string", "null"] },
                    "section": { "type": "string", "enum": ["data", "info", "analyses", "graphs", "layouts"] },
                    "id": { "type": "string" },
                    "sheets": { "type": "object" },
                    "analyses": { "type": "array", "items": { "type": "object" } },
                    "graphs": { "type": "array", "items": { "type": "object" } },
                    "layouts": { "type": "array", "items": { "type": "object" } },
                    "variables": { "type": "object" },
                    "hooks": { "type": "array", "items": { "type": "object" } }
                },
                "additionalProperties": true
            })),
            annotations: ToolAnnotations::from_effects(Effects::NONE.with(Effects::IDEMPOTENT)),
        },
        ToolDefinition {
            name: String::from("audit_project"),
            title: Some(String::from("Pre-Flight Project Audit")),
            description: String::from(concat!(
                "Run read-only pre-flight statistical and data-hygiene audit checks across 14 rules (`AUDIT-01`..`AUDIT-07`, `AUDIT-09`..`AUDIT-15`) on the active project; never mutates project or dirty state. Reuses stored diagnostic checklists, DAG transform ancestry, analysis specs, and cell exclusion records, records uncomputed, stale, failed, or imported sheets as `partial` in `partial_sheets`, and returns `{ project_title, schema_version, audited_result_sheets, partial_sheets, findings, warning_count, info_count, rules_checked, summary }`. Docs: https://curvebook.org/manual/v",
                env!("CARGO_PKG_VERSION_MAJOR"),
                ".",
                env!("CARGO_PKG_VERSION_MINOR"),
                "/registry/mcp-tools.html#mcp-tool-audit_project.",
            )),
            input_schema: json!({
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }),
            output_schema: Some(json!({
                "type": "object",
                "required": [
                    "project_title",
                    "schema_version",
                    "audited_result_sheets",
                    "partial_sheets",
                    "findings",
                    "warning_count",
                    "info_count",
                    "rules_checked",
                    "summary"
                ],
                "properties": {
                    "project_title": { "type": "string" },
                    "schema_version": { "type": "integer" },
                    "audited_result_sheets": { "type": "integer" },
                    "partial_sheets": { "type": "array", "items": { "type": "object" } },
                    "findings": { "type": "array", "items": { "type": "object" } },
                    "warning_count": { "type": "integer" },
                    "info_count": { "type": "integer" },
                    "rules_checked": { "type": "array", "items": { "type": "string" } },
                    "summary": { "type": "string" }
                },
                "additionalProperties": true
            })),
            annotations: ToolAnnotations::from_effects(Effects::NONE.with(Effects::IDEMPOTENT)),
        },
        ToolDefinition {
            name: String::from("open_file"),
            title: Some(String::from("Open or Import File")),
            // Keep relative manual URL here because `xtask brands` rejects `.prism` + `https://` in one string.
            description: String::from(concat!(
                "Open a native project/template (`.curvebook`, `.curvebook.d`, `.cbtemplate`) or import external data (`.prism`, `.pzfx`, `.xlsx`, `.csv`, `.tsv`) into the session. Replaces the active project and discards unsaved in-memory edits by default (pass `append: true` to merge sheets and mark the project dirty, or `list_sheets: true` on `.xlsx` to inspect tabs read-only; use `create_project` to start a blank project instead). Prefer `run_command` (`table.importPlateMap` / `table.importTidyLong`) for plate or tidy-long reshaping; returns `{ opened, format, path, sheet_id/sheets, warnings }`. Docs: manual/v",
                env!("CARGO_PKG_VERSION_MAJOR"),
                ".",
                env!("CARGO_PKG_VERSION_MINOR"),
                "/registry/mcp-tools.html#mcp-tool-open_file.",
            )),
            input_schema: json!({
                "type": "object",
                "required": ["path"],
                "properties": {
                    "path": { "type": "string", "description": "Filesystem path to open or import (confined to `--workdir` when sandboxed)." },
                    "format": { "type": "string", "enum": ["curvebook", "curvebook.d", "cbtemplate", "prism", "pzfx", "xlsx", "csv", "tsv"], "description": "Optional format override; inferred from the file extension when omitted." },
                    "target_kind": { "type": "string", "enum": ["xy", "column", "grouped", "contingency", "survival", "parts_of_whole", "partsofwhole", "multiple_variables", "multiplevariables", "nested"], "description": "Target table archetype for CSV/TSV/XLSX imports (default: 'xy' for CSV/TSV, auto-inferred for XLSX)." },
                    "subcolumn_mode": { "type": "string", "description": "Subcolumn layout for imported tables: 'single' (default), 'replicates:<1..=512>', 'mean_sd', 'mean_sem', 'mean_sd_n', 'mean_sem_n', 'mean_cv_n', 'mean_low_high', 'upper_lower_limits', or 'median_iqr'." },
                    "delimiter": { "type": "string", "description": "Single-character delimiter override for CSV/TSV only (omit to auto-detect comma, tab, semicolon, and European decimal comma)." },
                    "sheet_id": { "type": "string", "description": "Sheet ID to assign for CSV/TSV imports only (defaults to a sanitized filename stem)." },
                    "title": { "type": "string", "description": "Title override for an imported CSV/TSV sheet (replace or append) or the newly created project when opening `.cbtemplate`, `.xlsx`, `.pzfx`, or `.prism` without `append`." },
                    "append": { "type": "boolean", "description": "Merge imported CSV, TSV, XLSX, CurveBook project/template (`.curvebook`, `.curvebook.d`, `.cbtemplate`), `.pzfx`, or `.prism` sheets into the active project instead of replacing it (default: false)." },
                    "sheets": { "type": "array", "items": { "type": "string" }, "description": "`.xlsx` worksheet names to import (discover via `list_sheets: true`; defaults to all visible sheets)." },
                    "sheet_indices": { "type": "array", "items": { "type": "integer", "minimum": 0 }, "description": "Zero-based `.xlsx` worksheet indices to import (discover via `list_sheets: true`)." },
                    "list_sheets": { "type": "boolean", "description": "When true on `.xlsx`, return workbook sheet names and indices without mutating session state (default: false)." },
                    "has_header": { "type": "boolean", "description": "Treat top row(s) of `.xlsx` sheets as column headers (default: true)." },
                    "header_rows": { "type": "integer", "minimum": 0, "maximum": 16, "description": "Number of header rows to combine per `.xlsx` sheet (0..=16; default: 1 when `has_header` is true, 0 otherwise)." },
                    "has_row_titles": { "type": "boolean", "description": "Treat the first column of each `.xlsx` sheet as row titles (default: false)." }
                },
                "additionalProperties": false
            }),
            output_schema: Some(json!({
                "type": "object",
                "required": ["opened", "format", "path"],
                "properties": {
                    "opened": { "type": "boolean" },
                    "format": { "type": "string" },
                    "path": { "type": "string" },
                    "title": { "type": "string" },
                    "total_sheet_count": { "type": "integer" },
                    "sheet_id": { "type": "string" },
                    "table_kind": { "type": "string" },
                    "rows": { "type": "integer" },
                    "columns": { "type": "integer" },
                    "sheet_count": { "type": "integer" },
                    "sheets": { "type": "array", "items": { "type": "object" } },
                    "merged": { "type": "boolean" },
                    "warnings": { "type": "array" }
                },
                "additionalProperties": true
            })),
            annotations: ToolAnnotations::from_effects(Effects::MUTATES_DOCUMENT.with(Effects::READS_FILESYSTEM).with(Effects::MAY_DISCARD_DATA)),
        },
        ToolDefinition {
            name: String::from("save_file"),
            title: Some(String::from("Save Native Project or Template")),
            // Keep relative manual URL here because `xtask brands` rejects `.prism` + `https://` in one string.
            description: String::from(concat!(
                "Atomically save the active project as a native `.curvebook` archive, `.curvebook.d` directory, or `.cbtemplate` template. Use `save_file` for persisting CurveBook projects and templates; use `export_file` for figures (SVG/PDF/EMF/PNG/TIFF/JPG), tabular/JSON sheet exports, or data-only `.pzfx`/`.prism` interchange files. Refuses read-only or externally modified files unless `overwrite: true`; omit `path` to save in place when the project already has a `file_path`. Native `.curvebook`/`.curvebook.d` saves update `file_path` and clear `dirty`, whereas `.cbtemplate` writes leave session state unchanged; returns `{ saved, format, path, schema_version, total_sheet_count }`. Docs: manual/v",
                env!("CARGO_PKG_VERSION_MAJOR"),
                ".",
                env!("CARGO_PKG_VERSION_MINOR"),
                "/registry/mcp-tools.html#mcp-tool-save_file.",
            )),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Destination path (confined to `--workdir` when sandboxed; atomically writes target and refuses read-only or externally modified files unless `overwrite: true`; defaults to the active project's current `file_path` when omitted)." },
                    "format": { "type": "string", "enum": ["curvebook", "curvebook.d", "cbtemplate"], "description": "Native output format override; inferred from `path` extension when omitted." },
                    "overwrite": { "type": "boolean", "description": "Overwrite the target file even if modified externally since last opened or saved (default: false)." }
                },
                "additionalProperties": false
            }),
            output_schema: Some(json!({
                "type": "object",
                "required": ["saved", "format", "path"],
                "properties": {
                    "saved": { "type": "boolean" },
                    "format": { "type": "string" },
                    "path": { "type": "string" },
                    "schema_version": { "type": "integer" },
                    "total_sheet_count": { "type": "integer" },
                    "bytes_written": { "type": "integer" },
                    "warnings": { "type": "array" }
                },
                "additionalProperties": true
            })),
            annotations: ToolAnnotations::from_effects(Effects::WRITES_FILESYSTEM.with(Effects::IDEMPOTENT)),
        },
        ToolDefinition {
            name: String::from("list_commands"),
            title: Some(String::from("List Engine and UI Commands")),
            description: String::from(concat!(
                "Read-only catalog search for headless engine commands and desktop UI commands (`\"ui\": true`) before calling `run_command` or `run_command_batch`; never mutates state. Filter by `group` or `filter` to keep results compact, then call with exact `command_id` to retrieve that command's compacted parameter JSON Schema. Returns `{ count, mode, live_attached, commands }` (`available: false` on UI commands in headless mode). Prefer `list_commands` + `run_command`/`run_command_batch` by default; use `list_toolsets` / `enable_toolset` only if you want direct per-command MCP tools exposed in `tools/list`. Docs: https://curvebook.org/manual/v",
                env!("CARGO_PKG_VERSION_MAJOR"),
                ".",
                env!("CARGO_PKG_VERSION_MINOR"),
                "/registry/mcp-tools.html#mcp-tool-list_commands.",
            )),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "filter": { "type": "string", "description": "Case-insensitive substring matched against `id`, `mcp_tool`, `label`, `menu_path`, and `summary`." },
                    "group": { "type": "string", "enum": group_enum_json(), "description": "Filter to one engine `CommandGroup` (excludes UI-only commands; combining with `ui_only: true` returns an empty list)." },
                    "command_id": { "type": "string", "description": "Exact command ID (e.g. `fit.run`) or `mcp_tool` name (e.g. `fit_run`) to inspect with its parameter schema." },
                    "include_schemas": { "type": "boolean", "description": "Include compacted parameter JSON Schemas (default: false for list queries, true when `command_id` or `detail: 'full'` is set)." },
                    "detail": { "type": "string", "enum": ["compact", "full"], "description": "'compact' (default) returns compact entries; 'full' adds schemas, effects, menu paths, shortcuts, and headless reachability." },
                    "include_ui": { "type": "boolean", "description": "Include UI-only desktop commands from `ui_catalog` (default: true; ignored when `group` is set)." },
                    "ui_only": { "type": "boolean", "description": "Return only UI-only desktop commands (default: false)." }
                },
                "additionalProperties": false
            }),
            output_schema: Some(json!({
                "type": "object",
                "required": ["count", "live_attached", "mode", "commands"],
                "properties": {
                    "count": { "type": "integer" },
                    "live_attached": { "type": "boolean" },
                    "mode": { "type": "string", "enum": ["headless", "live_attach"] },
                    "commands": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "required": ["id", "label", "summary", "ui", "available"],
                            "properties": {
                                "id": { "type": "string" },
                                "label": { "type": "string" },
                                "group": { "type": "string" },
                                "summary": { "type": "string" },
                                "mcp_tool": { "type": "string" },
                                "ui": { "type": "boolean" },
                                "available": { "type": "boolean" },
                                "input_schema": { "type": "object" }
                            },
                            "additionalProperties": true
                        }
                    }
                },
                "additionalProperties": false
            })),
            annotations: ToolAnnotations::from_effects(Effects::NONE.with(Effects::IDEMPOTENT)),
        },
        ToolDefinition {
            name: String::from("run_command"),
            title: Some(String::from("Run Engine or UI Command")),
            description: String::from(concat!(
                "Execute one engine command (or live UI command when attached via `--control`) without enabling a full toolset. Call `list_commands(command_id=..., include_schemas=true)` first to verify exact parameter keys; prefer `run_command_batch` for multi-step mutations or atomic rollback, `save_file` for native project persistence, and `export_file` for figures, tables, or interchange exports. Reserve `run_command` for in-memory document creation, editing, analysis, fitting, and graph styling (side effects depend on `command_id`); returns `{ command_id, mutated, dirty, payload, warnings }` or structured `isError: true` with error code and hint. Docs: https://curvebook.org/manual/v",
                env!("CARGO_PKG_VERSION_MAJOR"),
                ".",
                env!("CARGO_PKG_VERSION_MINOR"),
                "/registry/mcp-tools.html#mcp-tool-run_command.",
            )),
            input_schema: json!({
                "type": "object",
                "required": ["command_id"],
                "properties": {
                    "command_id": { "type": "string", "description": "Catalog command ID obtained from `list_commands` (e.g. `sheet.createData`, `stats.run`, `fit.run`, `graph.setAxes`; UI-only IDs require live desktop attach)." },
                    "params": { "type": "object", "description": "JSON parameter object matching the command's schema from `list_commands(command_id=...)` (default: `{}`; unknown keys are rejected)." }
                },
                "additionalProperties": false
            }),
            output_schema: Some(json!({
                "type": "object",
                "required": ["command_id"],
                "properties": {
                    "command_id": { "type": "string" },
                    "mutated": { "type": "boolean" },
                    "message": { "type": "string" },
                    "payload": {},
                    "dirty": { "type": "boolean" },
                    "warnings": { "type": "array", "items": { "type": "string" } }
                },
                "additionalProperties": true
            })),
            annotations: ToolAnnotations::from_effects(
                Effects::MUTATES_DOCUMENT
                    .with(Effects::CHANGES_UI_STATE)
                    .with(Effects::MAY_DISCARD_DATA)
                    .with(Effects::READS_FILESYSTEM)
                    .with(Effects::WRITES_FILESYSTEM)
                    .with(Effects::LAUNCHES_PROCESS),
            ),
        },
        ToolDefinition {
            name: String::from("run_command_batch"),
            title: Some(String::from("Run Command Batch")),
            description: String::from(concat!(
                "Execute up to 1,000 `{ command_id, params? }` steps sequentially in one round-trip. Prefer over `run_command` for multi-step in-memory workflows (creating tables, populating cells, running analyses, styling graphs); prefer `save_file` / `export_file` for file outputs. Steps run in order and halt on the first failure: `atomic: false` (default) keeps earlier mutations; `atomic: true` rolls back in-memory session mutations on failure, while prior disk writes cannot be unlinked and report `filesystem_side_effects_persisted: true` with `rolled_back: false`. Returns `{ atomic, count, results }`. Docs: https://curvebook.org/manual/v",
                env!("CARGO_PKG_VERSION_MAJOR"),
                ".",
                env!("CARGO_PKG_VERSION_MINOR"),
                "/registry/mcp-tools.html#mcp-tool-run_command_batch.",
            )),
            input_schema: json!({
                "type": "object",
                "required": ["commands"],
                "properties": {
                    "commands": {
                        "type": "array",
                        "maxItems": 1000,
                        "description": "Ordered command steps executed sequentially (maximum 1,000 items).",
                        "items": {
                            "type": "object",
                            "required": ["command_id"],
                            "properties": {
                                "command_id": { "type": "string", "description": "Catalog command ID obtained from `list_commands`." },
                                "params": { "type": "object", "description": "JSON parameter object matching `list_commands(command_id=...)` (default: `{}`)." }
                            },
                            "additionalProperties": false
                        }
                    },
                    "atomic": { "type": "boolean", "description": "Roll back in-memory session mutations if any step fails (default: false; prior filesystem writes cannot be unlinked and report `filesystem_side_effects_persisted: true` with `rolled_back: false`)." }
                },
                "additionalProperties": false
            }),
            output_schema: Some(json!({
                "type": "object",
                "required": ["atomic", "count", "results"],
                "properties": {
                    "atomic": { "type": "boolean" },
                    "count": { "type": "integer" },
                    "results": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "required": ["index", "ok"],
                            "properties": {
                                "index": { "type": "integer" },
                                "ok": { "type": "boolean" },
                                "outcome": { "type": "object" }
                            },
                            "additionalProperties": true
                        }
                    }
                },
                "additionalProperties": true
            })),
            annotations: ToolAnnotations::from_effects(
                Effects::MUTATES_DOCUMENT
                    .with(Effects::CHANGES_UI_STATE)
                    .with(Effects::MAY_DISCARD_DATA)
                    .with(Effects::READS_FILESYSTEM)
                    .with(Effects::WRITES_FILESYSTEM)
                    .with(Effects::LAUNCHES_PROCESS),
            ),
        },
        ToolDefinition {
            name: String::from("render_preview"),
            title: Some(String::from("Render Graph or Layout Preview")),
            description: String::from(concat!(
                "Read-only inline PNG preview of a GraphSheet or LayoutSheet; never writes to disk or mutates project state. Prefer over `export_file` for quick visual inspection (and over `ui_screenshot` for headless figure rendering). Defaults `sheet_id` to the active or first graph/layout (errors if the project has none), `dpi` to 144, and auto-sizes pixels from canvas dimensions; returns an inline `image/png` block plus `{ sheet_id, width_px, height_px, dpi, primitives_count, warnings }`. Docs: https://curvebook.org/manual/v",
                env!("CARGO_PKG_VERSION_MAJOR"),
                ".",
                env!("CARGO_PKG_VERSION_MINOR"),
                "/registry/mcp-tools.html#mcp-tool-render_preview.",
            )),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "sheet_id": { "type": "string", "description": "GraphSheet or LayoutSheet ID (obtain via `inspect_project(sections=[\"graphs\", \"layouts\"])`; defaults to active or first graph/layout)." },
                    "width_px": { "type": "integer", "minimum": 1, "maximum": 8192, "description": "Output width in pixels (1..=8192; auto-sized from canvas and DPI when omitted)." },
                    "height_px": { "type": "integer", "minimum": 1, "maximum": 8192, "description": "Output height in pixels (1..=8192; auto-sized from canvas and DPI when omitted)." },
                    "dpi": { "type": "integer", "minimum": 18, "maximum": 2400, "description": "Rasterization resolution in DPI (18..=2400, default: 144)." }
                },
                "additionalProperties": false
            }),
            output_schema: Some(json!({
                "type": "object",
                "required": ["sheet_id", "width_px", "height_px", "dpi"],
                "properties": {
                    "sheet_id": { "type": "string" },
                    "sheet_kind": { "type": "string" },
                    "title": { "type": "string" },
                    "width_px": { "type": "integer" },
                    "height_px": { "type": "integer" },
                    "dpi": { "type": "integer" },
                    "width_pt": { "type": "number" },
                    "height_pt": { "type": "number" },
                    "png_bytes": { "type": "integer" },
                    "primitives_count": { "type": "integer" },
                    "warnings": { "type": "array" }
                },
                "additionalProperties": true
            })),
            annotations: ToolAnnotations::from_effects(Effects::NONE.with(Effects::IDEMPOTENT)),
        },
        ToolDefinition {
            name: String::from("export_file"),
            title: Some(String::from("Export Sheet or Project")),
            // Keep relative manual URL here because `xtask brands` rejects `.prism` + `https://` in one string.
            description: String::from(concat!(
                "Export a sheet or project to svg, pdf, emf, png, tiff, jpg, csv, tsv, json, pptx, docx, data-only pzfx, or data-only .prism. Prefer `render_preview` for quick read-only PNG inspection and `save_file` for native `.curvebook`/`.curvebook.d`/`.cbtemplate` projects. Passing `output_path` (confined to `--workdir`) atomically overwrites the target without mutating session `file_path` or `dirty`; omitting it returns inline content (text for SVG/CSV/TSV/JSON, image block for PNG/JPG, base64 JSON for PDF/EMF/TIFF/PPTX/DOCX/.prism, XML JSON for `.pzfx`). Defaults `sheet_id` to the active/first matching sheet (or whole project for `.pzfx`/`.prism`/`all_graphs`). Docs: manual/v",
                env!("CARGO_PKG_VERSION_MAJOR"),
                ".",
                env!("CARGO_PKG_VERSION_MINOR"),
                "/registry/mcp-tools.html#mcp-tool-export_file.",
            )),
            input_schema: json!({
                "type": "object",
                "required": ["format"],
                "properties": {
                    "format": { "type": "string", "enum": ["svg", "pdf", "emf", "png", "tiff", "jpg", "csv", "tsv", "json", "pptx", "docx", "pzfx", "prism"], "description": "Target export format." },
                    "sheet_id": { "type": "string", "description": "Target sheet ID (obtain via `inspect_project`; defaults to active/first matching sheet, or whole project for `.pzfx`/`.prism` and `all_graphs`)." },
                    "output_path": { "type": "string", "description": "Destination file path confined to `--workdir` (atomically overwrites any existing file; omit to return payload inline)." },
                    "width_px": { "type": "integer", "minimum": 1, "maximum": 8192, "description": "Raster width in pixels for `png`, `tiff`, or `jpg` (1..=8192; auto-sized from canvas and DPI when omitted)." },
                    "height_px": { "type": "integer", "minimum": 1, "maximum": 8192, "description": "Raster height in pixels for `png`, `tiff`, or `jpg` (1..=8192; auto-sized from canvas and DPI when omitted)." },
                    "dpi": { "type": "integer", "minimum": 18, "maximum": 2400, "description": "Rasterization DPI for `png`, `tiff`, `jpg`, `pptx`, or `docx` (18..=2400, default: 300)." },
                    "tiff_compression": { "type": "string", "enum": ["none", "deflate", "lzw"], "description": "Compression codec for `tiff` exports (default: 'deflate')." },
                    "transparent_bg": { "type": "boolean", "description": "Use a transparent canvas background for `svg`, `png`, or `tiff` exports (default: false)." },
                    "grayscale": { "type": "boolean", "description": "Convert raster output (`png`, `tiff`, `jpg`) to grayscale (default: false)." },
                    "jpeg_quality": { "type": "integer", "minimum": 1, "maximum": 100, "description": "JPEG quality (1..=100, default: 92) when `format` is 'jpg'." },
                    "pdf_color_space": { "type": "string", "enum": ["srgb", "cmyk", "grayscale"], "description": "Color space for `pdf` exports (default: 'srgb')." },
                    "pdf_version": { "type": "string", "enum": ["1.4", "1.7"], "description": "PDF specification version for `pdf` exports (default: '1.7')." },
                    "pdf_outline_text": { "type": "boolean", "description": "Convert PDF text spans into vector glyph outline paths (default: false)." },
                    "ttf_font": { "type": "string", "description": "Path to a TrueType (`.ttf`) font file for PDF font embedding (confined to `--workdir` when sandboxed)." },
                    "all_graphs": { "type": "boolean", "description": "Export every graph sheet as a multi-page `pdf` (default: false)." },
                    "svg_precision": { "type": "integer", "minimum": 1, "maximum": 8, "description": "Decimal coordinate precision for `svg` output (1..=8, default: 3)." },
                    "svg_outline_text": { "type": "boolean", "description": "Convert SVG text spans into vector glyph outline paths (default: false)." },
                    "pretty": { "type": "boolean", "description": "Pretty-print `svg` or `json` exports with indentation (default: true)." },
                    "tidy": {
                        "type": "boolean",
                        "description": "Export ResultSheet in tidy long format (defaults to true when `tab_id` is omitted, and false when `tab_id` is supplied; passing `tidy: true` with `tab_id` is rejected)."
                    },
                    "tab_id": {
                        "type": "string",
                        "description": "Specific ResultSheet tab ID to export via CSV/TSV (obtain via `inspect_project(sheet_id=..., include_cells=true)`; defaults `tidy` to false when supplied)."
                    },
                    "csv_delimiter": { "type": "string", "description": "Single-character delimiter override for `csv`/`tsv` exports (default: ',' for csv, '\\t' for tsv)." }
                },
                "additionalProperties": false
            }),
            output_schema: Some(json!({
                "type": "object",
                "properties": {
                    "exported": { "type": "boolean" },
                    "format": { "type": "string" },
                    "sheet_id": { "type": "string" },
                    "path": { "type": "string" },
                    "bytes_written": { "type": "integer" },
                    "bytes_len": { "type": "integer" },
                    "encoding": { "type": "string" },
                    "data": { "type": "string" },
                    "xml": { "type": "string" },
                    "width_px": { "type": "integer" },
                    "height_px": { "type": "integer" },
                    "dpi": { "type": "integer" },
                    "warnings": { "type": "array" }
                },
                "additionalProperties": true
            })),
            annotations: ToolAnnotations::from_effects(Effects::WRITES_FILESYSTEM.with(Effects::IDEMPOTENT)),
        },
        ToolDefinition {
            name: String::from("list_toolsets"),
            title: Some(String::from("List Progressive Toolsets")),
            description: String::from(concat!(
                "Optional read-only inventory of `CommandGroup` toolsets, their enabled status, and per-command MCP tools before calling `enable_toolset`; never mutates session state. Prefer `list_commands` + `run_command`/`run_command_batch` for most workflows; use `list_toolsets` / `enable_toolset` only when you want direct per-command tools or the `gui` toolset exposed in `tools/list`. Pass `include_tools: false` for a compact group list; returns `{ toolsets, gui_toolset, enabled_groups, total_engine_commands }`. Docs: https://curvebook.org/manual/v",
                env!("CARGO_PKG_VERSION_MAJOR"),
                ".",
                env!("CARGO_PKG_VERSION_MINOR"),
                "/registry/mcp-tools.html#mcp-tool-list_toolsets.",
            )),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "group": { "type": "string", "enum": group_enum_json(), "description": "Filter to one engine `CommandGroup` (omits `gui_toolset.tools` when set; omit to list all groups)." },
                    "include_tools": { "type": "boolean", "description": "Include per-command tool entries inside each group (default: true; set false for compact group names/counts)." },
                    "detail": { "type": "string", "enum": ["compact", "full"], "description": "'compact' (default) returns names, IDs, and summaries; 'full' adds labels and behavioral annotations." }
                },
                "additionalProperties": false
            }),
            output_schema: Some(json!({
                "type": "object",
                "required": ["toolsets", "gui_toolset", "enabled_groups", "total_engine_commands"],
                "properties": {
                    "toolsets": { "type": "array", "items": { "type": "object" } },
                    "gui_toolset": { "type": "object" },
                    "enabled_groups": { "type": "array", "items": { "type": "string" } },
                    "total_engine_commands": { "type": "integer" }
                },
                "additionalProperties": false
            })),
            annotations: ToolAnnotations::from_effects(Effects::NONE.with(Effects::IDEMPOTENT)),
        },
        ToolDefinition {
            name: String::from("enable_toolset"),
            title: Some(String::from("Enable or Disable Toolsets")),
            description: String::from(concat!(
                "Idempotently enable or disable progressive per-command MCP toolsets exposed in `tools/list` (call after `list_toolsets` when you want typed first-class tools; prefer `run_command` / `run_command_batch` for most calls). Requires `group`, non-empty `groups`, or both (unioned): `'all'` targets every engine `CommandGroup` and `'gui'` toggles the 7 desktop GUI tools. Mutates only session tool exposure (never the project), emits `notifications/tools/list_changed` only when the active set changes, and returns `{ changed, enabled, requested_groups, enabled_groups }`. Docs: https://curvebook.org/manual/v",
                env!("CARGO_PKG_VERSION_MAJOR"),
                ".",
                env!("CARGO_PKG_VERSION_MINOR"),
                "/registry/mcp-tools.html#mcp-tool-enable_toolset.",
            )),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "group": { "type": "string", "enum": group_enum, "description": "Single `CommandGroup` (from `list_toolsets`), `'gui'`, or `'all'` to toggle; unioned with `groups` if both are set (at least one of `group` or `groups` is required)." },
                    "groups": { "type": "array", "items": { "type": "string", "enum": groups_item_enum }, "description": "Multiple `CommandGroup` names, `'gui'`, or `'all'` to toggle; unioned with `group` if both are set (at least one of `group` or non-empty `groups` is required)." },
                    "enabled": { "type": "boolean", "description": "Enable (`true`, default) or disable (`false`) the requested toolset(s)." }
                },
                "additionalProperties": false
            }),
            output_schema: Some(json!({
                "type": "object",
                "required": ["changed", "enabled", "requested_groups", "enabled_groups"],
                "properties": {
                    "changed": { "type": "boolean" },
                    "enabled": { "type": "boolean" },
                    "requested_groups": { "type": "array", "items": { "type": "string" } },
                    "enabled_groups": { "type": "array", "items": { "type": "string" } }
                },
                "additionalProperties": false
            })),
            annotations: ToolAnnotations::from_effects(Effects::CHANGES_UI_STATE.with(Effects::IDEMPOTENT)),
        },
    ]
}

/// Return the exposed MCP tools for `state`: the 11 core tools plus per-command tools for every
/// enabled `CommandGroup` (and the 7 `gui` tools when enabled via `enable_toolset` or backed by a
/// `GuiSessionHost`).
#[must_use]
pub fn list_tools_for_state(state: &McpServerState) -> Vec<ToolDefinition> {
    let mut tools = list_tools();
    toolsets::append_enabled_command_tools(state, &mut tools);
    if state.is_gui_toolset_enabled() || state.has_gui_host() {
        tools.extend(toolsets::cached_gui_tools().iter().cloned());
    }
    tools
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CommandListArgs {
    #[serde(default)]
    filter: Option<String>,
    #[serde(default)]
    group: Option<String>,
    #[serde(default)]
    command_id: Option<String>,
    #[serde(default)]
    include_schemas: Option<bool>,
    #[serde(default)]
    detail: Option<String>,
    #[serde(default)]
    include_ui: Option<bool>,
    #[serde(default)]
    ui_only: Option<bool>,
}

pub(super) fn handle_command_list(state: &McpServerState, args: &Map<String, Value>) -> Result<ToolCallResult, ToolCallError> {
    let parsed: CommandListArgs = deserialize_args("list_commands", args)?;
    let filter = trim_opt_non_empty(parsed.filter, "filter")?.map(|s| s.to_ascii_lowercase());
    let exact_cmd = trim_opt_non_empty(parsed.command_id, "command_id")?;
    let group_filter = match trim_opt_non_empty(parsed.group, "group")? {
        Some(raw) => Some(parse_command_group(&raw)?),
        None => None,
    };
    let full_detail = match trim_opt_non_empty(parsed.detail, "detail")? {
        Some(raw) => match raw.to_ascii_lowercase().as_str() {
            "compact" | "summary" => false,
            "full" => true,
            _ => {
                return Err(ToolCallError::InvalidParams(format!("unsupported list_commands `detail` '{raw}'; expected 'compact' or 'full'")));
            }
        },
        None => false,
    };
    let include_schemas = parsed.include_schemas.unwrap_or(full_detail || exact_cmd.is_some());
    let include_ui = parsed.include_ui.unwrap_or(true);
    let ui_only = parsed.ui_only.unwrap_or(false);
    if ui_only && parsed.include_ui == Some(false) {
        return Err(ToolCallError::InvalidParams(String::from("cannot combine `ui_only: true` with `include_ui: false`")));
    }
    if group_filter.is_some() && ui_only {
        return Err(ToolCallError::InvalidParams(String::from(
            "cannot combine `group` with `ui_only: true` (UI commands do not belong to an engine CommandGroup)",
        )));
    }
    if group_filter.is_some() && parsed.include_ui.is_some() {
        return Err(ToolCallError::InvalidParams(String::from(
            "cannot combine `group` with `include_ui` (`group` filters engine CommandGroups only)",
        )));
    }
    let attached = live_control::is_attached(state);

    let matches_exact = |id: &str, mcp_tool: Option<&str>| -> bool {
        let Some(target) = exact_cmd.as_deref() else {
            return true;
        };
        id.eq_ignore_ascii_case(target) || mcp_tool.is_some_and(|t| t.eq_ignore_ascii_case(target))
    };

    let mut commands = Vec::new();
    if !ui_only {
        for spec in registry().specs() {
            if group_filter.is_some_and(|g| spec.group != g) {
                continue;
            }
            let cached_name = toolsets::cached_command_tool_name(spec.id);
            let owned_fallback;
            let mcp_tool: &str = match cached_name {
                Some(name) => name,
                None => {
                    owned_fallback = command_id_to_mcp_tool_name(spec.id);
                    owned_fallback.as_str()
                }
            };
            if !matches_exact(spec.id, Some(mcp_tool)) {
                continue;
            }
            if matches_filter(filter.as_deref(), spec.id, Some(mcp_tool), spec.label, spec.menu_path, spec.summary) {
                let mut m = Map::new();
                m.insert(String::from("id"), json!(spec.id));
                m.insert(String::from("label"), json!(spec.label));
                m.insert(String::from("group"), json!(spec.group.as_str()));
                m.insert(String::from("summary"), json!(spec.summary));
                m.insert(String::from("mcp_tool"), json!(mcp_tool));
                m.insert(String::from("ui"), json!(false));
                m.insert(String::from("available"), json!(true));
                if full_detail {
                    if !spec.menu_path.is_empty() {
                        m.insert(String::from("menu_path"), json!(spec.menu_path));
                    }
                    if !spec.shortcut.is_empty() {
                        m.insert(String::from("shortcut"), json!(spec.shortcut));
                    }
                    m.insert(String::from("group_title"), json!(spec.group.title()));
                    m.insert(String::from("effects"), json!(spec.effects.flag_names()));
                    if !spec.beginner.is_empty() {
                        m.insert(String::from("beginner"), json!(spec.beginner));
                    }
                }
                if include_schemas {
                    let schema = toolsets::cached_command_input_schema(spec.id)
                        .cloned()
                        .unwrap_or_else(|| toolsets::compact_json_schema((spec.input_schema)()));
                    m.insert(String::from("input_schema"), schema);
                }
                commands.push(Value::Object(m));
            }
        }
    }

    if (include_ui || ui_only) && group_filter.is_none() {
        for spec in UI_COMMANDS {
            if !matches_exact(spec.id, None) {
                continue;
            }
            if matches_filter(filter.as_deref(), spec.id, None, spec.label, "", spec.summary) {
                let mut m = Map::new();
                m.insert(String::from("id"), json!(spec.id));
                m.insert(String::from("label"), json!(spec.label));
                m.insert(String::from("summary"), json!(spec.summary));
                m.insert(String::from("ui"), json!(true));
                m.insert(String::from("requires_live_attach"), json!(true));
                m.insert(String::from("available"), json!(attached));
                if include_schemas {
                    m.insert(String::from("params_doc"), json!(spec.params_doc));
                }
                if full_detail {
                    if !spec.shortcut.is_empty() {
                        m.insert(String::from("shortcut"), json!(spec.shortcut));
                    }
                    if !spec.beginner.is_empty() {
                        m.insert(String::from("beginner"), json!(spec.beginner));
                    }
                    m.insert(String::from("headless"), json!(spec.headless.status()));
                    if let Some(reason) = spec.headless.no_reason() {
                        m.insert(String::from("headless_reason"), json!(reason));
                    }
                    if !spec.headless.engine_commands().is_empty() {
                        m.insert(String::from("engine_commands"), json!(spec.headless.engine_commands()));
                    }
                }
                commands.push(Value::Object(m));
            }
        }
    }

    ToolCallResult::ok_json(&json!({
        "count": commands.len(),
        "live_attached": attached,
        "mode": if attached { "live_attach" } else { "headless" },
        "commands": commands,
    }))
}

fn matches_filter(filter: Option<&str>, id: &str, mcp_tool: Option<&str>, label: &str, menu_path: &str, summary: &str) -> bool {
    let Some(needle) = filter else {
        return true;
    };
    let norm_needle = needle.replace('_', ".");
    id.to_ascii_lowercase().contains(needle)
        || id.to_ascii_lowercase().contains(&norm_needle)
        || mcp_tool.is_some_and(|t| t.to_ascii_lowercase().contains(needle))
        || label.to_ascii_lowercase().contains(needle)
        || menu_path.to_ascii_lowercase().contains(needle)
        || summary.to_ascii_lowercase().contains(needle)
}
