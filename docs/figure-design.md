# CurveBook Figure Design

> **Scope.** This spec governs how **figures** look: everything drawn on figure paper by `curvebook-chart`, on screen and in every export (graph sheets, layout pages, SVG, PDF, PNG, TIFF, JPEG, EMF, and embedded figures in PPTX/DOCX). It does not govern the app chrome around the paper, which is [`design-language.md`](design-language.md). Figure colour rules `V10.1`–`V10.4` stay in [`design-language.md` §10](design-language.md#10-figures-and-data-colour) and apply here unchanged; continuous colour-map behaviour on figure paper is governed by `F4.10`–`F4.13` below. What each graph family can draw, and how the scene compiler works, is in [`implementation/graphing-and-layouts.md`](implementation/graphing-and-layouts.md); this file says how those figures should look and why.

A CurveBook figure should be ready to submit at its printed size without restyling, look the same in every export, and look like it came from the same hand as every other figure in the project, whichever graph family drew it.

## How to read this spec

- **Rule IDs.** Every rule has an ID (`F2.3`). Cite it in reviews, code comments, and pull requests. IDs are never reused; a retired rule keeps its number and says so.
- **Strength.** **MUST**, **SHOULD**, and **MAY** follow RFC 2119 / RFC 8174, as in [`design-language.md`](design-language.md#how-to-read-this-spec).
- **Check.** Each rule ends with how it is checked: a named **gate**, a named **test**, or **review**. A check marked *planned* does not exist yet; its gap is listed in [§10 Known deviations](#10-known-deviations).
- **Final size.** Every size in this file is in points (`pt`) **at the printed size of the figure**: after layout scaling and after the export's own scaling. For vector exports the printed size is the scene size; for raster exports (PNG, TIFF, JPEG) it is `width_px / dpi` by `height_px / dpi` inches, using the smaller of the horizontal and vertical scale factors when aspect ratios differ. A label that is `8 pt` on a `100%` graph placed at `70%` in a layout is `5.6 pt`, and a `360 pt` scene exported `750 px` wide at `300 dpi` prints `180 pt` wide, so its `8.5 pt` labels are `4.25 pt`.
- **Source of truth.** The values in [§2](#2-figure-style) are meant to live in one figure-style type in code. **That type does not exist yet** (`FD1`): today the values are spread across literals in each graph family. Until it lands, the tables below are the target, and the *Today* column records what the code does now. Projects saved before it lands keep their look through a legacy profile (`F2.11`).

---

## 1. Principles

- **F1.1 The figure is the deliverable.** Defaults MUST produce a figure a scientist could submit at its final size: legible text, visible strokes, data shown honestly, nothing decorative (Rougier, Droettboom & Bourne, 2014). Restyling is for taste, not repair. *Check: review against [§9](#9-figure-review-checklist).*
- **F1.2 One scene, every output.** Screen and every export draw the same `ChartScene`. No backend computes ticks, error bars, curves, or text layout of its own ([`graphing-and-layouts.md` §1](implementation/graphing-and-layouts.md#1-scene-graph-compilation-pipeline)). *Check: review.*
- **F1.3 One style system.** Every graph family (XY, column, grouped, survival, histogram, multivariate, every diagnostic plot) MUST take sizes, strokes, markers, and spacing from the same figure style ([§2](#2-figure-style)). A volcano plot and a dose–response curve on one layout page must look like siblings. *Check: planned `design-tokens` scope over `crates/chart` (`FD1`).*
- **F1.4 Data over decoration.** The main comparison is encoded as position on a common scale (`V10.2`), and ink goes to data (`V10.3`). Gridlines, frames, fills, and shading are off or quiet by default ([§5](#5-integrity-ink-and-density)). *Check: review.*
- **F1.5 Honest by default.** A default figure never hides data, invents a result, or misleads with an axis ([§4](#4-honest-defaults)). *Check: per rule.*
- **F1.6 Unify before restyling.** Where graph families disagree today, the target value is the one most families already use. Changes to the overall look go through reference renders ([§8](#8-verification)), not through a single family. *Check: review.*
- **F1.7 Familiar on the surface, consistent underneath.** Graph types, the graph gallery, and the inspector keep the shapes scientists already know from desktop graphing tools. Consistency and polish come from the shared model underneath ([§2](#2-figure-style)), not from new workflows; a change to how users build a graph needs its own reason, stated in the pull request. *Check: review.*

---

## 2. Figure style

**F2.1 One figure style per graph.** Each graph MUST carry one complete figure-style value (type sizes, strokes, markers, spacing) that defaults from a single constant. Graph-family compilers read from it and MUST NOT introduce their own size or stroke literals. A family that needs a role that does not exist adds the role here first. *Check: planned `design-tokens` scope over `crates/chart` (`FD1`).*

**F2.2 Few sizes per figure.** A single graph uses at most **four** distinct base text sizes across its §2.1 roles, not counting the panel badge or inline superscript/subscript/equation script scaling (`tick`, `legend`, and `annotation` share `8.5 pt`, so the six non-badge roles collapse to four sizes: `12`, `10`, `8.5`, `7.5 pt`). *Check: review.*

### 2.1 Type roles

| Role | Used for | Target | Today |
|---|---|---|---|
| `title` | Graph title; automatic sheet-name titles are hidden on figure paper by default on new graphs while sheet names stay in the workspace/navigator and explicit user titles are shown (saved graphs keep existing title visibility under `F2.11`) | `12` | `12` (fit-summary typography only) |
| `axis_title` | Axis titles, colour-bar title | `10` | `10` |
| `tick` | Tick labels, category labels | `8.5` | `8.0`–`8.5` by family |
| `legend` | Legend entries | `8.5` | `8.5` |
| `annotation` | Significance brackets, compact letters, model equations, fit-summary card, AUC badge, threshold labels | `8.5` | `8.0`–`10.0` (compact letters `9.5`, equations `10`, fit card `8`) |
| `dense` | Heatmap cell values, number-at-risk rows, point labels, embedded tables | `7.5` | `7.0`–`8.0` |
| `badge` | Panel letters on layout pages | `12`, bold | per layout code |

- **F2.3 Text floors.** At final size, figure text SHOULD be at least `6 pt` and MUST be at least `5 pt`. Preflight MUST judge sizes at the resolved export size: the scene scale times any layout scale times the export scale (for PNG, TIFF, and JPEG, `min((width_px / dpi × 72) / scene_width_pt, (height_px / dpi × 72) / scene_height_pt)`). *Check: `preflight_check_scene` (`5 pt`; includes layout scaling but not yet the raster export scale, `FD12`); `6 pt` by review.*

### 2.2 Stroke roles

| Role | Used for | Target | Today |
|---|---|---|---|
| `axis` | Spines, tick marks | `1.0`; ticks `4.0` long | `1.0`; `4.0` |
| `error_bar` | Error bars and caps | `1.0`; caps `4.0` wide | `1.0`; `4.0` |
| `data_line` | Connecting lines, survival steps, before–after lines, bar and box outlines | `1.0` | `1.0`–`1.5` by family |
| `fit_curve` | Fitted curves, distribution overlays | `1.5` | varies by family |
| `reference` | Identity lines, thresholds, zero lines, cut heights, quartile rules | `0.75`, dashed | `0.4`–`0.9` by family |
| `grid` | Gridlines, when on | `0.5`, dotted, `20%–25%` black on white paper (within `15%–45%`, Heer & Bostock, 2010) | `0.5`, dotted, light grey (only on additional ticks; graphs have no general gridlines) |
| `arrow` | Arrow annotations, PCA loading vectors | `1.0`; filled head `5.5 × 4.5` stem widths (length × width), at least `3 pt` long and at most `60%` of the arrow | annotation `1.25` with a fixed `7 × 6 pt` head; PCA `1.35` with a fixed `6.5 × 5.6 pt` head |
| `leader` | Lines from a label to its point | `0.5`, no head | `0.65` (volcano labels) |

- **F2.4 Stroke floor.** No stroke on figure paper is thinner than `0.25 pt` at final size, judged at the resolved export size as in `F2.3`. *Check: `preflight_check_scene` (existing; export scale `FD12`).*
- **F2.12 One arrow.** Every arrow in a figure is drawn by one shared routine from the `arrow` role: a filled triangular head sized from the stem width, so a thinner arrow gets a smaller head, and a stem that stops at the head's base so the tip stays sharp. Open (`V`-shaped) and swept-wing heads are not offered, because the white space they trap draws the eye (Wong, 2011a). *Check: planned chart test (`FD21`): one routine; head size scales with stem width; no stem ink past the tip.*

### 2.3 Markers and spacing

- **F2.5 Markers.** Default marker diameter `5 pt` with a `1.0 pt` outline; series cycle shapes in the order circle, square, triangle up, triangle down, diamond, hexagon. Filled marker shapes at the same `size_pt` SHOULD match in visual area (scaled relative to the circle of area `πr²`, not inscribed in the same bounding box) so no shape biases a series by appearing heavier, and high-salience shapes such as five-pointed stars MUST NOT appear in any default cycle (Krzywinski & Wong, 2013). Saved graphs keep today's inscribed polygon sizing under `F2.11` until updated. *Check: `MarkerStyle::default` and `default_marker_shape` (existing); equal-area marker geometry and removing `Star` from multivariate `GROUP_SHAPES` planned (`FD20`); review.*
- **F2.6 Spacing scale.** Gaps and padding inside a figure (legend padding, swatch gaps, card insets, label offsets, bracket steps) come from one scale: `2`, `4`, `6`, `8`, `12 pt`. *Check: planned (`FD1`). Today these are ad hoc values between `2` and `13 pt`.*

### 2.4 Shared structure and output

These rules follow the layered grammar of graphics (Wilkinson, 2005; Wickham, 2010): defaults inherit through layers, and guides are the inverse of the scales that map data.

- **F2.7 Defaults cascade.** Style resolves in one order: built-in default, then project, then graph, then series, then single element. A user overrides only what they care about, and any override can be reset to the value it inherits. *Check: planned (`FD1`).*
- **F2.8 Guides come from scales.** Axes, tick marks and labels, legends, and colour bars are drawn by shared code from the scale that maps the data. A graph family supplies legend entries and scale settings; it does not draw its own legend, colour bar, or tick labels. *Check: planned (`FD8`).*
- **F2.9 One position adjustment system.** Side-by-side, stacked, and jittered or beeswarm placement share one implementation and one set of spacing values across column, grouped, contingency, histogram, and multivariate graphs. In grouped and clustered bars, the gap between clusters MUST be at least **2×** the gap between bars inside a cluster so the eye groups bars by cluster rather than across clusters (Wong, 2010c; today `Interleaved` is `≥ 6×` and `Separated` is `4.2×`). *Check: planned (`FD9`).*
- **F2.10 Crisp raster output.** In raster file exports (PNG, TIFF, JPEG) and the CPU rasterizer (`curvebook-render`), straight horizontal and vertical strokes (axis lines, tick marks, bar and box edges) snap both edges to the device pixel grid, so each becomes a whole number of pixels wide, centred on its nominal position. Snapping rounds the width to the nearest whole pixel, so it changes by at most half a pixel (`0.12 pt` at `300 dpi`), except that a stroke thinner than one pixel becomes one pixel (note: at low `72 dpi` export a `0.5 pt` gridline rounds up to `1 px`; publication rasters are `≥ 300 dpi` where `0.5 pt` is `2 px`). For filled-and-stroked bars or boxes, fill edges align to the snapped stroke centre so adjacent bars never show 1-pixel gaps or double-width seams. Physical width is the nominal width for every other rule, including preflight. Curves, markers, and text stay anti-aliased, and vector exports (SVG, PDF, EMF) are never snapped. *Check: planned raster tests (`FD10`) for an integer width (a `1 pt` axis at `72 dpi`, `1 px`) and a fractional width (a `1 pt` axis at `300 dpi`, nominally `4.17 px`, drawn `4 px`): both cover whole pixels with no partially covered edge pixels, and a diagonal line stays anti-aliased.*

### 2.5 Saved projects

- **F2.11 Saved figures keep their look.** Opening a project saved before the figure style existed MUST NOT change how its figures look.
  - **Scene equivalence vs raster crispness.** Legacy equivalence means identical `ChartScene` geometry (positions and sizes within `1e-9 pt`). `F2.10` raster pixel snapping applies to all raster outputs — including legacy graphs — as a crispness improvement.
  - **Legacy profile and migration.** The `11 -> 12` migration simply stamps `LegacyV1` on each existing graph: the values each graph family uses today (for example, tick labels at `8.0 pt` in survival graphs and `8.5 pt` in XY graphs), captured from the code family by family before the literals are removed and frozen under a profile version. Migration does not rewrite stored per-element values. New graphs use the `unified` profile from §2.1–§2.3. A legacy graph changes only when the user runs **Update to current figure style**, an undoable engine command supporting both single-graph and whole-project scope.
  - **Stored values win on update.** Stored-value override promotion is deferred from `11 -> 12` migration to **Update to current figure style**. When that command updates a `LegacyV1` graph, values the file already stores per element (bracket, compact-letter, and equation font sizes, error-bar stroke and cap width, embedded-table font) are promoted to explicit overrides at their level of the cascade (`F2.7`) only when they differ from the `LegacyV1` value for that family. A stored value equal to the legacy value is treated as inherited, so updating the profile moves it (because pre-migration files have no separate override flag, a value the user explicitly set to the legacy default cannot be distinguished from an untouched default and will also move if the user runs **Update to current figure style**).
  - **Behaviour too.** A legacy graph also keeps today's drawing behaviour where a rule in this file changes it (for example automatic on-figure title visibility under §2.1, marker sizing under `F2.5`, excluded points under `F4.3`, line gaps under `F4.9`, diverging centring under `F4.13`, heatmap leaf order under `F4.14`, bubble sizes under `F5.1`, and layout panel letters or grid labels under `F6.5`–`F6.6`) until the user updates the profile.

  *Check: planned scene-equivalence test (`FD1`): representative graphs from every family and a layout page, saved by the release before the change, compile to the same `ChartScene` (positions and sizes within `1e-9 pt`) before migration, after migration, and after save and reopen.*

---

## 3. Typography

- **F3.1 One face.** All text on one figure uses one sans-serif family in regular weight, with bold only for panel badges. Glyph metrics come from `curvebook-text` so screen and export lay text out identically (`F1.2`). *Check: review.*
- **F3.2 Axis titles name a quantity and its unit.** Default and suggested axis titles read `Quantity (unit)` in sentence case, for example `Concentration (µM)`. Quantity symbols are italic and units upright (ISO 80000-1, ISO 80000-2). *Check: review.*
- **F3.3 Consistent tick labels.** All tick labels on one axis use the same number format and the same number of decimals; negative values use the true minus (`V10.4`). *Check: chart suite tick tests; review.*
- **F3.4 Horizontal by default.** Text is horizontal except the Y-axis title (rotated `90°`) and category labels that would otherwise collide (`45°` or `90°`, chosen automatically). *Check: review.*
- **F3.5 Nice ticks.** Linear tick steps are 1, 2, or 5 × 10ⁿ, autoranged axes end on a tick, and colliding tick labels are thinned rather than overlapped. *Check: chart suite tick tests (`nice_linear_step`, `crates/chart/src/scales/ticks.rs`).*
- **F3.6 Contrast on coloured fills.** Text drawn on a coloured fill (such as heatmap cell values or on-bar and on-slice labels) MUST pick the higher-contrast ink (black or white) against that fill. *Check: `heatmap_grid.rs` (`contrast_ratio` check, existing); review.*
- **F3.7 Data-point labels.** Point labels use the shared label placer (`scales::label_layout::place_repelled_labels`): try a fixed offset in priority order, move a label only to resolve overlaps, draw a leader line once displaced beyond `6 pt`, and keep each label tied to its point rather than aligning labels into a separate column. *Check: `label_layout.rs` tests (existing for volcano); routing multivariate scatter/bubble point labels through it is tracked under `FD9`.*

---

## 4. Honest defaults

- **F4.1 Show the data.** Default column and grouped graphs overlay the individual replicates on the summary (today: bar with deterministic beeswarm), because a summary alone can hide very different distributions (Weissgerber et al., 2015). *Check: review of `default_gdo_for_archetype` in `crates/doc/src/graph.rs`.*
- **F4.2 Stable placement.** Jitter and beeswarm placement are deterministic: the same data draws the same figure every time. *Check: chart suite tests.*
- **F4.3 No silent loss.** Points that cannot be drawn (non-positive values on a log axis, values outside a broken axis) MUST raise a `ChartWarning`. Points the user excluded from analysis SHOULD stay visible as distinct marks (open, grey) that stay out of summaries, error bars, and fits, unless the user hides them; ROUT fit outliers keep their own marker. *Check: chart suite tests for warnings (existing); excluded-point display planned (`FD13`).*
- **F4.4 Bars start at their baseline.** A bar's length encodes its value, so the value axis of a bar graph includes the bar baseline. A broken axis always shows its break mark. *Check: review.*
- **F4.5 Error bars and whiskers say what they are.** Whether error bars show SD, SEM, or a confidence interval, and what box-plot whiskers span (for example Tukey `1.5 × IQR`, min–max, or percentiles), MUST be recoverable from the figure's legend or the methods report, because the reading differs (Cumming, Fidler & Vaux, 2007; Streit & Gehlenborg, 2014). *Check: review.*
- **F4.6 Generated labels come from results.** Labels CurveBook generates (significance stars and *p* or *q* values on brackets, compact letters, and model-equation callouts) show values from a live result sheet and update when the data changes. A user MAY type a custom bracket label (`BracketLabelMode::Custom`): it is kept as typed, and only the live `{{result:…}}` hooks inside it update. Because custom text can state a result the analysis did not produce, the app MUST show that a label is custom: the inspector marks it as typed text, and the methods report and export preflight list it. *Check: existing bracket and equation tests, including custom labels kept as typed; marking custom labels planned (`FD14`).*
- **F4.7 Not by colour alone.** Series stay distinguishable in grayscale and under colour-vision deficiency: markers differ by shape (`F2.5`), and lines SHOULD differ by dash when more than one line series shares a graph in the Monochrome Print palette (Wong, 2010a). *Check: palette CVD tests (`V10.1`); review.*
- **F4.8 Connect only ordered or paired points.** Connecting lines join points only when the axis is ordered (numeric, time, or ordinal) or the observations are paired (`BeforeAfterLines` on repeated measures), because a line implies continuity or a trajectory (Wong, 2010c). Default column and grouped graphs MUST NOT connect summaries across unordered categories. *Check: `default_gdo_for_archetype` in `crates/doc/src/graph.rs` and `column_grouped/items.rs`; review.*
- **F4.9 Break connecting lines at gaps.** A connecting line MUST break at a missing, excluded, or hidden value rather than bridging across it, so a gap is never read as an observation. Replicate trajectories already break at missing cells; summary-mean connecting lines and hidden rows MUST do the same (`FD17`), while saved graphs keep today's bridging under `F2.11` until updated. *Check: chart suite tests for replicate trajectories (existing) and planned summary-mean gap and hidden-row tests (`FD17`).*
- **F4.10 Colour maps put weight where the data does.** Readers take whatever stands out as what matters, and a display that makes the wrong variable stand out leads them to wrong answers (Hegarty, Canham & Fabrikant, 2010; Wong, 2011b). In a continuous colour map, visual weight comes mostly from lightness, so:
  - **Sequential maps:** OKLab lightness MUST increase at every step from the low end to the high end.
  - **Diverging maps:** stops at mirrored positions SHOULD match in OKLab lightness to within `0.05`, so neither direction looks stronger than the other. A built-in diverging map that does not MUST be labelled as unbalanced wherever it is offered.
  - **Custom ramps** are the user's choice and are not checked.

  *Check: test `viridis_cividis_and_plasma_increase_monotonically_in_perceptual_lightness` (`crates/palette`) checks Viridis, Cividis, Plasma, and Grayscale step by step; the other sequential maps are checked only at their ends, and the diverging check is planned (`FD18`).*
- **F4.11 Light centres on white paper.** A diverging map for a figure on white paper SHOULD have a light centre, so values near the reference (zero, a fold change of 1) recede and both extremes stand out. A dark-centre map does the opposite: the reference value becomes the most visible colour and both extremes fade toward the paper. Dark-centre maps stay available for dark backgrounds, MUST be labelled as dark-centre wherever they are offered, and are never a default. *Check: review; picker labelling planned (`FD18`).*
- **F4.12 Colour-mapped marks keep an outline.** Point and bubble marks filled from a continuous colour map MUST keep a dark outline, because the light end of every built-in sequential map has only about `1.1–1.4 : 1` contrast against white paper. *Check: review (today multivariate scatter and bubble marks draw a `0.75 pt` near-black outline).*
- **F4.13 Diverging maps centre on a reference value.** A diverging colour map MUST place its neutral midpoint (`0.5`) at a meaningful reference value (`center`, defaulting to `0`) with a single symmetric half-width (`center ± half_width`, where `half_width = max(|min − center|, |max − center|)`), so equal steps above and below the reference receive equal perceptual weight (`F4.10`; Gehlenborg & Wong, 2012b).
  - **Colour bar.** A diverging colour bar MUST label the centre value in addition to both ends, so the reader sees where neutral sits.
  - **One-sided data.** Data that touch the centre without crossing it (`all values ≥ center` or `all values ≤ center`, for example `[0, 10]` with `center = 0`) count as one-sided and raise an `F5.10` advisory warning suggesting a sequential map.
  - **Zero half-width.** When every value equals the centre (`min == max == center`), map every point to the neutral midpoint (`0.5`) with a fallback display span (`center ± 1`) rather than dividing by zero.
  - **Saved projects.** Saved graphs with `center: None` keep today's `[min, max]` mapping under `F2.11` until updated.

  *Check: planned chart tests (`FD19`): `[-2, 10]` with `center = 0` maps `0` to `0.5` over `[-10, 10]`, the colour bar labels `-10`, `0`, and `10`, `[0, 10]` raises the one-sided advisory, `min == max == center` maps to `0.5` without `NaN`, and `center: None` preserves legacy mapping.*
- **F4.14 Neighbouring rows are neighbours in the tree.** A cluster tree fixes which rows join, not the order of each join's two branches. Each of its `n − 1` joins can be flipped, so one tree allows `2^(n−1)` row orders, and an arbitrary one can put distantly related rows side by side (Gehlenborg & Wong, 2012a).
  - **Leaf order.** A clustered heatmap and its dendrograms MUST share one leaf order, chosen by optimal leaf ordering: the branch flips that minimise the summed distance between adjacent leaves (Bar-Joseph, Gifford & Jaakkola, 2001). Ties break the same way every time (`F4.2`).
  - **Cluster gaps.** When the clustering has a cut height, the heatmap SHOULD separate the resulting clusters with a `4 pt` gap (or `2 pt` when cells are narrower than `4 pt`, staying on the `F2.6` spacing scale). Gaps move cells; they never change a value or its colour.
  - **Saved projects** keep their current leaf order until updated (`F2.11`).

  *Check: planned (`FD22`): a stats-suite oracle against SciPy's `optimal_leaf_ordering` on committed cases, with edge cases (`0`, `1`, and `2` leaves, tied distances, non-finite distances); a chart test that heatmap rows and the dendrogram share one order; a chart test for gaps at a cut height.*

---

## 5. Integrity, ink, and density

These rules adapt Edward Tufte's principles of graphical integrity, data-ink, and data density (Tufte, 1990, 2001, 2006) to CurveBook's defaults. Tufte's guidance is expert judgement more than experiment, so two limits apply. Where a rule depends on how accurately people read a graph, it rests on graphical-perception studies (Cleveland & McGill, 1984; `V10.2`). And ink is removed *within reason*, because minimal charts have not tested better. The two studies measured different things: in a preference study, participants preferred less minimal bar charts (Inbar, Tractinsky & Meyer, 2007), and embellished charts were interpreted about as accurately as plain ones and were recalled better after a delay (Bateman et al., 2010).

| Tufte principle | Where CurveBook applies it |
|---|---|
| Graphical integrity, lie factor | F4.4, F5.1, F5.2 |
| "Compared to what?" | F5.4 |
| Small multiples | F5.3, [§6](#6-layout-pages) |
| Data-ink, chartjunk | `V10.3`, F5.5–F5.7 |
| Layering and separation | F5.6, [§2.2](#22-stroke-roles) |
| Micro and macro readings | F4.1 (data with summary) |
| Shrink principle | F2.3, `FD3` |
| Integrate words and graphics | F3.2, F5.8 |
| Tables for small data sets | F5.9 |
| Range frame | `OffsetRangeTufte` frame preset (offered, not the default) |
| Dot-dash plots, sparklines | Not offered |
| Avoid pie charts | Donut stays the parts-of-whole default (`F1.7`, Spence & Lewandowsky, 1991) with the dismissible `F5.10` advisory note ([§11](#11-recorded-decisions)) |

### 5.1 Integrity

- **F5.1 Lie factor near 1.** When a mark shows a value by its length, area, or angle, its size is proportional to the value: bar lengths run from the baseline (F4.4), slice angles scale with the share, and bubble *areas* (not radii) scale with the value. Bubbles and their size guide use one mapping function, which defines every case:
  - **Positive values:** area proportional to the value; the largest magnitude gets the maximum size.
  - **Negative values:** area proportional to the magnitude, drawn as open markers where positive values are filled; the size guide shows both.
  - **Zero:** a small zero mark (a dot), not a bubble. When every value is zero, every point gets the zero mark.
  - **Missing or excluded size values:** a distinct no-size marker and a `ChartWarning` with the count, never a stand-in value.
  - **Minimum size:** values whose proportional area is below the smallest visible bubble are drawn at that size, and the size guide states the threshold.

  *Check: review; planned chart tests for each case (`FD5`).*
- **F5.2 No more dimensions than the data.** Depth, perspective, and shading that encode no variable are not offered (`V10.3`). *Check: review.*
- **F5.3 Same design, same scales.** Panels that repeat one graph design SHOULD share axis ranges as well as plot-area size, so the eye compares data rather than scales.
  - **What can link.** X and Y continuous axes link separately, into named link groups. Axes in one group MUST use the same scale transform (linear, log, logit, and so on) and the same segment structure (no breaks, or identical breaks); linking a mismatched axis fails with a typed error. CurveBook does not check units, so a user links axes only when they show the same quantity in the same unit. Category axes do not link.
  - **When groups form.** Graphs created together with `one_per_data_set` start in one group per axis, because they repeat one design. Other graphs join only when the user links them.
  - **Limits.** Autorange covers the union of every member's data, error bars, and fitted curves. A manual limit set on any member applies to the whole group. A panel can leave the group and keep its own range.
  - **Updates and lifecycle.** Group ranges recompute whenever any member's data or exclusions change: a new observation that extends one panel's range extends every panel in the group, and removing it shrinks them all. Changing a member's scale transform or axis breaks while linked either propagates to the group when explicitly requested or fails with a typed error until the panel leaves the group (it never silently desynchronises). Deleting a member removes it from the group and recomputes the remaining members; duplicating a linked graph creates an unlinked copy unless the user opts to join the group.

  *Check: planned engine and chart tests (`FD6`): linking refuses mismatched transforms and breaks, a new observation in one panel extends every member, a manual limit propagates, and a panel that left the group is unaffected.*
- **F5.4 Show what to compare against.** Reference values a reader needs to judge an effect SHOULD be drawn by default. The identity line on actual-vs-predicted and ROC plots and the zero line on residual and estimation plots already do this.
  - **Differences.** When the point of a figure is the gap between two curves, the difference SHOULD be plotted on its own axis, with a zero line. Readers judge the shortest distance between two curves, not the vertical gap, so a constant gap looks narrower where the curves are steep (Cleveland, 1994; Wong, 2010b). Residual plots and the Bland–Altman plot already show the difference this way.

  *Check: review.*

### 5.2 Data-ink

- **F5.5 Quiet defaults.** A new graph has open L axes (no top or right spine), no gridlines, a legend without a border, and no fill behind the plot area other than the paper. Each can be turned on; none is on by default. Enclosure is the strongest grouping cue (Wong, 2010c), so boxes stay off by default and are reserved for highlighting a specific region (such as a shaded reference band or callout) rather than framing every group. *Check: `FramePreset` and `LegendSpec` defaults in `crates/doc`; review.*
- **F5.6 Secondary elements stay behind.** Gridlines, reference lines, and confidence bands are drawn beneath data marks, with thinner strokes than data (§2.2), in a neutral grey or a translucent fill. *Check: review.*
- **F5.7 Erase only what carries nothing.** Ink that carries data or helps reading stays: tick labels, axis titles and units, error bars, and individual points. Tufte's minimal redesigns (gapped bars, thinned box plots) MAY be offered as options but MUST NOT be defaults. *Check: review.*

### 5.3 Labels and density

- **F5.8 Label directly where it fits.** When a graph has two to four line or curve series, the series SHOULD be labelled at their line ends instead of through a legend: nudge colliding labels apart vertically before falling back to the legend if they still cannot fit without colliding or clipping, and keep placed direct labels movable on the canvas like other annotations. *Check: planned (`FD7`).*
- **F5.9 Small data may be a table.** For a handful of numbers (roughly 20 or fewer), a table shows values more precisely than a graph (Tufte, 2001). CurveBook does not force this, but a layout MAY place a live results table next to or instead of a graph (`LayoutItem::LiveTable`). *Check: review.*
- **F5.12 Arrowheads mean direction.** An arrowhead tells the reader that something moves, changes, or causes something; people describe diagrams with arrows in terms of what happens, and diagrams without them in terms of how they are built (Heiser & Tversky, 2006). Arrowheads are used only for direction, sequence, or vectors (PCA loadings, user arrows). Lines that tie a label to its point use the `leader` role: a plain line, or a small dot at the point end, never an arrowhead. *Check: review (volcano leaders meet this today).*

### 5.4 Advice, not enforcement

- **F5.10 Warn, don't block.** CurveBook flags likely design mistakes as advisory `ChartWarning`s with a suggested fix and never changes the graph by itself. Advisory warnings look different from error warnings and can be dismissed per graph:
  - **Too many colour-coded categories:** more than `8`, or more than the active palette's distinct colour count before colours wrap (Wong, 2010a) — suggest separate panels or redundant shape/dash encoding.
  - **Conjunctive encoding:** three or more simultaneous non-positional encodings (for example colour, size, and shape) in one panel (Wong, 2010d) — suggest separate panels.
  - **Heavy overplotting:** suggest open circles, transparency, or smaller markers (Krzywinski & Wong, 2013).
  - **Alphabetical category order** on a summary graph — offer to order by mean or median.
  - **Angle encodings** such as pie and donut graphs (donut remains the default for parts-of-whole tables per `F1.7` and Spence & Lewandowsky, 1991) — note that bars compare categories with each other more accurately.
  - **One-sided diverging colour map** (`F4.13`) — suggest a sequential map.

  *Check: planned (`FD11`).*
- **F5.11 Say which transform applies.** A log or other nonlinear axis transforms the axis, not the data: fits run on the data values, and fitted curves are sampled in axis space so they stay smooth ([`graphing-and-layouts.md` §3.1](implementation/graphing-and-layouts.md#31-scale-transforms-axisscale)). Methods text and axis labels must not suggest the data were transformed when only the axis was. *Check: review.*

---

## 6. Layout pages

- **F6.1 Panels share a style.** Panels on one layout page SHOULD share one figure style, so their text and strokes match at final size. **Apply graph style** (`graph.applyStyleFrom` and its dialog) copies the figure style in groups the user picks independently, and a full copy picks all four. Every field of the figure style MUST belong to exactly one group:

  | Group | Fields |
  |---|---|
  | Colour | Palette, paper fill |
  | Frame and axes | Canvas size, frame preset, `axis` and `grid` strokes, tick direction and tick-label visibility, break ornaments, `title`, `axis_title`, and `tick` type roles |
  | Error bars and legend | `error_bar` stroke and caps, legend visibility and border, `legend` type role |
  | Marks and annotations (new) | Marker size, outline, and shape cycle; `data_line`, `fit_curve`, `reference`, `arrow`, and `leader` strokes; `annotation` and `dense` type roles; spacing scale |

  - **Parameters.** The first three groups keep today's parameters (`clone_palette`, `clone_frame_and_axes`, `clone_error_bars_and_legend`); the fourth adds one, and older selective calls omitting the 4th group do not copy it.
  - **Inheritance.** Within a copied group, the target takes the donor's graph-level setting as stored: where the donor inherits a value, the target inherits too, and where the donor overrides, the target gets the same override. When donor and target have different effective inherited defaults — whether from different style profiles (`F2.11`) or across different graph families within `LegacyV1` (for example, survival `8.0 pt` vs XY `8.5 pt` ticks) — copied fields are written to the target as explicit overrides, so the target matches the donor without changing its profile.
  - **Target overrides.** Copying never changes the target's series- and element-level overrides. The command reports how many it kept, so the dialog can offer to reset them.

  *Check: planned engine tests (`FD2`) for each group alone and for a full copy: copied fields match the donor, other fields are unchanged, inheritance carries over, differing effective inherited defaults (across profiles or across `LegacyV1` families) copy as explicit overrides, older selective calls omitting the 4th group leave it untouched, and target overrides are kept and counted.*
- **F6.2 Size at final size.** New graphs default to single-column width (`252 × 180 pt`, `89 × 63.5 mm`) so `100%` is final print size (`FD3`); saved projects keep their stored `360 × 260 pt` size under `F2.11`. Layout scaling scales panels uniformly (text and strokes scale with the panel, staying near `100%` at single- and two-column journal widths), and preflight reports effective sizes after layout scaling (`F2.3`). *Check: `preflight_check_scene` on compiled layout pages (existing); default canvas size is `FD3`.*
- **F6.3 Aligned panels.** Adjacent panels align their plot areas, not their outer boxes, and panel badges sit at the same offset from each panel's top-left corner. Grid layouts use uniform page margins and gutters from the spacing scale (`F2.6`), and SHOULD allow separate row and column gutters so related panels sit closer together than unrelated sections (Wong, 2010c; planned alongside layout-grid work in [`R24.2`](ROADMAP.md#r242-sheet-freezing-figure-layouts-printing--lab-preferences-post-beta)). *Check: layout alignment tests (`layout.equalizeScaling`, baseline alignment); review.*
- **F6.4 Consistent visual vocabulary.** Panels on one layout page SHOULD keep the same colour and marker for the same group or series label regardless of column order, so a reader learns the encoding once and reuses it across the page (Wong, 2010b, 2010c).
  - **Scope and resolution.** A layout page resolves a `label → (colour, marker)` map in panel-reading order and applies it as a style layer at layout compilation time without mutating any underlying `GraphSpec`. Placing a graph on a second layout never changes the first layout or the standalone graph sheet, and saved projects keep their look (`F2.11`).
  - **Matching and renames.** Series match by their resolved, trimmed label (`legend_label` if set, else the data-set column title; case-sensitive so gene or chemical symbols do not collide). Renaming a column or label re-binds that series on the next compile without mutating other panels.
  - **Overrides.** Explicit per-series colour or marker overrides win over the layout map (`F2.7`) and can be reset to inherit (`F6.1`).
  - **One categorical meaning per cue.** The same categorical colour/marker encoding SHOULD NOT carry two different variables on one layout page (mixed-family pages MAY still pair a categorical panel with a continuous heatmap or volcano plot).

  *Check: planned layout and chart tests (`FD15`): the same group label in different column positions across two panels compiles with identical colour and marker, an explicit per-series override wins, renaming re-binds cleanly, and a second layout does not mutate the first.*
- **F6.5 Panel letters follow reading order.** Automatic panel letters on a layout page MUST follow reading order — rows top to bottom, left to right within a row — rather than the order panels were added. Panels whose vertical spans overlap (or whose top edges sit within a small row-band tolerance) belong to the same row, so a sub-point drag offset does not flip adjacent letters; exact ties break by stored order. Manual `badge_override` values are kept as set, and saved layouts keep stored-order automatic letters under `F2.11` until updated. *Check: planned layout tests (`FD16`): moving the third panel to the top-left labels the page `A, B, C` in reading order, a `0.5 pt` vertical offset between side-by-side panels does not swap `A` and `B`, and a manual `badge_override` wins.*
- **F6.6 Label a grid once.** When panels on a layout page form a grid of rows and columns that repeat one design, each label that is the same across the grid SHOULD appear once, at the grid's edge (Krzywinski & Savig, 2013).
  - **Axes.** An axis linked to its neighbour's (`F5.3`) drops its title and tick labels on inner panels. The Y axis keeps them only in the leftmost column, the X axis only in the bottom row. Tick marks stay on every panel. One axis title is centred on each row or column of panels, not repeated on every panel.
  - **Rows and columns.** The user can name each row and column once at the grid's edge, for example the cell type and the drug. These names are text on the layout page; CurveBook does not infer them from the data.
  - **Plot areas.** Dropping labels never changes a plot area's size or alignment (`F6.3`). The space freed goes to the gap between panels.
  - **Defaults.** On by default for a new grid whose axes are linked. A panel can opt out and keep its own labels. Panels whose axes are not linked keep all their labels, because their ranges can differ. Saved projects keep their labels (`F2.11`).

  *Check: planned (`FD23`): layout tests that inner panels drop their repeated labels only on linked axes, that plot areas keep their size and alignment, that a panel can opt out, and that saved pages are unchanged.*

---

## 7. Adding a graph family or diagnostic plot

Before a new family or plot kind lands:

1. Pick the encoding from `V10.2` (position on a common scale first) and say in the pull request why if it uses length without a baseline, angle, area, or colour saturation.
2. Take every size, stroke, marker, and gap from the figure style (`F2.1`), and draw legends, colour bars, ticks, mark placement, point labels, and arrows through the shared code (`F2.8`, `F2.9`, `F2.12`, `F3.7`). Add a missing role to [§2](#2-figure-style) in the same pull request rather than writing a literal.
3. Meet the honest-default and integrity rules in [§4](#4-honest-defaults) and [§5](#5-integrity-ink-and-density), including warnings for points that cannot be drawn and marks proportional to their values.
4. Add a gallery thumbnail and a reference render ([§8](#8-verification)).
5. Run the [§9](#9-figure-review-checklist) checklist at final size, in colour and in Monochrome Print.

---

## 8. Verification

| Check | What it verifies | Rules |
|---|---|---|
| `preflight_check_scene` (graph export, layout export, export dialogs, bottom banner) | No text below `5 pt` and no stroke below `0.25 pt` at final size, after layout scaling; raster export scale *planned* (`FD12`) | F2.3, F2.4, F6.2 |
| Saved-project scene equivalence (*planned*, `FD1`) | Graphs from every family and a layout page saved by the previous release compile to the same scene before migration, after migration, and after save and reopen | F2.11 |
| Palette tests (`crates/palette`) | Colour-vision-safe defaults, CVD simulation, and colour-map lightness; full sequential and diverging lightness checks *planned* (`FD18`) | F4.7, F4.10, `V10.1` |
| Chart & layout suite (`crates/chart/tests/chart_suite/`) | Deterministic placement, warnings, ticks, brackets, equations, and label layout (existing); equal-area markers, shared arrows, excluded points, gap breaks, diverging centring, bubble mapping, visual vocabulary, panel order, and grid edge labels *planned* (`FD5`, `FD13`, `FD14`, `FD15`, `FD16`, `FD17`, `FD19`, `FD20`, `FD21`, `FD23`) | F2.5, F2.12, F3.3, F3.5, F3.7, F4.2, F4.3, F4.6, F4.9, F4.13, F4.14, F5.1, F6.4–F6.6 |
| Render, engine & stats suites (*planned*, `FD2`, `FD6`, `FD10`, `FD22`) | Raster stroke pixel snapping (`crates/render`), 4-group style copy and axis link groups (`crates/engine`), and SciPy `optimal_leaf_ordering` oracle (`crates/stats`) | F2.10, F4.14, F5.3, F6.1 |
| `cargo xtask design-tokens` over `crates/chart` (*planned*, `FD1`) | No raw size, stroke, or gap literals in graph-family modules, under a tracked ceiling that only goes down | F1.3, F2.1, F2.6 |
| Figure reference renders (*planned*, `FD4`) | One canonical figure per graph family at single-column width, regenerated by a command and compared during review. **Not a pass/fail gate.** | F1.1, F1.6, §8 |

---

## 9. Figure review checklist

Look at the changed figures at final size (single-column width, `85–89 mm`), in the default palette and in Monochrome Print:

- [ ] Nothing in the figure would need fixing before submission, and building it followed familiar desktop graphing steps (F1.1, F1.7).
- [ ] Reopening a project saved by the previous release leaves its figures unchanged (F2.11).
- [ ] Text and strokes match a figure from another graph family on the same page, with at most four base text sizes and nothing below `6 pt` (F1.3, F2.2, F2.3, F6.1).
- [ ] Axis titles read `Quantity (unit)`; tick labels share a format on nice steps; straight lines are sharp in a `300 dpi` PNG (F2.10, F3.2, F3.3, F3.5).
- [ ] Individual data points are visible (or there is a stated reason they are not), and error bars or box-plot whiskers state what they represent (F4.1, F4.5).
- [ ] Series can be told apart in grayscale (F4.7).
- [ ] Colour-mapped figures put visual weight on the values that matter, centre diverging maps on their reference value, and keep points visible at the light end (F4.10–F4.13).
- [ ] Clustered heatmaps keep tree neighbours adjacent and separate cut clusters (F4.14).
- [ ] No decorative fills, 3-D effects, or heavy gridlines (`V10.3`); gridlines and reference lines sit behind the data (F5.6).
- [ ] Arrowheads appear only for direction; label leaders are plain lines, and every arrow shares the same proportions (F2.12, F5.12).
- [ ] Areas and angles are proportional to their values, and curve differences have their own panel when the gap is the point (F5.1, F5.4).
- [ ] Repeated panels share axis ranges, keep the same colour and marker per group name, follow reading order for panel letters, and label shared grid axes, rows, and columns once at the edge (F5.3, F6.4–F6.6).

---

## 10. Known deviations

Binding rules the code does not yet meet. Close a row by fixing the code (or changing the rule) and deleting the row in the same pull request.

| ID | Rule(s) | Gap | Closed by |
|---|---|---|---|
| `FD1` | F1.3, F2.1, F2.6, F2.11 | There is no figure-style type. `FigureTypography` (`crates/chart/src/fit_summary.rs`) holds the type sizes but only the fit-summary card reads it; every other family writes its own font, stroke, and gap literals in `crates/chart/src`, and `GraphSpec` stores no typography. | [`R24.4`](ROADMAP.md#r244-shared-figure-style-legacy-migration--style-copy) |
| `FD2` | F6.1 | `GraphSpec::apply_style_from_selective` copies palette and paper fill, canvas size, frame, axis strokes and ticks, error-bar strokes, and legend visibility in three groups, but no type sizes, marker settings, or line strokes, and there is no marks-and-annotations group. | [`R24.4`](ROADMAP.md#r244-shared-figure-style-legacy-migration--style-copy) |
| `FD3` | F6.2 | The default canvas is `360 × 260 pt` (`127 mm` wide) instead of the single-column `252 × 180 pt` target. Placed at a single-column width (`85–89 mm`) it scales to about `68%`, which brings `7.5 pt` dense labels to about `5.1 pt` and `8.5 pt` tick labels to about `5.8 pt`, below the `6 pt` target. | [`R24.4`](ROADMAP.md#r244-shared-figure-style-legacy-migration--style-copy) |
| `FD4` | §8 | No figure reference renders exist; review compares figures by eye. | [`R24.4`](ROADMAP.md#r244-shared-figure-style-legacy-migration--style-copy) |
| `FD5` | F5.1 | Bubble sizes take the absolute value of signed inputs with no sign cue, substitute `1` for missing or excluded size values, draw every bubble at the midpoint size when all values are zero, and clamp small values to a minimum radius without saying so. There is no bubble size guide yet. | [`R24.6`](ROADMAP.md#r246-axis-link-groups-bubble-mapping-excluded-points--bracket-provenance) |
| `FD6` | F5.3 | There are no axis link groups: no command or default shares axis ranges across graphs, and `layout.equalizeScaling` matches plot-area scale only. | [`R24.6`](ROADMAP.md#r246-axis-link-groups-bubble-mapping-excluded-points--bracket-provenance) |
| `FD7` | F5.8 | Series are labelled only through the legend; there is no direct labelling. | [`R24.7`](ROADMAP.md#r247-direct-series-labels--advisory-warnings) |
| `FD8` | F2.8 | Legends already funnel to `scales::render_legend_with_placement` and colour bars already share `survival_cat::shared::draw_colorbar`, but survival, contingency, parts-of-whole, multivariate, and volcano plots route through a separate `survival_cat::shared::draw_legend_entries` adapter and duplicate right-gutter margin logic, and tick/axis-chrome drawing is repeated across families. | [`R24.5`](ROADMAP.md#r245-shared-guides-position-adjustments-raster-snapping--export-preflight) |
| `FD9` | F2.9, F3.7 | Side-by-side, stacked, and beeswarm placement live in `column_grouped`, while estimation plots implement a separate `compute_beeswarm_x_offsets` and contingency, histogram side-by-side, and multivariate summaries place marks with their own code; multivariate scatter/bubble point labels (`multivariate.rs`) also use a hardcoded offset instead of `scales::label_layout::place_repelled_labels`. | [`R24.5`](ROADMAP.md#r245-shared-guides-position-adjustments-raster-snapping--export-preflight) |
| `FD10` | F2.10 | The CPU rasterizer anti-aliases every stroke without pixel snapping, so straight `1 pt` lines straddle pixel boundaries and export with soft edges. | [`R24.5`](ROADMAP.md#r245-shared-guides-position-adjustments-raster-snapping--export-preflight) |
| `FD11` | F5.10 | `ChartWarning` codes report errors only (empty data, failed results, clipping, legend overlap); none of the advisory checks exists. | [`R24.7`](ROADMAP.md#r247-direct-series-labels--advisory-warnings) |
| `FD12` | F2.3, F2.4 | `preflight_check_scene` reads only the compiled scene, so it includes layout scaling but not the raster export scale set by `width_px`, `height_px`, and `dpi` (PNG, TIFF, JPEG). | [`R24.5`](ROADMAP.md#r245-shared-guides-position-adjustments-raster-snapping--export-preflight) |
| `FD13` | F4.3 | XY drawing reads cells through `Cell::active_number`, which skips excluded cells, so points the user excluded are not drawn; only ROUT fit outliers have a distinct marker. Other families are not yet audited. | [`R24.6`](ROADMAP.md#r246-axis-link-groups-bubble-mapping-excluded-points--bracket-provenance) |
| `FD14` | F4.6 | Nothing marks a custom bracket label (`BracketLabelMode::Custom`) as typed text in the inspector, methods report, or preflight. | [`R24.6`](ROADMAP.md#r246-axis-link-groups-bubble-mapping-excluded-points--bracket-provenance) |
| `FD15` | F6.4 | `GraphSpec::default_for_data_sheet` assigns colour and marker by column index (`palette.color_at(idx)`, `default_marker_shape(idx)`), and layouts have no `label → (colour, marker)` compile-time mapping, so the same group name in different column positions gets different colours and markers on one layout page. Prerequisite for shared layout legends ([`R24.2`](ROADMAP.md#r242-sheet-freezing-figure-layouts-printing--lab-preferences-post-beta)). | [`R24.6`](ROADMAP.md#r246-axis-link-groups-bubble-mapping-excluded-points--bracket-provenance) |
| `FD16` | F6.5 | `compile_layout_sheet` (`crates/chart/src/multivariate_layout/layout_sheet.rs`) assigns automatic panel letters in `layout.spec.items` stored order instead of reading order, so dragging a later panel to the top-left leaves the page mislettered (for example `c, a, b`). | [`R24.6`](ROADMAP.md#r246-axis-link-groups-bubble-mapping-excluded-points--bracket-provenance) |
| `FD17` | F4.9 | Replicate trajectories (`render_replicate_trajectories`, `crates/chart/src/xy/series.rs`) break runs at missing cells, but summary-mean connecting lines (`collect_xy_runs_and_hidden_warnings`) walk `data.points` (which omits missing/excluded Y rows) and skip hidden rows without flushing the run, bridging straight across gaps. | [`R24.6`](ROADMAP.md#r246-axis-link-groups-bubble-mapping-excluded-points--bracket-provenance) |
| `FD18` | F4.10, F4.11 | Lightness tests check Batlow and Lipari only at their ends (both increase at every step when measured), and no test checks diverging maps. PuOr's ends differ by about `0.20` in OKLab lightness (purple `0.24`, orange `0.44`), so its purple side looks stronger, and nothing labels it as unbalanced. The inspector's colour-map picker labels Berlin plain "Berlin", dropping the dark-centre note that `ColormapId::label` carries. | [`R24.6`](ROADMAP.md#r246-axis-link-groups-bubble-mapping-excluded-points--bracket-provenance) |
| `FD19` | F4.13, F5.10 | `resolve_heatmap_ramp` (`heatmap_grid.rs`) and `ColorChannelMapping::Continuous` (`graph.rs`) map user-chosen diverging ramps across `[min, max]` with no reference centre, so asymmetric data such as `[-2, 10]` place neutral at `+4`; colour bars label only the ends and not the centre; and one-sided diverging data raise no advisory warning. | [`R24.1`](ROADMAP.md#r241-advanced-graph-formatting-axes-scale-bars-heatmaps--multivariate-visuals-post-beta) |
| `FD20` | F2.5 | `build_marker_path` (`crates/chart/src/markers.rs`) inscribes every shape in `±r`, so at the same `size_pt` a square (`4.00 r²`) has `3.1×` the area of a triangle (`1.30 r²`) and `2.0×` the area of a diamond (`2.00 r²`); and `GROUP_SHAPES` in `crates/chart/src/multivariate_layout/multivariate.rs` includes `MarkerShape::Star`. | [`R24.5`](ROADMAP.md#r245-shared-guides-position-adjustments-raster-snapping--export-preflight) |
| `FD21` | F2.12 | Two routines draw arrows with different, fixed proportions: `render_line_or_arrow_annotation` (`crates/chart/src/scales/annotations.rs`, `1.25 pt` stem, `7 × 6 pt` head) and the PCA loading vectors (`pca_biplot.rs`, `1.35 pt` stem, `6.5 × 5.6 pt` head). Head size does not follow stem width, `GraphAnnotation::LineOrArrow` has no width setting, and the annotation stem runs to the tip with a round cap, so it extends about `0.6 pt` past the point. | [`R24.5`](ROADMAP.md#r245-shared-guides-position-adjustments-raster-snapping--export-preflight) |
| `FD22` | F4.14 | `dendrogram_leaf_order` (`crates/chart/src/multivariate_layout/diagnostics/heatmap.rs`) walks the tree left branch first, in the order the clustering produced its merges, so leaf order is repeatable but not optimised. A cut height can be set in the clustering analysis (`cut_dendrogram_at_height`), but the heatmap draws no gaps between the resulting clusters. | [`R24.1`](ROADMAP.md#r241-advanced-graph-formatting-axes-scale-bars-heatmaps--multivariate-visuals-post-beta) |
| `FD23` | F6.6 | Layout pages have no shared axis titles, no row or column labels, and no way to drop repeated labels from inner panels, so every panel in a grid repeats its own axis titles and tick labels. Depends on axis link groups (`FD6`). | [`R24.6`](ROADMAP.md#r246-axis-link-groups-bubble-mapping-excluded-points--bracket-provenance) |

---

## 11. Recorded decisions

Resolved on 2026-12-10 and folded into the rules above:

1. **Default canvas size (`F6.2`, `FD3`):** Shrink new graphs to single-column width (`252 × 180 pt`, `89 × 63.5 mm`) so `100%` is final print size; saved projects keep their stored `360 × 260 pt` size under `F2.11`.
2. **Text under layout scaling (`F6.2`):** Keep uniform panel scaling. With single-column defaults, two-column journal layouts sit near `100%`, `F1.2` stays exact without layout-time re-layout, and `preflight_check_scene` (`F2.3`) catches over-shrunk panels.
3. **Parts-of-whole default (`F5.10`):** Keep the donut default (`F1.7`; Spence & Lewandowsky, 1991 — pie/donut accuracy matches bars for part-of-whole judgements, while a `100%` stacked bar only gives the first segment a common baseline, Cleveland & McGill, 1984) paired with the dismissible `F5.10` advisory note for category-to-category comparisons.
4. **Graph titles (§2.1):** Hide automatic on-figure titles by default while preserving sheet names and explicit user titles — new graphs hide automatic sheet-name titles on the figure paper, sheet names stay in the workspace/navigator, any explicitly set user title is shown, and saved graphs keep their existing title visibility under `F2.11`.

---

## References

- **Bar-Joseph, Z., Gifford, D. K. & Jaakkola, T. S. (2001).** Fast optimal leaf ordering for hierarchical clustering. *Bioinformatics* **17**(suppl. 1), S22–S29. <https://doi.org/10.1093/bioinformatics/17.suppl_1.S22>
- **Bateman, S., Mandryk, R. L., Gutwin, C., Genest, A., McDine, D. & Brooks, C. (2010).** Useful junk? The effects of visual embellishment on comprehension and memorability of charts. *Proceedings of the SIGCHI Conference on Human Factors in Computing Systems (CHI '10)*, 2573–2582. <https://doi.org/10.1145/1753326.1753716>
- **Cleveland, W. S. (1994).** *The Elements of Graphing Data* (rev. ed.). Hobart Press.
- **Cleveland, W. S. & McGill, R. (1984).** Graphical perception: Theory, experimentation, and application to the development of graphical methods. *Journal of the American Statistical Association* **79**(387), 531–554. <https://doi.org/10.1080/01621459.1984.10478080>
- **Cumming, G., Fidler, F. & Vaux, D. L. (2007).** Error bars in experimental biology. *Journal of Cell Biology* **177**(1), 7–11. <https://doi.org/10.1083/jcb.200611141>
- **Gehlenborg, N. & Wong, B. (2012a).** Points of view: Heat maps. *Nature Methods* **9**(3), 213. <https://doi.org/10.1038/nmeth.1902>
- **Gehlenborg, N. & Wong, B. (2012b).** Points of view: Mapping quantitative data to color. *Nature Methods* **9**(8), 769. <https://doi.org/10.1038/nmeth.2134>
- **Heer, J. & Bostock, M. (2010).** Crowdsourcing graphical perception: Using Mechanical Turk to assess visualization design. *Proceedings of the SIGCHI Conference on Human Factors in Computing Systems (CHI '10)*, 203–212. <https://doi.org/10.1145/1753326.1753357>
- **Hegarty, M., Canham, M. S. & Fabrikant, S. I. (2010).** Thinking about the weather: How display salience and knowledge affect performance in a graphic inference task. *Journal of Experimental Psychology: Learning, Memory, and Cognition* **36**(1), 37–53. <https://doi.org/10.1037/a0017683>
- **Heiser, J. & Tversky, B. (2006).** Arrows in comprehending and producing mechanical diagrams. *Cognitive Science* **30**(3), 581–592. <https://doi.org/10.1207/s15516709cog0000_70>
- **Inbar, O., Tractinsky, N. & Meyer, J. (2007).** Minimalism in information visualization: Attitudes towards maximizing the data-ink ratio. *Proceedings of the 14th European Conference on Cognitive Ergonomics (ECCE '07)*, 185–188. <https://doi.org/10.1145/1362550.1362587>
- **ISO 80000-1:2022.** *Quantities and units — Part 1: General.* International Organization for Standardization.
- **ISO 80000-2:2019.** *Quantities and units — Part 2: Mathematics.* International Organization for Standardization.
- **Krzywinski, M. & Savig, E. (2013).** Points of view: Multidimensional data. *Nature Methods* **10**(7), 595. <https://doi.org/10.1038/nmeth.2531>
- **Krzywinski, M. & Wong, B. (2013).** Points of view: Plotting symbols. *Nature Methods* **10**(6), 451. <https://doi.org/10.1038/nmeth.2490>
- **Rougier, N. P., Droettboom, M. & Bourne, P. E. (2014).** Ten simple rules for better figures. *PLOS Computational Biology* **10**(9), e1003833. <https://doi.org/10.1371/journal.pcbi.1003833>
- **Spence, I. & Lewandowsky, S. (1991).** Displaying proportions and percentages. *Applied Cognitive Psychology* **5**(1), 61–77. <https://doi.org/10.1002/acp.2350050106>
- **Streit, M. & Gehlenborg, N. (2014).** Points of view: Bar charts and box plots. *Nature Methods* **11**(2), 117. <https://doi.org/10.1038/nmeth.2807>
- **Tufte, E. R. (1990).** *Envisioning Information.* Graphics Press.
- **Tufte, E. R. (2001).** *The Visual Display of Quantitative Information* (2nd ed.). Graphics Press.
- **Tufte, E. R. (2006).** *Beautiful Evidence.* Graphics Press.
- **Weissgerber, T. L., Milic, N. M., Winham, S. J. & Garovic, V. D. (2015).** Beyond bar and line graphs: Time for a new data presentation paradigm. *PLOS Biology* **13**(4), e1002128. <https://doi.org/10.1371/journal.pbio.1002128>
- **Wickham, H. (2010).** A layered grammar of graphics. *Journal of Computational and Graphical Statistics* **19**(1), 3–28. <https://doi.org/10.1198/jcgs.2009.07098>
- **Wilkinson, L. (2005).** *The Grammar of Graphics* (2nd ed.). Springer.
- **Wong, B. (2010a).** Points of view: Color coding. *Nature Methods* **7**(8), 573. <https://doi.org/10.1038/nmeth0810-573>
- **Wong, B. (2010b).** Points of view: Design of data figures. *Nature Methods* **7**(9), 665. <https://doi.org/10.1038/nmeth0910-665>
- **Wong, B. (2010c).** Points of view: Gestalt principles (Part 1). *Nature Methods* **7**(11), 863. <https://doi.org/10.1038/nmeth1110-863>
- **Wong, B. (2010d).** Points of view: Salience. *Nature Methods* **7**(10), 773. <https://doi.org/10.1038/nmeth1010-773>
- **Wong, B. (2011a).** Points of view: Arrows. *Nature Methods* **8**(9), 701. <https://doi.org/10.1038/nmeth.1676>
- **Wong, B. (2011b).** Points of view: Salience to relevance. *Nature Methods* **8**(11), 889. <https://doi.org/10.1038/nmeth.1762>
