# Extending CurveBook

Follow the existing seams below whenever adding a capability. Every user-facing action must preserve **headless-first parity** (accessible via `curvebook-engine`, CLI, MCP, and GUI where applicable) and satisfy [AGENTS.md](../AGENTS.md) and [docs/pitfalls.md](pitfalls.md).

## Extension Matrix ("You want to add -> Where -> How")

### Engine command (`CommandSpec`)

- **Where:** `crates/engine/src/cmd/{project,edit,sheet,table,info,analysis,graph,layout,export}.rs` (per-area `specs()` slices), assembled by `build_registry()` / `cmd::registry()` in `crates/engine/src/cmd/mod.rs`
- **How:** Name the ID per [docs/command-ids.md](command-ids.md) (`<area>.<camelCaseAction>`). Add one `CommandSpec` to the owning area's `specs()` slice with its `CommandGroup`, accurate `Effects` bitflags (e.g. `MUTATES_DOCUMENT`, `WRITES_FILESYSTEM`, `MAY_DISCARD_DATA`, `IDEMPOTENT`; read-only commands carry no mutating flag, see `Effects::read_only_hint`), `input_schema`, `enabled` predicate, and typed `run` handler (parameters parsed via `serde_path_to_error`). Never rename shipped IDs. Add sweep/unit tests (`crates/engine/tests/core_suite/command_sweep_props.rs`, `crates/engine/tests/core_suite/registry_and_errors.rs`) and run `cargo xtask commands` / `cargo xtask commands --check`.

### UI command (`UiCommandSpec`)

- **Where:** `crates/ui-egui/src/menus/ui_commands.rs` (`UI_COMMANDS`) + `crates/ui-egui/` menu/panel wiring + generated `crates/mcp/src/ui_catalog.rs`
- **How:** Choose a `ui.*` (or `app.*`) ID per [docs/command-ids.md](command-ids.md). Add a `UiCommandSpec` entry using its named fields (`id`, `label`, `shortcut`, `params_doc`, `summary`, `beginner`, `rank: ActionRank`). Wire its UI handler in `crates/ui-egui`, and add localized entries for every locale in `crates/ui-egui/locales/catalog.tsv`. Run `cargo xtask ui-commands` so `crates/mcp/src/ui_catalog.rs` regenerates cleanly, then verify `cargo xtask ui-commands --check` and `cargo xtask i18n-report`.

### Cursor

- **Where:** `crates/tools/src/cursors.toml`, `crates/tools/src/lib.rs` (`Cursor` enum), `UiApp::active_cursor` in `crates/ui-egui/src/lib.rs`
- **How:** Add the `Cursor` variant in `crates/tools/src/lib.rs` and a matching `[[cursor]]` entry (`name`, `hotspot`, `when`) in `crates/tools/src/cursors.toml`; select it from `UiApp::active_cursor`. Record any new cursor image files in [ASSETS.md](../ASSETS.md) and run `cargo test -p curvebook-tools` + `cargo xtask assets`.

### Statistical / Scientific `AnalysisKind`

