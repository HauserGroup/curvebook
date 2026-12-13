# CurveBook Design Philosophy (User Experience)

> [!CAUTION]
> **DRAFT — DO NOT REFERENCE AS POLICY.**
> This document is an active, unstable working draft under heavy iteration. **Agents and contributors MUST NOT treat this file as policy, cite it as a binding rule, or implement changes solely because they are written here.**
> All binding rules live in the [existing design specs](#8-where-the-rules-live-today) (`docs/interface-design.md`, `docs/design-language.md`, `docs/figure-design.md`, `docs/documentation-design.md`, and `AGENTS.md`).

**Scope boundary.** "Design" here means the **user experience itself**: navigation, menus, command discovery, dialogs, feedback, recovery from mistakes, accessibility and visual hierarchy of the application chrome. The design of **graphs and figures** — visual encodings, chart defaults, error bars, annotations and plot layouts — belongs in a separate **Visualisation Philosophy** (currently anchored in [Figure Design](figure-design.md)). Statistical method choices and reporting belong in the Statistical Philosophy. Keeping the three separate stops interface ergonomics from getting muddled with data visualisation or statistical methodology.

**Current pass.** This pass starts with [complicated menus](#7-interface): how a scientist finds an unfamiliar command, gets back to a familiar one, and tells what it will act on — including menu labels, groups and nesting, contextual actions, and how the toolbar, command palette and keyboard shortcuts help people find or repeat commands.

## 1. The philosophy

> **Opinionated, and we show our work.** CurveBook makes deliberate choices about statistics, figures and the interface. It makes consequential defaults visible and gives scientists a way to choose a defensible alternative. Results show how they were produced. Design decisions state their reasons and how far the evidence supports them.

Scientists bring the question, the experimental design and the judgment needed to draw a conclusion. CurveBook can recommend a method when it has the facts the recommendation depends on. It can also make the routine parts of the work familiar, so someone coming back after weeks away can pick up where they left off. Stable labels and locations serve both returning users and frequent users who work by keyboard or search.

### 1.1 The scientist's work

Use the investigative cycle (Problem, Plan, Data, Analysis, Conclusion) to review what a scientist needs to know or do at each point. Scientists continually shuttle between domain context, data representations and statistical results — a surprising fit can send someone back to inspect their data or revisit the question, and a collaborator can enter the cycle by reopening a project months later. Because mechanical calculation is the easy part of applying a technique compared with recognising applicability and interpreting results in context, CurveBook's interface should put its weight on those surrounding steps. Sharing is a task in its own right, and reproducibility starts at import. [Wild and Pfannkuch, 1999](design-philosophy-sources.md#wild--pfannkuch-1999-statistical-thinking-in-empirical-enquiry)

| Work | What CurveBook should support |
|---|---|
| Problem | Keep the question and its context with the project so the result can be read in light of both. |
| Plan | Capture the parts of the design that affect the analysis, such as the experimental unit and whether observations are paired. |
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

---

## 2. When to take a position

First ask what the choice could change, who has the information needed to decide and what it costs to undo. A choice deserves more attention if it changes a scientific conclusion, obscures how a result was made or makes a common task hard to find.

- **Recommend a default** when the grounds are clear and CurveBook knows they apply. Show what was selected and make defensible alternatives easy to reach.
- **Ask for the missing fact** when the scientist knows something the software cannot infer. For example, two columns of equal length leave open whether the measurements are paired. Ask about the design before choosing a method that depends on pairing.
- **Explain the choice** when several consequential options remain defensible. Name the assumption or trade-off that would lead someone to choose each one. A visible, easily reversible default can still help if the choice can be checked before someone relies on the result.
- **Use the shared pattern** for routine presentation decisions. A panel header can inherit its height from the common layout. A departure that makes a warning easier to see has a reason worth recording.
- **Beware over-assisting on scientific judgment.** Offload mechanical work (formatting, syntax, bookkeeping), not the scientist's own reasoning. Showing only which actions are "allowed" without exposing the underlying constraint can push users into display-based trial-and-error, leaving them more stuck and with a weaker grasp of the rules. When CurveBook recommends a default or disables an option, state the underlying reason so the scientist stays actively engaged in the choice. [van Nimwegen et al., 2006](design-philosophy-sources.md#van-nimwegen-et-al-2006-paradox-of-the-assisted-user)

Some boundaries protect a route the scientist has learned. Within a sheet type, a command that still applies to that sheet keeps its place when the selection changes. Explain why it is disabled when it cannot act on the current selection. [Interface design, I4.7](interface-design.md#4-commands-and-action-hierarchy)

For a consequential or surprising choice, record the decision, its reason and the strength of the evidence. Say what users can change, what the trade-off is and where they can see it. Cite research for the claim it supports. Name convention, familiarity or judgment when that is the basis. Routine spec rules can share a rationale at the level where the choice was made.

Use the [source triage and reading notes](design-philosophy-sources.md) to record what a source supports and which decision it bears on.

## 3. Where we show our work

- **At the decision.** Show the selected method or setting and the input or assumption that could change the choice. Keep the short explanation close to the control and make fuller detail easy to reach.
- **At the result.** Show which data and method produced it. If it could not recompute, put the stale status where someone reading or exporting the result will notice it. A quiet header gives way to a status cue that matters. [Interface feedback and progress](interface-design.md#8-feedback-and-progress)
- **In the methods report and saved work.** Carry the settings actually used and relevant transformations or exclusions forward so someone can reconstruct what happened after closing the dialog or reopening the project.
- **In the manual and specs.** Explain when to use a feature and what its output means in the manual. Record the design rationale and its limits in the owning spec.

---

## 4. Shared principles

### DP1 One hand everywhere *(draft)*

**Position.** Avoid unmotivated inconsistency: the same action, word and cue carry the same meaning across dialogs, results, figures and the manual so a scientist who learns one workflow can reuse that knowledge on another. When people do not know an operation, they rederive it by analogy with similar parts of the software — so inconsistent command structures directly induce errors. [Norman, 1983](design-philosophy-sources.md#norman-1983-design-rules-based-on-analyses-of-human-error)

Treat consistency as a **default when task needs do not pull apart**, not an end that overrides the scientist's work. Internal consistency, external platform familiarity and real-world analogy routinely collide, and ease of initial learning can conflict with skilled ease of use: when a specific task clearly benefits from a task-tailored pattern (such as different defaults for reversible versus irreversible actions), let the task win and record why. Above all, **never mirror internal software architecture onto the interface** — do not group menus, dialogs or screen regions around internal data types or code boundaries when the scientist's workflow groups them differently. [Grudin, 1989](design-philosophy-sources.md#grudin-1989-the-case-against-user-interface-consistency)

The interface, figure and documentation specs apply this to interaction, exports and label consistency. [Interface design](interface-design.md), [Figure design](figure-design.md), [Documentation design](documentation-design.md)

---

### DP2 The scientist stays in control and can see what happened *(draft)*

**Position.** Show the result of an action and offer Undo for reversible edits. The scientist decides when to change source data, switch methods or overwrite a file. Derived work can recompute in response to an edit while preserving the chosen method and making its status clear.

Match interruption and commitment to consequence. Routine status (recomputation, stale flags, provenance) sits passively near the work without breaking context; modal interruptions are reserved for critical or irreversible decisions so alerts keep their force. Reversible previews may respond immediately during an interaction, while destructive or consequential actions wait for explicit commitment. [Command hierarchy and Undo](interface-design.md#4-commands-and-action-hierarchy), [Feedback and recomputation](interface-design.md#8-feedback-and-progress), [Apple HIG: Feedback](design-philosophy-sources.md#apple-hig--feedback-platform-guideline), [Freiberg, 2023](design-philosophy-sources.md#freiberg-2023-invisible-details-of-interaction-design-practitioner-essay)

---

## 5. Statistics in the broader draft

The Statistical Philosophy draft develops the method and reporting commitments in detail. It puts estimates and uncertainty first, keeps the method visible, and preserves the method a saved result used. Its reporting commitment is about where readers can recover the number. If a contrast was tested, the result reports the numeric *P* value where available. Optional symbols on a figure can refer back to the result. [Statistical Philosophy draft, SP1, SP4 and SP8](https://github.com/HauserGroup/curvebook/pull/315), [Figure design, F4.6](figure-design.md#4-honest-defaults)

---

## 6. Visualisation (separate philosophy)

How data is encoded into graphs and figures belongs in a dedicated **Visualisation Philosophy**, separate from this user-experience document. Until that philosophy is drafted in full, its commitments live in [Figure Design](figure-design.md) (for example: honest defaults that show individual replicates alongside summaries, clear error-bar and annotation semantics, advisory warnings rather than silent overrides, and preserving saved figure appearance across versions). [Figure design principles](figure-design.md#1-principles), [Figure defaults](figure-design.md#4-honest-defaults), [Saved projects](figure-design.md#25-saved-projects), [Advisory warnings](figure-design.md#54-advice-not-enforcement)

This UX design philosophy covers how a scientist *reaches, inspects and edits* a graph in the workspace (inspectors, context menus, selection, undo and status cues), not how the graph itself encodes data.

---

## 7. Interface

### 7.1 A known place for everything

A reviewer may ask for a rare correction and a journal may require a particular export. Each should have a predictable home. For a correction that changes a setting within an analysis, start in that analysis's settings. Give common actions a visible place on their sheet and give specialists stable routes to the rest through browsable menus and search. Within a sheet type, preserve the location of actions as the selection changes. Explain why an action is disabled. [Interface design, I4.1–I4.7](interface-design.md#4-commands-and-action-hierarchy)

### 7.2 What informs placement

- **Visual search vs. learned selection.** The menu-performance model distinguishes novice visual search (linear in menu length) from expert decision and pointing once locations are learned. CurveBook uses that distinction to keep menus scannable while preserving stable locations for repeat use. [Cockburn, Gutwin and Greenberg, 2007](design-philosophy-sources.md#cockburn-gutwin--greenberg-2007-predictive-model-of-menu-performance), [Interface rationale](interface-design.md#10-why-cognitive-load-information-scent-and-motor-cost)
- **Shortcuts pay off only for frequent commands, and passive labels rarely teach them.** Displaying shortcuts next to menu items makes them discoverable for motivated users, yet in Grossman, Dragicevic and Balakrishnan's experiment half of control users never adopted a single hotkey (and even flashing visual hints failed because attention returns immediately to the primary task), while adoption scaled steeply with command frequency. CurveBook reserves memorable shortcuts for genuinely frequent actions and relies on browsable menus and command-palette search for the long tail. [Grossman, Dragicevic and Balakrishnan, 2007](design-philosophy-sources.md#grossman-dragicevic--balakrishnan-2007-strategies-for-accelerating-on-line-learning-of-hotkeys)
- **Stable locations.** The static split menu in Findlater and McGrenere's experiment was faster than the version that adapted to the user's activity, while most participants preferred user-controlled adaptability. CurveBook favours stable command locations within a context, with any future customization driven explicitly by the user rather than automatic rearrangement. [Findlater and McGrenere, 2004](https://www.cs.ubc.ca/labs/edapt/papers/findlater2004.pdf)
- **Shallow groups with meaningful labels.** Deep nesting asks users to make more navigation decisions. In one web navigation experiment, moderate breadth and depth (`16×32`) performed better than both deep nesting (`8×8×8`) and the broadest top level (`32×16`). CurveBook should judge grouping by whether users can find the command they need. [Larson and Czerwinski, 1998](https://www.microsoft.com/en-us/research/wp-content/uploads/2016/12/chi98_webdesign.pdf)
- **Tucked away, not deleted.** People using the same software differ widely in which functions they use and want; in McGrenere and Moore's Word study, nearly half preferred unused features tucked away rather than removed. Judge the effect of an addition on the common path as well as whether specialists who need it can still find it. [McGrenere and Moore, 2000](https://graphicsinterface.org/wp-content/uploads/gi2000-25.pdf)

### DP3 The work carries the weight *(draft)*

**Position.** Make the correct result a pleasure to read. Give the data, results and figures most of the space and visual emphasis. Use typography, spacing and colour to make the important comparisons easy to see and the page feel finished. Make the command target, warnings and stale results prominent whenever missing them would affect the work. Convey their meaning through words and accessible cues as well as colour.

Quiet controls still need clear labels, focus and affordances. [Visual principles](design-language.md#1-principles), [Non-visual accessibility](interface-design.md#9-non-visual-accessibility)

---

### DP4 A known place for everything *(draft)*

**Position.** Give each command a predictable home based on what it acts on. Use frequency to decide how close to the work it appears. Keep a browsable route for recognition and search for people who know a name or synonym. Add shortcuts where repetition makes them worth learning.

These proposals give us concrete placements to review.

- **DP4.1 Browsing and working.** Menus and the command palette provide routes to find commands. The toolbar, Inspector and context menus bring applicable actions close to the current work. Shortcuts give frequent actions another route.
- **DP4.2 Place by object, then by frequency.** Put a command near the sheet or object it acts on when it earns space there. Use the existing action ranks to decide where it appears. [Interface design, I4.1–I4.3](interface-design.md#4-commands-and-action-hierarchy)
- **DP4.3 Put settings with their method.** Put a correction or other parameter in the analysis dialog where people can see what it belongs to. Give less common settings a clearly named group.
- **DP4.4 Respect the space budget.** When a surface fills up, use the existing overflow order. Consider a top-level category when it would give a family of actions a clearer home. [Interface design, I4.2–I4.3](interface-design.md#4-commands-and-action-hierarchy)
- **DP4.5 Preserve learned locations.** Keep menu order stable across uses. Within a sheet type, keep applicable actions in place as selection changes. [Interface design, I4.7](interface-design.md#4-commands-and-action-hierarchy)
- **DP4.6 Search in the scientist's words.** For example, searching for “dose response” should surface **Nonlinear Regression (Curve Fit)** even when the query differs from the command label.
- **DP4.7 Keep navigation shallow enough to scan.** Start with named groups and use a submenu when its label makes the path clearer. Review the real menu before choosing a depth limit.
- **DP4.8 Review the placement.** Ask what the command acts on, who needs it frequently and where someone would look for it the first time. If it gets visible space, consider how that affects the existing actions.

Some infrequent actions will take another step. A stable path makes that step easier to find again.

**First menu case.** A reviewer asks for a different correction in an existing analysis. Walk through how a scientist would find the setting, confirm which analysis it applies to, and find it again after returning to the project. Compare browsing from the results sheet with opening the analysis settings from the main menu. Check whether each route uses the same label and makes the action's target clear.

---

### DP5 Familiar placement *(draft)*

**Position.** Start from familiar platform and scientific-workflow conventions. Explain a departure by the task it improves and weigh that gain against the cost of relearning. Apply CurveBook's own visual and interaction design within the clean-room rules. [Platform conventions](interface-design.md#1-platform-conventions), [Clean-room policy](clean-room.md)

---

### DP6 Immediate, interruptible, and quiet in motion *(draft)*

**Position.** High-frequency, low-novelty desktop actions — opening context menus or the command palette, navigating cells and lists, and recomputing data or results — appear instantaneously (`0 ms`) so repeated use never feels sluggish. Direct manipulation (dragging, zooming, resizing) tracks input immediately and stays interruptible; never lock the user into waiting for a transition to finish.

Use motion only when it clarifies a spatial relationship or guides attention briefly, never as decoration and never as the sole carrier of vital information. When the operating system's Reduce Motion setting is on, transitions and programmatic scrolls become immediate and indeterminate progress holds still. [Motion rules](design-language.md#9-motion), [Freiberg, 2023](design-philosophy-sources.md#freiberg-2023-invisible-details-of-interaction-design-practitioner-essay) *(practitioner craft)*, [Apple HIG: Motion](design-philosophy-sources.md#apple-hig--motion-platform-guideline) *(platform convention)*

---

### DP7 Prevent slips, don't just rely on Undo *(draft)*

**Position.** Distinguish *mistakes* (choosing the wrong method or intention, addressed by §2) from *slips* (carrying out a proper intention wrongly: mode, description, capture and activation errors). Design the interface so common slips are hard to trigger and survivable when they occur. [Norman, 1983](design-philosophy-sources.md#norman-1983-design-rules-based-on-analyses-of-human-error), [Sellen, Kurtenbach and Buxton, 1992](design-philosophy-sources.md#sellen-kurtenbach--buxton-1992-prevention-of-mode-errors-through-sensory-feedback)

- **Minimize latching modes.** For frequent, temporary interim tasks (an A–B–A interruption such as panning a graph or constraining a drag), prefer **user-maintained (hold-to-engage)** controls over latching toggles: even whole-screen visual mode cues are weaker than active kinesthetic maintenance, and experts still make mode errors. Where latching modes are unavoidable, mark them prominently and make returning to neutral effortless.
- **Keep controls and command sequences distinct.** Organize menus and panels functionally, avoid neat uniform rows of lookalike controls that invite description errors, and keep shortcuts and command patterns for different action classes dissimilar so frequent sequences do not capture infrequent ones.
- **Look beyond routine confirmations.** Make actions reversible (Undo, deferred deletion) wherever possible. Reserve friction for genuinely irreversible, high-consequence actions — and do not rely on routine "Yes/No" prompts that users learn to click through automatically.
- **Keep interrupted work visible.** Do not let incomplete operations or unanswered prompts vanish out of sight after an interruption.

---

### DP8 Predictable grid, bounded groups, and balanced density *(draft)*

**Position.** Formatted panels, inspectors, dialogs and menus are *scanned*, not read linearly, and underlying spatial structure governs both search speed and perceived visual quality before surface styling is applied. Violating alignment, grouping and density together compounds nonlinearly, so keep every panel's geometry disciplined. [Tullis, 1983](design-philosophy-sources.md#tullis-1983-the-formatting-of-alphanumeric-displays), [Parush, Nadir and Shtub, 1998](design-philosophy-sources.md#parush-nadir--shtub-1998-evaluating-the-layout-of-graphical-user-interface-screens), [Ngo, Teo and Byrne, 2003](design-philosophy-sources.md#ngo-teo--byrne-2003-modelling-interface-aesthetics)

- **Minimize alignment stops and regularize spacing.** Snap labels and controls to a small, consistent set of vertical alignment columns ("tab stops") both *within* and *across* groups, spaced on a small regular rhythm. Do not mix arbitrary inline and stacked alignments on the same surface, and do not use ragged, multi-row wrapping pill clouds that create unpredictable horizontal starting points.
- **Form small, explicitly bounded groups.** Break long control lists and expanded disclosures (such as `Advanced`) into discrete sections with clear headers, dividers or frames sized to be taken in at a glance. Keep outer margins and between-group gaps wider than within-group spacing so membership is obvious before reading.
- **Keep density balanced and control sizes economical.** Show only controls relevant to the current context; leave enough whitespace around labels and controls to avoid crowding or truncation without leaving large uneven gaps. Standardize control widths and heights within each control type rather than letting content-sized widgets proliferate, and use restraint with high-weight colour swatches or accents inside chrome.
- **Keep label and control geometry consistent.** Use one label convention (weight, punctuation, alignment) per surface, align numeric fields cleanly, and ensure ticks, labels and thumbs on sliders match their underlying scale.

---

## 8. Where the rules live today

| Topic | Spec |
|---|---|
| Statistical defaults, reporting and methods | [Statistics implementation](implementation/statistics-implementation.md) and the [Statistical Philosophy draft](https://github.com/HauserGroup/curvebook/pull/315) |
| Colour, spacing, type, controls, icons | [`design-language.md`](design-language.md) |
| Graphs, figures and visual encodings | [`figure-design.md`](figure-design.md) *(Visualisation Philosophy, separate)* |
| Behaviour, commands, dialogs, wording, usability review | [`interface-design.md`](interface-design.md) |
| Shell regions and per-surface layout | [`implementation/gui-layout-spec.md`](implementation/gui-layout-spec.md) |
| Manual and release notes | [`documentation-design.md`](documentation-design.md) |
| Familiar placement and clean-room limits | [`clean-room.md`](clean-room.md) |

---

## 9. Open questions

In this pass, ask whether the scientist can find the command they need, tell where it acts and find it again later.

1. **What do scientists need to recognise when they return after time away?** Walk through an existing project and see which names, locations and status cues help them get oriented.
2. **What should a scientist expect to find on the toolbar when switching sheet types** (`DP4.1`)? The toolbar has familiar landmarks and a changing set of sheet-specific actions.
3. **Where do existing menus make commands hard to find** (`DP4`)? Walk through representative tasks before deciding when to add a group or category.
4. **Where do palette synonyms live** (`DP4.6`), and how are they translated?
5. **When does an option deserve a menu item of its own?** Compare a rare setting inside an analysis with an action that can be used independently across several sheets.
6. **Should CurveBook offer user-controlled workspace or toolbar adaptability (`DP4.5`)?** Users disliked system-adaptive rearrangement, yet most preferred user-controlled customization over purely static menus ([Findlater and McGrenere, 2004](design-philosophy-sources.md#findlater--mcgrenere-2004-static-vs-adaptive-vs-adaptable-menus); [McGrenere and Moore, 2000](design-philosophy-sources.md#mcgrenere--moore-2000-are-we-all-in-the-same-bloat)). Decide whether pinning or tucking commands is worth the added surface area.
