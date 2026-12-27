# CurveBook Visualisation Philosophy

> [!CAUTION]
> **DRAFT — DO NOT REFERENCE AS POLICY.**
> This document is an active, unstable working draft under heavy iteration. **Agents and contributors MUST NOT treat this file as policy, cite it as a binding rule, or implement changes solely because they are written here.**
> All binding rules live in the [existing figure specs](#4-where-the-rules-live-today) (`docs/figure-design.md`, `docs/design-language.md` §10, `docs/statistical-philosophy.md`, and `AGENTS.md`).

**Scope.** This document governs **scientific figures and visual encodings**: how CurveBook turns experimental data and statistical results into graphs and multi-panel figures on figure paper (on screen and in every export). It covers perceptual encoding choices, honest defaults for small-*n* and structured lab designs, showing data alongside summaries and uncertainty, scales and axes, colour and visual hierarchy on figure paper, multi-panel composition, and accessible figure representations.

It sits alongside the adopted [Statistical Philosophy](statistical-philosophy.md) (method selection, reporting, provenance) and the draft [Design Philosophy (User Experience)](design-philosophy.md) (application chrome, navigation, dialogs, feedback, workspace interaction). Concrete typography, stroke, marker, spacing, and rendering rules live in [Figure Design](figure-design.md) and [Design Language §10](design-language.md#10-figures-and-data-colour).

---

## 1. The philosophy

> **Opinionated, and we show our work.** CurveBook makes deliberate choices about statistics, figures and the interface. It makes consequential defaults visible, gives scientists defensible alternatives, shows how results were produced, and states both the reasons and evidence limits behind its design decisions.

*(Shared framing proposed in [`design-philosophy.md`](design-philosophy.md#1-the-philosophy); wording to be unified across all three philosophies once drafted.)*

### 1.1 What a scientific figure is for *(draft)*

*(To be refined as foundational sources are triaged in [`visualisation-philosophy-sources.md`](visualisation-philosophy-sources.md).)*

A CurveBook figure serves two linked jobs for experimental scientists working under time pressure—often with small groups (*n* = 3–10) and structured lab designs:

1. **Seeing the data honestly during analysis (*exploration / discovery*):** rapidly inspecting raw observations, distribution shape, pairing/nesting structure, outliers, and deviations from explicit or implicit models before conclusions harden.
2. **Communicating the result in print and on screen (*presentation / communication*):** producing publication-ready figures that display convincing patterns accurately, state uncertainty clearly, stay legible at final printed size and under colour-vision deficiency or greyscale printing, and match the statistical analysis that produced them.

Data and models belong together: graphics and statistical analysis are complementary, so effective data plots invite comparison to a model and model plots show the underlying data alongside the fit ([Gelman & Unwin, 2013](visualisation-philosophy-sources.md#gelman--unwin-2013)). Visual analysis sits between two opposing failures: blind confirmatory testing risks *missed discovery* (fitting models while remaining blind to unanticipated structure or model violations), whereas uncalibrated visual exploration ("rough confirmatory analysis") risks over-interpreting random noise. Treating exploratory and diagnostic figures as **model checks**—comparing observed data against expected or simulated reference distributions—bridges EDA, model diagnostics, and statistical inference ([Buja et al., 2009](visualisation-philosophy-sources.md#buja-cook-hofmann-lawrence-lee-swayne--wickham-2009); [Hullman & Gelman, 2021](visualisation-philosophy-sources.md#hullman--gelman-2021)). Across both phases, figures should be **reproducible** (exact data and transformations recorded), **repeatable** (pixel-identical when regenerated, including seeded jitter), and separate **content** (data, transforms, aesthetic mappings, scales) from **design** (themes, typography, palettes) so scientists never need manual post-processing in an external graphics editor ([Wilke, 2019](visualisation-philosophy-sources.md#wilke-2019)).

### 1.2 Cognitive foundations *(draft)*

Scientific figures work by exploiting the strengths of human vision while designing around its bottlenecks ([Franconeri et al., 2021](visualisation-philosophy-sources.md#franconeri-padilla-shah-zacks--hullman-2021); [Cleveland, 1993](visualisation-philosophy-sources.md#cleveland-1993)):

- **Pattern perception vs. table look-up.** Visual decoding splits into *pattern perception* (decoding physical geometry via *detection*, *assembly* into gestalts, and *estimation*—discrimination, ranking, ratioing) and *table look-up* (decoding scale values via *scanning*, *interpolation*, and *matching*) ([Cleveland, 1993](visualisation-philosophy-sources.md#cleveland-1993)). Viewers extract global ensemble statistics (means, extrema, outliers, overall shape) in parallel within a fraction of a second, whereas comparing specific subsets of values is slow, serial (only a handful per second), and limited in relational complexity. Visual grouping cues (`connecting lines > proximity > colour > shape`) and direct depictions of differences ("deltas") steer which comparisons a reader actually makes; even for position on a common scale, comparison accuracy degrades as perpendicular separation increases ([Cleveland & McGill, 1984](visualisation-philosophy-sources.md#cleveland--mcgill-1984)), while equal-interval visual reference grids improve cross-panel comparison in juxtaposed small multiples via Weber's Law ([Cleveland, 1993](visualisation-philosophy-sources.md#cleveland-1993)). Human vision also reacts disproportionately to gaps, colour inconsistencies, and sparse boundary/edge effects while missing subtle deviations in large patterns, reinforcing that **pre-attentive visual channels belong to the data** while grids and axes remain attentive and recessive ([Buja et al., 2009](visualisation-philosophy-sources.md#buja-cook-hofmann-lawrence-lee-swayne--wickham-2009)).
- **Perceptual accuracy, orientation & known illusions.** Visual channels differ in precision depending on the task: for pairwise magnitude and ratio judgments, position on a common scale beats unaligned length (stacked bars) and angle (pie slices) by roughly 1.4×–2.5× with far fewer large errors and no middle-range underestimation bias ([Cleveland & McGill, 1984](visualisation-philosophy-sources.md#cleveland--mcgill-1984)), though intensity can outperform position for judging averages across many values ([Franconeri et al., 2021](visualisation-philosophy-sources.md#franconeri-padilla-shah-zacks--hullman-2021)). For curves and time series, rate-of-change perception depends on segment *orientation* rather than slope and is optimised by **banking to 45°** (setting length-weighted mean absolute orientation to 45°, [Cleveland, 1993](visualisation-philosophy-sources.md#cleveland-1993)). For categorical scatterplots, colour provides the fastest parallel assembly; in monochrome or under heavy overlap, filled marks collapse into blobs and regular polygons assemble poorly compared with open, connected texture-separable (*corecue*) symbols ([Cleveland, 1993](visualisation-philosophy-sources.md#cleveland-1993)—in live tension with [Wilke, 2019](visualisation-philosophy-sources.md#wilke-2019) Ch. 25's solid-marker preference). Figures must guard against recurring perceptual distortions: truncated length axes (which mislead even when marked with a broken-axis symbol), steep-slope line-difference illusions (including stacked area/line charts, motivating direct difference plots), intensity-on-intensity contrast illusions, scaling circles/icons by radius instead of area, 3D perspective distortion, and spurious category boundaries in multi-hue colormaps.
- **Working memory & graph schemas.** Viewers interpret figures through learned schemas (e.g., up = more, right = more, darker/more opaque = more on white paper; bars invite discrete comparisons while lines invite continuous trends) and under tight working-memory limits. Direct labels avoid the back-and-forth lookup cost of legends where unambiguous, and authors suffer from a *curse of knowledge* that makes them overestimate what a naive reader will notice without visual guidance. Clean defaults are justified by reducing working-memory load, preventing illusions, and guiding comparison—not by a bare "minimal ink" mantra, for which empirical evidence is mixed.
- **Honest uncertainty perception.** Bar containers and bare error bars invite systematic misreadings explained by converging cognitive theories ([Padilla, Kay & Hullman, 2022](visualisation-philosophy-sources.md#padilla-kay--hullman-2022); [Franconeri et al., 2021](visualisation-philosophy-sources.md#franconeri-padilla-shah-zacks--hullman-2021)): *visual boundaries = cognitive categories* (within-the-bar bias and binary inside/outside readings of interval caps), *attribute substitution / deterministic construal error* (mistaking CIs for min/max ranges even with explicit keys), CI-overlap fallacies, and overestimating treatment effects when inferential intervals (SE/CI) are shown without underlying spread. Frequency framings (countable-grid icon arrays, quantile dotplots, HOPs), metaphoric/value-suppressing encodings where exact lookup is secondary, and **pairing intervals with disaggregated observations or distributional views** (hybrid scatter/density + interval plots) calibrate effect-size and sample-size judgment far more reliably than bare intervals or mean-aggregated bars alone ([Hullman & Gelman, 2021](visualisation-philosophy-sources.md#hullman--gelman-2021); [Padilla, Kay & Hullman, 2022](visualisation-philosophy-sources.md#padilla-kay--hullman-2022); links directly to [`statistical-philosophy.md`](statistical-philosophy.md) `SP1`–`SP2`).

### 1.3 Craft and editorial compass *(draft)*

Empirical perception science tells us what human vision decodes accurately; visual craft turns that knowledge into clear, disciplined scientific graphics ([Tufte, 2001](visualisation-philosophy-sources.md#tufte-2001); [Wilke, 2019](visualisation-philosophy-sources.md#wilke-2019); [Gelman & Unwin, 2013](visualisation-philosophy-sources.md#gelman--unwin-2013)):

- **Instruments for reasoning, not decoration.** A scientific figure unites substantive, statistical, and visual skills to let the reader think about the data rather than about production technique. Small, non-comparative, heavily labelled sets of numbers often belong in prose or a table rather than a chart, and graphic structure should never be turned into ornament (no decorative "Ducks", no fake 3D perspective, no vibrating moiré cross-hatching, and no heavy grids that camouflage data). Favour familiar, standard graphical forms ("window pane" conventions) over novelty for its own sake so visual conventions carry the exposition, while keeping figures clean and attractive enough to invite careful reading.
- **Show data variation, not design variation.** Visual magnitudes must remain proportional to numerical magnitudes (proportional ink: zero baseline for linear bars/areas; baseline `1` for log-scale ratio bars, and dots rather than bars for log-scale amounts), the number of information-carrying visual dimensions must not exceed the dimensionality of the data, and slices compared in small multiples must hold scale and visual language constant so every visual difference reflects the data. Do not cram into a single graph what is clearer in two or more linked views (and use distinct forms—such as lines for rates and bars for counts—when adjacent panels show different kinds of quantities); always preserve context ("Compared to what?") rather than quoting isolated endpoints.
- **Balance data and context through restraint and weight.** Contrast in line weight signals contrast in meaning: data marks and curves carry greater visual weight than axes, frames, and connecting or reference lines. Non-data ink—such as light orthogonal grids perpendicular to the key variable, a `y = x` identity line for paired scatterplots, calm tints, or light facet framing—earns its place when it anchors data and aids reading, while excessive ink removal leaves points floating and facets unanchored. Strict ink minimisation and extreme data density remain bounded by working-memory load, print legibility (always judged at final print size rather than zoomed full-screen), and CurveBook's small-*n* lab figures (`§1.2`).
- **Words, numbers, and pictures together.** Treat figures as integrated paragraphs about data: favour direct labels over legend lookup where unambiguous (and match legend order to visual data order when a legend is needed), spell out words in clear upper-and-lowercase type, keep text horizontal where practical, and verify colour-blind and greyscale resilience rather than relying on palette names alone. In exploratory displays, annotations should explain *how* to read the design (units, scale, estimand, *n*) rather than prescribing *what* to conclude.
- **Perceptually uniform colour in HCL space.** Choose statistical palettes along perceptual **Hue–Chroma–Luminance (HCL)** axes rather than hardware RGB or confounded HSV ([Zeileis, Hornik & Murrell, 2009](visualisation-philosophy-sources.md#zeileis-hornik--murrell-2009)): qualitative palettes hold luminance and chroma equal so no category dominates visually; sequential palettes vary luminance monotonically (requiring a strong luminance gradient for heatmaps/continuous fields) so ordering survives greyscale printing and CVD; and diverging palettes pair symmetric luminance-balanced paths around a neutral light-grey midpoint, favouring yellow/blue hues over red/green for colour-vision deficiency.
- **Principles guide choice, not dogma.** Visual rules exist to generate stronger options and prevent predictable failures, never to enforce rigidity—when a rule produces unclear or graceless marks on the page, clarity and the data's own structure win.

### 1.4 Structural grammar and defaults *(draft)*

A scientific plotting tool should treat figures as composable visual structures rather than a rigid catalogue of named chart types ([Wickham, 2010](visualisation-philosophy-sources.md#wickham-2010); [Hullman & Gelman, 2021](visualisation-philosophy-sources.md#hullman--gelman-2021)):

- **Composable layers.** Scientific figures naturally combine orthogonal components—data and aesthetic mappings, statistical transformations, geometric marks, position adjustments, scales, coordinate systems, and facets—typically uniting at least three layers: raw data, context, and a statistical summary.
- **Global scale training & transparent transformations.** Scales (and their inverse guides: axes and legends) train globally across all facets and overlaid layers so cross-panel comparisons stay valid. Scale transformations (applied *before* statistical summaries, keeping axes labelled in original data units) are distinct from coordinate transformations (applied *after* summaries, reshaping curves and geoms), and the rendered figure should leave no ambiguity about which was applied.
- **Intelligent defaults, model checks & graphical linting.** Rapid exploration needs concise, sensible defaults that stay inspectable and explain *why* they were chosen—defaulting to disaggregated observations and uncertainty rather than bare mean aggregations, parameterising histograms by interpretable bin width in data units, and pairing confirmatory analyses with graphical model checks (alongside accessible table equivalents) while keeping optional reference-distribution checks reversible so they aid judgment without cognitive overload. Because a valid grammar still permits misleading charts, the tool should pair defaults with gentle, non-blocking "grammar-checker" nudges for predictable pitfalls—such as encoding more than three variables in one panel (suggesting faceting), severe overplotting, alphabetical category ordering, or polar-coordinate distortion.

### 1.5 Relationship to Statistics and UX

- **Statistics** ([`statistical-philosophy.md`](statistical-philosophy.md)) defines *what* is estimated, which observations are independent, and what uncertainty belongs to the inference.
- **Visualisation** (this document) defines *how* those data, summaries, uncertainty intervals, and diagnostics are visually encoded on figure paper.
- **User Experience** ([`design-philosophy.md`](design-philosophy.md)) defines *how* the scientist navigates, builds, inspects, and edits those figures in the application chrome.

---

## 2. Taking a position and showing our work

A visualisation choice deserves a philosophy position when it changes what a reader perceives or concludes, obscures the underlying data or uncertainty, or creates a systematic bias across figures. Sort it by two questions: how much does it change what the reader concludes, and how good are the grounds for choosing?

| | **Strong grounds** | **Weak grounds** |
|---|---|---|
| **High consequence** | **Take a position.** This is what the philosophy is for. | **Don't choose for them.** Offer clean alternatives and state what each shows. |
| **Low consequence** | **Make it a rule** in [`figure-design.md`](figure-design.md); no philosophy needed. | **Follow convention** and move on. |

A position must also pass one test: *could a reasonable, informed person choose the other way?* Following [Wilke (2019)](visualisation-philosophy-sources.md#wilke-2019) (*ugly* vs. *bad* vs. *wrong*), mathematically or factually **wrong** figures ("never clip data points off-canvas silently", "never draw unlabelled bars whose heights contradict their values") are correctness, not a position; purely **ugly** flaws (clash of fonts, jarring saturation) belong in [`figure-design.md`](figure-design.md) house style; and **bad** perceptual or interpretive failures—where a reasonable author might still choose otherwise—are where CurveBook takes a philosophy position and owes its reason, backed by sources recorded in [`visualisation-philosophy-sources.md`](visualisation-philosophy-sources.md) before the rule is written here.

Finally, design choices and their verification live on four nested levels ([Munzner, 2009](visualisation-philosophy-sources.md#munzner-2009)): **domain problem** (what the scientist actually needs to know) → **data and operation abstraction** (which derived quantities and comparisons we show) → **visual encoding and interaction** (how those quantities are encoded on figure paper) → **rendering algorithm** (drawing it accurately and fast). Upstream errors cascade downstream—prettier rendering cannot rescue showing the wrong summary for a study design—so each `VP*` position states its upstream assumptions and matches its verification to the right level rather than mistaking a downstream check (such as fast rendering) for upstream validity.

---

## 3. Principles *(to be built from triaged sources)*

Principles use stable `VP*` IDs (`VP1`, `VP2`, …; sub-requirements `VP1.1`, `VP1.2`, …). IDs are never reused; a retired principle or requirement keeps its number and is marked retired.

*Working topic map (non-binding placeholders until sources are triaged):*

- **Perceptual accuracy & visual encodings** *(position on a common scale, length, angle, area, slope, aspect ratio / banking, direct plotting of differences)*
- **Showing the data & study structure** *(raw points at small n, paired/connected observations, nested/SuperPlot structure, distributions vs. dynamite bars)*
- **Encoding uncertainty & inference** *(error bars, confidence/prediction intervals, distributional uncertainty, avoiding overlap fallacies, alignment with `SP1`)*
- **Scales, axes & transformations** *(zero baselines for length encodings vs. position encodings, log scales, broken axes, dual axes, axis curtailment)*
- **Colour, contrast & print craft on figure paper** *(CVD-safe palettes, perceptually uniform sequential/diverging colormaps, greyscale/print resilience, figure–ground ink hierarchy)*
- **Annotation, direct labelling & multi-panel composition** *(legends vs. direct labels, significance/effect annotations, small multiples, shared scales across panels)*
- **Accessible & non-visual figure equivalents** *(screen-reader structure, sonification/text summaries, high-contrast/print modes)*

*(No `VP*` rules are adopted yet. Add principles here only after triaging sources in [`visualisation-philosophy-sources.md`](visualisation-philosophy-sources.md) with maintainer approval.)*

---

## 4. Where the rules live today

| Topic | Spec |
|---|---|
| Figure typography, strokes, markers, spacing, honest defaults, verification | [`figure-design.md`](figure-design.md) |
| Figure data palettes and colour rules (`V10.1`–`V10.4`) | [`design-language.md` §10](design-language.md#10-figures-and-data-colour) |
| Graph families and `ChartScene` compilation pipeline | [`implementation/graphing-and-layouts.md`](implementation/graphing-and-layouts.md) |
| Statistical defaults, estimands, uncertainty, reporting | [`statistical-philosophy.md`](statistical-philosophy.md) |
| Application chrome, inspectors, workflows, accessibility | [`design-philosophy.md`](design-philosophy.md) and [`interface-design.md`](interface-design.md) |
| Evidence ledger, decision log, own choices, ideas reported | [`visualisation-philosophy-sources.md`](visualisation-philosophy-sources.md) |
| Observed figure defects spotted during philosophy pass | [`visualisation-philosophy-issues.md`](visualisation-philosophy-issues.md) |
