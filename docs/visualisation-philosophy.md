# CurveBook Visualisation Philosophy

> [!CAUTION]
> **DRAFT — DO NOT REFERENCE AS POLICY.**
> These proposals are under review. Agents and contributors MUST NOT cite them as binding rules or implement changes solely on their authority. The [existing specifications](#4-where-the-rules-live) remain in force.

## 1. The philosophy

> **Opinionated, and we show our work.** CurveBook makes deliberate choices about statistics, figures and the interface. It makes consequential defaults visible, gives scientists defensible alternatives, shows how results were produced, and states both the reasons and evidence limits behind its design decisions.

A scientific figure should let a reader answer three questions. **What was measured? Which comparison matters? How much uncertainty surrounds it?** The answers should survive a change of scale, a smaller printed page or a switch to a screen reader.

Consider the experiment in [Statistical Philosophy §1.1](statistical-philosophy.md#11-what-statistics-means-here). On each of six days, a scientist randomly assigns one dish to control, one to Drug 1 and one to Drug 2. Suppose the baseline shifts from day to day. Three group means can hide a consistent treatment effect.

Draw one point per dish. Connect the three points from each day and explain the pairing in the legend. In a second panel, show each drug’s estimated difference from control averaged over the six days, with its 95 % confidence interval (CI). A reader can now see whether the changes run in the same direction, how large they are and how precisely the experiment estimates them. The accessible description should convey those same comparisons.

This is why exploration and publication belong together. During analysis, the scientist can inspect individual runs, missing observations and departures from a fitted model. At publication, the figure should preserve the evidence a reader needs to judge the result, including an inconclusive one.

**Scope.** The study design identifies the experimental unit. The scientific question and analysis determine what is estimated and how uncertainty is calculated. Visualisation determines how readers encounter that information in a graph, a layout or an export. User experience determines how scientists build, inspect and change the figure. The figure design specification sets the drawing rules.

## 2. When CurveBook takes a position

Take a position when a plausible alternative would change what readers infer and the evidence gives us grounds to prefer one choice. Explain which task the evidence covers. When the best choice depends on the scientific question, offer alternatives and make their consequences visible.

For example, the length of a bar showing an amount needs its baseline. A time series can show an important change more clearly with a narrower range, but that range can also exaggerate the apparent change. The scientist needs to see the limits and be able to change them.

Correctness applies throughout. A figure MUST account for omitted observations, preserve the meaning of the analysis and label quantities accurately. Routine choices about type, spacing and strokes belong in Figure Design. The [evidence ledger](visualisation-philosophy-sources.md) records the grounds for each position and [CurveBook’s own choices](visualisation-philosophy-sources.md#curvebooks-own-choices).

## 3. Principles

Each `VP` identifier is stable. Retired requirements keep their numbers. Following RFC 2119 and RFC 8174, **MUST** marks a proposed requirement, **SHOULD** a default with defensible exceptions and **MAY** an option. Each check below describes a review task for the proposal.

### VP1 Show the data and the study design

A reader should be able to tell what a point represents and which observations contribute independent information.

- **VP1.1 Show individual observations.** For continuous group data, new graphs SHOULD start with individual points, a mean crossbar and a 95 % CI, subject to the small-group and pairing defaults (SP2.2, VP4.1, VP1.2). If points overlap, spread them along the category axis. Where individual marks become unreadable, show density or counts and retain access to observations. For summary-only inputs, identify the supplied summaries.
- **VP1.2 Show the relationships that matter.** Paired observations SHOULD stay linked. Show unmatched observations separately and identify which pairs entered the analysis. Repeated measurements SHOULD show individual trajectories where legible. In nested studies, distinguish measurements within each unit from the unit summaries. State what counts towards *n*.
- **VP1.3 Match the estimate to the analysis.** A plotted estimate and its interval MUST refer to the same quantity. For paired data, the median of the observed changes can describe the sample. When a Wilcoxon signed-rank analysis reports a Hodges–Lehmann estimate and interval, label them separately and state the symmetry assumption (SP8.3). Fitted curves SHOULD show the supporting observations where available.
- **VP1.4 Use a table for exact values.** Use prose or a table when the reader needs a few precise numbers. Even four values can warrant a chart when the reader needs to compare their shares quickly.

**Check.** For three independent cultures with 100 cells each, can a reader tell that *n* is three and see which cells belong to which culture?

[Evidence on group summaries](visualisation-philosophy-sources.md#weissgerber-milic-winham--garovic-2015) · [Nested designs](visualisation-philosophy-sources.md#lord-velle-mullins--fritz-laylin-2020) · [Proportion comparisons](visualisation-philosophy-sources.md#spence--lewandowsky-1991)

### VP2 Make the main comparison easy to see

When comparing magnitudes, readers generally judge positions on a shared scale more precisely than angles or areas. The best encoding depends on the question.

- **VP2.1 Align the values being compared.** Prefer aligned dots or bars for comparisons across categories. When a bubble’s size represents a quantity, its area MUST be proportional to that quantity. Pie charts can help readers compare combined shares of a single total. CurveBook’s donut default for parts-of-whole tables is a house choice (Figure Design §11, decision 3).
- **VP2.2 Plot the gap between curves.** A constant vertical gap can appear narrower where the curves are steep. When the gap is the result of interest, show it directly against a zero line.
- **VP2.3 Preserve meaningful order.** Keep ordered factors in their natural sequence. For a ranking task, sort categories by the relevant measure. For repeated panels, choose one order for the comparison and keep it throughout.
- **VP2.4 Split a view when comparisons compete.** Use aligned panels if another variable obscures the main comparison. A fourth variable is a reason to check readability. Avoid perspective effects that distort magnitudes.

**Check.** If the two curves rise together and stay five units apart, can a reader recover the constant difference?

[Evidence on perceptual accuracy](visualisation-philosophy-sources.md#cleveland--mcgill-1984) · [Grouping](visualisation-philosophy-sources.md#franconeri-padilla-shah-zacks--hullman-2021) · [Linked views](visualisation-philosophy-sources.md#gelman--unwin-2013)

### VP3 Choose scales that preserve meaning

The meaning of the mark determines which distances matter.

- **VP3.1 Keep the baseline visible.** Linear bars and filled areas that show amounts MUST extend to zero. A range bar or interval shows two endpoints and MUST preserve both. Position plots MAY use a narrower range. Show the limits clearly and use common ranges for comparable panels.
- **VP3.2 Make ratios and units legible.** Positive ratios SHOULD use a logarithmic scale with the original values labelled. A ratio bar on that scale MUST start at one. Use dots for amounts spanning orders of magnitude. Show a zero dose separately on a broken log axis and retain its exact value in the analysis (SP6.7).
- **VP3.3 Distinguish calculation from display.** Changing the display scale MUST preserve the observations used, the estimate and its interval. If calculation uses transformed data, name the transformation and identify the units of the reported result.
- **VP3.4 Preserve relevant geometry.** Where equality or distance is the comparison, equal increments on both axes SHOULD occupy equal distances on the page. On comparable linear axes, a square plotting area achieves this only when both spans are equal. Elsewhere choose a frame that keeps the relevant variation legible.

**Check.** Plot 1 and 100 with their arithmetic mean. Switching to a log axis should still label the mean 50.5. A geometric mean of 10 requires a different calculation.

[Evidence on truncation](visualisation-philosophy-sources.md#correll-bertini--franconeri-2020) · [Scale geometry](visualisation-philosophy-sources.md#wilke-2019) · [Transformation stages](visualisation-philosophy-sources.md#wickham-2010)

### VP4 Distinguish variation from uncertainty

How much observations vary and how precisely an effect is estimated are different questions. Readers should be able to tell which one a mark answers.

- **VP4.1 Name the interval.** The figure or legend MUST identify the quantity, interval type, level where applicable, independent sample size *n* and experimental unit. On a new group graph, each group with three or fewer independent units SHOULD default to points and a mean or median mark without an error bar. This display choice leaves uncertainty on inferential results intact. Preserve explicit choices and saved figures (SP2.2). Technical repeats alone cannot establish uncertainty across independent experiments.
- **VP4.2 Keep uncertainty in context.** Where data are available, pair group intervals with points or a view of the distribution. Preserve the reported limits, including asymmetric limits. For an estimate without underlying observations, show the estimate, its uncertainty and what it summarises. Say when uncertainty is unavailable (SP1.1).
- **VP4.3 Show the comparison itself.** For a specified contrast, show its estimate and valid interval directly. State the direction of comparison and mark the reference value, usually zero for a difference or one for a ratio. State whether intervals are marginal or simultaneous where relevant. Readers should never have to infer a treatment difference from the overlap of separate group intervals (SP1.4, SP8.6).
- **VP4.4 Offer checks suited to the model.** For a fitted curve, show where measurements support the fit. Include appropriate diagnostics alongside the analysis, such as residuals against fitted values when checking for systematic departures.

**Check.** With three matched pairs, can readers distinguish the default descriptive graph from the estimated paired effect and its uncertainty?

[Evidence on error bars](visualisation-philosophy-sources.md#cumming-fidler--vaux-2007) · [Estimation graphics](visualisation-philosophy-sources.md#ho-tumkaya-aryal-choi--claridge-chang-2019) · [Model checks](visualisation-philosophy-sources.md#hullman--gelman-2021)

### VP5 Make colour and emphasis carry meaning

A reader should be able to follow a series or interpret a scale at publication size, including in greyscale.

- **VP5.1 Match colour to the data.** Give unordered groups comparable prominence. Sequential maps need a consistent progression in lightness. Diverging maps need a meaningful reference, with lightness changing monotonically along each arm and balanced across the two arms. Show the colour scale and distinguish missing values. Follow V10.1 and F4.10–F4.13 for specific palettes and direction.
- **VP5.2 Check the actual marks.** Inspect the final figure in greyscale and under simulated colour-vision deficiencies. Where hue carries a distinction that would disappear, add labels, shape, line pattern or position. For a diverging map, give readers a way to recover which side of the reference a value occupies.
- **VP5.3 Give the comparison visual priority.** Keep guides quiet enough to follow the data. A line joining matched observations can itself carry the main result.
- **VP5.4 Adapt markers to crowding.** Use simple filled points for small groups. Where marks overlap, consider open symbols, transparency or binning. Use distinct marker shapes for series that share the same space. Groups already separated by position can use the same shape.

**Check.** Print a multi-series figure in greyscale at column width. Can a reader trace each series through a crossing?

[Evidence on colour maps](visualisation-philosophy-sources.md#crameri-shephard--heron-2020) · [Palette design](visualisation-philosophy-sources.md#zeileis-hornik--murrell-2009) · [Marker decisions](visualisation-philosophy-sources.md#decision-log)

### VP6 Keep comparisons consistent across panels

Readers carry what they learn in one panel to the next. Make that expectation reliable.

- **VP6.1 Share comparable scales.** Panels comparing the same quantity in the same units SHOULD share a range, transformation and plotting span. Flag different ranges clearly. Keep group order, colours and symbols consistent even when panels show different quantities.
- **VP6.2 Provide reference marks that help.** Consider light gridlines for comparisons across panels or an identity line for two measurements of the same quantity. Keep guides sparse enough to follow a curve.
- **VP6.3 Label where readers look.** Place labels beside marks when space allows. Otherwise order the legend to match the display. For long category names, consider turning the plot horizontally. Check legibility at final size.
- **VP6.4 Explain how to read the figure.** Generated annotations should identify units, comparison direction, relevant sample sizes and uncertainty. They MUST leave scientific interpretation to the author.

**Check.** If the order of group means reverses in the second panel, can readers still find the same treatment in the same place?

[Evidence on panels and labels](visualisation-philosophy-sources.md#wilke-2019) · [Reference grids](visualisation-philosophy-sources.md#cleveland-1993)

### VP7 Preserve meaning across outputs

The graph, its accessible description and the exported figure should agree about what was observed, what entered the analysis and what was estimated.

- **VP7.1 Preserve the figure specification.** Record the data selection, transformations, mappings, scales and placement settings separately from styling. Recompiling with the same inputs, version, fonts and settings SHOULD reproduce the layout and point placement. Check raster pixels only under fixed rendering conditions.
- **VP7.2 Explain consequential defaults.** Make choices such as histogram bin width visible in data units. Keep design advice brief and dismissible. A warning that a value could not be drawn MUST remain distinguishable from optional styling advice (F4.3, F5.10).
- **VP7.3 Describe the same data.** Provide the chart structure and relevant numerical comparisons in text, with access to a table. Use the selections, groups and transformations that produced each plotted result. Distinguish visible exclusions from observations used in the estimate. If no values remain, explain why the plot is empty and omit numerical summaries. Let readers choose detail and authors add context. Generated text MUST avoid causal claims.

**Check.** Exclude the largest observation but keep its mark visible. Does the description identify the excluded point and report the same estimate, interval and *n* as the analysis?

[Evidence on accessible descriptions](visualisation-philosophy-sources.md#lundgard--satyanarayan-2022) · [Repeatability](visualisation-philosophy-sources.md#wilke-2019) · [Defaults](visualisation-philosophy-sources.md#wickham-2010)

## 4. Where the rules live

- [Statistical Philosophy](statistical-philosophy.md) defines the scientific quantities and reporting obligations.
- [Figure Design](figure-design.md) and [Design Language §10](design-language.md#10-figures-and-data-colour) specify drawing, colour and verification.
- [Design Philosophy](design-philosophy.md) and [Interface Design](interface-design.md) govern interaction and accessibility in the application.
- [Graphing and layouts](implementation/graphing-and-layouts.md) describes the rendering pipeline.
- The [source notes](visualisation-philosophy-sources.md) and [issue log](visualisation-philosophy-issues.md) record the evidence and open questions for this draft. Neither sets policy.
