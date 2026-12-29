# CurveBook Visualisation Philosophy

> [!CAUTION]
> **DRAFT — DO NOT REFERENCE AS POLICY.**
> Draft for review. Agents and contributors MUST NOT cite these proposals as binding rules or implement changes solely on their authority. The [existing specifications](#4-where-the-rules-live) remain in force.

## 1. The philosophy

> **Opinionated, and we show our work.** CurveBook makes deliberate choices about statistics, figures and the interface. It makes consequential defaults visible, gives scientists defensible alternatives, shows how results were produced, and states both the reasons and evidence limits behind its design decisions.

**Readers should be able to trace a scientific comparison back to the observations that support it.** What was measured? Which observations belong together? How much uncertainty surrounds the result? A figure should let readers answer those questions on screen, on paper and through a screen reader.

Consider the experiment in [Statistical Philosophy §1.1](statistical-philosophy.md#11-what-statistics-means-here). On each of six days, a scientist randomly assigns one dish to control, one to Drug 1 and one to Drug 2. Suppose the baseline shifts from day to day. Three group means can hide a consistent treatment effect.

Draw one point per dish. Connect the three points from each day and identify each line as one day in the legend. In a second panel, show each drug’s estimated difference from control averaged over the six days, with its 95 % confidence interval (CI). A reader can now see whether the changes run in the same direction, how large they are and how precisely the experiment estimates them. The accessible description should convey those same comparisons.

### From exploration to publication

**During exploration**, a scientist might select a day to inspect its dishes, compare fits or open a residual plot. The display can be dense when the extra detail helps answer a question. Selections, exclusions and the range used for a fit should be easy to inspect.

**For publication**, readers need to judge the comparison from a static figure and its caption. Show the observations and uncertainty that bear on the question, including an inconclusive result. Explain any omission that changes how the figure reads. A reader cannot hover over a printed point to discover that it was excluded.

The first graph should already use legible type, restrained guides and a clear visual hierarchy. Preparing it for publication changes the presentation while preserving the analysis (VP8.2).

### What a CurveBook figure should look like

**A CurveBook figure shows the observations, respects the experiment, makes the comparison explicit, reveals uncertainty and separates evidence from assumption.**

Its style is quiet, precise and generous. Give observations room to be seen, comparisons room to be judged and uncertainty room to be understood. Prefer familiar forms when they communicate clearly. Give the main comparison the most visual weight. Judge the result at the size readers will see.

The [provisional aesthetic brief](figure-aesthetics.md) explores what makes a scientifically sound figure look finished. It sets out comparisons for editorial review. The drawing rules remain in [Figure Design](figure-design.md).

**Make the simplest figure that faithfully answers the scientific question.** Every mark, label, panel and annotation competes for the reader’s attention. Include one when it materially improves interpretation. Supporting detail can stay available without occupying the figure. This restraint applies to every principle below. A requirement to record or report something does not by itself call for another mark on the graph (VP8.4).

[Exploration and communication](visualisation-philosophy-sources.md#gelman--unwin-2013) · [Evidence on minimalism](visualisation-philosophy-sources.md#franconeri-padilla-shah-zacks--hullman-2021) · [Publication practice](visualisation-philosophy-sources.md#wilke-2019)

**Scope.** The study design identifies the experimental unit. The scientific question and analysis determine what is estimated and how uncertainty is calculated. Visualisation determines how readers encounter that information in a graph, a layout or an export. User experience determines how scientists build, inspect and change the figure. The figure design specification sets the drawing rules.

## 2. When CurveBook takes a position

Apply the [Design Philosophy’s test for taking a position](design-philosophy.md#2-taking-a-position-and-showing-our-work). Where informed scientists could reasonably disagree, explain why CurveBook favours one default and when another choice serves the question better.

- **Correctness.** CurveBook is responsible for every value, label and relationship it generates. A change of scale leaves the fitted result intact. A hidden observation still counts if it entered the fit. Refuse a request only when the result would be incorrect. Otherwise warn and continue.
- **Scientific defaults.** New graphs start from the study design and the question. A bar showing an amount starts at zero. A scientist who narrows its axis gets a dismissible warning about the lost baseline and a suggestion to use dots (F5.10). Preserve deliberate choices and saved figures (F2.11).
- **Presentation.** Authors control the final appearance and interpretation. Figure Design sets the starting type, spacing and strokes. A style change cannot turn an SD into a CI.

### What should change when the data change?

For a given question, test a figure by changing one thing at a time. In the six-day experiment, the question is whether each drug’s response exceeds its same-day control.

1. **Keep the evidence fixed.** Shuffle the rows while retaining day and treatment identifiers. The same dishes should remain linked and the estimated differences should stay put.
2. **Change the evidence.** Exchange the day assignments of two unequal Drug 1 responses. The group mean stays fixed, but the paired differences change. A view of the means alone would conceal that change.
3. **Check the direction and size.** Add one response unit to every Drug 1 value. Each Drug 1 minus control difference should increase by exactly one unit. Drug 2 minus control should stay fixed.

These checks apply [Kindlmann & Scheidegger’s framework](visualisation-philosophy-sources.md#kindlmann--scheidegger-2014) to a particular comparison. Row order matters when it defines the pairing or sequence. In that case, reordering rows can change the evidence.

### What can we remove?

The checks above change the data. This one changes the display. Remove a mark, annotation or panel. If the scientific comparison remains equally clear, accurate and accessible, leave it out. Judge this as a reader who does not know what was removed. A figure can look clearer without its exclusion note and still mislead.

Apply it to the ordinary case too. A plain three-group graph made from a table needs the observations, group means, intervals where the default shows them, axes and labels.

### What belongs in the specification?

Use VP1.3 for agreement with the analysis, VP8.1 for omissions and VP8.2 for the record of what changed. The [evidence ledger](visualisation-philosophy-sources.md) records the grounds for each position and [CurveBook’s own choices](visualisation-philosophy-sources.md#curvebooks-own-choices).

## 3. Principles

Each `VP` identifier is stable. Retired requirements keep their numbers. Following RFC 2119 and RFC 8174, **MUST** marks a proposed requirement, **SHOULD** a default with defensible exceptions and **MAY** an option. These obligations apply to CurveBook. A default governs new figures. An override changes the presentation while the requirements for generated content still apply. Checks compare outputs with known inputs. The [verification plan](visualisation-philosophy-issues.md#verification-plan) covers the individual requirements. [Four worked comparisons](#5-worked-comparisons) illustrate the choices.

### VP1 Show the data and the study design

A reader should be able to tell what a point represents and which observations contribute independent information.

- **VP1.1 Show individual observations.** For continuous group data, new graphs SHOULD start with individual points, a mean crossbar and a 95 % CI, subject to the small-group and pairing defaults (SP2.2, VP4.1, VP1.2). If points overlap, spread them along the category axis. When marks overlap too densely to count, show density or counts and retain access to observations. Give *n* for each group, normally in the caption, so a smooth outline cannot disguise unequal sample sizes. For summary-only inputs, identify the supplied summaries.
- **VP1.2 Show the relationships that matter.** Paired observations SHOULD stay linked. Show unmatched observations separately and identify which pairs entered the analysis. Repeated measurements SHOULD show individual trajectories where legible. Break observed lines at missing, excluded or hidden measurements (F4.9). Where the schedule is known, distinguish a missed visit from a longer planned interval. Visual prominence SHOULD follow the independent evidence for the comparison. In nested studies, unit summaries SHOULD stand out, with the measurements within each unit shown quietly behind them where legible. When there are too many to read, a density or summary MAY replace them. If they are left out, the caption SHOULD say so. The figure need not encode every level of the hierarchy. In paired studies, the line joining a pair carries the evidence. When the table does not record the nesting, CurveBook MUST NOT imply that every point is independent. Identify the unit of allocation and the independent replication for the comparison where known. In the six-day example, each dish receives a treatment. Each drug has six independent within-day differences from control.
- **VP1.3 Match the estimate to the analysis.** A plotted estimate and its interval MUST refer to the same quantity. For paired data, the median of the observed changes can describe the sample. When a Wilcoxon signed-rank analysis reports a Hodges–Lehmann estimate and interval, label them separately and state the symmetry assumption (SP8.3). Fitted curves SHOULD show the supporting observations where available.
- **VP1.4 Use a table for exact values.** CurveBook SHOULD favour prose or a table when the reader needs a few precise numbers. Even four values can warrant a chart when the reader needs to compare their shares quickly.

**Check.** For three independent cultures with 100 cells each, verify three prominent unit summaries, *n* = 3 and the assignment of all 300 cells.

[Evidence on group summaries](visualisation-philosophy-sources.md#weissgerber-milic-winham--garovic-2015) · [Nested designs](visualisation-philosophy-sources.md#lord-velle-mullins--fritz-laylin-2020) · [Proportion comparisons](visualisation-philosophy-sources.md#spence--lewandowsky-1991)

### VP2 Make the main comparison easy to see

Start with what the scientist wants to compare. The table tells us which measurements are available. The question determines which comparison to put first.

The same dose–response table can support several views. To compare responses at each dose, plot the responses and their differences. To compare potency, show the model’s relative potency estimate and interval (SP6.4). To check the fit, show residuals. The vertical gap between two curves cannot answer all three questions.

- **VP2.1 Align the values being compared.** Readers generally compare magnitudes more precisely by position on a shared scale than by angle or area. Prefer aligned dots or bars for comparisons across categories. When a bubble’s size represents a quantity, its area MUST be proportional to that quantity. Pie charts can help readers compare combined shares of a single total. CurveBook’s donut default for parts-of-whole tables is a house choice (Figure Design §11, decision 3).
- **VP2.2 Plot the gap between curves.** A constant vertical gap can appear narrower where the curves are steep. When the gap is the result of interest, the graph SHOULD show it directly against a zero line.
- **VP2.3 Preserve meaningful order.** Ordered factors SHOULD retain their natural sequence. For a ranking task, sort categories by the relevant measure. For repeated panels, choose one order for the comparison and keep it throughout.
- **VP2.4 Split a view when comparisons compete.** Each panel SHOULD give one comparison priority. Other comparisons MAY share the frame when that helps the reader, as in an interaction plot of several treatments over time. Observations and their estimated contrast belong together because they answer the same question. Use aligned panels if another variable obscures the main comparison. Splitting also has a cost, since readers must then search across panels. A fourth variable is a reason to check readability. Avoid perspective effects that distort magnitudes.

**Check.** For two rising curves five units apart, verify a horizontal difference line at +5 when subtracting the lower from the upper curve.

[Evidence on perceptual accuracy](visualisation-philosophy-sources.md#cleveland--mcgill-1984) · [Grouping](visualisation-philosophy-sources.md#franconeri-padilla-shah-zacks--hullman-2021) · [Linked views](visualisation-philosophy-sources.md#gelman--unwin-2013)

### VP3 Choose scales that preserve meaning

The meaning of the mark determines which distances matter.

- **VP3.1 Keep the baseline visible.** Linear bars and filled areas that show amounts SHOULD extend to zero. Warn when an override hides the baseline. A range bar or interval shows two endpoints and MUST preserve both. Position plots MAY use a narrower range. Show the limits clearly and use common ranges for comparable panels. In the [truncation experiment](visualisation-philosophy-sources.md#correll-bertini--franconeri-2020), narrowing the axis increased perceived severity for both bars and lines. The study found no statistically significant difference between chart types.
- **VP3.2 Make ratios and units legible.** Positive ratios SHOULD use a logarithmic scale with the original values labelled. When bars are used for a known ratio, they SHOULD start at one. A logarithmic axis alone gives no evidence that the quantity is a ratio. Use dots for amounts spanning orders of magnitude. Show a zero dose separately on a broken log axis and retain its exact value in the analysis (SP6.7).
- **VP3.3 Distinguish calculation from display.** Changing the display scale MUST preserve the observations used, the estimate and its interval. If calculation uses transformed data, name the transformation and identify the units of the reported result.
- **VP3.4 Preserve relevant geometry.** Where equality or distance is the comparison, equal increments on both axes SHOULD occupy equal distances on the page. On comparable linear axes, a square plotting area achieves this only when both spans are equal. Elsewhere choose a frame that keeps the relevant variation legible.

**Check.** Plot 1 and 100 with their arithmetic mean. Switching to a log axis should still label the mean 50.5. A geometric mean of 10 requires a different calculation.

[Evidence on truncation](visualisation-philosophy-sources.md#correll-bertini--franconeri-2020) · [Scale geometry](visualisation-philosophy-sources.md#wilke-2019) · [Transformation stages](visualisation-philosophy-sources.md#wickham-2010)

### VP4 Distinguish variation from uncertainty

How much observations vary and how precisely an effect is estimated are different questions. Readers should be able to tell which one a mark answers.

- **VP4.1 Name the interval.** The legend or caption MUST name the quantity, interval type and level where applicable. Give the independent sample size *n* and experimental unit where relevant. Mark missing design information as unspecified (VP6.4). On a new group graph, each group with three or fewer independent units SHOULD default to points and a mean or median mark without an error bar. This display choice leaves uncertainty on inferential results intact. Preserve explicit choices and saved figures (SP2.2). Technical repeats alone cannot establish uncertainty across independent experiments. On survival plots, show the number at risk over time so readers can judge the support for the tail (SP1.1).
- **VP4.2 Show what varies.** A mean can be estimated precisely even when individual outcomes vary widely. Pair its CI with observations or a distribution where available. To show what a new observation might be, use an appropriate prediction interval if the analysis provides one. A CI for the mean MUST NOT stand in for that interval. The same applies to a fitted curve: a confidence band shows uncertainty about the curve, a prediction band shows where new observations might fall. Name the one drawn (VP4.1). Preserve asymmetric limits and identify unavailable uncertainty (SP1.1).
- **VP4.3 Show the comparison itself.** For a specified contrast, a new inferential figure SHOULD show the estimate and its interval alongside the observations where available. When an analysis of two independent groups, paired groups or several groups against one control, including blocked or repeated-measures designs such as the six-day example, supplies that contrast, this estimation graphic SHOULD be the first graph offered for the result. Conventional graphs stay one choice away. A graph made from a table alone keeps the descriptive default (SP2.2). For larger families, such as all pairs of five groups, offer a plot of the contrasts and their intervals. A sampling distribution drawn beside an interval MUST come from the same method as that interval. If an interval is unavailable, give the reason from the analysis. State the direction of comparison and mark the reference value, usually zero for a difference or one for a ratio. State whether intervals are marginal or simultaneous where relevant. Separate group intervals cannot replace the contrast interval. For a tested contrast, give the numeric *P* value and any adjustment in the figure or caption. Keep stars, brackets and letter displays opt-in. Name the test and α when using them. Retain the full comparison family in the results regardless of significance (SP1.4, SP7.4, SP8.6). CurveBook MUST NOT omit non-significant comparisons from a figure by default. When an author shows a subset, the figure MUST state the count and the caption MUST give the selection rule (SP8.6).
- **VP4.4 Offer checks suited to the model.** For a fitted curve, show where measurements support the fit. The analysis SHOULD offer appropriate diagnostics, such as residuals against fitted values when checking for systematic departures.

**Check.** For three matched pairs, check that the descriptive graph links the pairs and omits default group error bars. Compare the paired estimate and any valid interval with the analysis.

[Evidence on error bars](visualisation-philosophy-sources.md#cumming-fidler--vaux-2007) · [Judging individual outcomes](visualisation-philosophy-sources.md#hofman-goldstein--hullman-2020) · [Estimation graphics](visualisation-philosophy-sources.md#ho-tumkaya-aryal-choi--claridge-chang-2019) · [Model checks](visualisation-philosophy-sources.md#hullman--gelman-2021)

### VP5 Make colour and emphasis carry meaning

A reader should be able to follow a series or interpret a scale at publication size, including in greyscale.

- **VP5.1 Match colour to the data.** Give unordered groups comparable prominence. Sequential maps SHOULD progress consistently in lightness. F4.10 puts lighter colours at the high end by convention. On white paper, darker colours can suggest greater amounts. Preserve the current direction of built-in maps. If the author reverses a scale, update the key. Diverging maps need a meaningful reference, with lightness changing monotonically along each arm and balanced across the two arms. Show the colour scale and distinguish missing values. Follow V10.1 and F4.10–F4.13 for specific palettes and direction.
- **VP5.2 Check the actual marks.** Colour SHOULD reinforce a group distinction that readers can also recover from position, labels, shape or line pattern. One additional cue is usually enough. Add another only when the marks remain hard to tell apart. Inspect the final figure in greyscale and under simulated colour-vision deficiencies. For a diverging map, give readers a way to recover which side of the reference a value occupies.
- **VP5.3 Give the comparison visual priority.** Guides SHOULD leave the main comparison easy to follow. A line joining matched observations can itself carry the main result.
- **VP5.4 Adapt markers to crowding.** Small groups SHOULD start with simple filled points. Where marks overlap, consider open symbols, transparency or binning. Use distinct marker shapes for series that share the same space. Groups already separated by position can use the same shape.

**Check.** Print a multi-series figure in greyscale at column width. Trace each series through a crossing using its labels or line pattern.

[Evidence on colour maps](visualisation-philosophy-sources.md#crameri-shephard--heron-2020) · [Palette design](visualisation-philosophy-sources.md#zeileis-hornik--murrell-2009) · [Marker decisions](visualisation-philosophy-sources.md#decision-log)

### VP6 Keep comparisons consistent across panels

Readers carry what they learn in one panel to the next. Make that expectation reliable.

- **VP6.1 Share comparable scales.** Panels comparing the same quantity in the same units SHOULD share a range, transformation and plotting span. Flag different ranges clearly. Keep group order, colours and symbols consistent even when panels show different quantities.
- **VP6.2 Provide reference marks that help.** Figures MAY use light gridlines for comparisons across panels or an identity line for two measurements of the same quantity. Keep guides sparse enough to follow a curve.
- **VP6.3 Label where readers look.** Labels SHOULD sit beside marks when space allows. Otherwise order the legend to match the display. For long category names, consider turning the plot horizontally. Check legibility at final size.
- **VP6.4 Make the chart and caption agree.** Put a cue where a reader needs it. In [example d](#5-worked-comparisons), the line changes at the last measured time and the caption explains why. CurveBook MUST supply factual caption text from the figure and its linked results (VP8.4). Mark unknown essentials as “unspecified”. Never infer independence from the table layout. The scientist owns the final caption and interpretation. Distinguish author edits from generated text.

**Check.** Reverse the rank of the group means in the second panel. Verify that treatment positions and symbols stay fixed.

[Evidence on panels and labels](visualisation-philosophy-sources.md#wilke-2019) · [Reference grids](visualisation-philosophy-sources.md#cleveland-1993) · [Charts and captions](visualisation-philosophy-sources.md#kim-setlur--agrawala-2021)

### VP7 Preserve meaning across outputs

The graph, its accessible description and the exported figure should agree about what was observed, what entered the analysis and what was estimated.

- **VP7.1 Preserve the figure specification.** Record the data selection, transformations, mappings, scales and placement settings separately from styling. With the same inputs, version, fonts and settings, jitter and beeswarm placement MUST repeat exactly (F4.2). The rest of the layout SHOULD also reproduce. Check raster pixels only under fixed rendering conditions.
- **VP7.2 Explain consequential defaults.** Make choices such as histogram bin width visible in data units. Keep design advice brief and dismissible. A warning that a value could not be drawn MUST remain distinguishable from optional styling advice (F4.3, F5.10).
- **VP7.3 Let readers explore the same evidence.** Provide a short description of the chart, its scales and the main numerical comparisons, with a table for exact values. In interactive views, screen-reader users SHOULD be able to move from the overview to a series, group or observation and return without losing their place. Keep exclusions and transformations consistent across views. Explain an empty result. Generated text MUST avoid causal claims.

**Check.** Using a screen reader, find the largest response gap in example c, inspect both responses there and return to the overview. Verify 60 % minus 35 % at 4 nM, a gap of +25 percentage points.

[Evidence on accessible descriptions](visualisation-philosophy-sources.md#lundgard--satyanarayan-2022) · [Screen-reader navigation](visualisation-philosophy-sources.md#zong-et-al-2022) · [Repeatability](visualisation-philosophy-sources.md#wilke-2019) · [Defaults](visualisation-philosophy-sources.md#wickham-2010)

### VP8 Preserve the relationship between data, analysis and display

A reader should be able to tell what was measured, what entered each analysis and what the figure shows. Those sets can differ. An excluded point may still be visible, and a value that cannot be drawn may still contribute to a fit.

- **VP8.1 Account for omissions.** Distinguish missing measurements, exclusions and filters from values clipped by the frame or outside a scale’s domain. The figure or caption MUST account for differences that affect interpretation, giving counts and reasons where known. Preserve a reported bound such as “below 2 ng/mL”. A survival curve SHOULD mark censored times so that readers can tell them from events. A substituted value such as zero or half the limit MUST NOT appear as a measurement.
- **VP8.2 Trace derived quantities to their source.** A generated summary, curve or label MUST remain traceable to its source observations or supplied summaries, transformations and analysis where applicable. Restyling MUST preserve the selection, analysis and links to results. Record a change of selection separately. Start with the quantity the scientist chose in the active table or analysis, whether that is a raw measurement, a fold change or a percentage of control. Keep other views easy to reach. CurveBook can trace a value only as far as the data in the project. For a normalised quantity, identify the reference, such as the control mean, and say whether it affected the calculation or only the display. Normalising the display MUST leave the fit unchanged (SP6.4). Distinguish author annotations from generated results (F4.6).
- **VP8.3 Distinguish observation from inference.** Readers MUST be able to distinguish measurements from fitted, interpolated, extrapolated and simulated values. Keep gaps in the observed series even when an analysis supplies imputed values. Label those estimates separately. A new fitted curve SHOULD stop at the extremes of the predictor values used in the fit. Make extension opt-in and distinguish it at the boundary, normally with a dashed line. If dashes already identify a series, mark the boundary another way, such as with a tick or label. Where the figure marks or states a midpoint outside the observed range, it SHOULD flag the extrapolation there. Report a poorly supported plateau with the fit (SP6.3). Keep the curve’s usual weight, since fading it would imply a measured degree of confidence. Where support is sparse, keep the contributing observations visible. A smoothed distribution SHOULD respect known bounds, such as the interval from zero to one for a proportion.
- **VP8.4 Put context where the reader needs it.** Use the three levels below. If leaving something out would make a reader misread a mark, it belongs on the figure. If the status of a mark changes how it should be read, the figure MUST signal that status at the mark and the caption MUST explain it. The caption SHOULD be generated separately from the graph canvas and be easy to export with the figure. Preserve the information from the figure and caption in accessible descriptions.

  | Level | What it MUST contain | Examples |
  |---|---|---|
  | Figure | What is needed to read the marks correctly | Units, an axis break, the start of an extrapolation, a count of omitted comparisons |
  | Caption | What is needed to interpret the comparison | Sample sizes, experimental unit, interval type and level, test and correction, consequential exclusions and transformations |
  | Methods report | What is needed to reproduce the analysis | Settings, software version, the full record of exclusions |

**Check.** Ten responses were recorded. Two were excluded and hidden. Three of the eight used in the fit are non-positive and cannot appear on the log response axis. Check the exported figure and caption for five visible points, eight fitted observations, ten records and both reasons for omission.

[Missing values](visualisation-philosophy-sources.md#song--szafir-2019) · [Detection limits](visualisation-philosophy-sources.md#helsel-2006) · [Grounds for VP8](visualisation-philosophy-sources.md#curvebooks-own-choices)

## 4. Where the rules live

This draft proposes what the figure should communicate and why. The specifications below remain authoritative in their respective areas. Resolve conflicts in the owning specification before adopting a change. For example, F4.5 requires the legend or caption to name the error bars, which matches the caption level in VP8.4.

- [Statistical Philosophy](statistical-philosophy.md) defines the scientific quantities and reporting obligations.
- [Figure Design](figure-design.md) and [Design Language §10](design-language.md#10-figures-and-data-colour) specify drawing, colour and verification.
- [Design Philosophy](design-philosophy.md) and [Interface Design](interface-design.md) govern interaction and accessibility in the application.
- [Graphing and layouts](implementation/graphing-and-layouts.md) describes the rendering pipeline.
- The [source notes](visualisation-philosophy-sources.md) and [issue log](visualisation-philosophy-issues.md) record the evidence and open questions for this draft. Neither sets policy.

## 5. Worked comparisons

Each row compares two views of the same data. The left panels illustrate what a display can hide. In d, only the right panel marks the extrapolation. The values are synthetic. Responses in **a**, **b** and **d** use arbitrary units (a.u.). These examples illustrate how to read a display. They make no inferential claims.

![Four pairs of plots. Equal means conceal distinct distributions. Linking by day reveals consistent increases. The largest dose-specific gap is at 4 nM. A dashed line marks extrapolation beyond 8 hours.](images/visualisation-comparisons.svg)

**a. What does the mean response hide?** Both groups have six observations, mean 10 and sample SD about 3.29. The points reveal two clusters in group 1 (7, 7, 7, 13, 13, 13) and four values near the centre in group 2 (5, 9, 9, 11, 11, 15). Horizontal offsets separate ties. The whiskers show one SD on either side of the mean (VP1.1, VP4.2).

**b. Does each drug exceed its same-day control?** In day order the controls are 5, 8, 11, 14, 17 and 20. Drug 1 adds 2 on odd days and 3 on even days. Drug 2 adds 4 and 5 respectively. The three groups overlap, yet both differences are positive on all six days. Each line connects three dishes measured on one day. An inferential figure would also show the estimated contrasts and their intervals (VP1.2, VP4.3).

**c. Where is the response gap largest?** The largest observed gap is at 4 nM. A exceeds B by 25 percentage points there. Lines connect sampled doses. Estimating relative potency would require a separate estimate from a fitted model (VP2.2, VP3.2).

| Dose (nM) | Response A (%) | Response B (%) | A minus B (percentage points) |
|---:|---:|---:|---:|
| 1 | 15 | 5 | 10 |
| 2 | 30 | 15 | 15 |
| 4 | 60 | 35 | 25 |
| 8 | 80 | 65 | 15 |
| 16 | 95 | 85 | 10 |

**d. Where do measurements end?** The responses at 1, 2, 3, 4 and 8 hours are 5, 4, 9, 10 and 18. The least-squares line has intercept 2 and slope 2 units per hour. Adding the observations reveals the four-hour gap before the last measurement. The solid line ends at 8 hours. The dashed extension reaches 26 at 12 hours, a prediction beyond the observed time range (VP4.4, VP6.4, VP8.3).

## 6. Deviations from the proposed principles

These entries compare the draft with the reviewed snapshot of `main` at `1dbb1d0c8`. They record implementation gaps and checks still needed. An unverified feature remains an open question. The [issue log](visualisation-philosophy-issues.md#open-questions) tracks the decisions separately.

| ID | Proposal and issue | Current position | What would close the gap |
|---|---|---|---|
| VPD1 | VP4.1, VP6.4, VP8.4 · 9, 17 | Layouts accept author text and result links. SPD11 records that the experimental unit is unavailable. No separate generated caption for a graph was found. Generated lines, such as the one naming nested units, are drawn on the figure and should stay there until a caption can carry them. | Generate a caption for a nested example. Verify the unit, counts and interval against the study record, then remove the unit and verify “unspecified”. |
| VPD2 | VP7.3, VP8.4 · 10, 17 | Table navigation alone leaves the exported figure without a verified equivalent description. | Recover the dose and signed gap in c from the accessible export without opening the project. |
| VPD3 | VP1.2, VP8.1 · 14 | A blank cell alone cannot encode a reported bound or an expected visit. No complete path from input to figure was identified for either. | Round-trip two distinct detection limits and a missed visit. Keep all three distinct from measured values and unscheduled times. |
| VPD4 | VP3.1, VP3.2 · 5 | The renderer anchors bars to 10 on a 10–60 axis and to the lower limit on log axes. It cannot infer a ratio from the scale. | Check zero for new amount bars, one for declared log ratios, both endpoints for ranges and a warning on a clipped baseline. |
| VPD5 | VP4.4, VP8.3 · 16 | Curves span the observed range by default and can be extended. An extended fit has no verified automatic change of style at the data boundary. A midpoint outside the observed range raises a warning on the result sheet. No matching cue on the figure was found. | In d, stop at 8 h by default. On extension, distinguish the segment to 12 h on screen and in print. Mark an out-of-range EC50 on the figure that shows it. |
| VPD6 | VP1.2, VP4.3 · 6 | Two-group, paired and shared-control estimation plots exist in the graph gallery. Suggesting one from a result is deferred in the Statistical Philosophy backlog. By default, a two-group plot linked to an analysis with an analytic interval draws a bootstrap curve beside it. | In b, offer both within-day estimates and valid intervals first when analysed. Leave the descriptive view free of inferred results. Check that the curve and interval use one method. |
| VPD7 | VP7.3, VP8.1–VP8.4 · 15, 17 | The methods report, figure and accessible output have separate reporting obligations. Agreement after filtering and restyling remains unverified. | Reconcile the ten, eight and five counts in the VP8 check across all outputs. Verify that only the project or methods report needs the complete exclusion history. |
| VPD8 | VP1.2 · 9 | Nested graphs plot unit means and generate a line naming the units. The default graph leaves out the measurements within each unit. A flat column table has no record of nesting (SPD11). | For three cultures with 100 cells each, show three prominent summaries over 300 quieter points, or a density where the points cannot be read, and report *n* = 3. |
| VPD9 | VP4.3 · 6 | The pairwise dialog can show significant pairs only. The `graph.addComparisonBrackets` command has the same filter. Both are off by default. No count of the omitted comparisons was found on the figure. | Show 3 of 10 comparisons and check that the exported figure gives the count and its caption gives the selection rule. |
