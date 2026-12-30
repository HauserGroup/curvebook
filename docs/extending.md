# Extending CurveBook

Follow the existing seams below whenever adding a capability. Every user-facing action must preserve **headless-first parity** (accessible via `curvebook-engine`, CLI, MCP, and GUI where applicable) and satisfy [AGENTS.md](../AGENTS.md) and [docs/pitfalls.md](pitfalls.md).

## Extension Matrix ("You want to add -> Where -> How")

### Engine command (`EngineCommand` & `CommandSpec`)

- **Where:** `crates/engine/src/cmd/command.rs` (`EngineCommand`, `CommandPathAccess`, invoking `define_engine_commands!` from `command_macro.rs` over `command_groups_core.rs` and `command_groups_analysis_graph.rs`) and `crates/engine/src/cmd/{project/,edit.rs,sheet.rs,table.rs,info.rs,analysis/,graph.rs,layout/,image.rs,export.rs}` (typed `*Params` structs and `exec_*` handlers), assembled into `cmd::registry()` via `EngineCommand::ALL_SPECS` in `crates/engine/src/cmd/mod.rs`
- **How:** Name the ID per [docs/command-ids.md](command-ids.md) (`<area>.<camelCaseAction>`). Define a typed `*Params` struct (`Serialize`, `Deserialize`, `JsonSchema`, `#[serde(deny_unknown_fields)]`) and a `pub(crate) fn exec_<name>(ctx: &mut Ctx<'_>, parsed: <Params>) -> Result<CommandOutcome, EngineError>` handler in the owning area module. Add one unified row in `crates/engine/src/cmd/command_groups_{core,analysis_graph}.rs` (`define_engine_commands!`) under its `CommandGroup` with `id`, `params`, `exec`, required explicit `path_access` (`none`, `opt(field)`, or `custom` for multi-path/open-map `CommandPathAccess` impls), `label`, `menu_path`, optional `shortcut`, `summary`, `beginner`, accurate `Effects` bitflags (e.g. `MUTATES_DOCUMENT`, `WRITES_FILESYSTEM`, `MAY_DISCARD_DATA`, `IDEMPOTENT`; read-only commands carry no mutating flag, see `Effects::read_only_hint`), optional `input_schema` override (defaults to `command_schema::<Params>`), and `enabled` predicate. `CommandSpec::run` is derived automatically from `EngineCommand::decode_wire_with_spec` + `execute`, so wire (`Session::execute`) and typed (`Session::execute_typed`) callers share one declaration and one `ExternalPathPolicy` seam. Never rename shipped IDs. Add sweep/parity/unit tests (`crates/engine/tests/core_suite/command_sweep_props.rs`, `crates/engine/tests/core_suite/typed_command_parity.rs`, `crates/engine/tests/core_suite/registry_and_errors.rs`) and run `cargo xtask commands` / `cargo xtask commands --check` and `cargo xtask schemas --check`.

### UI command (`UiCommandSpec`)

- **Where:** `crates/ui-nav/src/ui_commands/mod.rs` (`UI_COMMANDS`, single-sourced in L5 `curvebook-ui-nav` and re-exported by `curvebook-ui-egui` and `curvebook-mcp`) + `crates/ui-egui/` menu/panel wiring
- **How:** Choose a `ui.*` (or `app.*`) ID per [docs/command-ids.md](command-ids.md). Add a `UiCommandSpec` entry using its named fields (`id`, `label`, `shortcut`, `params_doc`, `summary`, `beginner`, `rank: ActionRank`, `headless: HeadlessReach`). Set `headless` honestly (`Engine(&[...])` / `Partial(&[...])` naming registered `cmd::registry()` IDs, or `NeedsWindow` / `NeedsOsService` / `EngineGap` when headless reach is absent; `crates/mcp` tests verify every referenced ID exists in `cmd::registry()`). Wire its UI handler in `crates/ui-egui`, and add localized entries for every locale in `crates/i18n/locales/catalog.tsv`. Verify with `cargo xtask status` and `cargo xtask i18n-report`.

### CLI subcommand (`CLI_COMMANDS`)

