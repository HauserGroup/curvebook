# R16.37 Triage — Repository `.rs` Files ≥ 2,000 Lines

> **Baseline commit:** `2ef76663` (`main`, 2026-12-03) · **Prior roadmap snapshot:** `d921658b` / `b8e9df1` (`79` files: `63` production + `16` integration tests) · **Pre-split count at `2ef76663`:** `84` `.rs` files ≥ 2,000 lines (`66` production `src/` files + `18` integration `tests/` files) · **Post-split count (`d46712c3`):** `77` `.rs` files ≥ 2,000 lines (`59` production + `18` integration tests) after the 7 `R16.37b`/`R16.37c` splits in §2 landed below 2,000 lines (`max 1,922` lines in `wizard_stages.rs`).
>
> *Delta note (`d921658b` → `2ef76663`):* Five additional files crossed 2,000 lines due to `R26` modern statistical/diagnostic additions, REML/DAG extensions, and oracle audit remediation (`crates/chart/src/multivariate_layout/diagnostics/estimation_plot.rs`, `crates/engine/src/dag.rs`, `crates/stats/src/anova/reml.rs`, `crates/engine/tests/core_suite/dag_and_links.rs`, and `crates/stats/tests/core_suite/two_group_and_nonparametric.rs`).

Every `.rs` file in the workspace at or above 2,000 raw lines (`wc -l`) on `2ef76663` has an explicit disposition below: **Split (`R16.37b`/`R16.37c`)**, **Deferred (`R10`/`R27`)**, or **Keep cohesive**.

---

## 1. Summary by Disposition

| Disposition | Count | Scope |
|---|---:|---|
| **Split (`R16.37b` / `R16.37c`)** | 7 | Oversized shell, bridge, MCP tool, and engine analysis command modules split by responsibility |
| **Deferred (`R10` / `R27`)** | 5 | `ui-egui` shell modules actively modified by `R10.56`–`R10.60` and `R27.1`–`R27.5`; deferred to avoid merge conflicts |
| **Keep cohesive (production)** | 54 | Domain-bounded numerical, schema, format, rendering, engine, host, and `xtask` modules |
| **Keep cohesive (integration tests)** | 18 | Consolidated domain suites (`16` at `d921658b` + `2` post-baseline additions) compacted under `R16.31` / `R16.39` |
| **Total ≥ 2,000-line `.rs` files** | **84** | **100% triaged at `2ef76663`** |

*(Note: `crates/math` has `0` files ≥ 2,000 lines; its largest module is `crates/math/src/dist/studentized_range.rs` at `1,738` lines.)*

---

## 2. Files Being Split in `R16.37b` / `R16.37c` (7 files)

| File | Lines (`2ef76663`) | Prod / Inline Test | Track | Target Split & Responsibility Boundaries |
|---|---:|---:|---|---|
| `crates/engine/src/cmd/analysis.rs` | 5,386 | 5,120 / 266 | `R16.37c` | Transform, statistical test, curve fit, and result reporting/export command handlers split by analysis family and lifecycle |
| `crates/ui-egui/src/egui_shell/inspect_bridge.rs` | 4,316 | 3,716 / 600 | `R16.37b` / `37c` | Split into `inspect_bridge/{mod.rs,snapshot.rs,input.rs,shell_frame.rs,tests.rs}` (AccessKit snapshot tree, pointer/key/menu dispatch, frame arbiter, and tests) |
| `crates/ui-egui/src/egui_shell/welcome_hub.rs` | 4,228 | 3,745 / 483 | `R16.37b` / `37c` | Split into `welcome_hub/{mod.rs,gallery.rs,hero_recent.rs,tests.rs}` (table schema composer/gallery, hero/recent launcher, and tests) |
| `crates/mcp/src/tools.rs` | 3,718 | 3,220 / 498 | `R16.37c` | Split into cohesive sub-modules separating tool schema descriptors, server state/live-attach client, command dispatch, and encoding/test helpers |
| `crates/ui-egui/src/grid_view.rs` | 3,528 | 3,251 / 277 | `R16.37b` | Split into `grid_view/{mod.rs,quick_stats.rs,variables_dialog.rs,formula_bar.rs,formatting.rs,navigation.rs,tests.rs}` |
| `crates/ui-egui/src/egui_shell/ui_kit.rs` | 2,954 | 2,424 / 530 | `R16.37c` | Split into `ui_kit/{mod.rs,tooltips.rs,action_menu.rs,tests.rs}` |
| `crates/ui-egui/src/egui_shell/import_wizard.rs` | 2,828 | 2,828 / 0 | `R16.37b` | Split into `import_wizard/{mod.rs,wizard_stages.rs,plate_reshape.rs,convert_modal.rs}` |

