# Graphs, page layouts and export capabilities

<!-- Audience: Tier 2 Technical Reference (reference) — exhaustive graph families, axis scales, annotations, layout rules, and export limits belong here; link to Tier 1 guides (desktop-gui.md) for scientist walkthroughs. -->

This technical reference describes CurveBook's graph families, styling overrides, axis scales, annotations, color palettes, page layouts, and vector/raster export limits. For a hands-on start, try [Your first curve fit](desktop-gui.md); for a multi-panel figure, follow [Make a publication figure](workflows/make-a-publication-figure.md).

CurveBook compiles every graph and multi-panel page layout into one device-independent vector scene, ensuring identical geometry on the desktop canvas and in SVG, PDF 1.7, PNG, TIFF, JPEG, and Enhanced Metafile (`.emf`) exports. For automation command schemas, see the [CLI and MCP command registry](registry/commands.html), [Automation: MCP](automation/mcp.md), the [Analysis Kinds Registry](registry/tables.html#analysis-kinds), and the [Parametric Equations Registry](registry/equations.html).

---

## Graph families and accepted table types {#graph-families}

CurveBook provides nine graph families. On any graph sheet, switch between compatible representations from the toolbar's graph-type gallery (or **Change › Change Graph Type…** for more types, the summary measure, and error-bar options):

| Graph family | Accepted sources | Built-in representations |
|---|---|---|
| **XY** | XY, Multiple Variables | Scatter points, connecting lines, splines, spaghetti trajectories, error bars, fitted curves, and AUC shading. |
| **Column** | Column, Nested | Scatter dot plots with mean crossbar and 95% CI (default), before–after lines (default for paired columns), vertical or horizontal bars with replicate dots, box plots, violin plots, and raincloud plots. |
| **Grouped** | Grouped, Nested | Interleaved scatter dot plots with mean crossbar and 95% CI (default), plus interleaved, separated, stacked, or superimposed bars, boxes, violins, and points (including population pyramids). |
| **Contingency** | Contingency | Grouped count bars, stacked count bars, and 100% stacked bars of normalized fractions. |
| **Parts of Whole** | Parts of Whole | Pie, donut (with optional center total), and 100% horizontal stacked bar. |
| **Survival** | Survival table or results | Kaplan–Meier steps or polylines, censor ticks, 95% confidence intervals or SEM, Number at Risk tables, and Cox survival overlays. |
| **Histogram** | Frequency Distribution results, or Column, XY, Grouped, and Multiple Variables tables | Contiguous bars, XY frequency polygons, stepped outlines, cumulative frequency curves, and fitted Gaussian density/CDF overlays. |
| **Multiple Variables** | Multiple Variables | Bubble and scatter plots mapping columns to X, Y, color, size, or point labels, with optional group hulls and ellipses. |
| **Diagnostic** | Results sheets and specialized inputs | Heatmaps, parameter correlation heatmaps, volcano plots, Bland–Altman, Gardner–Altman and Cumming estimation plots, ROC curves, forest plots, residual and homoscedasticity plots, actual vs. predicted, residual vs. row, gap statistic, normal/lognormal Q–Q plots, hierarchical dendrograms, and PCA biplots. |

These diagnostic graphs are not in the **Change Graph Type** dialog and are created through automation: parameter correlation heatmaps, homoscedasticity, actual vs. predicted, residual vs. row, and gap statistic plots.

Notable representation options across families:

- **XY curves and trajectories:** Connecting lines run point to point. Through automation they can also be a staircase, a Fritsch–Carlson or Steffen monotonic cubic spline, or an Akima spline. XY graphs also support before–after connections, longitudinal spaghetti trajectories for individual replicates, and confidence or prediction bands around fitted curves.
- **Theoretical distribution overlays:** Plot continuous Normal, Student *t*, Fisher *F*, and $\chi^2$ density curves with shaded tails, or discrete Binomial and Poisson PMF spikes, bars, and step-CDF curves.
- **Column and Grouped options:** New Column, Grouped, and Nested graphs default to deterministic beeswarm scatter dot plots with a horizontal mean crossbar and 95% CI error bars (omitting default 95% CI error bars at $n \le 3$ so small groups show individual points and the mean mark without noisy intervals; if only some groups are that small, the caption says so, and an error bar you choose yourself is always drawn). Contingency tables keep count bars by default, and paired Column tables default to before–after lines. Both families support horizontal orientation (axis titles, scales, and limits turn with the graph), back-to-back stacked population pyramids, and two- or three-way designs. Bar-with-points, box-and-whisker (Tukey 1.5×IQR), violin (full or truncated with raw points), and raincloud representations remain available in **Change › Change Graph Type…**. Min–max and percentile whiskers (10–90, 5–95, 2.5–97.5, and 1–99) are available through automation only.
- **Survival metrics:** Display percent survival, percent cumulative events, or fraction survival with Greenwood 95% confidence intervals (drawn as dashed lines by default) or SEM error bars, plus Cox PH baseline and covariate-profile overlays. Survival plots should include the **Number at Risk** table over time so readers can judge sample size across follow-up.
- **Heatmaps and forest plots:** Heatmaps support continuous color ramps, row/column labels at 0°, 45°, or 90°, and parameter correlation matrices with a −1 to 1 colorbar. Forest plots accept regression estimates or pre-summarized study bounds (**Mean / Lower / Upper** or **Mean / -Err / +Err**), with optional pooled diamonds and reference lines. A new forest plot uses the ratio scale, with the no-effect line at 1, when the estimate column is named after a ratio (such as "Hazard ratio" or "OR") and all its values are above zero. When a heatmap has no room for all row or column names even in smaller type, it shows every second or third name and so on, and a warning says how many are left out.
- **Statistical diagnostic plots:**
  - **Volcano plots:** Plot fold change ($\log_{2}\text{FC}$ or raw group difference) against significance ($-\log_{10} P$, $-\log_{10}\text{adj.\ }P$, or $-\log_{10} q$) with configurable cutoffs, Okabe–Ito up/down/non-significant styling, optional Up/Down/NS hit counts, exact-zero *P*-value ceiling indicators (`▲`), non-overlapping feature labels with leader lines, and hybrid SVG/PDF output at omics scale.
  - **Bland–Altman plots:** Display mean bias and 95% limits of agreement against sample averages.
  - **Estimation plots:** Support **Gardner–Altman** two-group views and **Cumming** multi-group layouts (Shared Control, Paired Repeated, and Adjacent Pairs), pairing raw observations with seeded BCa or percentile bootstrap effect distributions as shaded half-violins (Mean Difference, Median Difference, Hedges' *g*, and Cliff's delta) and optional matched-pair slope lines (Gardner & Altman 1986; Cumming 2012; Ho et al. 2019). Limits, scale, and breaks of the value axis apply to the panel with the values; the panel with the differences keeps its automatic axis.
  - **ROC and calibration:** ROC plots show sensitivity vs. $1 - \text{specificity}$ with a diagonal reference line and AUC label (from standalone ROC or multivariable logistic GLM). Actual vs. predicted plots include a $y = x$ identity line and Hosmer–Lemeshow calibration bins.
  - **Residuals, Q–Q and clustering:** Homoscedasticity plots show residual spread vs. fitted values; residual vs. row plots trace GLM or Cox–Snell residuals; normal and lognormal Q–Q plots compare sample values with Blom quantiles; gap statistic plots draw consensus K-means Gap curves with 1-SE bars and the optimal $k^*$; standalone **hierarchical dendrograms** render agglomerative merge trees with an optional cut-height line; and **PCA biplots** overlay PC1 vs. PC2 observation scores (colored by a grouping column) with scaled variable loading vectors.

---

## Series styling, error bars and overrides {#series-styling}

- **Series styling:** From **Change › Format Graph** (`Cmd/Ctrl+Shift+I`), control each dataset's visibility, label, color, opacity, secondary Y-axis assignment, marker shape (circle, square, triangle, diamond), marker fill (filled, open, or half-filled), size, and line dash style. Choose the summary measure (mean, median, geometric mean) in **Change › Change Graph Type…**. Cross markers and exact RGBA colors are available through automation only. You can apply changes to one dataset or all datasets at once. Switching between point-based graph types (scatter, scatter with line, aligned dots, raincloud, or before–after), re-showing hidden markers, or switching a series from bars to points preserves each series' distinct marker shape instead of resetting every series to a circle.
- **Positioning and overlays:** Show individual replicate trajectories, nudge XY series horizontally in data units (included in automatic axis bounds; nudging in points is available through automation only), and adjust bar width and border thickness. Raw data points and fitted curves have independent visibility toggles so a fit to a filtered subset can be drawn without duplicate markers.
- **Error bars:** New graphs default to a two-sided **95% CI** error bar. In the default group-graph view (individual points with a mean crossbar), the default 95% CI bar is omitted automatically when $n \le 3$ so small groups show individual points and a center mark without an error bar (explicitly chosen error bars and legacy saved figures are preserved). Six error-bar metrics are available, each with configurable direction (both, upper only, lower only) and line thickness (end caps and stroke patterns through automation only):
  - **95% CI (default):** Two-sided 95% Student-*t* confidence interval around the mean (precision of the estimated mean, not a prediction interval for individual observations).
  - **SD:** $\pm 1\text{ SD}$ ($n - 1$ denominator; data spread).
  - **SEM:** $\pm 1\text{ SEM} = \text{SD}/\sqrt{n}$ (precision of the estimated mean).
  - **IQR:** Asymmetric $[Q_1, Q_3]$ quartiles (data spread).
  - **Range:** Full minimum-to-maximum interval (data spread).
  - **Explicit subcolumns:** Pre-summarized bounds read from **Mean / SD**, **Mean / SEM**, **Mean / SD / N**, **Mean / SEM / N**, **Mean / %CV / N**, **Mean / -Err / +Err**, **Mean / Lower / Upper**, or **Median / Q1 / Q3**.
  On log scales, zero or negative lower error bounds clamp to the axis floor and are recorded in scale diagnostics.
- **Per-point overrides:** Use **Change › Format Selected Points…** to highlight, restyle, or hide an individual replicate without editing table cells.

---

## Axis scales, broken axes and frames {#axes-and-scales}

### Axis scales {#axis-scales}

Set the scale independently on the X axis, primary Y axis, and secondary right Y axis (**Change › Format Axes**):

| Scale | Forward mapping | Valid domain |
|---|---|---|
| **Linear** | $x$ | All finite real numbers. |
| **Log10** | $\log_{10}(x)$ | Strictly positive $x > 0$. |
| **Log2** | $\log_2(x)$ | Strictly positive $x > 0$. |
| **Ln** | $\ln(x)$ | Strictly positive $x > 0$. |
| **Symlog10** | $\operatorname{sgn}(x)\,\log_{10}(1 + |x| / \text{linthresh})$ | All finite real numbers (finite $\text{linthresh} > 0$). |
| **Asinh** | $\operatorname{asinh}(x / \text{scale})$ | All finite real numbers (finite $\text{scale} > 0$). |
| **Logit** | $\ln\!\left(\frac{p}{1 - p}\right)$ (0–1 or 0–100%) | Open interior $0 < p < 1$ (or $0 < p < 100$). |
| **Probit** | $\Phi^{-1}(u / 100)$ | Open percentage interior $u \in (0, 100)$. |
| **Reciprocal** | $1 / x$ (optional direction reversal) | Non-zero $x \ne 0$. |

**Symlog10** and **Asinh** provide bi-symmetric logarithmic scaling across positive, zero, and negative values (for example signed fold changes or background-subtracted assays); **Symlog10** is shared with continuous colorbar symlog scaling. Points outside a non-linear scale's domain and non-finite values are skipped and noted in scale diagnostics rather than causing an error. Each axis segment generates up to 256 ticks. Tick labels support decimal, unsigned absolute decimal (for population pyramids), power-of-ten superscript, scientific E, antilog, engineering SI, or categorical formats, with configurable tick direction (outside, inside, both, none) and label visibility.

### Discontinuous and broken axes {#broken-axes}

Any axis can be split into 1 to 3 contiguous range segments, each with its own `[min, max]` interval and proportional visual share. Segments are separated by a configurable gap marked with a double-slash, zigzag, or blank-gap ornament; bars, lines, and points clip cleanly at break boundaries. On dose–response graphs with a log concentration axis, use a broken axis to display dose `0` cleanly alongside positive concentrations rather than substituting a nonzero constant. When a mean lies outside the axis range, the part of its error bar that is inside is still drawn, and a warning names the hidden mean.

### Frame presets, thresholds and additional ticks {#frames-and-ticks}

- **Frame presets:** Choose Open L (default left and bottom spines), offset Tufte spines trimmed to the data range (default 6 pt offset), a plain four-sided box, dual-Y with a right axis, or axes crossing at `(0, 0)`.
- **Thresholds and custom ticks:** Add dashed or shaded threshold bands, custom labeled tick marks, and vertical reference gridlines (such as null-effect lines on forest plots).
- **Canvas size and background:** New standalone graphs default to **252 × 180 pt** (3.5 × 2.5 in; 88.9 × 63.5 mm). Choose a size preset and a solid or transparent background fill in the Graph Inspector **Canvas** tab. Exact custom dimensions are available through automation only. A transparent fill lets you place axis-free overlays and insets cleanly in multi-panel layouts.

---

## Annotations, pairwise brackets, Piepho CLD and live TeX equations {#annotations-and-significance}

- **Geometric and text annotations:** Place lines, arrows, rectangles, ellipses, shaded spans, legend positions, and rich text callouts (**Insert › Insert Object › Add Graph Annotation**). Text annotations support subscripts, superscripts, Greek Unicode characters, Info constant hooks (`{{Info:Key}}`), and Result scalar hooks.
- **Live embedded result tables:** Copy cells from a results sheet and choose **Edit › Paste Special › Paste Result Table** onto a graph or layout. Configure transpose, header visibility, font size, borders, and fill colors; embedded tables update live across RGBA, SVG, PDF, and `.emf` outputs.
- **Embedded raster images:** Insert PNG, JPEG, or TIFF images via **Insert › Insert Object › Insert Image on Graph…** or **Insert › Insert Object › Insert Image on Layout…** with crop insets, borders, rotation, and aspect-ratio lock. SVG images are rejected and CurveBook never fetches remote URLs. Each image and compiled layout is capped at 32 MiB, 16,384 px per side, and 67,108,864 total pixels.
- **Live TeX best-fit model equations:** Use **Insert › Insert Object › Insert Fitted Model Equation…** to link a graph to a linear regression, nonlinear regression, or Passing–Bablok result. Display the equation symbolically or with substituted coefficients; it updates automatically on refit. Typesetting uses Knuth's TeXbook Appendix G math boxes, supporting stacked `\frac`, `\dfrac`, `\tfrac`, `\binom`, `\sqrt` with vinculum, stacked superscripts/subscripts, scaled `\left...\right` delimiters, and Greek parameter names.
- **Pairwise significance brackets and compact letter display** (**Insert › Pairwise Comparisons…**):
  - **Brackets only:** Draw horizontal or stepped comparison brackets labeled with numeric *P*/*q* values (default), opt-in stars (`*` to `****`, or `ns`), or custom text.
  - **Compact letter display:** Opt-in compact letter display (`a`, `ab`, `b`, …) computed from pairwise comparison records using Piepho's (2004) algorithm, ordered by descending or ascending mean and placed conflict-free above dot plots, bars, boxes, or violins. Means sharing at least one letter are not significantly different under the named test and $\alpha$ (Piepho 2018); a shared letter does not prove equivalence, and differing letter sets that still share a letter (such as `ab` and `bc`) do not by themselves indicate a difference.
  - **Brackets and compact letter display:** Draws both together without overlap.
  - **Family completeness and subset disclosure:** Stars and compact letter displays are opt-in and must name the test and $\alpha$ in the figure or caption. Results tables always retain every comparison in the family; if you filter brackets to a subset, state how many comparisons out of the full family are shown (for example, *"3 of 10 comparisons shown"*) on the figure and state the selection rule in the caption.

---

## Color palettes, colormaps and CVD preview {#palettes-and-cvd}

- **Curvebook (default for new graphs):** Indigo, coral, forest, honey, sky, plum, teal, and olive. The colors are adapted from Paul Tol's Muted scheme and were chosen in simulations to stay distinct with color-vision deficiency.
- **Curvebook bright:** A vivid set in matching order, for slides and posters.
- **Dark outlines:** Both Curvebook palettes draw a dark outline around points, and a thin dark edge along solid lines in light colors such as honey and sky, so they stay visible on white paper. Dashed lines have no edge. Graphs you already saved keep their palette.
- **Other qualitative palettes:** Okabe–Ito, Paul Tol Bright, Paul Tol Muted, Paul Tol High Contrast, Paul Tol Vibrant, ColorBrewer Set2, ColorBrewer Dark2, and Monochrome Print. Switch palettes from **Palette** on the toolbar or the **Data** tab of the Graph Inspector.
- **Continuous colormaps:** Viridis, Cividis, Plasma, Batlow, Lipari, Bam, Berlin, Diverging Blue–Red, PuOr, and Grayscale, interpolated perceptually in Oklab (custom ramps accept up to 256 stops; discrete sampling up to 4,096 samples).
- **Live CVD and grayscale preview:** **View › Color Vision Preview** applies the Machado (2009) deuteranopia, protanopia, and tritanopia matrices and a grayscale print preview on screen without altering stored figure colors or exports.

---

## Batch creation and selective style inheritance {#style-inheritance}

- **One graph per dataset:** In **Insert › New Graph…**, enable one graph per dataset (with an optional shared Y-axis title) to create individual single-series graphs across all datasets of a data table or transform result in one undoable step.
- **Multi-target style cloning:** Use **Change › Apply Style From…** (or multi-select graphs in **View › Gallery**) to copy selected style facets—axes, palette and series styles, fonts, error bars, legend placement, and canvas size—from a donor graph to one or more target graphs while keeping each target's data bindings, series titles, and fitted overlays intact.

---

## Page layout composition {#page-layouts}

A page layout (**Insert › New Page Layout** or **Arrange › Page Layout Composer**) combines up to 64 panels on one physical page:

- **Physical units and journal presets:** Drag panels into place, or type their width and height in points. Pages can be portrait or landscape. **Change › Canvas Preset** offers 88 mm, 130 mm, 180 mm, full-page portrait, 16:9 slide, and poster presets; more journal widths are available through automation. Applying a preset keeps text and line weights at their exact point sizes. Proportional scaling is available through automation only.
- **Arrangement, equalization, Z-order and badges:** Combine live graphs, live result tables, embedded images, and text. Align shared plot origins (**Arrange › Align Plot Origins**), match inner plot scales to within 0.25 pt (**Arrange › Equalize Scaling…**), adjust panel stacking order, place transparent overlays and insets, and add automatic panel badges (`A, B, …` or `a, b, …`).

---

## Publication preflight, export capabilities and limits {#export-capabilities}

### Canvas print preflight {#preflight}

Run **File › Export › Check Before Export** to inspect compiled vector primitives before saving. Preflight reports non-blocking warnings when:

- Any visible text (including subscripts and superscripts) renders smaller than 5.0 pt.
- Any stroked path renders thinner than 0.25 pt.
- A text anchor or bounding box falls outside the canvas or clip rectangle.
- Two labels are printed over each other, for example long group names over a legend.
- Text hardly stands out from a dark background, for example black labels on dark paper.

### Supported export formats and hard safety limits {#export-formats}

| Format | Key capabilities | Enforced limits |
|---|---|---|
| **SVG 1.1** | Exact vector paths, embedded fonts or outlined text, and structural validation. | Finite bounds; coordinate precision 0 to 6 (default 3). |
| **PDF 1.7** | Compressed vectors, sRGB, CMYK, or Grayscale color, multi-page output, trim/bleed boxes, and RTL BiDi text. | 64 pages, 500,000 primitives, and 32 MiB output. |
| **PNG, TIFF & JPEG** | 2×2 supersampled antialiasing, DPI or pixel sizing, resolution metadata, LZW/Deflate TIFF compression, and JPEG quality control. | 16,384 px per side; 67,108,864 total pixels (8,192 × 8,192). |
| **Windows EMF (`.emf`)** | Vector curves and Unicode text using Arial metrics for Windows and Office compatibility. | Finite positive dimensions within the 32-bit EMF byte limit. |

Format-specific notes:

- **SVG:** Supports pretty-printing, optional XML declaration and metadata, outlined text glyphs, and embedding the bundled Liberation Sans TrueType faces directly into the SVG.
- **PDF 1.7:** Release builds embed bundled **Liberation Sans 2.1.5** TrueType faces (or a custom `--ttf-font` override) so text stays selectable and visually identical across operating systems, with optional outlined glyphs, alpha transparency, sRGB/CMYK/Grayscale color spaces, and physical trim and bleed boxes.
- **PNG, TIFF & JPEG:** Rasterizes with 2×2 supersampled antialiasing, embeds DPI metadata in PNG and TIFF (uncompressed, LZW, or Deflate), and writes opaque RGB JPEG with configurable quality. Aspect ratio is always preserved; DPI targets exceeding pixel caps return an explicit limit error instead of stretching.
- **Windows EMF:** Emits little-endian ECMA-234 vector records with cubic Bézier curves and Unicode text mapped to Arial (metrically identical to Liberation Sans), plus an optional raster fallback.

### Export typography and cross-platform parity {#export-typography}

Every CurveBook release bundles **Liberation Sans 2.1.5** (Regular, Bold, Italic, and Bold Italic; SIL OFL 1.1) for figure layout, canvas preview, and export. Interface fonts follow each operating system's native typography and never affect figure output.

- **Repertoire and fallback order:** Liberation Sans covers Latin, full Greek, Cyrillic, punctuation, arrows, and standard scientific/mathematical symbols. For characters outside that repertoire (such as CJK or right-to-left scripts), exports search in order: (1) the bundled export font (or `--ttf-font <path>` for PDF exports), (2) runtime `CURVEBOOK_FONTS_DIR` for uncovered characters only, (3) host operating-system fonts for uncovered characters only, and (4) built-in vector stroke outlines. Any runtime or host font fallback is recorded on the export result.
- **PDF-only font override:** `--ttf-font <path>` applies to PDF exports only; SVG/raster exports and the interactive canvas preview continue to use the default export font.
- **Viewer font substitution in editable SVG, EMF, `.pptx`, and `.docx`:** Editable SVG (without outlined text or embedded fonts), Windows EMF, and `.pptx`/`.docx` exports using editable SVG or EMF emit identical markup on every platform, but on-screen rendering depends on fonts installed in the viewer or office suite. Font-embedded SVG is portable within the covered Liberation Sans repertoire; uncovered characters may trigger viewer substitution and record a fallback warning. When exact cross-platform visual parity is required for arbitrary scripts, export to **PDF**, **outlined SVG**, or **PNG/TIFF**.

---

## Graph and export defaults {#graph-export-defaults}

New graphs and exports start with the defaults below. Saved figures preserve their stored representation, palette, and styling when reopened:

| Setting | Default | Notes |
|---|---|---|
| Group graph representation (Column, Grouped, Nested) | Individual points (beeswarm) + mean crossbar + 95% CI | Nested tables plot unit means + 95% CI; Contingency keeps count bars; paired Column defaults to before–after lines. |
| Forest plot scale | Ratio when the estimate column is named after a ratio, otherwise difference | Saved forest plots keep their scale and show a warning instead. |
| Small-group error bar rule | Omit default 95% CI bar at $n \le 3$ | Shows points and center mark only; user-chosen error bars are always drawn. |
| Color palette | **Curvebook** | Dark ink marker outlines and thin dark edges on solid light-colored lines. |
| Standalone canvas size | 252 × 180 pt (3.5 × 2.5 in; 88.9 × 63.5 mm) | Solid opaque background fill. |
| Axis frame, scale, and ticks | Open L frame, Linear scale, 1.0 pt spine, outward ticks, decimal labels | `Log10` segments enable `2..9 × 10^k` minor ticks automatically. |
| Error bar metric | Two-sided 95% Student-*t* CI | SD, SEM, IQR, Range, and explicit subcolumns remain one choice away. |
| Pairwise comparison brackets | Exact numeric *P*/*q* values | Significance stars (`*`–`****` / `ns`) are opt-in. |
| Page layout width preset | Double-column (174 mm) | Configurable in **Change › Canvas Preset** or the Layout Composer inspector. |
| PDF export | PDF 1.7, sRGB, embedded Liberation Sans 2.1.5 | Selectable text (outlining off by default); `--ttf-font` overrides PDF font only. |
| SVG export | SVG 1.1, opaque background, coordinate precision 3 | Same default across desktop, CLI, batch, MCP `export_file`, and live-control `doc.export`; outlined text off by default. |
| Raster export (PNG / TIFF / JPEG) | 300 DPI, Deflate TIFF compression, JPEG quality 92, opaque color, strict pixel limits | Same default across desktop, CLI, batch, MCP `export_file`, and live-control `doc.export`; `render_preview` and live-control `render.preview` default to 144 DPI with capped preview dimensions. |
| PowerPoint (`.pptx`) export | 16:9 widescreen, editable SVG + 300 DPI PNG fallback | PNG-only and `.emf` modes available in **File › Export › PowerPoint (.pptx)…**. |
| Print preflight thresholds | Warn if text < 5.0 pt, stroke < 0.25 pt, or text exceeds canvas/clip bounds | Non-blocking warnings in **File › Export › Check Before Export**. |
