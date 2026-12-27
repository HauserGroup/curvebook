# Publication Graphing, Page Layouts & Export — Implementation Guidelines

Governing specification for `crates/palette` (`L0`), `crates/text` (`L2`), `crates/chart` (`L2`), `crates/render` (`L3`), `crates/svg` (`L3`), `crates/pdf` (`L3`), and canvas tools in `crates/tools` (`L4`). Verified status: [`STATUS.md`](../STATUS.md) and [`evidence/overview.md`](../evidence/overview.md).

How figures should look (type sizes, strokes, markers, honest defaults, review checklist) is governed by [`figure-design.md`](../figure-design.md); this file covers what each graph family can draw and how the compiler and exporters work.

Design, typography, and color-vision literature references:
- **Grammar & statistical graphics:** Wilkinson (2005) *The Grammar of Graphics* (2nd ed., Springer); Cleveland (1994) *The Elements of Graphing Data*; Tufte (2001) *The Visual Display of Quantitative Information*.
- **Colorblind-safe palettes & CVD simulation:** Okabe & Ito (2008) *Color Universal Design*; Tol (2021) SRON Technical Note SRON/EPS/TN/09-002; Machado, Oliveira & Fernandes (2009) *IEEE Trans. Vis. Comput. Graph.* 15(6):1291–1298 (`10.1109/TVCG.2009.113`).
- **Scene compilation & export crates:** `crates/chart` (`ChartScene`), `crates/text` (`RichText`), `crates/svg`, `crates/pdf` (`%PDF-1.7` / `1.4`), `crates/render` (`PNG`/`TIFF`/ECMA-234 `.emf`).

---

## 1. Scene-Graph Compilation Pipeline

`curvebook-chart` is a pure, deterministic compiler:
$$\big(\text{GraphSpec},\, \text{DataSheet(s)},\, \text{ResultSheet(s)},\, \text{FontMetrics}\big) \longrightarrow \text{ChartScene}$$
Neither `curvebook-ui-egui`, `curvebook-svg`, nor `curvebook-pdf` ever computes error bars, kernel density estimates, axis ticks, or curve polylines on its own. All output backends (software/interactive workspace compositor, CPU rasterizer `curvebook-render`, SVG writer `curvebook-svg`, and pure-Rust `%PDF-1.7` / `1.4` writer `curvebook-pdf`) consume the exact same `ChartScene` primitives (positioned `Path2D`, `PositionedText`/`RichText`, clip rects, and `StrokePaint`/`FillPaint`), guaranteeing sub-point visual parity between screen and journal export.

---

## 2. Graph Families & Graphical Data Objects (GDOs)

Creating a new `DataSheet` automatically provisions a paired `GraphSheet` (`initialized: false`). On the user's first visit to an uninitialized `GraphSheet` (or via `Change › Graph Type…`), the visual family gallery presents live schematic thumbnails filtered to the upstream `TableArchetype` and `ColumnDesignHint`. Each `GraphSpec` binds one or more data series and configures composable Graphical Data Objects:

1. **XY Graphs:**
   - Scatter symbols (circle, square, triangle, inverted triangle, diamond, cross, plus, open/filled/semi-filled, per-point size/color/alpha overrides, plus distinct ROUT outlier cross markers from `ResultSheet::eliminated_outliers`),
   - Connecting lines (point-to-point, staircase, Akima/monotonic cubic spline, and longitudinal **Spaghetti Plots** via `ReplicateLineMode::IndividualReplicateTrajectories`) and area-under-curve fills (to $Y = 0$ or a baseline constant),
   - Vertical and horizontal error bars (SD, SEM, $95\%$ CI, interquartile range, range, or explicit subcolumns; solid or **dashed/dotted line styles** per series; optional end caps; one-sided upper/lower or symmetric),
   - Composite dual-Y `BarWithReplicates` series on XY graphs with horizontal/vertical coordinate nudging (`SeriesOffsetSpec { x_data, x_pt, y_pt }`, `bar_width_override_pt`),
   - Smooth overlaid regression curves ($256$–$1024$ adaptive segments in axis space so log-X sigmoids stay smooth) + shaded or dashed confidence and prediction ribbons, with decoupled `show_raw_data` vs. regression-overlay visibility so subset-fit columns can plot curves without duplicate scatter points, plus **§6.2 theoretical probability distribution overlays** (continuous `Normal`, `StudentT`, `FisherF`, and `ChiSquare` PDF/CDF curves with translucent `LowerTail`/`UpperTail`/`TwoTailed`/`Between` shaded tail polygons, and discrete `Binomial`/`Poisson` integer-step PMF lollipop/spike, bar, and CDF step overlays).
