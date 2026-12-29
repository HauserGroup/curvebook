# Power-user workflows

<!-- Audience: Tier 2 Technical Reference (how-to) — power-user workflow hub covering keyboard-first navigation, portable setups, templates, CLI, batch manifests, pre-flight audit, and MCP; keep get-started.md and desktop-gui.md concise for beginners. -->

This guide pulls together CurveBook's fast, repeatable workflows for daily lab work, Git-tracked studies, scripted pipelines, pre-flight auditing, and AI-assisted automation. If you are new to CurveBook, start with [Install CurveBook](get-started.md) and [Your first curve fit](desktop-gui.md).

---

## Work keyboard-first in the desktop app {#keyboard-first}

You can move from opening CurveBook to entering data, fitting a curve, and exporting a figure without reaching for the mouse:

1. **Create and populate a table:** The Welcome screen auto-focuses the active table type on launch (`Cmd/Ctrl+N` or `F6` returns focus to it). Press `Enter` to create the table—the first editable cell takes focus immediately so you can paste TSV/CSV data right away.
2. **Launch any action by name:** Press `Cmd/Ctrl+K` to open the **Command Palette**, type a fragment of any menu action or sheet name, and press `Enter`.
3. **Move across panes:** Press `F6` (or `Shift+F6` in reverse) to cycle focus between the **Project Navigator**, **Linked sheets**, main viewport, and **Format Inspector**.
4. **Analyze and iterate:** Press `Cmd/Ctrl+Shift+A` to open **Analyze Data** (search focuses automatically, auto-selects the first matching compatible analysis, and accepts `Up`/`Down` arrows). Press `Enter` in non-destructive parameter dialogs even when a radio button, checkbox, or tab holds focus.

### Essential shortcuts

