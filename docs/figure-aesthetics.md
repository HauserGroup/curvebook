# CurveBook figure aesthetics

> [!CAUTION]
> **DRAFT — DO NOT REFERENCE AS POLICY.**
> Provisional editorial brief for discussion. The preferences and comparisons below are proposals. [Figure Design](figure-design.md) remains authoritative.

## 1. What we want a figure to feel like

**Scientific figures should look composed, precise and quietly confident.**

Observations should feel tangible. Lines should feel deliberate. Typography should be calm and legible. Colour should be purposeful and balanced. Whitespace should organise the figure. Statistical detail should be present in proportion to its importance.

Imagine a scientist placing a graph beside a column of manuscript text. At reading distance the treatment groups stand out. Closer up, the individual observations separate cleanly, the ends of the intervals are easy to locate and the units sit naturally beside the scale. The graph holds its own beside the text without dominating the page. That is the finish we want from the first graph.

A familiar scientific figure can have character. We would like people to recognise CurveBook through the care given to proportion, spacing and visual weight. A scientist should be able to change the palette, meet a journal’s requirements or add a fourth series without having to redesign the graph.

## 2. Three judgements about the same figure

First check the quantities, uncertainty, scales and relationships against the [Visualisation Philosophy](visualisation-philosophy.md). A misleading display needs correction before any aesthetic comparison. Then check that the scientific question can be answered at the intended size, including when colour is unavailable. Record visual preference separately. We can like the look of a figure and still reject it for the task.

Consider two treatment groups with individual observations, mean marks and confidence intervals. Keep the data, statistical meaning, labels and output size fixed.

| Editorial judgement | What we might see |
|---|---|
| **Correct but visually weak** | The values are recoverable. The frame, mean marks and interval caps form a row of equally dark horizontal strokes. The long caps almost touch adjacent points. The eye keeps returning to the frame. |
| **Appropriate** | The groups separate clearly. The mean is easy to locate, the interval ends are distinct and the labels fit. The graph would work in a paper. |
| **Refined** | The mean mark reads as part of its group. Shorter caps leave daylight around nearby points. Tick labels sit close to their ticks, with a larger gap to the axis title. The two groups and the space around them feel balanced. |

These are imagined examples for critique. Shortening a cap that is already hard to see would make the figure worse. A conventional, appropriate treatment is a good place to stop when further polishing adds work for the scientist without a visible benefit.

## 3. Where our taste starts

| Question | Starting preference | What could change our minds? |
|---|---|---|
| How much weight? | Give points and curves enough substance to survive reduction. Keep strokes crisp and differences in weight intentional. | A heavier frame might hold a dense field together. A lighter connecting line might keep individual pairs traceable. |
| How much space? | Use smaller gaps within a group and larger ones between groups. Let the data occupy the page. | A compact set of panels may make a comparison easier than generous margins around each panel. |
| How much colour? | Give equal groups similar prominence. Reserve a strong accent for a real distinction. | Several equally important trajectories may need equally strong colours. Check crossings without hue. |
| How familiar? | Keep the forms scientists already use. Give them consistent proportions, symbols and lettering. | A separate contrast panel may reveal a difference hidden by a familiar group plot. |
| How regular? | Align comparable panels and repeat intervals between related elements. Judge the visible shapes as well as their bounding boxes. | A long exponent or an asymmetric symbol may need a small optical adjustment. |
| How spare? | Remove a guide when the same comparison remains easy. Keep enough structure for a figure to feel finished. | A faint grid might help locate a time point across several traces. A full box might give neighbouring panels clearer boundaries. |

The most important mark depends on the question. In a paired experiment the connecting lines may carry the result. In a fitted dose–response graph an equally dark line through every observation could compete with the fit. We want consistency in how we assign emphasis, with room for different answers across graph families.

## 4. First comparison sheets

Begin with three original examples drawn from the proposed twelve-figure series. The numbers identify the examples across sheets. Reuse the same synthetic observations, analysis and labels for every variant of each example.