2. **Column & Grouped Graphs:**
   - Mean/median bar + error bar,
   - Individual replicate scatter overlay (deterministic symmetric beeswarm / compact-letter-free jitter so points never overlap randomly across redraws),
   - Aligned dot plot with mean/median + error crossbar,
   - **Box-and-whisker** (Tukey $1.5 \times \text{IQR}$ with outlier points, min-to-max, $10\text{–}90\%$, $5\text{–}95\%$, $2.5\text{–}97.5\%$, or $1\text{–}99\%$ whiskers),
   - **Violin plot** (Gaussian kernel density estimate clipped to observed `[min, max]` or extended, overlaid median/quartile dashed rules, optional truncated half-violin + points),
   - Before–after paired subject lines (default when `ColumnDesignHint::PairedRepeatedMeasures`), stacked bars, interaction plots, and **`CartesianOrientation::Horizontal`** back-to-back stacked **Population Pyramids** (paired with `TickLabelFormat::AbsoluteDecimal` unsigned tick labels),
   - **`Grouped` visual factor mapping (`Columns = Color/Legend`, `Rows = X-Axis Position`):**
     - `Interleaved` bars/symbols cluster series at each Row factor $r$ along the X-axis (defaulting X tick labels to `Row titles`), comparing Column series side-by-side within each row.
     - `Separated` bars/symbols render all rows of Column $A$ as Block 1 followed by all rows of Column $B$ as Block 2 (defaulting X tick labels to `Column titles`, or switchable to `Row titles` / `Row numbers` in `Format Axes` while numeric range bounds stay disabled on categorical axes). Swapping which factor controls series color vs. cluster grouping is achieved cleanly via `Transpose`.
3. **Contingency & Parts-of-Whole Graphs:**
   - Interleaved/stacked count or percentage bars, $100\%$ stacked fraction bar, pie, and ring/donut (with center total callout).
4. **Survival Graphs:**
   - Kaplan–Meier curves supporting `SurvivalDisplayMetric::{PercentSurvival, PercentCumulativeEvent, FractionSurvival}`, `Staircase` vs. `PointToPoint` rendering, vertical/cross censored-observation tick marks, shaded/dashed asymmetrical Greenwood `SE` / `95% CI` bands, an axis-aligned **Number at Risk** table rendered directly beneath major X-axis ticks (including 100%-censored arms and blank spacer rows), and **Cox PH baseline + covariate-profile survival overlays** (`cox-profile-survival` / `cox_profile:{idx}` rendered directly on `GraphKind::Survival`).
