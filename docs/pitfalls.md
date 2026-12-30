# Known Pitfalls (CurveBook Rules)

Rules distilled from CurveBook incidents and automated audits. Automated class-wide invariant guards live in [docs/audit/classes.md](audit/classes.md); topic-specific Rust, persistence, OS, MCP, and UI checklists live in [docs/pitfalls-engineering.md](pitfalls-engineering.md). Keep `#1`–`#37` headings stable (referenced across code and docs).

**Quick index:**
- **Docs & registries:** [#1 Unimplemented abstractions](#1-documenting-a-commandspec-registry-that-did-not-exist) · [#2 Hardcoded counts](#2-hardcoded-headline-counts-going-stale) · [#3 Stale codegen](#3-editing-source-registries-without-regenerating-derived-artifacts) · [#4 Positional tuples](#4-positional-tuple-destructuring-scrambling-ui_commands-fields-in-mcp)
- **Files, containment & budgets:** [#5 Atomic saves](#5-non-atomic-curvebook-saves-risking-truncation-on-crash) · [#11 Write guards & dirty flags](#11-saveexport-clobbering-dirty-flag-clearing-and-path-containment-gaps) · [#12 Budgets & pre-auth](#12-unbounded-parser-solver-and-control-plane-budgets-and-shutdown-reply-races) · [#23 Symlinks & ambient `std::fs`](#23-workdirguard-trailing-slash-symlink-normalization-and-ambient-stdfs-toctou) · [#24 MCP async tasks](#24-mcp-async-task-ttl-from-completion-cancelcompletion-locking-and-bounded-session-retention) · [#26 Post-write retryability](#26-post-commit--post-write-error-ambiguity-and-misclassified-retryability) · [#30 Split-root paths](#30-disjoint-split-root-path-directionality-and-duplicated-path-sanitizers)
- **GUI, state & perf:** [#6 Harness != human](#6-treating-semantic-agent-harness-tests-as-proof-of-human-gui-parity) · [#7 Seeded workflows](#7-existence-only-assertions-and-seeded-workflow-tests) · [#13 Panes, overlays & pending edits](#13-cross-sheet-selection-leaks-split-modal-arbiters-and-ignored-recalcreports) · [#14 Desktop startup](#14-desktop-startup-failures-on-windows-wgpu-adapters-headless-unix-and-corrupt-journals) · [#16 Raw `egui` controls](#16-invisible-raw-egui-controls-frozen-hover-states-and-gui-sanity-sweeps) · [#17 Locale & import fidelity](#17-locale-mismatch-numeric-parsing-causing-1000-corruption) · [#20 Per-frame work](#20-per-frame-egui-recomputation-full-document-scans-and-heavy-deep-clones) · [#21 `consume_key` & `ov.enabled`](#21-egui-consume_key-modal-stealing-and-ovenabled-gating) · [#28 Undo & CoW buffers](#28-undobatch-snapshot-amplification-redundant-recovery-checkpoints-and-non-shared-buffers) · [#31 Background commits](#31-background-worker-commit-staleness-gpu-recovery-bypass-and-desktop-lifecycle-traps) · [#32 DAG fingerprints](#32-dag-early-cutoff-fingerprint-completeness-invalidation-and-binary-hashing) · [#33 Pipeline ordering](#33-inspection-coupled-ui-layout-focusdrag-gating-and-importexport-pipeline-ordering) · [#34 Sentinels, frozen guards & wrappers](#34-default-value-sentinels-frozen-sheet-write-guards-focus-opener-lifecycle-and-ui-wrapper-drift) · [#35 Positions, titles & remapping](#35-bare-positions-titles-and-selections-that-change-meaning-between-layers) · [#36 Untouched dialogs](#36-dialogs-that-misstate-or-change-settings-the-user-did-not-touch) · [#37 Parallel paths & parity](#37-parallel-paths-for-one-operation-and-options-dropped-without-notice)
- **Statistics, numerics & banned APIs:** [#8 Oracles](#8-white-box-mirror-oracles-unpinned-generators-and-inline-magic-floats) · [#9 Banned APIs](#9-panicking-clamp-raw-stdsync-locks-and-eguicombobox-popup-traps) · [#10 Honest methods](#10-methods-reports-stating-spec-intent-instead-of-the-executed-method) · [#18 Exhaustive spec matches](#18-schema-evolution-omissions-in-archetype-conversion-hook-sanitization-and-analysis-scope-helpers) · [#19 Numerical edge cases](#19-numerical-edge-cases-subnormal-underflow-loops-non-nested-comparisons-and-unpinned-boundaries) · [#22 Subnormals & `NaN`](#22-subnormal-10--scale-overflow-a--b--00-underflow-max00-nan-masking-and-nanomolar-scale-collapse) · [#29 Hot-path algorithms](#29-quadraticdense-scientific-loops-redundant-sorts-and-re-parsing-immutable-archives)
- **Tests & CI:** [#15 Repo-text tests](#15-repository-text-tests-failing-ci-on-every-legitimate-bump) · [#25 Regressions & weak tests](#25-remediation-induced-regressions-incomplete-cache-keys-and-weakened-regression-tests) · [#27 Fail-closed `xtask`](#27-fail-closed-xtask-policy-gates-and-root-scoped-directory-skips)

---

## 1. Documenting a `CommandSpec` Registry That Did Not Exist
Never document planned abstractions as live code; label planned work explicitly. Update [`CommandSpec`](../crates/engine/src/cmd/mod.rs), handler, schema, and sweep tests together (`cargo xtask commands --check`, `cargo xtask schemas --check`).

## 2. Hardcoded Headline Counts Going Stale
Never hardcode mutable counts (commands, tests, analyses, models, locales, crates, LOC) in prose; read live values from [docs/STATUS.md](STATUS.md), [docs/commands.md](commands.md), `cargo xtask stats --exact`, or `cargo xtask i18n-report`.

## 3. Editing Source Registries Without Regenerating Derived Artifacts
Single-source shared registries in the lowest owning layer (`UI_COMMANDS` in L5 `curvebook-ui-nav`). Whenever changing `cmd::registry()`, persisted schemas, `catalog.tsv`, or `cursors.toml`, regenerate derived files in the same commit (`cargo xtask commands`, `schemas`, `--check`).

## 4. Positional Tuple Destructuring Scrambling `UI_COMMANDS` Fields in MCP
Never use homogeneous positional tuples for shared lookup tables; use named struct fields (`UiCommandSpec`, `CommandSpec`).

## 5. Non-Atomic `.curvebook` Saves Risking Truncation on Crash
Route all replace-style persistent writes through `curvebook_platform::fs::write_atomic` / `write_atomic_guarded` ([`crates/platform/src/fs/mod.rs`](../crates/platform/src/fs/mod.rs)); see [pitfalls-engineering.md#files-persistence-and-atomic-writes](pitfalls-engineering.md#files-persistence-and-atomic-writes).

## 6. Treating Semantic Agent-Harness Tests as Proof of Human GUI Parity
Every `[x]` claim in [docs/evidence/user-interface.md](evidence/user-interface.md) (outside `*(agent harness)*`) and non-zero `Human path` in [docs/gui-workflows.md](gui-workflows.md) §6.2 must cite a passing human-path test or recorded walkthrough; semantic harness tokens never qualify (`cargo xtask status`).

## 7. Existence-Only Assertions and Seeded Workflow Tests
Human-path GUI tests must start from an empty `UiApp` via [`WorkflowRun::start`](../crates/ui-egui/tests/human_wf_common/workflow_run.rs), complete all five stages (`Create`, `Enter`, `Configure`, `Verify` against a headless `Session` oracle, `LiveEdit`), and pass `finish()` (`cargo xtask status` rejects bypasses and conditional `find_by_widget_id` guards).

## 8. White-Box Mirror Oracles, Unpinned Generators, and Inline Magic Floats
Numerical oracles live in `tests/oracles/*.json` loaded via [`curvebook_testkit::oracle`](../crates/testkit/src/oracle/mod.rs) and generated by pinned R (`rproj.toml`/`rproj.lock`) or PEP 723 Python calling independent packages or published tables—never CurveBook's own formulas (`cargo xtask citations`, [`.github/workflows/oracles.yml`](../.github/workflows/oracles.yml)). Never loosen existing tolerances.

## 9. Panicking `.clamp(...)`, Raw `std::sync` Locks, and `egui::ComboBox` Popup Traps
All of these are banned in [`clippy.toml`](../clippy.toml): use `curvebook_math::SafeClamp::clamp_or_lo`, `Vec::try_remove` (instead of panicking `Vec::remove`), `Duration::try_from_secs_f{32,64}`, `curvebook_platform::sync::{Mutex, RwLock}` (`::named`, `*_long_job`, drop guards before callbacks), and `egui_shell::widgets::dropdown`. No `#[allow(clippy::disallowed_*)]` outside `crates/platform/src/sync/`.

## 10. Methods Reports Stating Spec Intent Instead of the Executed Method
Derive methods reports, `FullReport`, result-sheet headers/footnotes (`build_multiplicity_tab_with_spec`), significance stars, and CLD/graph captions from what actually executed (method, fallback, effective alpha/threshold, and `ResultStatus`), never raw spec intent.
- `Failed` sheets never claim an analysis ran; `FrozenStale` sheets disclose staleness and cite their snapshot rather than mutated live columns.
- Gate optional clauses (trend test, median-ratio CI, Wilson CI, DeLong AUC, nested F/LRT, separation/aliasing) on whether that computation actually produced output; never label unadjusted *P* values as adjusted or log-ratio statistics as arithmetic differences.
- Directional tests take an explicit `AlternativeHypothesis` (never branch on observed sample sign); propagate `ImportWarning`s through every adapter and open path.

## 11. Save/Export Clobbering, Dirty-Flag Clearing, and Path-Containment Gaps
Validate budgets and path policies before writing or mutating `dirty`/`file_path`. Use `AtomicWriteGuard` + `FileFingerprint` with per-user private lock dirs and per-project locks for `.curvebook.d/`; never clear `dirty` on non-native export, Save As, or diverged batch rollback. Confine external paths via [`WorkdirGuard`](../crates/platform/src/path_guard.rs) / [`ConfinedDir`](../crates/platform/src/confined_fs.rs), store secrets via [`private_fs`](../crates/platform/src/private_fs/mod.rs), require explicit authorization for external links, and cap unpacked directory bytes.

## 12. Unbounded Parser, Solver, and Control-Plane Budgets (and Shutdown Reply Races)
Enforce explicit memory/work budgets (including cumulative multi-page PDF raster caps and SFNT/GSUB step caps) and cooperative cancellation on every importer, parser, markup scanner, solver, DSL evaluator, resampling loop, search worker ([`site/search-worker/worker/options.mjs`](../site/search-worker/worker/options.mjs)), and control queue—including fast paths and fallbacks—failing with typed errors. Check control-plane capacity before executing inline-token commands ([`control_io/transport/mod.rs`](../crates/ui-egui/src/control_io/transport/mod.rs)) and drain queued replies before closing on shutdown ([`live_control/mod.rs`](../apps/curvebook/src/live_control/mod.rs)).

## 13. Cross-Sheet Selection Leaks, Split Modal Arbiters, and Ignored `RecalcReport`s
- Route every grid, canvas, menu, toolbar, context-menu, find, and shortcut action through the focused visible pane's explicit `(sheet_id, pane_id)` and sheet-checked selection accessors (`selection_belongs_to`, `paste_anchor_for_sheet`, `selected_ranges_for_sheet`)—never `doc.active_sheet_id`, `.first()`/`.last()`, or stale cross-pane buffers (`secondary_info_view`, `MultiGridAuxState`, `formula_bar`).
- Keep `focused_split_pane` synced with `doc.active_sheet_id` across Swap, split presets, delete, undo/redo, and close/reopen; reset all ephemeral pane/draft state in `reset_ephemeral_project_state()`.
- Gate modals, stage overlays (Welcome Hub/Launcher/Portfolio), native menus, `ClipboardPaste`, shortcuts, and Tier-2 toolbars through [`ActiveModalKind`](../crates/ui-egui/src/lib.rs) and `!active_frozen`; commit or cancel open inline cell edits *before* executing mutating toolbar/dock/pane-switch actions; refuse discontiguous paste over unselected holes and unselected-table paste/cut/delete fallbacks. Keep `#[must_use]` on `RecalcReport` and `RecalcSummary`.

## 14. Desktop Startup Failures on Windows `wgpu` Adapters, Headless Unix, and Corrupt Journals
Default Windows `wgpu` to `Backends::DX12` only with lazy `is_surface_supported` probing, gate native dialogs on `has_native_display_server` (never from a catch-all panic hook), and fall back to an isolated per-instance journal when held or corrupt; see [pitfalls-engineering.md#child-processes-and-os-integration](pitfalls-engineering.md#child-processes-and-os-integration).

## 15. Repository-Text Tests Failing CI on Every Legitimate Bump
Put repository-file checks in `cargo xtask` gates (`workflows`, `policy`, `licenses`, `status`) with actionable errors, never in crate tests; never copy hashes, versions, or file lists as test literals.

## 16. Invisible Raw `egui` Controls, Frozen Hover States, and GUI Sanity Sweeps
Use bordered `ui_kit` / `FormCtx` choice controls, pill chips, radios, and steppers (raw `SelectableLabel` / borderless `DragValue` render invisibly under transparent theme fills). Never call `.fill(...)` on `egui::Button` outside hover-aware `ui_kit` helpers; `.wrap()` (never `.truncate()`) tooltips; pair every `Next` stepper with `Previous`/`Back`; clean up pick-one preset side-effects; verify via [`gui_sanity_sweeps.rs`](../crates/ui-egui/tests/ui_shell_suite/gui_sanity_sweeps.rs).

## 17. Locale-Mismatch Numeric Parsing Causing 1000× Corruption
- Route UI numeric editors through `FormCtx::f64_input` / `parse_localized_number_input` ([`formatting.rs`](../crates/ui-egui/src/grid_view/formatting.rs)) and test under both `dot_comma` and `comma_semicolon` locales. Never read stored values back from rounded display text, and never infer behaviour from titles/labels (store explicit fields like `forest_ratio_scale`).
- On file import, reject or warn on nonzero scientific underflow to `0.0` (e.g. `1e-999`), respect workbook `date1904` epochs, preserve `Label`/`Categorical` leading-zero IDs, preserve `*` exclusion flags and rich-text superscripts/subscripts, and warn whenever text is coerced to a number.

## 18. Schema-Evolution Omissions in Archetype Conversion, Hook Sanitization, and Analysis Scope Helpers
Use exhaustive struct/enum destructuring (never `_ =>` on `AnalysisKind`, `GraphSpec`, or archetype variants) in remappers, hook walkers, and scope inspectors ([`convert/mod.rs`](../crates/engine/src/cmd/table/convert/mod.rs), [`descriptor/mod.rs`](../crates/doc/src/analysis/descriptor/mod.rs), [`crates/doc/src/remap.rs`](../crates/doc/src/remap.rs)). Update all remappers and descriptors in the same commit as any spec change and test every `AnalysisKind` variant.

## 19. Numerical Edge Cases: Subnormal Underflow Loops, Non-Nested Comparisons, and Unpinned Boundaries
Test special functions and solvers on positive subnormals (`f64::MIN_POSITIVE`, `5e-324`), near-overflow extremes (`1e308`), fractional sample sizes, constant data with non-dyadic means (`0.1`), and exact `<`/`<=` boundaries ([`.github/workflows/mutants.yml`](../.github/workflows/mutants.yml)). Guard model-comparison *F*/LRT tests with explicit nesting checks, report undefined results as undefined with a reason, and check for turning points and poles before transforming interval limits.

## 20. Per-Frame `egui` Recomputation, Full-Document Scans, and Heavy Deep Clones
Never parse files, run blocking disk probes, scan `MAX_ROWS`/dependency graphs, hash full image buffers, or deep-clone `Session`/`ProjectDocument`/import buffers inside an `egui` frame. Cache previews and derived contexts by document revision/fingerprint, look up `egui` temp caches in place via `ctx.data_mut`, compute hover tooltips lazily, keep UI-only intents off undo snapshots, and encode only clipboard formats the active platform consumes.

## 21. `egui` `consume_key` Modal Stealing and `ov.enabled` Gating
Gate every `consume_key` and shortcut handler behind `ActiveModalKind` (and `!ctx.wants_keyboard_input()` for non-modal shortcuts). Filter `graph.regression_overlays` by `ov.enabled` in UI, render, and export paths.

## 22. Subnormal `1.0 / scale` Overflow, `a * b < 0.0` Underflow, `.max(0.0)` NaN Masking, and Nanomolar Scale Collapse
Divide by `scale` directly (or guard `scale.is_normal()`) rather than multiplying by `1.0 / scale`; test opposite signs with `a.signum() != b.signum()` (never `a * b < 0.0`); propagate `NaN` instead of masking with `.max(0.0)`; use scale-relative tolerances rather than hardcoded `1e-15` denominator floors.

## 23. `WorkdirGuard` Trailing-Slash Symlink Normalization and Ambient `std::fs` TOCTOU
Normalize trailing `/` and `.` before leaf symlink checks in [`path_guard.rs`](../crates/platform/src/path_guard.rs) and open files via anchored handles (`ConfinedDir` / `curvebook_platform::fs`; `cargo xtask layers` bans raw `std::fs::OpenOptions` and `std::fs::canonicalize` outside `curvebook-platform`).

## 24. MCP Async Task TTL-From-Completion, Cancel/Completion Locking, and Bounded Session Retention
Measure async task TTL from `completed_at`, serialize cancel/completion transitions under one lock, and bound task/session retention; see [pitfalls-engineering.md#mcp-and-control-surfaces](pitfalls-engineering.md#mcp-and-control-surfaces).

## 25. Remediation-Induced Regressions, Incomplete Cache Keys, and Weakened Regression Tests
Prove every regression test red-first and assert the specific error code plus offending field/name or JSON pointer (never bare `.is_err()` or uninspected `BadInput`). Key every cache on all inputs it reads (selection, locale, shortcuts) and clear session caches on Cancel and Preferences save; test desktop-host interception ([`file_ops.rs`](../apps/curvebook/src/desktop_host/file_ops.rs)) for every `NATIVE_EXPORT_SPECS` entry. Before closing any fix, grep for every sibling caller/entry point.

## 26. Post-Commit / Post-Write Error Ambiguity and Misclassified Retryability
Never mark post-write or post-commit mutating RPCs `retryable: true`, and exclude `WRITES_FILESYSTEM` / `LAUNCHES_PROCESS` commands from rollback-only async tasks ([`effects.rs`](../crates/engine/src/cmd/effects.rs), [`tasks.rs`](../crates/mcp/src/protocol/tasks.rs)). Report already-committed steps on batch budget overflow and branch strictly on typed error/status variants, never English prose.

## 27. Fail-Closed `xtask` Policy Gates and Root-Scoped Directory Skips
Propagate walk and parse errors in `xtask` gates instead of `unwrap_or_default()` / `if let Ok(...)` ([`scan_util.rs`](../xtask/src/scan_util.rs), [`rust_lex.rs`](../xtask/src/rust_lex.rs)); scope `target`/`dist`/`corpus` skips to workspace-root paths only, and test method-call forms and lexer edge cases.

## 28. Undo/Batch Snapshot Amplification, Redundant Recovery Checkpoints, and Non-Shared Buffers
Keep cell/result buffers on CoW [`SharedVec<T>`](../crates/doc/src/shared.rs), suppress inner undo snapshots inside atomic batches, replay undo/redo through the WAL rather than full-project checkpoints, and scope validation/link/override scans to dirty targets. Fast undo deltas (`SingleCellDelta`) must bail out whenever recalculation mutates secondary sheets (e.g. `EmbeddedResultTable` / `LiveTable` `selected_rows`).

## 29. Quadratic/Dense Scientific Loops, Redundant Sorts, and Re-Parsing Immutable Archives
Exploit problem structure in hot loops (block-diagonal REML, linear multiplicity passes, `select_nth_unstable_by`, shared sorts/bootstraps, key statistical memos on all params including `alpha`) and pass immutable archive bytes through without re-parsing, indexing `.xlsx`/ZIP members lazily ([`archive/io.rs`](../crates/format-core/src/archive/io.rs)).

## 30. Disjoint Split-Root Path Directionality and Duplicated Path Sanitizers
Distinguish read vs. write intent on every path-policy helper, command `path_access`, and metadata probe, and keep JSON path sanitization single-sourced in [`crates/engine/src/path_policy/roots.rs`](../crates/engine/src/path_policy/roots.rs); see [pitfalls-engineering.md#mcp-and-control-surfaces](pitfalls-engineering.md#mcp-and-control-surfaces).

## 31. Background-Worker Commit Staleness, GPU Recovery Bypass, and Desktop Lifecycle Traps
Fence every background-worker commit on captured `spawn_mutation_seq` and project/window identity (cloning only a history-free `ProjectDocument`). Separate fatal `device_lost` from non-fatal `on_uncaptured_error`, and require a verified journal checkpoint before bypassing close prompts. For monotonic `Instant`, `accept()` backoff, PID checks, and pre-`execve` guard drops, see [pitfalls-engineering.md#child-processes-and-os-integration](pitfalls-engineering.md#child-processes-and-os-integration).

## 32. DAG Early-Cutoff Fingerprint Completeness, Invalidation, and Binary Hashing
Union every column and parameter an analysis reads into `analyzed_column_indices` ([`scope.rs`](../crates/doc/src/result/scope.rs)), thread or invalidate `Session.recalc_fingerprints` on every mutating recalc path ([`fingerprint.rs`](../crates/engine/src/dag/fingerprint.rs)), and hash cell buffers directly via binary tags + `f64::to_bits()` instead of allocating intermediate JSON `Vec<u8>`s.

## 33. Inspection-Coupled UI Layout, Focus/Drag Gating, and Import/Export Pipeline Ordering
Reconcile delete-plan `cascade` flags with `plan.roots`, gate spring-loaded canvas gestures on window focus and absence of active drags, and reparse `LiteralText` columns *before* blank-collapse and text exclusion filters. For `FrameInspectMeta`, `ctx.data_mut`, and pre-BiDi PDF `/ActualText`, see [pitfalls-engineering.md#ui-and-rendering](pitfalls-engineering.md#ui-and-rendering).

## 34. Default-Value Sentinels, Frozen-Sheet Write Guards, Focus-Opener Lifecycle, and UI Wrapper Drift
Persist explicit overrides as `Option<T>` or explicit flags—never default-value sentinels ([`figure_style.rs`](../crates/chart-core/src/figure_style.rs)). Enforce frozen-sheet write guards on every mutation path and preserve `analyzable_data` metadata across `recalc`. Clear/frame-stamp focus-opener records on every close path (restore menu focus on keyboard dismissal only). When suppressing default small-*n* error bars, keep raw replicates visible. Consolidate UI tooltips/buttons on [`FormCtx`](../crates/ui-egui/src/egui_shell/form_ctx/mod.rs) and `ui_kit::show_domain_help_tooltip` with localized title and body.

## 35. Bare Positions, Titles, and Selections That Change Meaning Between Layers
- **Respect every index space:** Document what each stored index counts and convert at the boundary (`Xy` `Multivariate` uses `0 = X, 1 = Y0` while other analyses use `0 = Y0`; grouped/multi-Y `NonlinearRegression` indexes `selected_data_sets` by curve `__cb_y_<slot>`; Contingency NNT `nnt_outcome_column` is in `selected_data_sets` space). Never use titles as identities where duplicates exist.
- **Poison, never silently rebind:** When a referenced column, row, control, pair, anchor, baseline, or `InfoSheet` disappears, never silently rebind—poison with a non-revivable sentinel (`POISON_COL_SENTINEL` / `unresolved-info`) and fail naming what is missing via `error_context` unless an explicit warning-backed fallback (e.g. template positional matching) or lossless incompatible round-trip contract applies. Never clamp to `0`, fall back silently to `ColumnMin` / `doc.info_sheets[0]`, or shrink `selected_data_sets` on a `mid = len / 2` split.
- **Pin implicit ordering and capture donor metadata:** Pin `EntryOrder -> Explicit` (including MV graph overrides) before row edits, pin initial `[level_0, level_1]` / `reference_levels` in `AnalysisSpec::level_numbering` across table edits and Monte Carlo resamples (reset on explicit `analysis.updateParams` column or direction changes), and snapshot donor `ResultSheet.{scalars, tabs, analyzable_data}` *before* `clear_results: true` in clone/pipeline paths.
- **Remap every dependent surface:** Route all row, column, subcolumn, and level edits through [`crates/engine/src/cmd/table/convert/`](../crates/engine/src/cmd/table/convert/mod.rs) across transforms, graphs, `ComparisonBracket`s, `ModelEquation`s, `LiveTable`s, `EmbeddedResultTable`s, and hooks. In charts, derive fallback colors/patterns from `series.palette_slot.unwrap_or(idx)` and gate live `SourceCellId` attachment on `res.is_computed_up_to_date()`.

## 36. Dialogs That Misstate or Change Settings the User Did Not Touch
- Opening, visiting tabs, focusing/blurring fields without typing (`f64_input_validated` unchanged guard), or confirming an untouched dialog must leave the spec identical and emit zero no-op undo commits; test with non-default saved specs under both locales.
- Cancel, Escape, and same-sheet reopen must clear ephemeral drafts and validation errors (including collapsed/inactive tabs and shared error flags).
- Show *effective* values (`effective_sphericity_correction()`), write the field the engine reads, preserve user-entered values when toggling a mode/constraint away and back within the same open modal session (without adding persisted shadow fields to `ProjectDocument`), and hide or disable (with a reason) any control the engine ignores.

## 37. Parallel Paths for One Operation, and Options Dropped Without Notice
- Give every operation one shared execution and option-validation implementation across Engine, CLI (direct and batch), MCP, `control_io`, live `--control`, and Desktop UI (`preview`, first import, reshape/tidy pivot, and live refresh share [`crates/engine/src/cmd/table/import/`](../crates/engine/src/cmd/table/import/mod.rs) without lossy UI text re-serialization or dropped warnings/filters). Keep headless defaults literal and identical across callers, and document any sheet-adaptive Desktop UI pre-fills explicitly (`PINNED_DIVERGENCES`).
- Reject unknown keys (top-level and nested), contradictory aliases, and inapplicable mode/method/format options on every caller—never silently ignore or rewrite canonical keys. Passing an explicit default value must match omitting it, and every import/export must report anything it omitted.