---

## 3. `ui-egui` Files Explicitly Deferred to `R10` / `R27` (5 files)

These five modules are actively owned by open interface-declutter (`R27.1`–`R27.5`) and desktop-usability (`R10.56`–`R10.60`) work items. Splitting them before those PRs land would cause gratuitous rebase conflicts; re-evaluate their module boundaries alongside `R16.38`.

| File | Lines (`2ef76663`) | Prod / Inline Test | Blocking / Coordinating Roadmap Items | Deferral Reason |
|---|---:|---:|---|---|
| `crates/ui-egui/src/egui_shell/results_view.rs` | 4,337 | 3,674 / 663 | `R10.56`, `R27.2`, `R27.5` | Active edits to visible-row mapping, AccessKit cell semantics, Parameters button consolidation, and unclipped numeric rendering |
| `crates/ui-egui/src/egui_shell/canvas_view.rs` | 4,007 | 3,613 / 394 | `R10.60`, `R27` | Active graph/layout canvas viewport and visual design-spec alignment |
| `crates/ui-egui/src/egui_shell/leading_dock.rs` | 3,555 | 3,366 / 189 | `R10.57`, `R27.4` | Active edits to Navigator focus cursor, Left/Right tree expansion state, and header sheet-creation buttons |
| `crates/ui-egui/src/egui_shell/center_stage.rs` | 3,452 | 3,125 / 327 | `R27.2`, `R27.5`, `R10.60` | Active coordination for split-view geometry (`15%` split breakpoint) and result/banner host layout |
| `crates/ui-egui/src/egui_shell/top_chrome.rs` | 2,468 | 2,468 / 0 | `R27.2` → `R27.3` → `R27.4`, `R10.60` | Sequentially shared across toolbar/menu consolidation and ellipsis/shortcut alignment |

---

## 4. Keep-Cohesive Production Files (54 files)

### 4.1 Statistical & Mathematical Cores (`crates/math`: 0 files; `crates/stats`: 9 files)

`crates/math` contains no files ≥ 2,000 lines. In `crates/stats`, each ≥ 2,000-line file owns a single statistical method family or a single `ResultSheet` builder (`one_way` vs. `factorial` ANOVA were already split in `R16.1`). All share dense linear-algebra helpers, `D1` literature citations, and degenerate-input guards; splitting further would scatter internal helpers across `pub(crate)` seams without reducing algorithmic coupling.

| File | Lines | Prod / Inline Test | Cohesive Scope |
|---|---:|---:|---|
| `crates/stats/src/regression.rs` | 4,743 | 4,743 / 0 | Multiple linear, logistic, Poisson, and NB2 regression solvers and diagnostics |
| `crates/stats/src/survival.rs` | 4,662 | 4,531 / 131 | Kaplan–Meier, RMST, log-rank/Gehan tests, hazard ratios, and Cox PH |
| `crates/stats/src/anova/posthoc.rs` | 3,115 | 2,986 / 129 | Factorial/RM/mixed-model estimability, simple effects, and multiple-comparison families |
| `crates/stats/src/power.rs` | 2,990 | 2,902 / 88 | Statistical power, sample size, and MDE root-finding across study designs |
| `crates/stats/src/column.rs` | 2,962 | 2,962 / 0 | Column descriptives, exact binomial median CIs, normality, outliers, and one-sample tests |
| `crates/stats/src/two_group/sheet.rs` | 2,905 | 2,905 / 0 | Unified `ResultSheet` builders for two-group, Bland–Altman, and row-wise *t*-tests |
| `crates/stats/src/anova/sheet/one_way.rs` | 2,446 | 2,446 / 0 | `ResultSheet` builder for one-way parametric, nonparametric, RM, and REML ANOVA |
| `crates/stats/src/anova/reml.rs` | 2,208 | 2,208 / 0 | Mixed-effects REML solver with Satterthwaite and Kenward–Roger df |
| `crates/stats/src/anova/sheet/factorial.rs` | 2,107 | 2,107 / 0 | `ResultSheet` builder for two-way, three-way, RM, REML, and *N*-way ANOVA |