5. **Multiple Variables & Diagnostic Graphs:**
   - **Five-channel Multivariate & Bubble Scatter:** Maps up to five independent columns simultaneously to `X`, `Y`, `Color` (discrete categorical palette or continuous perceptual ramp + colorbar), `Size` (continuous area scaling or ordered discrete step radii), and point `Label` text, with non-modal `Apply` live preview, optional group **convex hulls**, and **confidence ellipses**,
   - **Categorical $\times$ continuous GDOs directly from `MultipleVariables` sheets** (bars, box-and-whisker, violin, column scatter, summary symbols & connecting lines) honoring independent graph-level categorical ordering,
   - **Heatmaps & Parameter Correlation Heatmaps** (`Heatmap` and `ParameterCorrelationHeatmap`): grouped cell means/medians, correlation matrices $r/\rho$, or GLM/Cox parameter correlation matrices (`glm-*-correlation`, `cox-covariance`) with continuous perceptual `[-1, 1]` colorbar, optional cell value labels, configurable row/column title modes, and `0° / 45° / 90°` vertical column labels with dynamic `measure_text_pt` margin reservation,
   - **Volcano plots** ($-\log_{10} p$ or $-\log_{10} q$ vs. difference / $\log_2$ fold change with horizontal FDR/alpha threshold and vertical effect-size thresholds),
   - **Bland–Altman** bias + $95\%$ limits-of-agreement plots, **ROC** curves (standalone ROC and `glm-logistic-roc` with identity diagonal and AUC badge), **Forest / parameter-CI** plots (ingesting both analysis outputs and `Grouped`/`Column` `UpperLowerLimits` / `MeanLowHigh` study tables with configurable `forest_show_pooled_diamond` and reference gridlines),
   - **Regression, ANOVA, Clustering, Estimation & Lognormal Diagnostic Plots (`DiagnosticPlotKind`):** **Homoscedasticity** (`HomoscedasticityPlot` consuming ANOVA/GLM residual-vs-fitted and Spearman heteroscedasticity tabs), **Actual vs. Predicted** (`ActualVsPredictedPlot` with $y = x$ identity reference and Hosmer–Lemeshow logistic calibration bins `glm-logistic-calibration`), **Residual vs. Row Order** (`ResidualVsRowPlot` with $y = 0$ reference for GLM residuals and Cox–Snell / covariate residuals), **Gap Statistic** (`GapStatisticPlot` with $1$-SE error bars and optimal-$k^*$ vertical marker from consensus K-means), **Normal / Lognormal Q–Q** (`NormalQqPlot`, `LognormalQqPlot` with Blom reference line and non-positive sample guard), **Hierarchical Dendrogram** (`Dendrogram` with merge-height axis, ordered leaves, optional cut-height line, and subtree cluster coloring), **PCA Biplot** (`PcaBiplot` combining `(PC1, PC2)` observation scores and scaled loading vectors; Gabriel 1971), and **Gardner–Altman Estimation Plot** (`EstimationPlot`: dual-axis two-group graphic aligning Group B's mean with `0` and $\Delta = \bar{x}_A - \bar{x}_B$ on a floating right-hand difference axis with optional paired slope lines; Gardner & Altman 1986; Ho et al. 2019).
6. **Frequency Distribution Histograms (`GraphKind::Histogram`, `HistogramSpec`, `crates/chart/src/histogram.rs`):**
   - Renders contiguous bars (`Bars`), XY frequency polygons (`XyCurve`), or unfilled stepped outlines (`StepOutline`) with configurable bin-tick alignment (`BinCenters`, `BinEdges`), cumulative curves, optional fitted Gaussian density/CDF overlays, and single- or multi-dataset `Overlay` / `SideBySide` layouts from either an up-to-date `AnalysisKind::FrequencyDistribution` result sheet or directly from a raw `DataSheet`.

---

## 3. Coordinate Systems, Nonlinear Scales & Discontinuous Axes

### 3.1 Scale Transforms (`AxisScale`)
Every axis maps domain coordinate $u$ to normalized segment coordinate $t \in [0, 1]$ via a guarded, finite bijection (`Option<f64>`, never producing `NaN` or `±Inf` into scene paths):
- `Linear`: $g(u) = u$,
- `Log10`, `Log2`, `Ln`: defined strictly for $u > 0$ (non-positive data points are omitted from log axes with a structured `ChartWarning` (code `"non_positive_on_log_axis"`); lower error-bar whiskers that extend $\le 0$ clip cleanly to the axis floor with a downward-clipped indicator rather than disappearing or crashing),
- `Logit`: $g(u) = \ln\!\left(\frac{u}{100 - u}\right)$ for percentages $u \in (0, 100)$ (or $u \in (0, 1)$),
- `Probit` (probability axis): $g(u) = \Phi^{-1}(u / 100)$ for $u \in (0, 100)$, placing normal-distribution cumulative curves on a straight line with symmetric probability ticks (`0.1, 1, 5, 10, 20, 50, 80, 90, 95, 99, 99.9`),
- `Reciprocal`: $g(u) = 1 / u$ ($u \ne 0$).

### 3.2 Discontinuous (Broken) Axes
An axis may split into $1$, $2$, or $3$ segments (`Vec<AxisSegment>`), each owning:
- Domain `[min, max]`, independent `AxisScale`, fractional length weight on the physical axis (`length_share`), and independent major/minor tick interval,
- Configurable gap width (mm/pt) and break-mark ornament (`DoubleSlash`, `Zigzag`, `BlankGap`).
Data series and fitted curves clip cleanly per segment without drawing spurious diagonal strokes across the gap unless explicitly requested.

### 3.3 Framing, Ticks & Scientific Typography (`crates/text`)
- **Frame presets & transparent overlays:** Open L-axes (default), offset/Tufte range frame, plain boxed, four-axis with secondary right-Y (`Y2`), or origin-crossing axes ($X=0, Y=0$), plus `TickDirection::{Outside, Inside, Both, None}`, `show_tick_labels`, and transparent `paper_fill` for superposed layout overlays (`R13.5`).
- **Tick formatting:** Decimal, `AbsoluteDecimal` (unsigned symmetric labels for population pyramids), power-of-10 superscript ($10^{-6}$), scientific (`1e-6`), antilog (`0.001, 0.01, 0.1, 1, 10`), engineering SI prefixes, or custom text/categorical labels at $0^\circ, 45^\circ, 90^\circ$.
- **Rich scientific text spans:** `curvebook-text` parses lightweight markup for subscripts (`EC_{50}`), superscripts (`cm^{-2}`), italic mathematical symbols, Greek letters, and live hooked constants (`R^2 = {{result:fit-1:r2}}`) into positioned glyph runs shared identically across GPU, SVG, and PDF.

---

## 4. Live Pairwise Significance Brackets

`GraphSpec::comparisons` links directly to a post-hoc / *t*-test / survival `ResultSheet`:
- **Automatic collision-free stacking:** Brackets sort by column span (`|col_b - col_a|` ascending, then left column ascending), measure the maximum rendered height of bars, error bars, and scatter points beneath `[col_a, col_b]`, and stack upward in crisp vertical increments (`bracket_step_pt`).
- **Live recalculation:** Editing or excluding a replicate in the upstream `DataSheet` recomputes the *p*-value / *q*-value in `curvebook-stats`, updates the bracket label (`****`, `***`, `**`, `*`, `ns`, or formatted numeric $p$/$q$ according to the analysis `PValueFormat`), and hides/shows non-significant brackets automatically when `"Show only significant comparisons"` is active.
- **Bracket styles:** Classic square bracket, half-tick bracket, flat line, or curly brace, with configurable line weight and font size.
- **Model equation callouts & Compact Letter Display (`R9.16` / `QOL-16`, `R10.19`, `R10.11`, done):** One-click symbolic or live-substituted $\TeX$-subset best-fit model equation annotations on regression graphs (`GraphAnnotation::ModelEquation`, inserted via `graph.addAnnotation` with kind `model_equation` or the UI command `ui.graph.insertModelEquation`), laid out in two dimensions via Knuth $\TeX$ box/glue math layout (`crates/chart/src/equation_box/`: stacked `\frac`, superscripts/subscripts, radicals, auto-sized delimiters, Greek symbols) and recalculated when linked fits update. Pairwise post-hoc comparisons also support **Compact Letter Display** (`crates/stats/src/cld.rs`, Piepho 2004 insert-and-absorb) alongside classic significance brackets.

---

## 5. Consistent Styling ("Apply Graph Style / Clone Style") & Palettes

- **Perceptual, accessible palettes (`crates/palette`):** Ships original, license-clean scientific schemes (Curvebook default and Curvebook bright, Okabe–Ito colorblind-safe, Paul Tol Bright/Muted/High-Contrast, Viridis, Cividis, Plasma, Monochrome journal print grays) plus live Deuteranopia / Protanopia / Tritanopia preview matrices (`AGENTS.md`: zero vendor colour schemes copied).
- **Batch creation & style cloning (`graph.create`, `graph.applyStyleFrom`):** `graph.create` supports `one_per_data_set` batch creation (checking `MAX_SHEETS_PER_PROJECT` upfront); `graph.applyStyleFrom` copies palette and paper fill, canvas size, frame preset, axis stroke widths, tick direction and tick-label visibility, break ornaments, error-bar dash/stroke/cap width, and legend visibility and border from a reference graph onto one or multiple target graphs (`target_sheet_ids`) in a single undoable command without altering target data bindings. It does not yet copy type sizes or marker shapes ([`figure-design.md`](../figure-design.md) `FD2`).

---

## 6. Multi-Panel Page Layouts & Publication Export

A `LayoutSheet` arranges multiple live `GraphSheet` panels, rectangular-slice transposable live embedded `DataSheet` / `ResultSheet` tables (`EmbeddedResultTable` / `LayoutItem::LiveTable`, `edit.pasteResultTable`), embedded raster images (`EmbeddedImage` / `ProjectImageAsset` supporting PNG/JPEG/TIFF with 4-edge crop, rotation, and border controls; SVG image import omitted per permissive-licence policy), legends, and rich-text callouts onto physical publication pages (editing or excluding an upstream cell refreshes all placed graphs and embedded table cells reactively):
- **Physical dimensions & journal presets:** Exact width $\times$ height in `mm`, `cm`, `in`, or `pt` (including single-column `85 mm` / `89 mm`, 1.5-column `120 mm` / `136 mm`, and double-column `174 mm` / `183 mm` journal widths).
- **Grid, alignment, scale equalization & z-order:** Configurable row $\times$ column layout templates, non-exported `View › Canvas Grid` overlay, baseline alignment across adjacent Y axes (aligning plot-area origins even when Y-tick label widths differ!), inner plot-scale equalization (`layout.equalizeScaling`), panel z-order control (`layout.reorderPanel` for foreground insets and superposed overlays), and automatic panel badges (`A`, `B`, `C`, … or `a`, `b`, `c`).
- **Export targets:**
  - **SVG (`crates/svg`):** Crisp vector paths, optional editable `<text>` vs. outlined glyph paths, non-scaling hairlines avoided, deterministic attribute ordering.
  - **PDF 1.7 / 1.4 (`crates/pdf`):** Direct `%PDF-1.7` default vector writer (`--pdf-version 1.4|1.7`), `FlateDecode` streams, TrueType `/FontFile2` SFNT embedding (subsetting the release-staged `export`-role Liberation Sans 2.1.5 faces by default under `R32.4`, while embedding external `--ttf-font` / custom overrides whole), Adobe Core-14 Helvetica/Symbol selectable text + outlined vector glyph-path fallback (when built without staged fonts or with `--no-default-features`), BiDi RTL reordering, sRGB / print CMYK / Grayscale colour spaces, exact `MediaBox` / `TrimBox` / `BleedBox`, and 20-byte `xref`. *(External-viewer PDF QA under `G5` is done; see `R5` in git history.)*
  - **Raster (`crates/render`):** `72`–`1200` DPI anti-aliased PNG and uncompressed/Deflate/LZW TIFF with transparent, white, or custom paper fill, enforcing WCAG AA contrast checks in UI chrome while keeping figure paper crisp white by default (raster export stays on the deterministic CPU rasterizer, while the `R15` desktop shell renders interactive chrome via `eframe` / `egui 0.38` and previews chart scenes asynchronously through `curvebook-render`).

---

## 7. Export Typography, Reproducibility & Risk Spike `S2`

### 7.1 One Export Font in Every Release (`R32.1`)

- **Cross-platform reproducibility guarantee:** Every release build (macOS, Windows, Linux, and FreeBSD) stages **Liberation Sans 2.1.5** (SIL OFL 1.1; Regular, Bold, Italic, Bold Italic) via `CURVEBOOK_FONTS_DIR` in the `export` role (`fonts/manifest.txt`). Because `curvebook-chart` measures and lays out text with the same `export` faces that `curvebook-pdf`, `curvebook-svg`, and `curvebook-render` embed or rasterize, PDF, outlined/embedded SVG, and PNG/TIFF exports produce identical typography and line breaks across operating systems.
- **Role separation (`ui` vs. `export`):**
  - `ui` faces govern desktop interface chrome only (per [`design-language.md` V5.8](../design-language.md#5-typography)) and never affect figure layout or exports.
  - `export` faces govern canvas figure previews and figure exports only and never displace the platform system UI face (`SFNS` on macOS, `Segoe UI Variable Text` / `Segoe UI` on Windows).
  - `CurveBook Symbols` (`build_symbol_fallback_truetype_font`) is UI-only (solid-rectangle placeholder contours for egui layout/fallback) and is never used in figure exports.
  - `--ttf-font <path>` is export-only on both `curvebook-cli` and `curvebook`; interactive canvas preview continues to use the `export` faces and does not reflect `--ttf-font`.
- **Covered repertoire:** Liberation Sans 2.1.5 covers Latin, full Greek, Cyrillic, general punctuation, arrows, and all 31 scientific/mathematical symbols in `SYMBOL_FALLBACK_RANGES`.
- **Deterministic export fallback order:**
  1. Selected `export` face (staged Liberation Sans 2.1.5, or the caller's `--ttf-font <path>` override).
  2. Runtime `CURVEBOOK_FONTS_DIR` (consulted for uncovered characters only, e.g. CJK or RTL scripts).
  3. Host OS fonts (consulted for uncovered characters only).
  4. Built-in clean-room stroke outlines (`crates/text/src/glyph_paths.rs`) when no font covers a glyph.
  Any runtime/host font fallback or missing export font is recorded on the export result so callers and users can see when output depended on non-bundled faces.
- **Editable-vector viewer substitution limits:** Editable SVG (`<text>` without `outline_text` or `embed_fonts`), Windows EMF (`.emf`, which continues to emit `"Arial"`, metrically identical to Liberation Sans and universally available on Windows/Office), and editable-SVG/EMF modes inside `.pptx`/`.docx` emit deterministic markup and records, but their on-screen rendering depends on viewer font substitution. Font-embedded SVG (`embed_fonts: true`) is portable within the covered Liberation Sans repertoire (or the caller's `--ttf-font` repertoire); characters outside that repertoire rely on viewer font substitution and emit a fallback warning on the export result. Use PDF, outlined SVG (`outline_text: true`), or PNG/TIFF when strict cross-platform visual parity is required for scripts outside the embedded font repertoire.

### 7.2 Cross-OS Export Parity Proof (`R32.3`)

- **Workflow & harness:** [`.github/workflows/export-parity.yml`](../../.github/workflows/export-parity.yml) runs `crates/engine/examples/export_parity.rs` (`generate` across `ubuntu-latest`, `macos-latest`, and `windows-latest` using the shared Liberation Sans 2.1.5 staging scripts, followed by `compare` on `ubuntu-latest` against the Linux baseline) on every pull request and `main` push touching export-relevant paths (no PR label required) plus manual `workflow_dispatch`.
- **Fixture set:**
  1. `xy_scientific`: XY scatter + curve graph exercising axis titles, rotated Y-axis title (`-90°`), rotated X-axis tick labels (`45°`), legend, Bold/Italic/BoldItalic spans, superscripts/subscripts (`IC50`, `10^-6`, `R^2`), `log10` Y-axis scale, Greek (`α β γ Δ μ σ χ Ω`), and all 31 `SYMBOL_FALLBACK_RANGES` scientific symbols with zero export fallback warnings, exported across all 12 modes (`figure.pdf`, `figure_outlined.svg`, `figure_embedded.svg`, `figure_editable.svg`, `figure.png` at 150 DPI, `figure.tiff` Deflate at 150 DPI, `figure.jpg` q=92 at 150 DPI, `figure.emf`, `figure_svg.pptx`, `figure_emf.pptx`, `figure_svg.docx`, `figure_emf.docx`).
  2. `multipage_layout`: 2-page `LayoutSheet` with nested layout panels (two distinct graphs and wrapped mixed-style rich-text annotations across both pages), exported as `layout.pdf`.
  3. `fallback_repertoire`: `R32.1` fallback fixture mixing covered Liberation Sans scientific symbols (zero fallback) with uncovered characters (`✓`, `✗`, CJK `濃度`, RTL Arabic/Hebrew), exported as `figure.pdf` and `figure_outlined.svg` while recording fallback warnings.
- **Mode-aware invariants & documented tolerances:**
  | Mode | Exact invariants | Documented tolerances & scope limits |
  |---|---|---|
  | `pdf` | Page count, `/BaseFont` & `/FontName`, uncompressed & compressed `/FontFile2` SHA-256, decompressed `/ToUnicode` CMap, decompressed `/CIDToGIDMap`, `/W` array, glyph CID sequences (`<XXXX>`), drawing operator sequence, and `pdftotext` output (`--require-pdf-tools` in CI). On `fallback_repertoire`, embedded Liberation Sans font hashes, covered CIDs, and fallback warnings match. | Content-stream coordinates $\le 10^{-2}\text{ pt}$ (absorbs last-ULP platform libm `sin`/`cos`/`log10` differences); `pdftoppm -png -r 150` RGBA pixels $\text{max\_channel\_diff} \le 1$ and $\text{MAE} \le 0.05$ on covered fixtures. Host-outlined uncovered paths are exempted on `fallback_repertoire`. |
  | `svg_outlined`, `svg_embedded`, `svg_editable` | XML tag/attribute/path-command structure, text content, and (for `svg_embedded`) `@font-face` `font-weight`/`font-style` descriptors plus decoded font payload SHA-256. | Numeric coordinates $\le 10^{-2}$. `svg_editable` guarantees identical markup only (viewer font substitution applies per §7.1). On `fallback_repertoire`, outlined SVG verifies structure and fallback metadata while exempting host-outlined uncovered paths. |
  | `emf` | Record type sequence, font family (`"Arial"`), and text strings. | Integer coordinates $\le 1$ logical unit. Guarantees identical records only (viewer font substitution applies per §7.1). |
  | `png`, `tiff` | Dimensions, color type, and DPI metadata. | RGBA pixels $\text{max\_channel\_diff} \le 1$ and differing pixels $\le 0.1\%$. |
  | `jpeg` | Dimensions. | RGB pixels $\text{max\_channel\_diff} \le 2$ and $\text{PSNR} \ge 55\text{ dB}$. |
  | `pptx_svg`, `pptx_emf`, `docx_svg`, `docx_emf` | ZIP entry list and non-figure XML parts. | Embedded figure media parts verified with the SVG/EMF comparators above (with the same viewer-substitution limits for editable SVG/EMF modes). |
- **Diagnostics & tightening:** Failures report the fixture name, mode, OS label, and first difference. Every run records per-(fixture, mode) byte-match status, max observed coordinate delta, and max observed pixel delta in JSON and Markdown reports (`$GITHUB_STEP_SUMMARY` and `export-parity-reports` artifact) so coordinate tolerances can be audited and tightened once cross-OS deltas are characterized.

### 7.3 Bundled-Only PDF Font Subsetting (`R32.4`)

- **Bundled-only subsetting policy (`subsetter`):** When `curvebook-pdf` embeds the release-staged `export`-role Liberation Sans 2.1.5 faces (`ExportTypography::uses_bundled_export_faces()`), each used style face is subsetted via `subsetter` (`0.2.6`, `MIT OR Apache-2.0`, zero `unsafe` in `subsetter` and its sole dependency `rustc-hash`). Subsetting runs once all pages have finished encoding, keeping only the used glyphs plus `.notdef` and composite-glyph components, under explicit safety budgets (`MAX_SUBSET_INPUT_BYTES = 8 MiB`, `MAX_SUBSET_GLYPHS = 16_384`, and the remaining `max_output_bytes` document budget).
- **Whole-face `--ttf-font` / custom font policy:** External user-supplied `--ttf-font <path>` or custom SFNT faces set `should_subset = false` and are always embedded whole without invoking `subsetter`, so third-party font-rewriting code never parses untrusted user-supplied font binaries.
- **Deterministic ISO 32000-1 §9.6.4 subset tags & mappings:** Each subsetted face receives a deterministic 6-letter uppercase ASCII tag (`^[A-Z]{6}\+`, e.g. `ABCDEF+LiberationSans`) derived via FNV-1a 64-bit over `(postscript_name, sorted_original_gids)`, emitted identically on `Type0 /BaseFont`, `CIDFontType2 /BaseFont`, and `FontDescriptor /FontName`. Because `subsetter` renumbers glyphs and drops the `cmap` table, `/CIDToGIDMap` is remapped through `GlyphRemapper` to the new subset GIDs while `/W` widths and `/ToUnicode` CMaps remain keyed by original CID, and `/Length1` records the uncompressed subset SFNT length.
- **SIL OFL 1.1 Reserved Font Name ("Liberation") confirmation:** Per the SIL Open Font License 1.1 FAQ (§1.15 / §2.8 on document embedding and subsetting), embedding and subsetting an OFL font inside a PDF document with a standard ISO 32000-1 `ABCDEF+` subset prefix is document embedding rather than distributing a Modified Version of the Font Software, so keeping the Reserved Font Name `"Liberation"` in the subsetted PDF font name complies with SIL OFL 1.1.

### 7.4 Risk Spike `S2` Decision (Text & PDF Engine Without Mandatory Font Binaries): **GO**

- **Decision:** **GO** — direct pure-Rust **`%PDF-1.7` / `1.4`** writer (`crates/pdf`) + composite `Type0` / `CIDFontType2` (`/Encoding /Identity-H`, `/ToUnicode` CMap, `/FontFile2` SFNT embedding: bundled-only subsetting for staged Liberation Sans 2.1.5 under `R32.4`, whole-face embedding for `--ttf-font` / custom faces under `R32.2`) + `curvebook-text` Core-14 fallback metrics/glyph path engine. Release builds with staged Liberation Sans 2.1.5 embed only the used style faces (`Regular`, `Bold`, `Italic`, `BoldItalic`) with zero Standard-14 `/Helvetica` or `/Symbol` font objects, while source builds with `--no-default-features` or an empty `BUNDLED_FONTS` still compile and export cleanly via Core-14 Helvetica + Symbol and the fallback chain above.
- **Evidence (verified with `--no-default-features`, `BUNDLED_FONTS` empty, and default features):**
  - Historical `S2` baseline measurement (`spike_s2_` under `--no-default-features`): multi-page PDF generation with `BUNDLED_FONTS` empty completed in `0.293–0.395 ms` (`0.422 ms` default; compressed `2,898` B vs uncompressed `4,600` B; `pages = 2`, `total_objs = 15`, `xref_entries = 16`, `p1_stream_bytes = 1,997`, `p2_stream_bytes = 562`).
  - Visual `L2`–`L3` verification (`--offline`) passed with zero failures under both default features and `--no-default-features` (`curvebook-chart`, `curvebook-text`, `curvebook-pdf`, `curvebook-svg`, `curvebook-render`), `0` Clippy warnings; live per-crate test counts are tracked in [docs/STATUS.md](../STATUS.md).
  - Fidelity verified structurally and at pixel level: `%PDF-1.7` default header (`--pdf-version 1.4|1.7`), whole-face `Type0` / `CIDFontType2` + `/ToUnicode` + `/FontFile2` SFNT embedding for Latin, Greek, and scientific symbols (with Core-14 Helvetica + Symbol preserved for font-free builds), superscripts & subscripts, BiDi RTL reordering, rotated axis titles, `AdditionalTick` across all 7 scales & broken segments, `sRGB` / `CMYK` / `Grayscale` colour spaces, `/MediaBox` / `/TrimBox` / `/BleedBox`, and outlined glyph path mode.
- **Scope note:** Structural parsers and pixel raster tests validate xref tables, compressed streams, `/FontFile2` objects, operators, and XML/text geometry deterministically; interactive opening inside external GUI PDF viewers with installed external `.ttf` fonts was covered by the `G5` external-viewer QA (done).
