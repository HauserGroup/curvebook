//! Generated registries for engine/UI commands, keyboard shortcuts, MCP tools, and CLI subcommands.

use std::fmt::Write as _;

use curvebook_doc::SubcolumnMode;
use curvebook_mcp::{ResourceDescriptor, ToolDefinition, list_gui_tools, list_prompts, list_resources, list_tools, list_tools_for_group};
use curvebook_ui_egui::menus::{ShortcutRegistry, UI_COMMANDS, format_shortcut_for_os};

use super::super::markdown::escape_html as eh;
use super::{AzEntry, ExpectedCoverage, PageBuilder, RegistryPageSpec, cli_catalog, code, escape_inline_backticks, format_json_default, kebab_id};

fn render_schema_parameter_defaults(schema: &serde_json::Value) -> String {
    let Some(props) = schema.get("properties").and_then(serde_json::Value::as_object) else {
        return String::new();
    };
    let defaults: Vec<String> =
        props.iter().filter_map(|(k, pv)| pv.get("default").map(|d| format!("{} = {}", code(k), format_json_default(d)))).collect();
    if defaults.is_empty() { String::new() } else { format!("\n  <p><strong>Parameter defaults:</strong> {}</p>", defaults.join(" · ")) }
}

pub(super) fn build_commands_page(az: &mut Vec<AzEntry>, expected: &mut ExpectedCoverage) -> RegistryPageSpec {
    let specs: Vec<_> = curvebook_engine::cmd::registry().specs().collect();
    let mut p = PageBuilder::new(
        "registry/commands.html",
        "Engine and UI command registry",
        "Complete registry of CurveBook engine commands, JSON input schemas, effect masks, and UI commands.",
        32_768,
        az,
    );
    let _ = writeln!(
        p.body,
        "<p class=\"lead\">Complete catalog of <strong>{}</strong> engine commands compiled from <code>curvebook_engine::cmd::registry()</code> and <strong>{}</strong> desktop shell commands from <code>UI_COMMANDS</code>.</p>\n<p>For wire execution syntax across MCP, CLI, and loopback <code>--control</code>, see <a href=\"../automation/mcp.html\">MCP server reference</a>, <a href=\"../automation/cli.html\">CLI reference</a>, and <a href=\"mcp-tools.html\">MCP tools registry</a>.</p>",
        specs.len(),
        UI_COMMANDS.len()
    );
    p.heading(2, "engine-commands", "Engine Commands (cmd::registry)");
    for group in curvebook_engine::cmd::CommandGroup::all() {
        let group_specs: Vec<_> = specs.iter().copied().filter(|s| s.group == *group).collect();
        p.heading(3, &format!("group-{}", group.as_str()), &format!("{} ({})", group.title(), group_specs.len()));
        for s in group_specs {
            let anchor = p.record(
                &mut expected.engine_commands,
                format!("cmd-{}", kebab_id(s.id).replace('_', "-")),
                s.id,
                format!("Command ({})", group.as_str()),
            );
            let (mcp, eff) = (curvebook_mcp::toolsets::command_id_to_mcp_tool_name(s.id), s.effects.flag_names());
            let eff_s = if eff.is_empty() { String::from("none") } else { eff.join(", ") };
            let schema_val = (s.input_schema)();
            let defaults_html = render_schema_parameter_defaults(&schema_val);
            let schema = serde_json::to_string_pretty(&schema_val).unwrap_or_else(|_| String::from("{}"));
            let (menu, sc) = (if s.menu_path.is_empty() { "—" } else { s.menu_path }, if s.shortcut.is_empty() { "—" } else { s.shortcut });
            let _ = writeln!(
                p.body,
                "<div class=\"entry-card\" id=\"{anchor}\" tabindex=\"-1\">\n  <h4><code>{}</code> — {}</h4>\n  <p>{}</p>\n  <div class=\"badge-row\">\n    <span class=\"badge\">group: {}</span>\n    <span class=\"badge\">effects: {}</span>\n    <span class=\"badge\">menu: {}</span>\n    <span class=\"badge\">shortcut: {}</span>\n  </div>\n  <p>MCP tool: <a href=\"mcp-tools.html#mcp-tool-{}\"><code>{}</code></a> · CLI: <code>curvebook-cli {} [flags]</code></p>{defaults_html}\n  <pre><code class=\"language-json\">{}</code></pre>\n</div>",
                eh(s.id),
                eh(s.label),
                eh(s.summary),
                eh(group.as_str()),
                eh(&eff_s),
                eh(menu),
                eh(sc),
                eh(&mcp),
                eh(&mcp),
                eh(s.id),
                eh(&schema)
            );
        }
    }
    p.heading(2, "ui-commands", "Desktop UI Commands (UI_COMMANDS)");
    p.table(&["ID", "Label", "Shortcut", "Params", "Summary"], |p| {
        for ui in UI_COMMANDS {
            let anchor = p.record(&mut expected.ui_commands, format!("ui-cmd-{}", kebab_id(ui.id).replace('_', "-")), ui.id, "UI Command");
            let sc = if ui.shortcut.is_empty() { "—" } else { ui.shortcut };
            p.tr(Some(&anchor), &[&code(ui.id), &eh(ui.label), &eh(sc), &code(ui.params_doc), &eh(ui.summary)]);
        }
    });
    p.finish()
}

