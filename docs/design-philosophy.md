# CurveBook Design Philosophy (User Experience)

> [!CAUTION]
> **DRAFT — DO NOT REFERENCE AS POLICY.**
> This document is an active, unstable working draft under heavy iteration. **Agents and contributors MUST NOT treat this file as policy, cite it as a binding rule, or implement changes solely because they are written here.**
> All binding rules live in the [existing design specs](#4-where-the-rules-live-today) (`docs/interface-design.md`, `docs/design-language.md`, `docs/figure-design.md`, `docs/documentation-design.md`, and `AGENTS.md`).

**Scope.** This document governs the **user experience**: navigation, command discovery, dialogs, feedback, slip prevention, visual hierarchy of chrome, returning/sharing workflows, accessibility, and in-place explanation. Its opening statement and §§1–2 are *proposed* as shared framing for the adopted [Statistical Philosophy](statistical-philosophy.md) (method selection, reporting, provenance), which does not yet use this wording, and for a planned **Visualisation Philosophy** (data encodings and chart defaults; not yet written, so [Figure Design](figure-design.md) governs today); §3 defines CurveBook's UX principles.

---

## 1. The philosophy

> **Opinionated, and we show our work.** CurveBook makes deliberate choices about statistics, figures and the interface. It makes consequential defaults visible, gives scientists defensible alternatives, shows how results were produced, and states both the reasons and evidence limits behind its design decisions.

Scientists bring the question, experimental design and judgment; CurveBook handles mechanical execution, recommends a method when it has the facts that warrant it, and keeps labels and locations stable so both returning users (weeks later) and daily keyboard users work without friction.

### 1.1 The scientist's work

Scientific analysis is iterative and non-linear: researchers shuttle between domain context, data representations and results across the PPDAC investigative cycle (*Problem, Plan, Data, Analysis, Conclusion*), and mechanical calculation is the easy part compared with recognising applicability and interpreting results in context ([Wild and Pfannkuch, 1999](design-philosophy-sources.md#wild--pfannkuch-1999-statistical-thinking-in-empirical-enquiry)).

| Stage | What CurveBook's UX supports |
|---|---|
| **Problem & Plan** | Keep the question with the project and ask for design facts (experimental unit, pairing, nesting) cleanly at setup (method rules live in [Statistical Philosophy](statistical-philosophy.md)). |
| **Data** | Surface data profiling (distributions, missingness, anomalies), import issues, transformations and exclusions clearly, never silently coerce entered or imported values, and preserve a path back to source data ([Kandel et al., 2012](design-philosophy-sources.md#kandel-paepcke-hellerstein--heer-2012-enterprise-data-analysis-and-visualization), [Broman and Woo, 2017](design-philosophy-sources.md#broman--woo-2017-data-organization-in-spreadsheets)). |
| **Analysis & Conclusion** | Show the method, settings, source data, estimates, uncertainty and diagnostics where the scientist interprets the result. |
| **Share & reproduce** | Carry method provenance forward in saved projects and methods reports so collaborators can reconstruct every choice. |

### 1.2 Cognitive foundations

CurveBook evaluates interaction along two dimensions: **distance** across the Gulfs of Execution and Evaluation, and **direct engagement** with the objects of work ([Hutchins, Hollan and Norman, 1985](design-philosophy-sources.md#hutchins-hollan--norman-1985-direct-manipulation-interfaces)):

- **Shorten both gulfs.** Express commands in the scientist's domain concepts rather than software mechanics, and display the quantity needed for judgment directly (fit status, residuals, stale state) rather than raw intermediates.
- **Act directly on visible objects, paired with symbolic precision.** Treat grids, graphs, annotations and layouts as directly manipulable objects, paired with low-indirection non-modal symbolic fields (Inspector), structured setup dialogs, and scriptable automation (CLI/MCP) where precision or batching wins ([Beaudouin-Lafon, 2000](design-philosophy-sources.md#beaudouin-lafon-2000-instrumental-interaction)).
- **Do not confuse practice with short distance.** Daily experts automate clumsy flows until they *feel* direct; judge distance for returning and occasional users.

### 1.3 The feel of CurveBook: drafting table and calibrated instrument

CurveBook's physical compass is **a drafting table holding white paper and calibrated instruments** — a tie-breaker when specs are silent, never a reason to give up software strengths like Undo, live recomputation or command search:

- **Material feel.** Matte, neutral chrome lets opaque sheets — data grids, results and always-white figure paper — carry the visual weight (`DP3`). Colour behaves like printing ink rather than highlighter, and hierarchy comes from surface planes and spacing rather than nested boxes.
- **Interaction feel.** High-frequency work responds immediately without theatrical motion; direct manipulation tracks 1:1 and stays interruptible; nothing pulses, blinks or drifts while the scientist is thinking (`DP4`).
- **Three craft touchstones:** **Swiss grid typography** (alignment and typographic hierarchy over decorative boxes), **calibrated industrial instruments** (quiet, purposeful, zero-decoration controls in the Dieter Rams / Braun tradition), and **ink-on-paper print craft** (white paper carrying the work with restrained ink accents, realized in [`design-language.md`](design-language.md)).

---

## 2. Taking a position and showing our work

A choice deserves attention when it changes a scientific conclusion, obscures how a result was made, or makes a common task hard to find. Sort it by two questions: how much does it change what the scientist concludes, and how good are the grounds for choosing?

| | **Strong grounds** | **Weak grounds** |
|---|---|---|
| **High consequence** | **Take a position.** This is what the philosophy is for. | **Don't choose for them.** Show the options side by side, each labelled with what it assumes. |
| **Low consequence** | **Make it a rule** in the spec; no philosophy needed. | **Follow convention** and move on. |

A position must also pass one test: *could a reasonable, informed person choose the other way?* If not, it is correctness ("never lose data"), not a position. If they could and CurveBook chooses anyway, CurveBook owes its reason. Taking a position then means:

- **Recommend a default** when grounds are clear and CurveBook knows they apply; make the choice visible and defensible alternatives easy to reach.
- **Ask for the missing fact** in plain domain terms (units, pairing, nesting, counts vs. continuous) when the scientist knows something software cannot infer, explain how the method follows, and keep setup separate from fitted results or *p*-values so setup never invites unintentional *p*-hacking ([Jun, Seo, Heer and Just, 2022](design-philosophy-sources.md#jun-seo-heer--just-2022-tisane)).
- **Explain trade-offs, never over-assist judgment.** Offload mechanical bookkeeping, not scientific reasoning: when recommending a default or disabling an option, state the underlying constraint so users stay in plan-based thinking rather than display-based trial-and-error or opaque auto-selection ([van Nimwegen et al., 2006](design-philosophy-sources.md#van-nimwegen-et-al-2006-paradox-of-the-assisted-user), [Wacharamanotham et al., 2015](design-philosophy-sources.md#wacharamanotham-subramanian-völkel--borchers-2015-statsplorer)).
- **Show our work at four levels:** *at the decision* (selected method, decisive assumption, compact rationale), *at the result* (source data, method, prominent stale status, and assumptions/exclusions as first-class results rather than fine-print footnotes; [Kandel et al., 2012](design-philosophy-sources.md#kandel-paepcke-hellerstein--heer-2012-enterprise-data-analysis-and-visualization)), *in saved work and methods reports* (reconstructible settings, linkage steps and exclusions; [McNamara, 2018](design-philosophy-sources.md#mcnamara-2018-key-attributes-of-a-modern-statistical-computing-tool)), and *in the manual and specs* (when to use, design rationale, and evidence boundaries in [`design-philosophy-sources.md`](design-philosophy-sources.md)).

---

## 3. Principles

### Conventions & Structure

#### DP1 Consistent by task, familiar by workflow *(draft)*

Use the same action, word and cue everywhere so scientists can rederive unfamiliar operations by analogy rather than tripping over inconsistent structures ([Norman, 1983](design-philosophy-sources.md#norman-1983-design-rules-based-on-analyses-of-human-error)). Treat consistency as a **default when task needs do not pull apart**: when a specific task clearly benefits from a tailored pattern, let the task win and record why — and **never mirror internal software architecture onto menus, dialogs or screen regions** ([Grudin, 1989](design-philosophy-sources.md#grudin-1989-the-case-against-user-interface-consistency)).

Start from familiar platform and scientific-workflow conventions, preserving the shared high-level workflow and conceptual structure where positive skill transfer actually lives rather than cloning surface chrome ([Singley and Anderson, 1985](design-philosophy-sources.md#singley--anderson-1985-the-transfer-of-text-editing-skill)). Because scientists alternate between CurveBook and legacy tools across collaborations, avoid "almost-the-same" lookalike layouts or subtly altered shortcuts: a distinct visual identity (`§1.3`) with visible recognition cues protects alternating users from negative transfer ([Raissi et al., 2020](design-philosophy-sources.md#raissi-dimara-berry-gray--bailly-2020-retroactive-transfer-phenomena-in-alternating-user-interfaces)), while familiarity and visual tidiness reinforce each other ([Tuch et al., 2012](design-philosophy-sources.md#tuch-et-al-2012-the-role-of-visual-complexity-and-prototypicality)). Apply CurveBook's own design within [`clean-room.md`](clean-room.md).

#### DP2 A known place for everything *(draft)*

Give every command a predictable home based on what it acts on and how often it is used, keeping the set of routes (menus, command palette, toolbar/Inspector/context menu, shortcuts) small and distinct so competing triggers do not add decision overhead ([Cockburn, Gutwin, Scarr and Malacria, 2014](design-philosophy-sources.md#cockburn-gutwin-scarr--malacria-2014-supporting-novice-to-expert-transitions)).

- **DP2.1 Place by object, frequency and shallow breadth.** Put actions near the sheet or object they act on (`I4.1–I4.3`), keep method-specific parameters inside their method dialog in clearly named groups, and prefer moderate breadth with named sections over deep 3+ level nesting ([Larson and Czerwinski, 1998](design-philosophy-sources.md#larson--czerwinski-1998-breadth-vs-depth-in-navigation-hierarchies)).
- **DP2.2 Preserve learned locations.** Keep menu order and 2D toolbar coordinates stable — never rearranging, tab-switching, mutating contextual bars on sub-selection, or reflowing learned coordinates on resize — using bounded groups and outer-edge global landmarks with at most one clearly bounded middle zone swapping per sheet type, and explaining disabled actions in place (`I4.7`, [Scarr, Cockburn, Gutwin and Bunt, 2012](design-philosophy-sources.md#scarr-cockburn-gutwin--bunt-2012-improving-command-selection-with-commandmaps), [Uddin and Gutwin, 2021](design-philosophy-sources.md#uddin--gutwin-2021-the-image-of-the-interface), [Findlater and McGrenere, 2004](design-philosophy-sources.md#findlater--mcgrenere-2004-static-vs-adaptive-vs-adaptable-menus)).
- **DP2.3 Search in the scientist's words.** No single label matches most first-try queries: index rich aliases and plain-language descriptions alongside canonical names, disambiguate results with canonical name + brief description ([Furnas, Landauer, Gomez and Dumais, 1987](design-philosophy-sources.md#furnas-landauer-gomez--dumais-1987-the-vocabulary-problem-in-human-system-communication)), and in non-English locales match both local vocabulary and canonical English statistical terms ([Guo, 2018](design-philosophy-sources.md#guo-2018-non-native-english-speakers-learning-computer-programming)).
- **DP2.4 Stage specialist depth and support growth without clutter.** Tuck specialist methods behind clean progressive disclosure rather than deleting them or leaving faded/blocked "training-wheels" controls visible, while keeping named scent (collapsed `Advanced` sections, browsable menus, search) to offset the awareness cost of hiding features ([Findlater and McGrenere, 2007](design-philosophy-sources.md#findlater--mcgrenere-2007-evaluating-reduced-functionality-interfaces), [McGrenere and Moore, 2000](design-philosophy-sources.md#mcgrenere--moore-2000-are-we-all-in-the-same-bloat)). Reserve memorable shortcuts for frequent commands rather than expecting passive menu labels or push tips to teach them, and support revisitation and strategic batching (recent commands, reusable styles and templates) ([Grossman, Dragicevic and Balakrishnan, 2007](design-philosophy-sources.md#grossman-dragicevic--balakrishnan-2007-strategies-for-accelerating-on-line-learning-of-hotkeys), [Cockburn et al., 2014](design-philosophy-sources.md#cockburn-gutwin-scarr--malacria-2014-supporting-novice-to-expert-transitions)).

---

### Visual Craft

#### DP3 The work carries the weight *(draft)*

Once the method is sound, make the result a pleasure to read: give data, results and figures most of the space and visual emphasis, and make command targets, warnings and stale status prominent through words and accessible cues as well as colour. Use chrome colour sparingly for a small set of consistent, learned roles paired redundantly with text or shape — known redundant colour speeds search, while unlearned or excessive chrome colour interferes with reading and dilutes real signals ([Christ, 1975](design-philosophy-sources.md#christ-1975-review-and-analysis-of-color-coding-research-for-visual-displays)).

Panels, inspectors, dialogs and menus are *scanned*, not read linearly. Disciplined alignment, small bounded groups, balanced local density, low clutter and clear figure–ground contrast govern both search speed and immediate aesthetic order ([Tullis, 1983](design-philosophy-sources.md#tullis-1983-the-formatting-of-alphanumeric-displays), [Parush, Nadir and Shtub, 1998](design-philosophy-sources.md#parush-nadir--shtub-1998-evaluating-the-layout-of-graphical-user-interface-screens), [Miniukovich and De Angeli, 2015](design-philosophy-sources.md#miniukovich--de-angeli-2015-computation-of-interface-aesthetics)). Pair icons with short text labels unless universal and frequent — keeping icons simple, concrete and in one consistent style ([Wiedenbeck, 1999](design-philosophy-sources.md#wiedenbeck-1999-the-use-of-icons-and-labels-in-an-end-user-application-program)) — and design layouts to absorb 2×–3× short-label translation expansion and taller CJK line heights cleanly rather than truncating or breaking alignment stops ([W3C i18n](design-philosophy-sources.md#w3c-internationalization--text-size-in-translation-standards-guideline)). Concrete widget, spacing and icon rules live in [`design-language.md`](design-language.md) and [`interface-design.md`](interface-design.md).

---

### Interaction & Safety

#### DP4 Immediate, reversible, and slip-resistant *(draft)*

The scientist decides when to alter source data, switch methods or overwrite a file, and can always see what happened and what depends on what ([Green and Petre, 1996](design-philosophy-sources.md#green--petre-1996-cognitive-dimensions-of-notations)).

- **DP4.1 Respond at once; move only to explain.** High-frequency, low-novelty desktop actions (menus, palette, grid navigation, recomputation) respond immediately; direct manipulation tracks without lag and stays interruptible; motion is functional only and honours Reduce Motion ([Freiberg, 2023](design-philosophy-sources.md#freiberg-2023-invisible-details-of-interaction-design-practitioner-essay), [Apple HIG: Motion](design-philosophy-sources.md#apple-hig--motion-platform-guideline)).
- **DP4.2 Interrupt in proportion to consequence.** Passive status (recomputation, stale flags, provenance) sits quietly near the work; modal alerts are reserved for critical decisions and kept brief so they do not compound interruption ([Trafton et al., 2003](design-philosophy-sources.md#trafton-et-al-2003-preparing-to-resume-an-interrupted-task), [Apple HIG: Feedback](design-philosophy-sources.md#apple-hig--feedback-platform-guideline)).
- **DP4.3 Compare on real data instead of apply-and-undo.** In open-ended exploratory work (comparing candidate models, transforms or figure styles), prefer non-destructive live previews and side-by-side comparison on the scientist's own data over blind apply-and-undo loops ([Terry and Mynatt, 2002](design-philosophy-sources.md#terry--mynatt-2002-side-views-design-concept), [Liu, Boukhelifa and Eagan, 2020](design-philosophy-sources.md#liu-boukhelifa--eagan-2020-understanding-the-role-of-alternatives-in-data-analysis-practices)).
- **DP4.4 Prevent slips structurally, not with Undo alone.** Keep Undo complete and predictable, separating view navigation from document edits ([Berlage, 1994](design-philosophy-sources.md#berlage-1994-a-selective-undo-mechanism-for-graphical-user-interfaces)); prefer hold-to-engage over latching modes for temporary tasks; separate destructive action classes from lookalike rows; keep interrupted operations visible; and prefer reversibility over habitual "Yes/No" confirmations, reserving deliberate friction for truly irreversible actions ([Norman, 1983](design-philosophy-sources.md#norman-1983-design-rules-based-on-analyses-of-human-error), [Sellen, Kurtenbach and Buxton, 1992](design-philosophy-sources.md#sellen-kurtenbach--buxton-1992-prevention-of-mode-errors-through-sensory-feedback)).

---

### Understanding, Memory & Access

#### DP5 Explain complexity in place *(draft)*

Scientific software surfaces unfamiliar terms and symbols (*Holm–Šídák*, *Geisser–Greenhouse*, *AICc*, *ROUT Q*) alongside large model and option catalogs. Pair canonical names with plain-language descriptions (`DP2.3`), and bring compact, non-occluding, context-tailored definitions to the point of confusion via subtle visual scent — with links to deeper reference context — rather than forcing trips to a manual or an upfront glossary wall ([Head et al., 2021](design-philosophy-sources.md#head-et-al-2021-augmenting-scientific-papers-with-just-in-time-definitions)).

Keep explanations both **sound** (faithful to what is computed) and **complete** (overall process, inputs, assumptions and limits), layered from concrete result-specific meaning to on-demand drill-up overviews ([Kulesza et al., 2013](design-philosophy-sources.md#kulesza-et-al-2013-too-much-too-little-or-just-right)). Stage complexity so the sound default path stays visually primary and novices are not drawn into re-specifying parameters they never needed to touch, without locking out specialist parameters ([Carroll and Carrithers, 1984](design-philosophy-sources.md#carroll--carrithers-1984-training-wheels-in-a-user-interface): their parameter-loop finding, not the blocking mechanism that `DP2.4` rejects), and manage large option catalogs without deleting choices experts want: protect less certain users with a clearly justified default, group and compare options along a few *alignable*, verbally clear criteria rather than flat jargon lists, and provide concrete rationale fit for peer-review accountability ([Chernev, Böckenholt and Goodman, 2015](design-philosophy-sources.md#chernev-böckenholt--goodman-2015-choice-overload)). Never surface a seductive setup cue that invites false statistical inference ([Jun et al., 2022](design-philosophy-sources.md#jun-seo-heer--just-2022-tisane)).

#### DP6 Design for returning and sharing *(draft)*

Memory decays across interruptions and weeks away, and bare sheet names or scattered external scratchpads fail once context is cold. Keep re-orientation cues perceptually visible and situated in the workspace — showing content, recent changes, dependency/stale status, and project-situated notes (`Info` sheets and annotations) so scientists record *why*, not *where* ([Trafton et al., 2003](design-philosophy-sources.md#trafton-et-al-2003-preparing-to-resume-an-interrupted-task), [Parnin and DeLine, 2010](design-philosophy-sources.md#parnin--deline-2010-evaluating-cues-for-resuming-interrupted-programming-tasks)). Because real analysis is messy and scientists rarely document unless it pays off immediately, capture method provenance, linkage steps and metadata automatically at natural decision points during exploration, make lightweight structure immediately useful for navigation, and keep personal exploratory history cleanly separate from shareable outputs (figures, layouts and methods reports) ([Rule, Tabard and Hollan, 2018](design-philosophy-sources.md#rule-tabard--hollan-2018-exploration-and-explanation-in-computational-notebooks), [Kandel et al., 2012](design-philosophy-sources.md#kandel-paepcke-hellerstein--heer-2012-enterprise-data-analysis-and-visualization)).

#### DP7 Usable accessibility *(draft)*

Technical conformance (contrast, target sizes, AccessKit names, roles and states) is necessary but only half the story: non-visual and keyboard-only users are hit hardest by the same structural flaws that slow everyone down — unpredictable navigation, irrelevant chrome ahead of the work, unannounced focus or state changes, and unmemorizable shortcut sprawl ([Power, Freire, Petrie and Swallow, 2012](design-philosophy-sources.md#power-freire-petrie--swallow-2012-guidelines-are-only-half-of-the-story)). On 2D canvases (graphs and multi-panel layouts), expose spatial reading order and relative/boundary cues rather than raw Z-order, pair direct canvas actions with exact symbolic fields, explicitly confirm *which* object changed and *how*, and preserve accessible polarity, contrast and Reduce Motion options ([Schaadhardt, Hiniker and Wobbrock, 2021](design-philosophy-sources.md#schaadhardt-hiniker--wobbrock-2021-understanding-blind-screen-reader-users-experiences-of-digital-artboards), [Non-visual accessibility](interface-design.md#9-non-visual-accessibility)).

---

## 4. Where the rules live today

| Topic | Spec |
|---|---|
| Statistical defaults, reporting and methods | [Statistics implementation](implementation/statistics-implementation.md) and [Statistical Philosophy](statistical-philosophy.md) |
| Colour, spacing, type, controls, icons | [`design-language.md`](design-language.md) |
| Graphs, figures and visual encodings | [`figure-design.md`](figure-design.md) *(a separate Visualisation Philosophy is planned, not yet written)* |
| Behaviour, commands, dialogs, wording, usability review | [`interface-design.md`](interface-design.md) |
| Shell regions and per-surface layout | [`implementation/gui-layout-spec.md`](implementation/gui-layout-spec.md) |
| Manual and release notes | [`documentation-design.md`](documentation-design.md) |
| Localization, catalogs and locale number formatting | [`localization.md`](localization.md) |
| Familiar placement and clean-room limits | [`clean-room.md`](clean-room.md) |
| Evidence ledger, resolved decisions (#1–#7), own choices | [`design-philosophy-sources.md`](design-philosophy-sources.md) |
