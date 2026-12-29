# Bug classes

The work list for [improvement runs](GOAL.md), most important first. Each class has a rule that must always hold, bugs that broke it, and a commit from before those bugs were fixed, for proving the guard.

States: `open` (no guard yet), `guarded` (guard on `main`), `partial` (guard on `main` with known gaps), `rejected` (a run showed that a guard does not work here). The maintainer decides the order. A run changes only its own row, and may suggest a new class in its report.

| Class | State | Rule |
|---|---|---|
| [table-edits](#table-edits) | `partial` | Editing a table's layout never changes which groups an analysis or graph compares |
| [import-fidelity](#import-fidelity) | `guarded` | Every value in a file is imported unchanged, or the user is told |
| [untouched-dialogs](#untouched-dialogs) | `guarded` | Confirming a dialog without an edit changes nothing |
| [same-everywhere](#same-everywhere) | `partial` | The same request gives the same result from every entry point |
| [honest-methods](#honest-methods) | `guarded` | The methods text describes the calculation that ran |
| [visible-target](#visible-target) | `open` | A command acts only on the table and cells the user can see are selected |
| [degenerate-data](#degenerate-data) | `open` | Data without information never gives a confident answer |

## table-edits

After a sort, an inserted or appended row, an inserted column, a level reorder, a rename or an exclusion, every control group, chosen pair, bracket and baseline refers to the same named groups as before. Otherwise the result fails with a message that names what is missing.

| Known bugs | Prove on |
|---|---|
| `CB-1640` sorting or inserting rows · `CB-1641` inserting a column in a grouped table · `CB-1642` the same through a transformed copy · `CB-1643` reordering levels | `2b4a344b1` |
| `CB-2106` ANCOVA control · `CB-2107` control that switches between row and column · `CB-2118` brackets in grouped bars | `a15b25938` |

**Guard:** `crates/engine/tests/core_suite/table_edit_invariants.rs` ([run of 2026-12-28](runs/2026-12-28-table-edits.md)). It applies every single layout edit, then random sequences, to tables that carry many analyses, and compares everything by name. Add a new analysis or setting to one of its tables. `group_references.rs` in the same folder has fixed cases.

**Known gaps:** open findings awaiting design decisions or follow-up: Bland-Altman X vs non-first Y (F5), three-way ANOVA blank 5th column (F6), excluded curve-fit control status (F13), raw index in excluded-control error messages (F14), MANOVA/stratified default columns (F23), table conversion (F24), positional matching in pipelines/CSV replace (F25), and partial-row live links on sort (F32, now warns). Templates, merged projects and duplicated families were probed once and were right, but the guard does not cover them.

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

**Guard:** `crates/engine/tests/core_suite/same_everywhere_guard.rs` ([run of 2026-12-29](runs/2026-12-29-same-everywhere.md)), cross-referenced from `typed_command_parity.rs`. Sweeps explicit vs omitted defaults across all table archetypes and schema-declared defaults, shorthand vs full-object round-trips (14 analyses/transforms), `selected_data_sets` role-column parity and arity rejection, multi-caller/alias/typed-wire parity, and unknown/inapplicable option refusal across all 7 open-map commands and method/mode-specific options. Companion applicability tests live in `crates/engine/src/services/export/tests.rs`, `crates/mcp/tests/mcp_suite/`, `apps/curvebook-cli/src/cmd_convert_tests.rs`, `crates/ui-egui/src/control_io/export_clipboard.rs`, and `crates/ui-state/src/dialogs_canvas/analysis_catalog.rs`.

**Known gaps:** open items awaiting maintainer decisions: `analyze.run` open-map acceptance (F2, strict expected failure in guard; 3 pinned tests), `stats.pca`/`pcr` `parallel_analysis_seed` (`7` in UI tests vs `42` in engine), `stats.clustering` `k_means_k` (`Some(3)` in UI tests vs `None` in engine/docs), MCP/live-control export defaults (`144`/`150` DPI + `lzw` vs `300` DPI + `deflate`), `transform.select` `target_archetype` (`Column` vs `Xy` vs `MultipleVariables`), and batch-only `info.*` single-sheet `sheet_id` auto-fill.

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

**Extend:** `human_wf_suite` in `crates/ui-egui`. Use real key and pointer events; see [pitfall 6](../pitfalls.md#6-treating-semantic-agent-harness-tests-as-proof-of-human-gui-parity).

## degenerate-data

Constant responses, empty groups, one distant X value and extreme scales give a correct answer, a blank or a clear error. They never give a significant result, a perfect fit or a zero error bar.

| Known bugs | Prove on |
|---|---|
| `CB-2110` significant effects for a constant response | `bb86c83f5` |
| `CB-2031` fit stops early · `CB-2109` impossible error bars · `CB-2112` *R*² of 1 for a constant response | `c77d6cf1f` |

**Extend:** `crates/engine/tests/core_suite/metamorphic_coherence.rs`. Numerical expectations need an independent source, as `AGENTS.md` requires.