### 4.2 Curve Fitting & Equation DSL (`crates/fit`: 5 files)

`library/{pharma,curves}.rs` are declarative equation-library tables where each built-in model entry binds metadata, initial-value rules, and analytic partials together; `dsl/{statements,special}.rs` are already split by parser vs. special-function boundary (`special.rs` holds `452` production lines and `1,755` lines of inline `D1` reference tests); `result.rs` is the single fit execution and diagnostic `ResultSheet` pipeline.

| File | Lines | Prod / Inline Test | Cohesive Scope |
|---|---:|---:|---|
| `crates/fit/src/library/pharma.rs` | 5,183 | 5,142 / 41 | Declarative pharmacology, dose–response, receptor-binding, and enzyme-kinetics model catalog |
| `crates/fit/src/result.rs` | 4,472 | 3,536 / 936 | Linear & nonlinear regression execution pipeline, profile CIs, AICc/FLRT, and `ResultSheet` assembly |
| `crates/fit/src/library/curves.rs` | 3,263 | 3,263 / 0 | Declarative exponential, growth, radiobiology, peak, wave, and polynomial model catalog |
| `crates/fit/src/dsl/statements.rs` | 2,433 | 2,433 / 0 | Equation DSL section/statement parser, dataset prefixes, and initial-value rules |
| `crates/fit/src/dsl/special.rs` | 2,207 | 2,207 / 0 | Clean-room Bessel and hypergeometric DSL functions (`452` prod lines before inline `D1` test cases) |

### 4.3 Transforms & Formula Engine (`crates/transform`: 6 files)

Each module encapsulates one self-contained data transformation or numerical interpolation subsystem with tight helper reuse and minimal inline test overhead.

| File | Lines | Prod / Inline Test | Cohesive Scope |
|---|---:|---:|---|
| `crates/transform/src/formula/eval.rs` | 3,350 | 3,192 / 158 | Vectorized and scalar formula evaluator over typed sheets and window clauses |
| `crates/transform/src/ops/reshape_select.rs` | 2,655 | 2,490 / 165 | Transposition, decimation, pruning, and subset/archetype projection (`SelectAndTransform`) |
| `crates/transform/src/archetype_convert.rs` | 2,643 | 2,460 / 183 | Non-destructive table archetype preview and conversion |
| `crates/transform/src/curve.rs` | 2,517 | 2,467 / 50 | Curve calculus: AUC with peak detection/SE propagation, Savitzky–Golay, differentiation, integration |
| `crates/transform/src/plate_and_tidy.rs` | 2,297 | 2,246 / 51 | 96/384-well microplate mapping, layout builders, and plate-to-analyzable extraction |
| `crates/transform/src/spline.rs` | 2,224 | 2,070 / 154 | Natural cubic spline, Akima subspline, and Reinsch smoothing spline solvers |

### 4.4 Document Schemas (`crates/doc`: 3 files)

These files are the workspace's single source of truth for persisted schemas (`AnalysisSpec`, `GraphSpec`/`GraphSheet`, and typed table archetypes). Keeping each schema family contiguous simplifies serde compatibility reviews, schema-version migrations, and `docs/schemas/*.schema.json` verification.

| File | Lines | Prod / Inline Test | Cohesive Scope |
|---|---:|---:|---|
| `crates/doc/src/analysis.rs` | 5,386 | 5,335 / 51 | Parameterized `AnalysisSpec` schemas across transforms, biostatistics, regression, and fitting |
| `crates/doc/src/graph.rs` | 3,014 | 2,908 / 106 | Declarative `GraphSpec` / `GraphSheet` schemas, axes, series, brackets, and annotations |
| `crates/doc/src/archetypes.rs` | 2,645 | 2,353 / 292 | Eight typed scientific data-table archetypes, subcolumns, and `ResultSheet` table primitives |

### 4.5 File Formats & Recovery (`crates/format`: 6 files)

