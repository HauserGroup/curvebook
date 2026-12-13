# Design Philosophy Sources

These are working notes for the [CurveBook Design Philosophy](design-philosophy.md). They follow the [Statistical Philosophy's source review](https://github.com/HauserGroup/curvebook/blob/docs/statistics-philosophy/docs/statistical-philosophy-sources.md). A triage verdict records a proposal for discussion.

**Scope boundary.** These notes cover the **user experience** (desktop interface, navigation, workflows, feedback and accessibility), starting with menu organisation and command discovery. Use the actual tasks of finding, understanding and repeating commands to judge the applicability of a paper. Claims about **graphs, figures, plot encodings and chart layouts** belong in a separate **Visualisation Philosophy**; route them to [Figure Design](figure-design.md) under verdict 3 so UX and visualisation do not get muddled.

## Triage a reading

- **Sources first:** Record the passage here before writing the rule or decision it supports. Cite only sources listed as read; page/chapter locators and worked figures live here rather than cluttering the main file (keep main-text citations to at most ~3 key sources per rule).
- **Triage each paper:** Start with a 2–3 sentence summary, then pick the lightest verdict: (0) adds nothing new (record only in `Versions read`); (1) strengthens an existing rule, decision, or `SPA` entry; (2) adds a rule or `SPA` entry; (3) belongs elsewhere (`figure-design.md`, `interface-design.md`, `ROADMAP.md`, or `docs/reference/`); or (4) adds a foundation. Note whether the paper sharpens, challenges, or extends a position, and wait for maintainer approval before editing.

**How to read the claim tables.**
- **Locator** is the page in the version read (journal pagination where there is one), plus the source's own section, figure, or table.
- **Claim** is a paraphrase, never a quotation, so the notes stay in CurveBook's own words. Check the wording against the source before relying on it.
- **Kind** says how the item uses the source:
  - **stated**: the source says it;
  - **figure**: a number read from the source's figure or worked example;
  - **ours**: CurveBook's own application or extension of the source, which the source does not itself say.
- The PDFs are kept locally and are not committed; the DOI and locator identify each passage.

## Versions read

### Green and Petre (1996)

**Version and locator.** Author manuscript, “Hidden Dependencies” and “Visibility”. [Manuscript](https://citeseerx.ist.psu.edu/document?doi=ad745bd2f3147f486f4b447fa80a3d32d75f599a&repid=rep1&type=pdf), [Published article](https://doi.org/10.1006/jvlc.1996.0009)

**What the authors argue.** Relationships that are hard to see can make changes harder to reason about. Their spreadsheet example describes a source cell that gives no indication that a formula elsewhere depends on it. Visibility also depends on how easy it is to identify and reach the information someone needs.

**CurveBook implication.** Sharpens the rationale for showing which results or graphs depend on a source sheet and which results are stale. The framework gives us a way to review those relationships. Choosing the location and wording of a cue is a CurveBook design decision. **Verdict 1.** [Design Philosophy, DP2](design-philosophy.md#dp2-the-scientist-stays-in-control-and-can-see-what-happened-draft), [Interface design, Cognitive Dimensions check](interface-design.md#12-cognitive-dimensions-check-green--petre-1996)

**Menu case to review.** From an existing results sheet, find the setting for a reviewer who asks for a different correction. Can the scientist identify the analysis the command acts on before they open it? Check the same command from another sheet and see whether the change in target is clear.

## Visualisation Philosophy / Figure Design referrals

The papers below concern how data is visually encoded in graphs and figures, not application UX. They are recorded here only as referrals to the separate Visualisation Philosophy and [Figure Design](figure-design.md).

### Weissgerber et al. (2015)

**Version and locator.** Published article, Figures 1 and 2. [Beyond Bar and Line Graphs](https://doi.org/10.1371/journal.pbio.1002128)

**What the examples show.** Groups with similar means and standard errors can have different distributions. For paired data, the summary bars also conceal whether changes are consistent within pairs. Showing the paired observations and their differences exposes patterns the summaries leave open.

**CurveBook implication · Verdict 3.** Route to Figure Design. Strengthens the existing figure rules to show individual observations and use connecting lines for known pairs. The examples concern small samples of continuous data and leave the choice of marks and spacing to the designer. [Figure design, F4.1 and F4.8](figure-design.md#4-honest-defaults)

**Case to review.** Compare a summary with a paired display at single-column width using the same small dataset. Can the reader tell whether the change is consistent across pairs? Try a denser example to see where connecting lines become hard to follow.

### Cleveland and McGill (1984)

**Version and locator.** Published article, *Journal of the American Statistical Association* 79(387), pp. 531–554. For the experiments, see §4.2 (p. 539), Figure 16 (p. 542) and §4.5 (p. 544). For the redesign examples, see §§5.1–5.2 (pp. 545–547) and Figures 24–28 (pp. 547–549). [Graphical Perception](https://doi.org/10.1080/01621459.1984.10478080)

**What the authors tested.** Readers estimated a smaller value as a percentage of a larger one, with usable data from 51 participants in each experiment. Estimates from positions on a common scale were more accurate than estimates from the tested bar segments with different starting points or pie slices. In the first experiment, error also tended to rise as the marks got farther apart perpendicular to the scale (§6, p. 552).

**What the figures demonstrate.** Figures 24 and 25 show the same values as stacked bars and as grouped dots with one scale. Figures 26–28 show how plotting the vertical difference between curves directly exposes patterns that are hard to judge from their apparent separation. These are worked examples. The experiments measured quick quantitative judgments on specific charts, and the broader ranking of encodings is a hypothesis.

**CurveBook implication · Verdict 3.** Route to Figure Design. Sharpens the rationale for F1.4 and V10.2. Identify the comparison first. For a comparison of magnitudes, give the values a common scale and keep the relevant marks close where the layout allows. The study compared categories to each other, including in the pie condition. Its results address that task, while judging one part against the whole is a separate task. [Figure principles, F1.4](figure-design.md#1-principles), [Design language, V10.2](design-language.md#10-figures-and-data-colour), [Recorded parts-of-whole decision](figure-design.md#11-recorded-decisions)

**Related Figure Design rule.** Provides a direct source for F5.4. When the difference between two curves is the question, give the difference its own axis. The original curves show the underlying responses. [Figure integrity, F5.4](figure-design.md#51-integrity)

**Worked case.** Compare a component worth 20 in group A with the same component worth 30 in group B. If they start at 40 and 10 in a stack, their top edges are at 60 and 40. An aligned dot plot puts the comparison at 20 and 30 on one scale. The remaining review question is whether the figure also needs to show the group totals, and how to keep both comparisons legible at single-column width.
