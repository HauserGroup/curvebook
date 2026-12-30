# Scientific Figure Essentials

> **Status:** Adopted engineering specification (Pillar 3 — Exceptional Scientific Figures).
> **Scope:** **45** committed requirements — **12 Before 1.0 (`Pre-1.0`)** freeze-critical requirements (`FIG-A1`–`FIG-A12`: **8 Blockers**, **4 Foundations**) and **33 After 1.0 (`1.x`)** committed enhancements (`FIG-B1`–`FIG-B33`), aligned with [`ROADMAP.md` `R14.9`](../ROADMAP.md#r149-10-stability-freeze-desktop-triage-and-release-candidate-soak-10-gate) and [`R24.2`](../ROADMAP.md#r242-sheet-freezing-figure-layouts-printing--lab-preferences-post-beta).
> **Normative language:** **MUST**, **SHOULD**, and **MAY** follow RFC 2119 and RFC 8174.
> **Governing companions:** [Visualisation Philosophy](../visualisation-philosophy.md) (`VP1`–`VP8`), [Figure Design](../figure-design.md) (`F1`–`F6`), [Statistical Philosophy](../statistical-philosophy.md) (`SP1`–`SP11`), [Design Philosophy](../design-philosophy.md) (`DP1`–`DP7`), [Interface Design](../interface-design.md) (`I1`–`I9`, `U1`–`U13`), [Graphing & Layouts Implementation](../implementation/graphing-and-layouts.md), and [Clean-Room Policy](../clean-room.md).

---

## 1. Overview & Scientific Figure Rationale

CurveBook's third competitive pillar is **publication-ready scientific figures by default**: every graph compiled from a table or analysis MUST be honest, visually coherent across graph families, accessible in colour and greyscale, and ready for submission at printed journal width without manual repair (`F1.1`, `F1.3`, `F6.2`). Meaningful scientific customization — scales, intervals, annotations tied to live results, consistent multi-panel layouts, reusable named figure styles, and exact physical export dimensions — belongs inside CurveBook so that editing a cell or excluding a replicate updates every panel, bracket, table, and caption deterministically (`VP7.1`, `VP8.2`).

CurveBook deliberately separates **scientifically linked figure authoring** from **bespoke graphic illustration**. Scientists who need arbitrary illustration artwork (freeform schematics, custom vector icons, artistic layering, or decorative page layouts) SHOULD export clean, editable SVG or PDF from CurveBook — with selectable text or outlined glyphs and exact physical width scaling — and finish bespoke artwork in a dedicated vector illustration editor or external vector graphics tool. Keeping that boundary sharp lets CurveBook deliver high-craft scientific figures without inheriting illustration-suite complexity (`DP2.5`, `U13`).

In accordance with [`README.md`](README.md), this specification uses a strictly binary **Before 1.0 (`Pre-1.0`)** vs. **After 1.0 (`1.x`)** release-boundary classification governed solely by scientific-integrity, schema-freeze, and `R14.9`/`R24.2` readiness criteria, without calendar dates, duration estimates, or velocity assumptions.

### Scope Summary

| Phase | Committed Scope | Primary Objective |
|---|---|---|
| **Phase A — Before 1.0 (`Pre-1.0`)** | **12** requirements (`FIG-A1`–`FIG-A12`; **8 Blockers**, **4 Foundations**) | Lock honest scientific defaults (`VPD4`, `VPD5`, `VPD6`, `VPD8`, `VP4.4`, `VP4.9`, `VP8.1`, `SP7.4`, `SP8.6`), unified `FigureStyle` (`FD1`/`FD2`), built-in accessible palette baseline, bulk dataset formatting & override reset, and crop-to-content / editable vector export before the `1.0` schema and defaults freeze (`R14.9`). |
| **Phase B — After 1.0 (`1.x`)** | **33** requirements (`FIG-B1`–`FIG-B33`) | Deliver unified reference guides and scale bars, complete categorical/paired/multivariate/clustering/ROC/survival/Cox visual coverage, clustered heatmap essentials (`F4.14`/`FD22`), live scientific annotations and embedded tables, `R24.2`-deferred UI & layout polish (direct legend dragging, custom palette editor with live CVD simulation, shared layout legends & bulk panel resize, `GraphSheet` freezing), and monochrome Office export without bloating the desktop chrome. |
| **Total** | **45** requirements | Complete Pillar 3 figure specification (`12` Before 1.0 + `33` After 1.0). |

---

## 2. Philosophy Positions, Defaults & Explicit Boundaries

### 2.1 Core Positions (`VP1`–`VP8`, `F1`–`F6`, `SP2`, `SP7.4`, `SP8.6`, `DP2.5`)

1. **Show the data and independent units (`VP1`, `SP2`, `F4.1`).** Default continuous group graphs MUST display individual observations (deterministic beeswarm or strip placement, `F4.2`) beneath a mean crossbar and 95% confidence interval (`n > 3`), omitting dynamite bars by default. Paired and repeated observations MUST stay visually linked and break connecting lines at missing, excluded, or hidden values (`VP1.2`, `F4.9`). Nested designs MUST visually separate independent experimental-unit summaries from sub-unit measurements (`VP1.5`, `VP1.6`, `SP2.3`).
2. **One scene, one style system (`F1.2`, `F1.3`, `F2.1`–`F2.8`).** Every backend (interactive canvas, CPU rasterizer, SVG, PDF, EMF, PPTX/DOCX) MUST render the exact same compiled `ChartScene`. Every graph family MUST read typography (`12` / `10` / `8.5` / `7.5 pt` base sizes, `F2.2`), stroke weights (`F2.4` floor `0.25 pt`), markers (`F2.5` equal-area cycle), and spacing (`F2.6` `2/4/6/8/12 pt`) from a single `FigureStyle` cascade (built-in → project/named style → graph → series → element, `F2.7`), with shared guide rendering for axes, ticks, legends, and colour bars (`F2.8`).
3. **Honest uncertainty and statistical provenance (`VP4`, `VP8`, `SP7.4`, `SP8.6`, `F4.5`–`F4.6`).** Every error bar, whisker, and band MUST identify what it represents (e.g., SD, SEM, 95% CI, prediction band, Tukey `1.5 × IQR`). Every generated statistical annotation (brackets, compact letters, model equations, embedded tables) MUST remain live-linked to a `ResultSheet`. Multi-comparison figures MUST account for the full comparison family (`SP8.6`, `VP4.9`) and compact letter displays MUST state the non-difference rule with test name and $\alpha$ (`SP7.4`).
4. **Perceptual colour and redundant encoding (`VP5`, `F4.7`, `F4.10`–`F4.15`).** Distinct series MUST remain distinguishable in greyscale and under colour-vision deficiency (shape or dash cues alongside colour). Built-in sequential colour maps MUST be strictly monotonic in OKLab lightness; diverging maps MUST centre symmetrically on a meaningful reference value (`F4.13`) with balanced mirrored-stop lightness (`F4.10`) and light centres on white paper (`F4.11`).
5. **Grow capability without growing complexity (`DP2.5`, `U13`).** Every new figure capability MUST pass the `U13` complexity test: consolidate overlapping micro-controls into one clean primitive, preserve learned locations (`DP2.2`), surface modified settings inside collapsed groups, and keep routine figure creation short while staging specialist options cleanly (`DP2.4`).

### 2.2 Explicit Scope Boundaries & Nuanced Distinctions

| Domain | In Scope (CurveBook Scientific Figures) | Out of Scope (Bespoke Illustration / Integrity Rejects) |
|---|---|---|
| **Annotations & Graphics** | Scientifically linked annotations whose values or positions depend on live data or results: pairwise comparison brackets, compact letter displays, Knuth-laid-out model equations, live-linked embedded data/results/info tables, axis reference lines/bands, identity lines, scale bars, repelled point labels, and wrapped text callouts (`VP8.2`, `F4.6`). | Arbitrary object rotation of non-directional shapes, multi-level illustration grouping hierarchies, canvas position-lock layers, decorative drop shadows/bevels/borders, custom plot-area wallpaper or decorative background fills (`F5.5`), 3D perspective/depth distortion (`VP2.4`, `F5.2`), and legacy raster imports (`BMP`, `GIF`) or `EPS` vector export. |
| **Range Bars vs. Truncated Magnitude Bars** | **Genuine interval / range bars** spanning explicit `[min, max]` or `[lower, upper]` endpoints (`VP3.1`, `F4.4`), where both endpoints carry meaning and are preserved cleanly on the axis. | **Floating magnitude bars** that encode an amount by bar length while hiding the zero baseline (`VP3.1`, `F4.4`). Linear amount bars default to zero (and explicit ratio bars to one); user axis overrides that clip a bar baseline MUST raise a dismissible `VPD4` warning suggesting dots rather than silently distorting length. |
| **Grouping Brackets vs. Statistical Brackets** | **Non-statistical grouping brackets** (visually bracketing experimental strata, cohorts, or treatment blocks with plain categorical labels, never claiming inference) AND **live-linked statistical comparison brackets** backed by a `ResultSheet` (`F4.6`, `SP8.6`). | **Detached statistical significance annotations** masquerading as live results (freehand stars or unlinked *P*-value labels without custom-text provenance). Typed custom text on a bracket (`BracketLabelMode::Custom`) MUST be explicitly flagged as custom text in the Inspector, preflight, and methods report (`F4.6`). |
| **Style System vs. Micro-Overrides** | Named reusable figure styles and templates (`F2.7`), bulk dataset formatting, 4-group `Apply Graph Style` (`F6.1`), and one-click override reset. | Per-individual-bar, per-individual-error-bar, or per-tick decorative colour/stroke/dash micro-override pickers that break `F1.3`/`F2.1` visual consistency and bloat the Inspector (`DP2.5`). |
| **Colour Maps & Framing** | Perceptually uniform sequential/diverging palettes (`F4.10`–`F4.13`), CVD/greyscale checks (`VP5.2`), quiet open L-axes and opt-in subtle `F2.2` gridlines (`F5.5`, `F5.6`). | Rainbow/jet heatmaps, unlabelled dark-centre defaults on white paper (`F4.11`), boxed/heavy default gridlines, or blank dummy rows/columns used to fake bar spacing (replaced by explicit cluster gaps per `F2.9`/`F4.14`). |

---

## 3. Phase A — Before 1.0 (`Pre-1.0`) Freeze-Critical Requirements (12)

Phase A locks every schema field, default representation, honesty warning, style baseline, and vector export contract required before the `1.0` schema and defaults freeze ([`ROADMAP.md` `R14.9`](../ROADMAP.md#r149-10-stability-freeze-desktop-triage-and-release-candidate-soak-10-gate)). Classification into **Before 1.0** (`8` **Blockers** for scientific-integrity defaults/honesty + `4` **Foundations** for style, distribution, planning, and export contracts) vs. **After 1.0** is strictly binary with zero calendar or duration estimates. Additive UI/layout polish items deferred under [`R24.2`](../ROADMAP.md#r242-sheet-freezing-figure-layouts-printing--lab-preferences-post-beta) (direct legend dragging, custom palette editor with live CVD simulation, shared layout legends & bulk panel resize, and `GraphSheet` freezing) are canonically specified in Phase B (`After 1.0` / `1.x`).

### Before 1.0 Readiness Summary

| ID | Capability | Delivery Role | Current State | Roadmap ID |
|---|---|---|---|---|
| **`FIG-A1`** | Nested SuperPlot visual hierarchy | Blocker | `partial` | `VPD8` |
| **`FIG-A2`** | Box plots & full violins with all individual points | Foundation | `partial` | `R24.1` |
| **`FIG-A3`** | Paired difference & estimation plots | Blocker | `partial` | `VPD6` / `R33` |
| **`FIG-A4`** | Multiple-comparison contrast forest plot | Blocker | `partial` | `R33` |
| **`FIG-A5`** | Unified residual diagnostics across ANOVA & *t*-tests | Blocker | `partial` | `R33` |
| **`FIG-A6`** | Nonlinear & regression residual-vs-X plot (weighted) | Blocker | `partial` | `R33` |
| **`FIG-A7`** | Prospective power-vs-effect-size graph | Foundation | `missing` | `new` |
| **`FIG-A8`** | Visual distinction of interpolation & extrapolation | Blocker | `partial` | `VPD5` |
| **`FIG-A9`** | Live-linked comparison brackets (`k of m`, subset picker, Remove All) & CLD provenance | Blocker | `partial` | `R24.1` |
| **`FIG-A10`** | Explicit warnings for undrawn/off-scale data & non-zero bar baselines | Blocker | `partial` | `VPD4` |
| **`FIG-A11`** | Unified `FigureStyle`, accessible palette baseline, bulk dataset formatting & override reset | Foundation | `partial` | `R24.1` |
| **`FIG-A12`** | Publication export: crop-to-content, text-as-outlines toggle & vector width scaling | Foundation | `partial` | `R24.2` |

### 3.1 Honest Distribution, Nested, Paired & Multi-Comparison Views

- **FIG-A1 — Nested SuperPlot visual hierarchy (`VPD8`, `VP1.5`, `VP1.6`, `SP2.3`).**
  - For nested tables and nested analyses, default graphs MUST render individual sub-unit observations (e.g., cells or technical replicates) at lower visual prominence (smaller or translucent points, or a density outline when crowded) grouped by experimental unit, beneath prominent independent experimental-unit summaries (larger unit-mean/median symbols with ink edge per `F4.15`) and the group-level summary + 95% CI computed across independent units.
  - The figure legend or generated caption MUST report the independent unit count $n$ separately from total observation count, and MUST disclose whenever sub-unit points are replaced by a density summary (`VP1.5`, `VP8.4`).
- **FIG-A2 — Box plots and full violins with all individual points superimposed (`VP1.1`, `F4.1`, `F4.5`).**
  - Desktop graph chooser (`graph_modals/change_graph_type.rs`) and Graph Inspector MUST expose box-and-whisker plots with all individual observations superimposed (wiring the existing engine GDO).
  - Violin plots MUST support superimposing all individual observations over a **full** symmetric violin (extending existing half-violin overlays) using deterministic beeswarm/jitter placement (`F4.2`), keeping median/quartile reference rules legible behind points (`F5.6`), and naming whisker/density definitions and per-group $n$ (`F4.5`, `VP1.1`).
- **FIG-A3 — Paired difference & estimation plots (`VP1.2`, `VP4.3`, `VPD6`, `SP1.4`).**
  - Paired, blocked, and two-group analyses MUST offer a companion estimation view (observations linked by pair/block alongside the estimated contrast and its confidence interval on a zero-referenced difference axis, or ratio-1 axis for log-ratio designs), while leaving raw table-only graphs free of inferred results (`VP4.3`).
  - Any sampling distribution rendered beside a contrast interval MUST come from the same method that produced the interval (`VP4.7`).
- **FIG-A4 — Multiple-comparison contrast forest plot (`SP8.6`, `VP1.3`, `VP4.7`, `VP4.9`).**
  - For multi-comparison families (post-hoc ANOVA, Dunnett, Games–Howell, Tukey–Kramer, Šídák, Bonferroni, Scheffé, Holm–Bonferroni, Holm–Šídák, Hochberg, Hommel, FDR, Dunn rank-sum, and linear trend), CurveBook MUST provide a contrast forest plot displaying every contrast in the family against the zero (or ratio-1) reference line without filtering out non-significant pairs (`SP8.6`, `VP4.9`).
  - The plot MUST faithfully reflect `MultiplicityMethod::interval_coverage()` (`crates/doc/src/analysis/multiplicity.rs`):
    - **`IntervalCoverage::Simultaneous`** (`TukeyHsd`, `Dunnett`, `GamesHowell`, `DunnettT3`, `TamhaneT2`, `Bonferroni`, `Sidak`, `Scheffe`): draw the procedure's simultaneous family confidence intervals and label them explicitly as `"simultaneous"`.
    - **`IntervalCoverage::Marginal`** (`None`, `FisherLsd`): draw marginal confidence intervals explicitly labelled `"marginal"` alongside the `SP8.6` expected-false-positive note.
    - **`IntervalCoverage::Omitted`** (`HolmBonferroni`, `HolmSidak`, `Hochberg`, `Hommel`, `BenjaminiHochbergFdr`, `BenjaminiYekutieliFdr`, `TwoStageBkyFdr`, `Duncan`, `NewmanKeuls`, `DunnRankSum`, `LinearTrend`): **MUST NEVER fabricate simultaneous confidence intervals** (`VP1.3`, `VP4.7`). Render contrast point estimates (with optional user opt-in intervals where statistically valid, explicitly labelled `"marginal (unadjusted for multiplicity)"`) alongside adjusted *P* or *q* values, stating clearly on the figure and caption that simultaneous family CIs are omitted for that procedure (`SP8.6`).

### 3.2 Unified Model & Study Diagnostic Plots

- **FIG-A5 — Unified residual diagnostics across ANOVA and *t*-tests (`VP4.4`, `SP6.6`, `SP3.3`, `DP2.5`, `U3`).**
  - ANOVA and *t*-test analyses MUST produce a structured residual table (observed, fitted/predicted, raw residual, and standardized/studentized residual where applicable) as a first-class result tab.
  - Residual diagnostic plots (`NormalQqPlot`, signed `ResidualVsPredicted` / `HomoscedasticityPlot`, and `ActualVsPredictedPlot`) MUST consume true model residuals — fixing any legacy path that plotted raw column values as a Q-Q plot and replacing any non-functional decorative Q-Q preview icon in the ANOVA dialog with real diagnostic graph creation/navigation.
  - Diagnostic plots MUST report visual checks without prescribing automatic test switches or outlier removals (`SP3.3`).
- **FIG-A6 — Nonlinear and regression residual-versus-X plot (weighted when weighted) (`SP6.6`, `SP8.1`, `VP4.4`).**
  - Nonlinear and linear regression residual tables MUST include the predictor `X` column alongside `Y`, predicted `Y`, raw residual, and weighted residual.
  - CurveBook MUST provide a first-class **Residual vs. X** diagnostic graph (`DiagnosticPlotKind`) with a $y = 0$ reference line (`F5.4`). When the linked fit uses weighting, the diagnostic plot MUST automatically plot weighted residuals and label the Y-axis accordingly (`SP8.1`).
- **FIG-A7 — Prospective power-versus-effect-size graph (`SP11.1`, `SP2.1`).**
  - Alongside the existing prospective power sensitivity table (`power_studio`), CurveBook MUST render a live-linked graph of statistical power ($1 - \beta$) versus user-specified difference to detect (effect size) across the planned design parameters, with a subtle target-power reference line (e.g., $0.80$).
  - In compliance with `SP11.1`, this graph MUST operate strictly on prospective/external assumed effect sizes for study planning and MUST NOT accept or display post-hoc observed power computed from a finished analysis's own estimate.

### 3.3 Inference Integrity, Fit Boundaries & Data-Loss Warnings

- **FIG-A8 — Visual distinction of interpolation and extrapolation (`VP8.3`, `VP8.6`, `VPD5`, `SP6.3`).**
  - Newly fitted curves MUST span only the observed predictor range `[x_min_fit, x_max_fit]` by default (`VP8.6`).
  - When the author opts to extend a curve beyond the fitted range, the extrapolated segment MUST be visually distinguished at the exact data boundary — using a dashed extension by default (or an explicit boundary tick + label when dashing already encodes series identity) while keeping the curve's standard stroke width and opacity (`VP8.6`, `VPD5`).
  - Extrapolated derived midpoints (such as an `EC50`/`IC50` outside the observed concentration span) MUST display a distinct on-figure marker/cue paired with a caption/result note (`SP6.3`, `VPD5`).
- **FIG-A9 — Live-linked comparison brackets (`k of m`, subset picker, Remove All) & CLD provenance (`SP8.6`, `VP4.8`, `VP4.9`, `SP7.4`, `F4.6`).**
  - Statistical comparison brackets MUST remain live-linked to a `ResultSheet`, reporting numeric *P* or *q* values and adjustment names by default (`VP4.8`; stars remain opt-in), with a desktop comparison subset picker and a one-click undoable **Remove All** action for clearing generated comparison brackets cleanly.
  - CurveBook MUST NOT auto-select a subset of comparisons by default (`SP8.6`, `VP4.9`). Whenever the author displays a subset of a comparison family on a figure (for example, showing only selected pairs or significant pairs via the subset picker), the compiled figure MUST display an explicit on-figure family count — `"k of m comparisons shown"` (localized via `catalog.tsv`) — and the generated caption MUST state the exact selection rule (`SP8.6`, `VP4.9`, `VP8.4`).
  - Any figure carrying a Compact Letter Display MUST emit the `SP7.4` caption statement naming the test and $\alpha$ and clarifying that groups sharing at least one letter do not differ significantly under that test (never implying that differing overlapping letter sets such as `ab` vs. `bc` denote a difference or that a shared letter proves equality).
- **FIG-A10 — Explicit warnings for undrawn/off-scale data and non-zero bar baselines (`VP8.1`, `VPD4`, `VP3.1`, `F4.3`, `F4.4`, `F5.10`).**
  - Points omitted from rendering due to scale domain (non-positive values on log/reciprocal scales), axis breaks, or manual axis-range clipping MUST emit a structured `ChartWarning` with exact counts and cause, visually distinct from optional styling advisories (`VP7.2`, `VP8.1`, `F4.3`).
  - New linear amount bars MUST include zero by default; ratio bars explicitly flagged as ratios MUST anchor at `1` (`VP3.2`, `F4.4`). If a user sets a manual axis range that hides the baseline of a magnitude bar, CurveBook MUST emit a dismissible `VPD4` advisory warning naming the clipped baseline and suggesting dot/strip plots while preserving the author's chosen range (`VP3.1`, `F5.10`).

### 3.4 Unified Figure Style, Bulk Dataset Editing & Publication Export

- **FIG-A11 — Unified `FigureStyle`, built-in accessible palette baseline, bulk dataset formatting (`Select Datasets…`), and override reset (`F2.1`–`F2.7`, `F4.7`, `F4.10`, `F6.1`, `FD1`, `FD2`, `VP5.1`).**
  - Building on the `FigureStyle` (`UnifiedV1`/`LegacyV1`) and 4-group `StyleCopyGroups` (`Colour`, `Frame and axes`, `Error bars and legend`, `Marks and annotations`) foundations already in `crates/doc` (`R24.4`/`R34.2`), every graph MUST resolve through the complete `F2.7` cascade (`FD1`), default to CurveBook's built-in perceptually uniform, CVD- and greyscale-safe colour palettes (`VP5.1`, `F4.7`, `F4.10`), and support all four independent `graph.applyStyleFrom` style-copy groups (`F6.1`, `FD2`). *(User-created custom colour schemes and the live CVD simulation editor ship `After 1.0` in `FIG-B28`.)*
  - The Graph Inspector MUST support bulk dataset formatting across all datasets or an explicit user-chosen subset (`Select Datasets…` — e.g., symbol size, error-bar metric, fill opacity, connecting-line toggle) in one atomic undoable command, paired with explicit **"Reset overrides"** actions at point, series, and graph scope that restore inherited `FigureStyle` defaults and report the count of preserved/cleared overrides (`F2.7`, `F6.1`).
- **FIG-A12 — Publication export: crop-to-content, text-as-outlines desktop toggle, and vector width scaling (`VP7.1`, `VP8.2`, `DP2.5`, `DP3`, `U13`).**
  - All graph and layout exports (SVG, PDF, PNG, TIFF, JPEG, EMF, PPTX, DOCX) MUST support a reliable **Crop to content** option computed from the exact compiled `ChartScene` ink bounding box (plus configurable minimal margin from the `F2.6` scale), eliminating manual post-export trimming.
  - The desktop SVG and PDF export dialogs MUST expose the existing engine **Text mode** toggle (**Editable text** vs. **Convert text to outlines**, plus font embedding for SVG where supported), preserving clean round-trip workflows into a dedicated vector illustration editor while keeping `EPS` export rejected.
  - Vector exports (SVG and PDF) MUST support **Exported width: actual size or scaled physical width** (mm/cm/in/pt, preserving aspect ratio and running `F2.3`/`F2.4` preflight at the final exported width) matching existing bitmap width scaling and NEVER mutating the source `GraphSpec` or `LayoutSheet` (`VP8.2`).

---

## 4. Phase B — After 1.0 (`1.x`) Committed Enhancements (33)

Phase B delivers all **33** committed `After 1.0` (`1.x`) figure requirements (`FIG-B1`–`FIG-B33`), organized into six cohesive subsystems designed around shared primitives rather than ad-hoc per-dialog toggles (`DP2.5`), and absorbing the `R24.2`-deferred palette, legend, multi-panel layout, and graph-freezing enhancements.

### 4.1 Unified Reference Guides, Axes & Scale Bars (6)

- **FIG-B1 — Unified reference-line, extra-tick & shaded-band primitive (`VP6.2`, `F2.2`, `F5.6`, `DP2.5`).**
  - Consolidate extra axis ticks, reference lines, and shaded reference bands into a single axis-guide primitive (`AdditionalTick` / `AxisThreshold` unified model) specifying: axis (`X`, `Y`, `Y2`), scalar value or `[min, max]` band range, optional tick mark + text label, optional guide line or translucent band fill, and draw order (`BehindData` default per `F5.6`, or `OverData` opt-in).
  - Reference strokes MUST inherit the `F2.2` `reference` role (`0.75 pt`, dashed, neutral ink) by default without exposing per-tick decorative colour/thickness/dash micro-pickers.
- **FIG-B2 — Opt-in subtle major & minor gridlines (`VP6.2`, `F2.2`, `F5.5`, `F5.6`).**
  - Provide clean axis toggles for major and minor gridlines (strictly off by default per `F5.5`), rendered behind data marks using the `F2.2` `grid` stroke role (`0.5 pt`, dotted, 20%–25% black on white paper) without decorative colour or stroke-style pickers.
- **FIG-B3 — XY 1:1 line of identity (`VP6.2`, `VP3.4`).**
  - Any XY graph MUST allow enabling a live 1:1 identity reference line ($y = x$, clipped to the shared positive/finite domain on linear or log scales) using the `F2.2` `reference` stroke role.
- **FIG-B4 — Independent axis visibility & L-shaped scale bars (`F2.2`, `F2.8`, `F6.6`, `VP3.4`, `VP8.4`, `DP2.4`).**
  - Support independent show/hide for `X`, left `Y`, and right `Y2` axis spines, ticks, and tick numbering (enabling right-Y-only panels, linked grid edges per `F6.6`, and clean trace layouts).
  - Provide a **Scale bar** axis mode that hides Cartesian spines/ticks and draws an L-shaped (or single-axis) scientific scale bar for electrophysiology, microscopy, and time-series traces, with explicit data-unit lengths, style options (line weight from `F2.2`, optional end caps), unit text labels, direct drag repositioning, and delete/undo via `Session::execute`.
- **FIG-B5 — Axis direction, exact geometry & tick precision (`VP2.3`, `VP3.4`, `F2.8`, `F3.3`, `F3.5`, `F6.2`, `F6.3`).**
  - **Reversed axes:** Any continuous axis (`Linear`, `Log10`, `Log2`, `Ln`, `Logit`, `Probit`, `Reciprocal`) MUST support direction reversal (`reversed: bool`, e.g., ocean depth, PCR $C_t$ values, descending concentrations), keeping ticks, data, error bars, bands, and guides aligned without mutating data.
  - **Exact plotted axis lengths:** Allow setting exact physical `X` and `Y` plotted axis lengths (mm/cm/in/pt) independently of outer label margins, guaranteeing identical data-frame geometry across panels (`VP3.4`, `F6.2`, `F6.3`).
  - **First tick & tick decimals:** Add an explicit **First tick** anchor alongside major tick interval (`F3.5`) and an explicit **Decimal places** override (`Auto` vs. fixed `0..=6`) applied uniformly across all ticks on an axis (`F3.3`).
- **FIG-B6 — Independent category ordering with identity-bound colours (`VP2.3`, `VP6.1`, `F5.10`, `F6.4`).**
  - Column and grouped graphs MUST allow reordering categories at the graph level independently of source table column/row order (`VP2.3`, matching existing multivariable level ordering).
  - Category/series colours MUST bind to level identity (column/level key) rather than positional slot index so reordering categories never causes silent colour swaps (`VP6.1`, `F6.4`).

### 4.2 Categorical, Paired, XY, Regression & Agreement Visuals (5)

- **FIG-B7 — Complete tidy (`MultipleVariables`) categorical graphs (`VP1.1`, `VP1.2`, `VP2.4`, `VP5.1`, `F4.1`, `DP1`).**
  - Expose **violin plots** (existing engine GDO), summary symbols, and **subject-linked before–after strip plots** (connecting paired/repeated observations by subject ID, explicitly omitting dynamite bars per `F4.1`) directly from `MultipleVariables` tables in desktop categorical graph creation and Inspector.
  - Decouple the **colour grouping factor** from the **X-axis grouping factor** in multivariable summary mode so two-factor tidy summaries match scatter-mode flexibility (`VP2.4`, `VP5.1`).
  - Extend vertical/horizontal orientation rotation (`CartesianOrientation::Horizontal`) to **contingency** and **multivariable categorical** graphs so long category labels stay horizontal (`VP6.3`, `F3.4`).
- **FIG-B8 — Floating range/interval bars (`VP3.1`, `F4.4`, `F4.5`).**
  - Expose the existing engine floating range-bar GDO spanning explicit `[min, max]` (or `[lower, upper]`) endpoints in the desktop graph chooser and Inspector, with mandatory endpoint/range labelling in legend/caption (`F4.5`). This GDO is strictly an interval representation and MUST NOT be used to draw baseline-truncated magnitude bars.
- **FIG-B9 — XY horizontal error bars, band styles & continuous symbol fills (`VP4.1`, `VP4.2`, `F2.2`, `F4.5`, `F4.10`, `F4.12`, `F4.13`, `F5.6`).**
  - Expose existing engine **horizontal X error bars** on XY graphs in the desktop Inspector.
  - Expose a clean **band rendering mode** (**Shaded area**, **Dashed boundary lines**, or **Solid boundary lines**) in desktop for linear regression, nonlinear regression, survival, and XY data-error bands (rendered behind data curves per `F5.6`).
  - Expose CurveBook's full built-in perceptually uniform sequential and diverging continuous colour maps on multivariable scatter and bubble plots (preserving the `F4.12` dark symbol outline at light ramp ends).
- **FIG-B10 — Paired differences, nested estimation & Bland–Altman ratio mode (`SP1.3`, `SP1.4`, `SP2.2`, `SP2.3`, `SP3.1`).**
  - Paired *t*-tests and Wilcoxon paired analyses MUST generate a first-class **paired differences or log-ratios** result table and companion estimation graph directly from the analysis without requiring manual column-math transforms.
  - Extend the **Estimation Plot** (mean difference with confidence interval) to accept **Nested** tables and nested *t*-tests consistently with Column and Multiple Variables tables.
  - Add **Ratio vs. Average** mode to Bland–Altman agreement plots alongside additive difference and percent difference, with reference line at `1.0` and geometric/multiplicative limits of agreement (`SP1.3`, `SP3.1`).
- **FIG-B11 — Nonlinear model comparison overlay, drawn X range & nested residuals (`SP6.3`, `SP6.4`, `SP6.6`, `SP3.7`, `DP2.5`, `DP4.3`).**
  - When comparing two nonlinear models (AICc or Extra-SS *F*), the companion graph MUST overlay **both compared models** clearly distinguished by stroke/colour and labelled by model name rather than drawing only the first model or hiding the non-preferred candidate based on a $P$ threshold (`DP4.3`, `SP6.4`).
  - Expose **drawn fitted curve Start X and End X** fields in desktop nonlinear regression formatting (matching linear regression), automatically triggering `FIG-A8` (`VP8.6`) dashed extrapolation cues whenever the drawn range extends beyond observed predictor values.
  - Extract residuals from **nested one-way ANOVA** and **nested *t*-tests** and feed them directly into the unified residual diagnostics plots (`FIG-A5`).
  - *Cross-spec link:* Unified `"Create a new graph of results"` across Transform dialogs is canonically specified in [`02-everyday-desktop-workflows.md`](02-everyday-desktop-workflows.md) (`EW-B03`).

### 4.3 Multivariate, Clustering, ROC & Survival Figures (4)

- **FIG-B12 — Automatic volcano and ROC companion graphs & multi-curve ROC overlay (`U5`, `SP2.1`, `VP2.1`, `F4.7`, `F5.4`).**
  - Running **Multiple *t*-tests** MUST automatically create (or offer pre-checked by default) its companion **Volcano plot** (`U5`).
  - Running **ROC curve analysis** MUST automatically create its companion **ROC graph** (`U5`).
  - ROC graphs MUST support **overlaying multiple ROC curves** from multiple columns or analyses on one shared frame with the 1:1 chance diagonal (`F5.4`), distinct colour + dash/marker encoding (`F4.7`), and per-curve AUC + CI entries in the legend/table.
- **FIG-B13 — Unified PCA figure suite (`VP2.4`, `VP4.4`, `VP5.1`, `F2.12`, `F4.12`, `F5.4`, `DP2.5`, `U13`).**
  - Consolidate PCA visual outputs into one coherent family (avoiding redundant auto-generated graphs):
    - **Scree & proportion-of-variance plot:** eigenvalues with Kaiser $= 1$ reference line, toggled or paired with individual and cumulative proportion-of-variance bars/curve and cumulative threshold line.
    - **Standalone PC scores plot:** user-selectable pair `(PC_i, PC_j)` for any valid components (not limited to PC1/PC2), with optional row-title point labels and **point fill colour mapped from any chosen categorical or continuous variable** (defaulting to explicit user selection rather than silently hardcoding the first categorical column).
    - **Standalone PC loadings plot:** variable loading vectors drawn with `F2.12` shared arrows and repelled `F3.7` labels, separated cleanly from score clouds (`VP2.4`).
    - **Biplot:** shares the exact same grouping/colouring and labelling controls as the standalone scores plot (`DP2.5`).
- **FIG-B14 — Clustering $k$-selection & observation diagnostic plots (`VP1.1`, `VP4.4`, `F5.4`, `SP2.1`, `DP2.5`).**
  - Provide the full visual cluster-count toolkit directly from clustering analyses and the desktop graph chooser:
    - **Elbow plot** (within-cluster sum of squares vs. $k$),
    - **Average silhouette plot** (mean silhouette width vs. $k$),
    - **Gap statistic plot** vs. $k$ with $1$-SE error bars and optimal $k^*$ marker (exposing existing engine chart in desktop),
    - **Per-observation silhouette plot** for hierarchical or $k$-means clustering (rows or columns), sorted by cluster and silhouette score with an average-silhouette reference line so poorly assigned observations stand out immediately (`VP1.1`).
- **FIG-B15 — Survival & Cox proportional-hazards figure suite (`SP1.1`, `SP1.7`, `SP2.1`, `SP5.2`, `SP6.6`, `SP8.1`, `SP8.3`, `SPA25`, `VP4.6`, `VP6.2`, `VP8.1`, `VP8.2`, `DP2.4`, `DP2.5`).**
  - **Censor & event marks:** Expose the existing engine switch for survival **censor tick marks** (on by default per `VP8.1`) in the Graph Inspector, plus an optional mode showing symbols at all event/censored points.
  - **Survival uncertainty bars:** Support **error bars** (SE or 95% CI, symmetrical or asymmetrical, keeping asymmetric log-log CI as the sound default) at time points in addition to shaded/dashed bands.
  - **Number-at-risk cumulative censored counts:** Add an opt-in row per arm in the axis-aligned Number-at-Risk table displaying **cumulative censored counts** at each major X tick (`SP5.2`, `SP8.3`).
  - **Median-survival drop line:** Provide an opt-in live-linked reference line at 50% survival with vertical drop line(s) down to each arm's median survival time on the X axis (`SP1.7`, `VP6.2`, `VP8.2`).
  - **Cox covariate-profile survival curves:** Wire existing engine covariate-profile adjusted survival curves into the desktop Cox modal so hazard ratios pair directly with absolute survival curves (`SP1.7`).
  - **Cox per-level log-minus-log ($\ln(-\ln \hat{S}(t))$) diagnostic plot:** Plot separate curves per categorical covariate level/stratum against $\ln(t)$ (or $t$) to inspect proportional-hazards parallelism visually alongside scaled Schoenfeld residuals (`SPA25`, `SP8.3`).
  - **Unified Cox residual diagnostics view:** Consolidate **martingale**, **deviance** (against linear predictor and against hazard ratio), **scaled Schoenfeld** (against time / transformed time with smooth trend and $0$ reference), and **Cox–Snell** cumulative-hazard residual plots into one unified Cox diagnostic graph family (`SP6.6`, `SP8.1`, `DP2.5`).

### 4.4 Heatmap Essentials (6)

- **FIG-B16 — Clustered heatmaps with Bar-Joseph optimal leaf ordering & attached row/column dendrograms (`F4.14`, `FD22`, `VP2.3`, `DP2.5`).**
  - Implement exact **Bar-Joseph, Gifford & Jaakkola (2001)** optimal leaf ordering (`curvebook-stats-multivariate` / `curvebook-stats`) with deterministic tie-breaking (`F4.2`) so adjacent leaves minimize summed pairwise distance while preserving exact tree topology.
  - Support attaching **both row and column dendrograms** to heatmaps (including distance-matrix heatmaps created directly from hierarchical clustering/distance tables), sharing the identical optimal leaf order between dendrogram and matrix cells. Saved legacy heatmaps keep their prior order under `F2.11`.
- **FIG-B17 — Cluster gaps (`F4.14`, `FD22`, `F2.6`).**
  - When a cut height or cluster partition is active on rows or columns, separate resulting clusters with a clean **`4 pt` gap** (or **`2 pt`** when cell width/height is below `4 pt`, staying on the `F2.6` spacing scale), plus optional uniform inter-cell/row/column set gaps. Gaps shift cell coordinates only and never alter values or colours.
- **FIG-B18 — Square-cell lock (`VP3.4`, `F6.2`).**
  - Support `Auto`, `Rectangular`, and **`Square`** cell-aspect modes on heatmaps (defaulting to `Square` on symmetric correlation and distance matrices) so matrix geometry stays distortion-free.
- **FIG-B19 — 3-stop diverging colour map (`F4.10`, `F4.11`, `F4.13`).**
  - Support 3-stop diverging gradients (`low`, `mid`, `high`) with an explicit numeric midpoint (default `0.0` for signed/z-score/correlation/log-FC data) and symmetric `center ± half_width` mapping (`F4.13`), labelling the centre tick on the colour bar and raising the `F5.10` advisory for one-sided data.
- **FIG-B20 — Unambiguous missing/excluded cell marker (`VP5.1`, `VP8.1`, `F4.3`).**
  - Render blank, missing, or user-excluded heatmap cells with a crisp **`'×'` cross marker** (in contrast-checked neutral ink over paper fill) so missing/excluded cells are never confused with zero or extreme colour values.
- **FIG-B21 — Heatmap titles, label thinning & non-destructive orientation (`VP2.3`, `VP6.3`, `VP8.4`, `F2.8`, `F3.5`, `DP4.3`).**
  - Render **X and Y axis titles** alongside the overall heatmap title using `FigureStyle` `axis_title` / `title` roles.
  - Support row and column label **placement** (left/right, top/bottom, automatically avoiding edges occupied by attached dendrograms), **label source**, **every-$N$th thinning**, and **start index** (`F3.5`).
  - Support graph-level **reverse rows**, **reverse columns**, and **transpose** without mutating the underlying `DataSheet` (`DP4.3`).

### 4.5 Live Annotations, Labels, Legends & Embedded Tables (6)

- **FIG-B22 — Opt-in bar/point value labels & row-title labels (`VP1.1`, `VP6.3`, `VP8.1`, `VP8.4`, `F3.6`, `F3.7`).**
  - Support opt-in live-linked **bar and summary-point value labels** displaying mean, median, or sample size $n$ (formatted per `F3.3` with `F3.6` automatic black/white contrast over coloured fills and collision-aware offset).
  - Support **row-title point labels** on ordinary XY and column graphs using the shared `F3.7` repelled label placer (`label_layout.rs`) with `F2.2` `leader` lines (no arrowheads per `F5.12`), plus **per-point selective show/hide** of row-title labels so scientists can call out specific observations or outliers without crowding.
- **FIG-B23 — Compact letter display placement outside plot area (`SP7.4`, `VP4.8`, `VP6.3`).**
  - Support placing compact letters either above data marks or in a dedicated aligned row outside the top plot boundary so letters never collide with dense scatter or violin distributions.
- **FIG-B24 — XY confidence ellipses, convex hulls & automatic legend entries (`VP1.1`, `VP4.1`, `VP4.2`, `VP6.3`, `VP8.2`, `VP8.4`, `DP2.4`).**
  - Extend live-linked **confidence ellipses** (overall or per group, explicitly naming confidence level and interval type — e.g. 95% confidence ellipse for mean vs. 95% data/prediction ellipse — per `VP4.1`/`VP4.2`) and **convex hulls** (overall or per group) from multivariable plots to ordinary XY scatter graphs.
  - Automatically generate legend entries identifying every active confidence ellipse and convex hull (`VP4.1`, `VP8.4`).
- **FIG-B25 — Direct legend repositioning (`VP6.3`, `design-philosophy.md §1.2`, `DP7`, `I9.1`, `U13`, `R24.2`).**
  - Users MUST be able to drag a figure legend directly on the graph canvas to any unobstructed position (stored as normalized or scene-point coordinates relative to the plot frame, undoable via `Session::execute`) in addition to corner presets, with keyboard arrow-nudge parity (`DP7`, `I9.1`).
- **FIG-B26 — Legend & colourbar polish (`VP4.1`, `VP5.1`, `VP6.3`, `VP8.4`, `DP2.5`, `U13`).**
  - Add an optional **legend title** (with one-click reset to default) alongside existing reverse-order control.
  - Expose **per-series show/hide in legend** in the desktop Inspector (wiring existing engine support).
  - Add **orientation** (vertical/horizontal), **tick interval**, **start value**, and tick-mark controls to continuous colourbar legends.
- **FIG-B27 — Paragraph word wrapping & live embedded tables (`VP1.4`, `VP6.3`, `VP8.2`, `VP8.4`, `DP2.5`, `DP3`, `DP6`, `U13`).**
  - Graph text boxes and layout callouts MUST support **word wrapping** to the box width (computing wrapped lines deterministically in `curvebook-text` so screen, SVG, PDF, and raster match identically per `F1.2`) rather than clipping beyond box bounds.
  - Complete desktop UI support for **live-linked embedded `DataSheet`, `ResultSheet`, and `InfoSheet` tables** on both graphs and layouts, refreshing automatically whenever upstream cells or notes change.

### 4.6 Palettes, Multi-Panel Layouts, Graph Freezing, Clipboard & Monochrome Office Export (6)

- **FIG-B28 — Custom palette editor with live CVD simulation, recent schemes & saved colour schemes (`VP5.1`, `VP5.2`, `F4.7`, `F4.10`, `DP2.4`, `R24.2`).**
  - Extend the desktop colour-scheme selector to present visual colour swatches, recently used schemes, built-in scientific palettes, and user-defined named colour schemes in one unified menu.
  - Users MUST be able to define, save, rename, and delete custom colour schemes persisted in user/project configuration (`F2.7`).
  - Custom colour-scheme creation MUST run live built-in checks for greyscale luminance separation and simulated CVD discriminability (Deuteranopia, Protanopia, Tritanopia via `crates/palette/src/cvd.rs`), surfacing clear non-blocking contrast/distinguishability readouts before saving (`VP5.2`, `F4.7`).
- **FIG-B29 — Named reusable figure styles & templates (`DP2.4`, `DP2.5`, `VP7.1`, `U13`).**
  - Consolidate default colour schemes, typography/font sizes, symbol sizes, stroke profiles, and graph physical units into explicit **named reusable figure styles and project templates** (selectable on creation or via `Apply Graph Style`) rather than scattered global preferences.
- **FIG-B30 — Shared layout legends, bulk same-size/same-scale layout panels & origin alignment (`VP6.1`, `F6.3`, `F6.4`, `DP3`, `U13`, `R24.2`).**
  - Multi-panel layouts MUST support a shared layout-level legend reconciled against `F6.4` visual vocabulary (`shared_legend.rs`).
  - Selecting two or more panels on a `LayoutSheet` MUST support a single undoable bulk operation to match panel plot-area size, equalize inner axis scale (`layout.equalizeScaling`), and align plot-area origins (`layout.alignOrigins`) cleanly across rows and columns (`F6.3`).
- **FIG-B31 — Low-friction layout assembly (`VP6.1`, `design-philosophy.md §1.2`, `DP2.5`, `DP4.1`, `DP4.4`, `U13`).**
  - Support **dragging graphs directly from the Project Navigator** onto a layout canvas (with snap-to-slot and undo).
  - Support **double-clicking an occupied layout slot** (in addition to empty placeholders) to swap its assigned graph without deleting the panel or losing its position/size.
  - Support **duplicating a layout sheet and reassigning its panels** to a target graph family in one guided flow (preserving layout geometry, badges, and shared styling).
  - **Auto-size newly placed layout graphs** to match the inner plot scale of existing panels on that layout by default (`VP6.1`).
- **FIG-B32 — `GraphSheet` freezing (`sheet.freeze` / `sheet.unfreeze`) (`VP8.2`, `DP6`, `R24.2`).**
  - Canonically owned here in Pillar 3 (cross-linked from [`01-scientific-correctness-and-reporting.md`](01-scientific-correctness-and-reporting.md)): extend `sheet.freeze` / `sheet.unfreeze` (matching `DataSheet`/`ResultSheet` semantics) to **`GraphSheet`**, snapshotting the compiled graph data/style state and provenance metadata (source sheet IDs, analysis revision, and freeze timestamp from the platform/caller clock — never `chrono`) with a visible `"Frozen"` badge in the Navigator, sheet header, and Graph Inspector.
  - While frozen, upstream edits MUST NOT alter the graph's rendered output or exports so a finalised publication panel cannot drift silently during exploratory edits; one-click unfreeze reconciles the graph with current upstream data/results in one undoable transaction.
- **FIG-B33 — Clipboard format selection & grayscale/monochrome `.docx`/`.pptx` export (`DP1`, `VP5.2`, `VP7.1`, `F2.5`, `F4.7`, `U13`).**
  - Allow choosing **vector or bitmap** clipboard copy (and transparent vs. white paper background) when copying graphs or layouts.
  - Canonically owned here in Pillar 3 (cross-linked from [`04-1x-compatibility-and-extensibility.md`](04-1x-compatibility-and-extensibility.md)): add explicit colour-mode selection (`ExportColorMode`: `Color`, `Grayscale`, `BlackAndWhite`) to **`.docx`** and **`.pptx`** exports (matching PDF/SVG/raster grayscale support), applying deterministic ITU-R BT.709 / sRGB luminance conversion for `Grayscale` and high-contrast monochrome ink with distinct dash/marker preservation (`VP5.2`, `F2.5`) for `BlackAndWhite` across both embedded SVG and fallback 300 DPI PNG / EMF figure payloads.

---

## 5. Architecture, Headless Engine, Schema & Desktop UX Contract

### 5.1 Crate Ownership & Pure-Core Boundaries

All production crates MUST remain pure Rust (`edition = "2024"`, `#![forbid(unsafe_code)]`, zero panicking paths in shipped code, zero `chrono`, OS-free computation core) and MUST follow the exact `L0`–`L7` workspace layering enforced by `cargo xtask layers` ([`docs/architecture.md`](../architecture.md)):

| Layer | Crate(s) | Responsibilities for This Spec |
|---|---|---|
| **L0** | `curvebook-math`, `curvebook-palette`, `curvebook-platform` | Pure numerical primitives (`curvebook-math`); built-in & user custom colour schemes, OKLab lightness monotonicity/balance checks (`F4.10`), Machado et al. (2009) CVD simulation (`cvd.rs`), greyscale luminance transforms, and 3-stop diverging interpolation (`curvebook-palette`); atomic temp-file + sync + rename persistence for custom palettes/styles and exports (`curvebook-platform`). |
| **L1** | `curvebook-doc` | Versioned `.curvebook` schema (`CURRENT_SCHEMA_VERSION = 17` today; bump on additive/breaking persisted fields with explicit migrations), `FigureStyle` & `LegacyV1`/`Unified` profiles (`F2.11`), `GraphSpec`, `AxisSpec` (scale bars, reversed axes, first tick, decimal places, exact axis length, unified guides), `SeriesSpec` (level-identity colours, bands, horizontal error bars, value/row-title labels), `HeatmapLabelSpec` & layout fields, `LayoutSheet` shared legend/auto-scale metadata, `GraphSheet` freeze snapshot metadata, and named custom palette/style definitions. |
| **L2** | `curvebook-stats*`, `curvebook-fit*`, `curvebook-transform*`, `curvebook-text`, `curvebook-chart-core`, `curvebook-chart` | ANOVA/*t*-test/nested residual extraction, regression `X` + weighted residual tables, Bar-Joseph (2001) optimal leaf ordering (`D1` oracle), silhouette/elbow/gap diagnostics, paired differences/log-ratios tables, Cox martingale/deviance/scaled Schoenfeld/Cox–Snell residuals & per-level log-minus-log coordinates, power-vs-effect-size curves (`curvebook-stats*`, `curvebook-fit*`, `curvebook-transform*`); deterministic word wrapping (`curvebook-text`); single `ChartScene` compilation (`F1.2`), `FigureStyle` token resolution (`figure_style.rs`), `VPD4`/`VPD5`/`VPD8`/`F4.3`/`F5.10` warnings (`advisory.rs`), `SP8.6`/`VP4.9` `"k of m comparisons shown"` bracket footer & `SP7.4` CLD caption hooks, crop-to-content bounds, `F2.3`/`F2.4` `scene_preflight.rs` at final scaled width, clustered heatmaps with `F2.6` cluster gaps & `'×'` missing markers, and PCA/clustering/Cox/ROC/SuperPlot/scale-bar scene compilers (`curvebook-chart-core`, `curvebook-chart`). |
| **L3** | `curvebook-render`, `curvebook-svg`, `curvebook-pdf`, `curvebook-format-*`, `curvebook-methods-report` | `F2.10` crisp raster stroke snapping (`curvebook-render`), vector width scaling without mutating `GraphSpec`/`LayoutSheet`, editable `<text>` vs. outlined paths (`curvebook-svg`, `curvebook-pdf`), schema migrations and `ExportColorMode` (`Color`/`Grayscale`/`BlackAndWhite`) `.docx`/`.pptx` figure emission (`curvebook-format-*`), and deterministic figure/caption provenance statements for `SP7.4`, `SP8.6`, `VPD5`, and `VPD8` (`curvebook-methods-report`). |
| **L4** | `curvebook-tools`, `curvebook-i18n` | Interactive graph object dragging, direct legend/scale-bar manipulation, significance-bracket drawing, and layout alignment guides (`curvebook-tools`); localized command labels, search aliases, `"k of m comparisons shown"`, warnings, and caption templates in `crates/i18n/locales/catalog.tsv` (`curvebook-i18n`). |
| **L5** | `curvebook-engine`, `curvebook-ui-nav` | All document/graph/layout/export mutations routed exclusively through `Session::execute`, atomic undo/redo, `graph.*`/`layout.*`/`export.*`/`sheet.freeze`/`sheet.unfreeze`/`style.*`/`palette.*` commands in `crates/engine/src/cmd/mod.rs` synced to `docs/commands.md` (`curvebook-engine`); single-sourced `UI_COMMANDS` with verified `HeadlessReach` and Navigator/Family drag sources (`curvebook-ui-nav`). |
| **L6** | `curvebook-ui-egui`, `curvebook-ui-os`, `curvebook-mcp` | Desktop graph chooser (`graph_modals/`), Trailing Studio Inspector (`trailing_studio/graph_inspector/`), canvas direct manipulation (`canvas_view/`), and spatial AccessKit navigation (`canvas_view/a11y_spatial.rs`) (`curvebook-ui-egui`); native vector/bitmap clipboard bundles and font discovery (`curvebook-ui-os`); headless SVG/PDF/PNG figure rendering and `ui_catalog` (`curvebook-mcp`). |
| **L7** | `curvebook`, `curvebook-cli` | Native desktop application host wiring export/print/clipboard dialogs (`curvebook`); headless batch figure rendering and export CLI (`curvebook-cli`). |

### 5.2 Headless-First Engine Seams (`Session::execute`)

UI layers MUST NEVER mutate `ProjectDocument`, `GraphSpec`, or `LayoutSheet` directly. Extend existing canonical engine command seams rather than proliferating narrow one-off commands:
- **Graph & Style Seams:** `graph.setSpec`, `graph.setAxes`, `graph.setAdditionalTicks` (extended for unified reference lines/bands & draw order), `graph.setSeries` (bulk series updates + override reset), `graph.setRegressionOverlay` (drawn X range, dual-model comparison overlay, extrapolation cue), `graph.addComparisonBrackets` (enforcing `SP8.6` subset count metadata), `graph.setCompactLetterDisplay` (above-data vs. outside-plot row + `SP7.4` caption), `graph.addAnnotation` (wrapped text, scale bars, ellipses/hulls, embedded tables), `graph.applyStyle`, `graph.applyStyleFrom` (4-group `StyleCopyGroups`), `graph.updateFigureStyle` (`LegacyV1` → `Unified`), `graph.formatSelectedPoints` (per-point row-title label show/hide), `graph.preflightCheck`.
- **Layout, Sheet & Export Seams:** `layout.addPanel` (auto-matching existing panel scale by default + Navigator drag target), `layout.setSpec` (slot graph swap, bulk same-size/same-scale, shared legend), `layout.equalizeScaling`, `layout.alignOrigins`, `sheet.duplicate` / `sheet.duplicateFamily` (layout duplicate + family reassignment), `sheet.freeze` / `sheet.unfreeze`, `export.svg` / `export.pdf` / `export.png` / `export.tiff` / `export.jpg` / `export.docx` / `export.pptx` (crop-to-content, vector width scaling, `outline_text`, `ExportColorMode`: `Color` / `Grayscale` / `BlackAndWhite`).
- **Custom Palettes & Named Styles:** Typed project/user style commands (`palette.saveCustom`, `palette.deleteCustom`, `style.saveNamed`, `style.deleteNamed`) returning structured `EngineError` / `DocError` values with atomic persistence via `curvebook-platform`.

### 5.3 Schema Versioning & `F2.11` Legacy Preservation

- **Conservative `1.x` schema evolution & versioned forward migrations (`docs/file-formats.md`, [`04-1x-compatibility-and-extensibility.md`](04-1x-compatibility-and-extensibility.md) §6.1):** Persisted figure schema additions MUST follow conservative `1.x` evolution (batching persisted additions and avoiding gratuitous `CURRENT_SCHEMA_VERSION` bumps for transient or non-persisted UI state), pair every schema increment with an explicit sequential forward migration in `crates/doc`, maintain universal backward reading of older `.curvebook` projects, and refuse to overwrite files written by newer releases (`FormatError::UnsupportedSchemaVersion`). Any automatic minimum-schema-version downgrade writing remains conditional and prototype-gated under `04` §6.1 rather than mandated for `1.0`.
- **Strict `F2.11` preservation:** Projects saved prior to `FigureStyle`, `F4.14` optimal leaf ordering, `VPD4` bar-baseline checks, `VPD5` extrapolation styling, or `VPD8` SuperPlot layering MUST retain their `LegacyV1` profile and compile to the exact same `ChartScene` (positions and sizes within `1e-9 pt`) until the user explicitly invokes **Update to current figure style** (`graph.updateFigureStyle`). Stored non-legacy per-element values MUST promote to explicit overrides on update (`F2.11`).

### 5.4 Desktop UX Discipline (`DP2.5`, `U13`), Accessibility (`VP7.3`, `DP7`) & Localization

- **Inspector & Modal Discipline (`DP2.5`, `U13`):** Keep routine controls (graph type, palette/style, error-bar metric, axis range/scale, legend visibility) in primary Inspector sections aligned to at most three vertical rails (`interface-design.md §11.2`). Stage specialist controls (scale-bar end caps, First tick, exact axis lengths, heatmap thinning, Cox diagnostic sub-views) inside collapsed named disclosure groups that display a clear non-default indicator whenever any child setting differs from the inherited default (`DP2.5` §3).
- **Accessible Canvas & Descriptions (`VP7.3`, `DP7`, `interface-design.md §9.1`):**
  - `ChartScene` compilation MUST emit a structured accessible description covering graph type, axis quantities/units/scales, active exclusions/omissions (`VP8.1`), comparison subset counts (`VP4.9`), and primary numerical estimates, backed by a navigable exact-value table (`VP7.3`).
  - Interactive graph and layout canvases (`canvas_view/a11y_spatial.rs`) MUST expose AccessKit nodes in **spatial reading order** (never raw Z-order), announce boundary/overlap and drag-reposition updates via AccessKit live regions, preserve full keyboard navigation and arrow-key nudging for draggable legends/scale bars/annotations, and trap/restore focus cleanly on all graph and export modals (`§9.1`).
- **Localization (`crates/i18n/locales/catalog.tsv`):** Every new command label (`cmd.<id>`), search alias (`syn.<id>`), warning message, on-figure generated string (`"k of m comparisons shown"`, `Error bars: …`), and caption template MUST live in `catalog.tsv` with preserved `{placeholder}` tokens and pass `cargo xtask i18n-report` without truncation under 2×–3× translation expansion (`DP3`).

---

## 6. Verification & Oracle Plan

Every implemented capability in Phase A and Phase B MUST satisfy the corresponding verification gates below before landing:

| Verification Layer | Required Coverage & Acceptance Criteria |
|---|---|
| **Deterministic Scene & Export Parity** | Unit and integration tests in `crates/chart/tests/chart_suite/`, `crates/svg`, `crates/pdf`, `crates/render`, `crates/format-xlsx`, and `export_parity.rs` confirming: byte/structure-stable SVG & PDF output (both editable `<text>` and `outline_text: true`), exact `Crop to content` ink bounds, vector width scaling leaving source `GraphSpec`/`LayoutSheet` unmodified, `F2.3`/`F2.4` preflight evaluated at final scaled export size (`≥ 5 pt` text, `≥ 0.25 pt` stroke), `F2.10` raster stroke pixel snapping, and deterministic pixel/SVG luminance verification across `Color`, `Grayscale`, and `BlackAndWhite` `.docx`/`.pptx` exports (`FIG-B33`). |
| **Palette, CVD & Greyscale Checks** | `crates/palette` tests verifying strict OKLab lightness monotonicity on all built-in sequential maps, mirrored-stop OKLab lightness balance (`≤ 0.05`) on built-in diverging maps (`F4.10`), symmetric `F4.13` diverging centring (`center ± half_width`, zero-half-width fallback, one-sided `F5.10` advisory), `F4.15` ink edge contrast, and Machado et al. (2009) CVD + greyscale discriminability readouts for custom colour schemes (`VP5.2`, `F4.7`). |
| **`D1` Statistical & Numerical Oracles** | Independent oracle suites in `crates/stats` / `crates/fit`: **Bar-Joseph (2001) optimal leaf ordering** validated against SciPy `scipy.cluster.hierarchy.optimal_leaf_ordering` on committed datasets plus edge cases (`0`, `1`, `2` leaves, tied distances, `NaN`/`±Inf` rejection, deterministic tie-breaking); elbow WCSS, per-observation & average silhouette scores, and gap statistic validated against reference implementations; ANOVA/nested/weighted regression residuals, paired log-ratios, Bland–Altman ratios, Cox martingale/deviance/scaled Schoenfeld/Cox–Snell residuals, per-level log-minus-log coordinates, and XY confidence ellipses validated against R/SciPy oracles with documented tolerances and hostile-input (`NaN`, `±Inf`, empty, zero-variance, singular) coverage. |
| **Integrity & Philosophy Regression Tests** | Chart and engine suite tests proving: `VPD8` nested SuperPlot renders sub-unit observations beneath prominent unit summaries with independent $n$; `FIG-A4` contrast forest plots honor all three `MultiplicityMethod::interval_coverage()` branches (`Simultaneous` labelled `"simultaneous"`, `Marginal` labelled `"marginal"` with `SP8.6` note, and `Omitted` never fabricating simultaneous CIs — rendering point estimates + adjusted *P*/*q* with explicit omission disclosure and optional `"marginal (unadjusted for multiplicity)"` opt-in); `VPD4` clipped bar baseline raises a dismissible warning while genuine `[min, max]` range bars do not; `VPD5` extrapolated curve segments change style at the exact observed boundary and flag out-of-range midpoints; `SP8.6`/`VP4.9` subset brackets always emit `"k of m comparisons shown"` + caption selection rule; `SP7.4` CLD caption includes test name, $\alpha$, and non-difference rule; `VP8.1`/`F4.3` off-scale/undrawn points emit structured counts; heatmap `'×'` missing markers, `F2.6` cluster gaps, and level-identity colour binding survive category reordering. |
| **Reopen-vs-Rerun & `F2.11` Migration Tests** | Saved-project regression matrix proving: pre-change projects from every graph family and multi-panel layout compile to identical `ChartScene` geometry (within `1e-9 pt`) before migration, after schema migration, and after save/reopen (`F2.11`); `graph.updateFigureStyle` promotes non-legacy stored values to explicit overrides and is fully undoable; rerunning unchanged graphs reproduces identical deterministic jitter/beeswarm/label placement (`F4.2`, `VP7.1`, `SP8.1`). |
| **Human-Path GUI, Visual & AccessKit Gates** | Five-stage `WorkflowRun` tests (`cargo xtask workflows`) covering desktop graph creation (box/full-violin with points, nested SuperPlot, PCA/clustering/ROC/survival diagnostics, clustered heatmap), direct legend dragging, Navigator-to-layout drag & slot swap, bulk panel resize/align, custom palette creation with CVD preview, and desktop SVG/PDF export (crop, outlines, width scaling). Every UI visual check capturing `ui_screenshot` MUST pair with `ui_inspect` on the same state verifying `VP7.3` spatial reading order, AccessKit live regions, modal focus lifecycle (`docs/interface-design.md §9.1`), and zero clip/overlap regressions. |
| **Registry, i18n & Clean-Room Gates** | `cargo xtask commands --check`, `cargo xtask i18n-report`, `cargo xtask layers`, `cargo xtask brands`, `cargo xtask cleanroom`, and `cargo xtask citations` MUST pass with zero warnings. |
