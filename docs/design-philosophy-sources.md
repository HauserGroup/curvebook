# Design Philosophy Sources

These are working notes for the [CurveBook Design Philosophy](design-philosophy.md). They follow the [Statistical Philosophy's source review](https://github.com/HauserGroup/curvebook/blob/docs/statistics-philosophy/docs/statistical-philosophy-sources.md). A triage verdict records a proposal for discussion.

## Triage a reading

1. **Read and locate the claim.** Record the version and link. Summarise the relevant argument, study or example in two or three sentences. Give the page, section or figure so someone else can check it. For a study, say what was measured and under what conditions.
2. **State the implication for CurveBook.** Name the choice and say whether the reading sharpens, challenges or extends it. Label what the authors state, what a figure or example demonstrates and what we infer for CurveBook. Give the limits that matter to the choice. If the rationale is craft judgment or convention, record it as such.
3. **Choose the lightest verdict that fits.** Give each distinct proposal its own verdict and name the existing principle or destination, where there is one.
4. **Give the proposal a case.** For a consequential choice, name a task or example that could expose a mistake in our interpretation. Walk through the task or compare plausible variants at final size. Record what you observed alongside what remains open.

| Verdict | Disposition |
|---|---|
| **0 · Record the reading** | Keep the citation and a brief note when it adds no new claim or choice. |
| **1 · Revisit an existing position** | Strengthen, qualify or challenge a position or its rationale. Link the specific principle, spec rule or decision. |
| **2 · Propose a position** | Record a new position, the trade-off it resolves and the case it needs to handle. |
| **3 · Route to its owner** | Send a specific rule, example or research question to the relevant [design spec](design-philosophy.md#8-where-the-rules-live-today), manual or roadmap. |
| **4 · Propose a foundation** | Name an idea that could change how CurveBook makes decisions across several kinds of work. Show what it changes in more than one case. |

## First readings

### Weissgerber et al. (2015)

**Version and locator.** Published article, Figures 1 and 2. [Beyond Bar and Line Graphs](https://doi.org/10.1371/journal.pbio.1002128)

**What the examples show.** Groups with similar means and standard errors can have different distributions. For paired data, the summary bars also conceal whether changes are consistent within pairs. Showing the paired observations and their differences exposes patterns the summaries leave open.

**CurveBook implication.** Strengthens the existing figure rules to show individual observations and use connecting lines for known pairs. The examples concern small samples of continuous data and leave the choice of marks and spacing to the designer. **Verdict 1.** [Figure design, F4.1 and F4.8](figure-design.md#4-honest-defaults)

**Case to review.** Compare a summary with a paired display at single-column width using the same small dataset. Can the reader tell whether the change is consistent across pairs? Try a denser example to see where connecting lines become hard to follow.

### Green and Petre (1996)

**Version and locator.** Author manuscript, “Hidden Dependencies” and “Visibility”. [Manuscript](https://citeseerx.ist.psu.edu/document?doi=ad745bd2f3147f486f4b447fa80a3d32d75f599a&repid=rep1&type=pdf), [Published article](https://doi.org/10.1006/jvlc.1996.0009)

**What the authors argue.** Relationships that are hard to see can make changes harder to reason about. Their spreadsheet example describes a source cell that gives no indication that a formula elsewhere depends on it. Visibility also depends on how easy it is to identify and reach the information someone needs.

**CurveBook implication.** Sharpens the rationale for showing which results or graphs depend on a source sheet and which results are stale. The framework gives us a way to review those relationships. Choosing the location and wording of a cue is a CurveBook design decision. **Verdict 1.** [Design Philosophy, DP2](design-philosophy.md#dp2-the-scientist-stays-in-control-and-can-see-what-happened-draft), [Interface design, Cognitive Dimensions check](interface-design.md#12-cognitive-dimensions-check-green--petre-1996)

**Case to review.** Open a project with an excluded observation, a linked fit and a figure. From the result, can the scientist find the source, determine whether the fit reflects the exclusion and recognise a stale figure before export?
