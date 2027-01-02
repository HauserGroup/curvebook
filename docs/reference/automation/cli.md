# CLI reference (`curvebook-cli`)

<!-- Audience: Tier 2 Technical Reference (reference) — complete CLI subcommands, schema-typed flags, exit codes, and export options belong here; keep ../get-started.md and ../../linux.html concise for scientists. -->

`curvebook-cli` is CurveBook's command-line runner and stdio MCP server. It works without opening the desktop window. Use it to inspect projects, run analyses, export figures, or process many files in a batch.

If you have not installed `curvebook-cli` yet, see [Install CurveBook](../get-started.md). The [CLI Reference Registry](../registry/cli.html) and `curvebook-cli --help` both draw their command names, usage lines, flags, defaults, and exit codes from the same typed catalog.

## Inspect a result in one call {#inspect-result-one-call}

- Run `curvebook-cli report study.curvebook --sheet <result-id> --include-audit` (or omit `--sheet` to summarize the first result sheet).
- Direct engine-command equivalent: `curvebook-cli result.generateReport --in study.curvebook --result-sheet-id <result-id> --include-audit`.
- Emits a single-call Markdown summary of what ran, settings, sample sizes/exclusions, result tables, assumption checklist, and pre-flight audit notices.

## Where `curvebook-cli` is installed {#install-locations}

Every desktop installer includes `curvebook-cli`. The Homebrew cask on macOS symlinks `curvebook-cli` onto your `PATH` automatically, and `./install.sh` on Linux installs both binaries into `~/.local/bin` (add `~/.local/bin` to your `PATH` if it is not already present); direct `.dmg`, Microsoft Store, and `.msi` installs do not modify `PATH`.

- **macOS:** If you installed with Homebrew (`brew install --cask hausergroup/tap/curvebook`), `curvebook-cli` is already on your `PATH`. For direct `.dmg` installs, run `/Applications/CurveBook.app/Contents/MacOS/curvebook-cli`, or add its folder to your `PATH` in `~/.zshrc`:

  ```zsh
  export PATH="/Applications/CurveBook.app/Contents/MacOS:$PATH"
  ```

