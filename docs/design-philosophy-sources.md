# Design Philosophy: sources (working notes)

> [!CAUTION]
> **DRAFT — DO NOT REFERENCE AS POLICY.**
> These are unstable working reading notes under active iteration. **Agents and contributors MUST NOT cite this file as binding policy or implement changes from tentative triage verdicts recorded here.**

> **Evidence ledger.** The [Design Philosophy (User Experience)](design-philosophy.md) draft defines principles and open questions. This companion records their sources, the decision history, and ideas under consideration, following the format of [`statistical-philosophy-sources.md`](statistical-philosophy-sources.md).

**Scope boundary.** These notes cover the **user experience** (desktop interface, navigation, workflows, feedback and accessibility), starting with menu organisation and command discovery. Use the actual tasks of finding, understanding and repeating commands to judge the applicability of a source. Claims about **graphs, figures, plot encodings and chart layouts** belong in a separate **Visualisation Philosophy**; route them to [Figure Design](figure-design.md) under verdict 3 so UX and visualisation do not get muddled.

## Maintaining these files

- **Two-file split:** [`design-philosophy.md`](design-philosophy.md) holds the philosophy, foundations, positions and requirements (`DP*`), and open questions. This file holds maintenance rules, versions read, page/section-level claim locators (`stated`, `figure`, or `ours`), the decision log, CurveBook's own thresholds/conventions, and unplaced ideas reported during triage.
- **Strength:** **MUST**, **SHOULD**, and **MAY** follow RFC 2119 / RFC 8174, as in [`design-language.md`](design-language.md#how-to-read-this-spec).
- **Sources first:** Record the passage here before writing the rule or decision it supports. Cite only sources listed as read; page/chapter/section locators and worked figures live here rather than cluttering the main file (keep main-text citations to at most ~3 key sources per rule).
- **Triage each paper:** Give a single-paragraph résumé of the paper before providing the triage, then pick the lightest verdict: (0) adds nothing new (record only in `Versions read`); (1) strengthens an existing rule, decision, or practice entry; (2) adds a rule or practice entry; (3) belongs elsewhere (`figure-design.md`, `interface-design.md`, `design-language.md`, `ROADMAP.md`, or `docs/reference/`); or (4) adds a foundation. Note whether the paper sharpens, challenges, or extends a position. Triage MUST always present the agent's full proposal for the user to approve first — **never edit files without explicit user approval.**
- **One idea per position; never reuse IDs:** Split a position if it approaches ten requirements. Keep retired IDs marked as retired rather than reusing them.

**How to read the claim tables.**
- **Locator** is the page in the version read (journal pagination where there is one), plus the source's own section, figure, or table.
- **Claim** is a paraphrase, never a quotation, so the notes stay in CurveBook's own words. Check the wording against the source before relying on it.
- **Kind** says how the item uses the source:
  - **stated**: the source says it;
  - **figure**: a number read from the source's figure or worked example;
  - **ours**: CurveBook's own application or extension of the source, which the source does not itself say.
- The PDFs are kept locally and are not committed; the DOI/URL and locator identify each passage.

---

## Versions read

| Key | Source kind | Version read | Coverage |
|---|---|---|---|
| Apple HIG: Feedback | Platform guideline | Apple Developer Documentation, *Human Interface Guidelines: Feedback*, <https://developer.apple.com/design/human-interface-guidelines/feedback>. Living web doc; checked 2026-12-13. Pair with Windows Fluent / GNOME HIG later. | Best practices, status integration, alerts |
| Apple HIG: Motion | Platform guideline | Apple Developer Documentation, *Human Interface Guidelines: Motion*, <https://developer.apple.com/design/human-interface-guidelines/motion>. Living web doc; checked 2026-12-13. Pair with Windows Fluent / GNOME HIG later. | Best practices, providing feedback, Reduce Motion |
| Cleveland & McGill 1984 | Empirical study | Journal version, *JASA* 79(387), <https://doi.org/10.1080/01621459.1984.10478080>. **Verdict 3 referral** to Visualisation Philosophy / `figure-design.md`. | pp. 531–554 (§4.2, §4.5, §§5.1–5.2, §6, Figs. 16, 24–28) |
| Cockburn et al. 2007 | Empirical study | *Proceedings of CHI ’07*, "A Predictive Model of Menu Performance", <https://ir.canterbury.ac.nz/items/fd5ec0a7-03bf-4b08-a1a9-ba211be3d837/full>. Summary verified from secondary bibliographic sources; verify full-PDF page locators before locking policy. | pp. 627–636 (secondary summary) |
| Findlater & McGrenere 2004 | Empirical study | *Proceedings of CHI ’04*, "A Comparison of Static, Adaptive, and Adaptable Menus", <https://www.cs.ubc.ca/labs/edapt/papers/findlater2004.pdf>. Summary verified from secondary sources; verify section locators against full PDF. | pp. 89–96 (secondary summary) |
| Freiberg 2023 | Practitioner essay | Rauno Freiberg, *Invisible Details of Interaction Design* (July 2023), <https://rauno.me/craft/interaction-design>. Cites Fitts 1954 and Goodman et al. 2011. Touch/mobile sections out of scope. | Metaphors, Swipe/Responsive Gestures, Frequency & Novelty, Fitts's Law, Scrolling |
| Green & Petre 1996 | Analytical framework | Author manuscript ([CiteSeerX](https://citeseerx.ist.psu.edu/document?doi=ad745bd2f3147f486f4b447fa80a3d32d75f599a&repid=rep1&type=pdf)); published article *JVLC* 7(2), <https://doi.org/10.1006/jvlc.1996.0009>. | "Hidden Dependencies" and "Visibility" sections |
| Larson & Czerwinski 1998 | Empirical study | *Proceedings of CHI ’98*, "Web Page Design: Implications of Memory, Structure and Scent for Information Retrieval", <https://www.microsoft.com/en-us/research/wp-content/uploads/2016/12/chi98_webdesign.pdf>. Summary verified from secondary sources; verify section locators against full PDF. | pp. 25–32 (secondary summary) |
| McGrenere & Moore 2000 | Empirical study | *Proceedings of Graphics Interface 2000*, "Are We All in the Same 'Bloat'?", <https://graphicsinterface.org/wp-content/uploads/gi2000-25.pdf>. Summary verified from secondary sources; verify section locators against full PDF. | pp. 187–196 (secondary summary) |
| Weissgerber et al. 2015 | Perspective | *PLoS Biology* 13(4), e1002128, <https://doi.org/10.1371/journal.pbio.1002128>. **Verdict 3 referral** to Visualisation Philosophy / `figure-design.md`. | Figs. 1–2 |
| Wild & Pfannkuch 1999 | Empirical synthesis / framework | Journal version, *International Statistical Review* 67(3), pp. 223–265, <https://doi.org/10.1111/j.1751-5823.1999.tb00442.x>. Paper proper (pp. 223–247) and start of Smith discussion (p. 248) read; rest of discussion unread. §3 (Variation & Causation) is a **Verdict 3 referral** to `statistical-philosophy.md`. | pp. 223–248 (Figs. 1–10) |

---

## Apple HIG — Feedback (platform guideline)

Platform craft standard (not an empirical study) on matching feedback channel and intrusiveness to the importance of the event. Verdict 2 (extends `DP2` with interruption proportionality; strengthens `DP3`, §3) and Verdict 3 (`interface-design.md` §8).

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP2`, `DP3`, §3 | Best practices (status integration) | Routine status information works best when integrated passively near the object it describes, so users can check it without leaving their context. | stated |
| `DP2`, `DP3` | Best practices (alerts) | Disruptive alerts should be reserved for critical, actionable situations (such as irreversible data loss); overusing alerts trains people to dismiss them without reading. | stated |
| `DP3`, `interface-design.md` §9 | Best practices (accessibility) | Feedback should be layered across visual, textual, and assistive-technology cues rather than relying on a single channel. | stated |
| §3, `interface-design.md` §8 | — | Keep stale/provenance cues passive near results and reserve modal alerts for destructive or irreversible decisions. | ours |

## Apple HIG — Motion (platform guideline)

Platform craft standard (not an empirical study) on purposeful, brief, optional interface motion. Verdict 2 (adds `DP6`; strengthens `DP5`) and Verdict 3 (`design-language.md` §9).

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP6`, `V9.1` | Best practices | Add motion only purposefully (to clarify spatial relationships or guide attention), avoiding gratuitous animation that distracts or causes physical discomfort. | stated |
| `DP6`, `V9.1` | Providing feedback | Feedback motion should be brief, precise, and aligned with the direction of user gestures. | stated |
| `DP6`, `V9.2`, `V9.4` | Reduce Motion / optionality | Never rely on motion alone to convey vital information, and honour OS Reduce Motion by replacing large translations or zooms with minimal or static alternatives. | stated |
| `DP6`, `V9.1`–`V9.4` | — | Pair with Windows Fluent and GNOME HIG motion rules later so CurveBook does not over-index on macOS conventions. | ours |

## Cockburn, Gutwin & Greenberg (2007), predictive model of menu performance

Models how menu selection time transitions with practice from novice visual search to expert decision-plus-pointing across static, split, and adaptive menus. Verdict 1 (backs `DP4` and `DP4.5`).

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP4`, §7.2 | pp. 627–636 *(verify exact §)* | Menu selection shifts over practice from visual search (linear in menu length) to expert Hick–Hyman decision time plus Fitts's Law pointing time. | stated |
| `DP4.5` | pp. 627–636 *(verify exact §)* | The model accurately predicted selection times across traditional static menus, frequency/recency split menus, and adaptive morphing menus; moving items resets users toward visual search. | stated |
| §7.2 | — | This paper models *pointer menu selection*, not *learning keyboard shortcuts from menu labels*; `design-philosophy.md` §7.2 now separates the shortcut-learning note (add Grossman, Dragicevic & Balakrishnan, CHI ’07 if empirical backing is wanted). | ours |

## Findlater & McGrenere (2004), static vs. adaptive vs. adaptable menus

Controlled lab study (27 participants) comparing static, automatically adaptive, and user-adaptable split menus. Verdict 1 (backs `DP4.5`).

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP4.5`, §7.2 | pp. 89–96 *(verify exact §)* | Across split menus, the static menu was significantly faster than the automatically adaptive menu; automatic rearrangement hurt predictability and spatial memory. | stated |
| `DP4.5`, Ideas reported | pp. 89–96 *(verify exact §)* | Most participants preferred the user-controlled adaptable menu for sense of control, and adaptable outperformed adaptive under specific usage conditions. | stated |
| `DP4.5` | — | Keep CurveBook menu locations stable across uses; if personalization is ever offered, prefer explicit user customization over automatic reordering. | ours |

## Freiberg (2023), *Invisible Details of Interaction Design* (practitioner essay)

Practitioner craft essay (not an empirical study; cites Fitts 1954 and Goodman et al. 2011) on interaction metaphors, gesture commitment, interruptibility, and when animation helps vs. hurts. Verdict 2 (adds `DP6`, extends `DP2`; strengthens `DP1`) and Verdict 3 (`design-language.md` §9, `interface-design.md`). Touch/mobile sections do not apply.

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP1` | "Metaphors" | Good interaction design reuses a small set of consistent metaphors rather than inventing bespoke mechanics per surface. | stated |
| `DP2`, `DP6` | "Swipe Gestures", "Responsive Gestures" | Lightweight previews can react mid-gesture, while destructive actions must wait for explicit release; direct manipulation should track input immediately and remain interruptible. | stated |
| `DP6`, `V9` | "Frequency & Novelty" | High-frequency, low-novelty desktop interactions (command menus, context menus, keyboard list navigation) feel slower and add cognitive burden when animated, even with snappy curves; appearing instantaneously preserves perceived speed. | stated |
| Ideas reported | "Scrolling" | On multi-pane desktops, accidental scroll-hijacking between adjacent scrollable regions is a recurring source of friction. | stated |
| `DP6`, `V9`, `interface-design.md` | — | Keep CurveBook's command palette, context menus, and grid/list navigation at `0 ms`, and guard scroll ownership across navigator, grid, and inspector panes. | ours |

## Green & Petre (1996), Cognitive Dimensions of Notations

Analytical framework for evaluating information structures; the passages read cover *Hidden Dependencies* and *Visibility*. Verdict 1 (strengthens `DP2`).

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP2` | Author manuscript, "Hidden Dependencies" | Relationships that are hard to see make changes harder to reason about — illustrated by a spreadsheet source cell that gives no indication that a formula elsewhere depends on it. | stated |
| `DP2` | Author manuscript, "Visibility" | Visibility depends on how easy it is to identify and reach the information someone needs. | stated |
| `DP2`, `interface-design.md` §12 | — | Sharpens the rationale for showing which results or graphs depend on a source sheet, marking stale results clearly, and checking whether a menu action's target analysis is visible before opening it. | ours |

*Menu case to review.* From an existing results sheet, find the setting for a reviewer who asks for a different correction. Can the scientist identify the analysis the command acts on before they open it? Check the same command from another sheet and see whether the change in target is clear.

## Larson & Czerwinski (1998), breadth vs. depth in navigation hierarchies

Lab experiment testing 512 terminal items across a 3-level (`8×8×8`) and two 2-level (`16×32`, `32×16`) web hierarchies. Verdict 1 (applied to desktop menus as `ours`).

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP4.7`, §7.2 | pp. 25–32 *(verify exact §)* | Depth penalized search far more than breadth: the 3-level `8×8×8` hierarchy produced slower times, more timeouts, and more disorientation ("lostness") than both 2-level designs. | stated |
| `DP4.7`, §7.2 | pp. 25–32 *(verify exact §)* | Between the two 2-level hierarchies, moderate top-level breadth (`16×32`) outperformed the broadest top level (`32×16`). | stated |
| `DP4.7` | — | Prefer shallow, clearly named menu groups over deep submenu chains without making top-level menus unbounded. | ours (study tested web-page link hierarchies, not desktop pull-down menus) |

## McGrenere & Moore (2000), *Are We All in the Same "Bloat"?*

Survey and interviews with 53 Microsoft Word 97 users examining how people perceive feature count and unused functionality. Verdict 1 (backs `DP4`).

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP4`, §7.2 | pp. 187–196 *(verify exact §)* | Feature usage varied widely across users with minimal overlap, so "bloat" is subjective rather than a universal list of unwanted features. | stated |
| `DP4`, §7.2 | pp. 187–196 *(verify exact §)* | Users split roughly in thirds on feeling overwhelmed; only 25 % (13/53) wanted unused features removed, while 45 % (24/53) preferred unused features tucked away yet still available. | figure |
| `DP4` | — | In scientific software, rare specialist methods should stay available in predictable, labelled drawers (analysis dialogs, structured menus, command palette) without cluttering the common path. | ours |

## Wild & Pfannkuch (1999), *Statistical Thinking in Empirical Enquiry*

Synthesis of literature and interviews (11 statistics students, 5 project-leading students, 6 practising statisticians, p. 224) proposing a four-dimensional framework (PPDAC investigative cycle, types of thinking, recursive interrogative cycle, dispositions) and four principles for structured thinking tools. Verdict 1 (strengthens §1.1, §2, `DP2`, `DP4`); §3 (Variation & Causation, pp. 235–242) belongs to `statistical-philosophy.md` (Verdict 3).

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| §1.1 | §2.1, p. 225; Fig. 1(a), p. 226 | Statistical investigation follows the PPDAC cycle (Problem, Plan, Data, Analysis, Conclusions, adapted from MacKay & Oldford 1994), with early problem formulation and planning playing a decisive role. | stated |
| §1.1 | Fig. 1(a), p. 226 | Treating "Share and reproduce" as an explicit stage builds on "Communication" under Conclusions for desktop scientific software. | ours |
| §1.1, `DP2` | §2.2.1, pp. 227–228; Fig. 2(b), p. 228 | Statistical thinking relies on *transnumeration* (changing data representations to engender understanding) and continual shuttling between the context sphere and statistical sphere. | stated |
| §2, `DP4` | §2.2.2, p. 231; Fig. 4, p. 231 | Applying any technique involves (1) recognising applicability, (2) applying the method, and (3) interpreting the result in context; steps 1 and 3 are vital and much harder than mechanical application. | stated |
| §2, `DP4.7` | §4, p. 243; Figs. 9–10, pp. 244–245 | Structured thinking tools follow four principles: systemise what you can, stimulate what you cannot with trigger questions, work from overviews and zoom in for detail, and keep the number of steps in any view small. | stated |
| `DP2` | §2.2.2, pp. 229–230 | Clients/researchers are anchored by precedents (*first-in-the-field effect*) and treat raw measured variables as meaningful (*sanctity of the measured variable*), making unexplained transformations or departures hard to trust. | stated |

---

## Visualisation Philosophy / Figure Design referrals

The papers below concern how data is visually encoded in graphs and figures, not application UX. They are recorded here only as Verdict 3 referrals to the separate Visualisation Philosophy and [Figure Design](figure-design.md).

### Weissgerber et al. (2015)

**Version and locator.** Published article, Figures 1 and 2. [Beyond Bar and Line Graphs](https://doi.org/10.1371/journal.pbio.1002128)

**What the examples show.** Groups with similar means and standard errors can have different distributions. For paired data, the summary bars also conceal whether changes are consistent within pairs. Showing the paired observations and their differences exposes patterns the summaries leave open.

**CurveBook implication · Verdict 3.** Route to Figure Design. Strengthens the existing figure rules to show individual observations and use connecting lines for known pairs. The examples concern small samples of continuous data and leave the choice of marks and spacing to the designer. [Figure design, F4.1 and F4.8](figure-design.md#4-honest-defaults)

**Case to review.** Compare a summary with a paired display at single-column width using the same small dataset. Can the reader tell whether the change is consistent across pairs? Try a denser example to see where connecting lines become hard to follow.

### Cleveland & McGill (1984)

**Version and locator.** Published article, *Journal of the American Statistical Association* 79(387), pp. 531–554. For the experiments, see §4.2 (p. 539), Figure 16 (p. 542) and §4.5 (p. 544). For the redesign examples, see §§5.1–5.2 (pp. 545–547) and Figures 24–28 (pp. 547–549). [Graphical Perception](https://doi.org/10.1080/01621459.1984.10478080)

**What the authors tested.** Readers estimated a smaller value as a percentage of a larger one, with usable data from 51 participants in each experiment. Estimates from positions on a common scale were more accurate than estimates from the tested bar segments with different starting points or pie slices. In the first experiment, error also tended to rise as the marks got farther apart perpendicular to the scale (§6, p. 552).

**What the figures demonstrate.** Figures 24 and 25 show the same values as stacked bars and as grouped dots with one scale. Figures 26–28 show how plotting the vertical difference between curves directly exposes patterns that are hard to judge from their apparent separation. These are worked examples. The experiments measured quick quantitative judgments on specific charts, and the broader ranking of encodings is a hypothesis.

**CurveBook implication · Verdict 3.** Route to Figure Design. Sharpens the rationale for F1.4 and V10.2. Identify the comparison first. For a comparison of magnitudes, give the values a common scale and keep the relevant marks close where the layout allows. The study compared categories to each other, including in the pie condition. Its results address that task, while judging one part against the whole is a separate task. [Figure principles, F1.4](figure-design.md#1-principles), [Design language, V10.2](design-language.md#10-figures-and-data-colour), [Recorded parts-of-whole decision](figure-design.md#11-recorded-decisions)

**Related Figure Design rule.** Provides a direct source for F5.4. When the difference between two curves is the question, give the difference its own axis. The original curves show the underlying responses. [Figure integrity, F5.4](figure-design.md#51-integrity)

**Worked case.** Compare a component worth 20 in group A with the same component worth 30 in group B. If they start at 40 and 10 in a stack, their top edges are at 60 and 40. An aligned dot plot puts the comparison at 20 and 30 on one scale. The remaining review question is whether the figure also needs to show the group totals, and how to keep both comparisons legible at single-column width.

---

## Decision log

Resolved open questions from [`design-philosophy.md` §9](design-philosophy.md#9-open-questions). Future decisions start at 1; never reuse retired IDs.

| # | Question | Decision | Rules |
|---|---|---|---|
| — | *(No decisions locked yet.)* | — | — |

---

## CurveBook's own choices

Thresholds and conventions CurveBook sets itself (where no single source states the number). Recorded here so they are not mistaken for empirical findings.

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| — | — | *(None recorded yet; add concrete UX thresholds such as motion caps or tooltip timings as principles lock.)* | ours |

---

## Ideas reported

Ideas a triage reported that are not yet UX philosophy principles or requirements. Each stays here until the maintainer places it (`interface-design.md`, `design-language.md`, `ROADMAP.md`, or a principle) or declines it. **Status** is one of: Open; Scheduled; Deferred; Covered by a `DP` rule; Placed (with where); or Declined.

| Idea | Source | Possible home | Status |
|---|---|---|---|
| Fix the shortcut-learning citation in `design-philosophy.md` §7.2 (Cockburn et al. 2007 models pointer menu selection, not learning shortcuts from menu labels; pair with Grossman, Dragicevic & Balakrishnan 2007 or tag `ours`) | Cockburn et al. 2007 | `design-philosophy.md` §7.2 | Placed (`design-philosophy.md` §7.2; add Grossman et al. 2007 if empirical backing is wanted) |
| Guard multi-pane scroll ownership across navigator, data grid, and inspector so wheel/trackpad scrolling does not accidentally hijack adjacent panes | Freiberg 2023 ("Scrolling") | `interface-design.md` / `ROADMAP.md` | Open |
| Keep high-frequency, low-novelty desktop overlays (command palette, context menus, keyboard list navigation) at `0 ms` open time rather than animating them | Freiberg 2023 ("Frequency & Novelty") | `design-language.md` §9 | Covered by a `DP` rule (`DP6`) |
| If menu or toolbar personalization is ever added, make it explicit and user-controlled rather than automatically adaptive | Findlater & McGrenere 2004 | `design-philosophy.md` (`DP4.5`) / `ROADMAP.md` | Open (tracked as Open Question 6 in `design-philosophy.md` §9) |
| Pair Apple HIG Motion/Feedback with Windows Fluent and GNOME HIG so platform-convention anchors stay cross-platform | Apple HIG: Motion & Feedback | `design-philosophy-sources.md` | Open |
| Use the Recognise → Apply → Interpret loop (Fig. 4, p. 231) and trigger-question drill-down (§4, p. 243) when reviewing analysis setup dialogs and the Analyze menu | Wild & Pfannkuch 1999 | `design-philosophy.md` (`DP4`) / `interface-design.md` | Open |