fn push_shortcut_row(p: &mut PageBuilder<'_>, bucket: &mut Vec<String>, id: &str, label: &str, combo: &str, tail: [&str; 2]) {
    let anchor = p.record(bucket, format!("shortcut-{}", kebab_id(id).replace('_', "-")), format!("{label} ({combo})"), "Keyboard Shortcut");
    let (mac, win) = (format_shortcut_for_os(combo, true), format_shortcut_for_os(combo, false));
    p.tr(Some(&anchor), &[&eh(label), &code(&mac), &code(&win), tail[0], tail[1]]);
}

pub(super) fn build_shortcuts_page(az: &mut Vec<AzEntry>, expected: &mut ExpectedCoverage) -> RegistryPageSpec {
    let reg = ShortcutRegistry::new();
    let ui_with_shortcut: Vec<_> = UI_COMMANDS.iter().filter(|u| !u.shortcut.trim().is_empty()).collect();
    let engine_with_shortcut: Vec<_> = curvebook_engine::cmd::registry().specs().filter(|s| !s.shortcut.trim().is_empty()).collect();
    let host_app_shortcuts: Vec<_> = ["app.preferences", "window.close", "app.quit"]
        .into_iter()
        .filter(|id| !ui_with_shortcut.iter().any(|u| u.id == *id) && !engine_with_shortcut.iter().any(|s| s.id == *id))
        .filter_map(|id| reg.get(id).filter(|b| !b.default_combo.trim().is_empty()))
        .collect();
    let total_shortcuts = ui_with_shortcut.len() + engine_with_shortcut.len() + host_app_shortcuts.len();
    let mut p = PageBuilder::new(
        "registry/shortcuts.html",
        "Keyboard shortcuts and UI commands",
        "Auto-generated CurveBook keyboard shortcuts and desktop UI commands compiled from UI_COMMANDS and the command registry.",
        24_576,
        az,
    );
    let _ = writeln!(
        p.body,
        "<p class=\"lead\">Auto-generated keyboard shortcuts and desktop actions compiled directly from <code>UI_COMMANDS</code> (<strong>{}</strong> desktop commands, <strong>{}</strong> default shortcuts total across UI, project, and analysis commands).</p>\n<p>See <a href=\"../using-the-app.html\">Using the desktop application</a> for workspace navigation and <a href=\"../settings.html\">Settings, shortcuts and languages</a> to customize bindings.</p>",
        UI_COMMANDS.len(),
        total_shortcuts
    );

    p.heading(2, "desktop-ui-shortcuts", "Desktop Workspace & Dialog Shortcuts (UI_COMMANDS)");
    p.table(&["Action", "macOS", "Windows / Linux", "Command ID", "Description"], |p| {
        for ui in &ui_with_shortcut {
            push_shortcut_row(p, &mut expected.ui_shortcuts, ui.id, ui.label, ui.shortcut, [&code(ui.id), &eh(ui.beginner)]);
        }
    });

    p.heading(2, "engine-and-app-shortcuts", "Project, Editing & Analysis Shortcuts");
    p.table(&["Action", "macOS", "Windows / Linux", "Menu", "Command ID"], |p| {
        for spec in &engine_with_shortcut {
            let menu = if spec.menu_path.is_empty() { "—" } else { spec.menu_path };
            push_shortcut_row(p, &mut expected.ui_shortcuts, spec.id, spec.label, spec.shortcut, [&eh(menu), &code(spec.id)]);
        }
        for b in &host_app_shortcuts {
            let menu = match b.command_id.as_str() {
                "app.preferences" => "CurveBook / Edit › Settings",
                "window.close" => "File › Close Window",
                "app.quit" => "CurveBook / File › Quit",
                _ => "—",
            };
            push_shortcut_row(p, &mut expected.ui_shortcuts, &b.command_id, &b.label, &b.default_combo, [&eh(menu), &code(&b.command_id)]);
        }
    });

    p.heading(2, "all-ui-commands", "All Desktop UI Commands (UI_COMMANDS)");
    p.table(&["Action", "Default Shortcut", "Command ID", "Description"], |p| {
        for ui in UI_COMMANDS {
            let sc = if ui.shortcut.trim().is_empty() {
                String::from("—")
            } else {
                format!("{} / {}", code(&format_shortcut_for_os(ui.shortcut, true)), code(&format_shortcut_for_os(ui.shortcut, false)))
            };
            p.tr(None, &[&eh(ui.label), &sc, &code(ui.id), &eh(ui.beginner)]);
        }
    });

    p.heading(2, "navigation-and-accessibility-keys", "Navigation & Accessibility Keys");
    p.table(&["Key", "Where it works", "Behavior"], |p| {
        for &(key, scope, desc) in &[
            (
                "F6 / Shift+F6",
                "Workspace",
                "Cycle keyboard focus forward or backward between Navigator, Linked sheets, main sheet/canvas, and Format Inspector.",
            ),
            ("Tab / Shift+Tab", "Grids & dialogs", "Move to the next or previous cell or interactive dialog control."),
            ("Arrow keys", "Data & result grids", "Move the active cell selection across rows and columns."),
            (
                "Enter / Escape",
                "Grids & dialogs",
                "Commit the active cell edit or confirm the primary dialog action; Escape cancels edits or closes popups.",
            ),
            ("Shift + Drag", "Graph & layout images", "Unlock image aspect ratio while resizing, or snap rotation to 15° increments."),
        ] {
            p.tr(None, &[&code(key), &eh(scope), &eh(desc)]);
        }
    });

    p.finish()
}