- **Where:** `apps/curvebook-cli/src/cli_catalog.rs` (`CLI_COMMANDS`, `CliCommandSpec`, `CliFlagSpec`), `apps/curvebook-cli/src/main.rs` (and sibling command handlers), `xtask/src/docs_site/registries/commands.rs` (auto-generates `registry/cli.html`), `docs/reference/automation/cli.md`, and `docs/privacy.html` (if one-shot)
- **How:** Register a `CliCommandSpec` entry in `CLI_COMMANDS` with explicit `default_value` and description for every flag, and wire its subcommand handler under `apps/curvebook-cli/src/`. Document the subcommand and all explicit defaults in `docs/reference/automation/cli.md`, and list it under the one-shot `curvebook-cli` subcommands in `docs/privacy.html` when it executes locally without starting a server. Run `cargo test -p curvebook-cli` and `cargo run -p xtask --features docs-site -- docs-site --check`.

### Core MCP tool, prompt, or resource

- **Where:** `crates/mcp/src/{tools/catalog.rs,prompts.rs,resources.rs}`, `xtask/src/docs_site/registries/commands.rs` (auto-generates `registry/mcp-tools.html`), `docs/reference/automation/mcp.md`, `skills/curvebook/SKILL.md`
- **How:** Add the tool definition (including explicit parameter defaults and annotations), prompt template, or resource descriptor in `crates/mcp/src/{tools/catalog.rs,prompts.rs,resources.rs}` and wire dispatch and tests in `crates/mcp/`. Document the user-facing workflow, parameters, and defaults in `docs/reference/automation/mcp.md` and `skills/curvebook/SKILL.md`. Run `cargo test -p curvebook-mcp` and `cargo run -p xtask --features docs-site -- docs-site --check`.

### User preference key

- **Where:** `crates/format/src/schemas.rs` (`preferences_schema()`), `crates/ui-egui/src/workspace_prefs.rs` (and `crates/format/src/versioned.rs` when migrating persisted shapes), generated `docs/schemas/preferences.schema.json`, `docs/reference/settings.md`, `docs/privacy.html`
- **How:** Declare the key, type, range, and JSON Schema `"default"` in `preferences_schema()` (`crates/format/src/schemas.rs`), wire persistence and default clamping in `crates/ui-egui/src/workspace_prefs.rs` (bumping `CURRENT_PREFERENCES_VERSION` and `PREFERENCES_MIGRATION_STEPS` in `crates/format/src/versioned.rs` if the persisted shape changes), and document the key and its default in `docs/reference/settings.md` and `docs/privacy.html`. Regenerate schemas with `cargo xtask schemas`, then run `cargo xtask schemas --check` and `cargo run -p xtask --features docs-site -- docs-site --check`.

### Cursor

- **Where:** `crates/tools/src/cursors.toml`, `crates/tools/src/lib.rs` (`Cursor` enum), `UiApp::active_cursor` in `crates/ui-egui/src/lib.rs`
- **How:** Add the `Cursor` variant in `crates/tools/src/lib.rs` and a matching `[[cursor]]` entry (`name`, `hotspot`, `when`) in `crates/tools/src/cursors.toml`; select it from `UiApp::active_cursor`. Record any new cursor image files in [ASSETS.md](../ASSETS.md) and run `cargo test -p curvebook-tools` + `cargo xtask assets`.

### Statistical / Scientific `AnalysisKind`