| Action | Shortcut | Menu path |
|---|---|---|
| Open Command Palette | `Cmd/Ctrl+K` | **View › Command Palette** |
| Cycle workspace panes | `F6` / `Shift+F6` | **Window › Cycle Pane** |
| Run a new analysis | `Cmd/Ctrl+Shift+A` | **Analyze › Analyze…** |
| Edit analysis parameters | `Cmd/Ctrl+Shift+R` | **Analyze › Change Analysis Parameters…** |
| Create a new data table | `Cmd/Ctrl+Shift+T` | **Insert › New Data Table…** |
| Open or toggle Format Inspector | `Cmd/Ctrl+Shift+I` | **View › Inspector** |
| Toggle Project Navigator | `Cmd/Ctrl+B` | **View › Project Navigator** |
| Toggle Linked sheets pane | `Cmd/Ctrl+Shift+L` | **Linked Sheets › Show Linked Sheets** |
| Toggle Split Comparison | `Cmd/Ctrl+\` | **Window › Split Comparison** |
| Change graph type | `Cmd/Ctrl+Shift+C` | **Change › Change Graph Type…** |
| Import data | `Cmd/Ctrl+Shift+D` | **File › Import › Import Data…** |
| Exclude cell with reason | `Cmd/Ctrl+Shift+E` | **Edit › Exclusions › Exclude with Reason…** |

### Customize shortcuts and scopes

Open **Edit › Settings…** (or the **CurveBook** application menu on macOS) and switch to **Shortcuts** to rebind any command. Bindings support three context scopes—global, results sheets only, and non-results sheets—so two non-overlapping scopes can share a key without conflict. CurveBook saves overrides atomically in `preferences.json` and supports standalone JSON import/export via `shortcuts.json`.

See the generated [Keyboard shortcuts and UI commands registry](registry/shortcuts.html) and [Keyboard shortcut customization](settings.md#keyboard-shortcuts) for full details.

---

## Reuse templates, pipelines, and Git-friendly folders {#templates-and-git}

### Save and instantiate `.cbtemplate` workflows

Build an analysis pipeline and figure styling once, then reuse it across new experiments:

1. Choose **File › Save Template…** to write a `.cbtemplate` archive. CurveBook strips raw measurements, exclusion notes, cached results, and external file links while preserving table schemas, `=` Calculated Variables, Info hooks, analysis specs, parameter constraints, graph styles, and page layouts.
2. Start a new study with **File › New Project from Template…** (or **Welcome › Reuse an Analysis**), then paste or import fresh data.

Inside an existing project, you can also clone a live pipeline onto a new blank table with **Insert › Clone Analysis Pipeline…**, apply one table's analyses and styled graphs onto populated tables with **Analyze › Apply Pipeline From…**, or clone graph styling across selected figures with **Change › Apply Style From…** (or multi-selection in **View › Gallery**).

### Version-control projects with `.curvebook.d/`

For Git repositories and line-by-line code review, store projects as unpacked `.curvebook.d/` directories instead of zipped `.curvebook` files:

- Open an unpacked folder from the desktop app with **File › Open Unpacked Folder…**, or convert between formats on the command line:

  ```sh
  curvebook-cli convert study.curvebook study.curvebook.d
  curvebook-cli convert study.curvebook.d study-share.curvebook
  ```

- Each `.curvebook.d/` folder contains deterministic `manifest.json`, `document.json`, `sheets/<id>.csv`, and `assets/` files while leaving `.git/` and README files untouched. See [Unpacked project directories](files.md#unpacked-dir).

---

## Run portable, isolated, or stateless setups {#portable-setups}

Control where CurveBook reads and writes `preferences.json`, `shortcuts.json`, and crash-recovery journals without touching system directories:

| Mechanism | Scope | Example |
|---|---|---|
| `--portable-dir <dir>` | Highest priority; stores everything in `<dir>/curvebook-data/` | `curvebook --portable-dir /Volumes/LabUSB` |
| `CURVEBOOK_CONFIG_DIR` | Overrides configuration directory for both `curvebook` and `curvebook-cli` | `CURVEBOOK_CONFIG_DIR="$PWD/.cb-cfg" curvebook` |
| `portable.txt` next to binary | Activates `<exe_dir>/curvebook-data/` automatically | Create an empty `portable.txt` beside `curvebook` |
| `CURVEBOOK_NO_PREFS=1` | Disables reading and writing preferences, shortcuts, and recovery WAL | `CURVEBOOK_NO_PREFS=1 curvebook` |

Additional desktop launch flags useful for scripted visual checks and multi-window workflows include `--rulers`, `--in-window-menus`, `--ttf-font <path>`, and `--new-instance`. See [Storage paths and environment overrides](settings.md#storage-paths).

---

## Run engine commands and pre-flight audits from the CLI {#cli-and-audit}

Every headless engine command is directly executable through `curvebook-cli` with schema-validated flags, deterministic exit codes (`0` ok, `1` runtime error, `2` usage/policy error, `130` interrupted), and optional `--workdir <dir>` path confinement.

### Discover and run engine commands directly

1. List available commands by group:

   ```sh
   curvebook-cli commands --group analysis --json
   ```

2. Execute any command directly with `--in`, `--out`, `--workdir`, and schema-typed `--<param>` flags (`--no-<param>` sets booleans to `false`):

   ```sh
   curvebook-cli sheet.createData --out study.curvebook --workdir "$PWD" --kind xy --replicates 3 --title "Dose Response"
   curvebook-cli fit.run --in study.curvebook --out study.curvebook --workdir "$PWD" --source_sheet_id data-1 --equation_id log_agonist_vs_response_4pl --json
   curvebook-cli export study.curvebook figure.pdf --sheet graph-1 --strict --json
   ```

Browse all engine and UI command schemas in the [Engine and UI command registry](registry/commands.html) and [CLI reference](automation/cli.md).

### Run a pre-flight project audit before sharing or submitting

Before exporting figures or submitting a manuscript, run a read-only statistical and data-hygiene audit on any `.curvebook`, `.curvebook.d/`, `.cbtemplate`, `.pzfx`, or `.prism` project:

```sh
curvebook-cli audit study.curvebook --format markdown --workdir "$PWD"
curvebook-cli audit study.curvebook --json --workdir "$PWD"
```

You can also invoke the same engine command directly with `curvebook-cli project.audit --in study.curvebook --json`.

The audit never modifies your file. It inspects stored diagnostic checklists, transform ancestry, analysis specs, and cell exclusions for common pitfalls—including zero-variance groups, control-normalized data entering *t* tests or ANOVA, repeated two-group tests across three or more groups, unadjusted pairwise families, repeated-measures ANOVA assuming sphericity, percentages entered as contingency counts, low survival event counts, undocumented exclusions (or exclusions without a sensitivity check), and ambiguous or extrapolated curve fits. Any uncomputed, stale, failed, or non-recomputed imported sheets are reported explicitly with partial coverage rather than counted as clean.

---

## Automate pipelines with `curvebook.batch.v1` manifests {#batch-manifests}

For multi-step analyses that import data, run tests or curve fits, and export both a `.curvebook` project and publication figures in one deterministic invocation, write a strict `curvebook.batch.v1` JSON manifest and run it with `curvebook-cli batch`:

```sh
curvebook-cli batch pipeline.json --workdir ./study --json
```

Key manifest capabilities:

- Start from an existing `project`, a `.cbtemplate` `template`, or a blank session.
- Import delimited files in `inputs` with explicit archetypes, replicate counts, and delimiters.
- Chain any sequence of engine commands in `commands`.
- Write `.curvebook`, `.curvebook.d`, `.svg`, `.pdf`, `.emf`, `.png`, `.tiff`, `.csv`, `.tsv`, `.pptx`, `.docx`, or `.json` outputs in `exports`.

For ad-hoc command streams (including piping from `stdin` via `-`), use `curvebook-cli run <script> --workdir <dir> --json`. See [Batch workflow recipes](automation/batch-recipes.md) for copy-pasteable ANOVA, dose-response, survival, and multi-panel figure manifests, and [Control protocol and batch format](automation/control-and-batch.md#batch-manifest) for the full schema.

---

## Script a live desktop window with `--control` {#loopback-control}

Launch the desktop app with a loopback JSON-lines control channel on `127.0.0.1:<port>` to drive an open window interactively or capture visual/accessibility inspections:

```sh
curvebook --control 17321
```

CurveBook never binds to non-loopback interfaces and writes a private bearer token file (`control-<port>.token`) in your config directory. Authenticate requests via `--control-token-file <path>`, `CURVEBOOK_CONTROL_TOKEN`, or the HMAC challenge-response handshake (`auth_challenge` / `auth_response`) so the token never crosses the socket. See [Loopback desktop control protocol](automation/control-and-batch.md#loopback-desktop-control-protocol---control).

---

## Connect AI assistants and agents via MCP {#mcp-workflows}

CurveBook ships a local stdio Model Context Protocol (MCP) server (`curvebook-cli mcp`) with two operating modes:

- **Headless sandboxed mode:** `curvebook-cli mcp --workdir <dir>` confines all reads, saves, and exports inside `<dir>`. For split permissions (for example read-only raw data and a separate outputs folder), pass repeatable `--automation-read-root <dir>` and `--automation-write-root <dir>` flags instead of `--workdir`.
- **Live-attach mode:** `curvebook-cli mcp --control-port <port>` attaches to a running `curvebook --control <port>` desktop window (do not combine `--control-port` with `--workdir` or `--automation-*-root`).

### Core tools and progressive toolsets

Every MCP session starts with the compact core tools:

- **Inspect and audit:** `inspect_project` and `audit_project` (read-only).
- **Files and exports:** `create_project`, `open_file`, `save_file`, `export_file`, and `render_preview`.
- **Command discovery and execution:** `list_commands`, `run_command`, and `run_command_batch` (with optional `atomic: true` in-memory rollback).
- **Progressive toolsets:** `list_toolsets` and `enable_toolset` expose typed per-command tools for any engine command group—or the `gui` desktop inspection toolset—on demand in `tools/list`.

Prefer `list_commands` + `run_command` / `run_command_batch` for lean context, call `audit_project` before final exports, and read `result://<id>?include_curves=false` or `sheet://<id>?max_rows=50&detail=summary` to keep large tables compact.

See the [MCP server reference](automation/mcp.md), the [MCP tools, toolsets, resources and prompts registry](registry/mcp-tools.html), and the [Engine and UI command registry](registry/commands.html).