pub(super) fn build_mcp_page(az: &mut Vec<AzEntry>, expected: &mut ExpectedCoverage) -> RegistryPageSpec {
    let mut p = PageBuilder::new(
        "registry/mcp-tools.html",
        "MCP tools, toolsets, resources and prompts",
        "Machine-generated schemas, tool annotations, single-call JSON examples, resources, and prompts for CurveBook MCP.",
        65_536,
        az,
    );
    let (core_tools, gui_tools, groups) = (list_tools(), list_gui_tools(), curvebook_engine::cmd::CommandGroup::all());
    let _ = writeln!(
        p.body,
        "<p class=\"lead\">Complete MCP JSON-RPC 2.0 surface generated from <code>curvebook-mcp</code>: <strong>{}</strong> core tools, <strong>{}</strong> interactive <code>gui</code> tools, <strong>{}</strong> dynamic <code>CommandGroup</code> toolsets, resources, and prompts.</p>\n<p>See <a href=\"../automation/mcp.html\">MCP server reference</a> for transport framing and live attachment details.</p>",
        core_tools.len(),
        gui_tools.len(),
        groups.len()
    );
    p.heading(2, "core-tools", "Core MCP Tools");
    core_tools.iter().for_each(|t| render_mcp_tool_card(t, "MCP Core Tool", &mut p, expected));
    p.heading(2, "mcp-toolsets", "Dynamic CommandGroup Toolsets");
    for group in groups {
        let group_tools = list_tools_for_group(*group);
        p.heading(3, &format!("mcp-toolset-{}", group.as_str()), &format!("Toolset: {} ({})", group.as_str(), group_tools.len()));
        group_tools.iter().for_each(|t| render_mcp_tool_card(t, &format!("MCP Toolset ({})", group.as_str()), &mut p, expected));
    }
    p.heading(2, "gui-toolset", "Interactive GUI Toolset (gui)");
    gui_tools.iter().for_each(|t| render_mcp_tool_card(t, "MCP GUI Tool", &mut p, expected));

    p.heading(2, "mcp-resources", "Resource URI Schemes");
    let mut sample_resources: Vec<ResourceDescriptor> = Vec::new();
    if let Ok(mut doc) = curvebook_doc::ProjectDocument::new("Sample") {
        if let Ok(xy) = curvebook_doc::XyTable::new(SubcolumnMode::Single, 1, 2)
            && let Ok(ds) = curvebook_doc::DataSheet::new("data-1", "Data 1", curvebook_doc::TableArchetype::Xy(xy))
        {
            let _ = doc.add_data_sheet(ds);
        }
        sample_resources = list_resources(&doc);
    }
    p.table(&["URI Scheme", "MIME Type", "Sample Descriptor"], |p| {
        for r in &sample_resources {
            p.tr(None, &[&code(&r.uri), &code(&r.mime_type), &format!("{} — {}", eh(&r.name), eh(&r.description))]);
        }
        p.body.push_str("<tr><td><code>result://&lt;id&gt;</code></td><td><code>application/json</code></td><td>Serialized computed <code>ResultSheet</code> tabs and diagnostics</td></tr>\n");
    });

    p.heading(2, "mcp-prompts", "Built-in Workflow Prompts");
    for pr in list_prompts() {
        let anchor = p.record(&mut expected.mcp_prompts, format!("mcp-prompt-{}", pr.name), pr.name.clone(), "MCP Prompt");
        let heading_html = match pr.title.as_deref().filter(|t| !t.trim().is_empty()) {
            Some(title) => format!("<code>{}</code> — {}", eh(&pr.name), eh(title)),
            None => format!("<code>{}</code>", eh(&pr.name)),
        };
        let _ = writeln!(
            p.body,
            "<div class=\"entry-card\" id=\"{anchor}\" tabindex=\"-1\">\n  <h4>{heading_html}</h4>\n  <p>{}</p>",
            eh(&pr.description)
        );
        if !pr.arguments.is_empty() {
            p.body.push_str("  <ul>\n");
            for a in &pr.arguments {
                let _ = writeln!(
                    p.body,
                    "    <li><code>{}</code> ({}): {}</li>",
                    eh(&a.name),
                    if a.required { "required" } else { "optional" },
                    eh(&a.description)
                );
            }
            p.body.push_str("  </ul>\n");
        }
        let req = serde_json::to_string(&serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "prompts/get", "params": {"name": pr.name}}))
            .unwrap_or_else(|_| String::from("{}"));
        let _ = writeln!(p.body, "  <pre><code class=\"language-json\">{}</code></pre>\n</div>", eh(&req));
    }
    p.finish()
}

