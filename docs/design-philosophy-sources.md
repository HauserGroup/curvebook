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
| Grossman, Dragicevic & Balakrishnan 2007 | Empirical study (pilot + experiment) | *Proceedings of CHI 2007*, "Strategies for Accelerating On-line Learning of Hotkeys", <https://doi.org/10.1145/1240624.1240865>. Read in full apart from the reference list. | pp. 1591–1600 (Figs. 1–7) |
| Grudin 1989 | Critical analysis / design synthesis | Journal version, *Communications of the ACM* 32(10), "The Case Against User Interface Consistency", <https://doi.org/10.1145/67933.67934>. Read in full apart from the reference list. | pp. 1164–1173 (Figs. 1–4) |
| Hutchins, Hollan & Norman 1985 | Foundational cognitive framework | Journal version, *Human–Computer Interaction* 1(4), "Direct Manipulation Interfaces", <https://doi.org/10.1207/s15327051hci0104_2>. Read in full apart from the reference list. | pp. 311–338 (Figs. 1–7) |
| Larson & Czerwinski 1998 | Empirical study | *Proceedings of CHI ’98*, "Web Page Design: Implications of Memory, Structure and Scent for Information Retrieval", <https://www.microsoft.com/en-us/research/wp-content/uploads/2016/12/chi98_webdesign.pdf>. Summary verified from secondary sources; verify section locators against full PDF. | pp. 25–32 (secondary summary) |
| McGrenere & Moore 2000 | Empirical study | *Proceedings of Graphics Interface 2000*, "Are We All in the Same 'Bloat'?", <https://graphicsinterface.org/wp-content/uploads/gi2000-25.pdf>. Summary verified from secondary sources; verify section locators against full PDF. | pp. 187–196 (secondary summary) |
| Ngo, Teo & Byrne 2003 | Theoretical model + small rating study | Journal version, *Information Sciences* 152, "Modelling interface aesthetics", <https://doi.org/10.1016/S0020-0255(02)00404-8>. Read in full apart from the reference list. | pp. 25–46 (Figs. 1–5, Tables 1–4) |
| Norman 1983 | Analytical framework / design rules | Journal version, *Communications of the ACM* 26(4), "Design Rules Based on Analyses of Human Error", <https://doi.org/10.1145/2163.358092>. Read in full apart from the reference list. | pp. 254–258 (Table I) |
| Parush, Nadir & Shtub 1998 | Empirical study (2×2×2×2 factorial) | Journal version, *International Journal of Human–Computer Interaction* 10(4), "Evaluating the Layout of Graphical User Interface Screens: Validation of a Numerical Computerized Model", <https://doi.org/10.1207/s15327590ijhc1004_3>. Read in full apart from the reference list. | pp. 343–360 (Figs. 1–4, Tables 1–4) |
| Sellen, Kurtenbach & Buxton 1992 | Empirical study (2 experiments) | Journal version, *Human–Computer Interaction* 7(2), "The Prevention of Mode Errors Through Sensory Feedback", <https://doi.org/10.1207/s15327051hci0702_1>. Read in full apart from the reference list. | pp. 141–164 (Figs. 1–8) |
| Tullis 1983 | Literature review / analytical framework | Journal version, *Human Factors* 25(6), "The Formatting of Alphanumeric Displays: A Review and Analysis", <https://doi.org/10.1177/001872088302500604>. Read in full apart from the reference list. | pp. 657–682 (Figs. 1–14, Table 1) |
| van Nimwegen et al. 2006 | Empirical study | *Proceedings of CHI 2006*, "The Paradox of the Assisted User: Guidance can be Counterproductive", <https://doi.org/10.1145/1124772.1124908>. Read in full apart from the reference list. | pp. 917–926 (Figs. 1–2, Tables 1–3) |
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

## Grossman, Dragicevic & Balakrishnan (2007), *Strategies for Accelerating On-line Learning of Hotkeys*

