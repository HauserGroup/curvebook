//! MCP tool catalog definitions and `command_list` discovery handler.

use std::sync::OnceLock;

use curvebook_engine::cmd::{Effects, registry};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::{McpServerState, ToolCallError, ToolCallResult, ToolDefinition, deserialize_args, gui_tools, trim_opt_non_empty};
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

    let mut groups_item_enum = Vec::new();
    if let Value::Array(items) = group_enum_json() {
        groups_item_enum.extend(items);
    }
    groups_item_enum.push(Value::String(String::from("gui")));

    vec![
        ToolDefinition {
            name: String::from("doc_inspect"),
            title: Some(String::from("Inspect Project or Sheet")),
            description: String::from(concat!(
                "Read-only inspection of the active project or a single sheet. Prefer over `sheet://`/`result://` resources when you need a filtered project overview, bounded cell/tab previews, or a live-attach desktop snapshot; returns project metadata, sheet inventories, variables/hooks, or single-sheet details. Docs: https://curvebook.org/manual/v",
                env!("CARGO_PKG_VERSION_MAJOR"),
                ".",
                env!("CARGO_PKG_VERSION_MINOR"),
                "/registry/mcp-tools.html#mcp-tool-doc_inspect.",
            )),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "sheet_id": { "type": "string", "description": "Optional specific sheet ID to inspect; omit for a full project overview." },
                    "include_cells": { "type": "boolean", "description": "Include preview cell contents, result tabs/checklist, or full graph/layout spec when inspecting a single sheet (default: false)." },
                    "detail": { "type": "string", "enum": ["compact", "standard", "full"], "description": "Detail level: 'compact' omits large scalar arrays and specs, 'standard' (default) returns bounded summaries, 'full' includes full specs and null metadata." },
                    "sections": { "type": "array", "items": { "type": "string", "enum": ["data", "info", "analyses", "graphs", "layouts", "variables", "hooks"] }, "description": "Optional project overview sections to return (valid only when `sheet_id` is omitted; defaults to all sections)." },
                    "tab_id": { "type": "string", "description": "Filter single ResultSheet inspection to one ResultTab ID (implies `include_cells: true`)." },
                    "max_rows": { "type": "integer", "minimum": 1, "maximum": 100, "description": "Maximum CSV preview rows or ResultTab rows returned when inspecting a single sheet with cells/tabs (1..=100, default: 100)." },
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
            name: String::from("open_file"),
            title: Some(String::from("Open or Import File")),
            // Keep relative manual URL here because `xtask brands` rejects `.prism` + `https://` in one string.
            description: String::from(concat!(
                "Open a native project/template (.curvebook, .curvebook.d, .cbtemplate) or import external data (.prism, .pzfx, .xlsx, .csv, .tsv) into the session. Replaces the active project by default (pass `append: true` to merge sheets into the current project, or `list_sheets: true` on `.xlsx` to inspect tabs without mutating state). Prefer `command_run` (`table.importPlateMap` / `table.importTidyLong`) for specialized plate or tidy-long reshaping. Docs: manual/v",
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
                    "target_kind": { "type": "string", "enum": ["xy", "column", "grouped", "contingency", "survival", "parts_of_whole", "multiple_variables", "nested"], "description": "Target table archetype when importing tabular CSV/TSV/XLSX data (default: 'xy' for CSV/TSV, auto-inferred for XLSX)." },
                    "subcolumn_mode": { "type": "string", "description": "Optional subcolumn layout for imported tables: 'single' (default), 'replicates:<1..=256>', 'mean_sd', 'mean_sem', 'mean_sd_n', 'mean_sem_n', 'mean_cv_n', 'mean_low_high', 'upper_lower_limits', or 'median_iqr'." },
                    "delimiter": { "type": "string", "description": "Optional single-character delimiter override for delimited text (omit to auto-detect comma, tab, semicolon, and European decimal comma)." },
                    "sheet_id": { "type": "string", "description": "Optional sheet ID assigned when importing delimited CSV/TSV data (defaults to a sanitized filename stem)." },
                    "title": { "type": "string", "description": "Optional title override for an imported sheet or instantiated `.cbtemplate`." },
                    "append": { "type": "boolean", "description": "When importing CSV, TSV, XLSX, CurveBook project/template (.curvebook, .curvebook.d, .cbtemplate), .pzfx files, or .prism files, append/merge sheets into the active project instead of replacing it (default: false)." },
                    "sheets": { "type": "array", "items": { "type": "string" }, "description": "Optional `.xlsx` worksheet names to import (defaults to all visible sheets)." },
                    "sheet_indices": { "type": "array", "items": { "type": "integer", "minimum": 0 }, "description": "Optional zero-based `.xlsx` worksheet indices to import." },
                    "list_sheets": { "type": "boolean", "description": "When true for `.xlsx`, list workbook sheet names/indices without mutating the session (default: false)." },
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
            title: Some(String::from("Save Project or Export Data File")),
            // Keep relative manual URL here because `xtask brands` rejects `.prism` + `https://` in one string.
            description: String::from(concat!(
                "Atomically save the active document as a native `.curvebook` archive, `.curvebook.d` unpacked directory, `.cbtemplate` template, or data-only `.pzfx` / `.prism` file. Prefer `save_file` for persisting projects/templates; prefer `export` for figures (SVG/PDF/EMF/PNG/TIFF/JPG) or tabular/JSON sheet exports. Refuses read-only or externally modified files unless `overwrite: true`; omit `path` to save in place for native formats (`path` is required for `.pzfx`/`.prism`). Exporting `.pzfx` or `.prism` never mutates session `file_path` or dirty state. Docs: manual/v",
                env!("CARGO_PKG_VERSION_MAJOR"),
                ".",
                env!("CARGO_PKG_VERSION_MINOR"),
                "/registry/mcp-tools.html#mcp-tool-save_file.",
            )),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Destination file path (atomically writes target; refuses read-only or externally modified files unless `overwrite` is true; defaults to current project path for native formats, required for .pzfx and .prism)." },
                    "format": { "type": "string", "enum": ["curvebook", "curvebook.d", "cbtemplate", "pzfx", "prism"], "description": "Optional output format override; inferred from `path` extension when omitted." },
                    "experimental": { "type": "boolean", "description": "Optional legacy flag retained for backwards compatibility (default: false; no longer required for .prism export)." },
                    "overwrite": { "type": "boolean", "description": "Explicitly overwrite the target project file even if it was modified externally since it was opened or last saved (default: false)." }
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
            name: String::from("command_list"),
            title: Some(String::from("List Engine and UI Commands")),
            description: String::from(concat!(
                "Discover available headless engine commands and desktop UI commands (marked `\"ui\": true`) before calling `command_run` or `command_batch`. Returns compact summaries by default; pass `command_id` (or `include_schemas: true`) to fetch compacted parameter JSON Schemas. Prefer `list_toolsets` to inspect or toggle progressive per-command MCP tool groups. Docs: https://curvebook.org/manual/v",
                env!("CARGO_PKG_VERSION_MAJOR"),
                ".",
                env!("CARGO_PKG_VERSION_MINOR"),
                "/registry/mcp-tools.html#mcp-tool-command_list.",
            )),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "filter": { "type": "string", "description": "Case-insensitive substring filter across id, mcp_tool, label, menu_path, and summary." },
                    "group": { "type": "string", "enum": group_enum_json(), "description": "Optional engine CommandGroup filter (excludes UI-only commands when set)." },
                    "command_id": { "type": "string", "description": "Optional exact command ID (or mcp_tool name) to inspect with its parameter schema." },
                    "include_schemas": { "type": "boolean", "description": "Include compacted parameter JSON schemas (default: false for lists, true when `command_id` or `detail: 'full'` is supplied)." },
                    "detail": { "type": "string", "enum": ["summary", "full"], "description": "'summary' (default) omits empty metadata and schemas; 'full' includes schemas, effects, menu paths, and beginner notes." },
                    "include_ui": { "type": "boolean", "description": "Include UI-only commands from `ui_catalog` (default: true)." },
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
            name: String::from("command_run"),
            title: Some(String::from("Run Engine or UI Command")),
            description: String::from(concat!(
                "Execute a single engine command (or live UI command when attached via `--control`) without enabling a full toolset. Use `command_list(command_id=..., include_schemas=true)` to inspect exact parameter fields; prefer `command_batch` for multi-step mutations or atomic rollback, and `enable_toolset` when repeatedly calling many commands in one group. Side effects depend on `command_id` (may mutate session state, UI state, or disk); returns `mutated`, `dirty`, `payload`, and `warnings`. Docs: https://curvebook.org/manual/v",
                env!("CARGO_PKG_VERSION_MAJOR"),
                ".",
                env!("CARGO_PKG_VERSION_MINOR"),
                "/registry/mcp-tools.html#mcp-tool-command_run.",
            )),
            input_schema: json!({
                "type": "object",
                "required": ["command_id"],
                "properties": {
                    "command_id": { "type": "string", "description": "Catalog command identifier (e.g. `sheet.createData`, `table.excludeCellsWithReason`, `stats.run`, `fit.run`, `graph.setAxes`)." },
                    "params": { "type": "object", "description": "Command parameter payload object (default: `{}`; inspect exact keys via `command_list` with `command_id`)." }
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
            name: String::from("command_batch"),
            title: Some(String::from("Run Command Batch")),
            description: String::from(concat!(
                "Execute up to 1,000 `{ command_id, params? }` steps sequentially in one round-trip. Prefer over `command_run` for multi-step mutations (such as creating a table, populating cells, and running an analysis). Steps run in array order and stop at the first failure: by default (`atomic: false`) earlier mutations remain applied; `atomic: true` rolls back in-memory session mutations on failure, while prior filesystem writes cannot be unlinked and report `filesystem_side_effects_persisted: true` with `rolled_back: false`. Docs: https://curvebook.org/manual/v",
                env!("CARGO_PKG_VERSION_MAJOR"),
                ".",
                env!("CARGO_PKG_VERSION_MINOR"),
                "/registry/mcp-tools.html#mcp-tool-command_batch.",
            )),
            input_schema: json!({
                "type": "object",
                "required": ["commands"],
                "properties": {
                    "commands": {
                        "type": "array",
                        "description": "Ordered list of command steps to execute sequentially (maximum 1,000 items).",
                        "items": {
                            "type": "object",
                            "required": ["command_id"],
                            "properties": {
                                "command_id": { "type": "string", "description": "Catalog command identifier to execute at this step." },
                                "params": { "type": "object", "description": "Optional JSON parameter payload for this command step (default: `{}`)." }
                            }
                        }
                    },
                    "atomic": { "type": "boolean", "description": "Roll back in-memory session mutations if any command in the batch fails (default: false; filesystem writes cannot be unlinked and report `filesystem_side_effects_persisted: true` with `rolled_back: false`)." }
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
                "Read-only inline PNG preview of a GraphSheet or LayoutSheet with pixel/point dimensions, primitive count, and figure warnings. Prefer over `export` for quick visual inspection without touching disk; defaults `sheet_id` to the active or first graph/layout, `dpi` to 144, and auto-sizes pixels from the canvas unless `width_px`/`height_px` are specified. Docs: https://curvebook.org/manual/v",
                env!("CARGO_PKG_VERSION_MAJOR"),
                ".",
                env!("CARGO_PKG_VERSION_MINOR"),
                "/registry/mcp-tools.html#mcp-tool-render_preview.",
            )),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "sheet_id": { "type": "string", "description": "GraphSheet or LayoutSheet ID (defaults to active or first graph/layout)." },
                    "width_px": { "type": "integer", "minimum": 1, "maximum": 8192, "description": "Optional output width in pixels (1..=8192; auto-sized from graph/layout canvas and DPI when omitted)." },
                    "height_px": { "type": "integer", "minimum": 1, "maximum": 8192, "description": "Optional output height in pixels (1..=8192; auto-sized from graph/layout canvas and DPI when omitted)." },
                    "dpi": { "type": "integer", "minimum": 18, "maximum": 2400, "description": "Rasterization resolution in dots per inch (18..=2400, default: 144)." }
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
            name: String::from("export"),
            title: Some(String::from("Export Sheet or Project")),
            // Keep relative manual URL here because `xtask brands` rejects `.prism` + `https://` in one string.
            description: String::from(concat!(
                "Export a sheet or project to svg, pdf, emf, png, tiff, jpg, csv, tsv, json, pptx, docx, data-only pzfx, or data-only .prism. Prefer `render_preview` for quick read-only PNG inspection and `save_file` for native `.curvebook`/`.curvebook.d`/`.cbtemplate` projects. Passing `output_path` (or alias `path`) atomically overwrites any existing file on disk without mutating session `file_path` or dirty state; omitting it returns inline content (text for SVG/CSV/TSV/JSON, image block for PNG/JPG, base64 JSON for PDF/EMF/TIFF/PPTX/DOCX/.prism, XML JSON for .pzfx). Defaults `sheet_id` to the active/first matching sheet (or whole project for `.pzfx`/`.prism`/`all_graphs`); format-specific raster, PDF, SVG, and CSV/tidy options are optional. Docs: manual/v",
                env!("CARGO_PKG_VERSION_MAJOR"),
                ".",
                env!("CARGO_PKG_VERSION_MINOR"),
                "/registry/mcp-tools.html#mcp-tool-export.",
            )),
            input_schema: json!({
                "type": "object",
                "required": ["format"],
                "properties": {
                    "format": { "type": "string", "enum": ["svg", "pdf", "emf", "png", "tiff", "jpg", "csv", "tsv", "json", "pptx", "docx", "pzfx", "prism"], "description": "Target export format." },
                    "sheet_id": { "type": "string", "description": "Optional target sheet ID (defaults to active/first matching sheet, or whole project for `.pzfx`/`.prism` exports and `all_graphs`)." },
                    "output_path": { "type": "string", "description": "Optional destination path (atomically overwrites any existing file; omit to return export payload inline)." },
                    "path": { "type": "string", "description": "Alias for `output_path` (atomically overwrites any existing file)." },
                    "experimental": { "type": "boolean", "description": "Optional legacy flag retained for backwards compatibility (default: false; no longer required for .prism export)." },
                    "width_px": { "type": "integer", "minimum": 1, "maximum": 8192, "description": "Optional raster width in pixels for `png`, `tiff`, or `jpg` (1..=8192; auto-sized from canvas and DPI when omitted)." },
                    "height_px": { "type": "integer", "minimum": 1, "maximum": 8192, "description": "Optional raster height in pixels for `png`, `tiff`, or `jpg` (1..=8192; auto-sized from canvas and DPI when omitted)." },
                    "dpi": { "type": "integer", "minimum": 18, "maximum": 2400, "description": "Rasterization resolution in DPI for `png`, `tiff`, `jpg`, `pptx`, or `docx` (18..=2400, default: 144)." },
                    "tiff_compression": { "type": "string", "enum": ["none", "deflate", "lzw"], "description": "Compression codec for `tiff` exports (default: 'lzw')." },
                    "transparent_bg": { "type": "boolean", "description": "Use a transparent canvas background for `svg`, `png`, or `tiff` exports (default: false)." },
                    "grayscale": { "type": "boolean", "description": "Convert raster output (`png`, `tiff`, `jpg`) to grayscale (default: false)." },
                    "jpeg_quality": { "type": "integer", "minimum": 1, "maximum": 100, "description": "JPEG quality (1..=100, default: 92) when `format` is 'jpg'." },
                    "pdf_color_space": { "type": "string", "enum": ["srgb", "cmyk", "grayscale"], "description": "Color space for `pdf` exports (default: 'srgb')." },
                    "pdf_version": { "type": "string", "enum": ["1.4", "1.7"], "description": "PDF specification version for `pdf` exports (default: '1.7')." },
                    "pdf_outline_text": { "type": "boolean", "description": "Convert PDF text spans into vector glyph outline paths (default: false)." },
                    "ttf_font": { "type": "string", "description": "Optional path to a TrueType (`.ttf`) font file for PDF font embedding." },
                    "all_graphs": { "type": "boolean", "description": "Export every graph sheet as a multi-page `pdf` (default: false)." },
                    "svg_precision": { "type": "integer", "minimum": 1, "maximum": 8, "description": "Decimal coordinate precision for `svg` output (1..=8, default: 2)." },
                    "svg_outline_text": { "type": "boolean", "description": "Convert SVG text spans into vector glyph outline paths (default: false)." },
                    "pretty": { "type": "boolean", "description": "Pretty-print `json` exports with indentation (default: true)." },
                    "tidy": {
                        "type": "boolean",
                        "description": "Export ResultSheet in tidy long format (defaults to true when `tab_id` is omitted, and false when `tab_id` is supplied; passing `tidy: true` with `tab_id` is rejected)."
                    },
                    "tab_id": {
                        "type": "string",
                        "description": "Specific ResultSheet tab ID to export via CSV/TSV (defaults `tidy` to false when supplied)."
                    },
                    "csv_delimiter": { "type": "string", "description": "Optional single-character delimiter override for `csv`/`tsv` exports (default: ',' for csv, '\\t' for tsv)." }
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
                "Inspect available `CommandGroup` toolsets, their enabled status, and per-command MCP tools before calling `enable_toolset`. Pass `include_tools: false` for a compact group inventory; prefer `command_list` to search individual command IDs or fetch parameter schemas. Docs: https://curvebook.org/manual/v",
                env!("CARGO_PKG_VERSION_MAJOR"),
                ".",
                env!("CARGO_PKG_VERSION_MINOR"),
                "/registry/mcp-tools.html#mcp-tool-list_toolsets.",
            )),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "group": { "type": "string", "enum": group_enum_json(), "description": "Optional single CommandGroup filter (omit to list all groups)." },
                    "include_tools": { "type": "boolean", "description": "Include per-command tool entries inside each group (default: true)." },
                    "detail": { "type": "string", "enum": ["compact", "full"], "description": "'compact' (default) omits redundant annotations/labels; 'full' includes full labels, descriptions, and annotations." }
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
                "Enable or disable progressive per-command MCP toolsets (use after `list_toolsets` when you want typed first-class tools in `tools/list`; prefer `command_run` for one-off calls). Supply `group`, `groups`, or both (the sets are unioned); `'all'` targets every engine `CommandGroup` and `'gui'` toggles the 7 interactive desktop GUI tools. Emits `notifications/tools/list_changed` whenever the active set changes. Docs: https://curvebook.org/manual/v",
                env!("CARGO_PKG_VERSION_MAJOR"),
                ".",
                env!("CARGO_PKG_VERSION_MINOR"),
                "/registry/mcp-tools.html#mcp-tool-enable_toolset.",
            )),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "group": { "type": "string", "enum": group_enum, "description": "Single CommandGroup, 'gui', or 'all' to toggle (may be combined with `groups`, which are unioned)." },
                    "groups": { "type": "array", "items": { "type": "string", "enum": groups_item_enum }, "description": "Multiple CommandGroups (or 'gui') to toggle (unioned with `group` if both are supplied)." },
                    "enabled": { "type": "boolean", "description": "Enable (true, default) or disable (false) the requested toolset(s)." }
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

/// Return the exposed MCP tools for `state`: the 10 core tools plus per-command tools for every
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
    let parsed: CommandListArgs = deserialize_args("command_list", args)?;
    let filter = trim_opt_non_empty(parsed.filter, "filter")?.map(|s| s.to_ascii_lowercase());
    let exact_cmd = trim_opt_non_empty(parsed.command_id, "command_id")?;
    let group_filter = match trim_opt_non_empty(parsed.group, "group")? {
        Some(raw) => Some(parse_command_group(&raw)?),
        None => None,
    };
    let full_detail = match trim_opt_non_empty(parsed.detail, "detail")? {
        Some(raw) => match raw.to_ascii_lowercase().as_str() {
            "summary" => false,
            "full" => true,
            _ => {
                return Err(ToolCallError::InvalidParams(format!("unsupported command_list `detail` '{raw}'; expected 'summary' or 'full'")));
            }
        },
        None => false,
    };
    let include_schemas = parsed.include_schemas.unwrap_or(full_detail || exact_cmd.is_some());
    let include_ui = parsed.include_ui.unwrap_or(true);
    let ui_only = parsed.ui_only.unwrap_or(false);
    let attached = gui_tools::is_attached(state);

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
                if include_schemas || full_detail {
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
