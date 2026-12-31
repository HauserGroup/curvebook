# CurveBook Pedagogy Philosophy (Learning the Tool, While Using It, and With It)

> **Draft scaffolding — not yet adopted.** This document is an initial structure for CurveBook's fourth philosophy pillar, prepared for post-`1.0.0` literature triage and review. Provisional principles (`PP1`–`PP6`) and requirements are working hypotheses until backed by triaged sources in [`pedagogy-philosophy-sources.md`](pedagogy-philosophy-sources.md) and promoted by explicit maintainer decision.

**Scope.** This document governs **how scientists learn CurveBook, how scientists learn *while using* CurveBook, and how scientists and students learn *with* CurveBook**: first-run fluency, returning after weeks away, novice-to-expert progression, ambient and pull-only statistical/visual explanation during real research, intentional example projects and teaching materials, and alignment between the desktop interface and the user manual. It complements — and does not duplicate — the adopted [Statistical Philosophy](statistical-philosophy.md) (what is statistically sound), [Visualisation Philosophy](visualisation-philosophy.md) (what is visually honest), [Design Philosophy](design-philosophy.md) (how the interface behaves and feels), and [Documentation Design](documentation-design.md) (how published manuals and references are structured).

**MUST**, **SHOULD**, and **MAY** follow RFC 2119 / RFC 8174 as in [`design-language.md`](design-language.md#how-to-read-this-spec). Source locators, maintenance and triage rules, the decision log, and unplaced ideas live in [`pedagogy-philosophy-sources.md`](pedagogy-philosophy-sources.md). Phased product scope and non-goals live in [`pedagogy-philosophy-scope.md`](pedagogy-philosophy-scope.md).

---

## 1. The philosophy

> **Opinionated, and we show our work.** CurveBook makes deliberate choices about statistics, figures and the interface. It makes consequential defaults visible, gives scientists defensible alternatives, shows how results were produced, and states both the reasons and evidence limits behind its design decisions. *(Shared framing with the adopted [Design Philosophy](design-philosophy.md#1-the-philosophy), [Statistical Philosophy](statistical-philosophy.md#1-vision-and-audience), and [Visualisation Philosophy](visualisation-philosophy.md#1-the-philosophy).)*

**A scientific instrument should leave its user more capable than it found them — without ever feeling like a classroom.**

Most technical software treats approachability and depth as opposing ends of a slider: either hide power behind a simplified mode that experts outgrow, or expose every control up front and leave newcomers to memorize recipes. CurveBook rejects that trade-off. All three modes of learning — **learning *the* tool**, **learning *while using* the tool**, and **learning *with* the tool** — share one mechanism (**learning through real work, with transparent cause-and-effect and fading scaffolding**) while respecting a strict boundary between ambient research work and opt-in study.

### 1.1 Three modes of learning

| Mode | Who & intent | Design boundary | What CurveBook supports |
|---|---|---|---|
| **1. Learning *the* tool** | Working scientist building fluency: first 5 minutes → returning after weeks → daily power user | Recognition over recall, zero tours, no "beginner mode" wall | Productive first use without tutorials; stable spatial landmarks; searching in the scientist's own vocabulary; smooth progression from direct manipulation to reusable templates, batching, and scriptable CLI/MCP workflows. |
| **2. Learning *while using* the tool** | Working scientist doing real research (did *not* ask to be taught) | **Strict `DP2.5`:** ambient defaults + pull-only depth, zero interruptions, peer-to-peer tone | Quiet teaching through honest defaults and figures (individual points, estimation plots, residuals, explicit support vs. extrapolation); design-first questions before results; pull-only definitions and collapsed plain-language reading anchored to *the scientist's own numbers*. |
| **3. Learning *with* the tool** | Students, trainees, PIs, or courses intentionally exploring a concept | **Opt-in space:** rich, hands-on, sandbox-safe — never leaks into normal research workspaces | Curated single-concept sandbox `.curvebook` examples (*Pairing*, *Pseudoreplication*, *Extrapolation*), paired Tier 1 scientist guides, and reproducible lab-onboarding or classroom datasets. |

Separating **Mode 2** (ambient) from **Mode 3** (intentional) is deliberate: it keeps the everyday research workspace razor-quiet for a scientist on a deadline, while giving opt-in study and teaching materials permission to be explicitly pedagogical because the user chose to open them.

### 1.2 Who we are designing for

The same experimental scientists framed in [Statistical Philosophy §1.3](statistical-philosophy.md#13-who-we-are-designing-for) and [Design Philosophy §1.1](design-philosophy.md#11-the-scientists-work):

- **First-time and occasional users** who arrive with a real dataset and a deadline, will not sit through an onboarding tour, and return weeks later with cold memory.
- **Graduate students and trainees** building statistical and graphing habits day by day at the bench, often learning by inspecting their own analyses and reproducing lab workflows.
- **Experienced researchers and biostatisticians** who want a calm, fast, peer-to-peer instrument that never lectures, interrupts, or asks them to turn off "beginner helpers."
- **Instructors and PIs** who want clean, reproducible example projects and honest figures for teaching and lab onboarding.

---

## 2. Taking a position and showing our work

Apply the shared decision test from [Design Philosophy §2](design-philosophy.md#2-taking-a-position-and-showing-our-work):

| | **Strong grounds** | **Weak grounds** |
|---|---|---|
| **High consequence** | **Take a position.** This is what the philosophy is for. | **Don't choose for them.** Show the options side by side, each labelled with what it assumes. |
| **Low consequence** | **Make it a rule** in the spec; no philosophy needed. | **Follow convention** and move on. |

In pedagogy, **high consequence** means a choice that either (a) shapes whether a scientist understands what their analysis actually did, (b) quietly builds or erodes statistical judgment over repeated use, or (c) adds recurring cognitive friction to everyone who does not need the aid (`DP2.5`).

### 2.1 Non-goals (what CurveBook will not do)

To keep teaching genuinely quiet and respectful, CurveBook explicitly rules out:

- **No onboarding tours or forced walkthroughs** on first launch.
- **No "Beginner Mode" / "Simple Mode"** that hides or disables real controls and forces users to relearn the interface later (`DP2.4`; [Carroll & Carrithers, 1984](design-philosophy-sources.md#carroll--carrithers-1984-training-wheels-in-a-user-interface); [Findlater & McGrenere, 2007](design-philosophy-sources.md#findlater--mcgrenere-2007-evaluating-reduced-functionality-interfaces)).
- **No push tips, "Did you know?" popups, or gamified checklists** interrupting real work.
- **No *p*-hacking nudges** — educational cues explain *study design, assumptions, and interpretation*, never "try another test to reach significance" ([Jun et al., 2022](design-philosophy-sources.md#jun-seo-heer--just-2022-tisane)).
- **No condescending or scolding tone** — write peer-to-peer, like a thoughtful colleague.

---

## 3. Provisional principles (`PP1`–`PP6`)

> **Draft status:** Each `PP` identifier below is a provisional scaffold for literature triage in [`pedagogy-philosophy-sources.md`](pedagogy-philosophy-sources.md). Once adopted, IDs become stable and retired requirements keep their numbers.

### PP1 Teach silently through honest defaults and visible cause-and-effect

**Provisional position.** The primary teacher is the normal workflow itself. Honest defaults — showing raw observations, estimation plots, explicit extrapolation limits, and design-matched methods — build better statistical and visual intuition over ten routine analyses than any tutorial paragraph.

- **PP1.1 Defaults carry a one-line domain rationale.** When CurveBook selects a consequential default (e.g., Welch's test, Greenhouse–Geisser correction, Holm–Šídák adjustment, individual points with 95 % CI), a compact, pull-only or quiet in-place line SHOULD state *why* in plain domain terms (`SP4.1`).
- **PP1.2 Direct manipulation shows immediate cause-and-effect.** Exploratory adjustments (exclusions, transformations, model choices, figure encodings) SHOULD let scientists see how inputs, diagnostics, and estimates respond on their own data without blind apply-and-undo loops (`DP4.3`).
- **PP1.3 Never over-assist judgment.** Guidance MUST keep the scientist in plan-based thinking rather than opaque auto-selection; when a control is disabled or a default is recommended, state the underlying constraint ([van Nimwegen et al., 2006](design-philosophy-sources.md#van-nimwegen-et-al-2006-paradox-of-the-assisted-user); [Wacharamanotham et al., 2015](design-philosophy-sources.md#wacharamanotham-subramanian-völkel--borchers-2015-statsplorer)).

*Sources to triage:* see [`pedagogy-philosophy-sources.md#candidate-reading-queue`](pedagogy-philosophy-sources.md#candidate-reading-queue).

---

### PP2 Pull, never push (zero cost to users who do not ask)

**Provisional position.** Every explicit learning aid — term definitions, plain-language result readings, worked examples, and manual links — MUST satisfy `DP2.5`: zero added clicks, banners, or chrome for a scientist who never opens it.

- **PP2.1 Subtle scent, on-demand depth.** Unfamiliar statistical terms and symbols SHOULD carry a quiet visual scent that opens a compact, non-occluding definition on demand, with a link to deeper manual context (`DP5`; [Head et al., 2021](design-philosophy-sources.md#head-et-al-2021-augmenting-scientific-papers-with-just-in-time-definitions)).
- **PP2.2 No unsolicited teaching interruptions.** CurveBook MUST NOT interrupt active analysis or graphing with educational popups, coach marks, or dismissible tip banners (`DP4.2`).
- **PP2.3 Fading scaffolding, never training wheels.** Nothing built for learners should need to be "turned off" by experts; the same workspace stays calm and fast from hour 1 to hour 10,000 ([Cockburn et al., 2014](design-philosophy-sources.md#cockburn-gutwin-scarr--malacria-2014-supporting-novice-to-expert-transitions)).

---

### PP3 Anchor explanations to the scientist's own data

**Provisional position.** Scientists understand statistical concepts faster when explanations speak in the concrete units, groups, sample sizes, and design of their active dataset rather than abstract textbook formulas.

- **PP3.1 Sound and complete mental models.** Explanations SHOULD be both *sound* (faithful to the exact computation that ran) and *complete* (covering inputs, method, assumptions, and limits), layered from concrete result-specific meaning to on-demand conceptual overviews (`DP5`; [Kulesza et al., 2013](design-philosophy-sources.md#kulesza-et-al-2013-too-much-too-little-or-just-right)).
- **PP3.2 Plain-language result reading (opt-in / non-intrusive).** Results MAY offer a compact, collapsed-by-default plain-language reading generated from the actual estimates, intervals, units, and design — helping scientists interpret and accurately report their own results without replacing the formal table or declaring binary "significance" (`SP1.5`, `SP7`).
- **PP3.3 Design first, results second.** Educational cues during analysis setup MUST address experimental structure (units, pairing, nesting, scale) and MUST NOT preview *p*-values or suggest post-hoc test switching (`SP3.2`–`SP3.4`; [Jun et al., 2022](design-philosophy-sources.md#jun-seo-heer--just-2022-tisane)).

---

### PP4 Make the tool learnable by doing, returning, and scaling up

**Provisional position.** Learning CurveBook itself should follow a continuous ramp from first-run recognition to expert throughput, preserving skill transfer from familiar scientific workflows while making CurveBook's own structure easy to rediscover weeks later.

- **PP4.1 First-run success through recognition, not instruction.** Common first tasks (import a table, inspect data, run a basic comparison, produce a clean figure) SHOULD be discoverable from visible landmarks and plain domain labels without reading a manual (`DP1`, `DP2`).
- **PP4.2 Support returning users with cold memory.** Stable 2D landmark positions, clear sheet-to-result linkage, and bilingual command search in the scientist's own vocabulary SHOULD make returning after weeks away effortless (`DP2.2`, `DP2.3`, `DP6`).
- **PP4.3 Smooth ramp from GUI to reproducible automation.** Power workflows — keyboard shortcuts, reusable style/analysis templates, batching, and CLI/MCP scripting — SHOULD reuse the same domain concepts and names as the GUI rather than introducing a second mental model ([Cockburn et al., 2014](design-philosophy-sources.md#cockburn-gutwin-scarr--malacria-2014-supporting-novice-to-expert-transitions); [Grossman et al., 2007](design-philosophy-sources.md#grossman-dragicevic--balakrishnan-2007-strategies-for-accelerating-on-line-learning-of-hotkeys); [McNamara, 2018](design-philosophy-sources.md#mcnamara-2018-key-attributes-of-a-modern-statistical-computing-tool)).

---

### PP5 Curate small, honest examples that teach one concept at a time

**Provisional position.** Opt-in example projects and worked scenarios let trainees, labs, and courses explore statistical and workflow ideas hands-on without adding a single pixel of clutter to working projects.

- **PP5.1 One concept per example.** Built-in example projects SHOULD be small, realistic, and focused on a single conceptual insight (e.g., why pairing matters, pseudoreplication in nested data, extrapolation risk, outliers vs. log-normal skew), with short embedded `Info` notes explaining what to notice and try.
- **PP5.2 Sandbox safety.** Opening an example project SHOULD invite free experimentation (toggle an exclusion, switch a model, inspect residuals) without risk of corrupting the template or cluttering the user's real workspace.

---

### PP6 Keep one vocabulary across interface, results, methods, and manual

**Provisional position.** Learning breaks when the dialog says one thing, the results sheet says another, the methods report uses a third phrase, and the manual uses a fourth.

- **PP6.1 Single canonical vocabulary.** Statistical terms, option names, and plain-language descriptions MUST stay aligned across UI controls, in-place hover cards, results sheets, generated methods reports, and Tier 1 scientist guides ([`documentation-design.md`](documentation-design.md)).
- **PP6.2 Progressive documentation tiers.** In-place UI scent (1–2 lines) SHOULD bridge cleanly to Tier 1 scientist guides ("when to use this and how to read it") and Tier 2 technical references (exact equations, algorithms, and automation contracts), never dumping Tier 2 wire/implementation details into learner-facing surfaces.

---

## 4. Relationship to existing specifications

| Topic | Spec |
|---|---|
| Statistical defaults, assumptions, reporting, methods | [Statistical Philosophy](statistical-philosophy.md) |
| Graphs, figures, visual encodings, captions | [Visualisation Philosophy](visualisation-philosophy.md) and [Figure Design](figure-design.md) |
| UX chrome, discovery, `DP2.5` complexity review, `DP5` in-place help | [Design Philosophy](design-philosophy.md) and [Interface Design](interface-design.md) |
| Published manual tiers, plain-language style, reference pages | [Documentation Design](documentation-design.md) |
| Evidence ledger, triage protocol, candidate reading queue, decision log | [Pedagogy Philosophy: sources](pedagogy-philosophy-sources.md) |
| Post-`1.0.0` phased scope and non-goals | [Pedagogy Philosophy: scope](pedagogy-philosophy-scope.md) |

---

## 5. Open questions & known gaps (pre-adoption)

Tracked here during drafting; once adopted, confirmed gaps become numbered deviations (`PPD1`, `PPD2`, …) mapped to roadmap items in [`pedagogy-philosophy-scope.md`](pedagogy-philosophy-scope.md).

1. **Boundary with `DP2.4` / `DP5` / `documentation-design.md`:** Confirm which rules stay owned by Design Philosophy or Documentation Design and which graduate here so nothing is double-specified.
2. **Evidence base:** Complete literature triage on the candidate reading queue in [`pedagogy-philosophy-sources.md`](pedagogy-philosophy-sources.md#candidate-reading-queue) (minimalist instruction, cognitive load & worked examples, statistics education, explorable explanations, novice-to-expert skill transfer) before freezing `PP1`–`PP6`.
3. **Plain-language result narration (`PP3.2`):** Decide the exact boundary between helpful plain-language reading and over-interpreting scientific conclusions (must never cross `SP1.5` or `SP7` into binary significance verdicts).
4. **Localization of teaching surfaces:** Ensure micro-definitions, plain-language summaries, and example-project notes localize cleanly without breaking layout or drifting from canonical statistical terminology (`DP2.3`, [`localization.md`](localization.md)).