`crates/format/src/archive/` was already split in `R16.37c` (`cecf12b`). The remaining six ≥ 2,000-line modules each own a single interchange codec or persistence boundary (`.prism` container routing vs. analysis translation; `.pzfx` XML import vs. deterministic export; crash-recovery WAL; `.xlsx` reader) with tightly coupled bounds, CRC, and clean-room invariants.

| File | Lines | Prod / Inline Test | Cohesive Scope |
|---|---:|---:|---|
| `analyses.rs` (`.prism` archive module in `crates/format`) | 4,015 | 3,889 / 126 | External `.prism` analysis translation and imported-result ingestion |
| `crates/format/src/pzfx/import.rs` | 3,216 | 2,998 / 218 | Clean-room `.pzfx` XML importer, encoding detection, rich text, and cell budgets |
| `import.rs` (`.prism` archive module in `crates/format`) | 2,634 | 2,634 / 0 | Lazy `.prism` ZIP container router across native, external, and generic CSV entries |
| `crates/format/src/recovery.rs` | 2,213 | 2,078 / 135 | Crash-recovery write-ahead journal (`ops.journal`), atomic snapshots, and lease locks |
| `crates/format/src/xlsx.rs` | 2,136 | 1,961 / 175 | Pure-Rust OOXML workbook (`.xlsx`) reader with shared strings, merged cells, and caps |
| `crates/format/src/pzfx/export.rs` | 2,088 | 2,010 / 78 | Deterministic data-only `.pzfx` XML exporter, preflight summary, and corpus coverage check |

### 4.6 Engine Core & Remaining Command Modules (`crates/engine`: 6 files)

`crates/engine/src/methods_report/` was already split in `R16.37c` (`05864f8`), and `cmd/analysis.rs` is being split in `R16.37c` (§2). The remaining command modules are already grouped by domain (`cmd/table` already extracts `convert`, `import`, `simulate`, `subcolumn_mode`); `dag.rs` is one cohesive reactive recalculation engine; `lib.rs` contains only `565` lines of `Session` core alongside `1,589` lines of session unit tests.

| File | Lines | Prod / Inline Test | Cohesive Scope |
|---|---:|---:|---|
| `crates/engine/src/cmd/graph.rs` | 4,497 | 4,299 / 198 | Graph creation, axis, series, overlay, bracket, annotation, and preset commands |
| `crates/engine/src/cmd/table.rs` | 3,943 | 3,721 / 222 | Data-table cell, title, exclusion, paste/link, and archetype command dispatch |
| `crates/engine/src/cmd/sheet.rs` | 2,980 | 2,656 / 324 | Sheet lifecycle, cloning, freezing, reordering, and variable/info commands |
| `crates/engine/src/cmd/table/import.rs` | 2,236 | 2,156 / 80 | Shared import-link pipeline backing `table.pasteLink` and `table.import*` |
| `crates/engine/src/lib.rs` | 2,154 | 565 / 1,589 | `Session` execution, undo/redo history, and core session unit test module |
| `crates/engine/src/dag.rs` | 2,072 | 1,901 / 171 | Topological `Data → Analysis → Graph → Layout` DAG and deterministic recalculation |

### 4.7 Graphics, Typography, Rendering & Canvas Tools (`chart`, `render`, `pdf`, `text`, `tools`: 7 files)

Each module implements a single indivisible rendering backend, PDF writer, font/markup engine, diagnostic scene builder, or canvas pointer state machine.

| File | Lines | Prod / Inline Test | Cohesive Scope |
|---|---:|---:|---|
| `crates/render/src/rasterizer.rs` | 3,596 | 3,286 / 310 | Deterministic software rasterizer converting `ChartScene` into RGBA pixels |
| `crates/text/src/markup.rs` | 2,250 | 2,044 / 206 | Scientific rich-text markup parser and template-hook expansion |
| `crates/pdf/src/writer.rs` | 2,188 | 2,129 / 59 | Pure-Rust PDF 1.4/1.7 vector writer, font embedding, sRGB/CMYK, and page boxes |
| `crates/chart/src/multivariate_layout/diagnostics/estimation_plot.rs` | 2,178 | 2,178 / 0 | Gardner–Altman and Cumming bootstrap estimation plot scene compiler |
| `crates/text/src/glyph_paths.rs` | 2,106 | 2,106 / 0 | Clean-room glyph vector path generator and TrueType `glyf` contour decoder |
| `crates/tools/src/canvas.rs` | 2,050 | 1,687 / 363 | Graph and layout interactive canvas tool state machines emitting engine intents |
| `crates/text/src/metrics.rs` | 2,038 | 1,995 / 43 | Deterministic PostScript-point text measurement and line-breaking metrics |

