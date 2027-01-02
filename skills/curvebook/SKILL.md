---
name: curvebook
description: Run offline biostatistics, nonlinear regression (dose-response EC50/IC50, kinetics, binding), survival analysis, and publication-quality scientific figures using CurveBook's local MCP server (`curvebook-cli mcp`) or headless CLI (`curvebook-cli`). Use when analyzing lab data, opening or converting `.pzfx` or `.prism` files, fitting curves, or exporting vector PDF/SVG figures.
---

# CurveBook Agent Skill

Use CurveBook's local stdio MCP server (`curvebook-cli mcp --workdir <data-dir>`) or headless CLI (`curvebook-cli`) for reproducible, offline biostatistics, curve fitting, and scientific graphing.

If `curvebook-cli` is not installed yet, follow the setup checklist at <https://curvebook.org/agents.md>.

## Inspect a result in one call

- **MCP:** call `run_command` with `command_id: "result.generateReport"` and `params: { "result_sheet_id": "<id>", "format": "markdown", "include_audit": true }` (or call `result_generate_report` when the `analysis` toolset is enabled).
- **CLI:** run `curvebook-cli report <file> --sheet <id> --include-audit` (omit `--sheet` to summarize the first result sheet).
- Returns a single-call Markdown summary of what ran, settings, sample sizes/exclusions, result tables, assumption checklist, and pre-flight audit notices.

## 1. Inspect and audit before mutating

- Start every session with `inspect_project` (read-only) to see the active project, sheet IDs, schema version (current: `v17`), analyses, graphs, and variables. Use `detail: "compact"` or `include_cells: false` first to keep context small. Use `create_project` to start a blank project or reset the current session.
- Run `audit_project` (or engine command `project.audit`) on loaded or completed projects for a read-only pre-flight statistical and data-hygiene check before reporting results or exporting figures. Review both `findings` (warnings and informational notes) and `partial_sheets` (stale, failed, or non-recomputed imported snapshots).
- Use `open_file` to load `.curvebook`, `.curvebook.d`, `.cbtemplate`, `.pzfx`, `.prism`, `.xlsx`, `.csv`, or `.tsv` files. Pass `append: true` to merge sheets into an open project instead of replacing it.
- Check `prompts/list` and `prompts/get` for built-in scientific checklists (`dose_response_curve_fit`, `choose_two_group_test`, `anova_multiple_comparisons`, `survival_kaplan_meier`, `microplate_dose_response`, `import_and_audit_legacy_file`, `publication_figure_checklist`).
- Discover commands with `list_commands` (`filter`, `group`, `command_id`, `include_schemas: true`) and execute them with `run_command` or `run_command_batch`. Core tools are always loaded; call `list_toolsets` and `enable_toolset` only when you need direct per-command tools in `tools/list` or the `gui` toolset.

## 2. Pick the right table archetype

Create tables with the archetype that matches the experimental design before entering data or running analyses:

- `xy`: continuous X vs Y (dose-response curves, enzyme kinetics, binding, linear/nonlinear regression, correlation).
- `column`: one grouping factor across columns (t-tests, Mann–Whitney, one-way ANOVA, Kruskal–Wallis, descriptive statistics).
- `grouped`: two grouping factors across rows and columns (two-way ANOVA, multiple comparisons, grouped bar/box plots).
- `survival`: time-to-event and censoring status (Kaplan–Meier curves, log-rank / Gehan–Breslow–Wilcoxon tests).
- `contingency`: count matrices (Fisher's exact, chi-square, relative risk, odds ratio).
- `nested`: hierarchical replicates (nested t-test, nested one-way ANOVA to avoid pseudoreplication).

## 3. Batch multi-step edits

- Prefer `run_command_batch` with `atomic: true` whenever executing multiple steps (for example: create a table, populate values, run an analysis, create and style a graph).
- Inspect tool `annotations` (`readOnlyHint`, `destructiveHint`, `idempotentHint`, `openWorldHint`) before running destructive or filesystem-writing operations.
- Keep all file paths inside the configured `--workdir` directory; paths outside `--workdir` fail with `path_escape`.

## 4. Curve fitting and compact result inspection

- For dose-response and nonlinear regression (`fit.run`), consider `method: "rout"` for outlier detection and `identify_unstable_parameters: true` to flag poorly constrained parameters.
- Read computed summaries via `result://<id>?include_curves=false` (or `detail=summary`) so dense fitted-curve coordinate arrays do not bloat context.
- Read data previews via `sheet://<id>?max_rows=50&detail=summary` when inspecting large tables.

## 5. Publication figure preflight, audit, and export

- New graphs default to the `Curvebook` palette (with dark ink marker outlines and light-line edges; `Curvebook bright` is available for slides and posters) and individual points with a mean crossbar and 95% CI on group plots (omitting default 95% CI bars at `n <= 3`).
- Before exporting final figures or summarizing a study, run `audit_project` (read-only statistical and exclusion audit) and call `render_preview` (or read `graph://<id>?format=png&dpi=144`) to visually inspect axis ranges, labels, legends, significance brackets, and error bars.
- Export publication-ready vector figures as `pdf` or `svg` (or high-DPI raster `png` / `tiff` at `dpi: 300`) with `export_file`.
- Save the full reproducible workspace (schema `v17`: tables, analyses, graphs, and layouts) with `save_file` as `.curvebook` or `.curvebook.d`.

## 6. Working with `.pzfx` and `.prism` files

- Open `.pzfx` and `.prism` files with `open_file`, then run `inspect_project` to audit imported tables, excluded values, and which analyses recomputed live versus fell back to imported snapshots.
- Save modified work as `.curvebook` with `save_file` to preserve analyses, graphs, and layouts. Exporting to `.pzfx` or `.prism` with `export_file` is data-only (tables and info sheets, plus data-sheet floating notes for `.prism`) and does not overwrite the open `.curvebook` project path.

## 7. Headless CLI fallback

When running outside an MCP host (shell scripts, pipelines, CI):

- Pass `--json` to get machine-readable output and structured error envelopes (`code`, `category`, `message`, `retryable`, `remediation`).
- Pass `--workdir <dir>` to confine filesystem access.
- Useful subcommands: `curvebook-cli info <file> --list-sheets --json`, `curvebook-cli audit <file> --format markdown`, `curvebook-cli report <file> --include-audit`, `curvebook-cli convert <in> <out>`, `curvebook-cli export <in> <out>`, `curvebook-cli run <script>`, and `curvebook-cli batch <manifest>`.
- Exit codes: `0` success, `1` runtime/solver/IO error, `2` usage or `--workdir` policy error, `130` interrupted.

## References

- Agent setup checklist: <https://curvebook.org/agents.md>
- Documentation index: <https://curvebook.org/llms.txt>
- MCP server reference: <https://curvebook.org/manual/latest/automation/mcp.html>
- MCP tools, resources, and prompts registry: <https://curvebook.org/manual/latest/registry/mcp-tools.html>
- CLI reference: <https://curvebook.org/manual/latest/automation/cli.html>
