# 04 — 1.x Compatibility, Headless-First Architecture & Extensibility Specification

> **Normative engineering specification (Tier 3 internal).** This document defines CurveBook's `1.0` stability freeze boundary, the headless-first vs. desktop UI boundary, named analysis template and preference discipline, committed `1.x` extensibility tracks, roadmap reconciliation notes, and schema forward-evolution verification gates. It is written to be implemented directly in a fresh engineering session without external context.

**Scope:** **25** committed unique capabilities (**0 Before 1.0 (`Pre-1.0`)**, **25 After 1.0 (`1.x`)**, `CE-B01`–`CE-B25`: `17` Core · `6` Advanced · `2` Consolidate), plus the headless-first preservation boundary and consolidated shared abstractions governing `1.x` extensibility. *(Grayscale `.docx`/`.pptx` export is canonically owned by [`03-scientific-figure-essentials.md`](03-scientific-figure-essentials.md) and cross-linked from [§4.3.5](#435-colour-mode-selection-for-docx-and-pptx-exports) without double-counting.)*

**Normative language:** The key words **MUST**, **MUST NOT**, **REQUIRED**, **SHOULD**, **SHOULD NOT**, and **MAY** follow RFC 2119 and RFC 8174.

**Governing project specifications:** [`AGENTS.md`](../../AGENTS.md), [`docs/file-formats.md`](../file-formats.md), [`docs/clean-room.md`](../clean-room.md), [`docs/design-philosophy.md`](../design-philosophy.md) (`DP1`–`DP7`), [`docs/statistical-philosophy.md`](../statistical-philosophy.md) (`SP1`–`SP11`), [`docs/figure-design.md`](../figure-design.md) (`F1`–`F6`), [`docs/interface-design.md`](../interface-design.md) (`I1`–`I13`, `U1`–`U13`), and [`docs/ROADMAP.md`](../ROADMAP.md).

---

## 1. Overview & 1.0 Stability Freeze Contract (`R14.9`)

CurveBook operates under a two-phase compatibility contract separating `0.x` stabilization from `1.x` longevity:

- **Before `1.0` (`Pre-1.0` / `0.x`):** Additive `.curvebook` schema bumps (`CURRENT_SCHEMA_VERSION`, currently `17` in `crates/doc/src/error.rs`), curated everyday desktop workflow completions, `SP*`/`VP*` `MUST` closures, and deliberate statistical or visual default locks remain permitted prior to the `v1.0.0-rc.1` schema and defaults freeze. Newer binaries MUST migrate all earlier `0.x` archives forward sequentially; older binaries MUST refuse newer schemas cleanly with `FormatError::UnsupportedSchemaVersion`.
- **`1.0` Freeze & `1.x` Stability Contract (`After 1.0`):** Starting at `v1.0.0-rc.1` and continuing across every `1.x` minor and patch release:
  1. **Universal backward read compatibility:** Every `1.x` release MUST open and migrate every `.curvebook`, `.curvebook.d/`, `.cbtemplate`, `.cbplate`, `preferences.json`, `ops.journal`, and `curvebook.batch.v1` file produced by `v1.0.0` or earlier releases (`docs/file-formats.md` §2).
  2. **Conservative schema evolution (no gratuitous schema bumps):** `1.x` releases MUST NOT bump `CURRENT_SCHEMA_VERSION` for non-persisted UI state, transient computations, or independent sidecar formats, and SHOULD batch additive persisted `.curvebook` changes deliberately rather than bumping on every minor release. The archive writer currently writes `CURRENT_SCHEMA_VERSION` (`crates/format-core/src/archive/io.rs`); automatic downgrade writing to older schema versions is NOT mandated unconditionally and remains prototype-gated per [§6.1](#61-versioned-schema-evolution--conservative-writer-policy).
  3. **Saved results and figures never shift silently (`SP4.3`, `SP8.1`, `F2.11`):** Opening a saved project in any `1.x` release MUST preserve its stored results, executed statistical method, figure style profile, and visual geometry. New statistical or visual defaults apply solely to newly created analyses or graphs.
  4. **No silent overwrite of newer files:** No `1.x` binary MAY overwrite an on-disk `.curvebook`, `.cbtemplate`, `.cbplate`, `preferences.json`, or sidecar file whose persisted format version exceeds the running binary's `max_supported` version.

### 1.1 Before `1.0` vs. After `1.0` Release Boundary & Delivery Roles

> [!IMPORTANT]
> **No Time-Horizon Estimates (Binary `Before 1.0` vs. `After 1.0` Only) & Delivery Role Framing:** These specifications never estimate calendar time, effort, or release velocity. Every committed capability is classified strictly on a binary release boundary — **Before 1.0** (`Pre-1.0`) or **After 1.0** (`1.x`) — paired with its delivery role:
> - **Proposed `Before 1.0` Candidates (`Pre-1.0`) consist strictly of `Release Blockers` + `Foundations`:**
>   - **`Release Blockers`:** Scientific-correctness defects, `SP*`/`VP*` `MUST` closures, non-coercion guarantees (`R36.8`), data-loss/crash fixes, and curated everyday desktop workflow blockers that must not ship broken in `v1.0.0`.
>   - **`Foundations`:** The `1.0` `.curvebook` schema baseline, statistical and visual default locks (`SP4.2`/`SP4.4`/`SP8.4`, `UnifiedV1`, `F4.1`), and forward-compatibility hooks that cannot shift silently after `1.0` without breaking saved projects (`SP4.3`, `F2.11`).
> - **After `1.0` (`1.x`) consists of `Enhancements`:** Additive capabilities, extensibility tracks, and `R24.2`-deferred features that build on the frozen `1.0` foundation without altering locked defaults or breaking `1.x` compatibility (all **25** capabilities owned by this specification, `CE-B01`–`CE-B25`, are `After 1.0` `Enhancements`).
>
> Release timing remains solely a maintainer decision and never determines whether a capability belongs before or after `1.0`.

**Prospective Specification Scope (No `ROADMAP.md` Edits in This PR):** `docs/specs/` defines clean-room prospective specifications only and does **NOT** modify [`docs/ROADMAP.md`](../ROADMAP.md) in this PR. The `Before 1.0` scope summarized below represents **Proposed `Before 1.0` Candidates** across `01`–`03`; adopting those proposed `Before 1.0` items into `R14.9` and reconciling `R34.6`, `R34.7`, `R24.1`, and `R24.2` ([§5](#5-roadmap-reconciliation-notes)) will be executed in a dedicated follow-up `ROADMAP.md` PR.

`R14.9`'s `1.0` gate is defined strictly by **functional, correctness, schema, and default-behaviour readiness** — never by calendar or release-velocity projections. The table below aligns `04` with the **Proposed `Before 1.0` Candidates** (`Release Blockers` + `Foundations`) and `After 1.0` (`Enhancements`) sets across [`01-scientific-correctness-and-reporting.md`](01-scientific-correctness-and-reporting.md), [`02-everyday-desktop-workflows.md`](02-everyday-desktop-workflows.md), and [`03-scientific-figure-essentials.md`](03-scientific-figure-essentials.md):

| Boundary | Delivery Role | Scope | Normative Requirement |
|---|---|---|---|
| **Proposed `Before 1.0` Candidates** (`Pre-1.0`) | `Release Blocker` + `Foundation` | Correctness bugs, `SP*`/`VP*` `MUST` closures & default locks (`01`, `03`, proposed for `R14.9`) | Close freeze-critical statistical and visual correctness defects, lock the `1.0` `.curvebook` schema baseline, lock statistical defaults (`SP4.2` Welch-first, `SP4.4` Greenhouse–Geisser, `SP8.4` FWER follow-ups), lock visual honesty/figure defaults (`UnifiedV1`, `PaletteId::Curvebook`, `F4.1` points + mean + 95% CI, numeric *P*-value labels, `VPD4`/`VPD5`/`VPD8`/`VP4.4`/`VP4.9`/`VP8.1`/`SP7.4`/`SP8.6` `MUST` closures), and enforce non-coercion guarantees (`R36.8`). |
| **Proposed `Before 1.0` Candidates** (`Pre-1.0`) | `Release Blocker` | Selected everyday desktop gaps (`02`, `R34.6`–`R34.8`, proposed for `R14.9`) | Close the curated everyday desktop workflow gaps proposed under `Before 1.0` in [`02-everyday-desktop-workflows.md`](02-everyday-desktop-workflows.md) (core table edits in `R34.8` are landed; triage remaining `R34.6`–`R34.7` items strictly under `DP2.5`/`U13`, excluding headless-only and retired items per [§5](#5-roadmap-reconciliation-notes)). |
| **Proposed `Before 1.0` Candidates** (`Pre-1.0`) | `Foundation` | `1.0` forward-compatibility hooks | Verify `TableFormatMetadata::{x_zero_date, x_time_display}`, `XColumnMode::DateOrElapsedTime`, `CellParseMode::LiteralText` non-coercion, `PreferencesFile::extra` unknown-field preservation, and `FormatError::UnsupportedSchemaVersion` refusal on `CURRENT + 1`. |
| **Proposed `Before 1.0` Candidates** (`Pre-1.0`) | `Release Blocker` | Known `1.0` limits & RC readiness (`R10.24`, `R14.9`) | Document `R30.9` (macOS Finder double-click delegate) as a known `1.0` limitation unless a safe upstream `winit`/`eframe` hook lands first; complete `R10.24` cross-OS desktop QA and `R14.9` real-lab RC verification with zero open P0/P1 data-loss, crash, or numerical-correctness defects before tagging `v1.0.0`. |
| **After `1.0`** (`1.x`) | `Enhancement` | `R24.2`-deferred additive features (`02`, `03`) & committed `1.x` extensibility tracks (`04`, `CE-B01`–`CE-B25`, [§3](#3-named-analysis-templates--preference-discipline)–[§4](#4-1x-committed-extensibility-specifications)) | Additive capabilities that do not alter the `1.0` schema or statistical/visual default freeze — including `R24.2`-deferred desktop and CLI features moved cleanly to `After 1.0` in `02`–`03` (`GraphSheet` freezing, shared layout legends & bulk panel resize, custom palette editor with live CVD simulation, direct legend dragging, and multi-file CLI aggregation) alongside this specification's **25** committed `After 1.0` capabilities (`CE-B01`–`CE-B25`): named analysis/method templates & shareable lab template library, portable equation-group files, typed civil dates & elapsed-time handling (zero `chrono`), progressive desktop interaction-formula builder, `.xlsx` workbook export, export preflight Minor/Critical severity, graceful damaged-`InfoSheet` native recovery, explicit dynamic tokens & opt-in export provenance metadata, hooked reference lines/extra ticks, unified sensitivity comparison framework, unified figure-style cascade, project-wide link manager, and tidy 2-factor aggregated heatmaps. |

### 1.2 Requirement Inventory Table (`After 1.0` / `1.x`: `CE-B01`–`CE-B25`)

All **25** capabilities owned by this specification belong strictly to **After 1.0 (`1.x`)** (`Enhancement`; **0 Before 1.0**, **25 After 1.0**: `17` Core · `6` Advanced · `2` Consolidate). Every ID below maps 1:1 to a tagged normative requirement in [§3](#3-named-analysis-templates--preference-discipline)–[§4](#4-1x-committed-extensibility-specifications).

| ID | Capability | Verdict | Section | Roadmap / Status |
|---|---|---|---|---|
| `CE-B01` | `.cbtemplate` template metadata (`TemplateMetadata`: `title`, `category`, `description`, `instructions`, `help_topic`) & mandatory privacy/data stripping (`strip_project_data_for_template`) | `Core` | [§3.2](#32-named-analysis--method-templates-cbtemplate-sheetapplypipeline--optional-cbmethod) | `R24.2` · `partial` |
| `CE-B02` | Named analysis & method application onto an open `DataSheet` via `.cbtemplate` + `sheet.applyPipeline` (replacing invisible per-analysis `Save as Default`, with archetype validation, role remapping, self-contained provenance & atomic undo) | `Core` | [§3.2](#32-named-analysis--method-templates-cbtemplate-sheetapplypipeline--optional-cbmethod) | `R24.2` · `partial` |
| `CE-B03` | Consolidate shared example templates & starter `InfoSheet` / default info constants into `.cbtemplate` (retiring hidden starter-info preferences & duplicate example galleries) | `Consolidate` | [§3.2](#32-named-analysis--method-templates-cbtemplate-sheetapplypipeline--optional-cbmethod) | `R24.2` · `missing` |
| `CE-B04` | Welcome Hub & New File template discovery across Built-in Starters, Personal Templates & bounded read-only Shared Lab Template folders (`preferences.json`) with metadata/instructions preview | `Core` | [§3.2](#32-named-analysis--method-templates-cbtemplate-sheetapplypipeline--optional-cbmethod) | `R24.2` · `missing` |
| `CE-B05` | Shareable user-defined equation groups (`.cbeqgroup` v1 format, `userEquation.exportGroup` & validated `userEquation.importGroup` with collision policy) | `Advanced` | [§3.3](#33-shareable-user-defined-equation-groups-cbeqgroup) | `R24.2` · `missing` |
| `CE-B06` | Vetted OS-free pure-Rust civil-date crate (`time` or `jiff`, zero `chrono`) & persisted typed cell/column model (`CivilDate`, `ElapsedDuration`, `InvalidDate { raw }` with `?` glyph & missing accounting, `XColumnMode::CivilDates`/`ElapsedTime`, `VariableRole::Date`/`ElapsedTime`) | `Core` | [§4.1.1–§4.1.2](#411-dependency-licensing--os-free-core-contract) | `new` · `missing` |
| `CE-B07` | Explicit `DateOrder` (`Iso`, `Dmy`, `Mdy`) parsing with strict non-coercion (`R36.8`), ambiguous-date import warnings & two-digit year safeguards | `Core` | [§4.1.3](#413-parsing--strict-non-coercion-dp4-r368) | `new` · `missing` |
| `CE-B08` | Direct `HH:MM:SS.sss` / `MM:SS.sss` elapsed-time cell entry & clipboard paste via unified pure-Rust duration parser | `Core` | [§4.1.3](#413-parsing--strict-non-coercion-dp4-r368) | `new` · `partial` |
| `CE-B09` | Date X origin ($d_0$) & `DateOffsetUnit` (`Days`, `Weeks`, `Years365_25`, `Years365`) coordinate conversion for regression, curve fitting & interpolation with provenance reporting | `Core` | [§4.1.4](#414-fitting-date-arithmetic-transforms--survival-startend-dates) | `new` · `missing` |
| `CE-B10` | Date-to-Number transform (`ConvertDateToNumber`) & pure-Rust civil-date difference formulas (`DATEDIFF_DAYS`, `DATEDIFF_WEEKS`, `DATEDIFF_YEARS`) | `Core` | [§4.1.4](#414-fitting-date-arithmetic-transforms--survival-startend-dates) | `new` · `missing` |
| `CE-B11` | Survival start-date and end-date input mode (`SurvivalTimeInputMode::StartEndDates`) with negative-duration (`end < start`) validation diagnostic & exclusion | `Core` | [§4.1.4](#414-fitting-date-arithmetic-transforms--survival-startend-dates) | `new` · `missing` |
| `CE-B12` | Calendar-date axis formatting (`TickLabelFormat::CalendarDate`) with natural calendar-boundary tick placement & configurable starting date (`origin_date` / `first_tick_date`) | `Core` | [§4.1.5](#415-calendar-date--elapsed-time-axes-f28-f33-f35) | `R24.1` · `missing` |
| `CE-B13` | Elapsed-time axis formatting (`TickLabelFormat::ElapsedTime`) with sexagesimal base-60 / base-24 tick placement | `Core` | [§4.1.5](#415-calendar-date--elapsed-time-axes-f28-f33-f35) | `R24.1` · `missing` |
| `CE-B14` | Progressive desktop custom formula & interaction builder under `Advanced` disclosure (Active Terms list, 2-/3-way interaction picker with "Add all 2-way interactions", transform terms `x²`/`x³`/`√x`/`ln`/`log₁₀`, explicit intercept toggle) | `Advanced` | [§4.2](#42-progressive-1x-model-formula--interaction-builder) | `R23.3` · `partial` |
| `CE-B15` | Structurally nested comparison-model subset picker inside the formula builder (guaranteeing valid nesting for Extra-SS *F* and deviance LRT) | `Advanced` | [§4.2](#42-progressive-1x-model-formula--interaction-builder) | `R23.3` · `missing` |
| `CE-B16` | Pure-Rust `.xlsx` workbook export (`crates/format-xlsx`, `project.exportXlsx` / `sheet.exportXlsx`, full-precision IEEE-754 cells & formula-injection neutralization) | `Core` | [§4.3.1](#431-pure-rust-xlsx-workbook-export-cratesformat-xlsx) | `new` · `missing` |
| `CE-B17` | Export compatibility preflight severity classification (`ExportIssueSeverity::{Minor, Critical}`) in preflight UI modals & JSON `ExportReport` | `Core` | [§4.3.2](#432-export-compatibility-preflight-severity-classification-minor-vs-critical) | `new` · `partial` |
| `CE-B18` | Graceful recovery of native `.curvebook` / `.curvebook.d/` projects with a damaged `InfoSheet` (typed recovery warning, stale-hook cleanup & dirty unsaved-recovery state) | `Core` | [§4.3.3](#433-graceful-recovery-of-native-projects-with-a-damaged-infosheet) | `new` · `missing` |
| `CE-B19` | Explicit user-authored dynamic file/sheet tokens (`FileConstantKind::SaveDate` `{{file:save_date}}`, `FileConstantKind::SheetName` `{{file:sheet_name}}`) | `Core` | [§4.3.4](#434-export-provenance-metadata--dynamic-tokens) | `new` · `partial` |
| `CE-B20` | Strictly opt-in export provenance metadata (`ExportProvenanceOptions`, OFF by default for privacy & `VP7.1` byte-determinism; basename-only when enabled) | `Advanced` | [§4.3.4](#434-export-provenance-metadata--dynamic-tokens) | `new` · `missing` |
| `CE-B21` | Unified reference-line & extra-tick primitive (`AxisAnchorValue::{Fixed, Hooked}`) hooking `AdditionalTick` and `AxisThreshold` coordinates to live `HookSource` results or `InfoSheet` constants | `Advanced` | [§4.4.1](#441-unified-reference-line--extra-tick-primitive) | `R24.1` · `partial` |
| `CE-B22` | Unified read-only, non-persisted Analysis Sensitivity Comparison framework (`SensitivityComparisonReport`, async cancellable worker & `methods-report` integration backing `R26.12` / `SP5.4`) | `Advanced` | [§4.4.2](#442-unified-analysis-sensitivity-comparison-framework-sp54) | `R26.12` · `missing` |
| `CE-B23` | Unified Figure-Style Cascade & consolidated graph shape/aspect preference inside reusable `FigureStyle` presets (retiring standalone global graph-shape preferences) | `Consolidate` | [§4.4.3](#443-unified-figure-style-cascade) | `R24.4` · `partial` |
| `CE-B24` | Unified Project Link Manager (Go to Source, Link Properties, Update Now, Relink, Unlink) with read-only external-file change notification & explicit-only refresh | `Core` | [§4.4.4](#444-unified-project-link-manager--explicit-external-change-notification) | `new` · `partial` |
| `CE-B25` | Unified 2-factor & grouped heatmap aggregation selector (`HeatmapCellStatistic` including `Count` & `Proportion`) | `Core` | [§4.4.5](#445-unified-2-factor--grouped-heatmap-aggregation-selector) | `R24.1` · `missing` |

---

## 2. Headless-First vs. Desktop Boundary Architecture

CurveBook enforces a strict **headless-first** architecture (`AGENTS.md` §3): every document, table, analysis, graph, and layout mutation routes through `curvebook-engine` (`Session::execute`), is registered in `crates/engine/src/cmd/mod.rs` (`cmd::registry()`), and is reachable through `curvebook-cli` and `curvebook-mcp`.

### 2.1 Core Architectural Invariant

**An existing engine, CLI, or MCP capability MUST NOT automatically receive a desktop GUI control.**

Exposing every engine parameter in desktop menus, inspectors, or dialogs degrades routine scientific work through visual scanning cost, choice overload, and maintenance bloat (`DP2.5`, `U13`). Conversely, omitting specialist parameters from the headless engine breaks reproducible batch pipelines, MCP automation, and `.prism`/`.pzfx` round-trip fidelity.

Every capability MUST be assigned to exactly one of three exposure tiers via the [`U13` complexity review](../interface-design.md#114-complexity-review-u13):

| Exposure Tier | When to Assign | Normative UI & Engine Requirements |
|---|---|---|
| **Desktop Primary** | High-frequency scientific task or consequential study-design fact the scientist must choose (`DP2.5` §2–§3). | First-class desktop control in predictable location (`DP2.1`–`DP2.2`), backed by `cmd::registry()` and `UI_COMMANDS` (`HeadlessReach::Engine` or `Partial`). |
| **Desktop Advanced Disclosure** | Defensible specialist workflow with recurring bench demand that would clutter default dialogs (`DP2.4`). | Placed inside a collapsed `Advanced` section or secondary tab; MUST display an active-modification indicator when non-default values are set (`DP2.5` §3); backed by `cmd::registry()`. |
| **Headless-Only (Engine / CLI / MCP)** | Specialist batch orchestration, low-frequency diagnostic matrices, legacy/interchange fidelity knobs, or overrides that conflict with CurveBook's visual/statistical defaults (`F2.1`, `F4.1`, `F4.10`, `F4.15`, `SP6.5`, `VP8.7`). | MUST remain fully typed, validated, documented in `docs/commands.md` (`cargo xtask commands`), and reachable via `Session::execute`, `curvebook-cli`, and `curvebook-mcp`. MUST NOT be added to desktop dialogs/inspectors unless a future `U13` review documents concrete user demand and neutral impact on routine tasks. When a saved project opened on desktop contains a headless-only setting, desktop editing of unrelated fields MUST preserve that setting untouched (`SP4.3`, `F2.11`). |

### 2.2 Headless-Only Preservation Matrix

The following capability families MUST be preserved and maintained in `curvebook-engine`, `curvebook-cli`, and `curvebook-mcp` with clean typed schemas and zero regression, while remaining **excluded from desktop GUI chrome**:

#### 2.2.1 Graph Formatting & Specialist Chart Variants

| Domain | Preserved Headless Capability | Rationale for Keeping Off Desktop |
|---|---|---|
| **Colour & contrast overrides** | Raw RGB/hex colours on drawing objects; per-dataset bar border colours; box border colours & decorative fill patterns; per-group violin border/median/quartile stroke overrides; per-series symbol border colour & width; custom single-hue heatmap ramps; custom greyscale endpoint overrides; translucent heatmap colormaps. | Desktop enforces curated palettes (`VP5.1`), perceptual sequential lightness ramps (`F4.10`), crisp stroke roles (`F2.2`), and automatic ink-edge contrast (`F2.5`, `F4.12`, `F4.15`). |
| **Geometry & typography fidelity** | Standalone graph-sheet proportional resize scaling text and symbols; hiding group centre lines; vertical Y dataset nudging; mixing incompatible plot styles across columns in the same graph. | Layout panels already scale proportionally; standalone text scaling breaks print typography (`F2.1`). Desktop keeps visible centre summaries (`F4.1`), permits only horizontal X nudging (vertical Y offsets distort plotted values under `VP2.1`/`F5.1`), and keeps column encodings comparable (`F1.3`). |
| **Trace & distribution variants** | Area fill under/above XY connecting lines (including patterns and semi-transparent fills); per-dataset confidence-band line styling; staircase/step connecting lines on XY graphs; aligned (non-staggered) replicate dot layouts; untruncated nested violins and full-tail KDE violin extensions. | Desktop defaults to honest data-bound violins (`VP8.7`, `VP4.5`), deterministic beeswarm points (`F4.1`), and clean dashed/shaded confidence band toggles (`F2.2`), while engine commands preserve CLI and `.prism`/`.pzfx` fidelity. |

#### 2.2.2 Transforms & Specialist Presets

- **Probit transform preset:** Remains available in `curvebook-transform` and engine commands while desktop Transform dialogs expose the primary logit preset (`DP2.5`, `U13`).
- **Live `HookSource` constant linking inside transforms:** Remains supported in engine transform specs (`crates/doc/src/analysis.rs` `visit_hooks`) while desktop keeps explicit info-constant snapshots to avoid hidden cross-sheet fragility (`DP2.5`, `U13`).
- **Hill linearising transform with user-supplied maximum:** MUST remain headless-only (and strictly display-only if plotted, never a parameter-fitting workflow) so desktop workflows continue guiding scientists to fit raw nonlinear Hill dose–response models (`SP6.5`, `SPA22`).

#### 2.2.3 Multivariate & PCA Optional Diagnostic Matrices

- **Clustering details:** Desktop reports selected-solution centroids and cluster sizes; per-variable sums of squares remain accessible via engine/CLI commands (`DP2.5`, `U13`).
- **PCA optional intermediate matrices:** Desktop PCA sheets stay focused on eigenvalues, loadings, scores, and core plots. Optional switches emitting variable contribution matrices, signed variable–component correlation matrices (alongside `Cos²`), input-variable correlation/covariance matrices, and standardized/centered input tables MUST remain headless-only (`DP2.5`, `U13`).

#### 2.2.4 Survival & Cox PH Specialist Batching & Diagnostics

- **Batch multi-endpoint & combinatorial grouping:** Desktop Kaplan–Meier covers a single primary time/event/cohort setup with all-pairs and versus-control comparisons. Multi-endpoint batch survival curves, separate log-rank tests per event variable, multi-factor grouping level combinations, and custom selected-pair subsets remain headless (`DP2.5`, `SP8.4`, `SP8.6`).
- **Cox PH prediction & residual matrices:** Desktop exposes survival curves for basic profiles, proportional-hazards tests, and primary residual plots. Per-subject tables (linear predictor, hazard ratio, hazard, survival probability), zero-baseline covariate overrides (desktop holds unspecified covariates at sample mean / reference level per `SP4.1`), arbitrary custom time-grid predictions, labelled custom prediction profile modals, and covariate-by-covariate / redundant deviance & martingale residual plot matrices remain headless (`DP2.5`, `U13`).

#### 2.2.5 Power, Synthetic Data Simulation & Monte Carlo Execution

- **CurveBook is NOT a desktop Monte Carlo studio.** Full repeated-analysis Monte Carlo orchestration (`AnalysisKind::MonteCarloSimulation`) — running from an existing result sheet, tabulating curve-fit parameter distributions and skewness, recording weighting-scheme comparison metrics, tabulating simulated *P*-value distributions, ignoring flagged fits, setting iteration counts, choosing tracked scalar outputs, defining value/range hit criteria, reporting hit fractions with confidence intervals (`SP1.1`), and emitting hits/non-hits/all tables — MUST remain headless in `curvebook-monte-carlo`, `curvebook-engine`, `curvebook-cli`, and `curvebook-mcp`.
- **Specialized data simulation parameters:** Desktop simulation covers standard Gaussian/relative/Poisson XY scatter and core column means/row counts. 2×2 contingency table simulation (sample size, row/column titles, probabilities), synthetic outlier injection, custom simulated column titles, and linking simulated column means to upstream analysis results remain headless (`DP2.5`, `U13`).

#### 2.2.6 Batch Automation & Headless Command Streams

- **Headless CLI & batch manifests (`curvebook-cli`, `curvebook.batch.v1`):** Silent/invisible execution, ephemeral no-preferences mode (`CURVEBOOK_NO_PREFS=1`, optional `--no-prefs` flag), sheet/tab targeting, recalculate-all, rename, structured JSON logging, inline data/info-constant insertion at anchor cells, comment lines in command streams, linked-file import with transpose, multi-file column-offset imports, template open/import/save batching, graph/axis/palette/layout-grid configuration, table/family duplication, replicate-count/range-clear/dataset-delete mutations, and raster/vector/multi-page PDF exports MUST stay headless with zero desktop scripting-studio chrome (`design-philosophy.md` §1.2, `DP1`, `DP2.5`).
- **Explicit exclusions:**
  - **No silent physical printer spooling:** Headless automation MUST export PDF/SVG/raster files rather than invoking OS print spoolers silently.
  - **No update checks:** Any auto-update or update-check flag is permanently forbidden (`AGENTS.md` §1 zero-egress rule).
  - **No proprietary script loop engine or loop-number variables:** Looping over numbered files and constructing output filename templates belong in external caller shells/Python scripts invoking `curvebook-cli` or `curvebook-mcp`. Safe file/sheet metadata tokens consolidate into [§4.3.4](#434-export-provenance-metadata--dynamic-tokens).

### 2.3 Registry, MCP & `HeadlessReach` Invariants

1. Every capability in §2.2 MUST have a typed parameter struct in `crates/engine/src/cmd/`, strict `ValidationMode::Strict` validation, deterministic JSON schema documentation regenerated via `cargo xtask commands`, and MCP tool exposure via `curvebook-mcp`.
2. Every desktop UI command in `crates/ui-nav/src/ui_commands/mod.rs` (`UI_COMMANDS`) MUST declare an accurate `HeadlessReach` (`Engine`, `Partial`, `NeedsWindow`, `NeedsOsService`, or `EngineGap`). Moving a capability to Headless-Only removes its desktop menu/dialog entry without removing its `cmd::registry()` command.
3. Opening and re-saving a project containing any §2.2 headless-only setting from the desktop app MUST preserve every headless-only field byte-equivalently (verified by untouched-dialog preservation tests in `crates/ui-egui/tests/ui_shell_suite/untouched_dialogs_stats/`).

---

## 3. Named Analysis Templates & Preference Discipline

Scientific reproducibility requires a hard boundary between **personal workspace ergonomics** (which legitimately persist per user) and **statistical method choices** (which MUST remain explicit, visible, and project-scoped).

### 3.1 Allowed Preferences vs. Prohibited Invisible Defaults

| Category | Storage | Status | Rules |
|---|---|---|---|
| **Appearance, locale, accessibility & shortcuts** | `preferences.json` (`PreferencesFile`, `crates/format/src/versioned.rs`) | **ALLOWED** | UI theme, BCP-47 locale override, Reduce Motion / high-contrast preferences, custom shortcut bindings, panel collapse/layout state. Atomic writes only; never overwrite `version > CURRENT_PREFERENCES_VERSION`. |
| **Display precision (non-mutating)** | `preferences.json` / sheet display metadata (`display_decimals`) | **ALLOWED** | Controls visual formatting only. Stored IEEE-754 `f64` values, raw copies, calculations, and numeric exports MUST preserve full precision (`SP1.6`). |
| **Export & Import Wizard ergonomics** | `preferences.json` | **ALLOWED** | Last export format/DPI/colour mode and non-statistical import parsing presets (e.g., `ImportWizardSavedPreset` delimiter, decimal/thousands separator, explicit date order). MUST NOT silently coerce text or hide import warnings (`DP4.4`, `R36.8`). |
| **Reusable figure styles** | Project/library `FigureStyle` & `GraphStyleSnapshot` | **ALLOWED** | Named visual style presets (palette, typography, stroke weights, aspect ratio/shape). Applied explicitly by the user; never silently alters saved figures (`F2.11`). |
| **Explicit named analysis & method templates** | `.cbtemplate` + `sheet.applyPipeline` donor workflow (optional standalone `.cbmethod` only if needed; [§3.2](#32-named-analysis--method-templates-cbtemplate-sheetapplypipeline--optional-cbmethod)) | **ALLOWED** | User-named, inspectable, shareable files that record a complete method specification, optional metadata/instructions, and figure styles, applied explicitly on demand (`SP8.1`, `DP6`). |
| **Invisible persistent per-analysis statistical defaults (`Save as Default`)** | Hidden global `preferences.json` overrides for regression, ANOVA, post-hoc tests, weighting, outlier rules, or confidence level | **PROHIBITED** | CurveBook MUST NOT persist invisible per-analysis statistical defaults across restarts that silently alter what a newly created regression, ANOVA, *t*-test, survival, or curve-fit dialog runs (`SP4.1`, `SP4.3`, `SP8.1`, `DP2.5`). Existing limited descriptive-statistics default persistence SHOULD be retired in favor of named analysis templates during `1.x`. |

**Why invisible defaults are prohibited:** If Investigator A silently saves "Ordinary ANOVA + Fisher's LSD + 90% CI" as a hidden machine-local default and later opens a shared protocol with Investigator B, identical clicks produce conflicting statistics with no visible record of why the default diverged. Named analysis templates deliver equal speed for recurring lab assays while keeping every parameter visible, shareable, versioned, and auditable.

### 3.2 Named Analysis & Method Templates (`.cbtemplate`, `sheet.applyPipeline` & Optional `.cbmethod`)

CurveBook **already** ships `sheet.applyPipeline` (`crates/engine/src/cmd/sheet/apply_pipeline.rs`, `R24.9` / `R34.3`), whose `ApplyPipelineParams::donor_path` accepts an external read-only `.curvebook`, `.cbtemplate`, or `.curvebook.d/` donor file and applies its live downstream analyses, graphs, and optional layouts onto one or more already-open `DataSheet`s.

Rather than inventing a parallel mechanism, `1.x` consolidates four overlapping reuse concepts — reusable project templates, shared example files to clone from, default starter info constants/auto-info sheets, and named analysis/method application onto open tables — by **building on and extending existing `.cbtemplate` and `sheet.applyPipeline` machinery first**:

1. **Project & Method Templates (`.cbtemplate`, existing `ArchiveKind::Template`, + `sheet.applyPipeline`):**
   - Stores complete project structure: empty typed `DataSheet` archetypes (with column/subcolumn structure and titles), starter `InfoSheet`s with default info constants, configured `AnalysisSpec`s, styled `GraphSheet`s, `LayoutSheet`s, and referenced embedded image assets.
   - **`CE-B01` `[Core]` — Template metadata (`TemplateMetadata`) & mandatory privacy/cleanliness stripping (`strip_project_data_for_template`):**
     - MUST strip all data cell values, `exclusion_notes`, `plate_well_origins`, external `linked_regions` (`ExternalDelimitedFile`, `ExternalXlsx`, preventing local path leaks), sheet `origin` badges, cached results (`ResultSheet` tables and `bootstrap_distributions`), and `AnalysisKind::ImportedSnapshot` sheets (pruning dangling graph/layout/active-sheet references). Internal sheet links and formulas stay intact (`docs/file-formats.md` §1).
     - Extend `ArchiveManifest` (additive optional field on `ArchiveKind::Template` archives, `serde(default)`) with `TemplateMetadata`:
       - `title: String` (bounded by `MAX_TITLE_BYTES`),
       - `category: String` (bounded plain-language grouping, e.g., `"Dose–Response"`, `"Assay QC"`, `"Teaching Lab"`),
       - `description: String` (bounded plain-language summary shown before creating or applying),
       - `instructions: Option<String>` (bounded usage notes displayed in a non-blocking preview card when opening/applying, max `64 KiB`),
       - `help_topic: Option<String>` (optional internal manual anchor or plain-language reference citation; MUST NOT trigger network requests per `AGENTS.md` §1).
   - **`CE-B02` `[Core]` — Applying a named method template onto an already-open `DataSheet` (primary path):**
     - Directly replaces invisible per-analysis `Save as Default` by routing desktop **Apply Method / Template to Active Table…** and headless calls through the existing `sheet.applyPipeline` engine command (`donor_path` pointing to a `.cbtemplate`, read-only `.curvebook`, or `.curvebook.d/` donor, with `apply_analyses` / `apply_graphs` / `apply_layouts` flags).
     - Validates target `DataSheet` archetype compatibility (returning a typed `EngineError` with plain-language remediation when incompatible, e.g., applying an XY 4PL template to a Contingency table), remaps column/sheet references cleanly (prompting only when required role bindings such as control group or event column cannot be resolved unambiguously per `SP10.4`), records the applied template's name (optional provenance string) and full concrete `AnalysisSpec` parameters on the resulting `ResultSheet` so the project stays 100% self-contained if the donor file is later moved or deleted (`SP8.1`), and executes atomically as one undoable engine transaction (`DP4.4`).
   - **`CE-B03` `[Consolidate]` — Shared example files & starter info sheets consolidated into `.cbtemplate`:** Labs and built-in starters distribute example templates (optionally with a separate read-only `clone_example` flag when illustrative sample data are intentionally bundled) through the exact same template picker rather than a second parallel gallery. Default info constants and automatic starter `InfoSheet`s for new tables are authored inside templates instead of hidden global preferences.

2. **Optional Standalone Method Container (`.cbmethod`, deferred unless justified):**
   - A standalone `.cbmethod` file format is **NOT required** to ship named analysis templates and SHOULD be introduced **only if** real single-analysis named-template workflows demonstrate a concrete need for a distinct lightweight single-JSON container beyond `.cbtemplate` + `sheet.applyPipeline` (for example, version-controlled single-analysis parameter snippets without a full `.cbtemplate` archive envelope).
   - If later justified and adopted, `.cbmethod` MUST follow a strict single-file UTF-8 JSON contract (`FormatId = "cbmethod"`, atomic write via `curvebook_platform::fs::write_atomic`, capped at `4 MiB`, `CURRENT_METHOD_TEMPLATE_VERSION = 1`, registered `METHOD_TEMPLATE_MIGRATION_STEPS`, `ValidationMode::Strict` on save, `ValidationMode::Normalize` on load, `FormatError::UnsupportedSchemaVersion` refusal on `format_version > 1` with no overwrite of newer files, schema snapshot in `docs/schemas/method-template.schema.json`), carrying `{ format_version, name, category, description, instructions, target_archetypes, analyses, graph_style }` and executing through the same archetype-validated, self-contained, single-transaction apply semantics as `sheet.applyPipeline`.

3. **`CE-B04` `[Core]` — Welcome Hub & New File Discovery:**
   - Surface three clearly separated sections in Welcome Hub and **File › New from Template…**: **Built-in Starters**, **Personal Templates** (user data dir), and **Shared Lab Templates** (optional user-configured read-only local/network folder paths stored in `preferences.json`).
   - Selecting any template displays its `category`, `description`, and `instructions` before creation/application (`DP5`, `DP6`).
   - Loading shared directories MUST be bounded (capped file count and file size), non-blocking, and strictly local-filesystem only (zero HTTP/remote fetch per `AGENTS.md` §1).

### 3.3 Shareable User-Defined Equation Groups (`.cbeqgroup`)

> **Requirement:** `CE-B05` `[Advanced]` — Portable equation-group export and validated import (`R24.2`, `DP6`).

`UserEquationLibrary` (`crates/engine/src/services/equation_library.rs`) currently stores local user equations in `UserEquationStoreFile`. In `1.x`, add portable equation-group sharing (`R24.2`, `DP6`):

- **Format:** Single-file UTF-8 JSON (`FormatId = "cbeqgroup"`, `CURRENT_EQUATION_GROUP_VERSION = 1`, atomic write, `MAX_EQUATION_GROUP_BYTES = 2 MiB`, schema in `docs/schemas/equation-group.schema.json`):
  - Fields: `format_version`, `group_name`, `description`, `author` (optional plain text), `equations: Vec<UserEquationEntry>` (preserving expression AST/text, parameter names, initial-value rules, constraints, transforms, and citations/notes).
- **Commands (`crates/engine/src/cmd/analysis/regression_fit/`):**
  - `userEquation.exportGroup` (exports a named group or explicit list of equation IDs atomically).
  - `userEquation.importGroup` (validates every equation expression through `curvebook-fit-models` parser/evaluator bounds before committing, with explicit collision policy `Skip | Rename | Overwrite` and structured conflict report; never panics on hostile or recursive expressions).
- **Compatibility:** Forward-safe refusal (`FormatError::UnsupportedSchemaVersion`) on `format_version > 1`; never overwrites a newer-version file.

---

## 4. `1.x` Committed Extensibility Specifications

### 4.1 Typed Calendar Dates & Elapsed-Time Handling (`1.x`)

Longitudinal studies, clinical survival records, and kinetics/physiology time-courses require first-class civil dates and elapsed clock durations across tables, transforms, curve fitting, survival analysis, and axes — **strictly respecting `AGENTS.md` §1's prohibition on `chrono` and hand-rolled leap-year/calendar math.**

#### 4.1.1 Dependency, Licensing & OS-Free Core Contract

> **Requirement:** `CE-B06` `[Core]` (spans §4.1.1–§4.1.2) — Vetted OS-free pure-Rust civil-date crate (zero `chrono`) & persisted typed cell/column model (`CivilDate`, `ElapsedDuration`, `InvalidDate { raw }`, `XColumnMode::CivilDates`/`ElapsedTime`, `VariableRole::Date`/`ElapsedTime`).

1. **`chrono` remains permanently banned:** `deny.toml` MUST keep `{ name = "chrono" }` in `[bans].deny`. Contributors MUST NOT hand-roll Gregorian leap-year, day-of-year, or days-since-epoch formulas in production code.
2. **Permissive pure-Rust civil-date crate evaluation (binding gate before implementation):**
   Evaluate and adopt exactly **one** vetted permissive pure-Rust crate for civil-date arithmetic in `crates/math` / `crates/doc`:
   - **Candidate A — `time`** (`MIT OR Apache-2.0`, both licenses already in `deny.toml`): `default-features = false, features = ["parsing", "formatting"]` (explicitly excluding `local-offset` and any OS clock/timezone feature). Uses `time::Date` (proleptic Gregorian) and `time::Duration`.
   - **Candidate B — `jiff`** (`Unlicense OR MIT`, resolving to allowed `MIT` in `deny.toml`): `default-features = false` (explicitly excluding `std`, `tz-system`, `tz-fat`, `tzdb-bundle-*`, `logging`). Uses `jiff::civil::Date`.
   - **Mandatory acceptance gates for the chosen crate:**
     - Zero `unsafe` in CurveBook crates (`#![forbid(unsafe_code)]`) and clean `cargo deny check` (zero advisories, zero yanked versions, zero disallowed licenses).
     - Strictly **OS-free** inside `L0`–`L3` core crates (`math`, `doc`, `stats*`, `fit*`, `transform*`, `chart*`, `render`, `svg`, `pdf`): `cargo xtask layers` MUST verify zero host-clock, filesystem, or environment-variable timezone calls in core crates. Wall-clock timestamps (such as `SaveDate` metadata) continue to originate exclusively from `curvebook-platform` (`SystemTime::UNIX_EPOCH`) or caller parameters.
     - Compatible with workspace `rust-version = "1.101.0"` and `edition = "2024"`.
     - Validated by `D1` unit tests against ISO 8601 proleptic Gregorian reference dates (including century leap rules: `1900-02-28` -> `1900-03-01` non-leap, `2000-02-29` leap, `2024-02-29` leap, `2100-02-28` -> `2100-03-01` non-leap) and exact day-count intervals.
3. **Civil dates, NOT timezone-aware instants:**
   - Table date cells represent **civil calendar dates** (`year ∈ 1..=9999`, `month ∈ 1..=12`, `day ∈ 1..=31`) with **zero timezone offset and zero daylight-saving-time (DST) shifts**.
   - Rationale: In experimental and clinical datasets, `"2026-03-08"` to `"2026-03-10"` is always exactly `2` calendar days regardless of whether a DST transition occurred or which timezone a collaborator opens the file in (`SP8.1`).

#### 4.1.2 Persisted Data Model & Cell Types

Extend `crates/doc/src/cell.rs` and `crates/doc/src/archetypes/xy.rs` in the planned `1.x` typed-date schema step:

- **`CivilDate`:** Validated newtype wrapping `(year: i16, month: u8, day: u8)` backed by the vetted civil-date crate. Serialized canonically as ISO 8601 `"YYYY-MM-DD"` in JSON and CSV sheets.
- **`ElapsedDuration`:** Validated signed exact duration stored as integer milliseconds or microseconds (`i64`, bounded to `±10^15 ms` ≈ `±31,709 years` to guarantee lossless `f64` conversion within `2^53` when formatted in milliseconds or exact sub-second units) with canonical serialization (e.g., signed ISO/clock string or exact integer ticks + unit).
- **`CellValue` additive variants:**
  - `CellValue::CivilDate(CivilDate)` — valid civil calendar date.
  - `CellValue::ElapsedTime(ElapsedDuration)` — valid elapsed clock duration (`HH:MM:SS.sss`).
  - `CellValue::InvalidDate { raw: String }` — an unrecognised string entered or imported into a typed date/elapsed-time column (`raw` bounded by `MAX_CELL_TEXT_BYTES`).
- **Behaviour of `CellValue::InvalidDate` (`DP4.4`, `SP5.2`):**
  - Renders visibly in the spreadsheet grid as a distinct `?` warning glyph (paired with accessible text `"Unrecognised date"` and tooltip/inspector showing the preserved `raw` entry so the scientist can edit and fix typos without losing what they typed).
  - Evaluates as **missing** (`None`) in all statistical tests, curve fits, survival calculations, transforms, and plotted points — and is counted explicitly in missing-observation accounting (`SP5.2`) with a diagnostic note distinguishing unrecognised date entries from empty cells and manual exclusions.
- **Column & X-column modes:**
  - Extend `XColumnMode` (`crates/doc/src/archetypes/xy.rs`) with:
    - `XColumnMode::CivilDates { origin: Option<CivilDate>, fit_unit: DateOffsetUnit, display_format: DateDisplayFormat, input_order: DateOrder }`
    - `XColumnMode::ElapsedTime { unit: ElapsedTimeUnit, display_format: ElapsedTimeFormat }`
    - Retain `XColumnMode::DateOrElapsedTime { unit_label }` for backward-compatible reading of `1.0` and earlier projects (`SP4.3`).
  - Support typed civil-date and elapsed-time column modes across `XyTable` (X column), `MultipleVariablesTable` (`VariableRole::Date` / `VariableRole::ElapsedTime`), and `SurvivalTable` ([§4.1.4](#414-fitting-date-arithmetic-transforms--survival-startend-dates)).

#### 4.1.3 Parsing & Strict Non-Coercion (`DP4`, `R36.8`)

1. **`CE-B07` `[Core]` — Zero silent coercion (`R36.8`), explicit `DateOrder` & ambiguity warnings:**
   - **Zero silent coercion (`R36.8`):**
     - `CellParseMode::LiteralText` and `CellParseMode::InferredText` (`crates/doc/src/cell.rs`) MUST NEVER coerce strings such as `"MARCH1"`, `"OCT4"`, `"SEPT2"`, `"1-2"`, `"3/4"`, or `"2026-01-02"` into `CellValue::CivilDate` or `CellValue::ElapsedTime`.
     - Date and elapsed-time parsing MUST activate **only** when:
       - the target column is explicitly configured as a Civil Date or Elapsed Time column (`CellParseMode::CivilDate(DateOrder)` / `CellParseMode::ElapsedTime`), OR
       - the scientist explicitly selects Date/Time parsing for a column inside the Import Wizard.
   - **Explicit `DateOrder` preference & ambiguity warnings:**
     - Support `DateOrder::{Iso, Dmy, Mdy}` (defaulting to `Iso` `YYYY-MM-DD`, which is unambiguous worldwide).
     - Unambiguous ISO-8601 `YYYY-MM-DD` (4-digit leading year) MUST parse unambiguously under all `DateOrder` modes.
     - Numeric slash/dash/dot dates (`DD/MM/YYYY` vs. `MM/DD/YYYY`, e.g., `04/05/2026`) MUST strictly follow the column's or wizard's explicit `DateOrder`. Whenever an import encounters at least one token where both day and month are `<= 12` under `Dmy` or `Mdy`, the importer MUST emit a visible, structured warning naming the column, the applied `DateOrder`, and the count of ambiguous rows (`DP4.4`, `SP5.1`).
     - Two-digit years (`YY`) MUST NOT be silently guessed into a century; if rejected or converted under an explicit import option, the rule MUST be stated explicitly and flagged in import warnings.
     - Unrecognised strings in a typed date column MUST become `CellValue::InvalidDate { raw }` (never silently cleared to `Empty` and never silently left as numeric serials).
2. **`CE-B08` `[Core]` — Direct `HH:MM:SS.sss` elapsed-time cell entry:**
   - Typing or pasting `HH:MM:SS`, `HH:MM:SS.sss`, `MM:SS`, or `MM:SS.sss` (with optional leading `-` sign) directly into an elapsed-time cell MUST invoke the exact same pure-Rust duration parser already used by CSV import (`crates/doc` / `crates/format`), guaranteeing parity between typed entry, clipboard paste, and file import (`DP1`).
   - Non-finite, negative-minute/second components (e.g. `01:-5:00`), or out-of-range subfields (`MM >= 60` when `HH` is present; `SS >= 60`) MUST become `CellValue::InvalidDate { raw }` rather than silently rolling over.

#### 4.1.4 Fitting, Date Arithmetic, Transforms & Survival Start/End Dates

1. **`CE-B09` `[Core]` — Date X origin & offset units for fitting (`SP6.1`, `SP8.1`):**
   - For regression, curve fitting, and interpolation on `XColumnMode::CivilDates`, numeric coordinate conversion MUST compute:
     $$x_{\text{fit}} = \frac{\text{days}(d - d_0)}{u}$$
     where $d_0$ is the explicit `origin: CivilDate` (defaulting to the earliest valid non-excluded date in the column, explicitly recorded on the `ResultSheet` and methods report) and $u$ is determined by `DateOffsetUnit`:
     - `DateOffsetUnit::Days`: $u = 1.0$ (exact civil day count),
     - `DateOffsetUnit::Weeks`: $u = 7.0$,
     - `DateOffsetUnit::Years365_25`: $u = 365.25$ (Julian year, default for `Years`),
     - `DateOffsetUnit::Years365`: $u = 365.0$ (common year, opt-in).
   - The origin date $d_0$ and exact divisor $u$ MUST be reported in the `ResultSheet` provenance and `methods-report` output (`SP8.1`).
2. **`CE-B10` `[Core]` — Date differences & Date-to-Number transform:**
   - Add a `TransformAnalysisSpec::ConvertDateToNumber { origin: CivilDate, unit: DateOffsetUnit }` transform in `crates/doc` + `crates/transform` converting any typed civil-date column into a finite numeric column (`InvalidDate` and `Empty` map to `Empty` with counts reported).
   - Add pure-Rust civil-date difference formulas (`DATEDIFF_DAYS(start, end)`, `DATEDIFF_WEEKS(start, end)`, `DATEDIFF_YEARS(start, end)` — with explicit divisor documentation) in `crates/transform-formula`, computing exact signed differences across ranges without `chrono`.
3. **`CE-B11` `[Core]` — Survival start-date and end-date entry:**
   - Extend `SurvivalTable` with an optional `SurvivalTimeInputMode::{ElapsedTime, StartEndDates { unit: DateOffsetUnit }}` mode storing `(start_date, end_date)` civil-date subcolumns and computing exact elapsed duration `days(end_date - start_date) / u` (`Days` default).
   - **Edge cases (`D1`, `SP5.2`):**
     - `end_date == start_date` → elapsed time `0.0` (handled per existing zero-time survival rules).
     - `end_date < start_date` → MUST NOT silently clamp to `0` or take `abs()`; flag the row with a typed validation diagnostic and exclude it from survival estimation with explicit accounting in unused-row counts (`SP5.2`).
     - Either date `Empty` or `InvalidDate` → treated as missing observation with explicit accounting.

#### 4.1.5 Calendar Date & Elapsed-Time Axes (`F2.8`, `F3.3`, `F3.5`)

Consolidates axis date/time number formats and configurable starting date on X axes directly into `AxisSpec` (`crates/doc/src/graph/axis.rs`) and `crates/chart`:

1. **`CE-B12` `[Core]` — Calendar date axis (`TickLabelFormat::CalendarDate(DateAxisFormat)`):**
   - Supported clean display formats: `Iso` (`2026-03-15`), `YearMonth` (`2026-03`), `ShortMonthDay` (`Mar 15`), `ShortMonthYear` (`Mar 2026`), `DayMonthYear` (`15 Mar 2026`), and `YearOnly` (`2026`), locale-aware via `crates/i18n` without host OS date-locale calls.
   - **Calendar-aware tick placement:** Major ticks MUST snap to natural calendar boundaries according to visible span — days (1/2/5/7-day steps), weeks (Monday or configurable start-date anchor), calendar months (1st of every 1/2/3/6 months), or calendar years (Jan 1 of every 1/2/5/10 years) — never evenly spaced `30.4375`-day floating-point ticks that drift across months.
   - **Configurable starting date (`origin_date` / `first_tick_date`):** Consolidated directly into `AxisSegment` / `DateAxisFormat` so longitudinal studies can anchor ticks at Day 0 / study start cleanly.
2. **`CE-B13` `[Core]` — Elapsed-time axis (`TickLabelFormat::ElapsedTime(ElapsedTimeAxisFormat)`):**
   - Supported formats: `HoursMinutesSeconds` (`HH:MM:SS`), `HoursMinutes` (`HH:MM`), `MinutesSeconds` (`MM:SS`), `Milliseconds` (`SS.sss` / `HH:MM:SS.sss`), and unit-suffixed numeric ticks (`h`, `min`, `s`, `ms`).
   - **Sexagesimal-aware tick placement:** Major ticks MUST choose human-readable base-60 / base-24 intervals (`100 ms`, `500 ms`, `1 s`, `5 s`, `15 s`, `30 s`, `1 min`, `5 min`, `15 min`, `30 min`, `1 h`, `2 h`, `6 h`, `12 h`, `24 h`) rather than decimal-only multiples (`100 s`, `200 s`) when clock formatting is active (`F2.8`, `F3.5`).

#### 4.1.6 `1.0` Forward-Compatibility Hooks

Before `v1.0.0-rc.1`:
- `TableFormatMetadata::{x_zero_date, x_time_display}` (schema `v15`) and `XColumnMode::DateOrElapsedTime` MUST remain intact so imported `.prism` and `.pzfx` date metadata survive `1.0` round-trips cleanly.
- `1.x` migration (`v1.0 -> v1.x`) MUST preserve existing `XColumnMode::DateOrElapsedTime` tables without silently altering numeric X values; conversion to typed `XColumnMode::CivilDates` is an explicit, undoable user action (`DP4.4`, `SP4.3`).

---

### 4.2 Progressive `1.x` Model Formula & Interaction Builder

`ModelFormulaSpec` (`crates/doc/src/analysis/formula.rs`) already supports `include_intercept: bool` and `FormulaTerm::{Main, Interaction2, Interaction3, Power, Sqrt, Ln, Log10}` across `GlmSpec`, `SurvivalAnalysisSpec::CoxProportionalHazards`, and selective-term `FactorialAnovaSpec`, along with `nested_comparison: Option<ModelFormulaSpec>`.

1. **`1.0` posture (`R23.3`):** Keep `ModelFormulaSpec` headless in `1.0`; desktop GLM, Cox PH, and Factorial ANOVA dialogs continue to keep main-effects and standard interaction-order setup clean and scannable.
2. **`CE-B14` `[Advanced]` — `1.x` progressive desktop builder (behind `Advanced` disclosure):**
   - Triggered inside a collapsed **Advanced › Custom Formula & Interactions** disclosure (showing a non-default badge whenever `formula.is_some()` or `nested_comparison.is_some()`, per `DP2.5` §3).
   - **Flat, direct interaction design (NO nested legacy tree):**
     - **Active Terms list:** Flat ordered list of active `FormulaTerm` chips/rows showing column names (never raw zero-based column indices in UI copy, per `U2`), with single-click remove and clear-all-to-main-effects reset.
     - **Add Interaction row:** Compact inline selector picking 2 or 3 predictors from `predictor_columns` to append `Interaction2(a, b)` or `Interaction3(a, b, c)` (plus a one-click **"Add all 2-way interactions"** helper, automatically deduplicating symmetric pairs `(a, b) == (b, a)`).
     - **Add Transform term row:** Compact selector picking one continuous predictor + transform (`x²`, `x³`, `√x`, `ln(x)`, `log₁₀(x)`) with inline domain validation (e.g., warning if non-positive values exist before `Ln`/`Log10` or negative values before `Sqrt`).
     - **Intercept toggle:** Explicit checkbox (`include_intercept`, omitted/disabled with reason for Cox PH where baseline hazard absorbs the intercept, per `I4.7`).
3. **`CE-B15` `[Advanced]` — Optional structurally nested comparison model:**
   - Secondary compact checkbox subset of the primary model's terms inside the formula builder (guaranteeing nesting structurally by construction so the user cannot accidentally specify a non-nested reduced model for Extra-SS *F* or deviance LRT).
   - **Constraints (applies to `CE-B14` and `CE-B15`):** MUST pass the `U13` complexity review and `I5.7`/`I5.8` layout rules (<= 3 alignment rails, zero multi-row wrapping pill clouds, full keyboard & AccessKit support).

---

### 4.3 Interoperability, Recovery, Provenance & Export Extensions (`1.x`)

#### 4.3.1 Pure-Rust `.xlsx` Workbook Export (`crates/format-xlsx`)

> **Requirement:** `CE-B16` `[Core]` — Bidirectional pure-Rust `.xlsx` workbook export with formula-injection neutralization.

Complete bidirectional spreadsheet interoperability alongside existing `.csv`/`.tsv`, `.xlsx` import, and `.pzfx` XML:

- **Implementation:** Clean-room pure-Rust ECMA-376 SpreadsheetML writer inside `crates/format-xlsx/src/xlsx/export.rs` reusing CurveBook's deterministic OPC ZIP writer (`crates/format-xlsx/src/ooxml/`), atomic writes (`curvebook_platform::fs::write_atomic`), and `MAX_ARCHIVE_FILE_BYTES` / cell-count bounds.
- **Mapping:** Exports one or all `DataSheet`s (and optional `ResultSheet`s / `InfoSheet`s) as sanitized, unique <= 31-character worksheet tab names; writes full-precision IEEE-754 numeric cells (`SP1.6`), typed text cells, typed ISO civil-date / elapsed-time cells (when §4.1 lands), and optional sheet note/exclusion annotations.
- **Security & hygiene:** Prefix/escape spreadsheet formula-triggering leading characters (`=`, `+`, `-`, `@`, `\t`, `\r`) strictly as shared/inline string cells (`t="inlineStr"` / `t="s"`, never `<f>` formula elements) so exported `.xlsx` workbooks cannot execute hostile formula injection in spreadsheet viewers.
- **Exposure:** Registered in `FormatRegistry`, `project.exportXlsx` / `sheet.exportXlsx` engine commands, `curvebook-cli export`, `curvebook-mcp`, and desktop **File › Export › Spreadsheet Workbook (.xlsx)…**.

#### 4.3.2 Export Compatibility Preflight Severity Classification (`Minor` vs. `Critical`)

> **Requirement:** `CE-B17` `[Core]` — Typed `ExportIssueSeverity::{Minor, Critical}` grouping in preflight UI modals and JSON `ExportReport`.

Extend `ExportDroppedGroup` in `crates/format-core/src/export_preflight.rs` with a typed severity enum:

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
pub enum ExportIssueSeverity {
    /// Visual styling, display formatting, or optional layout metadata omitted; raw data and analysis meaning remain intact.
    Minor,
    /// Analytical results, formulas, exclusions, graphs, layouts, or structural data semantics cannot be represented in the target format.
    Critical,
}
```

- **Classification rules:**
  - `Critical`: dropped `AnalysesAndResults`, dropped `Graphs`, dropped `Layouts`, dropped live `Formulas` or `LinkedRegions` flattened to static values, dropped `Exclusions` when a target format cannot encode exclusion masks, or unrepresentable data/date structures.
  - `Minor`: dropped display decimals, rich-text formatting, cell alignments, colour tags, or optional non-structural metadata.
- **UI & CLI contract:** Preflight modals and JSON `ExportReport` outputs group `Critical` items first with clear plain-language consequences (`DP4.2`, `DP4.4`), allowing scientists to distinguish harmless styling omissions from lost analyses at a glance.

#### 4.3.3 Graceful Recovery of Native Projects with a Damaged `InfoSheet`

> **Requirement:** `CE-B18` `[Core]` — Graceful recovery of intact native `.curvebook` / `.curvebook.d/` sheets when an `InfoSheet` payload is malformed.

Currently, `.prism` import skips damaged/unreadable info sheets with a warning, whereas native `.curvebook` / `.curvebook.d/` loads refuse the entire project if an `InfoSheet` payload is malformed.

- **Contract (`crates/format-archive` / `crates/format`):**
  - During `ValidationMode::Normalize` project open, if one or more `InfoSheet` entries fail structural validation or deserialization while `manifest.json` (`schema_version <= CURRENT_SCHEMA_VERSION`), `DataSheet`s, `ResultSheet`s, `GraphSheet`s, and `LayoutSheet`s are intact:
    1. Replace/skip only the unreadable `InfoSheet` (preserving any other valid `InfoSheet`s) and clear dangling `active_sheet_id` / `family_anchor_sheet_id` / `HookSource::InfoConstant` references cleanly (marking affected hooked analyses/graphs stale rather than crashing).
    2. Emit a prominent, typed recovery warning naming the skipped `InfoSheet` ID/title and exact parse reason (`DP4.4`, `SP8.1`).
    3. Open the recovered project as **dirty / unsaved-recovery** (prompting **Save As** rather than silently overwriting the original damaged archive on disk).
  - **Hard invariants preserved:** Newer schema versions (`schema_version > CURRENT_SCHEMA_VERSION`), CRC32/ZIP-bomb violations, and damaged `DataSheet` / `AnalysisSpec` core structures MUST STILL fail cleanly rather than fabricating partial numerical data (`AGENTS.md` §1).

#### 4.3.4 Export Provenance Metadata & Dynamic Tokens

- **`CE-B19` `[Core]` — Explicit user-authored dynamic tokens:** Extend `FileConstantKind` (`crates/doc/src/ids.rs`) with:
  - `SaveDate` (`{{file:save_date}}` — ISO 8601 UTC/local date supplied at save/export time by `curvebook-platform` or caller; never read from `chrono` inside core crates; stays literal `"{{file:save_date}}"` until saved),
  - `SheetName` (`{{file:sheet_name}}` — title of the currently rendered graph, layout, or exported sheet).
  - These tokens expand only where the author explicitly places them in text or annotations.
- **`CE-B20` `[Advanced]` — Strictly opt-in export provenance metadata (privacy & byte-determinism, `VP7.1`):**
  - Add `ExportProvenanceOptions { embed_source_filename: bool, embed_export_timestamp: bool, include_footer_stamp: bool }` with **all fields defaulting to `false` (strictly OFF by default)**.
  - **Default behaviour (MUST NOT leak paths or timestamps):** By default, SVG, PDF, PNG, and Office figure exports MUST emit **zero** source filenames or local filesystem paths and **zero** wall-clock export timestamps into PDF `/Info` / XMP metadata, SVG `<metadata>`, PNG text chunks, or visible footers. Embedding source filenames or timestamps by default risks leaking confidential study identifiers, compound codes, or patient/cohort names from local paths into shared manuscripts AND breaks byte-for-byte deterministic SVG/PDF/PNG exports (`VP7.1`, [`03-scientific-figure-essentials.md`](03-scientific-figure-essentials.md)).
  - **Per-export explicit opt-in:** Users who want provenance metadata embedded MAY explicitly opt in per export (enabling `embed_source_filename`, `embed_export_timestamp`, and/or `include_footer_stamp`). Even when `embed_source_filename` is explicitly enabled, CurveBook MUST emit the **basename only** (NEVER full local filesystem paths), alongside `CurveBook <version>`, sheet name, and (when `embed_export_timestamp` is opted in) caller/platform-supplied save/export date into PDF `/Info` / XMP metadata, SVG `<metadata>` (Dublin Core / neutral XML), PNG metadata chunks, or `methods-report` headers (`SP8.1`, `DP6`, `VP8.4`).
  - Explicitly omits proprietary script loop-number tokens ([§2.2.6](#226-batch-automation--headless-command-streams)).

#### 4.3.5 Colour Mode Selection for `.docx` and `.pptx` Exports

Canonically owned by [`03-scientific-figure-essentials.md`](03-scientific-figure-essentials.md) (`After 1.0` / `1.x`, §4.6 — monochrome/grayscale `.docx` and `.pptx` export); cross-linked here only to avoid cross-spec duplication.

---

### 4.4 Consolidated Shared Abstractions (`Consolidate`)

To prevent parallel overlapping features from fragmenting the codebase or UI (`DP2.5` §5), `1.x` consolidates five cross-cutting domains into single canonical abstractions:

#### 4.4.1 Unified Reference-Line & Extra-Tick Primitive

> **Requirement:** `CE-B21` `[Advanced]` — Unified `AxisAnchorValue::{Fixed, Hooked}` coordinate binding for `AdditionalTick` and `AxisThreshold` (`R24.1`).

Currently, `AxisSpec` carries separate `thresholds: Vec<AxisThreshold>` and `additional_ticks: Vec<AdditionalTick>` with fixed `f64` coordinates (labels accept `HookSource` tokens, while coordinates are static numbers).

- **Unified coordinate binding (`AxisAnchorValue`):**
  ```rust
  #[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
  pub enum AxisAnchorValue {
      Fixed(f64),
      Hooked(HookSource),
  }
  ```
- **Contract:**
  - Extend `AdditionalTick` and `AxisThreshold` (or unify behind a shared `AxisReferenceMark` helper consumed by both) to accept `AxisAnchorValue` alongside existing fixed `value: f64` serialization (using `#[serde(untagged)]` or additive `hook: Option<HookSource>` so existing `1.0` JSON remains 100% readable).
  - Supports pinning live reference lines and extra ticks to fitted parameters (e.g., `EC50`, `IC50`), group summary statistics (grand mean), or `InfoSheet` thresholds (`VP8.2`, `F4.6`, `VP6.2`).
  - **DAG & staleness integration:** `GraphSpec::visit_hooks` MUST visit every hooked `AdditionalTick`/`AxisThreshold` coordinate so upstream result recalculations automatically update reference-line positions, missing/non-finite resolved values skip drawing that mark cleanly with a passive figure warning (never panicking or distorting autolimits), and cycles remain impossible by DAG ordering (`DataSheet -> ResultSheet -> GraphSheet`).
  - **Desktop UX:** Presented inside **Format Axes › Reference Lines & Extra Ticks** with a compact "Fixed value / Link to Result or Info…" selector (`DP2.4`).

#### 4.4.2 Unified Analysis Sensitivity Comparison Framework (`SP5.4`)

> **Requirement:** `CE-B22` `[Advanced]` — Shared read-only, non-persisted `SensitivityComparisonReport` engine/worker framework backing `R26.12` (`SP5.4`; analysis-specific manual-exclusion semantics are canonically specified in [`01-scientific-correctness-and-reporting.md`](01-scientific-correctness-and-reporting.md)).

Establish one shared, **non-persisted (`#[serde(skip)]`, zero `.curvebook` schema change)** sensitivity-comparison architecture in `crates/engine` + `crates/stats` + `crates/fit`:

- **Core design:** A read-only (`Effects::IDEMPOTENT`), cancellable engine command evaluates a primary baseline `ResultSheet` alongside a single well-defined alternative arm holding the model, weighting, and target estimand fixed (`SP5.4`, `SP3.2`):
  - **Arm 1 (Manual exclusions restored — `R26.12`):** Re-evaluates the identical `AnalysisSpec` on the direct source `DataSheet` with in-scope manual exclusions temporarily restored; explicitly rejects `FrozenStale`, `Imported`, `ImportedStale`, `Failed`, and chained-analysis sources; labels active-ROUT fits accurately as *"Manual exclusions restored (ROUT elimination still active)"*.
  - **Future `1.x` single-change arms (opt-in only):** The same transient `SensitivityComparisonReport` type (carrying typed headline estimate + CI with `SP1.6` uncertainty rounding, exact arm labels, and `methods-report` integration across `PlainText`/`Markdown`/`LaTeX`) MAY accommodate explicit user-requested single-change checks (e.g., ROUT all-points comparison if `SPD4` is unparked, or explicit Welch vs. Student sensitivity) without adding per-analysis boilerplate or ever performing automatic pretest switching (`SP3.2`, `SP3.4`, `SP7.2`).
- **UI contract:** Computed asynchronously on a cancellable background worker (`I8.2`) cached by `(result_sheet_id, mutation_seq)` so the draw thread never blocks on refits or profile-likelihood CIs.

#### 4.4.3 Unified Figure-Style Cascade

> **Requirement:** `CE-B23` `[Consolidate]` — Consolidate visual figure defaults and default graph shape/aspect preference inside reusable `FigureStyle` presets (`R24.4`).

Consolidate all visual figure defaults under `FigureStyle` (`crates/doc/src/figure_style.rs`) and `GraphStyleSnapshot` (`crates/doc/src/graph_style_patch.rs`):

- **Single inheritance hierarchy:** `Built-in Profile (UnifiedV1 | LegacyV1) -> Named Reusable Figure Style (optional) -> GraphSpec.figure_style -> Explicit Series/Axis/Annotation Overrides` (tracked via `Option<T>` inheritance and `SeriesStyleOverrideFlags` from schema `v14`).
- **Consolidated graph shape/aspect preference:** Default aspect ratio / shape for newly created graphs (`AspectMode` / canvas dimensions) MUST live inside reusable `FigureStyle` presets rather than introducing a standalone global `"default shape of new graphs"` checkbox in `preferences.json` (`DP2.5`, `VP7.1`, `U13`).
- **Preservation guarantee:** Applying or updating a figure style is always an explicit, undoable user command (`graph.updateFigureStyle` / `graph.applyStyle`); saved figures never change appearance on reopen (`F2.11`).

#### 4.4.4 Unified Project Link Manager & Explicit External-Change Notification

> **Requirement:** `CE-B24` `[Core]` — Project-wide Link Manager with consolidated link actions and read-only external-change notification (explicit-only refresh).

Consolidate per-region linked-data actions and link-properties inspection into a single **Project Link Manager** (`DP4.4`, `DP6`, `SP5.1`):

- **Scope:** Lists every `LinkedDataRegion` (`crates/doc/src/link_types.rs`) across all `DataSheet`s in the open project (both `ExternalDelimitedFile` / `ExternalXlsx` and internal sheet links), displaying:
  - Target sheet & cell range (`target_range`),
  - Source path (plus portable `relative_path` if set) or upstream `SheetId`,
  - Worksheet/table/range target, filter/reshape summary, `source_digest`, and last-refresh status (`UpToDate`, `SourceChanged`, `SourceMissing`, `Unauthorized`).
- **Consolidated actions (shared between Project Link Manager and the cell/region context menu):**
  1. **Go to Source** (jumps to upstream internal sheet or reveals external path metadata),
  2. **Link Properties…** (opens read-only/editable inspection of filter, reshape, transpose, `record_source_constants`, and `source_digest`),
  3. **Update Now** (explicitly refreshes one or selected links),
  4. **Relink…** (repoints a moved external file while preserving filter/reshape/placement rules),
  5. **Unlink** (breaks the link cleanly into static local cells as an undoable transaction).
- **Mandatory non-mutation invariant (`DP4`, `SP5.1`):**
  - Checking external file status (comparing on-disk hash/digest against `LinkedDataRegion::source_digest` for already-authorized external files) MUST be **strictly read-only** and surface a passive notification (*"2 linked source files changed on disk — Review in Link Manager"*).
  - CurveBook MUST **NEVER** silently refresh or mutate table data from modified external files without an explicit user-triggered **Update Now** (or explicit CLI/batch `link.refresh` command).

#### 4.4.5 Unified 2-Factor & Grouped Heatmap Aggregation Selector

> **Requirement:** `CE-B25` `[Core]` — Shared `HeatmapCellStatistic` aggregation selector (including `Count` and `Proportion`) across tidy multivariable and grouped-table heatmaps (`R24.1`).

Consolidate tidy multivariable heatmaps (`R24.1`) and grouped-table replicate heatmaps under one shared `HeatmapCellStatistic` enum in `crates/doc`:

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum HeatmapCellStatistic {
    #[default]
    Mean,
    Median,
    GeometricMean,
    Sd,
    Sem,
    Variance,
    CvPercent,
    Sum,
    Min,
    Max,
    Range,
    /// Requires no numeric metric variable (counts valid observations per (row_factor, col_factor) cell).
    Count,
    /// Proportion of total (or row/column marginal) valid observations without requiring a metric variable.
    Proportion { denominator: ProportionDenominator },
}
```

- **Tidy Multiple Variables heatmap:** User selects `row_factor_column`, `column_factor_column`, `cell_statistic: HeatmapCellStatistic`, and (for all variants except `Count` and `Proportion`) a continuous `metric_column`.
- **Grouped table heatmap:** Reuses the exact same `HeatmapCellStatistic` selector (excluding `Proportion` where inapplicable, or using replicate counts for `Count`) to summarise subcolumn replicates per `(row, dataset)` cell.
- **Edge cases (`D1`, `VP1.3`, `VP4.1`):**
  - Empty `(row, col)` cells render with the explicit missing/excluded `'×'` or `nan_color` encoding (never coerced to `0.0`, except `Count`/`Proportion` which explicitly report `0`).
  - `GeometricMean` with any non-positive value (`<= 0`) renders that cell as undefined/missing with a clear figure diagnostic note rather than panicking or dropping signs.
  - `Sd`/`Sem`/`Variance`/`CvPercent` with `n < 2` (or `CvPercent` with mean `== 0`) render as undefined/missing rather than `NaN` or `Inf`.

---

## 5. Roadmap Reconciliation Notes

> [!NOTE]
> **Follow-Up `ROADMAP.md` PR Required:** `docs/specs/` defines clean-room prospective specifications only and does **NOT** modify [`docs/ROADMAP.md`](../ROADMAP.md) in this PR. Adopting the **Proposed `Before 1.0` Candidates** (`01`–`03`) into `R14.9` and applying the `R34.6`, `R34.7`, `R24.1`, and `R24.2` (plus `R34.5`, `R26.12`, and `Parked`) reconciliations below will be executed in a dedicated follow-up `ROADMAP.md` PR.

When executing that dedicated follow-up [`docs/ROADMAP.md`](../ROADMAP.md) PR, maintainers MUST apply the following reconciliations so roadmap checklists match `01`–`04` and CurveBook's adopted philosophies with zero contradiction:

| Roadmap ID | Current Tension / Ambiguity | Required Reconciliation in Follow-Up `ROADMAP.md` PR |
|---|---|---|
| **`R14.9`** *(1.0 stability freeze & desktop triage)* | Refers generically to closing or deferring remaining `R34.6`–`R34.8` items without explicitly referencing the proposed `Before 1.0` specification set, the headless-first boundary, or the binary no-time-horizon policy. | 1. Adopt the **Proposed `Before 1.0` Candidates** (`Pre-1.0`) from [`01-scientific-correctness-and-reporting.md`](01-scientific-correctness-and-reporting.md), [`02-everyday-desktop-workflows.md`](02-everyday-desktop-workflows.md), and [`03-scientific-figure-essentials.md`](03-scientific-figure-essentials.md) into `R14.9` as the curated functional, correctness (`SP*`/`VP*` `MUST`), schema, and default-lock scope preceding the `1.0` freeze — framed strictly on functional/schema/defaults readiness (`Release Blockers` + `Foundations` Before `1.0`, `Enhancements` After `1.0`) with zero calendar or velocity estimates ([§1.1](#11-before-10-vs-after-10-release-boundary--delivery-roles)).<br>2. Note `R34.8` is done, and explicitly exclude headless-only and retired items (Monte Carlo desktop modal, Hill linearising transform, probit preset, live transform hooks, `NewmanKeuls`, invisible `Save as Default`) from `Before 1.0` desktop triage.<br>3. Confirm all `R24.2`-deferred additive items (`GraphSheet` freezing, shared layout legends & bulk panel resize, custom palette editor, direct legend dragging, multi-file CLI aggregation) and all `25` committed `After 1.0` (`1.x`) tracks (`CE-B01`–`CE-B25` in [§1.2](#12-requirement-inventory-table-after-10--1x-ce-b01ce-b25), [§3](#3-named-analysis-templates--preference-discipline)–[§4](#4-1x-committed-extensibility-specifications)) stay cleanly `After 1.0` (`1.x`). |
| **`R24.2`** *(Sheet freezing, figure layouts, lab templates & optional `.cbmethod` container)* | Currently notes *"revisit a standalone `.cbmethod` format only if labs report a gap"*, while `sheet.applyPipeline` (`crates/engine/src/cmd/sheet/apply_pipeline.rs`, `R24.9` / `R34.3`) already accepts an external `.curvebook`, `.cbtemplate`, or `.curvebook.d/` donor file. | 1. **Build on `.cbtemplate` + `sheet.applyPipeline` first; keep `.cbmethod` optional:** Explicitly acknowledge that `sheet.applyPipeline` (`R24.9` / `R34.3`) ALREADY applies live analyses, graphs, and layouts from an external `.curvebook` or `.cbtemplate` donor file onto open `DataSheet`s. Retire invisible machine-local per-analysis `Save as Default` ([§3.1](#31-allowed-preferences-vs-prohibited-invisible-defaults)) in favor of explicit, inspectable named templates built on `.cbtemplate` metadata + `sheet.applyPipeline` first ([§3.2](#32-named-analysis--method-templates-cbtemplate-sheetapplypipeline--optional-cbmethod)), preserving `R24.2`'s cautious stance that a standalone `.cbmethod` container is optional and justified only if single-analysis named templates later prove a concrete gap beyond `.cbtemplate` (`SP8.1`, `DP6`).<br>2. **Additive `R24.2` features remain `After 1.0` (`1.x`):** Confirm `GraphSheet` freezing, shared layout legends, bulk panel resize, custom palette editor, direct legend dragging, and shared lab templates stay in `After 1.0` (`1.x`). |
| **`R34.7`** *(Statistics & curve-fitting modal completeness)* | Currently asks to (a) expose `NewmanKeuls` in One-Way ANOVA desktop pickers and (b) add persistent `Save as Default` across restarts for ANOVA/Fit modals. | 1. **Remove `NewmanKeuls` from desktop UI exposure:** Newman–Keuls fails to control strong family-wise error rate for $k > 3$ (`SP8.4`). Remove it from `R34.7` and from desktop One-Way/Factorial pickers for new analyses (`crates/ui-egui/src/egui_shell/stat_anova_modal/multiple_comparisons.rs`). **Preserve** `MultiplicityMethod::NewmanKeuls` in `crates/doc`, `crates/stats-anova`, headless engine/CLI/MCP, and reopen/read-only display of already-saved projects (`SP4.3`, `SP8.1`).<br>2. **Remove invisible persistent `Save as Default` from `R34.7`:** Redirect to `After 1.0` (`1.x`) explicit **Named Analysis Templates** built on `.cbtemplate` + `sheet.applyPipeline` (with standalone `.cbmethod` optional) per [§3.1](#31-allowed-preferences-vs-prohibited-invisible-defaults)–[§3.2](#32-named-analysis--method-templates-cbtemplate-sheetapplypipeline--optional-cbmethod).<br>3. Retain legitimate `R34.7` items (arbitrary CI levels `[0.01, 99.99]` including `99.9%`, `DescriptiveSpec::hypothetical_value`, sound multiplicity methods `DunnettT3`/`TamhaneT2`/`LinearTrend`/`BenjaminiYekutieliFdr`, `fit_modal` parameter pickers & ROUT `Q`, `CmhSpec`/`CompetingRisksSpec`/`BlandAltmanSpec` pickers, `D1` numerical completions). |
| **`R34.6`** *(Transform, simulation & Welcome Hub desktop triage)* | Lists desktop `MonteCarloSimulation` modal, `Contingency2x2` simulation, `PharmacologyTransformPreset::Hill`, `Probit`, and live `HookSource` transform linking alongside everyday transform/Welcome controls. | Keep `MonteCarloSimulation` (and `Contingency2x2` simulation), `PharmacologyTransformPreset::Hill` linearising transform (`SP6.5`, `SPA22` — linearising Hill plots are display-only, never a desktop parameter-fitting workflow), `Probit`, and live `HookSource` transform linking as **Headless-Only** per [§2.2](#22-headless-only-preservation-matrix); retain genuine everyday items (`interchange_xy`, `"Create a new graph"`, `Normalize`/`RemoveBaseline` anchors, Welcome Hub inputs, `ImportReshapeMode::ByColumns`) in `R34.6`. |
| **`R34.5`** *(Non-statistical grouping brackets vs. detached statistical annotations)* | Parked note mentions `"manual free-form non-statistical brackets"`, which could be conflated with detached statistical significance annotations. | Explicitly enforce the hard separation:<br>1. **Statistical significance annotations (`PairwiseBracketSpec`):** MUST stay live-linked to an upstream `ResultSheet` (`result_sheet_id` + group/cell references); CurveBook MUST NEVER allow detaching a statistical significance bracket into unlinked manual *P*-values or free-form stars (`SP1.5`, `SP8.1`, `SP8.6`).<br>2. **Non-statistical grouping/span brackets (parked from `R34.5`):** Purely structural cohort/phase/window grouping brackets (e.g., *"Dosing window"*, *"Vehicle cohorts"*) carrying zero statistical test claims. If added in `1.x`, they MUST use a dedicated `GraphAnnotation::SpanBracket` primitive visually and semantically separate from `PairwiseBracketSpec`, with no significance-star formatting mode. |
| **`R24.1`** *(Advanced graph formatting, axes, scale bars, heatmaps & MV visuals)* | Lists `"granular bar spacing %"` without distinguishing it from blank-cell dummy spacing, and mixes publication-grade `1.x` items with headless-only styling overrides. | 1. **Granular spacing vs. blank-cell dummy spacing:** Specify that `"granular bar spacing %"` is a **render-time geometric gap ratio** on `GraphSpec` / bar-layout geometry. Explicitly reject blank-cell/blank-column dummy spacing workarounds in `DataSheet`s, which corrupt group indices and sample-size accounting (`SP5.2`, `SP8.1`).<br>2. **Boundary alignment:** Keep publication-grade `1.x` items (scale bars, hooked `AdditionalTick`/reference lines, tidy 2D categorical heatmap aggregation using `HeatmapCellStatistic`, optimal leaf ordering + cluster gaps `F4.14`, subset comparison counts `SP8.6`, multi-measure error-bar labels `F4.5`, granular bar spacing %). Reclassify standalone proportional graph-sheet text scaling, decorative fill hatching/patterns on desktop, and per-series contrast-breaking overrides as **Headless-Only** per [§2.2.1](#221-graph-formatting--specialist-chart-variants). |
| **`R26.12` & Parked `SPD4`** *(Manual-exclusion sensitivity vs. parked ROUT sensitivity)* | Could be conflated if automated outlier-elimination sensitivity were folded into manual-exclusion comparison. | Preserve `ROADMAP.md`'s hard split: **`R26.12`** (and [`01-scientific-correctness-and-reporting.md`](01-scientific-correctness-and-reporting.md) + [§4.4.2](#442-unified-analysis-sensitivity-comparison-framework-sp54)) commits exclusion-sensitivity comparison in `After 1.0` (`1.x`) strictly for **manual exclusions only** (labelling active-ROUT nonlinear fits accurately as *"Manual exclusions restored (ROUT elimination still active)"*). **ROUT `OutlierHandling::Eliminate` all-points fit comparison (`SPD4`)** remains separately **Parked** in `ROADMAP.md` and is NOT redirected to `R26.12`. |
| **`Parked`** *(Multi-project in-window document tabs)* | Multi-project tabs could be misread as an existing desktop strip or committed `1.x` UI feature. | Confirm **multi-project in-window document tabs** (and multi-window tiling) remain **`Demand-gated`** (unscheduled post-`1.0`, matching `ROADMAP.md` Parked and [`boundaries-and-non-goals.md`](boundaries-and-non-goals.md)); `crates/ui-egui` operates single-project-per-window with sheet tabs inside the active project. |

---

## 6. Schema Forward-Evolution & Verification Plan

### 6.1 Versioned Schema Evolution & Conservative Writer Policy

All persisted formats follow [`docs/file-formats.md`](../file-formats.md) §§2–3. CurveBook **commits NOW** to three concrete `1.x` compatibility invariants, while keeping automatic schema-downgrade writing strictly conditional and prototype-gated:

1. **Universal backward reading & sequential `VersionStep` migrations (committed NOW):** Every `1.x` release MUST open and migrate every `.curvebook` / `.curvebook.d/` archive (and every `.cbtemplate`, `.cbplate`, `preferences.json`, and sidecar format) produced by `v1.0.0` and earlier releases. Every schema bump increments its format version constant (`CURRENT_SCHEMA_VERSION`, `CURRENT_EQUATION_GROUP_VERSION`, `CURRENT_PREFERENCES_VERSION`, `CURRENT_PLATE_MAP_VERSION`, and `CURRENT_METHOD_TEMPLATE_VERSION` if `.cbmethod` is later adopted), appends a pure `from -> from + 1` migration function to the corresponding `*_MIGRATION_STEPS` slice (enforced by compile-time `const` length assertion), and never mutates on-disk inputs in place before validation succeeds.
2. **Conservative `1.x` schema evolution (committed NOW):** `crates/format-core/src/archive/io.rs` (lines 603 and 908) currently stamps `CURRENT_SCHEMA_VERSION` in both `document.json` and `manifest.json`. To preserve smooth collaboration across `1.x` minor releases without maintaining fragile historical serializers, `1.x` releases MUST avoid gratuitous `CURRENT_SCHEMA_VERSION` bumps (keeping non-persisted UI state, transient computations, and independent sidecar formats outside the core `.curvebook` schema) and SHOULD batch additive persisted schema changes deliberately rather than bumping on every minor release.
3. **Explicit newer-version refusal with clear remediation & strict/normalize validation (committed NOW, `docs/file-formats.md`):**
   - Save, export, and live engine mutation paths MUST validate with `ValidationMode::Strict`.
   - Open, migration, and external import paths MUST validate with `ValidationMode::Normalize` (recording actionable warnings, including damaged-`InfoSheet` recovery in [§4.3.3](#433-graceful-recovery-of-native-projects-with-a-damaged-infosheet)).
   - Every disk loader MUST refuse `schema_version > CURRENT_SCHEMA_VERSION` cleanly with `FormatError::UnsupportedSchemaVersion { version, max_supported }` and plain-language remediation (telling the user which newer version is needed rather than silently dropping unknown fields).
   - Every disk saver MUST inspect any existing target file's version header before atomic replacement and refuse to overwrite files whose persisted version exceeds `max_supported`.
4. **Automatic minimum-schema-version downgrade writing (conditional / prototype-gated — NOT mandated for `1.0` or committed unconditionally):**
   - Emitting older `minimum_required_schema_version` archive formats from newer releases requires maintaining historical serialization paths across multiple released schema versions, which carries severe serialization, `serde` default-drift, and combinatorial testing overhead.
   - CurveBook therefore does **NOT** mandate automatic downgrade writing for `1.0` and does **NOT** commit to it unconditionally for `1.x`. It MAY be adopted in a future `1.x` release **only if** a dedicated prototype first proves lossless round-trips through actual compiled older release binaries (not merely simulated validators) with zero semantic, numerical, or default drift and acceptable ongoing maintenance cost.

### 6.2 Reopen-vs-Rerun Regression Matrix (`SP4.3`, `SP8.1`, `F2.11`)

Every `1.x` release MUST pass the automated compatibility matrix in `crates/format/tests/` and `crates/engine/tests/`:

| Scenario | Golden Fixture / Input | Required Outcome |
|---|---|---|
| **`1.0` project reopened in `1.x`** | Frozen `v1.0.0` golden fixtures (all 8 archetypes, analyses, graphs, layouts, `LegacyV1` and `UnifiedV1` styles, `NewmanKeuls` legacy ANOVA) | Opens with zero errors; stored numerical results, executed methods, and rendered SVG geometry remain byte/tolerance-identical (`SP4.3`, `F2.11`). |
| **`1.0` project edited & re-saved on same schema version** | Opened `v1.0.0` fixture + routine cell/title edit in a `1.x` release sharing `V_1_0` | Emits `schema_version = V_1_0`; reopens cleanly in `v1.0.0` (`ValidationMode::Strict`) with zero field loss. *(Cross-schema downgrade writing is tested only if the conditional §6.1 prototype gate is later adopted.)* |
| **Bumped `1.x` archive opened in `1.0`** | Synthetic `V_1_X` archive (`schema_version = V_1_0 + 1`) | Refused deterministically with `FormatError::UnsupportedSchemaVersion` and clear remediation; on-disk file untouched. |
| **Rerunning unchanged analysis within same release** | Same `DataSheet` + `AnalysisSpec` (including seeded bootstrap/permutation and civil-date origin fits) | Produces bit-identical outputs on the same platform and agrees within documented `D1` tolerances across macOS, Windows, and Linux (`SP8.1`). |
| **Damaged `InfoSheet` recovery** | Native `.curvebook` & `.curvebook.d/` archive with corrupted `InfoSheet` JSON + intact `DataSheet`/`ResultSheet`/`GraphSheet` | Recovers all intact sheets with explicit typed warning, marks affected `InfoConstant` hooks stale, and opens dirty without overwriting original file. |
| **Untouched headless-only settings on desktop edit** | Project containing §2.2 headless-only settings (e.g., `MonteCarloSimulation`, `NewmanKeuls`, custom `ModelFormulaSpec`, Y-nudge, `Probit` transform) edited via desktop dialogs | Unrelated desktop edits preserve every headless-only field identically on save. |
| **Sidecar template & equation-group round-trips** | `.cbtemplate`, `.cbeqgroup` (and optional `.cbmethod` if adopted) at `v1` and hostile `v2` | `v1` round-trips cleanly (`Strict`); `v2` fails with `FormatError::UnsupportedSchemaVersion`; `.cbtemplate` strips all data cells and external `linked_regions` paths. |

### 6.3 Verification Gates & Acceptance Criteria

Every PR implementing any part of this specification MUST pass the following automated verification gates with zero warnings:

1. **Supply-chain, clean-room & layer boundaries:**
   - `cargo deny check` — verifies `chrono` remains denied, chosen civil-date crate (if added) passes license/advisory checks, and zero copyleft dependencies enter the graph.
   - `cargo xtask layers` — verifies `L0`–`L3` core crates remain strictly OS-free (no host clock, timezone DB, or filesystem I/O) and file-size ceilings hold.
   - `cargo xtask brands` and `cargo xtask cleanroom` — verifies neutral terminology and clean-room boundaries (`docs/clean-room.md`).
2. **Generated registries & schemas:**
   - `cargo xtask commands --check` — verifies `docs/commands.md` matches `cmd::registry()` and every new headless/desktop command is documented.
   - `cargo xtask schemas --check` — verifies `docs/schemas/*.schema.json` (including `equation-group.schema.json`, and `method-template.schema.json` if optional `.cbmethod` is adopted) stays synced with Rust types.
   - `UI_COMMANDS` `HeadlessReach` integrity test — verifies every desktop command's reachability matches `cmd::registry()`.
3. **`D1` numerical, date, export-privacy & determinism oracles (`crates/math`, `crates/transform`, `crates/stats`, `crates/fit`, `crates/chart`, `crates/svg`, `crates/pdf`):**
   - Civil-date leap-year, century boundary (`1900`, `2000`, `2024`, `2100`), exact day/week/year offset, `HH:MM:SS.sss` duration parsing, survival start/end duration (including `end < start` and `InvalidDate` edge cases), and `HeatmapCellStatistic` (`GeometricMean` with `<= 0`, `n < 2` variance/CV, empty cells) verified with deterministic unit tests and `proptest!` hostile-input fuzzing (`AGENTS.md` §1).
   - Pure-Rust `.xlsx` export verified by round-tripping through CurveBook's `.xlsx` importer and verifying formula-prefix neutralization (`=`, `+`, `-`, `@`).
   - Default SVG, PDF, and PNG figure exports verified to emit zero source filenames/paths and zero wall-clock timestamps and to reproduce byte-identically across repeated runs (`VP7.1`), while explicit opt-in provenance emits basename-only source metadata without leaking directory paths ([§4.3.4](#434-export-provenance-metadata--dynamic-tokens)).
4. **Desktop human-path `WorkflowRun`, AccessKit & i18n checks (`crates/ui-egui`):**
   - Five-stage `WorkflowRun` tests (`docs/extending.md#writing-a-workflow-test`) for every new `1.x` desktop surface (Named Method Template apply via `.cbtemplate` + `sheet.applyPipeline`, Template Hub metadata preview, Project Link Manager explicit-refresh flow, Typed Date column entry + `?` invalid-date rendering + non-coercion on text columns, Progressive Formula & Interaction builder under `Advanced`, Export Preflight Minor/Critical grouping).
   - `ui_inspect` / AccessKit verification alongside any `ui_screenshot` capture (`docs/interface-design.md` §9.1) plus cross-locale (`en` vs. `de`) geometry checks ensuring zero overlap, clipping, or rail drift.
5. **Pre-PR gate:**
   - `cargo xtask ci quick --transitive` (required whenever `crates/doc`, `crates/format*`, or `crates/engine` wire/schema types change) and `cargo xtask workflows` for desktop UI changes.
