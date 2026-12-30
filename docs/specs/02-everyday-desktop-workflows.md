# Everyday Desktop Workflows — Capability Specification

> **Status:** Adopted capability specification (clean-room).
> **Companion index:** [`README.md`](README.md) · **Other specs:** [`01-scientific-correctness-and-reporting.md`](01-scientific-correctness-and-reporting.md), [`03-scientific-figure-essentials.md`](03-scientific-figure-essentials.md), [`04-1x-compatibility-and-extensibility.md`](04-1x-compatibility-and-extensibility.md), [`boundaries-and-non-goals.md`](boundaries-and-non-goals.md).
> **Normative keywords:** **MUST**, **MUST NOT**, **REQUIRED**, **SHOULD**, **SHOULD NOT**, and **MAY** are interpreted as in RFC 2119 / RFC 8174.

This document specifies the **73 committed capabilities** (`14` Before 1.0 / `Pre-1.0`, `59` After 1.0 / `1.x`) that make day-to-day bench analysis, table preparation, transforms, formulas, project organization, desktop ergonomics, and headless batch extraction fast, transparent, and slip-resistant in CurveBook. A fresh contributor or agent session MUST be able to design, implement, and verify every requirement below directly from this specification and CurveBook's governing architecture docs without consulting any external source.

---

## 1. Overview & Everyday Scientist Workflow Rationale

Experimental scientists spend most of their time shuttling between raw instrument exports, table cleanup, derived columns, routine hypothesis tests or curve fits, iterative graph edits, and multi-plate batch summaries (`docs/design-philosophy.md` §1.1). Even when the underlying statistical engine is mathematically sound, small workflow snags—fixed-width grid columns, hidden file extensions, silent overwrites of entered data, missing dialog controls for engine-supported options, or repetitive per-series formatting—erode trust and waste bench time.

Following [`README.md`](README.md)'s binary **`Before 1.0` (`Pre-1.0`) vs. `After 1.0` (`1.x`)** release policy, this specification classifies every committed capability strictly by whether it is a `1.0` release blocker or freeze-critical foundation required before the `1.0` stability freeze (`R14.9`), or ships additively after `1.0`, without calendar dates, durations, or velocity estimates.

This specification directly advances three of CurveBook's five competitive pillars:

- **Pillar 2 — Effortless everyday analysis:** Shorten the Gulfs of Execution and Evaluation (`docs/design-philosophy.md` §1.2) across table editing, import preview, formula entry, analysis setup, and graph curation so common tasks finish in fewer steps without hiding consequential statistical assumptions.
- **Pillar 4 — Reproducibility:** Keep every data edit, sentinel exclusion, normalization anchor, seed draw, checkpoint copy, and multi-file batch aggregation recorded, deterministic on recalculate, and traceable back to source sheets (`SP5.1`, `SP8.1`, `SP8.7`).
- **Pillar 5 — Interoperability & ownership:** Give scientists clean, full-precision CSV/TSV/JSON import and export controls, non-destructive `Save a Copy` and `Save Selected Families` archiving, and scriptable headless CLI extraction without proprietary lock-in (`SP1.6`, `DP6`).

### 1.1 Exact Committed Scope (`73` Capabilities)

| Phase | Release Label | Enumerated IDs | Breakdown by Decision Class | Total |
|---|---|---|---|---:|
| **Phase A** | **Before 1.0 (`Pre-1.0`)** (`1.0` release blockers & freeze-critical foundations before `v1.0.0-rc.1` / `R14.9`: `9` Blockers · `5` Foundations) | `EW-A01`–`EW-A14` | `14` Core | **14** |
| **Phase B** | **After 1.0 (`1.x`)** (committed post-`1.0` additive releases) | `EW-B01`–`EW-B59` | `48` Core · `6` Advanced · `3` Headless · `2` Consolidate | **59** |
| **Total** | **Committed in this specification** | `73` items | `62` Core · `6` Advanced · `3` Headless · `2` Consolidate | **73** |

### 1.2 Coordination & Cross-Spec Dependencies

To keep every requirement single-sourced and avoid contradictory contracts across specifications:

- **Statistical methods, PCA/clustering algorithms, prospective power essentials, ECDF/AUC, and numerical reporting** belong to [`01-scientific-correctness-and-reporting.md`](01-scientific-correctness-and-reporting.md); this specification covers only the everyday desktop workflow controls, dialog parity (`R34.6`/`R34.7`), and non-destructive simulation re-seeding assigned here.
- **Figure design language, plot encodings, publication styling, and page layouts** belong to [`03-scientific-figure-essentials.md`](03-scientific-figure-essentials.md); this specification covers direct everyday graph editing ergonomics (dataset add/replace/reorder, canvas context menus, multi-line titles, heatmap hover tooltips, tidy two-factor auto-graphs, and multi-table series plotting).
- **Pure-Rust `.xlsx` export, external-file change notifications with explicit refresh, and broader `1.x` format/plugin extensibility** belong to [`04-1x-compatibility-and-extensibility.md`](04-1x-compatibility-and-extensibility.md).
- **Explicit non-goals and demand-gated backlog** live in [`boundaries-and-non-goals.md`](boundaries-and-non-goals.md).

**Cross-Spec Dependencies (single-sourced ownership):**

- **Bulk dataset formatting (`Select Datasets…`) & whole-graph point-override reset:** Canonically owned by [`03-scientific-figure-essentials.md`](03-scientific-figure-essentials.md) (`FIG-A10`, `Before 1.0`); graph canvas context menus in `EW-B54` delegate directly to that command.
- **Two-way ANOVA from pre-summarized `Mean`/`SD`/`SEM`/`n` tables:** Canonically owned by [`01-scientific-correctness-and-reporting.md`](01-scientific-correctness-and-reporting.md) (`SC-B3.4`, `After 1.0`).
- **Uniform subtraction & survival reference-cohort / HR direction (`EW-A09`):** Canonically owned in this specification (`Before 1.0`); [`01-scientific-correctness-and-reporting.md`](01-scientific-correctness-and-reporting.md) and [`boundaries-and-non-goals.md`](boundaries-and-non-goals.md) reference `EW-A09` as the explicit reference-cohort / contrast-direction control that eliminates redundant `1/HR` side-by-side columns.
- **Unified confidence-level validation (`[0.01, 99.99]`):** Shared validation helper coordinated between `EW-A14` (this spec, `Before 1.0`) and [`01-scientific-correctness-and-reporting.md`](01-scientific-correctness-and-reporting.md) (`SC-B2.12` and `SC-B2.13` for additional intervals in 1.x).
- **`"Create a new graph of the results"` in Transform dialogs (`EW-B03`):** Canonically owned in this specification (`After 1.0` / `1.x`); [`03-scientific-figure-essentials.md`](03-scientific-figure-essentials.md) cross-links here.
- **In-window multi-project document tabs & tab-strip lifecycle (`Close Project` / tab switching):** `crates/ui-egui` does not ship an in-window multi-project tab strip today, and multi-project in-window document tabs are parked post-`1.0` in [`boundaries-and-non-goals.md`](boundaries-and-non-goals.md) (`Demand-gated`).

---

## 2. Philosophy Positions, Defaults & Explicit Boundaries

Every capability in this specification MUST obey CurveBook's adopted philosophy and hard invariants:

### 2.1 UX & Complexity Invariants (`DP1`–`DP7`, `DP2.5` / `U13`)

1. **Grow capability without growing complexity (`DP2.5` / `U13`):** Every control added by this specification MUST answer the `U13` complexity review (`docs/interface-design.md` §11.4). Routine work MUST NOT acquire extra clicks, extra mandatory dialogs, or denser permanent toolbar chrome for users who do not invoke specialist features. Progressive disclosure (`DP2.4`) is NOT a blank check for feature sprawl—hidden controls still require clear scent, non-default indicators on collapsed sections, and independent justification.
2. **Consistent by task, stable in location (`DP1`, `DP2.1`, `DP2.2`):** Shared concepts MUST reuse one shared widget and mental model across dialogs—one decimal confidence-level input, one subtraction-direction selector, one variable-role badge, one searchable variable picker, and one preselected-pair chip selector. Menu order and toolbar landmarks MUST remain stable across sheet switches.
3. **Direct manipulation paired with symbolic precision (`docs/design-philosophy.md` §1.2, `DP4.1`, `DP4.4`):** Column dragging, canvas title editing, and object right-click menus MUST respond immediately with 1:1 feedback, stay interruptible, and pair with exact keyboard/Inspector inputs. Destructive overwrites (such as replacing entered cells with a formula) MUST warn explicitly before mutating data while routine reversible edits rely on clean, command-labelled Undo (`DP4.4`).
4. **Search in the scientist's words (`DP2.3`, `DP5`):** Variable lists, formula pickers, equation catalogs, and project-wide search MUST support live text filtering with plain-language descriptions and canonical identifiers, pairing unfamiliar specialist parameters with concise in-place explanations.
5. **Usable accessibility (`DP7`, `I9.1`–`I9.6`):** Every new grid handle, badge, autocomplete list, context menu, schematic preview, and modal control MUST expose complete AccessKit names, roles, states, keyboard traversal, and `Live::Polite` status updates, and MUST pass `ui_inspect` + `ui_screenshot` verification.

### 2.2 Data Integrity, Statistical Rigor & Safety Invariants (`R36.8`, `SP*`, `AGENTS.md` §1)

1. **Non-coercion of entered and imported data (`R36.8`):** `Text` and `Categorical` columns MUST NEVER silently coerce entered, pasted, or imported strings (such as `"Na"`, `"NA"`, `"1e2"`, or `"*tag"`) into numbers, missing cells, or exclusions unless the user explicitly configures sentinel mapping in Import/Paste Preview.
2. **Full stored and exported precision (`SP1.6`):** Display formatting (decimal places, scientific/exponential notation) MUST be strictly presentation-only. Stored cell values, raw clipboard copies, and CSV/TSV/JSON exports MUST preserve full IEEE-754 precision.
3. **No silent data mutation or post-hoc auto-switching (`SP3.2`, `SP5.1`, `SP5.2`):** Missing values and user-excluded values MUST stay distinct and reported with exact counts. Pre-specified analysis choices (such as ROC abnormal direction) MUST NEVER auto-flip based on observed data. Normalization to a column's own mean MUST record explicit divisor and variance-caveat provenance (`SPA18`).
4. **Deterministic recomputation vs. explicit re-seeding (`SP8.1`, `SP8.7`):** `Recalculate All` (`project.recalculate`) MUST remain strictly deterministic using stored seeds. Fresh randomness in simulations occurs ONLY when the user invokes the explicit `Re-simulate with New Seed` action, which records the newly drawn JS-safe seed (`1..=2^53−1`).
5. **Zero egress, zero telemetry, atomic persistence (`AGENTS.md` §1, `docs/file-formats.md`):** No capability in this specification may introduce network calls, telemetry, or non-atomic file writes. Every project copy, subset archive, preference update, and exported file MUST write via `curvebook-platform` temp-file + flush/sync + atomic rename (`write_atomic`) and MUST refuse to overwrite files created by a newer schema version.

### 2.3 Explicit Product-Identity Boundaries

CurveBook is an **experimental dataset & analysis pipeline**, NOT:

- **Not a general-purpose spreadsheet:** Keep typed experimental table archetypes, derived calculated-variable columns, declarative transforms, row filtering, normalization, caret-to-error formula editing, and searchable column references. Explicitly **reject** arbitrary A1 cell-by-cell spreadsheet formula sprawl, volatile cross-sheet cell references, or macro-enabled workbooks (`boundaries-and-non-goals.md`).
- **Not a general-purpose Monte Carlo studio:** Keep bounded, deterministic experimental simulation tables and explicit `Re-simulate with New Seed` controls for teaching, validation, and assay stress-testing; reject sprawling stochastic-IDE tooling or unseeded nondeterministic recalculation.
- **Not an invisible preference maze:** Keep genuine desktop ergonomics preferences (appearance polarity, window geometry, default export folder, reopen-at-launch) in `preferences.json`. Explicitly **reject** invisible per-analysis global defaults that silently alter statistical methods across projects; repeatable lab protocols belong in explicit `.cbtemplate` templates and `Clone Pipeline` workflows (`SP4.3`, `DP6`).

---

## 3. Phase A — Before 1.0 (`Pre-1.0`): Release Blockers & Freeze-Critical Foundations (`14` Capabilities)

