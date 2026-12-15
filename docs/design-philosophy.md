# CurveBook Design Philosophy (User Experience)

> [!CAUTION]
> **DRAFT — DO NOT REFERENCE AS POLICY.**
> This document is an active, unstable working draft under heavy iteration. **Agents and contributors MUST NOT treat this file as policy, cite it as a binding rule, or implement changes solely because they are written here.**
> All binding rules live in the [existing design specs](#6-where-the-rules-live-today) (`docs/interface-design.md`, `docs/design-language.md`, `docs/figure-design.md`, `docs/documentation-design.md`, and `AGENTS.md`).

**Scope boundary.** "Design" here means the **user experience itself**: navigation, menus, command discovery, dialogs, feedback, recovery from mistakes, accessibility and visual hierarchy of the application chrome. The opening statement (*Opinionated, and we show our work*) and §§1.1, 2–3 are shared framing with the [Statistical Philosophy](statistical-philosophy.md) and the separate **Visualisation Philosophy** (currently anchored in [Figure Design](figure-design.md)), while §4 defines CurveBook's UX principles. Keeping the three separate stops interface ergonomics from getting muddled with data visualisation or statistical methodology.

## 1. The philosophy

> **Opinionated, and we show our work.** CurveBook makes deliberate choices about statistics, figures and the interface. It makes consequential defaults visible and gives scientists a way to choose a defensible alternative. Results show how they were produced. Design decisions state their reasons and how far the evidence supports them.

Scientists bring the question, the experimental design and the judgment needed to draw a conclusion. CurveBook can recommend a method when it has the facts the recommendation depends on. It can also make the routine parts of the work familiar, so someone coming back after weeks away can pick up where they left off. Stable labels and locations serve both returning users and frequent users who work by keyboard or search.

### 1.1 The scientist's work

Use the investigative cycle (Problem, Plan, Data, Analysis, Conclusion) to review what a scientist needs to know or do at each point. Scientists continually shuttle between domain context, data representations and statistical results — a surprising fit can send someone back to inspect their data or revisit the question, and a collaborator can enter the cycle by reopening a project months later. Because mechanical calculation is the easy part of applying a technique compared with recognising applicability and interpreting results in context, CurveBook's interface should put its weight on those surrounding steps. Sharing is a task in its own right, and reproducibility starts at import. [Wild and Pfannkuch, 1999](design-philosophy-sources.md#wild--pfannkuch-1999-statistical-thinking-in-empirical-enquiry)

| Work | What CurveBook should support |
|---|---|
| Problem | Keep the question and its context with the project so the result can be read in light of both (statistical scope in [Statistical Philosophy](statistical-philosophy.md); UX owns the capture surface). |
| Plan | Capture the parts of the design that affect the analysis, such as the experimental unit and whether observations are paired (method rules in [Statistical Philosophy](statistical-philosophy.md); UX owns asking cleanly at setup). |
| Data | Make import problems, transformations and exclusions visible. Keep a way back to the source data. |
| Analysis | Show the method that ran, the settings it used, the data it used and changes that affect the result. |
| Conclusion | Put estimates, uncertainty and relevant diagnostics where the scientist can use them to interpret the result. |
| Share and reproduce | Carry the method and provenance forward in the project or methods report. Make the choices that affect interpretation recoverable from what is shared. |

Finding a command, recovering from a mistake and returning to earlier work matter throughout. The task determines what a surface needs to make possible. The shared principles determine how it makes that clear, predictable and accessible.

### 1.2 Foundations: distance, engagement, and when to stay symbolic

CurveBook evaluates its interface through two cognitive dimensions: **distance** across the Gulfs of Execution and Evaluation, and **direct engagement** with the objects of work. [Hutchins, Hollan and Norman, 1985](design-philosophy-sources.md#hutchins-hollan--norman-1985-direct-manipulation-interfaces)

- **Shorten both gulfs.** On the execution side, express commands and settings in the scientist's domain concepts rather than low-level software mechanics. On the evaluation side, display the quantity the scientist needs to judge directly (for example, fit status, residuals or stale indicators) rather than forcing mental computation from raw intermediates.
- **Act directly on visible objects.** Where the task is spatial or concrete (the data grid, graph canvas, annotations and page layouts), treat outputs as manipulable objects (*inter-referential I/O*): clicking a series, annotation, result or sheet should let the scientist act on it directly, with rapid, unobtrusive feedback.
- **Do not confuse practice with short distance.** Experienced users can automate clumsy workflows until they *feel* direct, giving the interface undeserved credit for their practice. Judge semantic distance for returning and occasional users, not only daily experts.
- **Pair direct manipulation with symbolic controls.** Direct manipulation is weak for exact numeric precision, abstractions over sets or study designs, and repetitive batch work. CurveBook pairs direct canvas manipulation with exact symbolic fields (the Inspector), structured setup dialogs (analyses) and scriptable automation (CLI/MCP).

### 1.3 The feel of CurveBook: drafting table and calibrated instrument

Where some design systems build around translucent glass or playful tactile cards, CurveBook's physical compass is **a drafting table holding white paper and calibrated instruments**:

- **Material feel (paper on a neutral bench).** Chrome stays matte and neutral so opaque sheets — data grids, results, and always-white figure paper — carry the visual weight (`DP3`). Colour behaves like printing ink rather than highlighter, and hierarchy comes from opaque surface planes and spacing rather than nested boxes (`DP8`).
- **Interaction feel (calibrated instrument, not bouncy app).** High-frequency work responds immediately without theatrical motion (`DP6`); direct manipulation tracks 1:1 and stays interruptible; temporary modes prefer hold-to-engage over sticky latches (`DP7`); and nothing pulses, blinks, or drifts while the scientist is thinking.
- **Compass, not skeuomorphism.** Use this feel as a tie-breaker when specs are silent — never as a reason to give up software strengths such as Undo, live recomputation, or command-palette search. Its three craft touchstones are **Swiss grid typography** (alignment and typographic hierarchy over decorative boxes), **calibrated industrial instruments** (quiet, purposeful, zero-decoration controls in the Dieter Rams / Braun tradition), and **ink-on-paper print craft** (white paper carrying the work with restrained ink accents, reflected concretely in [`design-language.md`](design-language.md)) — grounded throughout by the empirical HCI literature in [`design-philosophy-sources.md`](design-philosophy-sources.md).

---

## 2. When to take a position

First ask what the choice could change, who has the information needed to decide and what it costs to undo. A choice deserves more attention if it changes a scientific conclusion, obscures how a result was made or makes a common task hard to find.

- **Recommend a default** when the grounds are clear and CurveBook knows they apply. Show what was selected and make defensible alternatives easy to reach.
- **Ask for the missing fact** when the scientist knows something the software cannot infer. Scientists know their experimental design and measurement semantics (units, pairing, nesting, counts vs. continuous) even when they do not know the statistical name for the resulting model: ask for those concrete facts in plain domain terms first, explain how the inferred method follows from them, and keep method selection separate from fitted results or *p*-values so setup does not invite unintentional *p*-hacking. [Jun, Seo, Heer and Just, 2022](design-philosophy-sources.md#jun-seo-heer--just-2022-tisane)
- **Explain the choice** when several consequential options remain defensible. Name the assumption or trade-off that would lead someone to choose each one. A visible, easily reversible default can still help if the choice can be checked before someone relies on the result.
- **Use the shared pattern** for routine presentation decisions. A panel header can inherit its height from the common layout. A departure that makes a warning easier to see has a reason worth recording.
- **Beware over-assisting on scientific judgment.** Offload mechanical work (formatting, syntax, bookkeeping), not the scientist's own reasoning. Showing only which actions are "allowed" without exposing the underlying constraint can push users into display-based trial-and-error rather than plan-based thinking, leading to more superfluous moves and feeling stuck more often. When CurveBook recommends a default or disables an option, state the underlying reason so the scientist stays actively engaged in the choice. [van Nimwegen et al., 2006](design-philosophy-sources.md#van-nimwegen-et-al-2006-paradox-of-the-assisted-user)

For a consequential or surprising choice, record the decision, its reason and the strength of the evidence. Say what users can change, what the trade-off is and where they can see it. Cite research for the claim it supports. Name convention, familiarity or judgment when that is the basis. Routine spec rules can share a rationale at the level where the choice was made.

Use the [source triage and reading notes](design-philosophy-sources.md) to record what a source supports and which decision it bears on.

## 3. Where we show our work

- **At the decision.** Show the selected method or setting and the input or assumption that could change the choice. Keep the short explanation close to the control and make fuller detail easy to reach.
- **At the result.** Show which data and method produced it. If it could not recompute, put the stale status where someone reading or exporting the result will notice it. A quiet header gives way to a status cue that matters. [Interface feedback and progress](interface-design.md#8-feedback-and-progress)
- **In the methods report and saved work.** Carry the settings actually used and relevant transformations or exclusions forward so someone can reconstruct what happened after closing the dialog or reopening the project.
- **In the manual and specs.** Explain when to use a feature and what its output means in the manual. Record the design rationale and its limits in the owning spec.

---

## 4. Principles

### DP1 One hand everywhere *(draft)*

**Position.** Avoid unmotivated inconsistency: the same action, word and cue carry the same meaning across dialogs, results, figures and the manual so a scientist who learns one workflow can reuse that knowledge on another. When people do not know an operation, they rederive it by analogy with similar parts of the software — so inconsistent command structures directly induce errors. [Norman, 1983](design-philosophy-sources.md#norman-1983-design-rules-based-on-analyses-of-human-error)

Treat consistency as a **default when task needs do not pull apart**, not an end that overrides the scientist's work. Internal consistency, external platform familiarity and real-world analogy routinely collide, and ease of initial learning can conflict with skilled ease of use: when a specific task clearly benefits from a task-tailored pattern (such as different defaults for reversible versus irreversible actions), let the task win and record why. Above all, **never mirror internal software architecture onto the interface** — do not group menus, dialogs or screen regions around internal data types or code boundaries when the scientist's workflow groups them differently. [Grudin, 1989](design-philosophy-sources.md#grudin-1989-the-case-against-user-interface-consistency)

The interface, figure and documentation specs apply this to interaction, exports and label consistency. [Interface design](interface-design.md), [Figure design](figure-design.md), [Documentation design](documentation-design.md)

---

### DP2 The scientist stays in control and can see what happened *(draft)*

**Position.** Show the result of an action, make dependencies between source data and derived outputs visible, and offer Undo for reversible edits. The scientist decides when to change source data, switch methods or overwrite a file. Derived work can recompute in response to an edit while preserving the chosen method and making its status clear.

Match interruption and commitment to consequence. Routine status (recomputation, stale flags, provenance) sits passively near the work without breaking context; modal alerts are reserved for critical decisions and kept brief so they keep their force and do not compound interruption. Reversible previews may respond immediately during an interaction — and in open-ended exploratory work (comparing candidate models, transforms, or figure styles), non-destructive previews on the scientist's own data beat blind apply-and-undo loops — while destructive or consequential actions wait for explicit commitment. [Green and Petre, 1996](design-philosophy-sources.md#green--petre-1996-cognitive-dimensions-of-notations), [Trafton et al., 2003](design-philosophy-sources.md#trafton-et-al-2003-preparing-to-resume-an-interrupted-task), [Apple HIG: Feedback](design-philosophy-sources.md#apple-hig--feedback-platform-guideline), [Freiberg, 2023](design-philosophy-sources.md#freiberg-2023-invisible-details-of-interaction-design-practitioner-essay), [Terry and Mynatt, 2002](design-philosophy-sources.md#terry--mynatt-2002-side-views-design-concept), [Feedback and recomputation](interface-design.md#8-feedback-and-progress)

---

### DP3 The work carries the weight *(draft)*

**Position.** Once the method is sound, make the result a pleasure to read. Give the data, results and figures most of the space and visual emphasis. Use typography, spacing and colour to make the important comparisons easy to see and the page feel finished. Make the command target, warnings and stale results prominent whenever missing them would affect the work. Convey their meaning through words and accessible cues as well as colour.

Use chrome colour sparingly and only for a small set of consistent, learned roles (selection, warnings, stale status, a few stable landmarks) paired with text or shape: known redundant colour speeds search, whereas unlearned or excessive chrome colour interferes with reading and dilutes real signals. Quiet controls still need clear labels, focus and affordances. [Christ, 1975](design-philosophy-sources.md#christ-1975-review-and-analysis-of-color-coding-research-for-visual-displays), [Visual principles](design-language.md#1-principles), [Non-visual accessibility](interface-design.md#9-non-visual-accessibility)

---

### DP4 A known place for everything *(draft)*

**Position.** Give each command a predictable home based on what it acts on, using frequency to decide how close to the work it appears. Keep a browsable route for recognition and search for people who know a name or synonym. Tuck specialist methods into predictable homes rather than deleting them, cluttering the common path, or leaving faded/blocked "training-wheels" controls sitting in place — while preserving lightweight named scent (collapsed `Advanced` sections, browsable menus, search) because hiding features improves common-task findability at the cost of incidental awareness ([Findlater and McGrenere, 2007](design-philosophy-sources.md#findlater--mcgrenere-2007-evaluating-reduced-functionality-interfaces)). Reserve memorable shortcuts for genuinely frequent commands rather than expecting passive menu labels to teach them or using disruptive push tips, and support revisitation and strategic batching (reusable styles, templates, recent commands) so returning users can grow past repetitive clicking ([Grossman, Dragicevic and Balakrishnan, 2007](design-philosophy-sources.md#grossman-dragicevic--balakrishnan-2007-strategies-for-accelerating-on-line-learning-of-hotkeys), [Cockburn, Gutwin, Scarr and Malacria, 2014](design-philosophy-sources.md#cockburn-gutwin-scarr--malacria-2014-supporting-novice-to-expert-transitions), [Findlater and McGrenere, 2004](design-philosophy-sources.md#findlater--mcgrenere-2004-static-vs-adaptive-vs-adaptable-menus), [McGrenere and Moore, 2000](design-philosophy-sources.md#mcgrenere--moore-2000-are-we-all-in-the-same-bloat)).

- **DP4.1 Browsing and working.** Menus and the command palette provide routes to find commands. The toolbar, Inspector and context menus bring applicable actions close to the current work. Shortcuts give frequent actions another route. Keep this set of routes small and distinct rather than multiplying competing ways to trigger the same action, which adds decision overhead ([Cockburn, Gutwin, Scarr and Malacria, 2014](design-philosophy-sources.md#cockburn-gutwin-scarr--malacria-2014-supporting-novice-to-expert-transitions)).
- **DP4.2 Place by object, then by frequency.** Put a command near the sheet or object it acts on when it earns space there. Use the existing action ranks to decide where it appears. [Interface design, I4.1–I4.3](interface-design.md#4-commands-and-action-hierarchy)
- **DP4.3 Put settings with their method.** Put a correction or other parameter in the analysis dialog where people can see what it belongs to. Give less common settings a clearly named group.
- **DP4.4 Respect the space budget.** When a surface fills up, use the existing overflow order. Consider a top-level category when it would give a family of actions a clearer home. [Interface design, I4.2–I4.3](interface-design.md#4-commands-and-action-hierarchy)
- **DP4.5 Preserve learned locations.** Keep menu order and 2D toolbar positions stable across uses rather than rearranging, tab-switching, mutating contextual options bars on sub-selection, or dynamically reflowing learned coordinates on resize — relying on bounded command groups, corner/edge anchors, and distinctive visuals so users form durable spatial memory quickly. Pin global toolbar landmarks at the outer edges across all sheet types, swap only one clearly bounded middle zone as a unit between sheet types (keeping detailed object formatting in the Inspector), and within a sheet type keep applicable actions in place as selection changes, overflow cleanly when space narrows, and explain why an action is disabled. [Interface design, I4.7](interface-design.md#4-commands-and-action-hierarchy), [Scarr, Cockburn, Gutwin and Bunt, 2012](design-philosophy-sources.md#scarr-cockburn-gutwin--bunt-2012-improving-command-selection-with-commandmaps), [Uddin and Gutwin, 2021](design-philosophy-sources.md#uddin--gutwin-2021-the-image-of-the-interface)
- **DP4.6 Search in the scientist's words.** No single label — however carefully chosen — matches most first-try queries. Index rich aliases alongside plain-language descriptions so searching for “dose response” surfaces **Nonlinear Regression (Curve Fit)**, and disambiguate matches by displaying each command's canonical name with a brief description so users recognize the right method and learn standard terms over time ([Furnas, Landauer, Gomez and Dumais, 1987](design-philosophy-sources.md#furnas-landauer-gomez--dumais-1987-the-vocabulary-problem-in-human-system-communication)). In non-English locales, search matches both the active locale's scientific vocabulary and canonical English statistical terms ([Guo, 2018](design-philosophy-sources.md#guo-2018-non-native-english-speakers-learning-computer-programming)).
- **DP4.7 Keep navigation shallow enough to scan.** Start with named groups and use a submenu only when its label makes the path clearer; deep nesting penalizes search far more than moderate breadth. [Larson and Czerwinski, 1998](design-philosophy-sources.md#larson--czerwinski-1998-breadth-vs-depth-in-navigation-hierarchies)
- **DP4.8 Review the placement.** Ask what the command acts on, who needs it frequently and where someone would look for it the first time. If it gets visible space, consider how that affects the existing actions.

**First menu case.** A reviewer asks for a different correction in an existing analysis. Walk through how a scientist would find the setting, confirm which analysis it applies to, and find it again after returning to the project. Compare browsing from the results sheet with opening the analysis settings from the main menu. Check whether each route uses the same label and makes the action's target clear.

---

### DP5 Familiar placement *(draft)*

**Position.** Start from familiar platform and scientific-workflow conventions, preserving the shared high-level workflow and conceptual structure — where positive skill transfer actually lives — rather than cloning surface chrome or command syntax. Explain any departure by the task it improves and weigh that gain against the cost of relearning ([Singley and Anderson, 1985](design-philosophy-sources.md#singley--anderson-1985-the-transfer-of-text-editing-skill)). Because scientists routinely alternate between CurveBook and legacy tools across collaborations, avoid "almost-the-same" lookalike layouts or subtly altered shortcuts: a clearly distinct visual identity (`§1.3`) paired with recognition-friendly visible cues triggers a clean context switch and protects alternating users from negative transfer ([Raissi et al., 2020](design-philosophy-sources.md#raissi-dimara-berry-gray--bailly-2020-retroactive-transfer-phenomena-in-alternating-user-interfaces)). Extending webpage first-impression research to desktop workspaces, we treat familiarity and visual tidiness as reinforcing rather than interchangeable: stripping clutter will not make an unfamiliar workspace feel at home, and familiar landmarks will not excuse cluttered chrome (`DP8`). Apply CurveBook's own visual and interaction design within the clean-room rules. [Platform conventions](interface-design.md#1-platform-conventions), [Clean-room policy](clean-room.md), [Tuch et al., 2012](design-philosophy-sources.md#tuch-et-al-2012-the-role-of-visual-complexity-and-prototypicality)

---

### DP6 Immediate, interruptible, and quiet in motion *(draft)*

**Position.** High-frequency, low-novelty desktop actions — opening menus or the command palette, navigating cells and lists, and recomputing results — should appear immediately so repeated work never feels sluggish. Direct manipulation tracks input without lag and stays interruptible, never locking the user into waiting for a transition. Use motion only when it clarifies a spatial relationship or briefly guides attention, never as decoration or the sole carrier of vital information, and honour the operating system's Reduce Motion setting. [Motion rules](design-language.md#9-motion), [Freiberg, 2023](design-philosophy-sources.md#freiberg-2023-invisible-details-of-interaction-design-practitioner-essay) *(practitioner craft)*, [Apple HIG: Motion](design-philosophy-sources.md#apple-hig--motion-platform-guideline) *(platform convention)*

---

### DP7 Prevent slips, don't just rely on Undo *(draft)*

**Position.** Distinguish *mistakes* (choosing the wrong method or intention, addressed by §2) from *slips* (carrying out a proper intention wrongly: mode, description, capture and activation errors) and make common slips hard to trigger and easy to survive. Prefer user-maintained (hold-to-engage) controls over latching modes for frequent temporary tasks; keep distinct and destructive action classes visually and structurally separate rather than in lookalike rows; prefer reversibility over habitual "Yes/No" confirmations (reserving deliberate friction for genuinely irreversible actions); and keep interrupted operations visible so unfinished work does not vanish out of sight. [Norman, 1983](design-philosophy-sources.md#norman-1983-design-rules-based-on-analyses-of-human-error), [Sellen, Kurtenbach and Buxton, 1992](design-philosophy-sources.md#sellen-kurtenbach--buxton-1992-prevention-of-mode-errors-through-sensory-feedback)

---

### DP8 Predictable grid, bounded groups, and balanced density *(draft)*

**Position.** Formatted panels, inspectors, dialogs and menus are *scanned*, not read linearly. Disciplined alignment, explicit functional grouping and balanced local density govern visual-search speed — and violating them together compounds nonlinearly ([Tullis, 1983](design-philosophy-sources.md#tullis-1983-the-formatting-of-alphanumeric-displays); [Parush, Nadir and Shtub, 1998](design-philosophy-sources.md#parush-nadir--shtub-1998-evaluating-the-layout-of-graphical-user-interface-screens)) — while visual order, low clutter, clear figure–ground contrast and restrained chrome colour shape immediate aesthetic impressions ([Miniukovich and De Angeli, 2015](design-philosophy-sources.md#miniukovich--de-angeli-2015-computation-of-interface-aesthetics)).

Keep controls aligned inside small, clearly bounded groups, show only context-relevant controls so edges stay uncrowded and the work carries visual weight (`DP3`), and pair icons with short text labels unless an icon is universal and frequent — keeping icons visually simple and concrete within one consistent style ([Wiedenbeck, 1999](design-philosophy-sources.md#wiedenbeck-1999-the-use-of-icons-and-labels-in-an-end-user-application-program)). Layouts and labelled controls must absorb short-label translation expansion (up to 2×–3× in European languages and taller line heights in CJK) by using flexible widths, stacked labels, or clean fallbacks rather than truncating text or breaking alignment stops ([W3C i18n](design-philosophy-sources.md#w3c-internationalization--text-size-in-translation-standards-guideline)). Concrete layout, picker, and icon-sizing rules belong in [`design-language.md`](design-language.md) and [`interface-design.md`](interface-design.md).

---

### DP9 Design for returning and sharing without slowing exploration *(draft)*

**Position.** Memory decays quickly across interruptions and weeks away; bare sheet names in a tree and scattered external scratchpads fail once context is cold. Keep re-orientation cues perceptually visible and situated in the workspace — showing actual content, recent changes, dependency and stale status, and project-situated notes (Info sheets and annotations) so scientists record *why*, not *where*. [Trafton et al., 2003](design-philosophy-sources.md#trafton-et-al-2003-preparing-to-resume-an-interrupted-task), [Parnin and DeLine, 2010](design-philosophy-sources.md#parnin--deline-2010-evaluating-cues-for-resuming-interrupted-programming-tasks)

Real data analysis is iterative, non-linear and full of dead ends, and scientists rarely stop to write documentation unless it pays off immediately. Capture method provenance and dependencies automatically during exploration so prior work is not silently lost, make lightweight structure immediately useful for navigating the project, and keep personal exploratory history cleanly separate from shareable outputs (figures, layouts and methods reports) — leaving room for the human interpretation that software cannot generate. [Rule, Tabard and Hollan, 2018](design-philosophy-sources.md#rule-tabard--hollan-2018-exploration-and-explanation-in-computational-notebooks), [Parnin and DeLine, 2010](design-philosophy-sources.md#parnin--deline-2010-evaluating-cues-for-resuming-interrupted-programming-tasks)

---

### DP10 Accessible means usable, not merely compliant *(draft)*

**Position.** Technical conformance (contrast, target sizes, AccessKit names, roles and states) is necessary but only half the story: non-visual and keyboard-only users are hit hardest by the same structural flaws that slow everyone down — unpredictable navigation, irrelevant chrome ahead of the work, unannounced focus or state changes, and unmemorizable shortcut sprawl. [Power, Freire, Petrie and Swallow, 2012](design-philosophy-sources.md#power-freire-petrie--swallow-2012-guidelines-are-only-half-of-the-story), [Schaadhardt, Hiniker and Wobbrock, 2021](design-philosophy-sources.md#schaadhardt-hiniker--wobbrock-2021-understanding-blind-screen-reader-users-experiences-of-digital-artboards)

On 2D canvases (graphs and multi-panel layouts), never leave screen-reader or keyboard users guessing in raw Z-order or uncontextualized coordinates: expose spatial reading order and relative/boundary cues alongside exact symbolic fields, explicitly confirm *which* object changed and *how* so canvases never feel fragile, and preserve accessible polarity, contrast and Reduce Motion options. [Schaadhardt, Hiniker and Wobbrock, 2021](design-philosophy-sources.md#schaadhardt-hiniker--wobbrock-2021-understanding-blind-screen-reader-users-experiences-of-digital-artboards), [Non-visual accessibility](interface-design.md#9-non-visual-accessibility)

---

### DP11 Explain unfamiliar concepts in place, without dumbing them down *(draft)*

**Position.** Scientific software inevitably surfaces technical terms and symbols (*Holm–Šídák*, *Geisser–Greenhouse*, *AICc*, *ROUT Q*) that many users do not know by heart or rarely need. Never assume a single technical or plain-English label is self-evident (`DP4.6`): pair canonical statistical names with plain-language descriptions so scientists can recognise what an option does before choosing it ([Furnas, Landauer, Gomez and Dumais, 1987](design-philosophy-sources.md#furnas-landauer-gomez--dumais-1987-the-vocabulary-problem-in-human-system-communication)). Extending in-situ scientific-reading research to desktop software, bring compact, non-occluding, context-tailored definitions to the point of confusion via subtle visual scent — with a link to deeper reference context — rather than forcing a context switch to a separate manual or an upfront glossary wall, and never imply that a partial list or summary is exhaustive ([Head et al., 2021](design-philosophy-sources.md#head-et-al-2021-augmenting-scientific-papers-with-just-in-time-definitions)).

Keep explanations both **sound** (faithful to what the method actually computes) and **complete** (showing the overall process, inputs, and assumptions): oversimplifying into inaccurate summaries erodes trust, while dumping faithful technical detail without the big picture maximizes mental demand. Stage complexity so the sound default path stays visually primary while optional specialist parameters sit quietly behind it — preventing unnecessary "parameter loops" without locking out advanced controls ([Carroll and Carrithers, 1984](design-philosophy-sources.md#carroll--carrithers-1984-training-wheels-in-a-user-interface)) — and manage large model and option catalogs without deleting specialist choices: large option sets do not by themselves cause overload, and experts prefer them, provided less certain users see a clearly justified default, options are grouped and compared along a few *alignable*, verbally clear criteria rather than flat jargon lists, and the rationale is concrete enough to defend under peer-review accountability ([Chernev, Böckenholt and Goodman, 2015](design-philosophy-sources.md#chernev-böckenholt--goodman-2015-choice-overload)). Layer explanations from concrete, result-specific meaning at the control or output to on-demand drill-up overviews of how the method works as a whole, including what it does *not* account for ([Kulesza et al., 2013](design-philosophy-sources.md#kulesza-et-al-2013-too-much-too-little-or-just-right)). Never surface a seductive setup diagnostic or shortcut cue if it encourages a false statistical inference ([Jun, Seo, Heer and Just, 2022](design-philosophy-sources.md#jun-seo-heer--just-2022-tisane)).

---

## 5. Related philosophies

- **Statistical Philosophy (separate).** Governs method selection, reporting and provenance — putting estimates and uncertainty first, keeping the chosen method visible, and preserving the method a saved result used. [Statistical Philosophy, SP1, SP4 and SP8](statistical-philosophy.md), [Figure design, F4.6](figure-design.md#4-honest-defaults)
- **Visualisation Philosophy (separate).** Governs how data is encoded into graphs and figures (honest defaults showing replicates alongside summaries, error-bar and annotation semantics, advisory warnings, and preserving saved figure appearance), currently anchored in [Figure Design](figure-design.md). This UX philosophy covers how a scientist *reaches, inspects and edits* a graph in the workspace, not how the graph itself encodes data.

---

## 6. Where the rules live today

| Topic | Spec |
|---|---|
| Statistical defaults, reporting and methods | [Statistics implementation](implementation/statistics-implementation.md) and [Statistical Philosophy](statistical-philosophy.md) |
| Colour, spacing, type, controls, icons | [`design-language.md`](design-language.md) |
| Graphs, figures and visual encodings | [`figure-design.md`](figure-design.md) *(Visualisation Philosophy, separate)* |
| Behaviour, commands, dialogs, wording, usability review | [`interface-design.md`](interface-design.md) |
| Shell regions and per-surface layout | [`implementation/gui-layout-spec.md`](implementation/gui-layout-spec.md) |
| Manual and release notes | [`documentation-design.md`](documentation-design.md) |
| Localization, catalogs and locale number formatting | [`localization.md`](localization.md) |
| Familiar placement and clean-room limits | [`clean-room.md`](clean-room.md) |

---

## 7. Open questions

In this pass, ask whether the scientist can find the command they need, tell where it acts and find it again later.

1. ~~**What do scientists need to recognise when they return after time away?**~~ *Resolved — see [Decision 2](design-philosophy-sources.md#decision-log) (`DP9`, `DP2`).*
2. ~~**What should change on the toolbar when switching *between* sheet types** (`DP4.1`, `DP4.5`)?~~ *Resolved — see [Decision 3](design-philosophy-sources.md#decision-log) (`DP4.5`, `DP8`).*
3. ~~**Where do existing menus make commands hard to find** (`DP4`)?~~ *Resolved — see [Decision 5](design-philosophy-sources.md#decision-log) (principle-based cognitive walkthrough against `DP1`, `DP4.2`, `DP4.5`, `DP4.7`).*
4. ~~**Where do palette synonyms live** (`DP4.6`), and how are they translated?~~ *Resolved — see [Decision 7](design-philosophy-sources.md#decision-log) (canonical English synonyms in the command registry, localized synonyms in `.ftl` catalogs, search matches both; wiring belongs in `localization.md`).*
5. ~~**When does an option deserve a menu item of its own?**~~ *Resolved — see [Decision 6](design-philosophy-sources.md#decision-log) (`DP4.2`, `DP4.3`).*
6. ~~**Should CurveBook offer user-controlled workspace or toolbar adaptability (`DP4.5`)?**~~ *Resolved — see [Decision 4](design-philosophy-sources.md#decision-log) (deferred to roadmap; never system-adaptive).*
7. ~~**How do `DP8` icon labels and "no truncation" hold up under localization?**~~ *Resolved — see [Decision 1](design-philosophy-sources.md#decision-log) (`DP8`, `DP4.6`).*
