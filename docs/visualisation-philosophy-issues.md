# Visualisation philosophy issue log

> [!CAUTION]
> **DRAFT — DO NOT REFERENCE AS POLICY.**
> This log compares proposals with existing specifications. Agents and contributors MUST NOT implement changes directly from it. Scope any proposed change as an issue or roadmap task first.

The initial review on 2026-12-27 compared the [draft principles](visualisation-philosophy.md) with [Figure Design](figure-design.md) and [Design Language §10](design-language.md#10-figures-and-data-colour) on the branch at `8e7a7910a`. The final draft review of VP1–VP8 uses `origin/main` at `1dbb1d0c8` (2026-12-27). The branch still contains earlier versions of some specifications. A gap in a specification alone does not establish a product defect. Item numbers stay stable as their status changes.

## Comparison with existing specifications

| Specification | What already agrees | Where to follow up |
|---|---|---|
| [Statistical Philosophy](statistical-philosophy.md) | SP1–SP3 define what to estimate, uncertainty and experimental units. SP5, SP6 and SP8 govern omissions, model support and the record of what ran. | Keep these decisions with the analysis. Issues 6, 9 and 14–16 concern their presentation. |
| [Figure Design](figure-design.md) | F4.3, F4.6 and F4.9 cover warnings, generated labels and gaps. F2.11 protects saved figures. | Resolve the scope of F4.7 under issue 2 and the stronger caption requirement under issue 17. Preserve existing saved layouts in any future change. |
| [Design Language §10](design-language.md#10-figures-and-data-colour) | V10.1 and F4.10 govern palette choices and direction. V10.2–V10.3 favour aligned comparisons and give data visual priority. | Issue 13 records how the draft resolved the earlier disagreement about lightness. |
| [Design Philosophy](design-philosophy.md) and [Interface Design §9](interface-design.md#9-non-visual-accessibility) | DP4.2 on main reserves interruptions for consequential decisions. F5.10 makes design advice dismissible. I9 covers access to controls and tables. | Use issue 10 for equivalent figure descriptions. Keep the distinction between optional suggestions and information needed to read the figure under issues 14 and 17. |

## Open questions

| # | What needs a decision | Draft principle | Next step |
|---|---|---|---|
| 2 | F2.5 and F4.7 specify a shape cycle alongside colour. VP5.4 permits one shape where position identifies groups. [Decision 2](visualisation-philosophy-sources.md#decision-log) distinguishes groups separated by position from overlapping series. | VP5.4 | Clarify in F4.7 whether separate groups count as series. Compare candidate shapes at 5 pt in greyscale and under simulated colour-vision deficiencies. Check whether uniform circles suffice where position identifies the group. |
| 3 | F3.4 allows labels to rotate on collision. Long names may be easier to read in a horizontal plot. | VP6.3 | Assess when to suggest a horizontal orientation. Preserve rotation for fixed vertical layouts. |
| 5 | F4.4 requires a bar baseline. Its meaning depends on whether the mark shows an amount, a ratio or two endpoints. | VP3.1, VP3.2 | Distinguish zero for linear amounts, one for log-ratio bars and the actual endpoints for ranges. Consider dots for log-scale amounts. |
| 6 | F4.8 covers pairing and F5.4 covers differences between curves. A paired sample description can differ from the estimated contrast. | VP1.2, VP1.3, VP4.3 | Specify how to show the direction, estimate and corresponding interval together. Label the median of observed changes separately under SP8.3. Consider the [Ho et al. example](visualisation-philosophy-sources.md#ho-tumkaya-aryal-choi--claridge-chang-2019). |
| 7 | F6.2 sets a 252 × 180 pt canvas. Equal distances per unit concern the plotting area inside that canvas. | VP3.4 | Test an identity plot with unequal spans. Decide how to fit the plot and label any changed limits while preserving the geometry. |
| 8 | F5.8 covers direct labels for two to four line or curve series. F3.6 covers text on fills. | VP6.3 | Specify how to match legend order to the display and maintain contrast for coloured labels at print size. |
| 9 | **Partly resolved.** F4.1 on main covers the small-group default and preserves explicit choices. F4.5 leaves questions about where readers find the independent sample size and how to distinguish technical variability from inferential uncertainty. | VP4.1, VP4.2 | Check captions for mixed group sizes, nested data and technical repeats. Describe how to pair intervals with available points or distributions, including the fallback for summary-only data. Ask readers to distinguish a CI for the mean from a prediction interval for a new outcome. |
| 10 | [Interface Design §9](interface-design.md#9-non-visual-accessibility) covers accessible UI elements and tables. Figure descriptions need an equivalent account of the displayed and analysed data. | VP7.3 | Specify navigation between overview, series and observation, including a way back. Keep direct table access. Check descriptions for visible exclusions and empty plots against the analysis. See [Zong et al.](visualisation-philosophy-sources.md#zong-et-al-2022). |
| 11 | [Figure Design §2.2](figure-design.md#22-stroke-roles) specifies gridline contrast. The screen study in [Heer & Bostock](visualisation-philosophy-sources.md#heer--bostock-2010) does not establish a universal print spacing. | VP6.2 | Evaluate the proposed 8 px screen spacing at several sizes. It equals 6 pt at 96 px per inch. Test print legibility separately. |
| 12 | F4.6 ties generated labels to results. Histogram settings and the scope of generated interpretation need separate guidance. | VP6.4, VP7.2 | Make bin width legible in data units. Review generated annotations for units and comparison direction, leaving scientific conclusions to the author. |
| 14 | SP5.2 separates missing, excluded and censored observations. F4.3 warns about unplottable values. A display filter may leave the analysis unchanged. | VP1.2, VP8.1 | In Figure Design §4, specify how to report counts for each selection and layer without double-counting. Separate missed visits, irregular sampling and imputation. Keep each detection limit and direction visible even if the analysis uses a substitution. See [Song & Szafir](visualisation-philosophy-sources.md#song--szafir-2019) and [Helsel](visualisation-philosophy-sources.md#helsel-2006). |
| 15 | SP5.1 and SP8.1 preserve the analysis record. F4.6 covers generated and custom labels. The reader may still need to know which denominator or fit produced a mark. | VP3.3, VP8.2 | In Figure Design §4 and the inspector guidance, trace a normalised curve to the source selection, denominator and fit. Check that restyling preserves the links. |
| 16 | SP6.3 distinguishes extrapolation from fit quality. Neither a smooth line nor a narrow band establishes where measurements were made. | VP4.4, VP8.3 | In Figure Design §5, specify how to distinguish model support, interpolations, extrapolations and simulations. Test a bounded density and the sparse measurements in example d. |
| 17 | F4.5 permits a methods report alone to explain an interval. VP4.1 and VP8.4 propose that a reader can interpret the exported figure and caption independently. | VP4.1, VP7.3, VP8.4 | The draft proposes a cue at the affected mark and an explanation in the caption ([decision 4](visualisation-philosophy-sources.md#decision-log)). Reconcile this with F4.5 before adoption. Define how essential context accompanies standalone images, layouts and accessible exports in Figure Design §§4 and 6. Keep the full audit trail in the project. |

## Resolved or already aligned

| # | Finding | Draft principle | Disposition |
|---|---|---|---|
| 1 | At the branch base, F4.1 described bars with a beeswarm. [F4.1 on main](https://github.com/HauserGroup/curvebook/blob/1dbb1d0c830b25301ae6d992b594ea1198cd4ff7/docs/figure-design.md#L105) now specifies points, a mean crossbar and a 95 % CI for new continuous group graphs, subject to the small-group default. | VP1.1, VP4.1 | Resolved on main by `adc25261b` and `350d33f6c`. See [SPD13](https://github.com/HauserGroup/curvebook/blob/1dbb1d0c830b25301ae6d992b594ea1198cd4ff7/docs/statistical-philosophy.md#L258). Paired columns, count bars and saved figures keep their respective treatments. |
| 4 | [Figure Design §11, decision 3](figure-design.md#11-recorded-decisions) retains a donut default for parts-of-whole tables with the F5.10 advisory. | VP2.1 | Agreed house choice. Spence & Lewandowsky tested pie charts, bars and tables. The draft favours aligned position for direct magnitude comparisons. |
| 13 | The earlier VP5.1 put darker colours at the high end on white paper. F4.10 requires increasing OKLab lightness for sequential maps. | VP5.1, VP5.2 | The draft now defers to F4.10. Keep direction there. Check both arms of a diverging map and verify whether readers can recover the sign in greyscale. |

## Verification plan

These are proposed checks for adoption and later implementation. They do not report test results. A reader review asks a scientist to answer the question using the figure alone or with the supplied caption. A comparison against source values checks numerical agreement. Start with the [three changes to the six-day experiment](visualisation-philosophy.md#what-should-change-when-the-data-change) to check which differences the figure preserves. The [worked examples](visualisation-philosophy.md#5-worked-comparisons) supply cases a–d.

| Requirements | Review or test |
|---|---|
| VP1.1, VP1.2 | Count ties in a and trace a day in b. Repeat with unequal groups, a missing time point and nested measurements. Compare the independent counts with the study design. |
| VP1.3, VP1.4 | Compare a labelled paired estimate and interval with the result sheet. Ask a reader to retrieve the exact median from the accompanying table. |
| VP2.1, VP2.2 | Ask where the response gap peaks in c. Check that changing the question to relative potency leads to the model estimate. Check bubble area ratios against known inputs. |
| VP2.3, VP2.4 | Reverse two ranks in a second panel. Check category identities and ask whether splitting the view makes the intended comparison easier. |
| VP3.1, VP3.2 | Compare a zero-based amount, a floating interval, a ratio referenced to one and a zero-dose control with their source values. |
| VP3.3, VP3.4 | Change only the axis scale and compare the stored estimate and limits. Measure the physical distance per unit on an identity plot with unequal spans. |
| VP4.1, VP4.2 | Inspect a graph with groups of three and four, a saved interval choice and an asymmetric interval. Compare survival risk counts at two times with the analysis. |
| VP4.3, VP4.4 | Verify the sign, reference and coverage of a contrast. Inspect the fit in d with the underlying measurements and residuals. |
| VP5.1, VP5.2 | Check sequential lightness and each arm of a diverging scale against F4.10. Inspect signed and missing values in greyscale and under simulated colour-vision deficiencies. |
| VP5.3, VP5.4 | Trace one day in b and both series in c at print size. Repeat with overlapping markers and without hue. |
| VP6.1, VP6.2 | Compare the ranges and order in b. In c verify that only the dose axis is shared and that the difference panel has a zero reference. |
| VP6.3, VP6.4 | Read the exported labels at final size and compare generated annotations with the quantities, units and direction in the analysis. |
| VP7.1, VP7.2 | Reopen and recompile under fixed conditions. Compare placement, inspect the bin width and confirm that dismissing design advice leaves omission warnings available. |
| VP7.3 | With a screen reader, find 4 nM, 60 %, 35 % and the 25 percentage point gap in c, then return to the overview. Compare the table and description after an exclusion and after filtering out every observation. |
| VP8.1 | Reconcile the ten recorded, eight analysed and five displayed observations in the VP8 check. Repeat with two detection limits, a missed visit and an explicitly imputed value. Check that none appears as an exact observation. |
| VP8.2 | Switch a raw fit to a normalised display, then restyle it for publication. Check the denominator, unchanged fit and links to the result. Distinguish any custom text. |
| VP8.3 | Locate the last observation in d. Ask which values are observed, interpolated, simulated or beyond the fit range in a layered plot. Inspect a density for impossible proportions. |
| VP8.4 | First ask where measurements end in d with the caption covered. Then give the reader the exported figure and caption without the project. Ask them to recover the comparison, counts, units, interval and reasons for omitted marks. Repeat using the accessible description. |