- **Where:** `crates/doc/src/analysis.rs` (`AnalysisKind`, typed spec and result structs), `crates/doc/src/analysis/descriptor.rs` (`AnalysisKindId`, `AnalysisKindDescriptor`, `ALL_ANALYSIS_DESCRIPTORS`), and `crates/doc/src/analysis/finite.rs`; `crates/stats` / `crates/fit` / `crates/transform`; `crates/engine` (`dag.rs`, `cmd/analysis.rs`, `methods_report.rs`); `crates/chart` when the result is graphable; `crates/ui-egui` (`dialogs_canvas/`, `inspect.rs`, `egui_shell/`); `xtask/src/docs_site/registries.rs`.
- **How:** [`ALL_ANALYSIS_DESCRIPTORS`](../crates/doc/src/analysis/descriptor.rs) is the declarative single source of truth for `AnalysisKind` metadata, guarded by zero-wildcard compile-time exhaustive matches in `AnalysisKindId::from_kind` and `AnalysisKindId::descriptor`. Adding a variant makes the compiler stop at every *exhaustive* `match` listed below; check the remaining *wildcard* sites by hand.
  1. **Model & descriptor (`curvebook-doc`).** Add the typed spec struct and variant in `crates/doc/src/analysis.rs`, keeping serde compatibility (follow [file-formats.md](file-formats.md) if a persisted shape changes). Compiler stops:
     - `AnalysisKind::derive_auto_title` (`crates/doc/src/analysis.rs`),
     - `AnalysisKindId::from_kind` and `AnalysisKindId::descriptor` (`crates/doc/src/analysis/descriptor.rs`, enforced at compile time alongside `ALL_ANALYSIS_DESCRIPTORS` uniqueness/bijection checks), and
     - `kind_first_non_finite_float` (`crates/doc/src/analysis/finite.rs` — add a finiteness check for every user-set float).
     Add the matching `AnalysisKindId` variant and `AnalysisKindDescriptor` entry in `ALL_ANALYSIS_DESCRIPTORS` (`slug`, `serde_variant`, `title`, `short_label`, `description`, `domain`, `recompute_strategy`, `ui_category`, `compatible_table_kinds`, `canonical_shorthand`, `shorthands`, `canonical_param_keys`, `ui_catalog_ids`, `docs_anchor`), plus variant-level compatibility rules in `AnalysisKind::is_compatible_with` (`analysis.rs`) only if sub-method parameters refine `compatible_table_kinds` (`has_method_specific_table_rules: true`). Add a representative variant entry to `crates/doc/tests/doc_suite/analysis_descriptors.rs`.
  2. **References to other sheets or Info constants** (only if the spec holds hooks or sheet IDs). *Wildcard:* `AnalysisKind::hooked_sources` and `AnalysisKind::upstream_sheet_ids` (`crates/doc/src/analysis.rs`), `ProjectDocument::upstream_dependencies` (`crates/doc/src/project.rs`); `validate_analysis_hooks_and_bounds`, `detect_dependency_cycles`, and `break_hook_edge_in_result_sheets` (`crates/format/src/archive.rs`); `remap_analysis_hooks` (`crates/engine/src/cmd/helpers.rs` and `cmd/sheet.rs`); `count_analysis_hooks` (`crates/engine/src/cmd/project.rs`).
  3. **Math.** Implement it in `crates/stats`, `crates/transform`, or `crates/fit` with peer-reviewed citations, edge-case coverage, and `D1` oracle checks (NIST StRD or verified reference values).
  4. **Routing (`crates/engine/src/dag.rs`).** `recompute_result_sheet` reads `descriptor_for_kind(&existing.analysis.kind).recompute_strategy` (`AnalysisRecomputeStrategy`) exhaustively with zero wildcards: `Transform` -> `execute_analysis_transform` (`crates/transform/src/ops/mod.rs`), `Fit` -> `curvebook_fit::execute_analysis` (`crates/fit/src/result.rs`), `PowerWithInfoHooks` -> `resolve_power_analysis_with_info_hooks`, and `Stats` -> `curvebook_stats::run_analysis` (`crates/stats/src/lib.rs`).
     - A new statistics kind only needs an arm in `run_analysis` (compiler stop) plus `AnalysisRecomputeStrategy::Stats` in its descriptor.
     - A new transform or fit kind selects `AnalysisRecomputeStrategy::Transform` or `AnalysisRecomputeStrategy::Fit` in its descriptor and adds an arm in `execute_analysis_transform` or `curvebook_fit::execute_analysis`.
  5. **Engine and automation.**
     - Compiler stop: `describe_analysis_kind` (`crates/engine/src/methods_report.rs`) for the methods report text.
     - Command wiring (`crates/engine/src/cmd/analysis.rs`): the descriptor contract supplies `domain` (`AnalysisDomainKind`), `supports_table_kind` / `is_compatible_with`, `shorthands` (`descriptor_by_shorthand`), `canonical_param_keys`, `supports_multiplicity`, and `auto_selects_mv_numeric_columns`; wire per-kind constructor defaults, field overrides, and semantic checks in `resolve_kind_shorthand`, `infer_default_kind`, `apply_shorthand_kind_overrides`, and `validate_analysis_spec_semantics` (and check `validate_map_keys_for_kind` / `is_key_allowed_for_kind`).
     - Regenerate `docs/commands.md` and the schemas (`cargo xtask commands`, `cargo xtask schemas`) if any schema text changes.
  6. **Graphs** (only if the result can be plotted). *Wildcard:* the extractors in `crates/chart/src/` (`multivariate_layout/`, `survival_cat/`, `xy/`, `equation_box/`, `column_grouped/`).
  7. **GUI and documentation site.** `xtask/src/docs_site/registries.rs` (`analysis_kind_slug`, `all_analysis_kinds_meta`) and `xtask/src/docs_site/sitemap.rs` read directly from `ALL_ANALYSIS_DESCRIPTORS` and `descriptor_for_kind`; add the corresponding `{#analysis-<slug>}` entry to `docs/reference/analyses.md` (and `xtask/tests/r12_docs_site.rs`) so `cargo xtask docs-site --check` passes. The catalog and parameter dialogs in `crates/ui-egui` (`dialogs_canvas/`, `inspect.rs`, `egui_shell/`) use *wildcard* arms; expose the new parameters and result views there and document them for CLI and MCP users.