- **Where:** `crates/doc/src/analysis.rs` (`AnalysisKind`, typed spec and result structs), `crates/doc/src/analysis/descriptor/{mod,table,types}.rs` (`AnalysisKindId`, `AnalysisKindDescriptor`, `ALL_ANALYSIS_DESCRIPTORS`), and `crates/doc/src/analysis/finite.rs`; `crates/stats` / `crates/fit` / `crates/transform`; `crates/engine` (`dag.rs`, `cmd/analysis/`); `crates/methods-report/src/describe.rs`; `crates/chart` when the result is graphable; `crates/ui-egui` (`dialogs_canvas/`, `inspect.rs`, `egui_shell/`); `xtask/src/docs_site/registries/{tables,defaults}.rs`.
- **How:** [`ALL_ANALYSIS_DESCRIPTORS`](../crates/doc/src/analysis/descriptor/table.rs) is the declarative single source of truth for `AnalysisKind` metadata, guarded by zero-wildcard compile-time exhaustive matches in `AnalysisKindId::from_kind` and `AnalysisKindId::descriptor`. Adding a variant makes the compiler stop at every *exhaustive* `match` listed below; check the remaining *wildcard* sites by hand.
  1. **Model & descriptor (`curvebook-doc`).** Add the typed spec struct and variant in `crates/doc/src/analysis.rs`, keeping serde compatibility (follow [file-formats.md](file-formats.md) if a persisted shape changes). Compiler stops:
     - `AnalysisKind::derive_auto_title` (`crates/doc/src/analysis.rs`),
     - `AnalysisKindId::from_kind` and `AnalysisKindId::descriptor` (`crates/doc/src/analysis/descriptor/types.rs`, enforced at compile time alongside `ALL_ANALYSIS_DESCRIPTORS` uniqueness/bijection checks in `crates/doc/src/analysis/descriptor/{mod,table}.rs`), and
     - `kind_first_non_finite_float` (`crates/doc/src/analysis/finite.rs` — add a finiteness check for every user-set float).
     Add the matching `AnalysisKindId` variant and `AnalysisKindDescriptor` entry in `ALL_ANALYSIS_DESCRIPTORS` (`slug`, `serde_variant`, `title`, `short_label`, `description`, `domain`, `recompute_strategy`, `ui_category`, `compatible_table_kinds`, `canonical_shorthand`, `shorthands`, `canonical_param_keys`, `ui_catalog_ids`, `docs_anchor`), plus variant-level compatibility rules in `AnalysisKind::is_compatible_with` (`analysis.rs`) only if sub-method parameters refine `compatible_table_kinds` (`has_method_specific_table_rules: true`). Add a representative variant entry to `crates/doc/tests/doc_suite/analysis_descriptors.rs`.
  2. **References to other sheets or Info constants** (only if the spec holds hooks or sheet IDs). *Wildcard:* `AnalysisKind::hooked_sources` and `AnalysisKind::upstream_sheet_ids` (`crates/doc/src/analysis.rs`), `ProjectDocument::upstream_dependencies` (`crates/doc/src/project.rs`), `remap_analysis_kind_references` (`crates/doc/src/remap.rs`); `detect_dependency_cycles` and `break_hook_edge_in_result_sheets` (`crates/format-core/src/archive/validation.rs`); `count_analysis_hooks` (`crates/engine/src/services/inspect.rs`).
  3. **Math.** Implement it in `crates/stats`, `crates/transform`, or `crates/fit` with peer-reviewed citations, edge-case coverage, and `D1` oracle checks (NIST StRD or verified reference values).
  4. **Routing (`crates/engine/src/dag.rs`).** `recompute_result_sheet` reads `descriptor_for_kind(&existing.analysis.kind).recompute_strategy` (`AnalysisRecomputeStrategy`) exhaustively with zero wildcards: `Transform` -> `execute_analysis_transform` (`crates/transform/src/ops/mod.rs`), `Fit` -> `curvebook_fit::execute_analysis` (`crates/fit/src/result/mod.rs`), `PowerWithInfoHooks` -> `resolve_power_analysis_with_info_hooks`, and `Stats` -> `curvebook_stats::run_analysis` (`crates/stats/src/lib.rs`).
     - A new statistics kind only needs an arm in `run_analysis` (compiler stop) plus `AnalysisRecomputeStrategy::Stats` in its descriptor.
     - A new transform or fit kind selects `AnalysisRecomputeStrategy::Transform` or `AnalysisRecomputeStrategy::Fit` in its descriptor and adds an arm in `execute_analysis_transform` or `curvebook_fit::execute_analysis`.
  5. **Engine and automation.**
     - Compiler stop: `describe_analysis_kind` (`crates/methods-report/src/describe.rs`) for the methods report text.
     - Command wiring (`crates/engine/src/cmd/analysis/`): the descriptor contract supplies `domain` (`AnalysisDomainKind`), `supports_table_kind` / `is_compatible_with`, `shorthands` (`descriptor_by_shorthand`), `canonical_param_keys`, `supports_multiplicity`, and `auto_selects_mv_numeric_columns`; wire per-kind constructor defaults, field overrides, and semantic checks in `resolve_kind_shorthand`, `infer_default_kind`, `apply_shorthand_kind_overrides`, and `validate_analysis_spec_semantics` (and check `validate_map_keys_for_kind` / `is_key_allowed_for_kind`).
     - Regenerate `docs/commands.md` and the schemas (`cargo xtask commands`, `cargo xtask schemas`) if any schema text changes.
  6. **Graphs** (only if the result can be plotted). *Wildcard:* the extractors in `crates/chart/src/` (`multivariate_layout/`, `survival_cat/`, `xy/`, `equation_box/`, `column_grouped/`).
  7. **GUI and documentation site.** `xtask/src/docs_site/registries/tables.rs` (`all_analysis_kinds_meta`), `xtask/src/docs_site/registries/defaults.rs`, and `xtask/src/docs_site/sitemap.rs` read directly from `ALL_ANALYSIS_DESCRIPTORS` and `descriptor_for_kind`; add the corresponding `{#analysis-<slug>}` entry to `docs/reference/analyses.md` (and update the owning `docs/reference/analyses/*.md` **Defaults** table and `xtask/tests/docs_site.rs`) so `cargo xtask docs-site --check` passes. The catalog and parameter dialogs in `crates/ui-egui` (`dialogs_canvas/`, `inspect.rs`, `egui_shell/`) use *wildcard* arms; expose the new parameters and result views there and document them for CLI and MCP users.