| Example | What to inspect | Difficult case |
|---|---|---|
| A01 · Two-group scatter | Can we distinguish the observations, mean and interval ends? | Ties near a cap and unequal group sizes |
| A05 · Single dose–response curve | Where do the observations sit relative to the fitted curve? | Sparse observations near a plateau and a long dose label |
| A07 · Time course with uncertainty | Can we follow the trajectory and locate the limits of the band? | A missing visit and a band close to the frame |

Use the [current open axes without a grid](figure-design.md#5-integrity-ink-and-density) as the reference. Give each alternative a neutral letter. Hold type, colours, axis limits, data values and all unrelated settings fixed within each comparison.

1. **Frame.** Compare open axes, a full box and offset axes at the same stroke weight and plotting dimensions. Look especially at the top and right edges.
2. **Weight.** For the open and boxed frames, vary only the axis stroke. Find where it starts to disappear and where it begins to compete with the data.
3. **Proportion.** Compare wider and taller plotting areas at equal area and fixed axis limits. Record any change in apparent steepness. Preserve equal physical steps where geometry carries meaning (VP3.4).
4. **Context.** Compare the same plot with and without light horizontal guides. Check whether a known value is easier to locate and whether the guides compete with the marks.

Inspect each variant at its intended printed size, beside manuscript text and in greyscale. Record the actual dimensions. Repeat the difficult cases before combining preferred treatments. A combination can become heavy even when each part looked restrained on its own.

## 5. How we will critique a sheet

Write down the first choice before discussing it. Identify what drew the eye first, what felt awkward or unfinished and which detail could be removed. Then check the scientific task against the known values. If the most attractive variant makes a comparison harder, name the loss and try a revision.

For each decision, retain the sheet, the alternatives, the preferred treatment, the strongest objection, exceptions and the relevant Figure Design rules. Record the reason for a preference under the appropriate heading.

- **Empirical evidence** covers the task, participants and conditions actually studied.
- **Design practice** supplies techniques and worked examples.
- **Production constraints** describe the destination, reproduction method and final size.
- **CurveBook editorial judgement** records what we prefer and why, including unresolved disagreement.

This is an internal editorial review. It cannot establish how scientists in general will respond. Keep the written critique even when we agree. It should explain what would make us choose differently next time.

## 6. Reading for the pilot

These are reading candidates. Inclusion here records neither a completed review nor support for a proposed default. The [existing evidence ledger](visualisation-philosophy-sources.md) records work already reviewed.

| Read together | Question to bring to the sheet |
|---|---|
| [Wilke, *Balance the data and the context*](https://clauswilke.com/dataviz/balance-data-context.html) and [Inbar, Tractinsky & Meyer, *Minimalism in information visualization*](https://www.bgu.ac.il/en/researcher/noam-tractinsky/publications/39002191/) | Which elements make a plot feel complete? How far can a preference between two bar charts travel to a dose–response plot? |
| [Bartram & Stone, *Whisper, don’t scream*](https://pubmed.ncbi.nlm.nih.gov/21041882/) and [Nature’s figure guidance](https://www.nature.com/nature/for-authors/final-submission) | When is a guide visible without competing with the data? Which details need a separate print check? |
| [Talbot, Gerth & Hanrahan, *Arc length-based aspect ratio selection*](https://pubmed.ncbi.nlm.nih.gov/22034347/) and [Cleveland’s treatment of slope](visualisation-philosophy-sources.md#cleveland-1993) | What changes when we give a curve more height? Which judgement of shape matters for this experiment? |
| Bang Wong on [typography](https://www.nature.com/articles/nmeth0411-277) and [layout](https://www.nature.com/articles/nmeth.1711) | Can spacing alone clarify which title, label and unit belong together? |
| [He et al., *BeauVis*](https://pubmed.ncbi.nlm.nih.gov/36155461/) | What language helps us describe aesthetic pleasure separately from accuracy or familiarity? |

For each of the three pilot graph families, also bring one published example we admire and one that challenges our taste. Record the article, figure number, intended comparison and a specific reason for choosing it. Use original synthetic plots for the comparison sheets.
