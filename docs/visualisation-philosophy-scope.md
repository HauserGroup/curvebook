# R38 · From observations to a scientific figure

**Product scope.** The [R38 roadmap](ROADMAP.md#scientific-figures-and-comparisons-r38) assigns implementation and verification. The [Visualisation Philosophy](visualisation-philosophy.md) sets policy. The [issue log](visualisation-philosophy-issues.md) records evidence and outstanding checks. The [scientific figure contract](specs/03a-scientific-figure-contract.md) describes how to deliver the first examples. These are agreed product decisions. Delivery and verification remain pending unless recorded in the roadmap.

## 1. Product ambition

**Make the scientifically informative graph the easiest one to create.** A scientist should be able to paste three columns, choose Graph and get a figure worth sharing. No preliminary questionnaire, analysis or formatting pass. When the scientist asks a more specific question, CurveBook should make the next comparison just as easy to reach.

1. **Show the evidence first.** Start a table graph with the observations and their known relationships. Start a comparison result with the estimated effect, its uncertainty and the observations that support it. Keep the numerical test result and the full comparison family within reach.
2. **Let scientists change the question without rebuilding the graph.** Offer a direct route from two selected response series to their difference, from a fitted result to its residuals, and from an estimate back to its contributing observations.
3. **Design the first figure at publication size.** At 89 mm, the ordinary graph should already have legible type, restrained guides, intelligible intervals and a usable factual caption. Judge the exported page before asking scientists to fix it.
4. **Make transparent reporting save work.** Change an exclusion once. After recalculation the estimate, caption, accessible values and methods account should agree without retyping a count or copying a result. Preserve the scientist's interpretation for review.

### The flagship experience

A scientist has measured three dishes on each of six days. Looking at the three treatment groups, they see considerable overlap. Connecting dishes from the same day reveals something else. Both drugs exceeded Control on every day.

With the days identified as blocks, graphing the table should show those links immediately. Running the analysis creates no graph. When the scientist chooses Graph Result on an eligible comparison, open the estimation view by default with the same observations alongside both estimated differences and their intervals. Keep a direct route to familiar graph types. The scientist can follow each estimate back to the days that contributed. A reader can recover the comparison from a printed figure and caption or through a screen reader.

### VP2 · Explore the comparison from the current graph

Select two response series and choose **Show difference**. Keep the curves in view and align a difference panel beneath them. At 4 nM the scientist can move from the +25 percentage-point gap to the two values behind it, 60% and 35%. Reverse the subtraction and the gap changes sign. Return to the original graph with the same dose selected, or keep the linked view for publication.

This is the first new exploration workflow to build. Make it available from the selection and by keyboard. A person plotting three unrelated columns should encounter no extra step, permanent comparison toolbar or unsolicited panel.

The active quantity, declared relationships and selected result provide the context. Keep the graph gallery available. Never infer the research question from a pattern in the values or run a test to populate a graph.

| Starting point | First view | What to keep within reach |
|---|---|---|
| Continuous group table | Individual observations, mean crossbars and default 95% confidence intervals where appropriate | Distribution, summary and exact values. Respect small groups, explicit choices and summary-only inputs. |
| Paired, blocked or nested observations | Links within declared sets, or prominent unit summaries with quieter measurements | Unmatched observations, membership and missing partners |
| Two-group, paired or shared-control result | Supporting observations and the selected contrasts with their own intervals | Descriptive view, all comparisons and a forest plot for larger families |
| Selected response difference | Aligned responses and A minus B at matched doses, with a zero reference | Exact responses, units and unmatched doses |
| Relative potency result | Model estimate and interval with the reference identified | Curves, observations, fit restrictions and diagnostics |
| Fit assessment | Observations, fit and relevant diagnostics | Residuals, exclusions, support and band definitions |

A few exact values may read best in a table. Retain the existing parts-of-whole default. For direct magnitude comparisons favour aligned positions. Preserve natural factor order unless the scientist asks for ranking. Use one order across panels even when ranks reverse. Separate competing comparisons only when the split helps at publication size.

### How far the evidence takes us

For each consequential default, record the problem, evidence and its limits, CurveBook's choice, a reasonable alternative and the check that could change the decision. Use the [evidence ledger](visualisation-philosophy-sources.md) for sources. The following distinctions guide review.

| Basis | Position and limit | Alternative and check |
|---|---|---|
| Scientific requirement | An interval belongs to the quantity and method that produced it. A response gap cannot establish relative potency. | Where a linked estimate is absent, show the observed comparison alone. Verify that a graph cannot borrow another result's interval. |
| Evidence-informed preference | Prefer aligned position for direct magnitude comparisons. [Cleveland and McGill](visualisation-philosophy-sources.md#cleveland--mcgill-1984) tested specific two-value judgements. Their experiments do not settle every task or layout. | Offer a table for exact lookup. Inspect aligned and split views at final size with crossing curves. |
| CurveBook judgement | Lead with estimation for a selected contrast. [Ho and colleagues](visualisation-philosophy-sources.md#ho-tumkaya-aryal-choi--claridge-chang-2019) illustrate the display without a controlled comprehension study. | Keep the descriptive view directly available. Check that either route preserves the same observations and that the result view identifies the effect, direction and precision. |

The linked preview is a product commitment. Test its placement against the clarity of the comparison, ease of return and the ordinary graphing path.

### Opinionated, unobtrusive guidance

When a legitimate choice obscures a comparison, offer one relevant suggestion in the inspector. For example, on a summary bar graph with raw observations available, offer “Show individual points to see the spread within each group.” Explain the benefit, let the scientist preview it and apply it only on request. Respect dismissal across redraws and revisits while the relevant conditions remain unchanged. No modal, automatic change or competing message on figure paper.

Keep this advice distinct from a warning about undrawable data and from qualifications required to read a mark. Dismissing advice cannot hide a comparison count or remove an extrapolation cue.

Keep study design optional and reusable. The scientist may declare allocation, blocks, pairing, nesting, technical repeats, independent replication, quantities and normalisation references on a table. New compatible graphs and analyses use these facts. Changes never silently revise a completed analysis.

## 2. What belongs where

| Surface | Reader task | Proposed behaviour |
|---|---|---|
| Figure | Read the marks | Keep units, breaks, status changes, extrapolation boundaries and subset counts visible. Give the main comparison visual priority. |
| Caption | Interpret the comparison | Generate relevant facts about design, independent replication, uncertainty, selected tests, transformations and omissions. Preserve the author's interpretation separately. |
| Accessible description and table | Recover the figure and caption without seeing them | Give an overview, scales, signed comparisons and qualifications, then exact values with units, relationships and status. Explain an empty result. |
| Methods report | Reproduce the analysis | Retain settings, methods, version and exclusion history. Include display details only for a specified figure when available. |
| Inspector | Check a decision or change it | Follow sources, inspect defaults, review edited captions and resolve missing information. Keep optional advice quiet and dismissible. |

**One scene per composition.** Keep labels by default across screen and export. An author may choose a previewed composition with a visible caption carrying duplicate labels. The exported scene must match that preview. See the [output contexts](specs/03a-scientific-figure-contract.md#6-output-contexts-and-the-shared-scene).

For every addition, identify the misunderstanding it prevents. Remove it in review and try the same reader task again. If the task remains equally accurate, clear and accessible, leave it out. A skipped value needs an explanation even when removing the warning makes the page look cleaner.

## 3. Four workflows in review order

Use the [worked comparisons](visualisation-philosophy.md#5-worked-comparisons) as shared inputs. Start each check with a question and a known answer. By the end of Phase 2, exercise entry, graph creation, a consequential edit, save and reopen, standalone and captioned export, and recovery through assistive technology. These are acceptance targets, not product test results.

### Workflow 1 · Why are only five points visible?

Record ten responses. Hide two exclusions. Fit eight on the original response scale, then display on log Y. Three fitted responses are non-positive. Five measured points remain visible. Show the reasons and counts. Return to linear Y and recover eight points with an unchanged fit.

> **Illustrative caption for the visibility case**
>
> Ten responses were recorded. Two were excluded and hidden. The fit used eight responses, including three that cannot appear on the logarithmic response axis. Five points are visible.

Restyle and resize the figure. Check that the calculation, selection and support survive. Repeat with two fits using different subsets so that a single graph-wide count would give the wrong answer.

### Workflow 2 · At which observed dose is the response gap largest?

Use example c without fitting a model. From an accessible export alone, locate 4 nM and recover A = 60%, B = 35% and A minus B = +25 percentage points. Reverse the comparison and check −25 percentage points. Verify that the table names both series and the subtraction order. The gap says nothing about relative potency. Run this accessible lookup before building the dedicated plot. In Phase 2, repeat it from the linked difference preview and follow the gap back to both source values using the keyboard.

### Workflow 3 · How much variation is there within and between cultures?

Use neutral identifiers G1, G2 and G3. Declare three independent cultures with 100 cells each. Give three culture summaries priority over 300 quieter measurements. Identify each cell's culture without relying on colour alone. The default descriptive group interval is omitted at *n* = 3. Preserve a deliberately chosen interval and explain what it measures.

> **Illustrative caption**
>
> Small points show individual cells grouped by culture. Large points show the three culture means. Each culture contributed 100 cells. The independent sample size was three cultures.

At reduced size, compare the point view with a per-culture density or count display. Require reproducible switching criteria, visible disclosure of aggregation and continued access to all cell assignments before enabling automatic replacement. Check ties and small clusters. Remove the unit name and check “unspecified” in the editor. Remove the independence declaration separately and check that three structural groups no longer justify a claim of independent replication.

### Workflow 4 · Does each drug exceed its same-day control?

Use example b with explicit day identifiers. Run a one-way randomised-block analysis with listwise deletion of incomplete days and both drug-minus-Control contrasts. Repeat the exclusion check with a mixed model retaining available measurements. The dish receives treatment. Each drug has six independent within-day differences from Control. Keep the descriptive view free of inferred effects until the scientist selects an analysis result.

The result view should retain all six paths and show estimated contrasts of +2.5 and +4.5 response units for the balanced example. Take intervals, coverage and method from the linked result. A reader should be able to answer both “How often?” and “By how much?”

> **Illustrative caption opening**
>
> Each line joins three dishes measured on the same day. Across six days, the mean within-day difference from Control was +2.5 units for Drug 1 and +4.5 units for Drug 2.

Complete the caption from the selected analysis. Identify interval level and coverage, and give numeric *P* values and adjustments for featured tests. Do not invent interval limits for this illustration.

| Change one thing | Evidence the figure must preserve |
|---|---|
| Shuffle records while retaining day and treatment identifiers | Same linked dishes, daily differences and estimates |
| Exchange the day assignments of two unequal Drug 1 values | Changed paths and daily differences despite unchanged group means and mean differences |
| Add one unit to every Drug 1 value | Every Drug 1 difference moves up exactly one. Drug 2 differences stay fixed. |
| Exclude one dish | Retain six recorded days. Show the broken link and remaining observations. A complete-block analysis uses five complete blocks. The mixed model retains 17 dishes across six days. Verify each against its own result. |
| Undo the exclusion and reopen | Restore the correct result links, counts, generated text and author edits |

**Asymmetric control for interval identity.** Keep example b as the teaching case. For a second run use the same six controls (5, 8, 11, 14, 17, 20) and Drug 1 differences (2, 3, 2, 3, 2, 3). Set Drug 2 minus Control to 1, 7, 3, 5, 2, 9 in day order. Both means remain +2.5 and +4.5. The sample variances of the paired differences are now 0.3 and 9.5.

For R38.37 run two explicitly selected paired *t* analyses at the same confidence level. With six pairs each, check SEs $\sqrt{0.3/6}$ and $\sqrt{9.5/6}$ and the corresponding marginal intervals with five df. Reverse display order and reorder records with IDs intact. An interval swapped between treatments must fail even if the estimates are correct.

For R38.15 repeat the blocked and mixed analyses. Remove only the day-six Drug 2 dish, then reorder days. Verify five complete blocks versus 17 available dishes. The separate paired controls retain six and five pairs respectively. Check each graph, caption and exact-value table against its own result. A pooled error model may give equal interval widths even when the paired variances differ.

### Separate checks for model support

1. **Extension.** Use example d. Stop the fitted line at eight hours by default. Extend it explicitly to twelve hours and distinguish the prediction of 26 there. Keep the sparse observations visible. Exclude the last input and verify the support boundary follows the refitted data.
2. **Midpoint.** Use a separate dose–response fit with a reported EC50 outside support. Mark it where shown and explain it in the caption. Keep poor plateau support in the fit assessment. Do not fade the curve.

## 4. Delivery sequence

### Phase 0 · Reconcile ten responses

Run workflow 1 with the [specified inputs](specs/03a-scientific-figure-contract.md#a-checkable-visibility-fixture). Record existing behaviour and untested paths separately. Resolve only the source selection, counting unit, fit membership, display reasons and caption facts this case needs. Agree the shared-scene rule and the stored form of an author edit. Check whether future measurement states can be added safely. Defer their representation to Phase 4.

**Exit when** changing the display scale changes visibility without changing the fit. Reconcile the figure, caption, accessible description, exact values and figure-specific methods account. Save the evidence for VPD7. Probe the dose gap next for VPD2 before adding any new export machinery.

### Phase 1 · Correct misleading marks

These changes can proceed alongside the first workflow. Preserve saved figures and distinguish necessary qualifications from optional advice.

| Work | Acceptance condition |
|---|---|
| Baselines and scales · VPD4 | New linear amount bars and filled areas include zero. Declared log ratios use one. Preserve both endpoints of ranges. Offer dots for log amounts. A manual 10–60 frame clips geometry without redefining zero. Warn and offer restoration without moving the limits. |
| Fit support · VPD5 | Use the predictor range actually fitted. Dash opt-in extensions or use a boundary tick or label when dashes identify series. Distinguish confidence and prediction bands. Pass both model-support checks. |
| Comparison families · VPD9 / SPD19 | Keep every result. Never select a subset by default. A subset figure says “3 of 10 comparisons shown”. Repeat with eight estimable of ten planned. Preserve the actual test set when the display changes. Verify the rule and denominator in R38.14 before 1.0. Test filtering, no selected comparisons and unavailable family size. Never guess a denominator. |
| Uncertainty · FD24 / FD25 | Name each series' measure, level and whisker rule. Distinguish variation from uncertainty. Flag unlabelled saved figures in export preflight without redrawing them. |
| Known bounds · VP8.7 | Verify that smoothed densities stay inside declared support. Check mass near the boundary and retain the observations. Never impose bounds based on the sample extrema. |

### Phase 2 · Complete the four workflows

Prove visibility first. Deliver the blocked result and nested display before 1.0. The dose-gap preview and full cross-output review follow in 1.x. Deliver the workflows through desktop and headless paths, including generated and edited captions, accessible values, methods reporting, standalone PNG and SVG, and a DOCX with visible caption. Before 1.0 check DOCX reading order and the PNG, SVG and PDF companions with a screen reader under the [export contract](specs/03a-scientific-figure-contract.md#minimum-export-evidence-for-r3814-before-10). Record the application and version. Include a detached image and an edited caption missing an interval definition. Both must still identify the interval.

**Exit when** all four workflows pass the review in section 5. Close VPD9 only after exported captions explain manual and filtered selections, including any threshold, and the count remains on the figure. Document unsupported combinations before extending the model.

### Phase 3 · Extend VP2 to related scientific questions

Use the same route from selection to comparison, supporting values and back. Expand only where the [comparison rules](specs/03a-scientific-figure-contract.md#comparison-actions-and-their-limits) are met.

| Scientist asks | Direct action | Evidence of success |
|---|---|---|
| How much larger is A than B? | Show difference or, for suitable quantities, show ratio | The reference, units and direction are explicit. Switching views preserves the selected dose and exposes unavailable values. |
| Does the model describe these observations? | Inspect residuals from the selected fit | Selecting a residual identifies its observation and fit. Returning restores the same point. |
| How do the fitted responses compare? | Open an available comparison result, such as relative potency | The named estimate, reference and uncertainty come from that result. If it is missing, offer the relevant analysis setup for the scientist to review. |
| Which observations support this contrast? | Inspect contributing observations | Identify the included pairs or blocks and explain incomplete sets. If only totals exist, state that limit. |

Keep familiar graph types directly accessible in the gallery. Never rank possible comparisons by effect size or statistical significance.

#### Applying the same choices across outputs

- Offer estimation views from supported results. Distinguish marginal and simultaneous intervals. Give reasons for unavailable intervals. Use a sampling distribution only when it represents the same method and estimand. Keep the observed median change distinct from a signed-rank Hodges–Lehmann estimate, its interval and symmetry assumption.
- Keep the shared X axis, gaps and signed units from the preview in the saved figure. Label any explicitly requested interpolation separately.
- Compose panel captions in final reading order, respecting explicit letters. Share ranges, transforms and spans for comparable quantities. Flag intentional differences. Preserve group identity across missing groups, reordered panels and reversed rankings.
- Extend descriptions and caption export to layouts, PDF, slides, clipboard, sidecars and headless clients. Record supported capabilities per format. Test companion tables and reading order independently of file metadata.

### Phase 4 · Preserve measurement status

Proceed independently once the storage decision is understood. Round-trip two distinct detection limits, a measured zero, a blank, a missed scheduled visit, an irregular interval and an imputed value. Preserve literal text on import. Disclose losses before using a format that cannot carry the distinctions.

Show direction at each reported bound. Keep missed visits distinct from unscheduled gaps. Break observed lines at absent values and label imputed series separately. Preserve survival censoring separately from events. Analyses must account for unsupported observations and prevent silent substitution. Specialist censored-data estimators remain under SPA27.

### Phase 5 · Extend navigation and refine presentation

Support keyboard and screen-reader travel from overview through panel, series and group to observation, back to the same parent and on to the source table. Preserve focus across updates or explain when the selected item disappeared.

Check single-series category shapes against overlapping series, direct labels and legend order at crossings, horizontal alternatives for long labels, and histogram bin width in data units. Test equal physical distance per unit inside unequal-span identity plots. Check each diverging arm, balance, sign recovery, missing values and key reversal. Retain sequential direction. Track optimal leaf ordering under R40.51. Bring any proposal for universal grid spacing or a new palette direction to [Figure Design](figure-design.md) with print evidence.

## 5. Review every delivery

### Protect five everyday tasks

Record the current workflow before changing it. Compare required actions, interruptions and manual corrections under the same conditions. Treat an extra required step on the ordinary path as a regression to resolve.

| Task | Acceptance check |
|---|---|
| First graph | Paste three columns and graph them. No study-design prompt, unsolicited test, recommendation to dismiss or required setup. |
| Familiar graph | Choose a conventional bar or dot view directly in the gallery. Preserve the chosen summary and uncertainty. Return without losing edits. |
| Scientific comparison | From two eligible series, reach the matched difference in one action after selection. Inspect both source values and return without creating a sheet. |
| Publication | Export the ordinary fixture at 89 mm without manually resizing labels, repairing overlaps or retyping a generated interval definition. |
| Returning scientist | Reopen a kept comparison. Recover its direction, source selection, analysis if any and author edits. Follow a changed input through recalculation and undo. |

### Scientific and visual checks

| Permanent check | Evidence to collect |
|---|---|
| Ordinary graph | Three columns, no analysis or setup prompts. Check small and mixed group sizes, interval explanations and a quiet default canvas. |
| Example a | Two means of 10 with similar spread. Can the reader distinguish two clusters from four central observations? |
| Example c · VPD2 | Without the project, find the largest observed gap at 4 nM, recover 60% and 35%, and report +25 percentage points. Reverse subtraction and check the sign. Two curves five units apart give a flat +5. |
| Workflows 1, 3, 4 and model support · VPD1, VPD5–8 | Compare source membership, reported estimates, marks, caption, exact values and methods. Check empty, summary-only, stale and filtered inputs. |
| Publication review | Inspect 89 mm figures and reduced layouts in colour, greyscale and simulated colour-vision deficiencies. Include dense ties, long translated labels, crossing curves and mixed intervals. Report what cannot be followed. |
| Compatibility | Reopen prior LegacyV1 and UnifiedV1 graphs and layouts, save and reopen again. Check unchanged valid geometry and analytical choices under fixed conditions. Pair an invalid live mark with an unaffected figure and frozen snapshot under F2.11. Exercise explicit upgrades separately. |

Keep numerical tests, visual inspection and actual assistive-technology checks separate. For each record the input, action, expected answer, observed answer, environment and remaining limits. A scene test cannot establish legibility. An internal review cannot establish ease of use for the wider population.

## 6. Release commitments

**Before 1.0**, deliver the scientific figure contract, observation accounting, essential mark corrections, reusable study and quantity declarations, generated and edited captions, accessible descriptions and exact values, and estimation-first result workflows. Prove the blocked example first, then paired and independent tests, complete comparison families, nested unit displays, diagnostic views and publication controls under [spec 03](specs/03-scientific-figure-essentials.md). Verify the first graph at publication size. Settle storage and older-reader implications for study design and captions, and check future compatibility for detection limits before rc.1 under [R14.9](ROADMAP.md#r149-10-stability-freeze-desktop-triage-and-release-candidate-soak-10-gate).

**Through 1.x**, extend comparison previews, inspector suggestions, nested and specialist workflows, advanced navigation, measurement status, layouts and export formats. The [roadmap](ROADMAP.md#scientific-figures-and-comparisons-r38) defines the release boundary. Phases group related work and can span releases.

R38 owns comparison disclosure (SPD19 / VPD9) and uncertainty labelling (FD24 / FD25). The [development plan](development-plan.md) assigns the other figure capabilities and keeps residual R24 work separate. The [statistical](statistical-philosophy.md), [figure](figure-design.md) and [interaction](design-philosophy.md) specifications retain their respective rules.