fn render_mcp_tool_card(tool: &ToolDefinition, az_category: &str, p: &mut PageBuilder<'_>, expected: &mut ExpectedCoverage) {
    let anchor = p.record(&mut expected.mcp_tools, format!("mcp-tool-{}", tool.name), tool.name.clone(), az_category);
    let ann = &tool.annotations;
    let req = serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": tool.name, "arguments": minimal_example_args(&tool.input_schema)}});
    let content = if matches!(tool.name.as_str(), "render_preview" | "ui_screenshot") {
        serde_json::json!([{"type": "image", "data": "<base64-png>", "mimeType": "image/png"}, {"type": "text", "text": "{...}"}])
    } else {
        serde_json::json!([{"type": "text", "text": "{...}"}])
    };
    let resp = serde_json::json!({"jsonrpc": "2.0", "id": 1, "result": {"content": content, "isError": false, "structuredContent": {}}});
    let heading_html = match tool.title.as_deref().filter(|t| !t.trim().is_empty()) {
        Some(title) => format!("<code>{}</code> — {}", eh(&tool.name), eh(title)),
        None => format!("<code>{}</code>", eh(&tool.name)),
    };
    let defaults_html = render_schema_parameter_defaults(&tool.input_schema);
    let output_schema_html = match tool.output_schema.as_ref() {
        Some(schema) => format!(
            "\n  <p><strong>Output schema:</strong></p>\n  <pre><code class=\"language-json\">{}</code></pre>",
            eh(&serde_json::to_string_pretty(schema).unwrap_or_else(|_| String::from("{}")))
        ),
        None => String::new(),
    };
    let _ = writeln!(
        p.body,
        "<div class=\"entry-card\" id=\"{anchor}\" tabindex=\"-1\">\n  <h4>{heading_html}</h4>\n  <p>{}</p>\n  <div class=\"badge-row\">\n    <span class=\"badge\">readOnlyHint: {}</span>\n    <span class=\"badge\">destructiveHint: {}</span>\n    <span class=\"badge\">idempotentHint: {}</span>\n    <span class=\"badge\">openWorldHint: {}</span>\n  </div>{defaults_html}\n  <p><strong>Input schema:</strong></p>\n  <pre><code class=\"language-json\">{}</code></pre>{output_schema_html}\n  <p><strong>Single-call request / response syntax:</strong></p>\n  <pre><code class=\"language-json\">{}</code></pre>\n  <pre><code class=\"language-json\">{}</code></pre>\n</div>",
        eh(&tool.description),
        ann.read_only_hint,
        ann.destructive_hint,
        ann.idempotent_hint,
        ann.open_world_hint,
        eh(&serde_json::to_string_pretty(&tool.input_schema).unwrap_or_else(|_| String::from("{}"))),
        eh(&serde_json::to_string(&req).unwrap_or_else(|_| String::from("{}"))),
        eh(&serde_json::to_string(&resp).unwrap_or_else(|_| String::from("{}"))),
    );
}

