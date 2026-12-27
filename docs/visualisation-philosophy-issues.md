# Visualisation philosophy issue log

> [!CAUTION]
> **DRAFT — DO NOT REFERENCE AS POLICY.**
> This log compares proposals with existing specifications. Agents and contributors MUST NOT implement changes directly from it. Scope any proposed change as an issue or roadmap task first.

The initial review on 2026-12-27 compared the [draft principles](visualisation-philosophy.md) with [Figure Design](figure-design.md) and [Design Language §10](design-language.md#10-figures-and-data-colour) on the branch at `8e7a7910a`. The follow-up below uses `origin/main` at `5505261c9`. A gap in a specification alone does not establish a product defect. Item numbers stay stable as their status changes.

## Open questions

| # | What needs a decision | Draft principle | Next step |
|---|---|---|---|
| 2 | F2.5 and F4.7 specify a shape cycle alongside colour. [Decision 2](visualisation-philosophy-sources.md#decision-log) distinguishes groups separated by position from overlapping series. | VP5.4 | Compare candidate shapes at 5 pt in greyscale and under simulated colour-vision deficiencies. Check whether uniform circles suffice where position identifies the group. |
| 3 | F3.4 allows labels to rotate on collision. Long names may be easier to read in a horizontal plot. | VP6.3 | Assess when to suggest a horizontal orientation. Preserve rotation for fixed vertical layouts. |
| 5 | F4.4 requires a bar baseline. Its meaning depends on whether the mark shows an amount, a ratio or two endpoints. | VP3.1, VP3.2 | Distinguish zero for linear amounts, one for log-ratio bars and the actual endpoints for ranges. Consider dots for log-scale amounts. |
| 6 | F4.8 covers pairing and F5.4 covers differences between curves. A paired sample description can differ from the estimated contrast. | VP1.2, VP1.3, VP4.3 | Specify how to show the direction, estimate and corresponding interval together. Label the median of observed changes separately under SP8.3. Consider the [Ho et al. example](visualisation-philosophy-sources.md#ho-tumkaya-aryal-choi--claridge-chang-2019). |
| 7 | F6.2 sets a 252 × 180 pt canvas. Equal distances per unit concern the plotting area inside that canvas. | VP3.4 | Test an identity plot with unequal spans. Decide how to fit the plot and label any changed limits while preserving the geometry. |
| 8 | F5.8 covers direct labels for two to four line or curve series. F3.6 covers text on fills. | VP6.3 | Specify how to match legend order to the display and maintain contrast for coloured labels at print size. |
| 9 | **Partly resolved.** F4.1 on main covers the small-group default and preserves explicit choices. F4.5 leaves questions about where readers find the independent sample size and how to distinguish technical variability from inferential uncertainty. | VP4.1, VP4.2 | Check captions for mixed group sizes, nested data and technical repeats. Describe how to pair intervals with available points or distributions, including the fallback for summary-only data. |
| 10 | [Interface Design §9](interface-design.md#9-non-visual-accessibility) covers accessible UI elements and tables. Figure descriptions need an equivalent account of the displayed and analysed data. | VP7.3 | Define what screen readers and exports expose for filters, visible exclusions, unavailable summaries and empty plots. Check that the table, description and figure agree. |
| 11 | [Figure Design §2.2](figure-design.md#22-stroke-roles) specifies gridline contrast. The screen study in [Heer & Bostock](visualisation-philosophy-sources.md#heer--bostock-2010) does not establish a universal print spacing. | VP6.2 | Evaluate the proposed 8 px screen spacing at several sizes. It equals 6 pt at 96 px per inch. Test print legibility separately. |
| 12 | F4.6 ties generated labels to results. Histogram settings and the scope of generated interpretation need separate guidance. | VP6.4, VP7.2 | Make bin width legible in data units. Review generated annotations for units and comparison direction, leaving scientific conclusions to the author. |
| 13 | **Direction of sequential maps.** The earlier VP5.1 put darker colours at the high end on white paper. F4.10 requires OKLab lightness to increase from low to high. The revised draft defers to F4.10. | VP5.1, VP5.2 | Retain the current direction unless a separate decision changes the specification. Compare both directions at final size and check whether signs remain distinguishable on diverging maps in greyscale. |

## Resolved or already aligned

| # | Finding | Draft principle | Disposition |
|---|---|---|---|
| 1 | At the branch base, F4.1 described bars with a beeswarm. [F4.1 on main](https://github.com/HauserGroup/curvebook/blob/5505261c9afc3d26a0a58d37a0d5d02ad2799fcb/docs/figure-design.md#L105) now specifies points, a mean crossbar and a 95 % CI for new continuous group graphs, subject to the small-group default. | VP1.1, VP4.1 | Resolved on main by `adc25261b` and `350d33f6c`. See [SPD13](https://github.com/HauserGroup/curvebook/blob/5505261c9afc3d26a0a58d37a0d5d02ad2799fcb/docs/statistical-philosophy.md#L258). Paired columns, count bars and saved figures keep their respective treatments. |
| 4 | [Figure Design §11, decision 3](figure-design.md#11-recorded-decisions) retains a donut default for parts-of-whole tables with the F5.10 advisory. | VP2.1 | Agreed house choice. Spence & Lewandowsky tested pie charts, bars and tables. The draft favours aligned position for direct magnitude comparisons. |
