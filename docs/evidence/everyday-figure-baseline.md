# Everyday Graphing and Figure Evidence Baseline

> **Baseline commit:** `8279b9e9f` (`origin/main`, schema `v17`, `UnifiedV1` default `252 × 180 pt` / `89 × 63.5 mm`, `LegacyV1` `360 × 260 pt`).
> **Scope:** Captures existing routes, interruptions, export gaps, `VPD2`/`VPD7` probes, exact worked-example inputs and expected answers, preserved `LegacyV1` and `UnifiedV1` scene baselines, and the `F2.11` correction-check triplet. Does not establish screen-reader, print, or external-viewer compliance (listed separately under [Untested paths](#untested-paths)).

---

## 1. Five everyday tasks (baseline routes, interruptions, and export gaps)

| Task | Existing route (`origin/main`) | Interruptions / extra steps today | Export & accessibility gaps today |
|---|---|---|---|
| **First graph** (paste three columns and graph) | Paste into a Column table -> `graph.create` (desktop: Graph button / `ui.graph.create.open`). Defaults on `UnifiedV1` produce `AlignedDotPlot` with mean crossbar and 95% CI (`SmallNErrorBars::Omit` when `n ≤ 3`, `F4.1`), `252 × 180 pt` (`89 × 63.5 mm`), open L axes, no gridlines, no auto-title on figure paper. | No study-design questionnaire or unsolicited analysis runs. However, if the user opens the Create Graph dialog (`ui.graph.create.open`), it is an extra modal confirmation step compared with direct one-click creation. | Standalone SVG/PDF exports carry no `<desc>` or generated factual caption describing interval type, `n`, or units outside what is already drawn on figure paper. |
| **Familiar graph** (bar or dot view in gallery) | `graph.setKind` / `graph.setSeries` or graph inspector gallery (`col.violin`, `col.bar_with_replicates`, `grouped.interleaved`, etc.). Default `UnifiedV1` preserves explicit `ErrorBarSpec` choices via `SmallNErrorBars::Show`. | Switching presets replaces series `gdo`; untouched-dialog guarantees keep non-default saved specs unchanged when cancelled. | No separate generated caption exists (`VPD1`); interval labels drawn on figure paper (`F4.5`, e.g. `Error bars: 95% CI`) remain on the canvas for `UnifiedV1` and are omitted on `LegacyV1`. |
| **Scientific comparison** (two eligible series -> matched difference) | No dedicated one-action **Show difference** preview or `graph.showDifference` command exists in `cmd::registry()` or `UI_COMMANDS`. Users must either run a separate transform/analysis (creating a sheet) or inspect values manually. | Requires creating a derived sheet or running an analysis; no reversible in-place preview exists and no paired dose-gap panel shares the X axis. | `VPD2`: no generated signed-contrast description or exact-value difference table is exported with SVG, PDF, DOCX, or PPTX. |
| **Publication** (export at 89 mm) | `graph.exportSvg`, `graph.exportPdf`, `graph.exportPng`, `export.tiff`, `export.jpg`, `graph.exportEmf`, `export.docx`, `export.pptx`; desktop dialog `ui.export.figure.open` (`export_figure.rs`). `UnifiedV1` graphs already default to `252 × 180 pt` (`89 × 63.5 mm`). | `graph.exportSvg` and `graph.exportPdf` have no `crop` or target physical width scaling parameter (export is fixed at `canvas_size_pt`); `graph.exportPng` exposes `width_px`, `height_px`, `dpi`, and journal width presets. `LegacyV1` graphs default to `360 × 260 pt` (`127 mm`) and must be scaled or upgraded via `graph.updateFigureStyle`. | `export.docx` passes `caption: Some(sheet_title)` (`crates/engine/src/services/export/ooxml.rs:587`) and sets `wp:docPr`/`pic:cNvPr` `descr` to the sheet title only (`crates/format-xlsx/src/ooxml/docx.rs:193,202`). `export.pptx` sets `p:cNvPr` `descr` to the sheet title only (`crates/format-xlsx/src/ooxml/pptx.rs:391`). |
| **Returning scientist** (reopen, edit, undo) | `.curvebook` (`v17`) / `.curvebook.d/` save/reopen, `sheet.rename`, `table.excludeCells`, `undo`/`redo`, `graph.updateFigureStyle`. | No persisted **Show difference** preview state exists because the preview workflow itself is unbuilt. `sheet.freeze` supports only `DataSheet` and `ResultSheet`, refusing `GraphSheet` with `ErrorCode::BadInput` (`crates/engine/src/cmd/sheet/order_extract.rs:96`). | Restyling and `graph.updateFigureStyle` preserve source data/analysis links; however, captions cannot carry author-edited prose bound to live result facts. |

---

## 2. Four workflows (baseline routes, interruptions, and export gaps)

| Workflow | Existing route | Current behaviour & gaps |
|---|---|---|
| **Workflow 1 · 10/8/5 visibility** | Create 10-row XY table -> `table.excludeCells` on rows `0..2` -> `fit.run` (`LinearRegression`) -> `graph.create` -> switch Y scale (`graph.setAxes`) and `hide_excluded_points` (`graph.setSpec`). | `ObservationAccounting` tracks `analyzed = 8`, `omitted_excluded = 2` on the result sheet, and `ChartScene.warnings` emits `non_positive_on_log_axis` when Y is `Log10`. Display scale and `hide_excluded_points` never alter the fitted result (`n = 8`, slope `149/84`, intercept `-685/84`). **Gap (`VPD7`):** `ScaleDiagnostics` and `XyHiddenTracker` are separate counters; standalone SVG exports omit `<desc>` and carry no 10/8/5 reconciliation; `export.docx`/`export.pptx` carry only the sheet title in `descr`/`caption`. |
| **Workflow 2 · Example c (4 nM dose gap)** | Create 2-series XY table -> `graph.create`. | Plots both response curves. **Gap (`VPD2`):** No one-action difference preview exists. Standalone SVG emits `<title>` only (no `<desc>`, no signed gap table). DOCX/PPTX `descr` equals the sheet title only (`"Dose Response Gap"`), never `"60% minus 35%, +25 percentage points"`. |
| **Workflow 3 · Nested cultures (`G1`, `G2`, `G3`)** | Create Nested table -> `graph.create`. | Default nested graph plots unit summaries and omits individual sub-unit measurements beneath them (`VPD8`); no reusable experimental-unit metadata separates structural grouping from independent replication (`SPD11`). |
| **Workflow 4 · Example b (6-day randomised block)** | Create paired/blocked table -> `stats.run` (RM/mixed/paired) -> manually choose `DiagnosticPlotKind::EstimationPlot` from gallery. | Running an analysis creates no graph. `EstimationPlot` is not automatically offered first from an eligible comparison result (`VPD6`). |

---

## 3. Targeted probes: `VPD2` and `VPD7`

### `VPD2` probe (Example c — recover `4 nM`, `60%`, `35%`, `+25 pp` without project)

- **Code & export findings (verified by `example_c_vpd2_dose_gap_export_probe` in `crates/engine/tests/core_suite/graph_defaults.rs`):**
  - `crates/svg/src/writer/mod.rs:952` writes `<title>{escaped}</title>` only; there is no `<desc>` element and no embedded data or contrast table.
  - `crates/format-xlsx/src/ooxml/docx.rs:193,202` sets both `wp:docPr` and `pic:cNvPr` `descr` to `display_name` (the sheet title), and `crates/engine/src/services/export/ooxml.rs:587` passes `caption: Some(sheet_title)`.
  - `crates/format-xlsx/src/ooxml/pptx.rs:391` sets `p:cNvPr` `descr` to `display_name` (the sheet title).
  - `crates/ui-egui/src/egui_shell/canvas_view/a11y_spatial.rs` provides spatial reading order, boundary/overlap cues, and `Live::Polite` status announcements for canvas items, but no screen-reader drill-down from a difference mark to both source values.
- **Classification:** **Verified gap** in exported artifact metadata and difference-table generation. Actual screen-reader navigation remains **untested** (see §7).

### `VPD7` probe (reconcile 10 recorded / 8 analysed / 5 displayed across surfaces)

- **Code & export findings (verified by `visibility_fixture_10_8_5_reconciles_fit_display_and_freeze_baseline` in `crates/engine/tests/core_suite/graph_defaults.rs`):**
  - Analysis side (`ObservationAccounting` on `ResultSheet`): accurately reports `kind = Regression`, `analyzed = 8`, `omitted_excluded = 2`, `rows_omitted = 2`.
  - Display side (`ChartScene`): `should_draw_excluded_points` returns `false` on `LegacyV1` and `!spec.hide_excluded_points` on `UnifiedV1` (`crates/chart-core/src/lib.rs:56`). Switching `(Y scale, hide_excluded_points)` updates the **drawn** markers (`5` / `7` on `Log10`, `8` / `10` on `Linear`) without altering the fitted model (`n = 8`). **Newly captured metadata gap:** when `hide_excluded_points == false`, `crates/chart-core/src/xy/series.rs:1210-1219` emits `2` open grey `ScenePrimitive::Path` markers **without** pushing entries into `scene.plotted_points` (so `scene.plotted_points.len()` remains `5` on `Log10` and `8` on `Linear`). Any consumer reading `plotted_points` misses visible excluded marks.
  - Domain omission diagnostics: `ScaleDiagnostics` (`crates/chart-core/src/scales/mapping.rs:15`) tracks `non_positive_log_skipped` and `zero_log_skipped` separately from `XyHiddenTracker` (`crates/chart-core/src/xy/series.rs:1622`), which aggregates `domain_rejections` into `ChartWarning("non_positive_on_log_axis", ...)`.
  - Export side: standalone SVG carries `<title>` only (no `<desc>`, no `10`/`8`/`5` reconciliation). DOCX/PPTX carry the sheet title only in `descr`/`caption`.
- **Classification:** **Verified gap** for unified figure + caption + export reconciliation. Analysis accounting and display-scale invariance already work cleanly; cross-surface reconciliation and SVG/OOXML export metadata are missing.

---

## 4. Exact input fixtures and expected answers

### 4.1 Three-column everyday fixture (`Vehicle`, `Low`, `High`; `n = 4` each)

| Group | Values | Mean | Sample SD | SEM | 95% CI (`t₀.₉₇₅, df=3 = 3.182446`) |
|---|---|---:|---:|---:|---:|
| `Vehicle` | `2.0, 2.3, 2.7, 2.2` | `2.300000` | `0.294392` | `0.147196` | `[1.831557, 2.768443]` |
| `Low` | `4.1, 4.5, 4.8, 4.3` | `4.425000` | `0.298608` | `0.149304` | `[3.949848, 4.900152]` |
| `High` | `7.0, 7.5, 8.0, 7.3` | `7.450000` | `0.420317` | `0.210159` | `[6.781181, 8.118819]` |

- Expected `UnifiedV1` default (`252 × 180 pt`): `12` plotted points (`4 × 3`), mean crossbars, 95% CI bars (since `n = 4 > 3`), clean `preflight_check_scene` (`0` issues). Verified by `unified_v1_and_f211_correction_baselines_within_1e_9_pt`.

### 4.2 Equal-means fixture (Example a; `n = 6` each)

| Group | Values | Mean | Sample variance | Sample SD |
|---|---|---:|---:|---:|
| `Group 1` | `7, 7, 7, 13, 13, 13` | `10.0` | `54 / 5 = 10.8` | `3.286335345` |
| `Group 2` | `5, 9, 9, 11, 11, 15` | `10.0` | `54 / 5 = 10.8` | `3.286335345` |

- Expected `UnifiedV1` default (`252 × 180 pt`): all `12` individual points plotted (`6 + 6`), distinguishing the bimodal cluster from the central cluster despite identical mean and SD. Verified by `unified_v1_and_f211_correction_baselines_within_1e_9_pt`.

### 4.3 Visibility fixture (`10 / 8 / 5`)

| Record IDs | X (ID) | Y (Response) | Enters OLS fit | Visible on `Log10` Y (`hide_excluded = true`) | Reason |
|---|---:|---:|---|---|---|
| `1–2` | `1, 2` | `4, 6` | No | No | Explicitly excluded and hidden |
| `3–5` | `3, 4, 5` | `−2, −1, 0` | Yes | No | Non-positive (outside `Log10` domain; includes 1 exact zero) |
| `6–10` | `6, 7, 8, 9, 10` | `2, 4, 6, 8, 10` | Yes | Yes | Positive and inside frame |

- **Exact OLS fit on active `n = 8` points (`x = 3..10`):**
  - `mean_x = 6.5`, `mean_y = 27/8 = 3.375`
  - `S_xx = 42`, `S_xy = 149/2 = 74.5`
  - `slope = 149/84 ≈ 1.773809523810`
  - `intercept = −685/84 ≈ −8.154761904762`
  - `R² ≈ 0.987105953493` (`RSS ≈ 1.726190476190`, `TSS = 133.875`)
  - Fit crosses `y = 0` at `x = 685/149 ≈ 4.597315`
- **Expected counts by `(Y scale, hide_excluded_points)`** (fit invariant at `n = 8` in all 4 states):
  - `(Log10, true)` → `5` drawn points (`5` `plotted_points`) + `non_positive_on_log_axis` warning
  - `(Log10, false)` → `7` drawn points (`5` `plotted_points` + `2` excluded `Path` markers without `plotted_points` metadata) + `non_positive_on_log_axis` warning
  - `(Linear, true)` → `8` drawn points (`8` `plotted_points`), no log warning
  - `(Linear, false)` → `10` drawn points (`8` `plotted_points` + `2` excluded `Path` markers without `plotted_points` metadata), no log warning

### 4.4 Dose-gap fixture (Example c / `VPD2`)

| Dose (nM) | Response A (%) | Response B (%) | `A − B` (pp) | `B − A` (pp) |
|---:|---:|---:|---:|---:|
| `1` | `15` | `5` | `+10` | `−10` |
| `2` | `30` | `15` | `+15` | `−15` |
| `4` | `60` | `35` | **`+25`** | **`−25`** |
| `8` | `80` | `65` | `+15` | `−15` |
| `16` | `95` | `85` | `+10` | `−10` |

- Maximum observed gap is **`+25` percentage points at `4 nM`** (reversing subtraction yields `−25` pp). Does not establish relative potency.

---

## 5. Preserved `LegacyV1` and `UnifiedV1` graph and layout baselines

| Baseline set | Fixture file | Verifying test | Scope |
|---|---|---|---|
| **Historical `LegacyV1` (`360 × 260 pt`)** | [`crates/chart/tests/fixtures/legacy_v11_scenes.json`](../../crates/chart/tests/fixtures/legacy_v11_scenes.json) | `legacy_v11_scene_equivalence_within_1e_9_pt` in [`legacy_scene_equivalence.rs`](../../crates/chart/tests/chart_suite/legacy_scene_equivalence.rs) | 17 scenes: XY, Column, Grouped, Contingency, Parts-of-Whole, Survival, Histogram, Multivariate bubble + categorical, 7 Diagnostic plots, and a two-panel `LegacyV1` `LayoutSheet` (`1e-9 pt` tolerance). |
| **`UnifiedV1` (`252 × 180 pt`)** | [`crates/chart/tests/fixtures/unified_v1_baseline_scenes.json`](../../crates/chart/tests/fixtures/unified_v1_baseline_scenes.json) | `unified_v1_and_f211_correction_baselines_within_1e_9_pt` in [`legacy_scene_equivalence.rs`](../../crates/chart/tests/chart_suite/legacy_scene_equivalence.rs) | `unified_xy`, `unified_column` (3-column everyday fixture), `unified_equal_means` (Example a), and `unified_layout` (two-panel `UnifiedV1` `LayoutSheet`). All standalone graphs pass `preflight_check_scene`. |

---

## 6. `F2.11` historical correction-check triplet

Captured from the same historical `LegacyV1` (`360 × 260 pt`) configuration in [`crates/chart/tests/fixtures/unified_v1_baseline_scenes.json`](../../crates/chart/tests/fixtures/unified_v1_baseline_scenes.json):

| Role | Scene key | Inputs & baseline state | Notes |
|---|---|---|---|
| **Affected live graph** | `f211_affected_live` | `LegacyV1` XY with `Y = [-2, -1, 0, 2, 4]` on `Log10` Y. Plots `2` positive points (`[2, 4]`) and emits `non_positive_on_log_axis`. | Represents an existing saved graph that will encounter mark/warning corrections. |
| **Frozen copy** | `f211_frozen_copy` | Identical `LegacyV1` graph backed by a `DataSheet` with `frozen = true`. Matches `f211_affected_live` geometry within `1e-9 pt`. | **`sheet.freeze` currently only supports `DataSheet` and `ResultSheet`, not `GraphSheet`** (`ErrorCode::BadInput`, verified by `visibility_fixture_10_8_5_reconciles_fit_display_and_freeze_baseline`). A true frozen-graph snapshot item does not yet exist on `origin/main`. |
| **Unaffected control** | `f211_unaffected_control` | `LegacyV1` XY with `Y = [2, 4, 6, 8, 10]` on `Log10` Y. Plots all `5` points with zero domain-omission warnings. | Confirms historical fixes do not alter unaffected valid figures. |

---

## 7. Untested paths

These paths were **not** exercised in this headless baseline and remain open for later verification items:

- **External assistive technology:** VoiceOver, NVDA, Orca, and JAWS reading order and drill-down navigation over desktop canvas, SVG, PDF, DOCX, and PPTX outputs.
- **Physical printing & visual legibility at `89 mm`:** Ink contrast, line weights, greyscale readability, and simulated CVD readability on paper or rendered desktop frames.
- **Native Office viewer rendering:** Microsoft Word / PowerPoint / LibreOffice Impress reading order for exported DOCX captions and PPTX slides.
- **PDF accessibility tagging:** Tagged PDF structure tree / reading order inspection in Acrobat or equivalent PDF screen-reader viewers.
