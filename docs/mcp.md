# MCP Server: Source Builds & Internals (`curvebook-mcp`)

> **Who this page is for.** Contributors and people running CurveBook from a source checkout. To connect an AI assistant to an installed release, follow the [beginner's guide](mcp-for-beginners.md). The published [MCP server reference](reference/automation/mcp.md) is the canonical description of transports, attachment modes, tools, resources, and error payloads, and the [troubleshooting page](reference/troubleshooting.md#mcp-connection) covers connection problems. This page adds source builds, client configuration presets, and implementation detail.

`curvebook-cli mcp` runs a stdio [Model Context Protocol (MCP)](https://modelcontextprotocol.io/) server (`crates/mcp`) over an in-memory headless `curvebook-engine` session by default, or attached over loopback TCP (`127.0.0.1:<port>`) to a running `curvebook --control <port>` instance via `curvebook-cli mcp --control-port <port>` ([`control-protocol.md`](control-protocol.md)). By default `curvebook --control <port>` runs headless; pass the opt-in `--window` flag (`curvebook --control <port> --window`) to attach a visible desktop window sharing the same live `UiApp` / `Session` (`R7.3`).

> Related specifications: [`commands.md`](commands.md), [`gui-workflows.md`](gui-workflows.md), [`control-protocol.md`](control-protocol.md), [`scripting-and-automation.md`](implementation/scripting-and-automation.md) · Beginner guide: [`mcp-for-beginners.md`](mcp-for-beginners.md) · Project overview: [`README.md`](../README.md) · Live test & command counts: [`STATUS.md`](STATUS.md)

## Building & Running from Source

To build the standalone release binary from a checkout:

```sh
cargo build --release -p curvebook-cli
```

This creates `./target/release/curvebook-cli` (`.\target\release\curvebook-cli.exe` on Windows). You can also install onto `PATH` via `cargo install --path apps/curvebook-cli` or run directly via `cargo run -q -p curvebook-cli -- mcp`.

### MCP Client Presets

Always pass the **absolute path** to `curvebook-cli` and an existing `--workdir` folder so file I/O is confined by `WorkdirGuard`:

```json
{
  "mcpServers": {
    "curvebook": {
      "command": "/absolute/path/to/curvebook/target/release/curvebook-cli",
      "args": ["mcp", "--workdir", "/path/to/your/data-folder"]
    }
  }
}
```

For live attachment to a shared visible desktop window (`curvebook --control 9123 --window`; omit `--workdir` because `--workdir` and `--control-port` / `CURVEBOOK_CONTROL_PORT` are mutually exclusive and exit with code `2`):

```json
{
  "mcpServers": {
    "curvebook": {
      "command": "/absolute/path/to/curvebook-cli",
      "args": ["mcp", "--control-port", "9123"]
    }
  }
}
```

### Quick Smoke Check (stdio JSON-RPC)

Send newline-delimited JSON-RPC over stdin (CurveBook also auto-detects `Content-Length` framing) to verify `initialize`, `ping`, `tools/list`, or an atomic Welch's *t*-test `command_batch`:

```sh
./target/release/curvebook-cli mcp <<'EOF'
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05"}}
{"jsonrpc":"2.0","method":"notifications/initialized"}
{"jsonrpc":"2.0","id":2,"method":"ping"}
{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"command_batch","arguments":{"atomic":true,"commands":[{"command_id":"sheet.createData","params":{"sheet_id":"assay","kind":"Column","rows":3,"cols":2}},{"command_id":"table.setTitles","params":{"sheet_id":"assay","titles":["Control","Treated"]}},{"command_id":"table.paste","params":{"sheet_id":"assay","start_row":0,"start_col":0,"text":"10\t20\n11\t22\n12\t24"}},{"command_id":"stats.run","params":{"source_sheet_id":"assay","sheet_id":"ttest","kind":"welch_t"}}]}}}
EOF
```

Expected: `ping` returns `{}` and the `stats.run` step (`"index":3`) reports `"status":"UpToDate"`, with `payload.scalars.t.value` = `-8.520563361656317` and `payload.scalars.PValue.value` = `0.003659955583682645` (compare numerically; the last digits can vary with float formatting).

## Protocol & Wire Framing

Canonical wire framing, handshake revisions, method inventory, auth flags, timeouts, and tool/resource/prompt tables live in the published [MCP server reference](reference/automation/mcp.md). Contributor implementation notes:

- **Transport (`crates/mcp/src/protocol.rs`):** Default headless `curvebook-cli mcp` opens no network sockets; loopback TCP (`127.0.0.1`) is used only when `--control-port` or `CURVEBOOK_CONTROL_PORT` is supplied.
- **Rust constants:** `MAX_REQUEST_BYTES = 16 MiB` (`MAX_DRAIN_BYTES = 64 MiB`), `MAX_HEADER_LINE_BYTES = 8 KiB`, `MAX_HEADER_COUNT = 32`, and `MAX_BATCH_LEN = 256`.
- **Cancellation:** In single-threaded stdio mode, `notifications/cancelled` pre-cancels matching request IDs queued later in a JSON-RPC batch and signals cooperative cancellation via the in-process `CancellationRegistry`.

### Module Overview (`crates/mcp/src/`)

- `protocol/` (`mod.rs`, `framing.rs`, `queue.rs`, `live_resources.rs`, `tasks.rs`): Stdio JSON-RPC transport (NDJSON & `Content-Length` auto-detection), MCP 2.0 (`2026-07-28`) stateless per-request `_meta` versioning (`-32022`), `server/discover`, `initialize` backwards compatibility (`2024-11-05`–`2025-11-25`) and `serverInfo.icons`, optional `io.modelcontextprotocol/tasks` async task manager (`tasks/get`, `tasks/cancel`), method dispatch (including `completions/complete` and `logging/setLevel`), live notification sink for streaming mid-flight `notifications/progress` and `notifications/message` on the active framing mode, and `notifications/resources/list_changed` emission when headless tool calls modify the sheet inventory.
- `completions.rs`: `completions/complete` handler for `ref/prompt` arguments (active sheet/graph IDs and prompt enum values) and `ref/resource` URI templates (`sheet://{id}`, `result://{id}`, `graph://{id}`), with case-insensitive prefix filtering capped at 100 values.
- `resources.rs`: `sheet://`, `result://`, and `graph://` resource descriptors and templates with `title` metadata, text + base64 `blob` `ResourceContent`, and `graph://{id}` rendering (`?format=png` base64 blob default, `?format=svg` text, `?dpi=18..=600` defaulting to `144`).
- `prompts.rs`: Guided scientific workflow prompts (`dose_response_curve_fit`, `choose_two_group_test`, `publication_figure_checklist`, `anova_multiple_comparisons`, `survival_kaplan_meier`, `microplate_dose_response`, `import_and_audit_legacy_file`) with `title` metadata and strict argument validation.
- `tools/` (`mod.rs`, `catalog.rs`, `dispatch.rs`, `gui_tools.rs`), `toolsets.rs`, `formats.rs`, `ui_catalog.rs`, `errors.rs`: Core tools with `title` and `outputSchema`, progressive `CommandGroup` and `gui` toolsets, `McpLogLevel` (RFC 5424) and `_meta.progressToken` state on `McpServerState`, and streaming progress/log notifications from `command_batch`, `export`, `render_preview`, and `open_file`.

## Modes & Reach

The desktop application (`curvebook`) provides the declarative `egui 0.37` desktop workspace ([`evidence/user-interface.md`](evidence/user-interface.md); Beta scope and platform notes in [`Beta known issues`](https://curvebook.org/manual/latest/troubleshooting.html#known-issues)), while `curvebook-cli mcp` exposes the full programmatic and AI-assistant automation surface over stdio (the WebAssembly browser bundle `curvebook-web` is unscheduled, [`R11`](ROADMAP.md#r11-usable-browser-app)).

| Mode | Reach |
|---|---|
| `curvebook-cli mcp` (default, headless) | Every registered engine command in `cmd::registry()` through `command_run`, `command_batch` (with `atomic: true` snapshot rollback), and per-command toolset tools, plus `doc_inspect`, `open_file`, `save_file`, `render_preview`, `export`, `sheet://` / `result://` / `graph://` resources, guided prompts, `completions/complete`, and streaming progress/logging notifications. UI-only `ui.*` commands report `"available": false`, `"requires_live_attach": true` in `command_list` and return `ErrorCode::Conflict` if called; the opt-in `gui` tools also return `Conflict` unless `--control-port` is active. |
| `curvebook-cli mcp --control-port <port>` | Same toolset surface forwarded over `127.0.0.1:<port>` to a running `curvebook --control <port>` instance (headless by default, or `curvebook --control <port> --window` for a shared visible desktop window), enabling the synced `ui.*` UI commands and the opt-in `gui` tools against the live `UiApp` session. |

## Status & Current Limitations

- **Verified stdio parity (`R7.3`):** Headless `command_run` / `command_batch` / `open_file` / `save_file` / `export` / `render_preview`, `WorkdirGuard` path containment, standalone *P*-value stack adjustment (`stats.pvalueStack`), Compact Letter Display (`graph.setCompactLetterDisplay`), and opt-in `curvebook --control <port> --window` shared desktop sessions are verified end to end over spawned `curvebook-cli mcp` stdio JSON-RPC subprocesses.
- **Desktop GUI & live-attach (`R10`, [`Beta known issues`](https://curvebook.org/manual/latest/troubleshooting.html#known-issues)):** The `curvebook` desktop application renders the declarative `egui 0.37` desktop workspace ([`evidence/user-interface.md`](evidence/user-interface.md)), and `curvebook --control <port> --window` attaches a visible desktop window synchronized with loopback control/MCP requests on the same live `UiApp` / `Session`. In parallel, the opt-in `gui` MCP toolset drives `UiApp` through the semantic harness (`crates/ui-egui/src/{inspect.rs, egui_shell/inspect_bridge.rs}`). Browser delivery is unscheduled ([`R11`](ROADMAP.md#r11-usable-browser-app)).
- **Headless UI commands:** In default headless `curvebook-cli mcp`, desktop `ui.*` commands report `"available": false` and require `--control-port <port>` attached to a running `curvebook --control <port>` process.
- **Live-attach `command_batch` rollback:** Both headless and `--control-port` live-attach modes support `"atomic": true` snapshot rollback; in `--control-port` live-attach mode, atomic `command_batch` delegates to the desktop host's atomic `command.batch` RPC (restoring the session and UI shell snapshot on failure; earlier filesystem writes cannot be unlinked and report `filesystem_side_effects_persisted: true`).
- **Deferred QoL items:** `QOL-10`, `QOL-11`, `QOL-13`, and `QOL-15` remain deferred without scheduled milestones (archived in git history).

## CLI Flags, `WorkdirGuard` & Live-Attach Routing

```text
curvebook-cli mcp [--control-port <1..=65535>] [--workdir <dir>] [--automation-read-root <dir>]... [--automation-write-root <dir>]... [--control-token-file <path>]
```

- `--workdir <dir>` canonicalizes an existing accessible directory via `WorkdirGuard` (`crates/platform/src/path_guard.rs`) and confines `open_file`, `save_file`, `export`, `ui_screenshot` `path`, `ui_invoke_menu` `params`, recursive `PATH_PARAM_KEYS` inside `command_run` / `command_batch` (leaving inline `csv` text untouched), and stored `ExternalDelimitedFile` link refreshes during `project.recalculate`. Escapes fail with `ErrorCode::PathEscape` (`"path_escape"`, `category: "policy"`).
- `--automation-read-root <dir>` and `--automation-write-root <dir>` (both repeatable) split read and write confinement into separate canonical root lists (`ExternalPathPolicy::SplitRoots`), e.g. granting an AI agent read-only access to raw data (`--automation-read-root /data/raw`) while confining all saves and exports to an output folder (`--automation-write-root /data/out`). Passing only `--automation-read-root` creates a strictly read-only session where all filesystem writes fail with `ErrorCode::PathEscape`. Mutually exclusive with `--workdir` and `--control-port`.
- **`--workdir` / `--automation-*-root` and `--control-port` are mutually exclusive:** combining them exits with code `2`, because CLI roots cannot confine file operations executed inside an external desktop host process.
- Connection troubleshooting lives once on the published [troubleshooting page](reference/troubleshooting.md#mcp-connection); full tool/resource/prompt tables live in [MCP server reference](reference/automation/mcp.md).

### Live-Attach & Shared-Window Mode (`--control-port` / `--window`)

- Pass `--control-port <port>` (or set `CURVEBOOK_CONTROL_PORT=<port>`, overridden by `--control-port`) to attach MCP to a running `curvebook --control <port>` instance over loopback `127.0.0.1:<port>`.
- **Headless vs. shared visible window (`--window`):**
  - `curvebook --control <port>` (default, `--window` omitted) runs headless for scripts and CI automation.
  - `curvebook --control <port> --window` (also compatible with `CURVEBOOK_CONTROL_PORT=<port>`) opens a visible `eframe`/`egui` desktop window sharing the same live `UiApp` / `Session` and crash-recovery WAL journal between interactive window input and remote MCP/control requests (`127.0.0.1:<port>` loopback-only via `validate_loopback_addr`; cannot be combined with `--headless-once`).
- **Authentication & timeouts:** Token discovery, CLI flags, environment variables (`CURVEBOOK_CONTROL_TOKEN`, `CURVEBOOK_CONFIG_DIR`, `CURVEBOOK_CONTROL_IO_TIMEOUT_MS`), and per-RPC timeout tiers are specified once in [MCP server reference § Attachment modes](reference/automation/mcp.md#attachment-modes-and-filesystem-policy) and [`control-protocol.md`](control-protocol.md).
- **Routing:** When attached, `doc_inspect`, `open_file`, `save_file`, `render_preview`, `export`, `command_list`, `command_run`, `command_batch`, `resources/list`, and `resources/read` operate against the attached `curvebook --control` session rather than a disconnected local `Session`. `--workdir` and `--control-port` (`CURVEBOOK_CONTROL_PORT`) are mutually exclusive and exit with code `2` if combined, because `--workdir` cannot confine file operations executed inside a live-attached desktop host.

## `gui` Toolset & `GuiSessionHost` (`R8.6`, `R7.3`)

Verified in `crates/mcp/src/{gui_tools.rs, tools/, protocol.rs}` and `apps/curvebook-cli/src/main.rs` (see [`gui-workflows.md`](gui-workflows.md)):

- **`GuiSessionHost` (`crates/mcp/src/tools/live_control.rs`, re-exported from `crates/mcp/src/tools/mod.rs`):** Trait (`call_gui`, plus optional `hosted_session` / `hosted_session_mut` / `sync_after_session_mutation`) implemented outside `crates/mcp` so MCP can drive an embedded `UiApp` without depending on `curvebook-ui-egui`. `McpServerState` routes all `7` `gui` tools (`GUI_TOOL_NAMES`: `ui_inspect`, `ui_screenshot`, `ui_pointer_gesture`, `ui_type_text`, `ui_press_key`, `ui_invoke_menu`, `ui_switch_tab`) either to an attached `GuiSessionHost` (`with_gui_host` / `set_gui_host`) or over loopback TCP via `--control-port <port>` (`with_control_port`, `run_stdio_with_control_port`). Calling a `gui` tool with neither returns `ErrorCode::Conflict`.
- **Canonical schemas & annotations:** Parameter schemas, annotations, and examples for the `7` `gui` tools are generated from `crates/mcp/src/tools/catalog.rs` into the published MCP Tools & Surface Registry (see [MCP server reference](reference/automation/mcp.md#core-tools-and-dynamic-toolsets)).

## UI Command Sync

Desktop UI commands declared in `crates/ui-egui/src/menus/ui_commands.rs` (`UI_COMMANDS`; live count in [`STATUS.md`](STATUS.md)) are mirrored into `crates/mcp/src/ui_catalog.rs` via `cargo xtask ui-commands` (enforced in CI with `cargo xtask ui-commands --check`) so `curvebook-mcp` never depends directly on `curvebook-ui-egui`.