Pilot (n = 5) and formal between-subjects experiment (n = 42, Zipfian frequencies across 14 items in 6 menus) testing feedback-based and cost-based menu modifications for accelerating hotkey adoption. Verdict 1 (sharpens and challenges `DP4` / §7.2) and Verdict 3 (Ideas reported).

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP4`, §7.2 | pp. 1591–1592 | Printing hotkeys next to menu items is commonly ignored once the menu is open; meaningful mappings run out quickly as command count grows, leaving arbitrary mappings that are hard to learn. | stated |
| `DP4`, §7.2 | pp. 1595, 1599 | In the pilot (n = 5), aggressive visual hints (hover replacement, blinking, cursor-following) failed to beat traditional menus (50.0% vs. 57.1% hotkey use) and were negatively perceived because visual attention immediately returns to the primary task; a 2 s menu delay was rated a hindrance (2.2/7). | figure |
| `DP4`, §7.2 | pp. 1597–1598; Fig. 5 | In the formal experiment (n = 42), 7 of 14 control participants had 0% hotkey use despite speed incentives (28.9% overall vs. 66.6% audio and 72.8% disabled, p < .0001). | figure |
| `DP4`, §7.2 | p. 1598; Fig. 6 | Even among participants who adopted hotkeys, hotkey use rose steeply with item frequency (from ~15% at frequency 1 to ~90% at frequency 12). | figure |
| `DP4`, §2 | pp. 1598, 1600; Fig. 7 | Learning hotkeys slowed Block 1 before paying off from Block 4 onward (2.55 s disabled / 2.62 s audio vs. 2.93 s control); even a small upfront transition cost causes users to discard faster expert techniques without motivation or a smooth bridge. | stated |
| `DP4`, §7.2 | — | Reserve memorable hotkeys for genuinely frequent commands and rely on browsable menus and command-palette search for the long tail; keep shortcut labels in menus for motivated users without expecting them alone to teach hotkeys, and do not adopt speech audio, flashing hints, forced delays, or disabled menu items as defaults. | ours |

## Grudin (1989), *The Case Against User Interface Consistency*

Critical analysis of internal, external, and analogic consistency across five design cases (household knives, keypads/cursors, keyboards, menu defaults, abbreviations, and "Print Folder"), arguing that task context must outrank blanket consistency. Verdict 2 (qualifies `DP1` and adds the anti-architecture-mirroring guardrail).

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP1` | pp. 1164–1165 | Placing objects by formal category (all knives in one drawer) is "consistent" and easy to learn, yet organizing by context of use and task makes them easier to use. | stated |
| `DP1`, `DP5` | pp. 1165–1166 | Consistency has three often-conflicting forms: internal (self-consistency), external (with other software the user knows), and analogic (correspondence to the world outside computing). | stated |
| `DP1` | pp. 1166–1168; Figs. 1–2 | Ease of initial learning can conflict with skilled ease of use ("we generally build user interfaces, not learner interfaces"); task- and motor-driven designs (`+` above `Enter`, inverted-T cursor keys) beat more "consistent" layouts. | stated |
| `DP1`, `DP2` | pp. 1168–1169; Fig. 3 | No blanket menu-default rule works across all tasks: "last item accessed" fits repeated formatting, toggling Copy/Paste fits clipboard work, and irreversible operations must still default to Cancel. | stated |
| `DP1`, `DP4` | pp. 1170–1171; Fig. 4 | The most available consistency is often the most harmful: mapping internal software architecture onto the UI (e.g., printing a folder as a list of pointers, or grouping menus/regions by implementation or data type) serves developer familiarity at the expense of user tasks. | stated |
| `DP1` | pp. 1171–1172 | A "fully consistent system" is unachievable; treat consistency as a fallback when task knowledge does not constrain the design and as a guard against unmotivated low-level inconsistency (e.g., `Quit` vs. `Exit`), while letting real task context override it when warranted. | stated |
| `DP1`, `DP4` | — | Never let CurveBook's internal crate boundaries, command IDs, or data structures dictate menu or dialog organization when the scientist's workflow groups tasks differently. | ours |

## Hutchins, Hollan & Norman (1985), *Direct Manipulation Interfaces*