### 4.8 Remaining Desktop Shell & Host Modules (`crates/ui-egui`: 7 files; `apps/curvebook`: 3 files)

Beyond the 5 `R16.37b`/`37c` splits (§2) and 5 `R10`/`R27` deferred modules (§3), the remaining 7 `ui-egui` files and 3 `apps/curvebook` files are single-subsystem bridges or roots (`desktop_host/mod.rs` already delegates to `file_ops`, `recovery`, and `routing`; `gui_window.rs` already delegates unit tests to `gui_window/tests.rs`; `import_state/mod.rs` already delegates to `commit` and `reshape`; `lib.rs` is the `UiApp` root). Any further `ui-egui` crate extraction is governed by `R16.38` timings.

| File | Lines | Prod / Inline Test | Cohesive Scope |
|---|---:|---:|---|
| `crates/ui-egui/src/interaction.rs` | 2,777 | 2,698 / 79 | Viewport coordinate metrics, shortcut/inline-edit dispatch, and pan/zoom physics |
| `crates/ui-egui/src/lib.rs` | 2,689 | 2,429 / 260 | `UiApp` shell root state, undo/intent execution, and project-level helpers |
| `crates/ui-egui/src/egui_shell/trailing_studio/graph_inspector/data_tab.rs` | 2,617 | 2,445 / 172 | Graph Inspector `Data` tab series selector, error bars, and dataset formatting |
| `crates/ui-egui/src/egui_shell/driver.rs` | 2,449 | 2,037 / 412 | `EguiHumanPathDriver` test harness, IME checks, and frame parity verification |
| `crates/ui-egui/src/workspace_nav.rs` | 2,328 | 2,170 / 158 | Project Navigator tree state, anchored Family dependency pane, and tab model |
| `crates/ui-egui/src/os_integration.rs` | 2,301 | 1,904 / 397 | Native OS multi-flavor clipboard bundles (`PDF`/`SVG`/`HTML`/`PNG`/`EMF`) and paste |
| `crates/ui-egui/src/import_state/mod.rs` | 2,146 | 1,942 / 204 | Unified import preview state root (already split with `commit.rs` and `reshape.rs`) |
| `apps/curvebook/src/desktop_host/mod.rs` | 3,796 | 3,185 / 611 | Multi-window host runtime (`file_ops`, `recovery`, and `routing` already extracted) |
| `apps/curvebook/src/gui_window.rs` | 2,131 | 2,129 / 2 | Native `eframe` + `egui` + `wgpu` window loop (tests extracted to `gui_window/tests.rs`) |
| `apps/curvebook/src/live_control.rs` | 2,085 | 1,640 / 445 | Loopback `--control` stream bridge for live desktop windows |

### 4.9 Maintenance & Conformance Tooling (`xtask`: 2 files)

`AGENTS.md` §3 keeps `xtask` thin without unnecessary subcommand/module churn; both files implement single cohesive verification gates.

| File | Lines | Prod / Inline Test | Cohesive Scope |
|---|---:|---:|---|
| `xtask/src/brands.rs` | 2,885 | 2,306 / 579 | `cargo xtask brands` clean-room / trademark scanner and allowlist self-tests |
| `xtask/src/interop_corpus/conformance.rs` | 2,360 | 2,360 / 0 | Interop dialect conformance checks, synthetic writer suite, and fidelity pipeline |

---

## 5. Compacted Integration Test Files (18 files at `2ef76663`)

Sixteen integration test modules exceeded 2,000 lines at the `d921658b` / `b8e9df1` baseline, plus two modules (`dag_and_links.rs` and `two_group_and_nonparametric.rs`) that crossed 2,000 lines in subsequent `R26` and audit-remediation commits up to `2ef76663`.

