# CurveBook Visualisation Philosophy

**Scope.** This document governs how CurveBook communicates a scientific comparison in a figure, its caption and its accessible description. The study design identifies the experimental unit. The question and analysis determine what is estimated and how uncertainty is calculated. [Figure Design](figure-design.md) sets the drawing rules. [Design Philosophy](design-philosophy.md) governs how scientists build and inspect figures.

A **graph** is a single plot. A **figure** is the drawn graphic, including its panels and any **legend** (the key to its marks). The **caption** is the accompanying text.

## 1. The philosophy

> **Opinionated, and we show our work.** CurveBook makes deliberate choices about statistics, figures and the interface. It makes consequential defaults visible, gives scientists defensible alternatives, shows how results were produced, and states both the reasons and evidence limits behind its design decisions.

**Readers should be able to trace a scientific comparison back to the observations that support it.** What was measured? Which observations belong together? How much uncertainty surrounds the result? A figure should let readers answer those questions on screen, on paper and through a screen reader.

Consider the experiment in [Statistical Philosophy §1.1](statistical-philosophy.md#11-what-statistics-means-here). On each of six independent days, a scientist randomly assigns one dish to Control, one to Drug 1 and one to Drug 2. Each day forms a block. Suppose the baseline shifts from day to day. Three group means can hide a consistent treatment effect.

Draw one point per dish. Connect the three points from each day and explain in the caption that each line represents one day. [Example b](#5-worked-comparisons) shows how the links reveal a pattern that the unconnected points conceal.

When the scientist analyses the experiment, add a second panel. Show each drug's estimated difference from Control averaged over the six days, with its 95 % confidence interval (CI). Readers can then judge the direction, size and precision of each effect. The accessible description should convey the same comparisons.

### From exploration to publication

**During exploration**, a scientist might select a day to inspect its dishes, compare fits or open a residual plot. The display can be dense when the extra detail helps answer a question. Selections, exclusions and the range used for a fit should be easy to inspect.

**For publication**, readers need to judge the comparison from a static figure and its caption. Show the observations and uncertainty that bear on the question, including an inconclusive result. Explain any omission that changes how the figure reads. A reader cannot hover over a printed point to discover that it was excluded.

The first graph should already use legible type, restrained guides and a clear visual hierarchy. Preparing it for publication changes the presentation while preserving the analysis (VP8.2).

### What a CurveBook figure should do

Show how the observations belong together. Give the main comparison the most visual weight. Make uncertainty visible and distinguish evidence from assumptions. Judge the result at the size readers will see.

**Make the simplest figure that faithfully answers the scientific question.** Every mark, label, panel and annotation competes for the reader's attention. Include one when it materially improves interpretation. Supporting detail can stay available without occupying the figure. This restraint applies to every principle below. A requirement to record or report something does not by itself call for another mark on the graph (VP8.4).

[Exploration and communication](visualisation-philosophy-sources.md#gelman--unwin-2013) · [Evidence on minimalism](visualisation-philosophy-sources.md#franconeri-padilla-shah-zacks--hullman-2021) · [Publication practice](visualisation-philosophy-sources.md#wilke-2019)

## 2. When CurveBook takes a position

Apply the [Design Philosophy's test for taking a position](design-philosophy.md#2-taking-a-position-and-showing-our-work). Where informed scientists could reasonably disagree, explain why CurveBook favours one default and when another choice serves the question better.

- **Correctness.** CurveBook is responsible for every value, label and relationship it generates. A hidden observation still counts if it entered the fit. Decline a request that cannot be represented faithfully and explain why.
- **Scientific defaults.** Start with the study design and the question. By default, a bar showing an amount on a linear scale starts at zero. If an author hides that baseline, CurveBook should warn about the lost reference and suggest dots. The warning should be dismissible without changing the chosen range (VP3.1, VPD4).
- **Presentation.** Authors control appearance and interpretation. Respect ordinary preferences without interrupting the work. Preserve saved figures (F2.11). A style change cannot turn a standard deviation (SD) into a CI.

### What should change when the data change?

For a given question, test a figure by changing one thing at a time. In the six-day experiment, the question is whether each drug's response exceeds its same-day Control.

1. **Keep the evidence fixed.** Shuffle the rows while retaining day and treatment identifiers. The same dishes should remain linked and the estimated differences should stay put.
2. **Change the evidence.** Exchange the day assignments of two unequal Drug 1 responses. The group mean and average difference from Control stay fixed, but the daily differences change. A view of the averages alone would conceal that change.
3. **Check the direction and size.** Add one response unit to every Drug 1 value. Each Drug 1 minus Control difference should increase by exactly one unit. Drug 2 minus Control should stay fixed.

These checks apply [Kindlmann & Scheidegger's framework](visualisation-philosophy-sources.md#kindlmann--scheidegger-2014) to a particular comparison. Row order matters when it defines the pairing or sequence. In that case, reordering rows can change the evidence.

### What can we remove?

The checks above change the inputs. This one changes the display. Remove a mark, annotation or panel. If the scientific comparison remains equally clear, accurate and accessible, leave it out. Judge this as a reader who does not know what was removed. A figure can look clearer without its exclusion note and still mislead.

Apply the same test to an ordinary graph made from a table. For three independent groups of continuous measurements, start with points, means, axes and labels. Add the default intervals for groups with more than three independent units (VP4.5). A scientist should be able to make this graph before running an analysis.

## 3. Principles

Each VP identifier is stable. Retired requirements keep their numbers. Following RFC 2119 and RFC 8174, **MUST** marks a requirement, **SHOULD** a default with defensible exceptions and **MAY** an option. Unqualified instructions in the numbered rules have the force of **SHOULD**. Defaults govern new figures. Author overrides leave integrity requirements for generated content in force. Each check illustrates one test. The [verification plan](visualisation-philosophy-issues.md#verification-plan) covers the full set.

### VP1 Show the data and the study design

A reader should be able to tell what a point represents and which observations contribute independent information.

- **VP1.1 Show individual observations.** New graphs of continuous group data SHOULD start with individual points, a mean crossbar and a 95 % CI, subject to the defaults for linked observations, nested data and small groups (SP2.2, VP1.2, VP1.5, VP4.5). Spread overlapping points along the category axis. When ties become too dense to count, show density or binned counts and retain access to observations. Report each group's sample size even with a density outline (VP8.4). Identify summary-only inputs.
- **VP1.2 Show pairs, blocks and trajectories.** Paired or blocked observations SHOULD stay linked. Show unmatched observations separately and identify which pairs entered the analysis. Show individual trajectories where legible. Connecting lines MUST break at missing, excluded or hidden measurements (F4.9). Where the schedule is known, distinguish a missed visit from a longer planned interval.
- **VP1.3 Match the estimate to the analysis.** A plotted result MUST show the quantity the analysis estimated. Any accompanying interval MUST refer to that same quantity. For paired data, the median of observed changes describes the sample. If a signed-rank analysis reports a Hodges–Lehmann estimate, label the median change and the Hodges–Lehmann estimate separately. Attach the interval to its estimate and state the symmetry assumption (SP8.3).
- **VP1.4 Use a table for exact values.** CurveBook SHOULD favour prose or a table when the reader needs a few precise numbers. Even four values can warrant a chart when the reader needs to compare their shares quickly.
- **VP1.5 Give independent units visual priority.** In nested studies, unit summaries SHOULD stand out above the measurements within each unit. A density or summary MAY replace those measurements when they are too crowded to read. If individual measurements are omitted, CurveBook MUST disclose the omission (VP8.4).
- **VP1.6 Identify the units.** CurveBook MUST distinguish the unit of allocation from the independent replication for the comparison where known. It MUST NOT infer independence from table layout. In the six-day experiment, each dish receives a treatment. Each drug has six independent within-day differences from Control.

**Check.** For three independent cultures with 100 cells each, verify three prominent unit summaries, *n* = 3 and the assignment of all 300 cells.

[Evidence on group summaries](visualisation-philosophy-sources.md#weissgerber-milic-winham--garovic-2015) · [Nested designs](visualisation-philosophy-sources.md#lord-velle-mullins--fritz-laylin-2020) · [Proportion comparisons](visualisation-philosophy-sources.md#spence--lewandowsky-1991)

### VP2 Make the main comparison easy to see

Start with what the scientist wants to compare. The table tells us which measurements are available. The question determines which comparison to put first.

The same dose–response table can support several views. To compare responses at each dose, plot the responses and their differences. To compare potency, show the model's relative potency estimate and interval (SP6.4). To check the fit, show residuals. The vertical gap between two curves cannot answer all three questions.

- **VP2.1 Align the values being compared.** Readers generally compare magnitudes more precisely by position on a shared scale than by angle or area. Prefer aligned dots or bars for comparisons across categories. Above the stated visibility threshold, bubble area MUST be proportional to magnitude. Encode sign separately, distinguish zero from missing values and disclose any minimum visible size in the key (F5.1). Pie charts can help readers compare combined shares of a single total. CurveBook's donut default for parts-of-whole tables is a house choice ([Figure Design §11](figure-design.md#11-recorded-decisions), decision 3).
- **VP2.2 Plot the gap when the gap is the question.** A constant vertical gap can appear narrower where the curves are steep. When the gap is the result of interest, the graph SHOULD show it directly against a zero line.
- **VP2.3 Preserve meaningful order.** Ordered factors SHOULD retain their natural sequence. For a ranking task, sort categories by the relevant measure. For repeated panels, choose one order for the comparison and keep it throughout.
- **VP2.4 Split a view when comparisons compete.** Each panel SHOULD give one comparison priority. Other comparisons MAY share the frame when that helps the reader, as in an interaction plot of several treatments over time. Observations and their estimated contrast belong together because they answer the same question. Use aligned panels if another variable obscures the main comparison. Splitting also has a cost, since readers must then search across panels. Check legibility as each variable is added. CurveBook MUST NOT add decorative depth or perspective that distorts magnitudes (V10.3, F5.2).
- **VP2.5 Start with the chosen quantity.** The first graph SHOULD show the quantity selected in the active table or analysis, whether a raw measurement, fold change or percentage of control. Keep other views easy to reach.

**Check.** For two rising curves five units apart, verify a horizontal difference line at +5 when subtracting the lower from the upper curve.

[Evidence on perceptual accuracy](visualisation-philosophy-sources.md#cleveland--mcgill-1984) · [Grouping](visualisation-philosophy-sources.md#franconeri-padilla-shah-zacks--hullman-2021) · [Linked views](visualisation-philosophy-sources.md#gelman--unwin-2013)

### VP3 Choose scales that preserve meaning

The meaning of the mark determines which distances matter.

- **VP3.1 Keep the baseline visible.** Linear bars and filled areas that show amounts SHOULD extend to zero. CurveBook SHOULD warn when an override hides the baseline and suggest dots. A range bar or interval shows two endpoints and MUST preserve both. Position plots MAY use a narrower range. Show the limits clearly and use common ranges for comparable panels.
- **VP3.2 Make ratios and units legible.** Positive ratios SHOULD use a logarithmic scale with the original values labelled. When bars are used for a known ratio, they SHOULD start at one. A logarithmic axis alone gives no evidence that the quantity is a ratio. For amounts spanning orders of magnitude, prefer dots to bars on a logarithmic scale. On a log dose axis, show zero separately with an axis break. The analysis MUST retain the exact zero (SP6.7).
- **VP3.3 Distinguish calculation from display.** Changing the display scale MUST preserve the observations used in the analysis, the estimate and its interval. If calculation uses transformed data, name the transformation and identify the units of the reported result.
- **VP3.4 Preserve relevant geometry.** Where equality or distance is the comparison, equal increments on both axes SHOULD occupy equal distances on the page. On comparable linear axes, a square plotting area achieves this only when both spans are equal. Elsewhere choose a frame that keeps the relevant variation legible.

**Check.** Plot 1 and 100 with their arithmetic mean. Switching to a log axis should still label the mean 50.5. A geometric mean of 10 requires a different calculation.

[Evidence on truncation](visualisation-philosophy-sources.md#correll-bertini--franconeri-2020) · [Scale geometry](visualisation-philosophy-sources.md#wilke-2019) · [Transformation stages](visualisation-philosophy-sources.md#wickham-2010)

### VP4 Distinguish variation from uncertainty

How much observations vary and how precisely an effect is estimated are different questions. Readers should be able to tell which one a mark answers.

- **VP4.1 Name the interval.** The legend or caption MUST identify the quantity, interval type and level where applicable. When series use different measures, identify each separately (F4.5, VP8.4).
- **VP4.2 Show what varies.** A mean can be estimated precisely even when individual outcomes vary widely. Pair its CI with observations or a distribution where available. To show what a new observation might be, use an appropriate prediction interval if the analysis provides one. A CI for the mean MUST NOT stand in for that interval. The same applies to a fitted curve: a confidence band shows uncertainty about the curve, a prediction band shows where new observations might fall. Name the one drawn (VP4.1). CurveBook MUST preserve asymmetric limits and identify unavailable uncertainty (SP1.1).
- **VP4.3 Show the comparison itself.** When an analysis supplies a two-group, paired or shared-control contrast, CurveBook SHOULD first offer a graph of the estimate and interval alongside the observations where available. This includes blocked and repeated-measures designs. Keep conventional graphs one choice away. A graph made from a table alone keeps the descriptive default (SP2.2).
- **VP4.4 Display model checks.** A fitted curve SHOULD show the supporting observations where available. Choose a diagnostic view suited to the question. For example, plot residuals against fitted values to look for systematic departures.
- **VP4.5 Keep small groups visible.** For each group with three or fewer independent units, a new descriptive graph SHOULD show points and a mean or median mark without an error bar. This display choice MUST preserve explicit choices, saved figures and any uncertainty reported for an inferential result (SP2.2). Technical repeats alone MUST NOT be presented as evidence of precision across independent experiments.
- **VP4.6 Show support for survival estimates.** Survival graphs MUST show the number at risk over time so readers can judge the support for the tail (SP1.1).
- **VP4.7 Identify the contrast.** State the direction and mark the reference value, usually zero for a difference or one for a ratio. Separate group intervals MUST NOT stand in for the contrast interval. A sampling distribution drawn beside an interval MUST come from the method that produced the interval. Identify marginal and simultaneous intervals where relevant. If an interval is unavailable, give the reason from the analysis.
- **VP4.8 Report tests numerically.** For each test result featured on the figure, CurveBook MUST give the numeric *P* value and any adjustment (VP8.4). Keep the full table of tests in the results. Stars, brackets and letter displays SHOULD be opt-in. Name the test and α when using them.
- **VP4.9 Account for the whole family.** For larger families, offer a graph of contrasts and intervals. Results MUST retain every comparison. When adding annotations, CurveBook MUST NOT select a subset by default. If the author annotates a subset, the figure MUST show the count, for example “3 of 10 comparisons shown”, and the caption MUST give the selection rule (SP8.6, VP8.4).

**Check.** For three matched pairs, check that the descriptive graph links the pairs and omits default group error bars. Compare the paired estimate and any valid interval with the analysis.

[Evidence on error bars](visualisation-philosophy-sources.md#cumming-fidler--vaux-2007) · [Judging individual outcomes](visualisation-philosophy-sources.md#hofman-goldstein--hullman-2020) · [Estimation graphics](visualisation-philosophy-sources.md#ho-tumkaya-aryal-choi--claridge-chang-2019) · [Model checks](visualisation-philosophy-sources.md#hullman--gelman-2021)

### VP5 Make colour and emphasis carry meaning

A reader should be able to follow a series or interpret a scale at publication size, including in greyscale.

- **VP5.1 Match colour to the data.** Give unordered groups comparable prominence. Sequential maps SHOULD progress consistently in lightness. F4.10 puts lighter colours at the high end by convention. Preserve the current direction of built-in maps. If the author reverses a scale, the key MUST follow. Diverging maps need a meaningful reference, with lightness changing monotonically along each arm and balanced across the two arms. Show the colour scale and distinguish missing values. Follow V10.1 and F4.10–F4.13 for specific palettes and direction.
- **VP5.2 Check the actual marks.** Colour SHOULD reinforce a group distinction that readers can also recover from position, labels, shape or line pattern. One additional cue is usually enough. Add another only when the marks remain hard to tell apart. Inspect the final figure in greyscale and under simulated colour-vision deficiencies. For a diverging map, give readers a way to recover which side of the reference a value occupies.
- **VP5.3 Give the comparison visual priority.** Guides SHOULD leave the main comparison easy to follow. A line joining matched observations can itself carry the main result.
- **VP5.4 Adapt markers to crowding.** Small groups SHOULD start with simple filled points. Where marks overlap, consider open symbols, transparency or binning. Use distinct marker shapes for series that share the same space. Categories within one series MAY share a shape when position identifies them. Distinct series retain the shape cycle (F4.7).

**Check.** Print a multi-series figure in greyscale at column width. Trace each series through a crossing using its labels or line pattern.

[Evidence on colour maps](visualisation-philosophy-sources.md#crameri-shephard--heron-2020) · [Palette design](visualisation-philosophy-sources.md#zeileis-hornik--murrell-2009) · [Visual emphasis](visualisation-philosophy-sources.md#ajani-et-al-2021) · [Marker decisions](visualisation-philosophy-sources.md#decision-log)

### VP6 Keep comparisons consistent across panels

Readers carry what they learn in one panel to the next. Make that expectation reliable.

- **VP6.1 Share comparable scales.** Panels comparing the same quantity in the same units SHOULD share a range, transformation and plotting span. Flag different ranges clearly. Keep group order, colours and symbols consistent even when panels show different quantities.
- **VP6.2 Provide reference marks that help.** Figures MAY use light gridlines for comparisons across panels or an identity line for two measurements of the same quantity. Keep guides sparse so readers can follow the curve.
- **VP6.3 Label where readers look.** Labels SHOULD sit beside marks when space allows. Otherwise order the legend to match the display. For long category names, consider turning the plot horizontally. Check legibility at final size.
- **VP6.4 Keep the figure and caption in agreement.** CurveBook MUST generate factual caption text from the figure and linked results. In the editable caption, mark missing details as “unspecified”. Authors can supply or remove optional labels such as the experimental unit (SP10.4). The project and inspector MUST distinguish author edits from generated text. Generated text MUST avoid causal claims. The scientist owns the final caption and interpretation. In [example d](#5-worked-comparisons), the caption explains the line change at the last measured time.

**Check.** Reverse the rank of the group means in the second panel. Verify that treatment positions and symbols stay fixed.

[Evidence on panels and labels](visualisation-philosophy-sources.md#wilke-2019) · [Reference grids](visualisation-philosophy-sources.md#cleveland-1993) · [Charts and captions](visualisation-philosophy-sources.md#kim-setlur--agrawala-2021)

### VP7 Preserve meaning across outputs

The graph, its accessible description and the exported figure should agree about what was observed, what entered the analysis and what was estimated.

- **VP7.1 Preserve the figure specification.** Record the data selection, transformations, mappings, scales and placement settings separately from styling. With the same inputs, version, fonts and settings, jitter and beeswarm placement MUST repeat exactly (F4.2). The rest of the layout SHOULD also reproduce. Check raster pixels only under fixed rendering conditions.
- **VP7.2 Explain consequential defaults.** Make choices such as histogram bin width visible in data units. Keep design advice brief and dismissible. A warning that a value could not be drawn MUST remain distinguishable from optional styling advice (F4.3, F5.10).
- **VP7.3 Make the evidence accessible to screen readers.** CurveBook MUST provide a short description of the graph, its scales and the main numerical comparisons, with a table for exact values. In interactive views, screen-reader users SHOULD be able to move from the overview to a series, group or observation and return without losing their place. Keep exclusions and transformations consistent across views. Explain an empty result.

**Check.** Using a screen reader, find the largest response gap in example c, inspect both responses there and return to the overview. Verify 60 % minus 35 % at 4 nM, a gap of +25 percentage points.

[Evidence on accessible descriptions](visualisation-philosophy-sources.md#lundgard--satyanarayan-2022) · [Screen-reader navigation](visualisation-philosophy-sources.md#zong-et-al-2022) · [Repeatability](visualisation-philosophy-sources.md#wilke-2019) · [Defaults](visualisation-philosophy-sources.md#wickham-2010)

### VP8 Preserve the relationship between data, analysis and display

A reader should be able to tell what was measured, what entered each analysis and what the figure shows. Those sets can differ. An excluded point may still be visible, and a value that cannot be drawn may still contribute to a fit.

- **VP8.1 Account for omissions.** Distinguish missing measurements, exclusions and filters from values clipped by the frame or outside a scale's domain. CurveBook MUST account for differences that affect interpretation, giving counts and reasons where known (VP8.4). It MUST preserve reported bounds such as “below 2 ng/mL”. CurveBook MUST NOT present a substituted value, including zero, as an observation when a measurement is missing or censored. Survival curves SHOULD distinguish censored times from events.
- **VP8.2 Trace derived quantities to their source.** A generated summary, curve or label MUST remain traceable to the source observations or supplied summaries, transformations and analysis available in the project. Restyling MUST preserve the selection, analysis and links to results. Record a change of selection separately. Distinguish author annotations from generated results (F4.6).
- **VP8.3 Distinguish observation from inference.** Readers MUST be able to distinguish measurements from fitted, interpolated, extrapolated and simulated values. Imputed values MUST be labelled separately and leave gaps in the series of observations.
- **VP8.4 Put context where the reader needs it.** Use the three levels below. When a mark's status changes how it is read, the figure MUST signal that status at the mark and the caption MUST explain it. Generate the caption separately from the canvas and make it easy to export alongside the figure.

  | Level | What it MUST convey | Examples |
  |---|---|---|
  | Figure | What readers need to read the marks correctly | Units, an axis break, the start of extrapolation, comparisons shown out of the full family |
  | Caption | What readers need to interpret the comparison | Independent sample size *n* per group, experimental unit when supplied, interval type and level, featured tests with numeric *P* values and adjustments, selection rule, omitted measurements and consequential transformations |
  | Methods report | What readers need to reproduce the analysis | Settings, software version, the full record of exclusions |

  The legend MAY carry sample sizes and interval definitions in place of the caption. The caption MUST still explain any selection of comparisons (VP4.9). If the caption does not accompany an export, CurveBook MUST keep the essential context on the figure, including generated interval labels (F4.5). Accessible descriptions MUST preserve the information in both figure and caption.

- **VP8.5 Identify the reference for normalisation.** A normalised graph MUST identify the reference, such as the control mean, and say whether it affected the calculation or only the display. Normalising the display MUST leave the fit unchanged (SP6.4).
- **VP8.6 Mark the limits of a fit.** A new fitted curve SHOULD span only the predictor range used in the fit. Extension SHOULD be opt-in. Mark the boundary as required by VP8.4, normally with a dashed extension. If dashes identify a series, use a tick or label. Flag an extrapolated midpoint where it appears and report a poorly supported plateau with the fit (SP6.3). Keep poorly supported segments at the curve's usual stroke width and opacity. Show the supporting observations. Fading the curve could imply a measured degree of confidence.
- **VP8.7 Respect known bounds.** A smoothed distribution SHOULD stay within the possible range of the quantity, such as zero to one for a proportion.

**Check.** Ten responses were recorded. Two were excluded and hidden. Three of the eight used in the fit are non-positive and cannot appear on the log response axis. Check the exported figure and caption for five visible points, eight fitted observations, ten records and both reasons for omission.

[Missing values](visualisation-philosophy-sources.md#song--szafir-2019) · [Detection limits](visualisation-philosophy-sources.md#helsel-2006) · [Grounds for VP8](visualisation-philosophy-sources.md#curvebooks-own-choices)

## 4. Where the rules live

Use this philosophy to decide what readers need to learn from the figure. Follow the owning specification for each decision below. If a drawing convention prevents accurate reporting, resolve the conflict in Figure Design before changing a default. Preserve existing saved figures (F2.11).

- [Statistical Philosophy](statistical-philosophy.md) governs scientific quantities, analysis and reporting obligations.
- [Figure Design](figure-design.md) and [Design Language §10](design-language.md#10-figures-and-data-colour) govern drawing, colour and verification.
- [Design Philosophy](design-philosophy.md) and [Interface Design](interface-design.md) govern interaction and accessibility in the application.
- [Graphing and layouts](implementation/graphing-and-layouts.md) describes the rendering pipeline.

The [evidence ledger](visualisation-philosophy-sources.md) distinguishes published findings from [CurveBook's own choices](visualisation-philosophy-sources.md#curvebooks-own-choices). The [issue log](visualisation-philosophy-issues.md) tracks implementation and verification. Neither sets policy.

## 5. Worked comparisons

Each row compares two views of the same data. The left panels illustrate what a display can hide. The values are synthetic. Responses in **a**, **b** and **d** use arbitrary units (a.u.). These examples illustrate how to read a display. They make no inferential claims.

![Four pairs of plots. Equal means conceal distinct distributions. Linking by day reveals consistent increases. The largest dose-specific gap is at 4 nM. A dashed line marks extrapolation beyond 8 hours.](images/visualisation-comparisons.svg)

**a. What does the mean response hide?** Both groups have six observations, mean 10 and sample SD about 3.29. On the left, the whiskers extend one SD either side of the mean. On the right, the points reveal two clusters in group 1 (7, 7, 7, 13, 13, 13) and four values near the centre in group 2 (5, 9, 9, 11, 11, 15). Horizontal offsets separate ties (VP1.1, VP4.1).

**b. Does each drug exceed its same-day control?** In day order the Control responses are 5, 8, 11, 14, 17 and 20. Drug 1 adds 2 on odd days and 3 on even days. Drug 2 adds 4 and 5 respectively. The three groups overlap, yet both differences are positive on all six days. Each line connects three dishes measured on one day. The mean differences from Control are +2.5 units for Drug 1 and +4.5 for Drug 2. An analysis of the blocked experiment would supply the intervals for a separate contrast panel (VP1.2, VP4.3).

**c. Where is the response gap largest?** The largest observed gap is at 4 nM. A exceeds B by 25 percentage points there. Lines connect sampled doses. Relative potency requires a fitted model (VP2.2, VP3.2).

| Dose (nM) | Response A (%) | Response B (%) | A minus B (percentage points) |
|---:|---:|---:|---:|
| 1 | 15 | 5 | 10 |
| 2 | 30 | 15 | 15 |
| 4 | 60 | 35 | 25 |
| 8 | 80 | 65 | 15 |
| 16 | 95 | 85 | 10 |

**d. Where do measurements end?** The responses at 1, 2, 3, 4 and 8 hours are 5, 4, 9, 10 and 18. The least-squares line has intercept 2 and slope 2 units per hour. Adding the observations reveals the four-hour gap before the last measurement. The solid line ends at 8 hours. The dashed extension reaches 26 at 12 hours, a prediction beyond the observed time range (VP4.4, VP6.4, VP8.6).

## 6. Known deviations

These entries describe gaps identified by source review against `origin/main` at `a1371c443`. The [issue log](visualisation-philosophy-issues.md#verification-plan) keeps unverified checks separate. Identifiers remain stable when an entry moves or closes.

| ID | Principles and issues | Observed gap | What would close the gap |
|---|---|---|---|
| VPD1 | VP4.1, VP6.4, VP8.4 · 9, 17 | Layouts accept author text and result links. SPD11 records that the experimental unit is unavailable. No separate generated caption for a graph was found. Generated lines, such as the one naming nested units, are drawn on the figure and should stay there until a caption can carry them. | Generate a caption for a nested example. Verify the unit, counts and interval against the study record, then remove the unit and verify “unspecified” in the editable caption. |
| VPD3 | VP1.2, VP8.1 · 14 | A blank cell alone cannot encode a reported bound or an expected visit. No complete path from input to figure was identified for either. | Round-trip two distinct detection limits and a missed visit. Keep all three distinct from measured values and unscheduled times. |
| VPD4 | VP3.1, VP3.2 · 5 | The renderer anchors bars to 10 on a 10–60 axis and to the lower limit on log axes. It cannot infer a ratio from the scale. | Check zero for new amount bars, one for declared log ratios, both endpoints for ranges and a warning on a clipped baseline. |
| VPD5 | VP4.4, VP8.6 · 16 | Curves span the observed range by default and can be extended. An extended fit has no verified automatic change of style at the data boundary. A midpoint outside the observed range raises a warning on the result sheet. No matching cue on the figure was found. | In d, stop at 8 h by default. On extension, distinguish the segment to 12 h on screen and in print. Mark an out-of-range half-maximal effective concentration (EC50) on the figure that shows it. |
| VPD6 | VP1.2, VP4.3, VP4.7 · 6 | Two-group, paired and shared-control estimation plots exist in the graph gallery. Suggesting one from a result is deferred in the Statistical Philosophy backlog. The two-group renderer already skips the bootstrap curve for an ordinary linked analytic mean interval. | In b, offer both within-day estimates and valid intervals first when analysed. Leave the descriptive view free of inferred results. Check that the curve and interval use one method. |
| VPD8 | VP1.5, VP1.6 · 9 | Nested graphs plot unit means and generate a line naming the units. The default graph leaves out the measurements within each unit. A flat column table has no record of nesting (SPD11). | For three cultures with 100 cells each, show three prominent summaries over 300 quieter points, or a density where the points cannot be read, and report *n* = 3. |

VPD2 and VPD7 are [verification tasks](visualisation-philosophy-issues.md#verification-tasks). VPD9 tracks the same disclosure gap as [SPD19](statistical-philosophy.md#5-deviations). See VP4.9 and [issue 18](visualisation-philosophy-issues.md#resolved-or-already-aligned).