Foundational cognitive account decomposing "directness" into semantic/articulatory distance across the Gulfs of Execution and Evaluation and direct engagement via a model world with inter-referential I/O, alongside an explicit analysis of where direct manipulation fails. Verdict 4 (adds Foundation §1.2) and Verdict 1 (strengthens `DP3`, `DP4`, `DP6`).

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| §1.2 | §2.1, pp. 318–319; Fig. 3, p. 319 | Interface distance arises from two unidirectional gulfs: the *Gulf of Execution* (bridging user goals to system actions) and the *Gulf of Evaluation* (bridging system output to user goals). | stated |
| §1.2 | §3.1–3.3, pp. 321–324; Figs. 4–5 | *Semantic distance* measures how directly and concisely the interface expresses domain intentions on input and shows the concepts the user needs to judge on output (rather than forcing mental computation from raw values). | stated |
| §1.2 | §3.4–3.5, pp. 329–332; Fig. 6, p. 331 | *Articulatory distance* measures how non-arbitrarily the physical form of an input action or output display maps to its meaning. | stated |
| §1.2, `DP3`, `DP6` | §2.2, pp. 318–320; §4, pp. 332–334 | *Direct engagement* requires a model-world metaphor with *inter-referential I/O* (an output representation can serve directly as an input target), rapid feedback, and an unobtrusive interface that does not intrude as a third-person intermediary. | stated |
| §1.2 | §3.3, pp. 326–327 | Automatization through heavy practice can make even a poorly designed interface *feel* direct to experts without reducing semantic distance; practice gives the system undeserved credit for user effort. | stated |
| `DP4` | §3.3, pp. 325–326 | Pushing an interface closer to specialized domain intentions makes those tasks concise at the cost of generality and vocabulary growth (Lisp/UNIX warning: huge lexicons become hard to learn and maintain). | stated |
| §1.2 | §6, pp. 335–337 | Direct manipulation is not a panacea: repetitive operations (better scripted), abstractions over sets/variables, and high-precision control (better entered symbolically or system-assisted) are poorly served by mimetic action alone; an invisible interface also cannot overcome poor understanding of the task domain itself. | stated |
| §1.2 | — | Pair direct manipulation for concrete spatial work (grid, graph canvas, annotations, layouts) with exact symbolic fields (Inspector), structured analysis dialogs, and CLI/MCP scripting for precision, abstraction, and repetition. | ours |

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

## Ngo, Teo & Byrne (2003), *Modelling Interface Aesthetics*

Proposes 14 geometric layout-aesthetics formulas and compares them against subjective low/medium/high beauty ratings of 5 multimedia/kiosk screens (Part 2, n = 180) and their content-free wireframe models (Part 1, n = 79). Verdict 1 (extends `DP8` and `DP3`) and Verdict 3 (`design-language.md`, `interface-design.md`).

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP3`, `DP8` | §1, p. 26 | Perceived interface aesthetics correlate strongly with perceived usability and support user confidence, learnability, and comprehensibility. | stated |
| `DP8` | §2.6, p. 32 | Visual unity is achieved by using related element sizes and leaving *less* space between elements inside a layout than at the outer margins. | stated |
| `DP8` | §2.8, p. 34; §2.10, pp. 34–35 | Simplicity minimizes alignment points, and regularity pairs minimal alignment points with consistent, standardized spacing between columns and rows. | stated |
| `DP8` | §2.11, p. 35 | Visual economy uses as few distinct element sizes as possible. | stated |
| `DP8` | §3, pp. 38–43; Figs. 1–5; Tables 2–4 | Content-free wireframes (n = 79) and real screens (n = 180) yielded identical High/Medium/Low aesthetic rankings, showing spatial structure drives aesthetic judgment independent of content; low-rated screens were fragmented (poor unity), irregular, and lacked size economy. | figure |
| `DP3`, `DP8` | §2.1, p. 27; §4, p. 44 | Colour, darker tones, larger areas, and irregular shapes carry heavier optical weight than small, monochrome, regular controls. | stated |
| `DP8` | §3, pp. 38–40; §4, p. 44 | *Evidence boundary:* The study tested only 5 multimedia/kiosk screens on a 3-point scale with equal unweighted metrics; full-screen 4-quadrant symmetry, golden-rectangle proportions, and 50% target density do not transfer to narrow, vertical, scrollable desktop inspectors. | ours |

## Norman (1983), *Design Rules Based on Analyses of Human Error*

Classifies action slips (mode, description, capture, and activation errors; Table I, p. 255) and derives cognitive-engineering design rules to minimize both their occurrence and their consequences. Verdict 2 (adds `DP7`; extends `DP1`).

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP7` | p. 254; Table I, p. 255 | *Mistakes* are errors in forming an intention, whereas *slips* are errors in executing a proper intention; most computer slips are system-induced and fall into mode, description, capture, and activation errors. | stated |
| `DP7` | p. 255 | Eliminating modes by creating separate controls for every operation can trade mode errors for description errors; designers must balance the tradeoff rather than treating mode elimination as free. | stated |
| `DP7` | pp. 255–256 (Rules 1C–3C) | Neat uniform rows of identical-looking controls invite description errors; organize screens and menus functionally (1C), make controls and headings perceptually distinct (2C), and make serious irreversible actions hard to do (3C). | stated |
| `DP1` | p. 256 | When users lack knowledge of an operation they rederive it by analogy with similar parts of the system, so inconsistent command structures directly induce errors. | stated |
| `DP7` | pp. 256–257 | Overlapping command sequences allow frequent actions to capture infrequent ones (capture errors); keep response sequences and menu patterns dissimilar across different classes of actions. | stated |
| `DP7`, `DP2` | p. 257 | Routine confirmation dialogs fail because habitual "Yes" responses become part of the same automatic slip ("Yes, yes, yes, yes. Oh dear!"); prefer reversibility (Undo, deferred deletion) and genuine friction for truly irreversible, high-consequence actions. | stated |
| `DP7`, §9 Q1 | p. 257 | Interrupted action sequences are forgotten when "out of sight, out of mind"; redisplay incomplete sequences or unanswered prompts so reminders remain visible. | stated |

