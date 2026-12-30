# Feature Scope: Turning CurveBook's Design Philosophy into Software

> **Product scope.** What CurveBook will do for scientists so the shipped desktop interface matches the adopted [`design-philosophy.md`](design-philosophy.md), grouped into waves. The binding rules live in [`design-language.md`](design-language.md) and [`interface-design.md`](interface-design.md), with known deviations logged in [`design-philosophy.md` §5](design-philosophy.md#5-known-deviations). Claimable work, crate touchpoints, and verification live in the [`R36` track of `ROADMAP.md`](ROADMAP.md#design-philosophy-implementation-r36), one item per pull request, paired with concrete visual polish in [`R10.65`](ROADMAP.md#r1065-gui-polish-backlog-from-the-screenshot-loop).

CurveBook already ships much of the foundation: neutral OKLab chrome, always-white figure paper, a curated `Analyze` picker with zero setup *p*-values, two-way split brushing and point drill-back, a shared cross-platform menu bar, a unified `frizbee`-backed Command Palette, multi-locale `catalog.tsv` localization, `DataSheet::frozen` raw-table protection, structured `CellExclusionNote` provenance, TSV import/export support alongside CSV, the `Interpret` details drawer, ICMJE/ARRIVE methods reports, WCAG AA/AAA contrast and target-size verification gates, and AccessKit grid/table roles. This scope covers what changes or is added so chrome, discovery, dialogs, data integrity, returning workflows, and 2D canvas accessibility match `DP1`–`DP7` without inflating the interface ([`interface-design.md`](interface-design.md) `U1`–`U12`).

```mermaid
flowchart LR
    W1["Wave 1: Chrome foundations, motion & scroll"]
    W2["Wave 2: Stability, unified icons, menus & dialogs"]
    W3["Wave 3: Bilingual discovery, in-place help, data & i18n"]
    W4["Wave 4: Returning, 2D canvas access & direct tools"]
    D["Deferred / Parked"]

    W1 --> W2 --> W3 --> W4
    W4 -.-> D
```

---

## Guardrails

- **Clean split (`R10.65` vs `R36`):** concrete visual and chrome defects live in [`gui-polish-inbox.md`](gui-polish-inbox.md) (`R10.65`) and land in focused polish PRs; structural UX architecture, binding spec rules, registries, data guardrails, and accessibility live in `R36` (`R36.1`–`R36.12`), cross-referencing the paired `R10.65` items in Wave 1 and retiring `#4.1`–`#4.2` in `R36.3`.
- **Zero silent data or schema shifts:** Data Table non-coercion guardrails (`R36.8`) apply strictly to new cell edits, pastes, and imports and never alter stored cells in saved projects. Any persisted metadata batches cleanly behind versioned forward migrations with newer-release refusal per [`file-formats.md`](file-formats.md).
- **Coordination with in-flight work:** `R36` stays cleanly disjoint from active tracks and builds on them rather than duplicating them — `R33` Waves 2–3 (PRs `#465`/`#466` for new statistical defaults and `"Why this default?"`), working animation (PR `#468`), status notice history (PR `#459`), embedded `.curvebook` thumbnails (PR `#457`), contextual `Text` toolbar and `Family` default (`R31.9`), tooltip Pass 3 (`R31.10`, coordinated with `R36.7`), figure-style and layout rules (`R24.4`–`R24.7`), one-click sensitivity comparison (`R26.12`), and spec-vs-code parity fixes (`R34`).

---

## Features by wave

### Wave 1: Chrome foundations, motion, focus & scroll ownership

Removes visual noise, theatrical popup latency, misleading focus cues, and scroll hijacking before restructuring toolbars and dialogs.

| Feature | Users get | IDs | Roadmap |
|---|---|---|---|
| Instant chrome motion, unified scrollbars, focus rings & scroll ownership | Context menus, popovers, and Command Palette open at `0 ms`; muted scrollbars widen on hover with subtle macOS overflow cues and no per-pane leaks; focus rings belong to keyboard focus only; scrolling inside floating notes or popovers never hijacks the canvas or grid | `DPD2`, `DPD5`, `ID13`, `I4.8`, `V4.9`, `V9.1` | `R36.1`, `R10.65` (#5.1–#5.2) |
| Semantic chrome hue separation | Perceptually separated `error` and `warning` chrome hues (`≥ 30°` OKLCH or clear lightness step) and a non-warning cue for `role_cat` | `DPD1`, `DP3`, `V2.2`, `V2.5` | `R10.65` (#3.1–#3.2) |
| Graph Inspector alignment & control hygiene | One aligned two-column rail with zero horizontal jumps, no duplicate `All Color Palettes` in `Advanced`, live canvas-connected CVD preview, promoted `Series Display`/`Opacity`, aligned slider geometry, and `V7.4`-compliant pickers | `DPD3`, `DP2.1`, `DP3`, `V4.11`, `V7.4` | `R10.65` (#1.1–#1.6, #6.2) |
| Project Navigator hierarchy & `Family` distinction | Visually distinct `Family` sub-pane with honest multi-source DAG cues, single primary selection, clean single-type folders without repeated category icons, high-contrast rail/filter icons, and readable non-truncating rows | `DPD4`, `D22`, `DP1`, `DP3`, `DP4`, `DP7`, `V8.6` | `R10.65` (#2.1–#2.8, #4.3) |

### Wave 2: Spatial stability, unified iconography, menus & dialog hygiene

Locks learned toolbar landmark coordinates, unifies chrome iconography, untangles menus and shortcuts, and brings analysis dialogs and destructive actions into line with `I5.6`–`I5.9` and `I4.5`.

| Feature | Users get | IDs | Roadmap |
|---|---|---|---|
| Three-zone pinned toolbar landmarks | Left-pinned (`Home`, `File`, `Undo`, `Clipboard`) and right-pinned (`Export`, `Pane`, `Help`, `Search`) global landmarks stay at fixed 2D coordinates across sheet switches and resizes, with one bounded per-sheet middle zone and chevrons on collapsed pickers | `DPD6`, `D19`, `DP2.2`, `V4.8`, `V7.7`, Decision #3 | `R36.2` |
| Labelled non-universal actions & unified chrome icons | Short localized labels on abstract/domain toolbar actions (universal frequent actions stay icon-only) and all chrome unified on **Material Symbols Rounded `weight 500`** (`fill=0` rest / `fill=1` selected), retiring Phosphor `assets/ui/icons/base/` after a `1.0×`/`2.0×` 12-icon A/B legibility check | `DPD7`, `D20`, `D21`, `DP1`, `DP3`, `V7.7`, `V8.2`, `V8.7`, Decision #1 | `R36.3` (closes `R10.65` #4.1–#4.2) |
| Menu cleanup, named sections & shortcut hygiene | Task-aligned menus with named section headers, narrow overflow capped at depth `≤ 2`, accurate `ui.inspect` menu state, `Cut`/`Copy`/`Save As` in `ShortcutRegistry`, and zero Windows/Linux `Ctrl+Alt+<letter>` clashes with `AltGr` | `DPD8`, `ID14`, `DP1`, `DP2.1`, `DP2.2`, `I2.1`, `I2.4`, `I4.3`, Decision #5 | `R36.4` |
| Dialog hygiene, specialist staging & slip-resistant deletes | Inline radio/checkbox rows capped at `≤ 3`, titled sub-groups inside `Advanced`, visually primary defaults with zero setup *p*-values, constraint explanations on disabled controls, immediate undoable deletion for zero-dependent leaf sheets (no `Enter`-to-delete traps), and accurate `write_conflict` button styling | `DPD9`, `ID15`, `DP3`, `DP4.4`, `DP5`, `I4.5`, `I5.6`–`I5.9` | `R36.5` |

### Wave 3: Bilingual discovery, in-place explanation, data integrity & i18n layout gates

Makes commands and statistical terms discoverable in the scientist's own words, protects raw data from silent coercion, and proves layout stability across translated locales automatically.

| Feature | Users get | IDs | Roadmap |
|---|---|---|---|
| Bilingual command-palette aliases & persistent descriptions | Command Palette indexes canonical English aliases on `UiCommandSpec` plus localized `syn.<id>` entries in `catalog.tsv`, searches every registered analysis and built-in equation, keeps brief descriptions visible even on ellipsized rows, and localizes disabled reasons | `DPD10`, `ID16`, `DP2.3`, `I4.3`, Decisions #1 & #7 | `R36.6` |
| In-situ term definitions with scent & drill-up links | Subtle visual scent on unfamiliar statistical terms (*Holm–Šídák*, *Geisser–Greenhouse*, *AICc*, *ROUT Q*, test and multiplicity choices) opens a compact, non-occluding definition paired with a drill-up link to deeper method reference context | `DPD11`, `ID17`, `DP5`, `I5.10` | `R36.7` (coordinates with `R31.10`) |
| Data Table non-coercion & column profiling cues | `Text` and `Categorical` columns never silently coerce entered, pasted, or imported values (`"Na"`, `"NA"`, `"1e2"`, `"*tag"`), and revision-cached column cues flag missingness, mixed types, and anomalies without per-frame table scans | `DPD12`, `§1.1`, `DP4` | `R36.8` |
| Cross-locale (`en` vs `de`) layout invariants & localized sanity sweeps | Automated differential bounding-box invariants compare `en` and `de` for container overflow, unexpected row wrapping, and alignment-stop drift, and `gui_sanity_sweeps` runs across expanded and CJK locales | `DPD13`, `ID19`, `DP3`, `I2.4`, `V4.11`, Decision #1 | `R36.9` |

### Wave 4: Returning & sharing, usable 2D canvas accessibility & direct manipulation foundations

Supports scientists returning to cold projects, makes Graph and Layout canvases genuinely usable with screen readers and keyboards, and introduces hold-to-engage panning and command-aware Undo foundations.

| Feature | Users get | IDs | Roadmap |
|---|---|---|---|
| Workspace re-orientation cues & Welcome Hub summaries | Welcome Hub recent projects show content and stale cues alongside thumbnails (`#457`), reopening a project surfaces a quiet stale/change rollup (`#459`), and paired sheets show situated `Info` cues while keeping personal resumption state out of shared exports | `DPD14`, `DP6` | `R36.10` |
| Spatial 2D canvas reading order, boundary cues & live regions | Graph and Layout canvases expose deterministic top-to-bottom, left-to-right AccessKit reading order with relative/boundary/overlap cues, never trap focus against the Inspector, and announce async completions and canvas edits via `Live::Polite` live regions | `DPD15`, `ID18`, `DP7`, `I9.6` | `R36.11` |
| Hold-to-engage canvas panning & command-aware Undo metadata | Spring-loaded `Space`-drag panning on Graph and Layout canvases (view navigation stays off document Undo), plus action labels and affected sheet/object IDs on `UndoEntryInner` surfaced in `Edit > Undo`/`Redo` | `DPD16`, `ID13`, `DP4.4`, `I4.8` | `R36.12` |

---

## Out of initial scope (deferred backlog)

Parked under [**Parked**](ROADMAP.md#parked) in `ROADMAP.md` so the four waves above stay shippable; any item can be pulled forward later. The evidence ledger and source rationale for each live in [`design-philosophy-sources.md#ideas-reported`](design-philosophy-sources.md#ideas-reported).

| Category | Deferred |
|---|---|
| Workspace customization | User-controlled toolbar customization ([Decision #4](design-philosophy-sources.md#decision-log)): ship a clean, spatially stable static layout first (`DP2.2`) and never add system-adaptive rearrangement |
| Selective Undo UI | Full object- or sheet-scoped selective undo interface with partial history filtering, up-front applicability checks, and live preview (builds on the `R36.12` command-aware Undo metadata foundation) |
| Multi-panel Layouts | Persistent, tweakable Layout alignment/distribution guides that survive manual optical tweaks, and hackable Layout template substrates propagating grid/typography rules without detaching per-panel overrides |
| Linked figure styles | Linked cross-panel figure styles and localized per-attribute style reset without discarding geometry or annotation edits (builds on `R24.4`) |
| Fit visualisations | Residual sparklines in fit results tables with AccessKit text equivalents (routed to [Visualisation Philosophy](visualisation-philosophy.md) and [`figure-design.md`](figure-design.md)) |
| Analysis history appendix | Optional appendix recording deleted or replaced analyses in methods reports (requires a schema-versioning and shared-file privacy design note before implementation) |
| Keyboard menu mnemonics | Windows/Linux `Alt` menu-bar access mnemonics (deferred behind `ShortcutRegistry` and Command Palette search) |

## Verification

Each `R36` item is verified across four layers as its roadmap entry specifies:

- **Tokens, contrast, assets & licences:** `cargo xtask design-tokens`, `cargo xtask assets`, and `cargo xtask licenses` (enforcing `V2`, `V4`, `V8`, and Apache-2.0 icon provenance).
- **Registries & localization:** `cargo xtask i18n-report`, `cargo xtask ui-commands --check`, `cargo xtask commands --check`, and `cargo xtask status` (static text scans stay inside `xtask` gates per [`pitfalls.md` #15](pitfalls.md#15-repository-text-tests-failing-ci-on-every-legitimate-bump)).
- **Human-path GUI & cross-locale parity:** five-stage `WorkflowRun` tests, `verify_egui_frame_parity`, and cross-locale `en` vs `de` differential geometry invariants plus localized `gui_sanity_sweeps` (`R36.9`).
- **Visual & accessibility inspection:** paired `ui_screenshot` and `ui_inspect` AccessKit audits checking [`interface-design.md` §9.1](interface-design.md#91-known-accessibility-failure-modes), plus three-platform reference renders ([`.github/workflows/renders.yml`](../.github/workflows/renders.yml)).