**Keep-cohesive rationale:** Under `AGENTS.md` §3 (`xtask layers`: one general integration binary per crate) and `R16.31` / `R16.39` (Phases 1–4), legacy single-purpose test files were re-homed into domain submodules and compacted into table-driven `OracleCase`, `ShellFixture`, `ExternalArchiveZipBuilder`, `EngineCommand` runner, and scene-matrix suites. Keeping all tests for a domain inside one consolidated submodule preserves shared fixture builders, avoids re-fragmenting suites back into single-feature test files, and maintains line-by-line `D1` oracle and five-stage `WorkflowRun` coverage traceability.

| Suite / File | Lines (`2ef76663`) | Domain & Compaction Basis |
|---|---:|---|
| `crates/ui-egui/tests/ui_shell_suite/graph_and_app_modals.rs` | 4,394 | Consolidated graph, format, and app-modal shell tests (`R16.39` Phase 1C) |
| `crates/ui-egui/tests/ui_shell_suite/stats_and_fit_modals.rs` | 3,913 | Consolidated stats and nonlinear-fit modal shell tests (`R16.39` Phase 1C) |
| `crates/stats/tests/core_suite/d1_reference_oracles.rs` | 3,856 | Compacted `D1` statistical oracle tables (`R16.39` Phase 3) |
| `crates/ui-egui/tests/ui_shell_suite/grid_interactions.rs` | 3,554 | Consolidated spreadsheet grid, formula, and exclusion shell tests (`R16.39` Phase 1C) |
| `crates/format/tests/format_suite/external_archive_interop.rs` | 3,485 | Compacted `.pzfx`/`.prism` archive interop tests using declarative builders (`R16.39` Phase 4) |
| `crates/ui-egui/tests/ui_shell_suite/shell_chrome.rs` | 3,348 | Consolidated menu bar, palette, shortcuts, and chrome shell tests (`R16.39` Phase 1C) |
| `crates/ui-egui/tests/ui_shell_suite/studio_and_footer.rs` | 3,145 | Consolidated trailing studio inspector and status footer shell tests (`R16.39` Phase 1C) |
| `crates/ui-egui/tests/ui_shell_suite/stage_and_split.rs` | 2,643 | Consolidated center-stage and split-view shell tests (`R16.39` Phase 1B/1C) |
| `crates/chart/tests/chart_suite/xy_col.rs` | 2,509 | Compacted XY and column chart scene-matrix tests (`R16.39` Phase 4) |
| `crates/stats/tests/core_suite/anova.rs` | 2,489 | Consolidated ANOVA `D1` oracle and edge-case tests (`R16.39` Phase 3) |
| `crates/chart/tests/chart_suite/diagnostics_and_distributions.rs` | 2,431 | Diagnostic, distribution, estimation, and volcano chart scene-matrix tests (`R16.39` Phase 4 + `R26`) |
| `crates/ui-egui/tests/human_wf_suite/human_wf_import_export.rs` | 2,381 | Five-stage `WorkflowRun` import, paste, and export human-path tests |
| `crates/engine/tests/core_suite/graph_and_layout.rs` | 2,345 | Compacted engine graph and layout command runner tests (`R16.39` Phase 4) |
| `crates/stats/tests/core_suite/lognormal_anova_kmeans_oracles.rs` | 2,342 | Compacted lognormal, ANOVA, and *k*-means `D1` oracle tables (`R16.39` Phase 3) |
| `crates/stats/tests/core_suite/anova_reml.rs` | 2,242 | Compacted mixed-model REML `D1` oracle tables (`R16.39` Phase 3) |
| `crates/engine/tests/core_suite/dag_and_links.rs` | 2,149 | Reactive DAG recalculation and live-link command runner tests (`R16.39` Phase 4 + Wave 2 audit; post-`d921658b` ≥ 2k) |
| `crates/ui-egui/tests/ui_shell_suite/i18n_hidpi_a11y.rs` | 2,130 | Consolidated localization, HiDPI, and AccessKit accessibility shell tests (`R16.39` Phase 1C) |
| `crates/stats/tests/core_suite/two_group_and_nonparametric.rs` | 2,118 | Compacted two-group and nonparametric `D1` oracle tables (`R16.39` Phase 3 + `R26`/audit; post-`d921658b` ≥ 2k) |