## Parush, Nadir & Shtub (1998), *Evaluating the Layout of Graphical User Interface Screens*

Fully factorial 2×2×2×2 experiment (75 participants, 32 Windows 95 GUI dialogue boxes, 2,400 visual-search trials + pairwise 7-point preference ratings) validating a numerical layout-complexity model covering size uniformity, local density, alignment, and grouping. Verdict 1 (strongly validates and sharpens `DP8` on real GUI panels).

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP8` | §2.2, p. 347; Fig. 1, p. 348 | Evaluates GUI dialogue boxes on four layout factors: element size variation within control types, local-density uniformity (avoiding cramped clusters next to large empty gaps), alignment within/between/outside groups, and visual grouping (frames and titles). | stated |
| `DP8` | §4.2, p. 355; Table 2 & Fig. 3, p. 354 | Alignment (F(1,63) = 26.49, p < .001), Grouping (F(1,63) = 7.33, p < .01), and Local Density (F(1,63) = 4.65, p < .05) each significantly affected visual-search time, with a four-way interaction (F(1,63) = 10.96, p < .01); poor alignment combined with poor local density yielded the slowest searches (worst condition 1.68 s vs. 0.85 s best). | figure |
| `DP8` | §4.2, pp. 355–356; Table 3, p. 356 | Users preferred well-designed screens on every pair; relative preference weights ranked Alignment (.32) > Grouping (.28) > Size (.23) > Local Density (.16), showing users subjectively under-notice local-density defects even when those defects slow search. | figure |
| `DP8` | §4.4, pp. 356–357; Fig. 4, p. 357 | Distribution order (alignment and grouping) had the strongest significant regression effect on search time (p = .02), and the preference-weighted model correlated strongly with mean search times (r = .69). | figure |
| `DP8` | §5.1–5.2, pp. 357–358 | Visual search degrades nonlinearly when several layout guidelines are violated simultaneously (vs. a single minor violation); element size variation alone did not significantly affect search time. | stated |

## Sellen, Kurtenbach & Buxton (1992), *Prevention of Mode Errors Through Sensory Feedback*

Two controlled experiments on a simulated `vi` editing task with a concurrent distractor comparing visual mode feedback (whole-screen dark pink), keyboard switching, a latching foot pedal, and a sustained (nonlatching) foot pedal. Verdict 2 (adds `DP7`) and Verdict 3 (`interface-design.md`).

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP7` | §1, p. 144 | Mode feedback varies along five dimensions: sensory modality, reactive vs. proactive, transient vs. sustained, demanding vs. avoidable, and user-maintained vs. system-maintained. | stated |
| `DP7` | §2.2–2.3, pp. 149–153; Figs. 2–5 | In Experiment 1 (12 experts, 12 novices), both sustained kinesthetic and whole-screen visual feedback reduced mode errors, but kinesthetic feedback explained ~3× more variance (11.0%–15.6% vs. 4.1%–4.8%) and was the only condition that significantly cut post-interruption resume time. | figure |
| `DP7` | §2.3, pp. 155–156; §3.3, p. 161 | Experts did not outgrow mode errors (making more on average than novices, though recovering faster) and developed defensive habits such as hitting extra `Escape` keys when mode state was uncertain. | stated |
| `DP7` | §3.2–3.3, pp. 157–160; Figs. 6–7 | In Experiment 2 (15 `vi` experts), the sustained pedal produced significantly fewer conservative mode errors (mean 1.7 vs. 5.1 latching, 5.9 keyboard) and faster completion (552 s vs. 603 s, 619 s); the latching pedal was no better than the keyboard, proving active user maintenance — not the foot limb itself — drove the gain. | figure |
| `DP7` | §4, pp. 162–163 | Because even whole-screen visual mode cues are avoidable and weaker than kinesthetic maintenance, subtle visual cues (cursor shape, menu color) are especially fragile; for frequent temporary A–B–A interim tasks, prefer user-maintained (hold-to-engage) modes over latching toggles. | stated |
| `DP7`, `interface-design.md` | — | Prefer hold-to-engage interactions (e.g., Space-to-pan, Shift-constrained drag) over sticky latching tool modes for frequent temporary canvas/grid tasks, and keep any unavoidable latching mode prominently marked with effortless Escape return. | ours |

