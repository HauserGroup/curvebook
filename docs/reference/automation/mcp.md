# MCP server reference

<!-- Audience: Tier 2 Technical Reference (reference) — JSON-RPC wire framing, attachment flags, tool annotations, resource URIs, and error payloads belong here; keep ../../mcp-for-beginners.md concise for scientists. -->

CurveBook's MCP server lets an MCP client, such as an AI assistant, run calculations, build graphs, inspect projects, and automate the user interface through the Model Context Protocol (MCP, JSON-RPC 2.0). The server communicates over stdio. It can work on files without a desktop window, or attach to a running desktop window that was started with `--control <port>`.

For one-click Claude Desktop setup and example prompts, see [Using CurveBook with your AI assistant](../../mcp-for-beginners.md). The generated [MCP Tools & Surface Registry](../registry/mcp-tools.html) and [Engine Command Registry](../registry/commands.html) contain the complete tool schemas, annotations, prompts, and resources.

## Inspect a result in one call {#inspect-result-one-call}

- Call `run_command` with `{"command_id":"result.generateReport","params":{"result_sheet_id":"<id>","format":"markdown","include_audit":true}}`.
- Or enable the `analysis` toolset and call `result_generate_report` directly with `{"result_sheet_id":"<id>","format":"markdown","include_audit":true}`.
- Returns a single-call Markdown summary of what ran, settings, sample sizes/exclusions, result tables, assumption checklist, and pre-flight audit notices.

## Manual client setup {#manual-setup}

To configure an MCP client manually, point it at `curvebook-cli mcp` with `--workdir` set to your data folder.

### Claude Desktop, Cursor, and Windsurf (JSON)

In Claude Desktop, open **Settings**, choose **Developer**, and click **Edit Config**. In Cursor, Windsurf, or other MCP apps, open the app's MCP settings (`mcp.json`). Add this entry, replacing `YOURNAME` and the folder path with your own:

```json
{
  "mcpServers": {
    "curvebook": {
      "command": "/Applications/CurveBook.app/Contents/MacOS/curvebook-cli",
      "args": ["mcp", "--workdir", "/Users/YOURNAME/Documents/MyResearchData"]
    }
  }
}
```

Use the `command` path for your operating system:

```text
macOS:   /Applications/CurveBook.app/Contents/MacOS/curvebook-cli
Windows: C:\Users\YOURNAME\AppData\Local\Programs\CurveBook\curvebook-cli.exe
Linux:   /home/YOURNAME/.local/bin/curvebook-cli
```