### Graph kind, axis scale, frame preset, or palette

- **Where:** `crates/doc/src/graph/` (`GraphKind`, `AxisScale`, `FramePreset`), `crates/palette/src/` (`PaletteId`, `ColormapId`), `crates/ui-egui/src/dialogs_canvas/` (`GRAPH_TYPE_OPTIONS`), `crates/ui-egui/src/egui_shell/icons.rs` (`THUMBNAIL_REGISTRY`), `xtask/src/docs_site/registries/graphs.rs` (`build_graphs_page`), `docs/reference/graphs.md`
- **How:** Add the typed enum variant and default behavior in `crates/doc/src/graph/` or `crates/palette/src/` (keeping serde compatibility per [docs/file-formats.md](file-formats.md)). Expose any new graph type in `GRAPH_TYPE_OPTIONS` and `THUMBNAIL_REGISTRY`, ensure `xtask/src/docs_site/registries/graphs.rs` renders it on `registry/graphs.html`, and update `docs/reference/graphs.md` (preserving existing `{#anchor}` IDs per `W9` and updating its **Defaults** table when defaults change). Run `cargo test -p curvebook-doc -p curvebook-palette` and `cargo run -p xtask --features docs-site -- docs-site --check`.

### Statistical or figure default (`SP4.1`)

