# MCP Server: Source Builds & Internals (`curvebook-mcp`)

> **Who this page is for.** Contributors and people running CurveBook from a source checkout. For user setup, see [Use CurveBook with an AI Assistant](mcp-for-beginners.md). For transports, attachment modes, CLI flags (`--workdir`, `--control-port`), wire framing, tools, resources, prompts, and troubleshooting, see the [MCP server reference](reference/automation/mcp.md) and [`control-protocol.md`](control-protocol.md).

## Building & Running from Source

```sh
cargo build --release -p curvebook-cli
```

This builds `./target/release/curvebook-cli` (`.\target\release\curvebook-cli.exe` on Windows). You can also install onto `PATH` with `cargo install --path apps/curvebook-cli` or run directly via `cargo run -q -p curvebook-cli -- mcp`.

## Module Overview (`crates/mcp/src/`)

- `protocol/` (`mod.rs`, `framing.rs`, `queue.rs`, `live_resources.rs`, `tasks.rs`): Stdio JSON-RPC transport (NDJSON & `Content-Length` auto-detection; loopback TCP only when `--control-port` is supplied), MCP 2.0 (`2026-07-28`) stateless `_meta` versioning, `server/discover`, `initialize` backwards compatibility, optional async task manager, method dispatch, and live progress/log/resource-list notifications.
- `completions.rs`: `completions/complete` handler for `ref/prompt` arguments and `ref/resource` URI templates (`sheet://`, `result://`, `graph://`), capped at 100 values.
- `resources.rs`: `sheet://`, `result://`, and `graph://` descriptors/templates with text + base64 PNG/SVG rendering.
- `prompts.rs`: Guided scientific workflow prompts with strict argument validation.
- `tools/` (`mod.rs`, `catalog.rs`, `dispatch.rs`, `args.rs`, `batch.rs`, `inspect.rs`, `live_control.rs`), `gui_tools.rs`, `toolsets.rs`, `formats/`, `ui_catalog` (re-exported from `curvebook-ui-nav::ui_commands`), `errors.rs`: Core tools (`outputSchema`, progressive `CommandGroup` and `gui` toolsets; calling an unknown tool or a tool in a disabled toolset returns JSON-RPC `-32602` / `ERR_INVALID_PARAMS` with an `enable_toolset` hint), `McpLogLevel` / `_meta.progressToken` state, and streaming notifications.

## `GuiSessionHost` & Live Desktop Attach

- **`GuiSessionHost` (`crates/mcp/src/tools/live_control.rs`, re-exported from `crates/mcp/src/tools/mod.rs`):** Trait (`call_gui`, plus optional `hosted_session` / `hosted_session_mut` / `sync_after_session_mutation`) implemented outside `crates/mcp` so MCP can drive an embedded `egui 0.38` `UiApp` without depending on `curvebook-ui-egui`.
- `McpServerState` routes the `7` opt-in `gui` tools (`ui_inspect`, `ui_screenshot`, `ui_pointer_gesture`, `ui_type_text`, `ui_press_key`, `ui_invoke_menu`, `ui_switch_tab`) to an attached `GuiSessionHost` or over loopback TCP via `--control-port <port>` (returning `ErrorCode::Conflict` if neither is active). See [`gui-workflows.md`](gui-workflows.md) for the semantic harness.
- **Filesystem confinement (`crates/platform/src/path_guard.rs`):** `--workdir <dir>` (`WorkdirGuard`) or repeatable `--automation-read-root <dir>` / `--automation-write-root <dir>` (`ExternalPathPolicy::SplitRoots`) confine headless file operations (mutually exclusive with each other and with `--control-port`, exiting with code `2`).

## UI Command Sync

Desktop UI commands declared in `crates/ui-nav/src/ui_commands/mod.rs` (`UI_COMMANDS`; live count in [`STATUS.md`](STATUS.md)) are single-sourced in L5 `curvebook-ui-nav` and re-exported by `curvebook-mcp` as `ui_catalog` so `curvebook-mcp` never depends directly on `curvebook-ui-egui`.