## Tullis (1983), *The Formatting of Alphanumeric Displays*

Literature review and analytical framework distilling formatted-display ergonomics into four objectively measurable spatial characteristics (overall density, local density, grouping, and layout complexity), illustrated on before/after CRT screens. Verdict 2 (adds `DP8`) and Verdict 3 (`design-language.md`, `interface-design.md`).

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP8` | p. 658 | Unlike narrative prose, formatted displays (menus, panels, forms) are *searched and selectively encoded* rather than read left-to-right, top-to-bottom. | stated |
| `DP8` | pp. 658–659; Figs. 1–2; Table 1, p. 679 | Redesigning a narrative display into a structured, grouped, aligned display cut mean question-answering time from 8.3 s to 5.0 s (Tullis, 1981), accompanied by lower overall density (17.9% → 10.8%), lower local density (58.0% → 35.6%), smaller discrete groups (3 groups averaging 13.3° → 13 groups averaging 5.2°), and 28% lower layout complexity (134 → 96 bits). | figure |
| `DP8` | pp. 662–664 | Empirical search and decision-making studies consistently show that adding irrelevant items beyond what the task needs degrades response time and accuracy (overall density). | stated |
| `DP8` | pp. 664–668; Figs. 3–6 | Local density (packing within the eye's ~5° high-acuity span) follows an inverted-U curve: excessive tightness degrades reading and search via lateral masking, while excessive spread increases eye-movement time. | stated |
| `DP8` | pp. 668–674; Figs. 7–10 | Breaking an undifferentiated block into small, bounded functional groups near the ~5° visual span aids lookup and isolates key items from surrounding noise. | stated |
| `DP8` | pp. 674–677; Figs. 11–12 | Layout complexity (Bonsiepe's information-theoretic distribution order of horizontal and vertical starting positions) drops sharply when items snap to a small number of vertical alignment stops ("tab stops"): Stewart's redesign cut unique horizontal positions from 22 to 6, halving horizontal complexity (140 → 67 bits) and cutting total complexity by 37% (262 → 165 bits). | figure |
| `DP8` | pp. 675, 679–680 | *Evidence boundary:* As of 1983, layout complexity itself lacked isolated controlled empirical testing (and all four metrics were confounded in Tullis 1981); pair with later GUI dialog-layout validation (e.g., Parush, Nadir & Shtub 1998). | stated |
| `DP8`, `design-language.md`, `interface-design.md` | — | Apply to CurveBook inspectors, dialogs, and menus: enforce a small fixed set of alignment stops, forbid ragged multi-row wrapping pill clouds for multi-option pickers, break expanded disclosures (`Advanced`) into bounded sections, prevent label truncation, and ensure slider ticks/labels/thumbs match their scale. | ours |

## van Nimwegen et al. (2006), *Paradox of the Assisted User*

Between-subjects 2×2 experiment (n = 43) testing externalized legal-move highlighting vs. internalization crossed with Need for Cognition on five conference-scheduling constraint tasks. Verdict 2 (adds the over-assistance guardrail in §2).

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| §2 | p. 917 | Externalizing operator applicability by greying out menu items relieves working memory but in complex software often frustrates users who do not know *why* an item is disabled. | stated |
| §2 | pp. 922–923; Tables 1–2 | Internalization subjects paused significantly longer before their first move (18.9 s vs. 14.4 s, p < .05) and between moves (4.8 s vs. 3.9 s, p < .05), and solved the tasks with significantly fewer superfluous moves (2.46 vs. 4.27, p < .05) in similar total time. | figure |
| §2 | pp. 923–924; Table 3 | Externalization subjects reported feeling stuck ("sometimes I did not know how to proceed") significantly more often (p < .02); Need for Cognition had no significant effect, and no measure favored externalization. | figure |
| §2 | pp. 924–925 | Showing only the outcome of rules (which moves are allowed) encourages display-based trial-and-error rather than plan-based thinking; in domains where errors are costly or understanding underlying rules matters, over-assisting interfaces can be counterproductive. | stated |
| §2, `DP2`, `DP4` | — | Offload mechanical software friction rather than scientific judgment; when CurveBook recommends a default or disables an option, state the underlying constraint/reason rather than silently filtering choices. *(Caveat: lab task used legal-slot highlighting on scheduling problems, not explanatory statistical guidance.)* | ours |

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
| Audit CurveBook's canvas tools and grid interactions for latching modes that should be hold-to-engage (A–B–A, e.g., Space-to-pan vs. sticky Pan tool) | Sellen, Kurtenbach & Buxton 1992 | `interface-design.md` / `ROADMAP.md` | Open |
| Audit destructive actions in CurveBook: replace routine Yes/No confirmations with Undo/deferred-delete where reversible, and use explicit friction (e.g., named action button) where truly irreversible | Norman 1983 | `interface-design.md` | Open |
| Audit CurveBook's shortcut table: reserve memorable hotkeys for genuinely frequent commands and rely on the command palette / menus for the long tail | Grossman, Dragicevic & Balakrishnan 2007 | `interface-design.md` / `crates/ui-egui` | Open |
| Consider keyboard menu mnemonics (e.g., `Alt` menu-bar access on Windows/Linux) or an opt-in shortcut discovery aid rather than expecting passive menu labels to teach shortcuts | Grossman, Dragicevic & Balakrishnan 2007 (p. 1600) | `interface-design.md` / `ROADMAP.md` | Open |
| Check high-precision canvas/inspector interactions and batch workflows against §6: every direct-manipulation drag should have an exact symbolic counterpart in the Inspector, and repetitive multi-sheet tasks should stay scriptable via CLI/MCP | Hutchins, Hollan & Norman 1985 (§6, pp. 335–336) | `interface-design.md` | Open |
| Review disabled menu/dialog options and setup wizards so they state the underlying statistical or structural constraint (rather than opaque greying-out or hand-holding that hides the rule) | van Nimwegen et al. 2006 (pp. 917, 924–925) | `interface-design.md` | Open |
| Audit CurveBook's menus and dialogs for "architecture-mirroring consistency" (e.g., grouping commands by engine/crate or data-type taxonomy rather than the scientist's task) | Grudin 1989 (pp. 1170–1171) | `interface-design.md` / `docs/design-philosophy.md` | Open |
| Audit inspectors and dialogs (starting with Graph Inspector) against `DP8`: enforce a strict alignment grid, replace ragged multi-row wrapping pill clouds (e.g., color palettes, CVD preview) with aligned pickers/dropdowns, add explicit section boundaries inside expanded disclosures (`Advanced`), eliminate label truncation, and fix slider tick/label alignment | Tullis 1983 (pp. 664–677, Figs. 9–12) | `design-language.md` / `interface-design.md` | Open |
| Enforce inspector spacing unity (outer pane padding and inter-section gaps strictly larger than intra-group row spacing) and control-size economy (standardize input/picker widths rather than content-sized wrapping pills) | Ngo, Teo & Byrne 2003 (§2.6, §2.10–2.11) | `design-language.md` | Open |
| Add a wireframe / bounding-box "squint check" to UI review (checking within/between-group alignment, explicit group boundaries, and local-density balance) before polishing colours or typography | Ngo, Teo & Byrne 2003 (Tables 3–4); Parush, Nadir & Shtub 1998 (§4.2, §5.2) | `interface-design.md` | Open |