Phase A is restricted to true `1.0` **Release Blockers** (`9`: data-loss prevention, import/export integrity, schema/default freeze contracts on saved analyses, and `R34.7` core statistical input parity) and **Freeze-Critical Foundations** (`5`: shared cross-dialog widgets, formula variable-reference contract, row-title interpolation identity, and CSV header-row contract) required before the `v1.0.0-rc.1` stability freeze (`R14.9`). See the [R39 queue](../ROADMAP.md#scientific-and-desktop-foundations-r39) for delivery. Purely additive desktop convenience polish (drag-resizing/auto-fitting column widths, caret-to-error jumping, variable-list search, `Save a Copy`, narrowed `.txt`/`.dat`/`.prn` import copy polish, and additive CLI subset-export flags) lives in Phase B (`After 1.0` / `1.x`). Every `Before 1.0` (`Pre-1.0`) requirement that affects persisted documents MUST settle its schema representation before schema freeze.

#### Delivery inventory for R14.9

| ID | Capability | Class | Delivery Role | Current State | Delivery item |
|---|---|---|---|---|---|
| `EW-A01` | Carry Row Titles through to interpolated unknown results | `Core` | `Foundation` | `missing` | [R39.5](../ROADMAP.md#r395-carry-identifiers-into-interpolation) |
| `EW-A02` | Import Preview: confirm headers, detected variable types, and flagged parse errors | `Core` | `Blocker` | `partial` | [R39.1](../ROADMAP.md#r391-preview-import-before-committing-cells) |
| `EW-A03` | Explicit missing-value and excluded-value sentinel token mapping across Paste and File Import | `Core` | `Blocker` | `partial` | [R39.2](../ROADMAP.md#r392-distinguish-missing-and-excluded-input) |
| `EW-A04` | CSV/TSV Export: explicit excluded-value representation | `Core` | `Blocker` | `missing` | [R39.3](../ROADMAP.md#r393-round-trip-delimited-exports) |
| `EW-A05` | CSV/TSV Export: toggle to include or omit column header titles | `Core` | `Foundation` | `missing` | [R39.3](../ROADMAP.md#r393-round-trip-delimited-exports) |
| `EW-A06` | Warn explicitly before a derived-column formula overwrites manually entered data | `Core` | `Blocker` | `missing` | [R39.4](../ROADMAP.md#r394-protect-manual-data-during-formula-edits) |
| `EW-A07` | Formula editor: searchable variable and function lists with column references | `Core` | `Foundation` | `partial` | [R39.4](../ROADMAP.md#r394-protect-manual-data-during-formula-edits) |
| `EW-A08` | ANOVA: editable two-way column factor name in desktop setup | `Core` | `Foundation` | `partial` | [R39.14](../ROADMAP.md#r3914-report-factorial-cells-and-contrasts) |
| `EW-A09` | Uniform subtraction-direction & survival reference-cohort control for group differences and hazard ratios | `Core` | `Blocker` | `partial` | [R39.7](../ROADMAP.md#r397-make-direction-and-reference-explicit) |
| `EW-A10` | Editable null proportion ($p_0$) in desktop one-sample exact binomial test dialog | `Core` | `Blocker` | `partial` | [R39.11](../ROADMAP.md#r3911-validate-categorical-hypotheses) |
| `EW-A11` | Paired tests designated by a Subject ID variable on tidy / Multiple Variables tables | `Core` | `Blocker` | `missing` | [R39.8](../ROADMAP.md#r398-bind-pairs-to-subjects) |
| `EW-A12` | Goodness of fit: enter expected values as counts or percentages in desktop dialog | `Core` | `Blocker` | `partial` | [R39.11](../ROADMAP.md#r3911-validate-categorical-hypotheses) |
| `EW-A13` | ROC curve setup: pre-specified abnormal test direction | `Core` | `Blocker` | `missing` | [R39.13](../ROADMAP.md#r3913-separate-apparent-and-external-roc-evidence) |
| `EW-A14` | Shared decimal confidence-level input across statistics and curve-fitting dialogs | `Core` | `Foundation` | `partial` | [R39.6](../ROADMAP.md#r396-share-confidence-level-entry) |

### A1. Interpolation Identity, Import Preview & Export Essentials (`5` Core)

#### `EW-A01` — Carry Row Titles through to interpolated unknown results `[Core]` · `Foundation` · `missing` · [R39.5](../ROADMAP.md#r395-carry-identifiers-into-interpolation)
- **Requirement:** Whenever standard-curve interpolation (nonlinear regression, simple linear regression, or spline/LOWESS interpolation) produces interpolated unknown rows, the resulting `ResultSheet` tab MUST preserve the source table's `Row Title` for each interpolated row in a dedicated leading **Sample / Row Title** column (or populated row-label column) whenever the source sheet has non-empty row titles.
- **Fallback behavior:** Rows whose source `Row Title` is empty MUST fall back cleanly to the deterministic existing label (data-set title + input value or 1-based row index) without emitting blank ambiguous labels.
- **Reactive updates:** Editing a source row title MUST mark the dependent interpolation result stale and update the carried label upon recalculation (`DP6`).

#### `EW-A02` — Import Preview: confirm headers, detected variable types, and flagged parse errors `[Core]` · `Blocker` · `partial` · [R39.1](../ROADMAP.md#r391-preview-import-before-committing-cells)
- **Requirement:** For file import, Paste Special or a paste requiring interpretation, `import_preview.rs` / `import_wizard/` (which currently previews column headers) MUST display a live column header strip showing, for every detected column:
  1. Confirmed header name (editable or toggleable "First row contains column titles"),
  2. **Detected variable type badge** (`Continuous`, `Categorical`, or `Label`) computed by the same deterministic type-inference rule used on commit, with an inline per-column override selector (`DP4.3`, `DP4.4`), and
  3. **Inline parse-warning / error markers** identifying cells that fail numeric parsing, conflict with the selected decimal/thousands separator, or match a sentinel token (`EW-A03`).
- **Ordinary paste.** Use the same parser for unambiguous values in compatible cells. Keep this path immediate and undoable. Surface ambiguity, conversion, loss and overwrite risk before applying affected edits.
- **Non-coercion (`R36.8`):** If a user overrides a column to `Categorical` or `Label` in Preview, every cell MUST import verbatim as `CellValue::Text` without numeric coercion. Conversely, previewed parse issues MUST summarize counts clearly (e.g., `"3 non-numeric cells in column Concentration"`), never silently dropping values.

#### `EW-A03` — Explicit missing-value and excluded-value sentinel token mapping across Paste and File Import `[Core]` · `Blocker` · `partial` · [R39.2](../ROADMAP.md#r392-distinguish-missing-and-excluded-input)
- **Requirement:** Extend the existing `missing_sentinels` support (`ImportFilterSpec::missing_sentinels` and `import_wizard/`) so both the **Paste Special** dialog and the **Import Data** (file) dialog—for live links and one-off imports alike—expose two explicit, separate sentinel-token fields:
  - **Treat as Missing:** comma/semicolon-separated case-sensitive (with optional case-insensitive toggle) exact cell tokens (e.g. `NA, N/A, -999`) converted to `CellValue::Empty`.
  - **Treat as Excluded:** exact tokens or sentinel patterns converted to cells with `excluded = true` (retaining numeric value when prefixed/suffixed with `*`, or preserving the token text/numeric payload with an automatic exclusion reason such as `"Excluded on import (sentinel match)"` per `SP5.1`/`SP5.2`).
- **Detection limits.** Preserve literal `<LOD` and `< 2 ng/mL` without silently treating them as empty, excluded or zero. Show any conflicting user mapping before commit. Retain the original token through paste, import and refresh. Until R38.28 supports typed bounds, preserve text or explain why the destination cannot hold it. Later distinguish an unspecified limit from a numerical bound and keep exclusion independent.

- **Conflict & provenance rules:** If the same token appears in both lists, the dialog MUST display an inline validation error and block commit until resolved. Both lists MUST map onto typed fields in `ImportFilterSpec` (`missing_sentinels` and `excluded_sentinels`), persist cleanly in `ImportWizardSavedPreset` and live `LinkedDataRegion` refresh specs, and record sentinel counts in the import provenance report and paired `InfoSheet` audit note.

#### `EW-A04` — CSV/TSV Export: explicit excluded-value representation `[Core]` · `Blocker` · `missing` · [R39.3](../ROADMAP.md#r393-round-trip-delimited-exports)
- **Requirement:** `table.exportCsv` and the desktop CSV/TSV export dialog MUST expose an explicit `excluded_mode` option with three typed variants:
  1. `Marked` *(default, backwards-compatible)* — numeric values emitted with trailing `*` (`45.6*`) and text values with the exclusion tag;
  2. `Blank` — excluded cells emitted as empty delimited fields (clean downstream R/Python import without marker strings);
  3. `PlainValue` — excluded cells emitted as their raw full-precision underlying number or text without markers.
- **Provenance (`SP5.1`, `SP5.2`):** When `Blank` or `PlainValue` is selected and the exported sheet contains at least one excluded cell, the desktop export dialog MUST show a brief non-blocking notice stating how many excluded cells are affected and that exclusion flags are not embedded in the plain CSV fields, and the structured `CommandOutcome` / `ExportReport` MUST report `excluded_cells_count` and `excluded_mode`.
- **Precision (`SP1.6`):** All exported numeric cells MUST serialize at full IEEE-754 round-trip precision regardless of grid display-decimal settings.

#### `EW-A05` — CSV/TSV Export: toggle to include or omit column header titles `[Core]` · `Foundation` · `missing` · [R39.3](../ROADMAP.md#r393-round-trip-delimited-exports)
- **Requirement:** `table.exportCsv` and the desktop CSV/TSV export dialog MUST expose `include_column_titles: bool` (default `true`). When `false`, the exporter MUST omit column header rows (and subcolumn title rows) and emit only data rows, preserving row-title omission/inclusion semantics cleanly so headless pipelines and instrument utilities receive pure numeric matrices when requested.

### A2. Formula & Equation Editor Safety & Variable References (`2` Core)

#### `EW-A06` — Warn explicitly before a derived-column formula overwrites manually entered data `[Core]` · `Blocker` · `missing` · [R39.4](../ROADMAP.md#r394-protect-manual-data-during-formula-edits)
- **Requirement:** Before applying a calculated-variable formula (`table.setCalculatedVariable`) to a `MultipleVariables` column whose current source is `VariableSource::Entered` and which contains one or more non-empty cells (`CellValue::Number` or `CellValue::Text`, whether excluded or active), the desktop UI MUST present a concise, high-clarity confirmation dialog naming the column title and count of non-empty cells (`DP4.4`, `SP5.1`).
- **Actions:** The prompt MUST offer three explicit choices: **Create New Calculated Column** (safe default / recommended alternative), **Overwrite Column** (converting to `VariableSource::Calculated` in a single undoable transaction so `Ctrl+Z` restores all original entered cells and exclusion notes), and **Cancel**.
- **Low-friction boundary:** Applying a formula to an already-`Calculated` column or an all-empty `Entered` column MUST proceed immediately without prompting (`DP2.5`). Headless `table.setCalculatedVariable` MUST accept an explicit `overwrite_entered: bool` parameter (defaulting to `false` when non-empty entered cells exist, returning a typed `EngineError` with actionable message unless `overwrite_entered: true` is passed).

#### `EW-A07` — Formula editor: searchable variable and function lists with column references `[Core]` · `Foundation` · `partial` · [R39.4](../ROADMAP.md#r394-protect-manual-data-during-formula-edits)
- **Requirement:** Extend the calculated-variable formula editor (`mv_formula.rs`, which already filters the Function list via `fn_filter`) so it provides live text search over **both** the Variable list and the Function list (`DP2.3`, unifying both onto `curvebook-ui-nav::search_match`).
- **Column references & insertion:** Each row in the Variable list MUST display:
  1. Compact column reference tag (e.g. `Col A` / `Col 3`),
  2. Column title, and
  3. Variable role badge (`Continuous`, `Categorical`, `Label`, `Calculated`).
- **Caret insertion:** Clicking or pressing `Enter` on a searched variable or function MUST insert its canonical formula token (`[Title]` when escaping is needed, bare identifier otherwise; function name with `(`) at the current caret position without discarding existing formula text.

### A3. Everyday Analysis Configuration & Dialog Completions (`7` Core)

#### `EW-A08` — ANOVA: editable two-way column factor name in desktop setup `[Core]` · `Foundation` · `partial` · [R39.14](../ROADMAP.md#r3914-report-factorial-cells-and-contrasts)
- **Current state (`partial`):** `GroupedTable::column_factor_title`, `table.setTitles`, `crates/stats-anova`, and the Welcome Hub already wire `column_factor_title`, while desktop two-way/factorial ANOVA setup (`stats_modals/factorial_*.rs`, specifically `stats_modals/factorial_mv.rs`) currently exposes neither Row Factor Name nor Column Factor Name inputs, and `stats_modals/factorial_question.rs` / `stats_modals/factorial_three_way.rs` hardcode generic Column Factor labels.
- **Requirement:** The desktop two-way ANOVA setup dialog (`stats_modals/factorial_*.rs`) MUST expose editable **Row Factor Name** and **Column Factor Name** inputs synchronized with `table.setTitles` (`row_factor_title`, `column_factor_title`) and render `grouped.column_factor_title` across `factorial_question.rs` and `factorial_three_way.rs` so two-way factor naming matches three-way ANOVA parity (`R39.14`/`R14.9`, `DP1`).
- **Propagation:** Updates MUST flow through `Session::execute` into both result-table factor headers and generated methods-report prose (`SP8.1`).

#### `EW-A09` — Uniform subtraction-direction & survival reference-cohort control for group differences and hazard ratios `[Core]` · `Blocker` · `partial` · [R39.7](../ROADMAP.md#r397-make-direction-and-reference-explicit)
- **Current state (`partial`):** `FactorialAnovaSpec::swap_direction` (`crates/doc/src/analysis/biostats_anova.rs:353`) is already wired end-to-end in `crates/stats-anova`, `crates/engine`, and `crates/methods-report`; $\ge 3$-cohort Kaplan–Meier `ControlVsAll` already orients pairwise HRs against `multiplicity.control_column` (`crates/stats-survival/src/survival/sheet/km_sheet.rs:981-988`), and `CoxProportionalHazards::reference_levels` already exists in doc/engine. However, `TwoGroupSpec`, `NestedAnalysisSpec`, `MultipleRowTestsSpec`, and `OneWayAnovaSpec` lack a subtraction-direction field, **2-cohort Kaplan–Meier reference-cohort / hazard-ratio direction is missing** (`km_sheet.rs:786-800` hardcodes `hazard(positions[0]) / hazard(positions[1])` with no selector on `SurvivalAnalysisSpec::KaplanMeier`), and `crates/ui-egui` currently renders zero desktop UI toggles across two-group, nested, row-*t*, one-way, factorial, and 2-cohort KM.
- **Requirement:** CurveBook MUST provide one shared **Difference / Reference Direction** control displaying concrete group or cohort names (e.g., `B − A (Treatment − Control)` vs `A − B (Control − Treatment)`, and for survival `Treatment vs. Control (Reference: Control)` vs `Control vs. Treatment (Reference: Treatment)`) uniformly across:
  - Unpaired and Welch *t*-tests (`TwoGroupSpec`),
  - Paired and ratio-paired *t*-tests (and Wilcoxon paired difference sign; `TwoGroupSpec`),
  - Nested *t*-tests (`NestedAnalysisSpec`),
  - Row / Multiple *t*-tests (`MultipleRowTestsSpec`),
  - Two-group / control-referenced one-way and factorial ANOVA contrasts (`OneWayAnovaSpec`, `FactorialAnovaSpec::swap_direction`), and
  - **2-cohort Kaplan–Meier survival comparisons** (`SurvivalAnalysisSpec::KaplanMeier` reference-cohort / hazard-ratio direction selector, unifying with $\ge 3$-cohort `ControlVsAll` and `CoxProportionalHazards::reference_levels`),
  working identically on `Column`, `Grouped`, `Nested`, `Survival`, and `MultipleVariables` tables (`SP1.4`, `DP1`, `DP2.5`).
- **2-cohort KM HR direction & canonical reversed-HR control:** Choosing the reference cohort on a 2-cohort Kaplan–Meier analysis MUST orient the Mantel–Haenszel and log-rank hazard ratios as $\text{HR} = \text{hazard}(\text{Target}) / \text{hazard}(\text{Reference})$, invert the reported HR and its CI endpoints cleanly when the reference cohort is swapped ($[\text{CI}_{\text{lo}}, \text{CI}_{\text{hi}}] \mapsto [1/\text{CI}_{\text{hi}}, 1/\text{CI}_{\text{lo}}]$), keep two-sided log-rank / Gehan–Breslow–Wilcoxon *P* values unchanged, and state the exact HR orientation (`"HR (Treatment / Control), reference = Control"`) prominently in the result sheet and methods report (`SP1.4`, `SP8.1`). This serves as the canonical reversed-HR control referenced by [`01-scientific-correctness-and-reporting.md`](01-scientific-correctness-and-reporting.md) and [`boundaries-and-non-goals.md`](boundaries-and-non-goals.md).
- **Group-difference semantics & persistence:** Choosing the opposite subtraction direction MUST negate the reported mean/median difference, reverse and negate its CI endpoints (or invert ratio and ratio-CI bounds for ratio tests), keep two-sided *P* values unchanged, flip one-sided tail interpretation consistently with the named direction, and state the exact contrast (`"Treatment − Control"`) prominently in the result sheet, estimation plot, and methods report (`SP1.4`, `SP8.1`). Legacy saved analyses without an explicit direction or reference-cohort field MUST default to their historical ordering (`SP4.3`).

#### `EW-A10` — Editable null proportion ($p_0$) in desktop one-sample exact binomial test dialog `[Core]` · `Blocker` · `partial` · [R39.11](../ROADMAP.md#r3911-validate-categorical-hypotheses)
- **Requirement:** The desktop one-sample proportion / exact binomial test dialog (`stats_modals/contingency.rs`) MUST expose an editable **Expected / Null Proportion ($p_0$)** numeric input (accepting either a proportion in `(0, 1)` or percentage in `(0, 100)%` with an explicit unit indicator, default `0.5` / `50%`) wired directly to the engine's existing `ContingencySpec::null_proportion` field (`R39.11`/`R14.9`).
- **Validation & reporting:** Values outside `(0, 1)` MUST be rejected with a clear inline error; the result sheet and methods report MUST state the tested $H_0: p = p_0$ explicitly (`SP8.1`).

#### `EW-A11` — Paired tests designated by a Subject ID variable on tidy / Multiple Variables tables `[Core]` · `Blocker` · `missing` · [R39.8](../ROADMAP.md#r398-bind-pairs-to-subjects)
- **Requirement:** When running paired two-group comparisons (paired *t*-test, ratio paired *t*-test, Wilcoxon matched-pairs signed-rank) on a `MultipleVariables` sheet, the desktop dialog and engine spec (`TwoGroupSpec::subject_variable`) MUST allow selecting:
  1. Response variable (`Continuous`),
  2. Grouping variable (`Categorical`, 2 selected levels), and
  3. **Subject / Block ID variable** (`Label` or `Categorical` or `Continuous` ID column) defining exact within-subject pairing (`SP3.1`, `DP2.5`).
- **Integrity & edge cases (`SP3.1`, `SP5.2`):**
  - Pairs MUST be matched strictly by identical trimmed non-empty Subject ID values across the two selected group levels, independent of row order.
  - Subjects present in only one group (or with an empty/excluded response in either group) MUST be dropped from paired differences with an explicit count reported (`"N paired subjects analysed; M incomplete subjects excluded from pairing"`).
  - If any `(Subject ID, Group)` combination contains duplicate active observations, the engine MUST return a typed `StatsError` explaining the duplicate subject-group entries rather than silently averaging or dropping rows (directing the user to aggregate replicates explicitly or use a nested/mixed model).

#### `EW-A12` — Goodness of fit: enter expected values as counts or percentages in desktop dialog `[Core]` · `Blocker` · `partial` · [R39.11](../ROADMAP.md#r3911-validate-categorical-hypotheses)
- **Current state (`partial`):** `ContingencySpec::expected_proportions` is already implemented in engine/stats and headless text-field bindings already exist (`crates/ui-egui/src/interaction/text_fields.rs:76,85` for `edit.contingency.expected_proportions` and `analyze.expected_proportions`), while `stats_modals/contingency.rs` currently renders zero desktop UI controls.
- **Requirement:** The desktop chi-square goodness-of-fit dialog (`stats_modals/contingency.rs`) MUST expose an editable **Expected Distribution** table matching each observed category row, with a mode selector:
  - **Equal proportions** (default $1/k$),
  - **Expected percentages / proportions** (must be strictly positive; auto-displayed sum check requiring sum $\approx 100\%$ or $1.0$ within clear tolerance with explicit normalization indicator), or
  - **Expected counts** (strictly positive; summed and converted to proportions with exact user-entered counts preserved in metadata/reporting).
- **Engine wiring:** Wire directly into the engine's existing `ContingencySpec::expected_proportions` field (`R39.11`/`R14.9`), rejecting zero/negative expected values with inline diagnostics.

#### `EW-A13` — ROC curve setup: pre-specified abnormal test direction `[Core]` · `Blocker` · `missing` · [R39.13](../ROADMAP.md#r3913-separate-apparent-and-external-roc-evidence)
- **Requirement:** The ROC curve analysis spec (`RocSpec`) and desktop setup dialog (`stats_modals/nested_row_t.rs`) MUST expose an explicit pre-specified direction choice:
  - **Higher values indicate positive / abnormal** *(default)*, or
  - **Lower values indicate positive / abnormal**.
- **Anti-p-hacking invariant (`SP3.2`, `SP5.1`, `SP10.4`):** CurveBook MUST NEVER auto-flip direction based on observed AUC `< 0.5`. If observed AUC `< 0.5` under the user's pre-specified direction, CurveBook MUST report the exact observed AUC and its CI faithfully and MAY display one non-blocking diagnostic note stating that lower values tended to occur in the positive group under the chosen direction, without altering the result or automatically re-running.

#### `EW-A14` — Shared decimal confidence-level input across statistics and curve-fitting dialogs `[Core]` · `Foundation` · `partial` · [R39.6](../ROADMAP.md#r396-share-confidence-level-entry)
- **Requirement:** Where an interval level is configurable, statistical test, descriptive (column and row), ANOVA, survival, regression and nonlinear curve-fitting dialogs MUST use one shared `ConfidenceLevelControl` widget accepting arbitrary finite decimal percentages in **`[0.01, 99.99]`** (exclusive of `0%` and `100%`, enforced via the shared `curvebook_math::ConfidenceLevel::from_percent` helper matching [`01-scientific-correctness-and-reporting.md`](01-scientific-correctness-and-reporting.md) `SC-B2.12`; for example `90`, `95`, `99`, `99.5`, `99.9`), accompanied by compact one-click preset chips (`90%`, `95%`, `99%`), removing fixed-choice dropdown limits and ANOVA's `<= 99.5%` UI cap (`R39.6`/`R14.9`, `DP1`).
- **Validation:** Out-of-range (`< 0.01`, `> 99.99`, including `0` and `100`), `NaN`, or non-numeric entries MUST display an inline validation error and disable submission rather than silently clamping. Stored precision MUST pass unmodified to `AnalysisSpec::confidence_level`.
- **Before 1.0 (R39.6).** For every existing configurable interval, trace the level from entry through calculation, saved settings, reopen, report and export. Compare 90% and 99.9% endpoints against an independent calculation on informative data. Check requested and achieved levels separately for discrete intervals. Preserve legacy defaults. Omit the control where the method cannot honour it. R40.7 covers additional interval capabilities only.

---

## 4. Phase B — After 1.0 (`1.x`) Committed Enhancements (`59` Capabilities)

Phase B capabilities ship across `After 1.0` (`1.x`) releases while upholding the `1.x` stability contract (`R14.9`: backward-compatible reads, additive-only optional fields when schema changes are unavoidable, zero silent shifts on saved analyses). Each capability carries its decision class (`[Core]`, `[Advanced]`, `[Headless]`, or `[Consolidate]`).

### B1. Everyday Transforms, Formulas, Table Ergonomics & Import Completions (`20`: `18` Core + `2` Consolidate)

#### `EW-B01` — Complete logarithm preset parity (`log10`, `-log10`, `ln`, `log2`) across X and Y `[Core]` · [R40.28](../ROADMAP.md#r4028-complete-logarithm-and-power-presets)
- **Requirement:** `TransformValues` (`transform_modals/transform_values.rs`, `crates/transform`) MUST expose `Log10`, `NegLog10` ($-\log_{10} v$), `Ln`, and `Log2` symmetrically for both **X** and **Y** columns (`R40.28`, `DP1`, `DP2.5`). Non-positive domain violations MUST map to `CellValue::Empty` with a structured non-fatal warning count rather than `NaN`/`-Inf`.

#### `EW-B02` — Consolidate `-log10(Y)` into the unified logarithm preset family `[Consolidate]` · [R40.28](../ROADMAP.md#r4028-complete-logarithm-and-power-presets)
- **Requirement:** `-log10(Y)` MUST live directly inside the unified logarithm preset selector (`EW-B01`) rather than as a separate standalone transform command or dialog (`R40.28`, `DP2.5`).

#### `EW-B03` — Consolidate linked log-transform-with-graph into linked transforms + unified "Create a new graph" toggle `[Consolidate]` · [R34.6](../ROADMAP.md#r346-connect-everyday-transforms-and-table-setup)
- **Requirement:** Wire one unified **`Create a new graph of the results`** checkbox, initially clear, into `TransformValues` (and `Transpose`), creating a linked graph bound to the new analyzable transform `ResultSheet` in the same undoable transaction (`R34.6`, `DP2.5`, `U13`). Do NOT add a separate special-case "Log transform Y with graph" menu entry.

#### `EW-B04` — Complete antilog presets (`10^v`, `e^v`, `2^v`) in Transform dialog `[Core]` · [R40.28](../ROADMAP.md#r4028-complete-logarithm-and-power-presets)
- **Requirement:** Expose `Exp10` ($10^v$), `Exp` ($e^v$), and `Exp2` ($2^v$, new additive `MathTransformPreset::Exp2` variant) symmetrically for both X and Y in `TransformValues` (`R40.28`, `DP1`, `DP2.5`), guarding overflow to `±Inf` by converting non-finite outputs to `Empty` with a domain warning.

#### `EW-B05` — Expose X constant multiply/divide unit scaling alongside Y scaling `[Core]` · [R40.29](../ROADMAP.md#r4029-scale-and-normalise-quantities)
- **Requirement:** Expose the engine's existing `MathTransformPreset::LinearScale` constant multiply (`X * K`) and divide (`X / K`, rejecting `K == 0`) presets for **X** alongside **Y** in `TransformValues` for everyday unit conversions (`R40.29`, `DP1`, `DP2.5`).

#### `EW-B06` — Concentration unit conversion without forcing a logarithm step `[Core]` · [R40.29](../ROADMAP.md#r4029-scale-and-normalise-quantities)
- **Requirement:** In `TransformValues`, allow converting concentration units directly (e.g. `mM`, `µM`, `nM`, `pM` $\leftrightarrow$ target unit via linear molar-factor scaling) independently of taking `log10[M]` or `-log10[M]`, exposing the existing engine capability cleanly (`R40.29`, `DP2.5`).

#### `EW-B07` — Add `Square` ($v^2$) and `Power K` ($v^K$) presets to Transform dialog `[Core]` · [R40.28](../ROADMAP.md#r4028-complete-logarithm-and-power-presets)
- **Requirement:** Expose `MathTransformPreset::Square` ($v^2$) and a general `MathTransformPreset::Power { exponent: f64 }` ($v^K$) across X and Y in `TransformValues` (`R40.28`, `DP2.5`). For negative $v$ with non-integer $K$ (or $v = 0, K < 0$), emit `CellValue::Empty` with a non-fatal domain warning; propagate pre-summarized `MeanSdN`/`MeanSemN`/`MeanCvN` error subcolumns using delta-method or endpoint propagation per `docs/implementation/data-tables-and-transforms.md` §5.

#### `EW-B08` — Normalize: define 100% as each column's own average `[Core]` · [R40.29](../ROADMAP.md#r4029-scale-and-normalise-quantities)
- **Requirement:** Add `NormalizeAnchor::OwnColumnMean` (defining 100% as the arithmetic mean of active values within each individual column) to `crates/transform` and `transform_modals/normalize.rs` (`SP5.1`, `SPA18`, `DP2.5`).
- **Mandatory provenance:** Result sheets and methods reports MUST record each column's exact computed mean divisor and emit the `SP5.1`/`SPA18` note explaining that dividing by each column's sample mean removes that divisor's uncertainty from downstream tests. Columns with mean `0.0` or no active values MUST emit `Empty` with a typed warning rather than `Inf`/`NaN`.

#### `EW-B09` — Extract & Rearrange: carry variable values as row titles `[Core]` · [R40.30](../ROADMAP.md#r4030-select-and-reshape-rows)
- **Requirement:** Wire the engine's existing `ExtractRearrangeDraft::row_title_column` into `transform_modals/extract.rs` so users can choose any source column to populate the output table's `Row Titles` during wide/grouped reshaping (`R40.30`, `DP2.5`).

#### `EW-B10` — Select & Transform: `Select All` and `Deselect All` column actions `[Core]` · [R40.30](../ROADMAP.md#r4030-select-and-reshape-rows)
- **Requirement:** Add compact **Select All** and **Deselect All** buttons above the column checklist in `transform_modals/mv_filter.rs`, operating cleanly on currently visible/all columns with clear count feedback (`DP4.1`, `DP2.5`).

#### `EW-B11` — Select & Transform: `Keep complete rows only` checkbox `[Core]` · [R40.30](../ROADMAP.md#r4030-select-and-reshape-rows)
- **Requirement:** Expose a **`Keep complete rows only`** checkbox (`keep_complete_rows_only: bool`, matching Extract & Rearrange) in `Select & Transform` (`mv_filter.rs`), dropping rows where any selected output column is `Empty` or `excluded` and reporting the exact count of retained vs. omitted rows (`SP5.2`, `DP1`, `DP2.5`).

#### `EW-B12` — Formula editor: drawn autocomplete suggestion list alongside Tab-completion `[Core]` · [R40.31](../ROADMAP.md#r4031-help-edit-formulas)
- **Requirement:** Render a compact, non-occluding autocomplete suggestion popup anchored to the caret in the calculated-variable formula editor (`mv_formula.rs`) showing matching functions (signature + short description) and variables (column ref + title + role badge) as the user types (`DP2.3`, `DP5`).
- **Keyboard contract:** `Up`/`Down` navigate suggestions, `Tab` or `Enter` accepts the highlighted completion, `Escape` dismisses the popup without closing the Inspector or losing edits, and AccessKit exposes the active suggestion cleanly (`I9.1`, `I9.4`).

#### `EW-B13` — Equation and formula editor moves caret directly to detected syntax error `[Core]` · `partial` · [R40.31](../ROADMAP.md#r4031-help-edit-formulas)
- **Current state (`partial`):** Parser error positions already exist in both parsers—`TransformError::ParseError { position: usize, message }` (`crates/transform-core/src/error.rs:23-28`) returns a zero-based UTF-8 byte offset, and `FitError::DslCompileError { message, line, column }` + `DslSpan` (`crates/fit-models/src/error.rs:76-184,256-263`) return 1-based line/column spans. However, the UI editors (`trailing_studio/mv_formula.rs` and `fit_modal/model_data.rs:268-315`) currently render only `.to_string()` in a static label without moving the caret.
- **Requirement:** Both the Calculated Variable formula editor (`trailing_studio/mv_formula.rs`) and the Custom Equation DSL editor (`fit_modal/model_data.rs:268-315`) MUST consume the structured byte/character span (`line`, `column`, `byte_offset`) returned by `curvebook-transform-core` / `curvebook-transform-formula` and `curvebook-fit-models`.
- **Caret placement:** Whenever the user submits or triggers validation on an invalid expression, or clicks the inline syntax-error message, the editor MUST focus the formula/equation text buffer and move the text cursor (caret) directly to the exact UTF-8 character index of the error, scrolling it into view (`DP4.1`, `DP4.4`).
- **UTF-8 safety:** Multi-byte Unicode variable names, Greek symbols, and multi-line custom equations MUST map byte offsets to exact `char` indices without panicking or off-by-one drift.

#### `EW-B14` — Import Wizard: expose `ByColumns` stacking reshape alongside `ByRows` plate wrap `[Core]` · [R40.30](../ROADMAP.md#r4030-select-and-reshape-rows)
- **Requirement:** Wire the engine's existing `ImportReshapeMode::ByColumns { values_per_col }` into `import_wizard/` alongside `ByRows` wrap length and plate presets, updating the live Import Preview table immediately as wrap length changes (`R40.30`, `DP2.5`).

#### `EW-B15` — Editable subcolumn titles across XY, Column, and Grouped tables (per data set or shared) `[Core]` · [R40.32](../ROADMAP.md#r4032-expose-table-labels-and-summary-modes)
- **Requirement:** Enable direct editing of subcolumn titles (`table.setSubcolumnTitles`, already persisted in `DataSetColumn::subcolumn_titles` and `XyTable::x_subcolumn_titles`) across `Xy`, `Column`, and `Grouped` tables (matching `Nested`), with a simple scope toggle: **Per data set** vs **Shared across all data sets** (`DP2.5`). Editing subcolumn titles MUST remain pure metadata and MUST NOT alter underlying statistical subcolumn role semantics (`Mean`, `SD`, `N`).

#### `EW-B16` — Display-only scientific/exponential notation for entered data columns `[Core]` · [R40.32](../ROADMAP.md#r4032-expose-table-labels-and-summary-modes)
- **Requirement:** Expose a per-column (and X-column) display format toggle (`Standard` vs `Scientific / Exponential`, e.g. `1.25e-6` or `1.25 × 10⁻⁶`) in table formatting controls backed by `TableFormatMetadata::{x_scientific, scientific_columns, scientific_ranges}` (`SP1.6`, `DP2.5`).
- **Precision invariant (`SP1.6`):** Changing notation affects grid rendering only; stored `f64` values, clipboard raw copies, calculations, and CSV/JSON exports MUST remain unmodified at full precision.

#### `EW-B17` — Create `Mean + SD` / `Mean + SEM` (without `n`) tables directly from the New Table screen `[Core]` · [R40.32](../ROADMAP.md#r4032-expose-table-labels-and-summary-modes)
- **Requirement:** Expose `SubcolumnMode::MeanSd` and `SubcolumnMode::MeanSem` directly on the Welcome Hub / New Table creation screen (`welcome_hub/`, `R40.32`) alongside `Mean + SD + N` and `Mean + SEM + N` for plotting pre-averaged literature figures (`DP2.5`).
- **Statistical guardrail (`SP1.1`, `SP1.2`):** Whenever a user invokes an inferential CI or hypothesis test that depends on sample size $n$ on a `MeanSd`/`MeanSem` table lacking $n$, CurveBook MUST refuse inference with a clear, actionable `StatsError` explaining that `n` is required and offering one-step conversion to `Mean + SD + N` / `Mean + SEM + N`.

#### `EW-B18` — Drag-resize data table column widths (single or multi-selected) `[Core]` · [R40.33](../ROADMAP.md#r4033-size-table-columns)
- **Requirement:** Users MUST be able to drag the trailing divider of any data-table column header (X column, row-titles column, data-set column, or subcolumn) to resize its display width smoothly in 1:1 pointer tracking (`DP4.1`).
- **Multi-column behavior:** When two or more columns are selected in the data grid, dragging the header divider of any selected column MUST resize all selected columns together to the same target width in a single operation.
- **Bounds & persistence:** Column widths MUST clamp to safe minimum and maximum pixel bounds (`[48.0, 640.0]` logical pt, scaled with UI font size) so headers never collapse to zero width or starve the viewport. Custom widths MUST survive sheet switching during a session and SHOULD persist cleanly as optional non-semantic view metadata without breaking older schemas.
- **Keyboard & AccessKit:** Keyboard users MUST be able to adjust focused column width via standard column-resize commands or Inspector width input; column headers MUST retain grid/columnheader AccessKit roles (`I9.5`).

#### `EW-B19` — Auto-fit data table column widths alongside Row Titles visibility `[Core]` · [R40.33](../ROADMAP.md#r4033-size-table-columns)
- **Requirement:** CurveBook MUST provide both single-column auto-fit (double-clicking a column header divider) and whole-table **Auto-Fit All Column Widths** (table header context menu, Edit/View menu, and Command Palette) across all eight `TableArchetype` kinds, while preserving the existing Row Titles show/hide toggle (`table.setRowTitlesExpanded`).
- **Measurement & performance:** Auto-fit width calculation MUST measure header title, subcolumn title (when visible), and formatted cell text across visible rows plus a bounded representative sample (at most `2,000` rows per column for large sheets so execution stays under one frame, `DP4.1`), padded with cell horizontal margins and clamped to the same `[min, max]` bounds as `EW-B18`.
- **Edge cases:** Empty columns MUST fit cleanly to their header + subcolumn labels without shrinking below the minimum target width; multi-line or very long text cells MUST clamp to the maximum auto-fit cap rather than pushing sibling columns off-screen.

#### `EW-B20` — Delimited-text import dialog copy & optional `.dat`/`.prn` extension recognition `[Core]` · `partial (code: runtime.rs:586, source_load.rs:157)` · [R40.34](../ROADMAP.md#r4034-clarify-text-import-and-export-routes)
- **Current state (`partial`):** Native desktop `table.importCsv` (`apps/curvebook/src/desktop_host/runtime.rs:586`) ALREADY accepts `&["csv", "tsv", "txt"]` and `SpreadsheetFileKind::from_path` (`crates/ui-egui/src/import_state/types.rs:121`) ALREADY classifies `.txt` as delimited text.
- **Remaining `1.x` requirement:**
  1. Update user-facing error and empty-path prompt copy in `crates/ui-egui/src/import_state/source_load.rs:157` (and matching `crates/i18n/locales/catalog.tsv` strings) so `.txt` is explicitly listed alongside `.xlsx`, `.csv`, and `.tsv`, and
  2. Optionally recognize common plain-text instrument export extensions (`.dat`, `.prn`) in `SpreadsheetFileKind::from_path` and native delimited-text file-picker filters (`table.importCsv`), routing them through the exact same bounded delimiter-sniffing (`tab`, `comma`, `semicolon`, `whitespace`) and preview pipeline enforcing `MAX_CSV_FILE_BYTES` and `MAX_IMPORT_CELLS` without panicking on binary or non-UTF-8 files (`FormatError::InvalidEncoding` / `FormatError::FileTooLarge`).

### B2. Desktop Workspace, Shell, Navigation & Project Organization (`13`: `12` Core + `1` Advanced)

> **Scope note:** In-window multi-project document tabs (and associated tab-strip switching / tab-close shortcuts) are NOT implemented in `crates/ui-egui` today and remain parked post-`1.0` in [`boundaries-and-non-goals.md`](boundaries-and-non-goals.md) (`Demand-gated`).

#### `EW-B21` — Dark mode following OS system appearance automatically `[Core]` · [R40.35](../ROADMAP.md#r4035-restore-workspace-preferences)
- **Requirement:** Add `ThemePreference::System` alongside `Light` and `Dark` in `preferences.json` and `apps/curvebook` (`eframe` / OS theme event listener), dynamically re-deriving OKLab/OKLCH chrome tokens (`curvebook-ui-kit::theme`) when the OS switches polarity while keeping figure paper surfaces white (`DP3`, `DP7`, `DP2.5`).

#### `EW-B22` — Remember last window geometry across sessions `[Core]` · [R40.35](../ROADMAP.md#r4035-restore-workspace-preferences)
- **Requirement:** Persist the last non-minimized window logical size (and maximized state, plus clamped position when supported by the windowing backend) in `preferences.json` (`DP1`, `DP2.5`). On startup, clamp restored dimensions strictly within the active monitor's available work area (minimum `1024×680` or display work area if smaller) so windows never open off-screen after monitor disconnects.

#### `EW-B23` — Optional default export folder in saved export defaults `[Core]` · [R40.34](../ROADMAP.md#r4034-clarify-text-import-and-export-routes)
- **Requirement:** Extend existing saved export defaults in `preferences.json` with an optional `default_export_dir: Option<PathBuf>` (`DP2.5`, `U13`). Native export dialogs MUST initialize in `default_export_dir` when set and still existing on disk, falling back silently to the active project directory (or user documents directory for unsaved projects) if the folder was moved or removed.

#### `EW-B24` — In-place variable renaming for all columns in the side Inspector panel `[Core]` · [R40.36](../ROADMAP.md#r4036-find-and-rename-variables)
- **Requirement:** Allow renaming every `MultipleVariables` column (`Continuous`, `Categorical`, `Label`, and `Calculated`) in place inside the side Inspector (`trailing_studio/`) via `table.setTitles`, matching the existing calculated-variable rename field (`DP1`, `DP4.1`, `U13`). Renaming MUST reject duplicate/empty titles inline and update formula/analysis references deterministically.

#### `EW-B25` — Consistent variable-type icons and badges across all analysis variable dropdowns `[Core]` · [R40.36](../ROADMAP.md#r4036-find-and-rename-variables)
- **Requirement:** Render the unified variable-role glyph and short accessible role label (`Continuous`, `Categorical`, `Label`, `Calculated`) in every analysis variable dropdown/combo box across statistics, ANOVA, survival, regression, multivariate, and fit dialogs, matching the model list (`DP1`, `DP3`, `DP4.4`, `I9.2`).

#### `EW-B26` — Export command in Navigator context menu on every sheet kind `[Core]` · [R40.34](../ROADMAP.md#r4034-clarify-text-import-and-export-routes)
- **Requirement:** Add **Export…** to the Navigator right-click context menu (`leading_dock/context_menu.rs`) for `DataSheet` (CSV/TSV), `ResultSheet` (CSV/TSV/JSON/Methods Report), and `InfoSheet` (Markdown/Plain Text), matching existing `GraphSheet` and `LayoutSheet` export menu items (`DP1`, `DP2.1`, `U13`).

#### `EW-B27` — Open a saved checkpoint as a separate copy `[Advanced]` · [R40.37](../ROADMAP.md#r4037-make-independent-copies)
- **Requirement:** In the Checkpoints / Version History surface, add **Open as Separate Copy** (`project.restoreCheckpointAsCopy`) alongside existing **Restore in Place** and **Delete Checkpoint** actions (`DP4.4`, `DP6`, `U13`). Opening as a copy MUST materialize the checkpoint snapshot into a new unsaved project window/session (or prompt to save as a new `.curvebook` path) without altering the current working project's sheets, undo stack, or bound file path.

#### `EW-B28` — Batch rename multiple sheets with prefix, suffix, or sequential numbering `[Core]` · [R40.38](../ROADMAP.md#r4038-organise-and-search-sheets)
- **Requirement:** When two or more sheets are selected in the Navigator, expose **Rename Selected Sheets…** (`sheet.batchRename`) offering `Add Prefix`, `Add Suffix`, or `Numbered Name` (`<base> 1`, `<base> 2`, … with configurable start index) plus a live before/after preview list (`DP2.4`, `DP4.1`, `U13`). The entire batch rename MUST execute as one atomic, undoable engine transaction with duplicate-title disambiguation.

#### `EW-B29` — Optional preference to reopen previously open projects at launch `[Core]` · [R40.35](../ROADMAP.md#r4035-restore-workspace-preferences)
- **Requirement:** Add an opt-in preference `reopen_previous_projects: bool` (default `false`) in `preferences.json` (`DP6`, `DP1`, `DP2.5`). When enabled, clean shutdown records the canonical path(s) of open saved projects; next launch reopens existing readable files in prior session order while surfacing a single non-blocking notice listing any missing/moved paths. Unsaved crash-recovery journals MUST continue to take precedence over normal reopen.

#### `EW-B30` — Save a Copy of a native project without renaming the open file `[Core]` · [R40.37](../ROADMAP.md#r4037-make-independent-copies)
- **Requirement:** CurveBook MUST provide **File › Save a Copy…** backed by a registered engine/host command (`project.saveCopy`) that writes a complete native `.curvebook` archive or `.curvebook.d/` unpacked directory to a user-chosen destination path via `curvebook-platform::fs::write_atomic`.
- **Non-switching invariant:** `Save a Copy` MUST NOT alter the active session's bound file path, window title, unsaved dirty flag, crash-recovery `ops.journal` binding, or Recent Files active-document state (`DP4.4`, `DP6`).
- **Safety checks:** If the destination equals the currently open project path, the dialog MUST warn and either decline or direct the user to standard `Save`; if the destination already contains a `.curvebook` file with `schema_version > CURRENT_SCHEMA_VERSION`, `Save a Copy` MUST refuse to overwrite it with `FormatError::UnsupportedSchemaVersion`.

#### `EW-B31` — Save selected sheet families as a new project file `[Core]` · [R40.37](../ROADMAP.md#r4037-make-independent-copies)
- **Requirement:** Provide **Save Selected Families As…** (`project.saveSelectedFamilies`, reachable from File menu and Navigator multi-select context menu) that computes the closed transitive sheet family for the selected sheet(s)—including upstream data sheets, paired info sheets, derived results, graphs, layouts, and referenced embedded image assets—prunes unreferenced assets and dangling references, validates under `ValidationMode::Strict`, and writes a standalone `.curvebook` archive atomically without modifying the open project (`DP6`, `DP4.4`, `U13`).

#### `EW-B32` — Project-wide search across highlight colour, Info notes, and graph text `[Core]` · [R40.38](../ROADMAP.md#r4038-organise-and-search-sheets)
- **Requirement:** Expand `sheet_find_bar.rs` and `curvebook-ui-nav::search_match` so project-wide search indexes and matches:
  1. Sheet highlight colour tag names (localized + canonical English),
  2. `InfoSheet` constant names, values, units, and rich-text note bodies,
  3. Collapsible `FloatingNote` bodies attached to any sheet, and
  4. `GraphSheet` titles, axis titles, legend titles, and text annotations,
  alongside existing sheet title, ID, kind, and subtitle matching, displaying a short match-context snippet (`DP2.3`, `DP6`, `U13`).

#### `EW-B33` — Subtle visual badge marking analyzable / graphable result tables `[Core]` · [R40.38](../ROADMAP.md#r4038-organise-and-search-sheets)
- **Requirement:** Render a restrained, consistent badge (paired icon + tooltip `"Analyzable table — can be graphed or analysed further"` + AccessKit description, `DP3`, `I9.2`) on Navigator rows and Results headers for `ResultSheet`s with `analyzable_data.is_some()` (and never on `ResultProvenance::Imported` snapshots), making chainable transform/summary outputs immediately distinguishable from terminal test summaries (`docs/design-philosophy.md` §1.2, `DP3`, `DP6`).

### B3. Analysis Setup Guidance, Controls & Specialist Parameters (`16`: `11` Core + `5` Advanced)

#### `EW-B34` — Fast text search across analysis variable lists `[Core]` · `missing` · [R40.36](../ROADMAP.md#r4036-find-and-rename-variables)
- **Requirement:** Every analysis setup dialog that presents a multi-column variable list (including `MultipleVariables` column pickers, regression predictor/response pickers, correlation/PCA column selectors, and multi-column test dataset lists) MUST include a compact text search input filtering variables live by column name and column reference (`DP2.3`, `DP2.5`).
- **Interaction invariant:** Filtering MUST hide only non-matching rows visually and MUST NEVER silently deselect already-checked variables that are temporarily filtered out; a subtle `"N selected"` counter MUST remain visible (`DP4.4`, `U13`).

#### `EW-B35` — Factorial repeated-measures design preview graphic `[Core]` · [R40.39](../ROADMAP.md#r4039-preview-paired-and-repeated-designs)
- **Requirement:** Extend the one-way repeated-measures schematic preview to two-way and three-way ANOVA dialogs (`stats_modals/factorial_*.rs`), dynamically reflecting which factor(s) are matched/repeated across rows or columns vs. independent groups so scientists verify experimental-unit matching visually before running (`DP5`, `U6`, `SP3.1`). Provide a plain-language AccessKit description summarizing the active matching structure (`I9.2`).

#### `EW-B36` — Hide or lock sphericity controls when a within-subject factor has only two levels `[Core]` · [R40.39](../ROADMAP.md#r4039-preview-paired-and-repeated-designs)
- **Requirement:** In one-way and factorial repeated-measures ANOVA dialogs, inspect the active within-subject factor level count(s); whenever a within-subject factor has exactly `2` levels (where sphericity holds mathematically, $\hat{\varepsilon} = 1$), hide or lock its sphericity correction control and show one concise muted note (`"Sphericity holds automatically for 2 levels (ε = 1)"`) (`SP4.4`, `DP2.5`, `U6`). Re-enable dynamically if the table grows to $\ge 3$ levels.

#### `EW-B37` — Compact paired-vs-unpaired schematic preview in two-group test dialog `[Core]` · [R40.39](../ROADMAP.md#r4039-preview-paired-and-repeated-designs)
- **Requirement:** Add a compact vector schematic in `stats_modals/two_group.rs` contrasting **Unpaired** (independent dot clouds) vs **Paired** (subject-connected before–after pairs) that updates immediately as the user toggles design type, paired with an AccessKit textual summary (`DP5`, `SP3.1`, `U6`, `I9.2`).

#### `EW-B38` — Correlation pair selection modes (`All pairs`, `Each vs. Control`, `Each vs. X`) `[Core]` · [R40.5](../ROADMAP.md#r405-select-correlation-pairs-and-data-policy)
- **Requirement:** Extend `CorrelationSpec` (`crates/stats-multivariate`) and the correlation dialog with an explicit `pair_mode` selector:
  - `AllPairs` *(default)*,
  - `EachAgainstControl { control_column }`, or
  - `EachAgainstX` (on `Xy` tables).
- **Multiplicity integrity (`SP8.4`):** Adjusted *P* / *q* values MUST adjust strictly over the exact number of requested pairs (never over unrequested pairs), and the result sheet MUST state the selected pair mode and exact family size (`SP8.6`).

#### `EW-B39` — Correlation matrix missing-value handling: `Pairwise` or `Listwise` `[Advanced]` · [R40.5](../ROADMAP.md#r405-select-correlation-pairs-and-data-policy)
- **Requirement:** Add `MissingHandling::{Pairwise, Listwise}` under **Advanced** options in correlation matrix setup (`crates/stats-multivariate`, `SP5.2`, `DP2.4`).
- **Behavior:** `Pairwise` *(default)* uses all complete pairs per cell and reports per-pair $N$. `Listwise` restricts all correlations to rows complete across every selected variable, guaranteeing a common $N$ and positive-semidefinite correlation matrix, and reports total rows vs. complete-case rows explicitly (`SP5.2`).

#### `EW-B40` — Multifactor control comparisons against a single reference control cell `[Core]` · [R40.40](../ROADMAP.md#r4040-specify-control-and-simple-effects)
- **Requirement:** Extend factorial ANOVA control comparisons (`FactorialAnovaSpec`) to accept either a factor level OR a single `(RowLevel, ColLevel)` reference cell (persisted with stable `level_numbering` references per schema v16+) for Dunnett and Holm-against-control comparisons (`SP8.4`, `U5`). Report the exact reference cell label and family size (`SP8.6`).

#### `EW-B41` — Reuse preselected-pair chip selector with counter in Nested ANOVA `[Core]` · [R40.40](../ROADMAP.md#r4040-specify-control-and-simple-effects)
- **Requirement:** Wire the existing preselected-pair chip selector with live comparison counter (`N pairs selected`) from One-Way ANOVA into Nested ANOVA post-hoc setup (`stats_modals/nested_row_t.rs` / `stat_anova_modal/`), enabling pre-specified contrasts consistently across ANOVA dialogs (`SP8.4`, `DP1`, `U3`).

#### `EW-B42` — Factorial simple effects: restrict to chosen conditioning levels `[Advanced]` · [R40.40](../ROADMAP.md#r4040-specify-control-and-simple-effects)
- **Requirement:** Allow users running factorial simple-effects comparisons to select a specific subset of conditioning levels of the other factor(s) (under **Advanced** / simple-effects scope) rather than computing every combination (`SP8.4`, `DP2.4`). Multiplicity adjustment and family-size reporting MUST match the exact selected simple-effects family (`SP8.6`).

#### `EW-B43` — Uncorrected Fisher's LSD in factorial ANOVA (behind FWER defaults, labelled) `[Advanced]` · [R40.40](../ROADMAP.md#r4040-specify-control-and-simple-effects)
- **Requirement:** Expose the engine's existing unadjusted Fisher's LSD option in the factorial ANOVA post-hoc selector (`stat_params_tabs.rs`) grouped clearly below FWER defaults (`Tukey HSD`, `Dunnett`, `Holm–Šídák`, `Holm–Bonferroni`; `SP8.4`, `R40.40`).
- **Transparency (`SP8.6`, `SPD17`):** Results MUST explicitly label Fisher's LSD as unadjusted, label confidence intervals as **marginal (individual)** rather than simultaneous, and report the expected number of false positives under the universal null ($m \cdot \alpha$).

#### `EW-B44` — Equation picker: concise description, usage tip, and shape preview graph `[Core]` · [R40.41](../ROADMAP.md#r4041-improve-equation-selection)
- **Requirement:** Enrich built-in model metadata in `curvebook-fit-models` and the desktop equation picker (`fit_modal/model_data.rs`) so selecting any equation displays:
  1. Concise plain-language model description (`1–2` sentences),
  2. Practical usage tip (assumptions / parameter interpretation / when to prefer), and
  3. Deterministic shape preview curve rendered from canonical representative parameters (`DP5`, `U8`, `DP4.3`).
- **i18n & zero-bloat:** Descriptions and tips MUST be externalized through `catalog.tsv` (with English canonical fallback); preview rendering MUST stay lightweight and cached per equation ID.

#### `EW-B45` — Nonlinear fit: in-dialog prompt for blank required-constant constraints `[Core]` · [R40.41](../ROADMAP.md#r4041-improve-equation-selection)
- **Requirement:** Whenever a selected built-in or user equation declares a required constant parameter (e.g., radioligand concentration `HotNM` or known `Km`) whose value is still blank, the Nonlinear Fit dialog (`fit_modal/constrain_initial.rs`) MUST highlight that parameter row inline with a clear prompt (`"Required constant — enter a value or hook an Info constant"`) and keep the primary **Run Fit** button disabled with an explicit `disabled_reason` until supplied (`SP10.4`, `U6`, `I4.7`).

#### `EW-B46` — Nonlinear fit variable picker: search and Continuous/Categorical type filter `[Core]` · [R40.41](../ROADMAP.md#r4041-improve-equation-selection)
- **Requirement:** Add a live search box and compact type filter chips (`All`, `Continuous`, `Categorical`) to the fit variable picker (`fit_modal/model_data.rs`), preserving selected assignments across filter changes (`DP2.3`, `U8`).

#### `EW-B47` — Nonlinear fit: expose ROUT `Q` aggressiveness under Advanced outlier settings `[Advanced]` · [R40.42](../ROADMAP.md#r4042-choose-fit-weighting-and-outlier-settings)
- **Requirement:** Expose the engine's existing ROUT `fdr_q_percent` parameter (validated in `(0.0, 100.0)`, default `1.0%`) inside **Advanced › Outlier Identification** (`fit_modal/range_weight.rs`, `R40.42`, `DP2.4`), paired with the `SP5.5` caveat noting false-flag rates on clean Gaussian data and displaying a non-default indicator whenever `Q != 1%` (`DP2.5`).

#### `EW-B48` — Nonlinear fit: expose `1/X` weighting alongside `1/X²` `[Advanced]` · [R40.42](../ROADMAP.md#r4042-choose-fit-weighting-and-outlier-settings)
- **Requirement:** Expose the engine's existing `WeightingScheme::InverseX` alongside `InverseXSquared`, `InverseY`, and `InverseYSquared` in `fit_modal/range_weight.rs` (standard in bioanalytical calibration curves; `R40.42`, `DP2.4`), guarding `X == 0` rows cleanly per existing fit weighting rules.

#### `EW-B49` — Explicit `Re-simulate with New Seed` action for simulations `[Core]` · [R40.43](../ROADMAP.md#r4043-regenerate-a-simulated-dataset)
- **Requirement:** Provide a dedicated **Re-simulate with New Seed** command (`analysis.resimulateNewSeed`, exposed as a results-toolbar button, menu entry, and keyboard shortcut on simulation `ResultSheet`s) that draws a fresh unpredictable JS-safe seed (`1..=2^53−1`), writes it into the simulation spec in an undoable transaction, and recomputes (`SP8.7`, `DP4.1`).
- **Determinism boundary (`SP8.1`):** Standard **Recalculate All** (`project.recalculate`) MUST continue to reuse the stored seed deterministically and MUST NEVER draw a fresh seed silently.

### B4. Everyday Graph Editing, Multi-Table Plotting & Canvas Ergonomics (`7` Core)

#### `EW-B50` — Multi-line editable axis and graph titles directly on canvas `[Core]` · [R40.44](../ROADMAP.md#r4044-edit-titles-and-graph-objects-directly)
- **Requirement:** Inline canvas editing of graph titles and axis titles (`canvas_view/`) MUST support explicit line breaks (`Shift+Enter` inserts `\n`, `Enter` or `Cmd/Ctrl+Enter` commits depending on single/multi-line convention documented consistently with text boxes; `Escape` cancels) and update compiled chart typography layout cleanly (`curvebook-chart-core`, `curvebook-text`) so multi-line scientific quantities and units never collide with tick labels (`F3.2`, `DP1`, `DP2.5`).

#### `EW-B51` — Automatically propagate predictor variable name to X-axis title on multivariable graphs `[Core]` · [R40.44](../ROADMAP.md#r4044-edit-titles-and-graph-objects-directly)
- **Requirement:** When creating a new `MultipleVariables` graph or binding/changing its X predictor column while the X-axis title has not been manually customized by the user, CurveBook MUST automatically populate the X-axis title from the bound predictor column's title (matching XY and Grouped tables; `F3.2`, `VP6.3`, `DP2.5`). Once manually edited by the user, automatic propagation MUST NOT overwrite the custom title.

#### `EW-B52` — Add, remove, replace, and reorder graph data sets directly in desktop `[Core]` · [R40.45](../ROADMAP.md#r4045-manage-graph-sources)
- **Requirement:** In the graph Inspector (`trailing_studio/graph_inspector/`) and Format Graph dialog, provide complete desktop series management independent of source table order:
  - **Add Data Set…** (from the same or another compatible table, see `EW-B56`),
  - **Replace Data Set…** (swapping the underlying series binding while preserving existing visual styling overrides),
  - **Remove Data Set**, and
  - **Reorder** via drag-and-drop handle plus keyboard `Move Up` / `Move Down` buttons (`DP2.5`, `U13`, `VP2.4`, `I9.1`).
- **Single source of truth:** All mutations dispatch via `graph.setSpec` / `graph.setSeries` without mutating source `DataSheet`s.

#### `EW-B53` — Hover tooltips showing row, column, and exact cell value on heatmaps `[Core]` · [R40.52](../ROADMAP.md#r4052-aggregate-and-inspect-heatmap-cells)
- **Requirement:** On heatmap graphs (`canvas_view/`), hovering the pointer over a rendered heatmap cell MUST display a crisp, non-occluding tooltip showing:
  1. Row label,
  2. Column label, and
  3. Exact formatted cell value (or `"Missing"` / `"Excluded"` status) (`VP1.4`, `docs/design-philosophy.md` §1.2, `DP2.5`).
- **Performance & accessibility:** Hit-testing MUST resolve in $O(1)$ grid math from compiled heatmap scene bounds without re-compiling the chart per mouse move; keyboard focus traversal SHOULD expose cell readouts cleanly.

#### `EW-B54` — Object-targeted right-click context menus on graph canvases `[Core]` · [R40.44](../ROADMAP.md#r4044-edit-titles-and-graph-objects-directly)
- **Requirement:** Right-clicking on a rendered graph canvas (`canvas_view/`) MUST hit-test the object under the pointer and surface a concise, object-targeted context menu (`docs/design-philosophy.md` §1.2, `DP2.1`, `U13`) covering:
  - **Axis / tick region:** Format Axis…, Switch Scale (Linear / Log10), Add/Remove Axis Break;
  - **Graph or axis title:** Edit Title, Reset to Auto Title;
  - **Legend:** Legend Position, Reverse Legend Order, Hide Legend;
  - **Data set / point:** Format Data Set…, Format This Point…, Reset All Point Formatting (canonically specified in [`03-scientific-figure-essentials.md`](03-scientific-figure-essentials.md) `FIG-A10`), Go to Source Data Table (`drill_back`);
  - **Empty plot background:** Existing graph-level actions (Copy Graph, Apply Style From…, Export Figure…).
- **No chrome bloat:** Every context-menu entry MUST delegate to an existing registered `UI_COMMANDS` / `Session::execute` command (single source of truth).

#### `EW-B55` — Auto-built two-factor grouped summary graph directly from tidy `MultipleVariables` data `[Core]` · [R40.46](../ROADMAP.md#r4046-build-grouped-graphs-from-tidy-tables)
- **Requirement:** Extend `MultivariatePlotMode::CategoricalSummary` and automatic graph initialization (`crates/chart`, `crates/doc`, `graph_modals/`) to accept a primary categorical X variable **plus** an optional second categorical grouping factor (`group_by` / hue sub-cluster within each X category), automatically drawing grouped beeswarm points + mean/95% CI crossbars (per `SP2.2`, `VP1.1`, `VP2.4`, `docs/design-philosophy.md` §1.1) directly from tidy long-format data without manual wide-table pivoting.

#### `EW-B56` — Expose multi-table data series plotting in desktop `[Core]` · [R40.45](../ROADMAP.md#r4045-manage-graph-sources)
- **Requirement:** Expose the engine's existing multi-table `SeriesSource` support in the desktop **Add Data Set to Graph…** picker (`EW-B52`), listing compatible `DataSheet`s and analyzable `ResultSheet`s across the open project with clear sheet-name disambiguation (`"Plate 1 · Drug A"` vs `"Plate 2 · Drug A"`) (`VP8.2`, `DP6`, `DP2.5`).
- **Dependency tracking:** Adding a series from another sheet MUST register the cross-sheet edge in `curvebook-engine`'s DAG so upstream edits invalidate the graph and the Navigator Family pane displays every contributing source table (`DP6`, Cognitive Dimension *Hidden dependencies*).

### B5. Headless CLI Subset Extraction & Batch Aggregation (`3` Headless)

#### `EW-B57` — CLI result export with row and column subset extraction (CSV, TSV, JSON) `[Headless]` · [R40.72](../ROADMAP.md#r4072-select-and-combine-command-line-output)
- **Requirement:** Extend `analysis.exportCsv`, `analysis.exportJson`, `curvebook-cli export`, and `curvebook.batch.v1` `exports[]` to accept optional deterministic subset selectors:
  - `rows`: 0-based index list/ranges (e.g. `[0, 2..=5]`) or exact/glob row-label match list;
  - `columns`: 0-based index list/ranges or exact column-header match list.
- **Precision & format boundary:** Exported numeric values MUST preserve full stored IEEE-754 precision (`SP1.6`). Legacy HTML and XML result-table export formats are explicitly **omitted** (use CSV, TSV, JSON, or `.docx` native tables). Invalid/out-of-range indices or unmatched column names MUST fail cleanly with a typed `EngineError` / `CliError` (exit code `1` or `2`), never silently writing empty files.

#### `EW-B58` — CLI delimited-text table export with cell, row, and column range selection plus optional transpose `[Headless]` · [R40.72](../ROADMAP.md#r4072-select-and-combine-command-line-output)
- **Requirement:** Extend `table.exportCsv`, `curvebook-cli export`, and `curvebook.batch.v1` `exports[]` with optional subset and orientation parameters:
  - `row_range` (`start..=end`), `col_range` (`start..=end`, or explicit column titles), or `cell_range` (`r0:c0..=r1:c1`),
  - `transpose: bool` (default `false`; swaps rows and columns on export without mutating the source `DataSheet`),
  - full compatibility with `delimiter`, `decimal_separator`, `excluded_mode` (`EW-A04`), and `include_column_titles` (`EW-A05`).
- **Precision & bounds:** Numeric values MUST export at full IEEE-754 precision (`SP1.6`), bounded by `MAX_IMPORT_CELLS` to prevent memory amplification on degenerate ranges.

#### `EW-B59` — CLI batch command to aggregate results across multiple files or analyses into one provenance-preserving table `[Headless]` · [R40.72](../ROADMAP.md#r4072-select-and-combine-command-line-output)
- **Requirement:** Provide an additive `After 1.0` (`1.x`) headless CLI subcommand and batch-manifest step (`curvebook-cli aggregate` / engine command `project.aggregateResults`) that reads selected `ResultSheet` tabs, named rows/metrics, or hooked scalar keys across:
  - multiple `.curvebook` / `.curvebook.d/` files under `--workdir`, or
  - multiple matching analyses within a single project,
  and emits a single tidy `MultipleVariables` (or `Column`) `DataSheet` inside an output `.curvebook` project and/or delimited `.csv`/`.tsv`/`.json` file (`docs/design-philosophy.md` §1.2, `SP8.1`, `U13`).
- **Provenance & determinism:** Every aggregated row MUST include explicit provenance columns (`source_file` as basename-only relative to `--workdir`, `analysis_title`, `analysis_kind`, `result_tab`, and `result_status`). Files MUST process in deterministic canonical path order; stale or failed analyses MUST be flagged explicitly in `result_status` rather than silently omitted; paths MUST obey `WorkdirGuard` confinement (`CliError::PathEscape`, exit code `2`).

---

## 5. Architecture, Headless Engine, Schema & Desktop UX Contract

Every capability MUST obey CurveBook's strict layered architecture (`docs/architecture.md`, `cargo xtask layers`) and headless-first command discipline (`AGENTS.md` §2–§3).

### 5.1 Crate Ownership Matrix

| Layer | Crate(s) | Owned Responsibilities for This Specification |
|---|---|---|
| **L0** | `curvebook-platform` | Atomic writes (`write_atomic`) for `Save a Copy`, `Save Selected Families`, `preferences.json`, and CSV/TSV/JSON exports; `WorkdirGuard` path confinement for CLI subset exports (`EW-B57`, `EW-B58`) and `aggregate` (`EW-B59`). |
| **L1** | `curvebook-doc` | Additive fields on `TwoGroupSpec` (`difference_direction`, `subject_variable`), `NestedAnalysisSpec`, `MultipleRowTestsSpec`, `OneWayAnovaSpec`, and 2-cohort `SurvivalAnalysisSpec::KaplanMeier` (reference-cohort / HR direction), `RocSpec` (`abnormal_direction`), `CorrelationSpec` (`pair_mode`, `missing_handling`), `FactorialAnovaSpec` (control cell, simple-effects conditioning subset), `ImportFilterSpec` (`excluded_sentinels`), `MathTransformPreset` (`Exp2`, `Power`), `NormalizeAnchor::OwnColumnMean`, `MultivariateGraphEncoding` (2nd categorical factor), and optional grid column-width metadata. |
| **L2** | `curvebook-transform-core`, `curvebook-transform`, `curvebook-transform-formula`, `curvebook-transform-curve` | Formula parser byte/char error spans (`EW-B13`), `Exp2`/`Power`/`OwnColumnMean` transforms (`EW-B01`–`EW-B08`), row-title carry-through on interpolation & Extract (`EW-A01`, `EW-B09`), complete-rows filter (`EW-B11`). |
| **L2** | `curvebook-stats-anova`, `curvebook-stats-categorical`, `curvebook-stats-multivariate`, `curvebook-stats-survival`, `curvebook-stats` | Uniform subtraction & 2-cohort KM reference-cohort / HR direction handling (`EW-A09`), shared `[0.01, 99.99]` confidence-level validation helper (`EW-A14`), tidy Subject-ID pairing (`EW-A11`), ROC pre-specified direction (`EW-A13`), correlation pair modes & listwise handling (`EW-B38`, `EW-B39`), factorial control cell & simple-effects conditioning (`EW-B40`, `EW-B42`). |
| **L2** | `curvebook-fit-models`, `curvebook-fit` | Built-in equation descriptions, usage tips, and representative preview parameter sets (`EW-B44`); required-constant metadata query (`EW-B45`); DSL error offset spans (`EW-B13`). |
| **L2** | `curvebook-chart-core`, `curvebook-chart` | Multi-line title shaping/layout (`EW-B50`), heatmap cell spatial index for $O(1)$ hover hit-testing (`EW-B53`), two-factor tidy categorical summary compilation (`EW-B55`), deterministic equation shape-preview scene (`EW-B44`). |
| **L3** | `curvebook-format-core`, `curvebook-format` | `table.exportCsv` excluded-value modes & header toggle (`EW-A04`, `EW-A05`) plus range slicing and transpose (`EW-B58`); `analysis.exportCsv`/`exportJson` row/column subsetting (`EW-B57`); versioned `preferences.json` fields (`ThemePreference::System`, window geometry, `default_export_dir`, `reopen_previous_projects`) and schema migrations (`MIGRATION_STEPS`, `PREFERENCES_MIGRATION_STEPS`). |
| **L5** | `curvebook-engine` | `Session::execute` commands, undo transactions, DAG edges for multi-table graphs (`EW-B56`), `project.saveCopy`, `project.saveSelectedFamilies`, `project.restoreCheckpointAsCopy`, `project.aggregateResults`, `sheet.batchRename`, `analysis.resimulateNewSeed`, and updated parameter schemas (`docs/commands.md`). |
| **L5** | `curvebook-ui-nav` | `UI_COMMANDS` registry with verified `HeadlessReach`, expanded project-wide search index (`EW-B32`), shared variable/function search matching (`EW-A07`, `EW-B34`, `EW-B46`). |
| **L6** | `curvebook-ui-os`, `curvebook-ui-kit`, `curvebook-ui-egui`, `curvebook-mcp` | Delimited-text copy & optional `.dat`/`.prn` filters (`EW-B20`), OS appearance listener (`EW-B21`), data-grid column resize/auto-fit (`EW-B18`, `EW-B19`), Import Preview type badges & sentinels (`EW-A02`, `EW-A03`), formula overwrite modal/search/autocomplete/caret (`EW-A06`–`EW-A07`, `EW-B12`, `EW-B13`), shared analysis widgets (`ConfidenceLevelControl`, subtraction/reference-cohort direction, role badges, design schematics, `EW-A08`–`EW-A14`, `EW-B34`–`EW-B48`), graph context menus/tooltips/series manager (`EW-B50`–`EW-B56`), Navigator badges & batch rename (`EW-B26`–`EW-B33`), and MCP tool parity. |
| **L7** | `apps/curvebook`, `apps/curvebook-cli` | Window geometry persistence (`EW-B22`), reopen-at-launch (`EW-B29`), CLI subset export flags (`EW-B57`, `EW-B58`) & CLI `aggregate` (`EW-B59`). |

### 5.2 Headless Engine Command & `HeadlessReach` Contract

All document, analysis, transform, and graph mutations MUST route through `Session::execute` (`crates/engine/src/cmd/mod.rs`) and regenerate `docs/commands.md` via `cargo xtask commands`. Every front-end UI command registered in `crates/ui-nav/src/ui_commands/mod.rs` MUST declare an exact `HeadlessReach` variant from `crates/ui-nav/src/ui_commands/types.rs` (`HeadlessReach::Engine(&[...])`, `HeadlessReach::Partial(&[...])`, `HeadlessReach::NeedsWindow`, `HeadlessReach::NeedsOsService`, or `HeadlessReach::EngineGap`, with shipped engine-backed commands never left as `HeadlessReach::EngineGap` and OS-service actions such as native clipboard/print/browser launches classified as `HeadlessReach::NeedsOsService`):

| Command ID | Release Status | Scope / Key Parameters | `HeadlessReach` (`crates/ui-nav/src/ui_commands/types.rs`) |
|---|---|---|---|
| `table.exportCsv` | **Extended (Before 1.0 & After 1.0)** | Before 1.0: `excluded_mode: "marked" \| "blank" \| "plain_value"`, `include_column_titles: bool` (`EW-A04`, `EW-A05`). After 1.0: `row_range?`, `col_range?`, `cell_range?`, `transpose: bool` (`EW-B58`) | `HeadlessReach::Engine(&["table.exportCsv"])` |
| `analysis.exportCsv` / `analysis.exportJson` | **Extended (After 1.0)** | Add `rows?` (indices/ranges/labels), `columns?` (indices/ranges/headers) (`EW-B57`) | `HeadlessReach::Engine(&["analysis.exportCsv", "analysis.exportJson"])` |
| `table.importCsv` / `table.paste` | **Extended (Before 1.0)** | Add `excluded_sentinels: Vec<String>` alongside `missing_sentinels`, explicit per-column `column_roles?` overrides (`EW-A02`, `EW-A03`; optional `.dat`/`.prn` extensions in `EW-B20`) | `HeadlessReach::Engine(&["table.importCsv", "table.paste"])` |
| `table.setCalculatedVariable` | **Extended (Before 1.0)** | Add `overwrite_entered: bool` guard against unintentional entered-data overwrite (`EW-A06`) | `HeadlessReach::Engine(&["table.setCalculatedVariable"])` |
| `project.saveCopy` | **New (After 1.0)** | `{ path, format?: "curvebook" \| "curvebook.d" }` — atomic snapshot without rebinding active path (`EW-B30`) | `HeadlessReach::Engine(&["project.saveCopy"])` |
| `ui.autoFitColumns` | **New (After 1.0)** | Viewport column-width auto-fit with no semantic document-model mutation (`EW-B19`) | `HeadlessReach::NeedsWindow` |
| `graph.setSeries` | **Extended (After 1.0)** | Add/remove/replace/reorder operations and cross-sheet `SeriesSource` bindings (`EW-B52`, `EW-B56`) | `HeadlessReach::Engine(&["graph.setSeries"])` |
| `project.restoreCheckpointAsCopy` | **New (After 1.0)** | `{ checkpoint_id, target_path? }` — opens checkpoint snapshot cleanly without mutating live project (`EW-B27`) | `HeadlessReach::Engine(&["project.restoreCheckpointAsCopy"])` |
| `project.saveSelectedFamilies` | **New (After 1.0)** | `{ sheet_ids[], path }` — closed-family subset export (`EW-B31`) | `HeadlessReach::Engine(&["project.saveSelectedFamilies"])` |
| `sheet.batchRename` | **New (After 1.0)** | `{ sheet_ids[], mode: "prefix" \| "suffix" \| "numbered", text, start_index? }` (`EW-B28`) | `HeadlessReach::Engine(&["sheet.batchRename"])` |
| `analysis.resimulateNewSeed` | **New (After 1.0)** | `{ sheet_id }` — draws fresh JS-safe seed, records it, recomputes (`EW-B49`) | `HeadlessReach::Engine(&["analysis.resimulateNewSeed"])` |
| `table.setSubcolumnTitles` | **Extended (After 1.0)** | Add `shared_across_datasets: bool` across `Xy`, `Column`, `Grouped`, `Nested` (`EW-B15`) | `HeadlessReach::Engine(&["table.setSubcolumnTitles"])` |
| `table.setScientificFormat` | **New (After 1.0)** | `{ sheet_id, target: "x" \| "columns" \| "ranges", enabled: bool }` — display-only scientific notation (`EW-B16`) | `HeadlessReach::Engine(&["table.setScientificFormat"])` |
| `project.aggregateResults` | **New (After 1.0)** | `{ sources[], sheet_title, tab, metrics?, rows?, columns?, workdir_relative }` — multi-file / multi-analysis aggregation (`EW-B59`) | `HeadlessReach::Engine(&["project.aggregateResults"])` |
| `ui.navigator.exportSheet` | **New (After 1.0)** | Sheet-kind export launcher from Navigator context menu orchestrating native file dialog + engine export (`EW-B26`) | `HeadlessReach::Partial(&["table.exportCsv", "analysis.exportCsv", "analysis.exportJson", "result.generateReport"])` |

### 5.3 Schema, Preferences & Migration Discipline

1. **Before 1.0.** Coordinate direction, pairing, reference, ROC and import mapping fields under R38.2. Use sequential migrations for each affected format, preserving historical choices on reopen. Combine compatible changes where practical. Never amend a version already written by a released build. Follow [spec 04](04-1x-compatibility-and-extensibility.md#61-versioned-schema-evolution--conservative-writer-policy).
2. **After 1.0 (`1.x`) additive stability:** Phase B persisted fields (`MathTransformPreset::{Exp2, Power}`, `NormalizeAnchor::OwnColumnMean`, `CorrelationSpec::{pair_mode, missing_handling}`, `FactorialAnovaSpec` control-cell & simple-effects conditioning, two-factor `CategoricalSummary`) MUST use additive optional serialization so existing `1.0` files open identically without mutation; whenever a new serialized variant requires a schema bump, increment `CURRENT_SCHEMA_VERSION`, append to `MIGRATION_STEPS`, add compat fixtures, and regenerate `docs/schemas/*.schema.json` via `cargo xtask schemas`.
3. **Versioned `preferences.json`:** New desktop preferences (`ThemePreference::System`, window geometry, `default_export_dir`, `reopen_previous_projects`) MUST serialize under `PreferencesFile` with `serde(default)` and preserved unknown fields, written exclusively via `curvebook_platform::fs::write_atomic`, and MUST refuse overwriting any `preferences.json` with `format_version > CURRENT_PREFERENCES_VERSION`.
4. **Validation modes:** Live mutations and saves MUST enforce `ValidationMode::Strict`; project loads and external imports MUST use `ValidationMode::Normalize` ("truncate and warn, never reject" for non-structural metadata).

### 5.4 Localization & Accessibility Contract

- **Zero hardcoded UI strings:** Every new label, badge tooltip, warning message, equation description/tip, and `disabled_reason` MUST be added to `crates/i18n/locales/catalog.tsv` (and verified via `cargo xtask ci quick`), preserving room for 2×–3× translation expansion (`DP3`).
- **Accessibility checklist (`I9.1`–`I9.6`):**
  - Every role badge (`EW-B25`), analyzable-table badge (`EW-B33`), and schematic preview (`EW-B35`, `EW-B37`) MUST pair graphics with explicit AccessKit labels (`I9.2`).
  - Disabled controls (e.g., `Run Fit` with blank required constant, `EW-B45`) MUST expose `disabled_reason` (`I9.3`).
  - Formula overwrite modal, autocomplete list, and batch-rename dialog MUST trap focus properly and restore focus on `Escape` (`I9.1`).
  - Caret-to-error jumps (`EW-B13`) and new-seed re-simulations (`EW-B49`) MUST emit `Live::Polite` status announcements (`I9.4`, `I9.6`).

---

## 6. Verification & Oracle Plan

No capability in this specification is considered done until its matching automated verification tier passes with zero warnings (`AGENTS.md` §3).

### 6.1 Numerical & Statistical Oracles (`D1`)

Every calculation introduced or extended in L2 crates MUST cite a textbook/peer-reviewed source (`cargo xtask citations`), test degenerate inputs (`NaN`, `±Inf`, empty, zero variance, singular/rank-deficient cells, $n = 0$ / $n = 1$), and validate against pinned external R/Python reference oracles:

| Capability | Oracle Verification Target | Tolerance & Edge Cases |
|---|---|---|
| **Subtraction & survival reference-cohort direction (`EW-A09`)** | R `t.test` / `wilcox.test` / `emmeans` contrasting `B - A` vs `A - B`, plus 2-cohort KM Mantel–Haenszel & log-rank HR orientation (`Treatment / Control` vs `Control / Treatment`) | `<= 1e-12` relative agreement; exact sign reversal on difference and reversed CI bounds; ratio/HR inversion `1/r` and inverted CI bounds with unchanged two-sided log-rank / Gehan–Breslow–Wilcoxon *P*. |
| **Decimal confidence levels (`EW-A14`)** | R `t.test(..., conf.level = 0.999)` / `confint` at `90%, 95%, 99.5%, 99.9%` | `<= 1e-10` relative agreement across supported tests, column and row statistics and curve fits. Require rejection of `< 0.01` and `> 99.99` (including `0` and `100`) via the shared validation helper matching `01` `SC-B2.12`. |
| **Exact binomial $p_0$ (`EW-A10`) & GoF (`EW-A12`)** | R `binom.test(x, n, p = p0)` and `chisq.test(obs, p = exp_prop)` | `<= 1e-12` agreement; non-uniform $p_0 \in \{0.1, 0.25, 0.75\}$ and unequal expected counts/percentages. |
| **Tidy Subject-ID pairing (`EW-A11`)** | R `t.test(y ~ g, paired = TRUE)` on shuffled longitudinal data | Identical statistic/CI regardless of row permutation; explicit error on duplicate `(subject, group)`; exact dropped-incomplete-subject count. |
| **ROC pre-specified direction (`EW-A13`)** | R `pROC::roc(..., direction = "<" / ">")` | `<= 1e-12` AUC & DeLong/Newcombe CI agreement; verified non-flipping when observed AUC `< 0.5`. |
| **Correlation pair modes & listwise (`EW-B38`, `EW-B39`)** | R `cor(..., use = "pairwise.complete.obs" / "complete.obs")` + `p.adjust` | `<= 1e-12` agreement; listwise matrix verified positive-semidefinite; multiplicity family size equals exact selected pair count. |
| **Factorial control cell, simple effects & Fisher LSD (`EW-B40`, `EW-B42`, `EW-B43`)** | R `emmeans` (`trt.vs.ctrl`, simple effects subset, `adjust = "none"`) | `<= 1e-10` agreement; Fisher LSD verified to report marginal CIs and exact $m \cdot \alpha$ expected false positives. |
| **Transforms (`Exp2`, `Power K`, `OwnColumnMean`, `EW-B01`–`EW-B08`)** | Exact analytical / Python `numpy` reference including error propagation | `<= 1e-12` values; domain errors produce `Empty` + warning; `OwnColumnMean` records per-column divisor & `SPA18` caveat. |
| **ROUT `Q` & `1/X` weighting (`EW-B47`, `EW-B48`)** | Existing `crates/fit` pinned oracles across $Q \in \{0.1\%, 1\%, 5\%\}$ and $w_i = 1/X_i$ | Matches headless engine results bit-for-bit; verified refusal/handling at $X = 0$. |
| **Re-simulate with new seed (`EW-B49`)** | Deterministic seed replay test | `project.recalculate` produces bit-identical output; `analysis.resimulateNewSeed` changes seed (`1..=2^53−1`), persists it, and replays identically after save/reopen. |

### 6.2 Hostile-Input `proptest!`, Persistence & Sandbox Verification

- **Hostile CSV/TSV & sentinel `proptest!` (`crates/format-core`, `crates/transform`):** Fuzz malformed quotes, mixed CRLF/LF, embedded NULs, invalid UTF-8 `.txt`/`.dat`/`.prn` files, conflicting missing/excluded sentinel tokens, extreme decimal/thousands separators, and wide tables up to caps — asserting zero panics (`AGENTS.md` §1) and strict `R36.8` non-coercion on text/categorical columns.
- **Hostile formula & DSL offset `proptest!` (`crates/transform-core`, `crates/transform-formula`, `crates/fit-models`):** Fuzz multi-byte Unicode identifiers, malformed syntax, deep nesting, and empty/multiline inputs — asserting every error span maps to a valid UTF-8 character boundary within the source string (`EW-B13`).
- **Atomic writes & schema safety (`crates/format`, `crates/platform`, `apps/curvebook`):**
  - Verify `project.saveCopy`, `project.saveSelectedFamilies`, and `preferences.json` use atomic temp-file + rename and never truncate an existing file on injected write failure.
  - Verify `project.saveCopy` leaves active path, dirty state, and recovery journal completely unchanged (`EW-B30`).
  - Verify refusal (`FormatError::UnsupportedSchemaVersion`) when targeting any file with `version > CURRENT`.
  - Verify round-trip `open -> save -> reopen` compat fixtures for all new `VersionStep` migrations.
- **CLI sandbox & determinism (`apps/curvebook-cli`):** Verify `curvebook-cli aggregate` (`EW-B59`) and subset `export` (`EW-B57`, `EW-B58`) reject `..` traversal and escaping symlinks outside `--workdir` with `CliError::PathEscape` (exit code `2`), emit bit-identical CSV/TSV/JSON across repeated runs, and preserve full IEEE-754 precision (`SP1.6`).

### 6.3 Five-Stage Human-Path GUI Workflows (`WorkflowRun`), AccessKit & Localization

Every new or changed desktop surface MUST add or extend tests inside its crate's canonical integration suite (`tests/*_suite/main.rs`) covering real human-path interactions (`WorkflowRun` — never `--control` or direct command shortcuts alone):

1. **Grid & Import workflows:** Drag-resizing single and multi-selected columns, double-click & whole-table auto-fit, `.txt`/`.dat`/`.prn` import preview type override + missing/excluded sentinel mapping, and CSV export with `Blank` / `PlainValue` / no-header options.
2. **Formula & Analysis workflows:** Overwrite-entered-column warning (testing both **Create New Column** and **Overwrite** + Undo), syntax-error caret jump on Unicode formulas, variable search + autocomplete keyboard selection, decimal confidence level (`99.9%` within `[0.01, 99.99]`), subtraction direction flip, tidy Subject-ID paired test, two-way ANOVA column factor name, goodness-of-fit expected counts, ROC direction non-flipping, and required-constant prompt blocking submission until resolved.
3. **Graph & Project workflows:** Heatmap hover tooltip readout, object-targeted canvas context menus, multi-line canvas title editing, multi-table series addition + Family pane lineage verification, `Save a Copy`, `Save Selected Families`, batch sheet rename, and project-wide search on colour tags/Info notes/graph text.
4. **AccessKit & cross-locale verification:** Capture `ui_screenshot` paired with `ui_inspect` on every modified modal/panel/canvas to verify `I9.1`–`I9.6` roles, labels, focus trapping, `disabled_reason`, and `Live::Polite` announcements, and run cross-locale (`en` vs `de`) geometry checks to ensure zero clipping, overflow, or alignment drift (`R36.9`).