### Curve-fit `ParametricModel`

- **Where:** `crates/fit/src/library/{pharma,curves,nist}.rs` (resolved via `get_builtin_model` / `list_builtin_equations` in `crates/fit/src/library/mod.rs`)
- **How:** Implement `ParametricModel` (`id`, `name`, `category`, `param_names`, `eval`, optional analytical `grad`, deterministic `initial_guess`, optional `default_bounds` / `derived_transforms`) with peer-reviewed textbook reference in doc comments. Register it by adding its ID to the category's `*_EQUATION_IDS` list and resolver (`resolve_pharma_model` / `resolve_curve_model` / `resolve_nist_model`), add NIST StRD / `D1` validation tests (including bad/degenerate initial inputs returning typed `Err`, never panics).

### `Importer` / `Exporter` format

- **Where:** `crates/format/src/registry.rs` (`Importer` / `Exporter` traits, `FormatDescriptor`, `FormatRegistry::default_registry()`), parser modules under `crates/format/src/` (`pzfx/`, `csv.rs`, `export.rs`, and the `.prism` archive module); consumers `apps/curvebook-cli/src/cmd_convert.rs`, `apps/curvebook/src/desktop_host.rs`, `crates/mcp/src/formats.rs`
- **How:** Implement `Importer` / `Exporter` cleanly (no panics or unchecked indexing on adversarial/malformed inputs; document format assumptions neutrally in clean-room terms) with a `FormatDescriptor` (`id`, `label`, `extensions`, `kind`). Lowercase `".pzfx files"` and `".prism files"` naming is specifically allowed over clean-room and branding principles (`AGENTS.md` §1; `cargo xtask brands`) and should be preferred in user-facing labels and documentation where appropriate (keep bare/capitalised competitor product names and vendor-authored fixtures out). Register it in `FormatRegistry::default_registry()` so CLI, desktop host, and MCP pick it up. Use `curvebook-platform` atomic writes for file outputs. Add round-trip and malformed-input tests (see `crates/format/tests/format_suite/versioned_and_seams.rs`).

### Locale / UI string

- **Where:** `crates/ui-egui/locales/catalog.tsv` (compiled via `crates/ui-egui/build.rs` and queried in `crates/ui-egui/src/i18n.rs`); [localization guide](localization.md)
- **How:** Add a row in `crates/ui-egui/locales/catalog.tsv` with translations in every locale column without duplicating existing keys. Run `cargo xtask i18n-report` (runs `i18n::tests::untranslated_report` in `curvebook-ui-egui`) to verify `0` missing catalog or command keys, and `cargo test -p curvebook-ui-egui --lib i18n`.