- **Windows:** Install from the [Microsoft Store](https://apps.microsoft.com/detail/9PJ2H7W5LDWJ) (recommended) or use the signed `.msi` installer (`x64` or `arm64`). The per-user `.msi` installer places `curvebook-cli.exe` in `%LocalAppData%\Programs\CurveBook`. Administrators can install for all users with `msiexec` and `ALLUSERS=1`; uninstall any existing copy before you switch install scopes.
- **Linux:** Unpack the release `.tar.gz` archive (`x86_64` or `aarch64`) and either run `./install.sh` (installs `curvebook` and `curvebook-cli` into `~/.local/bin` without `sudo`; pass `--prefix /usr/local` with `sudo` for a system-wide install) or run the binary straight from the unpacked directory:

  ```sh
  tar -xzf curvebook-<version>-linux-x86_64.tar.gz
  ./curvebook-<version>-linux-x86_64/bin/curvebook-cli --version
  ```

- **FreeBSD:** The command-line-only x86_64 archive contains `bin/curvebook-cli` and the local MCP server, with no desktop app:

  ```sh
  tar -xzf curvebook-<version>-freebsd-x86_64.tar.gz
  ```

Run `curvebook-cli --version` to check that it works.

## Global syntax and options

The top-level invocation forms are:

```sh
curvebook-cli <command> [args]
curvebook-cli <command-id> [--in <file>] [--out <file>] [--workdir <dir>] [--json] [--<param> <val> ...]
curvebook-cli --help
curvebook-cli --version
```

- `-h`, `--help`, `help [subcommand]`: Prints the command catalog, or the help for one subcommand, and exits with `0`.
- `-V`, `--version`, `version`: Prints the `curvebook-cli` version and exits with `0`.

## Subcommands summary

Every subcommand accepts `-h` or `--help`. Each one runs as a single call that gives the same result every time for the same input:

- `info <file> [--list-sheets] [--json]` — Lists the tables, info sheets, analyses, graphs, and layouts in an archive or project file (or worksheet tabs in an `.xlsx` workbook). Defaults: `--list-sheets` `false`, `--json` `false`.
- `audit <file> [--format text|json|markdown] [--workdir <dir>] [--json]` — Runs read-only pre-flight statistical and data-hygiene audit checks on a `.curvebook`, `.curvebook.d/`, `.cbtemplate`, `.pzfx`, or `.prism` project without modifying the file. Defaults: `--format` `text`, `--workdir` unconstrained, `--json` `false` (passing `--json` emits JSON regardless of `--format`).
- `report <file> [--sheet <id>] [--format markdown|plain|latex] [--scope full|methods] [--figure <id>] [--include-audit] [--out <file>] [--workdir <dir>] [--json]` — Generates a methods or full analysis report for a result sheet via `result.generateReport`; pass `--include-audit` for a single-call summary with sheet-scoped pre-flight audit notices. Defaults: `--sheet` first result sheet, `--format` `markdown`, `--scope` `full`, `--include-audit` `false`, `--out` stdout, `--workdir` unconstrained, `--json` `false`.
- `commands [--group <group>] [--json]` — Lists the registered engine commands with their schemas, effects, and shortcuts (see the [Engine Command Registry](../registry/commands.html)). Defaults: `--group` all groups, `--json` `false`.
- `<command-id> [--in <file>] [--out <file>] [--workdir <dir>] [--json] [--<param> <val> ...]` — Runs any engine command directly. Its parameters become flags typed by the command's schema (`--no-<param>` sets a boolean flag to `false`). Defaults: `--in` fresh empty session, `--out` none (in-memory only), `--workdir` unconstrained, `--json` `false`.
- `run <script> [--workdir <dir>] [--json]` — Runs a stream of commands, written as NDJSON or as a JSON array, without the desktop window. Use `-` as the script name to read from standard input. Defaults: `--workdir` unconstrained, `--json` `false`.
- `batch <manifest> [--workdir <dir>] [--json]` — Runs a `curvebook.batch.v1` manifest without the desktop window (see the [control protocol and batch reference](control-and-batch.md#batch-manifest)). Defaults: `--workdir` unconstrained, `--json` `false`.
- `convert <in> <out> [--format <fmt>] [--sheet <id>] [--dpi <u16>] [--pdf-version <1.4|1.7>] [--ttf-font <path>] [--strict] [--xlsx-*] [--json]` — Converts archives, `.curvebook.d/` folders, templates, or data files, and exports tables and figures. When reading `.xlsx` workbooks, use `--xlsx-sheets` (default: all visible sheets), `--xlsx-range` (default: full sheet), `--xlsx-skip-rows` (default: `0`), `--xlsx-fill-merged` (default: `false`), `--xlsx-split-by-column` (default: none), `--xlsx-row-match` (default: none), `--xlsx-extract-preamble` (default: `false`), and `--xlsx-no-header` (default: `false`) to select and slice worksheet data. Defaults: `--format` inferred from `<out>`, `--sheet` first matching sheet, `--dpi` `300`, `--pdf-version` `1.7`, `--ttf-font` none, `--strict` `false`, `--json` `false`.
- `export <in> (<out> | --out <out>) [--format <fmt>] [--sheet <id>] [--dpi <u16>] [--pdf-version <1.4|1.7>] [--ttf-font <path>] [--strict] [--xlsx-*] [--json]` — Exports a table, graph, layout, or project. Supported targets include SVG, PDF, EMF, PNG, TIFF, JPG, PPTX, DOCX, CSV, TSV, JSON, data-only `.pzfx`, data-only `.prism`, `.curvebook`, and `.curvebook.d`. Accepts the same defaults and `--xlsx-*` slicing flags as `convert`; pass `--strict` to refuse the export without writing a file if content would be missing, stale, or drawn with a substitute.
- `thumbnail [--size <16..=1024>] <input> <output>` — Extracts or renders a bounded PNG preview thumbnail for a `.curvebook`, `.cbtemplate`, `.prism`, or `.pzfx` file without loading a full desktop workspace. Default: `--size` `256` px.
- `bench <file> [--json]` — Times parsing, recalculation, scene compilation, and export for a project file. Default: `--json` `false`.
- `perf [--json] [--require-release]` — Runs synthetic checks against the performance budgets. Defaults: `--json` `false`, `--require-release` `false`.
- `mcp [--control-port <port>] [--workdir <dir>] [--automation-read-root <dir>]... [--automation-write-root <dir>]... [--control-token-file <path>]` — Starts the stdio [MCP server](mcp.md). Defaults: headless session unless `--control-port` or `CURVEBOOK_CONTROL_PORT` is set; unconfined unless `--workdir` or `--automation-*-root` is passed; token read from `--control-token-file`, `CURVEBOOK_CONTROL_TOKEN`, or `control-<port>.token`.

The [CLI Reference Registry](../registry/cli.html) lists the full flags, defaults, and option descriptions for every subcommand.

### Pre-flight project audit (`audit`) {#preflight-audit}

Run `curvebook-cli audit <file>` before sharing a project or submitting figures to check stored diagnostic checklists, transform ancestry, analysis specifications, and cell exclusions without mutating the file:

```sh
curvebook-cli audit study.curvebook --format markdown --workdir "$PWD"
curvebook-cli audit study.curvebook --json --workdir "$PWD"
```

The audit reports factual warning and informational findings covering zero-variance groups, control-normalized data entering *t* tests or ANOVA, repeated two-group comparisons across three or more groups, unadjusted pairwise families, repeated-measures ANOVA assuming sphericity, percentages entered as contingency counts, low survival event counts, undocumented exclusions (or exclusions without a sensitivity check), and ambiguous or extrapolated curve fits. Result sheets that are stale, pending recalculation, failed, or non-recomputed `.pzfx`/`.prism` snapshots are listed explicitly under partial coverage rather than counted as clean. Zero findings confirms only that no checked automated pattern fired; it does not establish statistical validity.

## Direct command flag mapping

You can call any engine command directly, for example `curvebook-cli sheet.createData --in proj.curvebook --out proj.curvebook --kind xy`. CurveBook checks each flag against that command's JSON Schema:

- String, number, and array options accept `--<param> <value>` or `--<param>=<value>`. Structured fields accept JSON arrays or objects.
- Boolean options accept `--<param>` (`true`), `--<param>=true|false`, or `--no-<param>` (`false`).
- Unknown options, type mismatches, and paths that escape `--workdir` fail before anything is changed, and the command exits with code 2.

## Exit codes and structured JSON errors {#exit-codes}

| Code | Name | Condition |
|---:|---|---|
| `0` | Success | The command finished successfully. |
| `1` | Runtime error | I/O failure, invalid file format, solver failure, or engine error. |
| `2` | Usage or policy error | Invalid flag, unknown command, bad batch schema, or `--workdir` escape. |
| `130` | Interrupted | Cancelled by `SIGINT` or by a cancellation request. |

By default, errors appear as plain text on standard error. Pass `--json` before `--` to get structured JSON errors on standard output instead. Each error object has the shape `{"error":{"code","category","message","retryable","remediation","details"}}`.

## Format and PDF options

Supported file formats include `.curvebook`, `.curvebook.d`, `.cbtemplate`, `.cbplate`, `.xlsx`, `.pzfx`, `.prism`, `.csv`, `.tsv`, `.svg`, `.pdf`, `.emf`, `.png`, `.tiff`, `.jpg`, `.pptx`, `.docx`, and `.json`. `.xlsx` files are import-only; `.prism` files can be read normally and written as data-only archives (data tables, info sheets, and data-sheet floating notes). For full details, see the [Formats & Schemas Registry](../registry/formats.html) and [Files, import, and export](../files.md). PDF export uses version `1.7` by default; choose a version with `--pdf-version 1.4|1.7`. To embed a subset of a TrueType font in the PDF, pass `--ttf-font <path>`.