- **Where:** `crates/doc/src/analysis/assumptions.rs` (`ALL_STATISTICAL_DEFAULT_RATIONALES`), `xtask/src/docs_site/registries/defaults.rs` (auto-generates `registry/defaults.html`), `docs/reference/defaults.md`, the owning `docs/reference/analyses/*.md` or `docs/reference/graphs.md` **Defaults** table, and `docs/release/unreleased-notes.md` (**Action needed**)
- **How:** Every deliberate statistical or figure default must carry a `StatisticalDefaultRationale` entry (`id`, `title`, `brief_rationale`, `when_it_applies`, `reviewer_sentence`) in `ALL_STATISTICAL_DEFAULT_RATIONALES` (`crates/doc/src/analysis/assumptions.rs`, per [`statistical-philosophy.md` `SP4.1`](statistical-philosophy.md#sp4-deliberate-transparent-defaults-familiar-methods-stay-beside-them)) and never alter saved projects silently (`SP4.3`). Update the plain-language rationale and reviewer sentence in `docs/reference/defaults.md`, update the owning `docs/reference/analyses/*.md` or `docs/reference/graphs.md` **Defaults** table, and record an **Action needed** bullet in `docs/release/unreleased-notes.md` explaining how to reproduce prior defaults on new analyses or graphs. Run `cargo test -p curvebook-doc -p curvebook-stats` and `cargo run -p xtask --features docs-site -- docs-site --check`.

### Curve-fit `ParametricModel`

- **Where:** `crates/fit-models/src/library/{pharma/,curves/,nist.rs}` (resolved via `get_builtin_model` / `list_builtin_equations` in `crates/fit-models/src/library/mod.rs`)
- **How:** Implement `ParametricModel` (`id`, `name`, `category`, `param_names`, `eval`, optional analytical `grad`, deterministic `initial_guess`, optional `default_bounds` / `derived_transforms`) with peer-reviewed textbook reference in doc comments. Register it by adding its ID to the category's `*_EQUATION_IDS` list and resolver (`resolve_pharma_model` / `resolve_curve_model` / `resolve_nist_model`), add NIST StRD / `D1` validation tests (including bad/degenerate initial inputs returning typed `Err`, never panics).

### `Importer` / `Exporter` format

- **Where:** `crates/format/src/registry.rs` (`Importer` / `Exporter` traits, `FormatDescriptor`, `FormatRegistry::default_registry()`), parser modules under `crates/format-pzfx/src/`, `crates/format-archive/src/` (`.prism` files), `crates/format-xlsx/src/`, `crates/format-core/src/csv/`, and `crates/format/src/export.rs`; consumers `apps/curvebook-cli/src/cmd_convert.rs`, `apps/curvebook/src/desktop_host/`, `crates/mcp/src/formats/`
- **How:** Implement `Importer` / `Exporter` cleanly (no panics or unchecked indexing on adversarial/malformed inputs; document format assumptions neutrally in clean-room terms) with a `FormatDescriptor` (`id`, `label`, `extensions`, `kind`). Lowercase `".pzfx files"` and `".prism files"` naming is specifically allowed over clean-room and branding principles (`AGENTS.md` §1; `cargo xtask brands`) and should be preferred in user-facing labels and documentation where appropriate (keep bare/capitalised competitor product names and vendor-authored fixtures out). Register it in `FormatRegistry::default_registry()` so CLI, desktop host, and MCP pick it up. Use `curvebook-platform` atomic writes for file outputs. Add round-trip and malformed-input tests (see `crates/format/tests/format_suite/versioned_and_seams.rs`).

### Locale / UI string

- **Where:** `crates/i18n/locales/catalog.tsv` (compiled via `crates/i18n/build.rs` and queried in `crates/i18n/src/lib.rs`, re-exported in `crates/ui-egui/src/i18n.rs`); [localization guide](localization.md)
- **How:** Add a row in `crates/i18n/locales/catalog.tsv` with translations in every locale column without duplicating existing keys. Run `cargo xtask i18n-report` (runs `i18n::tests::untranslated_report` in `curvebook-ui-egui`) to verify `0` missing catalog or command keys, and `cargo test -p curvebook-i18n -p curvebook-ui-egui --lib i18n`.

### Checked shared-state lock (`curvebook_platform::sync`)

- **Where:** `crates/platform/src/sync/mod.rs` (`Mutex`, `RwLock`, `LockError`, `LockLimits`), enforced workspace-wide by `disallowed-types` in [`clippy.toml`](../clippy.toml)
- **How:** Prefer single-owner state or message passing first. When shared mutable state across threads is genuinely needed, wrap it in `curvebook_platform::sync::Mutex::named` or `RwLock::named` instead of `std::sync::{Mutex, RwLock}` (never place `#[allow(clippy::disallowed_types)]` outside `crates/platform/src/sync/`). Keep guards short-lived (never perform rendering, I/O, or callbacks while holding a lock), label intentionally long critical sections with `lock_long_job` / `read_long_job` / `write_long_job`, and surface or recover from `LockError::{WouldDeadlock, TimedOut, Poisoned}` without `unwrap()` / `catch_unwind`.

### Persisted-file version / migration

- **Where:** `crates/format/src/versioned.rs` (`VersionStep`, `upgrade`, `PREFERENCES_MIGRATION_STEPS`), `crates/format-core/src/archive/migration.rs` (`MIGRATION_STEPS`), config loaders in `apps/curvebook/src/main.rs`
- **How:** Bump the format version constant (`CURRENT_SCHEMA_VERSION`, `CURRENT_PREFERENCES_VERSION`, or the envelope's `format_version`), add a deterministic forward `VersionStep` migration to the matching steps slice (a compile-time assert ties slice length to the version), verify that reading a newer unsupported version fails safely without overwriting disk state ([docs/file-formats.md](file-formats.md)), add checked-in golden fixture tests, and regenerate schemas with `cargo xtask schemas` (`--check` in CI).

### Asset (icon, image, SVG, sample)

- **Where:** Asset directory (never `.ttf`/`.otf`/`.woff`/`.woff2`!) + [ASSETS.md](../ASSETS.md) + [ATTRIBUTION.md](../ATTRIBUTION.md)
- **How:** Verify the asset licence matches [docs/licences.md](licences.md). Add the file (never commit binary font files). Add a metadata row to [ASSETS.md](../ASSETS.md) and third-party credit to [ATTRIBUTION.md](../ATTRIBUTION.md) if applicable. Run `cargo xtask assets` (and `cargo xtask ico` if Windows icon sources changed).

### Toolbar icon

- **Where:** `crates/ui-kit/src/icons/catalog.rs` (`define_icon_registry!`, fifth column), `crates/ui-egui/src/egui_shell/top_chrome/{tier2_ribbon.rs,tier2_buttons.rs}`, `assets/ui/icons/material/` or `assets/ui/icons/<name>_solid.svg`, [ASSETS.md](../ASSETS.md), [ATTRIBUTION.md](../ATTRIBUTION.md)
- **How:** Copy the unmodified Material Symbols Rounded `<name>-fill.svg` from the pinned `@material-symbols/svg-500` package (or draw an original solid glyph on the 24-unit grid when no Material glyph reads clearly; [design-language.md §8](design-language.md#8-iconography-and-glyphs)), point the icon's toolbar column at it, and add the `ASSETS.md` row (plus an `ATTRIBUTION.md` row for Material files). The toolbar paints resting glyphs in `icon_ink_neutral` (`20 pt`) except for the 3-tone landmarks in `landmark_ink_for_widget` (`22 pt`, no resting background); destructive actions tint red on hover/press via `is_destructive_toolbar_widget`. Squint-test it beside its neighbours, then run the icon registry test and `captioned_toolbar_all_four_views_share_one_rendered_grid`.

### Writing a workflow test

- **Where:** [`crates/ui-egui/tests/human_wf_suite/human_wf_*.rs`](../crates/ui-egui/tests/human_wf_common/workflow_run.rs), shared clean-room fixtures in [`crates/testkit/src/wf_datasets.rs`](../crates/testkit/src/wf_datasets.rs), and [`docs/gui-workflows.md`](gui-workflows.md) §6.2
- **How:** Start from an empty `UiApp` with `WorkflowRun::start("WF-NN")` (or `WorkflowRun::start_with_clipboard("WF-NN", clip)` for OS clipboard inputs). Drive all five ordered stages strictly through rendered widgets (`Create` via Welcome Hub / Power Studio / Import, `Enter` via grid/title/clipboard input, `Configure` via Analyze / `Cmd+T` / `FormatGraph` / `modal.ok`, `Verify` via `verify_reference(...)` comparing GUI scalars, tab cells, or `GraphSpec` against a fresh headless `curvebook_engine::Session` over a `curvebook-testkit::wf_datasets` fixture (`D1`), and `LiveEdit` via `live_edit(...)` asserting `ResultStatus::UpToDate` and expected change or invariance), then call `run.finish()?` (enforcing zero `intent_errors`, zero background-thread panics, `assert_zero_shortcut_compliance`, all-Beta-locale §9.4 layout gates, and `< 50 ms` input-to-paint latency). Do not call `from_app`, `app_mut`, `state_mut`, `execute_command`, `Session::from_document`, `dispatch_gui_action`, or `if` / `if let` `find_by_widget_id(` guards (`cargo xtask status` enforces this statically; see [Pitfall #7](pitfalls.md#7-existence-only-assertions-and-seeded-workflow-tests)).

---

## Writing user documentation

User-documentation rules—including Diátaxis page types, audience tiers, tutorial rules T1–T11, symptom–cause–fix troubleshooting, menu-path verification, and release-notes conventions—now live in [`docs/documentation-design.md`](documentation-design.md).