- **Windows:** Write each backslash twice (`\\`) in JSON, and type your real username instead of environment variables.
- **Linux:** Run `./install.sh` from the unpacked `.tar.gz` archive (or point `command` directly at `<unpacked-folder>/bin/curvebook-cli`; see [CLI install locations](cli.md#install-locations)).
- **FreeBSD or source builds:** See [CLI install locations](cli.md#install-locations) or the [developer MCP guide](../../mcp.md).

Save the file, then fully quit and reopen your AI app.

### ChatGPT and Codex {#chatgpt-work-and-codex}

Add CurveBook in the ChatGPT desktop app's MCP settings, or add this block to `~/.codex/config.toml` (on Windows, `%USERPROFILE%\.codex\config.toml`):

```toml
[mcp_servers.curvebook]
command = "/Applications/CurveBook.app/Contents/MacOS/curvebook-cli"
args = ["mcp", "--workdir", "/Users/YOURNAME/Documents/MyResearchData"]
```

Use the path for your operating system from above. On Windows, single quotes like `'C:\Users\YOURNAME\...'` let you write single backslashes. Save and restart the app.

## Transports and wire framing

`curvebook-cli mcp` reads and writes JSON-RPC 2.0 messages on standard input and standard output. It accepts two framing modes:

- NDJSON framing: One compact UTF-8 JSON object per line, ending with `\n`.
- Content-Length framing: A `Content-Length: <n>\r\n\r\n` header, followed by `<n>` bytes of UTF-8 JSON.

The server detects the framing mode of each incoming request automatically. A message larger than 16 MiB returns JSON-RPC error `-32600` (invalid request); the reader then discards up to 64 MiB of input to find the next message boundary. A batch request array must contain 1 to 256 elements, and an empty or larger batch also returns `-32600`. The server supports MCP `2026-07-28` (stateless per-request `_meta["io.modelcontextprotocol/protocolVersion"]` and `server/discover`) alongside legacy stateful `initialize` revisions `2024-11-05`, `2025-03-26`, `2025-06-18`, and `2025-11-25` (falling back to `2025-11-25` for unknown revisions during `initialize`). When a request carries an unsupported `_meta["io.modelcontextprotocol/protocolVersion"]`, the server returns JSON-RPC error `-32022` (`UnsupportedProtocolVersion`) with `data.requested` and `data.supported`.

The server supports these JSON-RPC methods: `server/discover`, `initialize`, `shutdown`, `ping`, `notifications/initialized`, `notifications/cancelled`, `tools/list`, `tools/call`, `tasks/get`, `tasks/cancel`, `resources/list`, `resources/templates/list`, `resources/read`, `prompts/list`, `prompts/get`, `completions/complete`, and `logging/setLevel`. The server also emits `notifications/tools/list_changed`, `notifications/resources/list_changed`, `notifications/progress`, and `notifications/message`. After `shutdown`, further operational requests return `-32600` and any active async tasks are cooperatively cancelled. In stdio mode, `notifications/cancelled` cancels requests that are queued later in the same batch and signals operations that are already running in the process.

Stateless `2026-07-28` clients may call `server/discover` without a prior `initialize` handshake to inspect `supportedVersions`, `capabilities` (including the opt-in `io.modelcontextprotocol/tasks` extension), `serverInfo`, `_meta["io.modelcontextprotocol/serverInfo"]`, `instructions`, `ttlMs`, and `cacheScope`.

Opt-in async task execution is available in headless mode for `run_command_batch` and statistical, fitting, transform, and analysis commands when a `tools/call` request declares `_meta["io.modelcontextprotocol/clientCapabilities"]["extensions"]["io.modelcontextprotocol/tasks"]` (or a `task` object). A batch that includes a file-writing or process-launching step (such as `project.save` or `export.*`) runs synchronously instead, because cancelling a task cannot undo a written file. When async execution runs, the server returns `CreateTaskResult` (`resultType: "task"`, `taskId`, `status: "working"`, `ttlMs`, `pollIntervalMs`), which clients poll with `tasks/get` and can cancel cooperatively with `tasks/cancel`. Synchronous `tools/call` and mid-flight `notifications/progress` remain the default when the tasks extension is not requested.

An example `initialize` request and its response:

```json
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"client","version":"1.0.0"}}}
```

```json
{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2025-11-25","capabilities":{"tools":{"listChanged":true},"resources":{"subscribe":false,"listChanged":true},"prompts":{"listChanged":false},"completions":{},"logging":{}},"serverInfo":{"name":"curvebook","title":"CurveBook","version":"<version>","description":"...","websiteUrl":"https://curvebook.org","icons":[{"src":"<embedded-png-data-uri>","mimeType":"image/png","sizes":["64x64"]}]},"instructions":"..."}}
```

`serverInfo.icons` embeds an offline 64×64 PNG data URI (`image/png`) with no external network fetches.

## Attachment modes and filesystem policy

| Mode | Command syntax | Session backing |
|---|---|---|
| Headless stdio | `curvebook-cli mcp [--workdir <dir>] [--automation-read-root <dir>]... [--automation-write-root <dir>]...` | In-process engine session |
| Live-attach stdio | `curvebook-cli mcp --control-port <port>` | Attached desktop on `127.0.0.1:<port>` |

In headless mode, pass `--workdir <dir>` to keep all reads, saves, exports, and links to external delimited files and `.xlsx` workbooks inside `<dir>`. For finer permissions, pass repeatable `--automation-read-root <dir>` and `--automation-write-root <dir>` flags instead (for example, granting read-only access to raw data while confining saves and exports to a separate output folder; passing only `--automation-read-root` makes the session read-only). Any path outside the configured roots fails with `path_escape`.

Do not combine `--workdir` with `--automation-*-root`, or combine any filesystem-root flag with `--control-port` (or `CURVEBOOK_CONTROL_PORT`). CLI root flags cannot restrict file operations inside a live-attached desktop process, so invalid combinations exit immediately with code 2.

Live-attach mode uses these flags and environment variables:

- `--control-port <port>` / `CURVEBOOK_CONTROL_PORT`: The loopback TCP control port, from `1` to `65535`. The command-line flag takes precedence over the environment variable.
- `--control-token-file <path>` / `CURVEBOOK_CONTROL_TOKEN`: The bearer token for authentication. Pass a private token file (`0600` on Unix) via `--control-token-file <path>`, set `CURVEBOOK_CONTROL_TOKEN`, or let the server find the token automatically in the `control-<port>.token` file that `curvebook --control <port>` writes for each port. Passing a raw `--control-token` argument on the command line is rejected. Note that environment variables avoid cross-user `argv` exposure in process listings, but do not protect a secret from hostile processes running under the same user account.
- `CURVEBOOK_CONFIG_DIR`: Changes the configuration folder in which the server looks for `control-<port>.token`.
- `CURVEBOOK_CONTROL_IO_TIMEOUT_MS`: The read and write timeout for the loopback TCP connection, in milliseconds (`100` to `600000`). By default, the timeout is 30 s for standard requests and 120 s for heavy commands (`doc.export`, `command.batch`, `engine.execute`, imports, and renders). Opening the TCP connection always uses a fixed 2 s timeout.

## Core tools and dynamic toolsets

When the server starts in normal mode, `tools/list` immediately offers the core MCP tools: `create_project`, `inspect_project`, `audit_project`, `open_file`, `save_file`, `export_file`, `render_preview`, `list_commands`, `run_command`, `run_command_batch`, `list_toolsets`, and `enable_toolset` (legacy names `doc_inspect`, `export`, `command_list`, `command_run`, and `command_batch` remain accepted as backwards-compatible `tools/call` aliases). Each `run_command_batch` call accepts up to 1,000 command steps. Use `list_commands` with `run_command` / `run_command_batch` by default; to load typed per-command engine tools for a command group, or to switch the `gui` toolset on or off, call `list_toolsets` and `enable_toolset`. The server then sends `notifications/tools/list_changed`.

`audit_project` runs read-only pre-flight statistical and data-hygiene checks across the active project without mutating document or dirty state. It reuses stored diagnostic checklists, transform ancestry, analysis specifications, and cell exclusion records, lists uncomputed, stale, failed, or non-recomputed imported sheets with `"status": "partial"` in `partial_sheets`, and returns `{ project_title, schema_version, audited_result_sheets, partial_sheets, findings, warning_count, info_count, rules_checked, summary }`.

### Core tool defaults {#core-tool-defaults}

| Tool | Key default parameters |
|---|---|
| `create_project` | `title`: `"Untitled Project"`; `discard_unsaved`: `true` (pass `false` to refuse when unsaved edits exist). |
| `inspect_project` | `include_cells`: `false`; `detail`: `"standard"`; `sections`: all overview sections; `max_rows`: `100`; `max_scalars`: `2048`. |
| `audit_project` | Takes no parameters (`{}`); read-only and idempotent. |
| `open_file` | `append`: `false` (replaces active project); `target_kind`: `"xy"` for CSV/TSV, auto-inferred for `.xlsx`; `subcolumn_mode`: `"single"`; `list_sheets`: `false`; `has_header`: `true`; `has_row_titles`: `false`. |
| `save_file` | `path`: active project's current `file_path`; `format`: inferred from extension; `overwrite`: `false`. |
| `list_commands` | `detail`: `"compact"`; `include_schemas`: `false` (`true` when `command_id` or `detail: "full"` is set); `include_ui`: `true`; `ui_only`: `false`. |
| `run_command` | `params`: `{}`. |
| `run_command_batch` | `atomic`: `false` (keeps earlier in-memory mutations on error; pass `true` to roll back in-memory state on failure). |
| `render_preview` | `sheet_id`: active or first graph/layout; `dpi`: `144`; pixel dimensions capped to preview limits. |
| `export_file` | `sheet_id`: active or first matching sheet; `dpi`: `300` (with strict pixel limits); `tiff_compression`: `"deflate"`; `transparent_bg`: `false`; `grayscale`: `false`; `jpeg_quality`: `92`; `pdf_color_space`: `"srgb"`; `pdf_version`: `"1.7"`; `svg_precision`: `3`; `pretty`: `true`; `tidy`: `true` on result sheets when `tab_id` is omitted (`false` on data sheets or when `tab_id` is supplied). |
| `list_toolsets` | `include_tools`: `true`; `detail`: `"compact"`. |
| `enable_toolset` | `enabled`: `true`. |

Every tool exposes a human-readable `title` alongside `name` and `description`, and each core tool declares a JSON Schema `outputSchema` describing its `structuredContent` response envelope. Every tool also carries the standard MCP annotations, which CurveBook derives from the effects of the underlying command:

- `readOnlyHint`: `true` when the tool leaves documents, UI state, toolsets, files, and processes unchanged.
- `destructiveHint`: `true` when the tool may discard data or overwrite files on disk.
- `idempotentHint`: `true` when repeating the call with identical parameters produces the same state.
- `openWorldHint`: `true` when the tool reads or writes files or launches a process, and `false` for tools that work only in memory. CurveBook never makes outbound network requests.

An example `tools/call` request for `inspect_project` and its response:

```json
{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"inspect_project","arguments":{}}}
```

```json
{"id":2,"jsonrpc":"2.0","result":{"content":[{"text":"{\"analyses\":[],\"dirty\":false,\"file_path\":null,\"graphs\":[],\"layouts\":[],\"schema_version\":19,\"sheets\":{\"data\":[],\"info\":[]},\"title\":\"Untitled Project\",\"total_sheet_count\":0,\"variables\":{\"result_scalars\":[]}}","type":"text"}],"isError":false,"structuredContent":{"analyses":[],"dirty":false,"file_path":null,"graphs":[],"layouts":[],"schema_version":19,"sheets":{"data":[],"info":[]},"title":"Untitled Project","total_sheet_count":0,"variables":{"result_scalars":[]}}}}
```

In `--control-port` live-attach mode, `inspect_project` without a `sheet_id` returns `mode: "live_attach"`, `control_port`, a `snapshot` of the live desktop, and the project summary fields (passing `include_cells` without `sheet_id` is rejected as an invalid parameter). With a `sheet_id`, `inspect_project` returns the details of that sheet, including optional `include_cells` previews, together with `mode` and `control_port`.

The [MCP Tools & Surface Registry](../registry/mcp-tools.html) lists the exact schemas, annotations, and request and response examples for every core tool, every command-group toolset, and every `gui` tool.

## Files: create, open, save, and export

- `create_project` starts a new blank project, closing and discarding any active in-memory project (pass `discard_unsaved: false` to refuse when the active project has unsaved changes).
- `open_file` opens or imports `.curvebook`, `.curvebook.d`, `.cbtemplate`, `.pzfx` files, `.prism` files, `.xlsx`, `.csv`, and `.tsv`. By default it replaces the open project. Pass `append: true` to merge the incoming sheets into the open project instead; this is the same merge as **File › Merge Project…**.
- `save_file` persists native CurveBook projects and templates (`.curvebook`, `.curvebook.d`, or `.cbtemplate`). Native `.curvebook` and `.curvebook.d` saves update the project's file path and clear its unsaved-changes state; `.cbtemplate` writes leave session state unchanged.
- `export_file` writes a sheet or the whole project as `svg`, `pdf`, `emf`, `png`, `tiff`, `jpg`, `pptx`, `docx`, `csv`, `tsv`, `json`, or data-only `.pzfx` / `.prism` interchange files, either to disk (`output_path`) or inline in the response. Exporting never changes the project's own file path or its unsaved-changes state.

A `.pzfx` or `.prism` export contains only data tables and info sheets (plus data-sheet floating notes for `.prism`); analyses, graphs, and layouts stay in the `.curvebook` project. `.pzfx` export follows the structure of real `.pzfx` files, but it has not been tested in other applications.

## Resources, prompts, completions, and notifications

### Resources

- `resources/list`, `resources/templates/list`, `resources/read`: The server exposes `sheet://<id>` (`application/json`) for each project sheet, `result://<id>` (`application/json`) for each computed results sheet, and `graph://<id>` (`image/png` by default) for each graph or layout sheet, along with the URI templates `sheet://{id}`, `result://{id}`, and `graph://{id}`. Sheet ids containing URI delimiters (such as `?`, `#`, or `%`) are percent-encoded in listed URIs and decoded on read, so every listed URI reads back its own sheet. Resource and template entries include a human-readable `title`.
  - `sheet://` URIs accept `?max_rows=N`, `?tab_id=<id>`, and `?detail=summary|full` to keep responses small.
  - `result://` URIs accept `?include_curves=false` or `?detail=summary`, which omit dense arrays of fitted-curve points.
  - `graph://` URIs render the target graph or layout sheet. By default (`?format=png`), `resources/read` returns a base64-encoded `blob` with `mimeType: "image/png"`. Pass `?format=svg` for UTF-8 `text` with `mimeType: "image/svg+xml"`, and `?dpi=N` (`18`–`600`, default `144`) to set raster resolution.
- When a tool call adds, removes, or renames project sheets, the server emits `notifications/resources/list_changed` so clients can refresh their resource inventory.

An example `resources/read` request:

```json
{"jsonrpc":"2.0","id":3,"method":"resources/read","params":{"uri":"sheet://data-1"}}
```

### Prompts

`prompts/list` and `prompts/get` expose guided scientific workflow checklists (each with a human-readable `title` and strict argument validation):

| Prompt | Arguments | Purpose |
|---|---|---|
| `dose_response_curve_fit` | `sheet_id`, `response_type` (`agonist`, `antagonist`) | Fit a 4-parameter dose-response curve, overlay it on a graph, and inspect EC50/IC50 scalars. |
| `choose_two_group_test` | `sheet_id`, `paired` (`true`, `false`), `parametric` (`true`, `false`, `unknown`) | Select and run a two-group comparison based on study design and external knowledge (defaulting to Welch's *t* for unpaired parametric data; never gating on a normality pretest). |
| `publication_figure_checklist` | `graph_sheet_id`, `target_format` (`pdf`, `svg`, `png`, `tiff`, `jpg`, `emf`) | Preflight and export vector or high-DPI raster publication figures. |
| `anova_multiple_comparisons` | `sheet_id`, `design` (`one_way`, `welch`, `kruskal_wallis`, `two_way`), `show_cld` (`true`, `false`) | Run ANOVA (`welch` for CurveBook's default Welch ANOVA + Games–Howell, `one_way` for equal-variance ordinary ANOVA, `two_way` for factorial) or Kruskal–Wallis with post-hoc multiple comparisons and optional compact letter display. |
| `survival_kaplan_meier` | `sheet_id`, `compare_test` (`log_rank`, `gehan_breslow_wilcoxon`) | Run Kaplan–Meier survival analysis and compare curves with log-rank or Gehan–Breslow–Wilcoxon tests. |
| `microplate_dose_response` | `plate_path`, `response_type` (`agonist`, `antagonist`) | Import a microplate layout/read, map wells to concentrations, and fit a dose-response curve. |
| `import_and_audit_legacy_file` | `path` | Open a `.pzfx` or `.prism` file and audit imported tables, analyses, and recompute status. |

### Completions

- `completions/complete` accepts `ref` (`ref/prompt` or `ref/resource`) and `argument` (`name` and prefix `value`), returning `{"completion":{"values":[...],"total":N,"hasMore":bool}}` with up to 100 case-insensitive prefix matches.
- Prompt completions resolve active sheet IDs (`sheet_id`), graph/layout sheet IDs (`graph_sheet_id`), and enumerated prompt arguments (`response_type`, `paired`, `parametric`, `target_format`, `design`, `show_cld`, `compare_test`). Resource completions resolve IDs for `sheet://{id}`, `result://{id}`, and `graph://{id}`.

### Progress and logging notifications

- **Progress (`notifications/progress`):** Include `_meta.progressToken` (string or number) in `tools/call` parameters to receive mid-flight progress notifications on the active wire framing during `run_command_batch`, `export_file`, and `render_preview`.
- **Logging (`logging/setLevel` and `notifications/message`):** Call `logging/setLevel` with `{"level":"<severity>"}` using RFC 5424 levels (`debug`, `info`, `notice`, `warning`, `error`, `critical`, `alert`, `emergency`). When configured, the server streams `notifications/message` notifications at or above that severity for non-fatal diagnostics such as import warnings from `open_file` and figure or export warnings from `export_file` and `render_preview`.

## Structured error payloads

When a tool call fails, the server sets `result.isError: true` and returns a structured JSON error object with `code`, `category`, `message`, `retryable`, `remediation`, and `details`. A failure inside `run_command_batch` also includes `failed_index`, `failed_command_id`, and `error`. For the full list of error codes, see the [control protocol and batch reference](control-and-batch.md#error-codes).
