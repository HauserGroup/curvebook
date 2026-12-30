# Bug classes

The work list for [improvement runs](GOAL.md), most important first. Each class has a rule that must always hold, bugs that broke it, and a commit from before those bugs were fixed, for proving the guard.

States: `open` (no guard yet), `guarded` (guard on `main`), `partial` (guard on `main` with known gaps), `rejected` (a run showed that a guard does not work here). The maintainer decides the order. A run changes only its own row, and may suggest a new class in its report.

| Class | State | Rule |
|---|---|---|
| [table-edits](#table-edits) | `guarded` | Editing a table's layout never changes which groups an analysis or graph compares |
| [import-fidelity](#import-fidelity) | `guarded` | Every value in a file is imported unchanged, or the user is told |
| [untouched-dialogs](#untouched-dialogs) | `guarded` | Confirming a dialog without an edit changes nothing |
| [same-everywhere](#same-everywhere) | `guarded` | The same request gives the same result from every entry point |
| [honest-methods](#honest-methods) | `guarded` | The methods text describes the calculation that ran |
| [visible-target](#visible-target) | `guarded` | A command acts only on the table and cells the user can see are selected |
| [degenerate-data](#degenerate-data) | `guarded` | Data without information never gives a confident answer |

## table-edits

After a sort, an inserted or appended row, an inserted column, a level reorder, a rename or an exclusion, every control group, chosen pair, bracket and baseline refers to the same named groups as before. Otherwise the result fails with a message that names what is missing.

| Known bugs | Prove on |
|---|---|
| `CB-1640` sorting or inserting rows · `CB-1641` inserting a column in a grouped table · `CB-1642` the same through a transformed copy · `CB-1643` reordering levels | `2b4a344b1` |
| `CB-2106` ANCOVA control · `CB-2107` control that switches between row and column · `CB-2118` brackets in grouped bars | `a15b25938` |

**Guard:** `crates/engine/tests/core_suite/table_edit_invariants/` (7 modular files, 90 tests across `mod.rs`, `worlds_groups.rs`, `worlds_xy_mv.rs`, `structure_edits.rs`, `workflows_and_hooks.rs`, `named_errors.rs`, `pipeline_and_reshape.rs`) + `table_edit_invariants_decisions.rs` + `group_references.rs` (107 tests total, ~28s, zero `#[should_panic]` tripwires; [run of 2026-12-28](runs/2026-12-28-table-edits.md), [run of 2026-12-29](runs/2026-12-29-table-edits.md)). Covers all 33/33 `AnalysisKind` and 8/8 `TransformAnalysisSpec` variants (compile-time exhaustive match), every `R34.8` layout edit and random edit sequence, named missing/excluded-group error checks (closing 2026-12-28 `F14`), templates, merged projects, duplicated families, `sheet.applyPipeline`, page layouts (`LiveTable` / `EmbeddedResultTable`), Monte Carlo MV tracking, Contingency NNT, all 2026-12-29/30 maintainer decisions (`F5`, `F6`, Cochran–Armitage blank-column handling, `F13`, `F23`, `F24`, `F25`, `F32`, plus `F25/12e`, `F4b`, `F7b`, `F44b`, `F59d`), and companion tests across `chart`, `chart-core`, `methods-report`, `doc`, `fit`, `monte-carlo`, `transform`, `stats*`, `ui-state`, and `ui-egui`. Add any new analysis, edit, or layout surface to one of those tables.

**Intentional allowances (confirmed 2026-12-29):** Partial-row live links on sort stay range-based with an explicit warning (`F32`).

## import-fidelity

Write tables with known values to each format, import them, and compare every cell, error value and exclusion. Differences are allowed only with a warning that names them.

| Known bugs | Prove on |
|---|---|
| `CB-1753` superscript joined to the number | `2b4a344b1` |
| `CB-2115` plate wells shifted left · `CB-2116` superscript in Excel cells | `5a9cbe622` |
| `CB-2037` grouped thousands · `CB-2038` lost end dates · `CB-2039` X moved into Y · `CB-2043` and `CB-2044` wrong lower error | `4b41010df` |

**Extend:** the `proptest!` suites in `crates/format`, `crates/format-pzfx` and `crates/format-xlsx`. Compare with the values that were written, not with a second import: a mistake made the same way twice would not show.

## untouched-dialogs

For a saved analysis, transform or layout with settings other than the defaults, open the dialog, visit every tab, and confirm. The saved settings are identical.

| Known bugs | Prove on |
|---|---|
| `CB-2064` Page Layout removes the legend and grid | `24eb26a5b` |
| `CB-2076` standard deviations dropped · `CB-2077` paired t test cannot be confirmed | `8e09269b4` |
| `CB-2085` zero-X substitute removed · `CB-2086` small constants lost | `350d33f6c` |

**Guard:** `crates/ui-egui/tests/ui_shell_suite/untouched_dialogs_{stats,fit_transform,layout}/` ([run of 2026-12-29](runs/2026-12-29-untouched-dialogs.md)). Covers all 33 `AnalysisKind` variants (compile-time exhaustive `match`), all 8 `TransformAnalysisSpec` variants, `NonlinearFitSpec`, Power Studio, Page Layout Composer, Graph/App/Workspace modals, and Trailing Studio inspectors across `en`/`de` locales, tab visits, focus/blur, Apply+OK+Cancel, toggle-back retention, and reopen isolation. All 51 verified findings (including `F9` `ChangeDataAnalyzed`) are fixed and guarded.

## same-everywhere

The desktop command, CLI, batch file and MCP tool store the same settings and give the same numbers. Options that do not apply are refused, not ignored.

| Known bugs | Prove on |
|---|---|
| `CB-2083` `math` transform also logs Y from the CLI and MCP, but not from the dialog | `350d33f6c` |
| `CB-2057` naming the default graph kind changes the graph | `cda244eab` |
| `CB-2111` selected columns ignored | `c77d6cf1f` |

**Guard:** `crates/engine/tests/core_suite/same_everywhere_guard.rs` + `same_everywhere_guard_pass2.rs` ([run of 2026-12-29](runs/2026-12-29-same-everywhere.md)), cross-referenced from `typed_command_parity.rs` (12 tests, 0.28s). Sweeps all 153/153 commands in `cmd::registry()` with zero exceptions, explicit vs omitted defaults across all 9 table archetypes and schema-declared defaults, shorthand vs full-object round-trips (14 analyses/transforms), `selected_data_sets` role-column parity and arity rejection, multi-caller/alias/typed-wire parity, nested unknown-key rejection, explicit `null` on non-`Option` fields, all 15 contradictory alias pairs, mode/method-specific gating across 20 `AnalysisKind` variants and 7 `column_roles` siblings, `info.*` single-sheet fallback, and non-analysis table/graph/layout/sheet/project/edit/export-service invariants. Companion automated guards cover end-to-end 4-frontend parity including default 300 DPI / Deflate PNG & TIFF exports (Engine vs CLI Direct vs CLI Batch vs MCP, `apps/curvebook-cli/tests/cli_suite/cross_frontend_parity.rs`), MCP schema-vs-runtime & headless-vs-live parity (`crates/mcp/tests/mcp_suite/schema_runtime_parity.rs`), 43-entry × 17-fixture desktop catalog ↔ dialog ↔ engine parity (`crates/ui-state/src/dialogs_canvas/analysis_catalog_parity_tests.rs`), and 13-method / 7-action / all-`UI_COMMANDS` `control_io` + 9-modal + live-control parity (`crates/ui-egui/src/control_io/parity_guard_tests.rs`, `crates/ui-egui/tests/ui_shell_suite/ui_parity_ux.rs`, `apps/curvebook/src/live_control/tests.rs`).

**Intentional allowances (approved 2026-12-29):** Desktop `Analyze...` keeps sheet-adaptive defaults on matched Column / Grouped / 3-way tables while explicit Engine shorthands stay literal (strictly tracked in `PINNED_DIVERGENCES`); Group II legacy/compat tolerances remain intentionally accepted (`project.exportPrism` / MCP `.prism` `experimental`, `thumbnail --size` clamp, `mcp --control-token-file` without port, and pinned graph tolerances `G3c`/`G4c`/`G5b`/`G6b`/`G14`).

## honest-methods

For every analysis and option, the method, correction and number of comparisons in the methods text match the result sheet.

| Known bugs | Prove on |
|---|---|
| `CB-1855` unadjusted *P* values labelled adjusted | `2b4a344b1` |
| `CB-2030` ignored formula reported as used · `CB-2034` wrong test explained · `CB-2035` effect sizes left out | `bb86c83f5` |

**Guard:** `check_methods_report_honesty` and `check_result_sheet_label_honesty` in `crates/testkit/src/metamorphic/runner.rs` (`methods_honesty/*`), driven by the exhaustive generated suites in `crates/engine/tests/core_suite/methods_report/honest_groups/` and `crates/engine/tests/core_suite/methods_report/honest_models/` ([run of 2026-12-29](runs/2026-12-29-honest-methods.md)). They cover all 33 `AnalysisKind` variants (compile-time exhaustive match), all 5 `ResultStatus` variants, PlainText/Markdown/LaTeX × Methods/FullReport scopes, result-sheet headers/footnotes/checklists/assumptions, and graph/CLD/nested/dispersion/diagnostic captions. Add any new analysis, option, fallback, or figure caption mode there.

## visible-target

With split view, a second table or a results sheet open, paste, exclude, clear and a pending cell edit change only the table and cells shown as selected.

| Known bugs | Prove on |
|---|---|
| `CB-1819` paste at the wrong end · `CB-1877` paste into unselected cells · `CB-1963` paste over a hidden table | `2b4a344b1` |
| `CB-2088` F6 writes to the other table · `CB-2117` exclusion on a hidden table | `8d4a55a43` |

**Guard:** `crates/ui-egui/tests/human_wf_suite/visible_target_grid/`, `crates/ui-egui/tests/human_wf_suite/visible_target_split/`, and `apps/curvebook/tests/desktop_suite/visible_target_host.rs` ([run of 2026-12-29](runs/2026-12-29-visible-target.md)). Uses real human-path pointer/keyboard events (`EguiWfHarness`; see [pitfall 6](../pitfalls.md#6-treating-semantic-agent-harness-tests-as-proof-of-human-gui-parity)) and desktop-host native-menu/clipboard/modal/overlay/background-worker guards across single-table, multi-table, split-view (sheet-pair combinations and seeded state-machine fuzzing), X-column ranges, discontiguous selections, pending inline edits, MV formula bar, Info sheets, and Layout/Graph canvases. All 36 verified findings (including maintainer decisions F14a, F26b, F33b, and F35b) are fixed and guarded.

## degenerate-data

Constant responses, empty groups, one distant X value and extreme scales give a correct answer, a blank or a clear error. They never give a significant result, a perfect fit or a zero error bar.

| Known bugs | Prove on |
|---|---|
| `CB-2110` significant effects for a constant response | `bb86c83f5` |
| `CB-2031` fit stops early · `CB-2109` impossible error bars · `CB-2112` *R*² of 1 for a constant response | `c77d6cf1f` |

**Guard:** `crates/engine/tests/core_suite/degenerate_data_guard/` (15 tests across 6 submodules, 0 strict expected failures, cross-referenced from `metamorphic_coherence.rs`; [run of 2026-12-29](runs/2026-12-29-degenerate-data.md)). Sweeps constant responses (exact and 1-ULP rounding), empty/singleton/all-excluded/zero-margin/rank-deficient inputs, one distant X value, extreme scales (`5e-324` through `1e308`), huge offsets (`1e12`–`1e17`), transform error propagation (GUM §5.1.2 `FirstOrderDeltaMethod`, `ReplicateEndpoints`, and `#55` partial-OOD `UpperLowerLimits`), chart SVG error bars, and methods reports through public `Session::execute` JSON commands. All 61 verified findings (including separated logistic GLM F15, paired multiple-row t-tests F5b, overdetermined noiseless nonlinear CIs, `SummaryPointError::SpreadOverflow`, and zero-variance Bartlett / Variance F-test sheets) are resolved and guarded.