### Checked shared-state lock (`curvebook_platform::sync`)

- **Where:** `crates/platform/src/sync.rs` (`Mutex`, `RwLock`, `LockError`, `LockLimits`), enforced workspace-wide by `disallowed-types` in [`clippy.toml`](../clippy.toml)
- **How:** Prefer single-owner state or message passing first. When shared mutable state across threads is genuinely needed, wrap it in `curvebook_platform::sync::Mutex::named` or `RwLock::named` instead of `std::sync::{Mutex, RwLock}` (never place `#[allow(clippy::disallowed_types)]` outside `crates/platform/src/sync.rs`). Keep guards short-lived (never perform rendering, I/O, or callbacks while holding a lock), label intentionally long critical sections with `lock_long_job` / `read_long_job` / `write_long_job`, surface or recover from `LockError::{WouldDeadlock, TimedOut, Poisoned}` without `unwrap()` / `catch_unwind`, and verify `cargo xtask ci wasm` stays green (the wrapper avoids `Instant::now()` and watchdog threads on `wasm32-unknown-unknown`).

### Persisted-file version / migration

- **Where:** `crates/format/src/versioned.rs` (`VersionStep`, `upgrade`, `PREFERENCES_MIGRATION_STEPS`), `crates/format/src/archive.rs` (`MIGRATION_STEPS`), config loaders in `apps/curvebook/src/main.rs`
- **How:** Bump the format version constant (`CURRENT_SCHEMA_VERSION`, `CURRENT_PREFERENCES_VERSION`, or the envelope's `format_version`), add a deterministic forward `VersionStep` migration to the matching steps slice (a compile-time assert ties slice length to the version), verify that reading a newer unsupported version fails safely without overwriting disk state ([docs/file-formats.md](file-formats.md)), add checked-in golden fixture tests, and regenerate schemas with `cargo xtask schemas` (`--check` in CI).

### Asset (icon, image, SVG, sample)

- **Where:** Asset directory (never `.ttf`/`.otf`/`.woff`/`.woff2`!) + [ASSETS.md](../ASSETS.md) + [ATTRIBUTION.md](../ATTRIBUTION.md)
- **How:** Verify the asset licence matches [docs/licences.md](licences.md). Add the file (never commit binary font files). Add a metadata row to [ASSETS.md](../ASSETS.md) and third-party credit to [ATTRIBUTION.md](../ATTRIBUTION.md) if applicable. Run `cargo xtask assets` (and `cargo xtask ico` if Windows icon sources changed).

### Writing a workflow test

- **Where:** [`crates/ui-egui/tests/human_wf_suite/human_wf_*.rs`](../crates/ui-egui/tests/human_wf_common/workflow_run.rs), shared clean-room fixtures in [`crates/testkit/src/wf_datasets.rs`](../crates/testkit/src/wf_datasets.rs), and [`docs/gui-workflows.md`](gui-workflows.md) §6.2
- **How:** Start from an empty `UiApp` with `WorkflowRun::start("WF-NN")` (or `WorkflowRun::start_with_clipboard("WF-NN", clip)` for OS clipboard inputs). Drive all five ordered stages strictly through rendered widgets (`Create` via Welcome Hub / Power Studio / Import, `Enter` via grid/title/clipboard input, `Configure` via Analyze / `Cmd+T` / `FormatGraph` / `modal.ok`, `Verify` via `verify_reference(...)` comparing GUI scalars, tab cells, or `GraphSpec` against a fresh headless `curvebook_engine::Session` over a `curvebook-testkit::wf_datasets` fixture (`D1`), and `LiveEdit` via `live_edit(...)` asserting `ResultStatus::UpToDate` and expected change or invariance), then call `run.finish()?` (enforcing zero `intent_errors`, zero background-thread panics, `assert_zero_shortcut_compliance`, all-Beta-locale §9.4 layout gates, and `< 50 ms` input-to-paint latency). Do not call `from_app`, `app_mut`, `state_mut`, `execute_command`, `Session::from_document`, `dispatch_gui_action`, or `if` / `if let` `find_by_widget_id(` guards (`cargo xtask status` enforces this statically; see [Pitfall #7](pitfalls.md#7-existence-only-assertions-and-seeded-workflow-tests)).

---

## Writing user documentation

Apply these rules whenever creating or editing hand-written user guides under `docs/reference/` or `docs/mcp-for-beginners.md` (verified by `cargo xtask docs-site --check`):

- **Lead with the user's task.** Put the steps a person needs to accomplish first. Keep crate names, Rust struct or enum names, roadmap IDs (`R*.*`), internal `QOL-*` tags, and `.rs` test filenames out of user-facing prose (`docs-site --check` fails on roadmap and `QOL-*` IDs in hand-written guides and reports `.rs` filenames). When citing statistical or fitting validation, name only verified published oracle sources and link to the matching evidence document under `docs/evidence/`.
- **Reserve `` `code` `` for literal input and output.** Use inline code only for commands, filenames, file extensions, CLI flags, environment variables, keyboard shortcuts, formula syntax, or exact JSON/option keys. Do not wrap ordinary English terms or menu labels in backticks; write menu paths in bold with single angle-quote separators (for example **File › Export**).
- **Write short, scannable prose and compact tables.** Aim for one idea per sentence (roughly 20–25 words or fewer) and use numbered lists for step-by-step procedures. Keep table cells to a concise value or short phrase, and place multi-sentence caveats, guards, or exceptions below the table. Use **bold** only for UI labels and key warnings.
- **Follow repository naming and stability rules.** Prefer lowercase `.pzfx files` and `.prism files` naming (`AGENTS.md` §1), never name competitor products, never hardcode mutable counts in hand-written prose ([Pitfall #2](pitfalls.md#2-hardcoded-headline-counts-going-stale)), and preserve existing `{#anchor}` IDs so inbound links never break.

### Choose the page type first

Every published page is one of four types (Diátaxis; Procida, [diataxis.fr](https://diataxis.fr/)). Mixing types is the most common reason a page "reads unnaturally": a tour that lists every menu is reference material wearing a tutorial's title.

| Type | Reader's question | CurveBook home |
|---|---|---|
| **Tutorial** | "Teach me; I am new." | `desktop-gui.md` (first-run lesson) |
| **How-to guide** | "Help me do this task." | `workflows/*.md` |
| **Reference** | "What exactly does this do?" | `using-the-app.md`, `tables.md`, `analyses.md`, `fitting.md`, `graphs.md`, `files.md`, generated `registry/*` |
| **Explanation** | "Help me understand why." | `concepts.md` |

Name the type in the audience banner (for example `<!-- Audience: Tier 1 Scientist Guide (tutorial) — ... -->`). When a page needs material of another type, link to that page instead of absorbing it.

### Writing a tutorial

A tutorial is a lesson, not a tour: the reader learns by doing one real task and succeeding. Apply these rules to `desktop-gui.md` and any future tutorial page.

| Rule | In practice | Basis |
|---|---|---|
| **T1 Promise one concrete outcome.** | Open with what the reader will have made and roughly how long it takes ("By the end you will have fitted a dose-response curve and exported the figure"). | Merrill 2002 (problem-centred); Diátaxis *Tutorials* |
| **T2 One realistic task, one dataset, start to finish.** | Print a small clean-room dataset on the page and carry it through every step. Do not switch examples mid-page. | Carroll 1990 (real tasks first); Merrill 2002 |
| **T3 One path only.** | Give one menu route per action. Leave out alternative routes, shortcut lists, and option catalogues; at most one shortcut, after the menu path. Put the rest in reference pages. | Chandler & Sweller 1991 (extraneous load); Kalyuga et al. 2003 (extra detail that helps experts hinders novices); Carroll & Rosson 1987 |
| **T4 Each step is action plus result.** | Write a step as: the goal (if not obvious), one action, then what the reader should now see. Add "If you see … instead" only for likely mistakes. | van der Meij & Gellevij 2004 (goal, prerequisites, action, reaction, warnings) |
| **T5 Give checkable expected values.** | State the numbers the reader should see (rounded), taken from a verified oracle run of the exact page dataset, so readers know they did it right. | Merrill 2002 (feedback during application) |
| **T6 Plan one problem to notice and fix.** | Build a realistic snag into the data (for example an outlier) and let the reader find and fix it with an ordinary feature. | van der Meij & Carroll 1995 (support error recognition and recovery) |
| **T7 Explain only at the moment of need.** | One or two sentences of "why" beside the step that needs it; link to explanation or reference pages for depth. | Carroll 1990 (minimise reading); Diátaxis *Tutorials* |
| **T8 Show only what the step needs.** | Crop screenshots to the region the step refers to and place each one directly beside that step. Avoid decorative whole-window images. | Chandler & Sweller 1991 (split attention); Clark & Mayer 2016 (contiguity and coherence) |
| **T9 Close the loop.** | End with a short "What you learned" list and "Where next" links to how-to guides and reference pages. | Merrill 2002 (integration) |
| **T10 Teach only verified paths.** | Every GUI step must be performed by a passing five-stage `WorkflowRun` test, cited in an HTML comment beside the step ([Pitfall #6](pitfalls.md#6-treating-semantic-agent-harness-tests-as-proof-of-human-gui-parity)). Expected values (T5) must come from the same engine the test verifies against. | CurveBook rule |
| **T11 Walk it through as a newcomer.** | Before a release, step through the page as someone who has never used CurveBook. At each step, check that the page has already said everything the step needs, that the control is easy to spot, and that the result tells the reader it worked. Fix every gap. | Wharton et al. 1994 (cognitive walkthrough); Carroll 1990 |

How-to guides (`workflows/*.md`) follow T4, T7, and T10, but may assume the reader knows the basics and may offer alternatives.

**References**

- Carroll, J. M. (1990). *The Nurnberg Funnel: Designing Minimalist Instruction for Practical Computer Skill.* MIT Press. ISBN 978-0-262-03163-9.
- Carroll, J. M., & Rosson, M. B. (1987). Paradox of the active user. In J. M. Carroll (Ed.), *Interfacing Thought: Cognitive Aspects of Human-Computer Interaction* (pp. 80–111). MIT Press.
- Chandler, P., & Sweller, J. (1991). Cognitive load theory and the format of instruction. *Cognition and Instruction*, 8(4), 293–332. doi:10.1207/s1532690xci0804_2.
- Clark, R. C., & Mayer, R. E. (2016). *e-Learning and the Science of Instruction* (4th ed.). Wiley. ISBN 978-1-119-15866-0.
- Kalyuga, S., Ayres, P., Chandler, P., & Sweller, J. (2003). The expertise reversal effect. *Educational Psychologist*, 38(1), 23–31.
- Merrill, M. D. (2002). First principles of instruction. *Educational Technology Research and Development*, 50(3), 43–59. doi:10.1007/BF02505024.
- Procida, D. *Diátaxis: a systematic approach to technical documentation authoring.* [diataxis.fr](https://diataxis.fr/) (see the *Tutorials* and *How-to guides* pages).
- van der Meij, H., & Carroll, J. M. (1995). Principles and heuristics for designing minimalist instruction. *Technical Communication*, 42(2), 243–261.
- Wharton, C., Rieman, J., Lewis, C., & Polson, P. (1994). The cognitive walkthrough method: A practitioner's guide. In J. Nielsen & R. L. Mack (Eds.), *Usability Inspection Methods* (pp. 105–140). Wiley.
- van der Meij, H., & Gellevij, M. (2004). The four components of a procedure. *IEEE Transactions on Professional Communication*, 47(1), 5–14. doi:10.1109/TPC.2004.824292.