fn minimal_example_args(schema: &serde_json::Value) -> serde_json::Value {
    let mut map = serde_json::Map::new();
    let reqs = schema.get("required").and_then(serde_json::Value::as_array).into_iter().flatten().filter_map(serde_json::Value::as_str);
    if let Some(props) = schema.get("properties").and_then(serde_json::Value::as_object) {
        for req in reqs {
            if let Some(prop) = props.get(req) {
                let sample = match prop.get("enum").and_then(serde_json::Value::as_array).and_then(|a| a.first()) {
                    Some(v) if v.as_str() != Some("prism") => v.clone(),
                    _ => match prop.get("type").and_then(serde_json::Value::as_str) {
                        Some("boolean") => serde_json::Value::Bool(true),
                        Some("integer") => serde_json::json!(1),
                        Some("number") => serde_json::json!(1.0),
                        Some("array") => serde_json::json!([]),
                        Some("object") => serde_json::json!({}),
                        _ => serde_json::Value::String(format!("<{req}>")),
                    },
                };
                map.insert(req.to_owned(), sample);
            }
        }
    }
    serde_json::Value::Object(map)
}

pub(super) fn build_cli_page(az: &mut Vec<AzEntry>, expected: &mut ExpectedCoverage) -> RegistryPageSpec {
    let mut p = PageBuilder::new(
        "registry/cli.html",
        "CLI subcommands and flags registry",
        "Generated subcommand usage, flags, defaults, and exit codes for curvebook-cli.",
        16_384,
        az,
    );
    let _ = writeln!(
        p.body,
        "<p class=\"lead\">Typed command and flag catalog shared between <code>curvebook-cli --help</code> and this manual page (<strong>{}</strong> subcommands, <strong>{}</strong> exit codes).</p>\n<p>See <a href=\"../automation/cli.html\">CLI reference</a> for direct command flag mapping rules and error envelopes.</p>",
        cli_catalog::CLI_COMMANDS.len(),
        cli_catalog::CLI_EXIT_CODES.len()
    );
    p.heading(2, "cli-global-flags", "Global Options");
    p.table(&["Flags", "Default", "Description"], |p| {
        for opt in cli_catalog::CLI_GLOBAL_FLAGS {
            let label = opt.short.map_or_else(|| opt.long.to_owned(), |s| format!("{s}, {}", opt.long));
            p.tr(None, &[&code(&label), &escape_inline_backticks(opt.default_value), &escape_inline_backticks(opt.description)]);
        }
    });
    p.heading(2, "cli-subcommands", "Subcommands");
    for cmd in cli_catalog::CLI_COMMANDS {
        let anchor = p.record(&mut expected.cli_commands, format!("cli-{}", cmd.id), format!("curvebook-cli {}", cmd.id), "CLI Subcommand");
        let _ = writeln!(
            p.body,
            "<div class=\"entry-card\" id=\"{anchor}\" tabindex=\"-1\">\n  <h3><code>{}</code></h3>\n  <p>{}</p>\n  <pre><code class=\"language-sh\">curvebook-cli {}</code></pre>",
            eh(cmd.id),
            escape_inline_backticks(cmd.summary),
            eh(cmd.usage_line)
        );
        if !cmd.positionals.is_empty() {
            p.table(&["Argument", "Required", "Description"], |p| {
                for pos in cmd.positionals {
                    p.tr(None, &[&code(pos.syntax), if pos.required { "required" } else { "optional" }, &escape_inline_backticks(pos.description)]);
                }
            });
        }
        if !cmd.flags.is_empty() {
            p.table(&["Flag", "Default", "Description"], |p| {
                for f in cmd.flags {
                    let mut label = f.short.map_or_else(|| f.long.to_owned(), |s| format!("{s}, {}", f.long));
                    if let Some(ph) = f.value_placeholder {
                        label.push(' ');
                        label.push_str(ph);
                    }
                    p.tr(None, &[&code(&label), &escape_inline_backticks(f.default_value), &escape_inline_backticks(f.description)]);
                }
            });
        }
        p.body.push_str("</div>\n");
    }
    p.heading(2, "cli-exit-codes", "Exit Codes");
    p.table(&["Code", "Constant", "Condition"], |p| {
        for ec in cli_catalog::CLI_EXIT_CODES {
            p.tr(None, &[&format!("<code>{}</code>", ec.code), &code(ec.name), &escape_inline_backticks(ec.meaning)]);
        }
    });
    p.finish()
}
