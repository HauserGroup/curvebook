# Bug classes

The work list for [improvement runs](GOAL.md), most important first. Each class has a rule that must always hold, bugs that broke it, and a commit from before those bugs were fixed, for proving the guard.

States: `open` (no guard yet), `guarded` (guard on `main`), `partial` (guard on `main` with known gaps), `rejected` (a run showed that a guard does not work here). The maintainer decides the order. A run changes only its own row, and may suggest a new class in its report.

| Class | State | Rule |
|---|---|---|
| [table-edits](#table-edits) | `partial` | Editing a table's layout never changes which groups an analysis or graph compares |
| [import-fidelity](#import-fidelity) | `partial` | Every value in a file is imported unchanged, or the user is told |
| [untouched-dialogs](#untouched-dialogs) | `partial` | Confirming a dialog without an edit changes nothing |
| [same-everywhere](#same-everywhere) | `partial` | The same request gives the same result from every entry point |
| [honest-methods](#honest-methods) | `partial` | The methods text describes the calculation that ran |
| [visible-target](#visible-target) | `partial` | A command acts only on the table and cells the user can see are selected |
| [degenerate-data](#degenerate-data) | `partial` | Data without information never gives a confident answer |
| [fresh-recalc](#fresh-recalc) | `guarded` | Every live dependent result, graph, hook, and link matches a fresh recalculation from scratch, while frozen results stay untouched and visibly marked stale |
| [undo-and-rollback](#undo-and-rollback) | `guarded` | Undoing any edit or rolling back a failed operation restores the exact prior document, formatting, selection, and dirty state, and frozen sheets refuse mutating edits |
| [honest-figures](#honest-figures) | `partial` | Every plotted mark, axis tick, break, legend entry, and omission warning in a figure faithfully reflects the data and axis limits, without overlapping or unreadable labels |
| [export-fidelity](#export-fidelity) | `guarded` | Every exported file preserves the source's values, styling, text, and physical size — or warns what it dropped — and every interchange export reopens intact |
| [save-and-reopen](#save-and-reopen) | `partial` | Anything CurveBook saves reopens with the same data, links, and figures, older versions migrate without changing meaning, and saves never misreport disk state or resurrect discarded edits |
| [locale-fidelity](#locale-fidelity) | `open` | Under every locale and script, entering, pasting, replacing, converting, and reading numbers or Unicode/RTL text preserves exact values and characters without 1,000× corruption or split graphemes |
| [design-principles](#design-principles) | `partial` | Surfaces, commands, schemas, and UI controls adhere to CurveBook's design principles (`DP1`–`DP7`, `I1`–`I9`, `SP1`–`SP8`, `VP1`–`VP8`, `AGENTS.md`, `pitfalls.md`) with zero silent option drops, closed typed schemas, safe metadata remapping, frozen/modal guards, and locale-consistent hints |
| [shipped-examples](#shipped-examples) | `guarded` | Every shipped `.curvebook` example, built-in `EXAMPLE_PROJECTS` recipe, and canonical figure gallery fixture adheres to CurveBook's statistical and visualisation philosophy (`SP1`–`SP8`, `VP1`–`VP8`) and current document schema |

## table-edits

After a sort, an inserted or appended row, an inserted column, a level reorder, a rename or an exclusion, every control group, chosen pair, bracket and baseline refers to the same named groups as before. Otherwise the result fails with a message that names what is missing.

| Known bugs | Prove on |
|---|---|
| `CB-1640` sorting or inserting rows · `CB-1641` inserting a column in a grouped table · `CB-1642` the same through a transformed copy · `CB-1643` reordering levels | `2b4a344b1` |
| `CB-2106` ANCOVA control · `CB-2107` control that switches between row and column · `CB-2118` brackets in grouped bars | `a15b25938` |

**Guard:** `crates/engine/tests/core_suite/table_edit_invariants/` (7 modular files, 90 tests across `mod.rs`, `worlds_groups.rs`, `worlds_xy_mv.rs`, `structure_edits.rs`, `workflows_and_hooks.rs`, `named_errors.rs`, `pipeline_and_reshape.rs`) + `table_edit_invariants_decisions.rs` + `group_references.rs` (107 tests total, ~28s, zero `#[should_panic]` tripwires; [run of 2026-12-28](runs/2026-12-28-table-edits.md), [run of 2026-12-29](runs/2026-12-29-table-edits.md)). Covers all 33/33 `AnalysisKind` and 8/8 `TransformAnalysisSpec` variants (compile-time exhaustive match), every `R34.8` layout edit and random edit sequence, named missing/excluded-group error checks (closing 2026-12-28 `F14`), templates, merged projects, duplicated families, `sheet.applyPipeline`, page layouts (`LiveTable` / `EmbeddedResultTable`), Monte Carlo MV tracking, Contingency NNT, all 2026-12-29/30 maintainer decisions (`F5`, `F6`, Cochran–Armitage blank-column handling, `F13`, `F23`, `F24`, `F25`, `F32`, plus `F25/12e`, `F4b`, `F7b`, `F44b`, `F59d`), and companion tests across `chart`, `chart-core`, `methods-report`, `doc`, `fit`, `monte-carlo`, `transform`, `stats*`, `ui-state`, and `ui-egui`. Add any new analysis, edit, or layout surface to one of those tables.

**Intentional allowances (confirmed 2026-12-29):** Partial-row live links on sort stay range-based with an explicit warning (`F32`).

**Status (2027-01-02):** Downgraded to `partial` — pre-`v0.5.0` guard does not yet cover code added after `v0.5.0`.

## import-fidelity

Write tables with known values to each format, import them, and compare every cell, error value and exclusion. Differences are allowed only with a warning that names them.

| Known bugs | Prove on |
|---|---|
| `CB-1753` superscript joined to the number | `2b4a344b1` |
| `CB-2115` plate wells shifted left · `CB-2116` superscript in Excel cells | `5a9cbe622` |
| `CB-2037` grouped thousands · `CB-2038` lost end dates · `CB-2039` X moved into Y · `CB-2043` and `CB-2044` wrong lower error | `4b41010df` |

**Extend:** the `proptest!` suites in `crates/format`, `crates/format-pzfx` and `crates/format-xlsx`. Compare with the values that were written, not with a second import: a mistake made the same way twice would not show.

**Status (2027-01-02):** Downgraded to `partial` — pre-`v0.5.0` guard does not yet cover code added after `v0.5.0`.

## untouched-dialogs

For a saved analysis, transform or layout with settings other than the defaults, open the dialog, visit every tab, and confirm. The saved settings are identical.

| Known bugs | Prove on |
|---|---|
| `CB-2064` Page Layout removes the legend and grid | `24eb26a5b` |
| `CB-2076` standard deviations dropped · `CB-2077` paired t test cannot be confirmed | `8e09269b4` |
| `CB-2085` zero-X substitute removed · `CB-2086` small constants lost | `350d33f6c` |

**Guard:** `crates/ui-egui/tests/ui_shell_suite/untouched_dialogs_{stats,fit_transform,layout}/` ([run of 2026-12-29](runs/2026-12-29-untouched-dialogs.md)). Covers all 33 `AnalysisKind` variants (compile-time exhaustive `match`), all 8 `TransformAnalysisSpec` variants, `NonlinearFitSpec`, Power Studio, Page Layout Composer, Graph/App/Workspace modals, and Trailing Studio inspectors across `en`/`de` locales, tab visits, focus/blur, Apply+OK+Cancel, toggle-back retention, and reopen isolation. All 51 verified findings (including `F9` `ChangeDataAnalyzed`) are fixed and guarded.

**Status (2027-01-02):** Downgraded to `partial` — pre-`v0.5.0` guard does not yet cover code added after `v0.5.0`.

## same-everywhere

The desktop command, CLI, batch file and MCP tool store the same settings and give the same numbers. Options that do not apply are refused, not ignored.

| Known bugs | Prove on |
|---|---|
| `CB-2083` `math` transform also logs Y from the CLI and MCP, but not from the dialog | `350d33f6c` |
| `CB-2057` naming the default graph kind changes the graph | `cda244eab` |
| `CB-2111` selected columns ignored | `c77d6cf1f` |

**Guard:** `crates/engine/tests/core_suite/same_everywhere_guard.rs` + `same_everywhere_guard_pass2.rs` ([run of 2026-12-29](runs/2026-12-29-same-everywhere.md)), cross-referenced from `typed_command_parity.rs` (12 tests, 0.28s). Sweeps all 153/153 commands in `cmd::registry()` with zero exceptions, explicit vs omitted defaults across all 9 table archetypes and schema-declared defaults, shorthand vs full-object round-trips (14 analyses/transforms), `selected_data_sets` role-column parity and arity rejection, multi-caller/alias/typed-wire parity, nested unknown-key rejection, explicit `null` on non-`Option` fields, all 15 contradictory alias pairs, mode/method-specific gating across 20 `AnalysisKind` variants and 7 `column_roles` siblings, `info.*` single-sheet fallback, and non-analysis table/graph/layout/sheet/project/edit/export-service invariants. Companion automated guards cover end-to-end 4-frontend parity including default 300 DPI / Deflate PNG & TIFF exports (Engine vs CLI Direct vs CLI Batch vs MCP, `apps/curvebook-cli/tests/cli_suite/cross_frontend_parity.rs`), MCP schema-vs-runtime & headless-vs-live parity (`crates/mcp/tests/mcp_suite/schema_runtime_parity.rs`), 43-entry × 17-fixture desktop catalog ↔ dialog ↔ engine parity (`crates/ui-state/src/dialogs_canvas/analysis_catalog_parity_tests.rs`), and 13-method / 7-action / all-`UI_COMMANDS` `control_io` + 9-modal + live-control parity (`crates/ui-egui/src/control_io/parity_guard_tests.rs`, `crates/ui-egui/tests/ui_shell_suite/ui_parity_ux.rs`, `apps/curvebook/src/live_control/tests.rs`).

**Intentional allowances (approved 2026-12-29):** Desktop `Analyze...` keeps sheet-adaptive defaults on matched Column / Grouped / 3-way tables while explicit Engine shorthands stay literal (strictly tracked in `PINNED_DIVERGENCES`); Group II legacy/compat tolerances remain intentionally accepted (`project.exportPrism` / MCP `.prism` `experimental`, `thumbnail --size` clamp, `mcp --control-token-file` without port, and pinned graph tolerances `G3c`/`G4c`/`G5b`/`G6b`/`G14`).

**Status (2027-01-02):** Downgraded to `partial` — pre-`v0.5.0` guard does not yet cover code added after `v0.5.0`.

## honest-methods

For every analysis and option, the method, correction and number of comparisons in the methods text match the result sheet.

| Known bugs | Prove on |
|---|---|
| `CB-1855` unadjusted *P* values labelled adjusted | `2b4a344b1` |
| `CB-2030` ignored formula reported as used · `CB-2034` wrong test explained · `CB-2035` effect sizes left out | `bb86c83f5` |

**Guard:** `check_methods_report_honesty` and `check_result_sheet_label_honesty` in `crates/testkit/src/metamorphic/runner.rs` (`methods_honesty/*`), driven by the exhaustive generated suites in `crates/engine/tests/core_suite/methods_report/honest_groups/` and `crates/engine/tests/core_suite/methods_report/honest_models/` ([run of 2026-12-29](runs/2026-12-29-honest-methods.md)). They cover all 33 `AnalysisKind` variants (compile-time exhaustive match), all 5 `ResultStatus` variants, PlainText/Markdown/LaTeX × Methods/FullReport scopes, result-sheet headers/footnotes/checklists/assumptions, and graph/CLD/nested/dispersion/diagnostic captions. Add any new analysis, option, fallback, or figure caption mode there.

**Status (2027-01-02):** Downgraded to `partial` — pre-`v0.5.0` guard does not yet cover code added after `v0.5.0`.

## visible-target

With split view, a second table or a results sheet open, paste, exclude, clear and a pending cell edit change only the table and cells shown as selected.

| Known bugs | Prove on |
|---|---|
| `CB-1819` paste at the wrong end · `CB-1877` paste into unselected cells · `CB-1963` paste over a hidden table | `2b4a344b1` |
| `CB-2088` F6 writes to the other table · `CB-2117` exclusion on a hidden table | `8d4a55a43` |

**Guard:** `crates/ui-egui/tests/human_wf_suite/visible_target_grid/`, `crates/ui-egui/tests/human_wf_suite/visible_target_split/`, and `apps/curvebook/tests/desktop_suite/visible_target_host.rs` ([run of 2026-12-29](runs/2026-12-29-visible-target.md)). Uses real human-path pointer/keyboard events (`EguiWfHarness`; see [pitfall 6](../pitfalls.md#6-treating-semantic-agent-harness-tests-as-proof-of-human-gui-parity)) and desktop-host native-menu/clipboard/modal/overlay/background-worker guards across single-table, multi-table, split-view (sheet-pair combinations and seeded state-machine fuzzing), X-column ranges, discontiguous selections, pending inline edits, MV formula bar, Info sheets, and Layout/Graph canvases. All 36 verified findings (including maintainer decisions F14a, F26b, F33b, and F35b) are fixed and guarded.

**Status (2027-01-02):** Downgraded to `partial` — pre-`v0.5.0` guard does not yet cover code added after `v0.5.0`.

## degenerate-data

Constant responses, empty groups, one distant X value and extreme scales give a correct answer, a blank or a clear error. They never give a significant result, a perfect fit or a zero error bar.

| Known bugs | Prove on |
|---|---|
| `CB-2110` significant effects for a constant response | `bb86c83f5` |
| `CB-2031` fit stops early · `CB-2109` impossible error bars · `CB-2112` *R*² of 1 for a constant response | `c77d6cf1f` |

**Guard:** `crates/engine/tests/core_suite/degenerate_data_guard/` (15 tests across 6 submodules, 0 strict expected failures, cross-referenced from `metamorphic_coherence.rs`; [run of 2026-12-29](runs/2026-12-29-degenerate-data.md)). Sweeps constant responses (exact and 1-ULP rounding), empty/singleton/all-excluded/zero-margin/rank-deficient inputs, one distant X value, extreme scales (`5e-324` through `1e308`), huge offsets (`1e12`–`1e17`), transform error propagation (GUM §5.1.2 `FirstOrderDeltaMethod`, `ReplicateEndpoints`, and `#55` partial-OOD `UpperLowerLimits`), chart SVG error bars, and methods reports through public `Session::execute` JSON commands. All 61 verified findings (including separated logistic GLM F15, paired multiple-row t-tests F5b, overdetermined noiseless nonlinear CIs, `SummaryPointError::SpreadOverflow`, and zero-variance Bartlett / Variance F-test sheets) are resolved and guarded.

**Status (2027-01-02):** Downgraded to `partial` — pre-`v0.5.0` guard does not yet cover code added after `v0.5.0`.

## fresh-recalc

After any edit to data, exclusions, info constants, hooks, transforms, specs, or linked external files, every live dependent result, graph, hook, and recalculation failure report matches a fresh recalculation from scratch. Frozen results stay untouched and readable with a stale indicator, clones never inherit frozen state, and refreshing an unchanged external link is a no-op.

| Known bugs | Prove on |
|---|---|
| `CB-1388` Monte Carlo reuses frozen snapshot · `CB-1390` clones inherit frozen flag · `CB-1391` archetype conversion wipes frozen snapshot · `CB-1392` `FrozenStale` blanks charts and hooks · `CB-1396` freezing a failed result hides the failure | `75b88be19` |
| `CB-1429` `.xlsx` link refresh shifts X/time into Y · `CB-1430` `headerRowCount="0"` refresh drops row 1 · `CB-1431` `row_match` refresh empties table · `CB-1436` `{{file:...}}` hooks unresolved · `CB-1440` one unreadable link aborts whole recalc | `a24226ba8` |
| `CB-1533` `header_rows: 0` refresh turns header into data · `CB-1535` locked linked file aborts sibling links · `CB-1556` deleting an analysis retargets Monte Carlo scalar · `CB-1673` row filter mutates derived formula column · `CB-1685` changing `selected_data_sets` keeps old variable · `CB-1739` stale *P*-value brackets stay without warning · `CB-1850` rename/info-constant edit omits failed dependents from reply | `2b4a344b1` |

**Guard:** `crates/engine/tests/core_suite/fresh_recalc/` (`mod.rs`, `dag_oracle.rs`, `frozen_and_clone.rs`, `links_and_hooks.rs`, `mutations_and_reports.rs`; 22 tests, 0.34s, 0 strict expected failures; [run of 2027-01-02](runs/2027-01-02-fresh-recalc.md)). Compares incremental recalculation — including `A -> B -> A` fingerprint-cache round-trips across all 8 archetypes, multi-hop transforms/analyses/graphs, Monte Carlo target deletion, explicit spec columns outside `selected_data_sets`, single-sheet `project.recalculate`, formula/predicate `InfoSheet` dependencies across frozen sheets, `FileConstant` hooks, frozen/clone/template invariants, external `.xlsx`/`.csv` link refresh (including unchanged-link no-op) & failure isolation, stale *P*-value bracket warnings, and dependent failure reporting — against fresh from-scratch recomputation. All 14 verified findings (`F1`–`F14`) are fixed and guarded.

## undo-and-rollback

For every mutating command, undoing restores the exact prior document (including embedded image assets and downstream graph point formatting), selection, and dirty state, and redo replays the exact change. Failed operations and atomic batches leave the document untouched, read-only commands never mutate state, and frozen data or result sheets refuse mutating edits.

| Known bugs | Prove on |
|---|---|
| `CB-1460` deleting a nudged layout panel restores it · `CB-1461` deleting a nudged annotation shifts the next one · `CB-1464` Undo after nudge undoes prior edit · `CB-1467` held-key nudge splits undo steps · `CB-1475` mutating commands misclassified read-only | `a24226ba8` |
| `CB-1512` keyboard Undo/Redo ignores pending nudge · `CB-1645` `SingleCellDelta` undo loses graph point formatting · `CB-1663` lost live batch misreports `rolled_back: true` · `CB-1826` Undo leaves stale selection · `CB-1839` / `CB-1882` failed Cut clears cells or splits undo · `CB-1846` Z-order Undo jumps selection | `2b4a344b1` |

**Guard:** `crates/engine/tests/core_suite/undo_rollback_guard.rs` (7 tests, 0.19s), `crates/ui-egui/tests/ui_shell_suite/undo_rollback_ui_guard.rs` (10 tests, 0.07s), `crates/mcp/tests/mcp_suite/undo_rollback_mcp_guard.rs` (1 test, 0.00s), and `apps/curvebook/tests/desktop_suite/undo_rollback_desktop_guard.rs` (1 test, 0.00s; 19 guard tests total, 0 strict expected failures; [run of 2027-01-02](runs/2027-01-02-undo-and-rollback.md)), complementing `command_sweep_props.rs`, `session_invariant_fuzzer.rs`, and `buffered_studio_edits.rs`. Sweeps all 155/155 commands in `cmd::registry()` for exact `do -> undo -> redo` (`ProjectDocument`, embedded image assets, checkpoints, graph point formatting, selection, and `is_dirty()` state) and `Effects` truthfulness, `SingleCellDelta` downstream point formatting and selection restoration, atomic batch rollback and collapse, frozen `DataSheet`/`ResultSheet` refusal and upstream-edit isolation, UI canvas nudge + delete/undo/held-key/checkpoint-restore/example-load cancellation, UI read-only command classification, undo grid/Z-order selection invariants, X/Y Cut failure rollback, discontiguous Cut single-step undo, and MCP live atomic batch disconnect outcome reporting. All 14 verified findings (`F1`–`F14`) are fixed and guarded.

## honest-figures

Across all graph families, scales, manual limits, axis breaks, and multi-panel layouts, every plotted mark, bar baseline, whisker, curve, tick label, legend entry, and panel label faithfully reflects the underlying data and axis limits, keeps readable contrast and non-overlapping text, and emits a warning whenever data or rows are omitted.

| Known bugs | Prove on |
|---|---|
| `CB-1539` layouts drop inlay overlap bounds · `CB-1540` off-axis bars drawn as fake sliver · `CB-1541` lines bridge across off-axis groups · `CB-1710` duplicate rounded axis tick labels · `CB-1711` embedded tables silently drop rows · `CB-1712` histograms clamp overflow values flat at axis top · `CB-1716` cumulative histogram shifted half a bin · `CB-1717` legends merge distinct markers · `CB-1733` survival curves stop early at axis break · `CB-1734` bars start from wrong baseline · `CB-1743` error bars stop at break · `CB-1744` box whiskers drawn inside box · `CB-1746` shaded ranges vanish off-axis · `CB-1851` bubble plots drop log-unplottable points silently | `2b4a344b1` |
| `CB-2009` tall shared legend drops entries silently · `CB-2019` shared legend merges before expanding `{{info:...}}` · `CB-2020` layout panel letters ignore grid order · `CB-2022` monochrome column legend draws absent dashes | `ce0a6c415` |

**Guard:** `crates/engine/tests/core_suite/honest_figures/` (10 files, 42 tests, ~7s, no expected failures; [run of 2027-01-01](runs/2027-01-01-honest-figures.md)). Builds figures through public `Session::execute` commands and reads the finished scene. `axis_window` and `other_families` crop every graph family with narrow, broken and non-linear axes and compare each shape with the uncropped figure. `cut_data` and `incomplete_rows` require a warning whenever the axis or a blank cell hides data. `labels_and_legends`, `layouts` and `shapes_and_tables` check tick values, legends, panel letters, whiskers, violins and tables. `readability` reads all text for overlap, contrast, and running off the page. `estimation_panels` checks both panels of an estimation plot on their own. Known gaps: names of far more groups than a page can hold still overlap (reported by the check before export), and randomly generated combinations of settings.

## export-fidelity

Every figure, layout, table, or result exported to SVG, PDF, PNG, TIFF, EMF, `.docx`, `.pptx`, CSV, `.pzfx`, or `.prism` preserves the source's values, styling, text, footnotes, physical dimensions/DPI, and backend parity — or emits a warning naming what could not be represented — and every interchange export reopens intact.

| Known bugs | Prove on |
|---|---|
| `CB-1470` `--strict` rejects healthy figures on info notices · `CB-1471` SVG embedded fonts drop kerning/OpenType tables · `CB-1473` CLI `convert --strict` ignores `.pzfx`/`.prism` | `a24226ba8` |
| `CB-1757` exported large `.pzfx` fails to reopen | `ba7c061d6` (parent of the DOM-budget fix) |
| `CB-1688` `.docx` export drops result footnotes · `CB-1694` CSV/TSV/JSON export omits stale-result warning · `CB-1758` `.pzfx` notice omits dropped styling/constants · `CB-1761` `.prism` writes wrong X replicates/errors · `CB-1762` `.prism` rewrites elapsed units as hours · `CB-1770` excluded text reactivates across CSV round-trip · `CB-1771` `.docx` export rounds results to 4 sig figs · `CB-1779` `width_px` raster embeds wrong DPI · `CB-1780` inline `<font>` ignored in PDF/PNG silently · `CB-1781` EMF draws transparent strokes solid silently · `CB-1783` miter limit differs across SVG/PNG vs PDF/EMF | `2b4a344b1` |
| `CB-2023` SVG groups numbered per cell · `CB-2024` raster hairlines blurred · `CB-2026` hairlines vanish at low DPI · `CB-2027` exported SVG element IDs collide | `ce0a6c415` |

**Extend:** `crates/engine/tests/core_suite/export_parity_tests.rs`, `figure_and_data_export.rs`, and `crates/format/tests/format_suite/interop_and_export.rs`. Sweep all 24 graph families, multi-panel layouts, and rich result/data tables across every export backend, validating emitted bytes, metadata, warnings, `--strict`, and interchange reopen round-trips.

**Guard:** `crates/engine/tests/core_suite/figure_and_data_export/{fidelity,fidelity_families,fidelity_strokes}.rs` (24 tests, ~2.0s), `crates/format/tests/format_suite/interop_and_export.rs` (16-combination `.pzfx`/`.prism` interchange matrix across all 8 table archetypes), `apps/curvebook-cli/tests/cli_suite/cross_frontend_parity.rs` + `cmd_convert_tests.rs`, `crates/mcp/src/formats/export.rs` tests, `crates/ui-egui/src/egui_shell/app_modals/export_figure_tests.rs` + `control_io/parity_guard_tests.rs`, `crates/ui-os/src/os_integration/clipboard/bundle.rs`, and `crates/ui-state/src/print_job.rs` ([scoped run](runs/2027-01-01-export-fidelity.md), [full-scope continuation](runs/2027-01-02-export-fidelity.md)). Proves all 19/19 historical regressions (`CB-1470`..`CB-2027`, including `CB-1757` at `ba7c061d6`), sweeps all 24 graph families (25 canonical gallery fixtures) across SVG, PDF, PNG, TIFF, JPEG, EMF, `.docx`, and `.pptx`, enforces raster DPI/print-size parity and `CapToLimits` downscale disclosure across Engine/CLI/Batch/MCP/live-control/clipboard, SVG embedded OpenType shaping tables (`GPOS`/`GSUB`), `RasterLayer::clip` crop/scale transforms, post-crop/scale `LayoutSheet` preflight with `info` notice severity, per-page `/TrimBox`/`/BleedBox` on mixed-size multi-page print jobs, lossless grid-range clipboard TSV encoding, figure clipboard warning/DPI propagation, multi-tab single-tab CSV omission warnings, `.docx` failed/dirty result warnings, `.pptx` figure alt-text descriptions, delimited exclusion & header toggles, and `--strict` provenance handling. Automated print and clipboard suites pass across `curvebook-ui-os`, `curvebook-ui-state`, `curvebook-tools`, and `curvebook-ui-egui` (live OS pasteboard/printer-queue hardware delivery remains outside headless Linux CI).

## save-and-reopen

Anything CurveBook writes to `.curvebook`, `.curvebook.d`, or `.cbtemplate` reopens with identical data, links, analyses, and figures. Older schema versions migrate without altering behaviour, Save As preserves portable link resolution, post-commit disk errors never misreport retryability or dirty state, and edits discarded via "Don't Save" never reappear.

| Known bugs | Prove on |
|---|---|
| `CB-1408` v13→v14 migration turns default gutter sentinel into explicit override | `b35155057` |
| `CB-1441` Save As to distant folder keeps shadowing relative link · `CB-1444` v0.3.0 projects with progressive/CMYK JPEG fail to open | `a24226ba8` |
| `CB-1553` v0.2.0 projects with legacy axis/colour values refuse to open · `CB-1591` / `CB-1593` saved linked CSV (>10k cells) or large manifest (>4 MiB) fails to reopen · `CB-1592` large v0.3.0 checkpoint fails upgrade · `CB-1661` / `CB-1970` post-rename sync/recovery failure misreported as failed/retryable save · `CB-1662` relative save path wipes portable links · `CB-1964` discarded "Don't Save" edits reappear | `2b4a344b1` |
| `CB-2007` v13 migration silently enables raster layers on dense scatter plots | `ce0a6c415` |

**Guard (partial — `v0.5.0..HEAD` focus):** `crates/format/tests/format_suite/save_and_reopen_guard.rs` (9 tests, 0.34s) and `crates/engine/tests/core_suite/save_and_reopen_guard.rs` (5 tests, 0.02s), cross-referenced with `release_compat.rs`, `compat_project_upgrade.rs`, and `recovery_wal_regression.rs` ([run of 2027-01-02](runs/2027-01-02-save-and-reopen.md)). Covers `.curvebook`, `.curvebook.d/`, and `.cbtemplate` round-trip and cross-format parity across `v0.5.0..HEAD` schema v18/v19 fields (`DataSheet::study_design`, `FigureCaptionSpec`, `ResultSheet::{fit_precision_classes, fitted_curve_support, producer_revision, residual_definition}`, `FileConstantKind::{SaveDate, SheetName}`, `TemplateMetadata`, `ImportFilterSpec::excluded_sentinels`, direction/scope/survival specs), future-schema refusal on open and overwrite preflight, historical migrations (`CB-1408`, `CB-1444`, `CB-1553`, `CB-1591`, `CB-1592`, `CB-2007`), Save As / moved-folder portable link resolution (`CB-1441`, `CB-1662`, F5), `project.merge` / template caption & layout hygiene (F1–F4, F6–F7), and WAL replay. Marked `partial` because pre-`v0.5.0` desktop-host/platform fault-injection paths (`CB-1661`, `CB-1964`, `CB-1970`) remain covered only by unit tests in `apps/curvebook` and `crates/platform` rather than this guard.

## locale-fidelity

Under both dot-decimal and comma-decimal locales and across non-ASCII/RTL/combining-mark scripts, entering, pasting, replacing, converting, formatting, cursor-editing, and hovering numbers or text preserves exact values and grapheme clusters without 1,000× corruption or silent numeric-to-text drift.

| Known bugs | Prove on |
|---|---|
| `CB-1538` pasting dot-decimal block under comma locale shifts 1,000× · `CB-1564` Replace All corrupts decimal-comma numbers · `CB-1568` Plate Map text box round-trip corrupts comma decimals · `CB-1704` thousands commas read 1,000× too small · `CB-1792` word movement stalls on combining marks · `CB-1793` RTL measurement diverges from drawing · `CB-1800` Backspace splits flag/skin-tone emoji | `2b4a344b1` |
| `CB-1424` `table.setVariableRole` shifts `1.500` to `1.5` and drops `2,5` · `CB-1425` grid edit over text cell leaves typed numbers as text | `ce0a6c415` |

**Extend:** `crates/engine/tests/core_suite/data_ingestion_locale_matrix.rs`, `crates/text/tests/text_suite/rich_text_edit.rs`, and `crates/ui-egui/tests/ui_shell_suite/i18n_theme.rs`.

## design-principles

Surfaces, commands, schemas, and UI controls adhere to CurveBook's design principles (`DP1`–`DP7`, `I1`–`I9`, `SP1`–`SP8`, `VP1`–`VP8`, `AGENTS.md`, `pitfalls.md`): public commands reject inapplicable mode/target options, contradictory parameters, and unknown nested keys with typed `BadInput` without pushing no-op undo steps; persisted metadata (`study_design`, `caption`) survives table edits/conversions/deletes cleanly and exposes typed closed non-negative JSON schemas; and UI controls enforce frozen-sheet write guards, modal-state gating, `I4.1` single primary action per panel, `I5.9` disabled tooltips + `disabled_reason`, and locale-consistent numeric hints.

| Known bugs | Prove on |
|---|---|
| `v0.5.0..HEAD` deviations (`F1`–`F15`): `study_design` dropped on convert/replace/simulate and unpoisoned on `sheet.delete`; inapplicable export/CSV/caption/survival/randomize options silently ignored; `caption` rename index-space bug; untyped `FigureCaptionSpec`/opaque `setStudyDesign` schemas; frozen-sheet bypass in `mv_formula_confirm`; unregistered raw `small_button` and missing modal `disabled_reason` in `results_interpret`/`study_design_panel`; duplicate `Primary` button in MV studio; hardcoded dot hint in `confidence_control` | `aff264d12` |

**Guard (`partial` — scoped to `v0.5.0..HEAD`; pre-`v0.5.0` surfaces intentionally left out):** `crates/engine/tests/core_suite/design_principles_guard.rs` (7 tests, 0.01s) and `crates/ui-egui/tests/ui_shell_suite/design_principles_ui_guard.rs` (4 tests, 0.08s; [run of 2027-01-01](runs/2027-01-01-design-principles.md)). Known gaps left for maintainer decision or follow-up: pre-`v0.5.0` surfaces, CLI/MCP exposure of new `v0.5.0..HEAD` export flags, `catalog.tsv` localization of newly added `v0.5.0..HEAD` UI panels, and per-frame `compile_graph` caching in `caption_section.rs`.

## shipped-examples

Every shipped `.curvebook` archive in `examples/`, every built-in `EXAMPLE_PROJECTS` recipe in `crates/engine/src/examples.rs`, and every canonical reference figure in `crates/chart/examples/figure_gallery_parts/fixtures.rs` stays synchronized with `CURRENT_SCHEMA_VERSION` and adheres to CurveBook's statistical and visualisation philosophy (`SP1`–`SP8`, `VP1`–`VP8`): Welch's ANOVA + Games-Howell by default, numeric adjusted *P*-value brackets without undisclosed subsets or stars-only labels, individual points + summary crossbar + labelled 95% CI instead of summary bars on continuous data, SuperPlot/nested views for nested tables, log-scale inference/display for qPCR ratios, survival number-at-risk tables enabled, axis titles with units present, no point-to-point polylines under fitted regression curves, and zero deprecated `ChecklistStatus::Pass` items.

| Known bugs | Prove on |
|---|---|
| `examples/*.curvebook` (`EX-01`–`EX-13`, `EX-31`): stale `schema_version: 12` (head `19`), deprecated `ChecklistStatus::Pass`, `OrdinaryAnova` + `TukeyHsd` and unadjusted 6-pair ANOVA, `BarWithReplicates` + unnamed `SD` error bars, `SummaryStars` and undisclosed subset brackets, unexplained CLD, `PointToPoint` polyline under 4PL fit, disabled `identify_unstable_parameters`, `LogEC50` mislabelled as `EC50` without CIs, and periodic residuals triggering Runs Test `Warn` | `c555f698c` |
| `crates/engine/src/examples.rs` (`EX-14`–`EX-24`, `EX-33`): hardcoded pre-philosophy overrides (`col.bar_replicates`, `grouped.interleaved`, `BarWithReplicates`, `OrdinaryAnova` + `TukeyHsd`, `significant_only: true` + `stars` brackets, hidden legends without interval labels), `NestedTTest` plotted as `grouped.interleaved`, `QpcrTidyCalculated` running linear Welch's t-test on hardcoded `6.125` control-normalised fold changes with bars from `0`, unpaired note suggesting Paired t-test, and `ContingencyAndRoc` lacking pre-specified/exploratory cutpoint alignment | `c555f698c` |
| `crates/chart/examples/figure_gallery_parts/fixtures.rs` (`EX-26`, `EX-30`, `EX-32`): `06_survival` disabling `survival_number_at_risk`, stale bar/error gallery titles, and missing axis units | `c555f698c` |

**Guard:** `crates/engine/tests/core_suite/shipped_examples_guard.rs` and `crates/engine/src/examples_tests.rs`. Builds every `EXAMPLE_PROJECTS` entry in `CompleteProject` mode and loads every committed `examples/*.curvebook` archive to verify `schema_version == CURRENT_SCHEMA_VERSION`, zero `ChecklistStatus::Pass`, zero `OrdinaryAnova` overrides, zero `BracketLabelMode::SummaryStars` or undisclosed subset brackets, zero `BarWithReplicates` on continuous column/grouped/multivariate examples, proper nested plotting, `survival_number_at_risk: true` on Kaplan-Meier figures, no `PointToPoint` lines under regression overlays, log-scale qPCR analysis/display, and populated axis titles.
