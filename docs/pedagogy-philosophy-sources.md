# Pedagogy Philosophy: sources (working notes)

> **Evidence ledger (draft scaffold).** The draft [Pedagogy Philosophy](pedagogy-philosophy.md) defines the initial framing and provisional principles (`PP1`–`PP6`). This companion records maintenance rules, cross-referenced sources already read in sibling ledgers, the unread candidate reading queue for future triage, claim tables, the decision log, and triaged ideas, following the format of [`design-philosophy-sources.md`](design-philosophy-sources.md) and [`statistical-philosophy-sources.md`](statistical-philosophy-sources.md).

**Scope boundary.** These notes cover three distinct modes: **(1) learning *the* tool** (first-run discoverability, returning with cold memory, novice-to-expert progression, GUI-to-automation ramp), **(2) learning *while using* the tool** (ambient teaching via honest defaults and visuals, pull-only explanations, and plain-language result reading during real research under `DP2.5`), and **(3) learning *with* the tool** (opt-in worked examples, sandbox datasets, lab onboarding, classroom materials, and manual-to-UI vocabulary alignment). Claims purely about **statistical correctness** belong in [Statistical Philosophy](statistical-philosophy.md); claims purely about **figure encodings** belong in [Visualisation Philosophy](visualisation-philosophy.md); claims purely about **chrome layout, motion, and accessibility** belong in [Design Philosophy](design-philosophy.md). Route out-of-scope papers to the right sibling spec under verdict 3 so the four philosophies stay cleanly separated.

## Maintaining these files

- **File split:** [`pedagogy-philosophy.md`](pedagogy-philosophy.md) holds the philosophy, framing, principles (`PP*`), and deviations (`PPD*` once adopted). [`pedagogy-philosophy-scope.md`](pedagogy-philosophy-scope.md) maps adopted principles to phased post-`1.0.0` product waves and explicit non-goals. This file holds maintenance rules, versions read, page/section-level claim locators (`stated`, `figure`, or `ours`), the decision log, CurveBook's own conventions, and ideas reported during triage.
- **Strength:** **MUST**, **SHOULD**, and **MAY** follow RFC 2119 / RFC 8174, as in [`design-language.md`](design-language.md#how-to-read-this-spec).
- **Sources first:** Record the passage here before writing the rule or decision it supports. **Cite only sources listed as read** (either here or explicitly cross-referenced from a sibling `*-sources.md` ledger); page/chapter/section locators and worked figures live here rather than cluttering the main file (keep main-text citations to at most ~3 key sources per rule).
- **Triage each paper:** Give a single-paragraph résumé of the paper before providing the triage, then pick the lightest verdict: (0) adds nothing new (record only in `Versions read`); (1) strengthens an existing rule, decision, or practice entry; (2) adds a rule or practice entry; (3) belongs elsewhere (`statistical-philosophy.md`, `visualisation-philosophy.md`, `design-philosophy.md`, `documentation-design.md`, `interface-design.md`, or `ROADMAP.md`); or (4) adds a foundation. Note whether the paper sharpens, challenges, or extends a position. Triage MUST always present the agent's full proposal for the user to approve first — **never edit files without explicit user approval.**
- **One idea per position; never reuse IDs:** Split a position if it approaches ten requirements. Keep retired IDs marked as retired rather than reusing them.

**How to read the claim tables.**
- **Locator** is the page in the version read (journal pagination where there is one), plus the source's own section, figure, or table.
- **Claim** is a paraphrase, never a quotation, so the notes stay in CurveBook's own words. Check the wording against the source before relying on it.
- **Kind** says how the item uses the source:
  - **stated**: the source says it;
  - **figure**: a number read from the source's figure or worked example;
  - **ours**: CurveBook's own application or extension of the source, which the source does not itself say.
- PDFs are kept locally and are not committed; the DOI/URL and locator identify each passage.

---

## Cross-referenced sources already read in sibling ledgers

These sources were already read in full and triaged in [`design-philosophy-sources.md`](design-philosophy-sources.md) (see their full bibliographic records, DOIs, and page-level claim tables there). They provide the initial anchor for the draft scaffold without duplicating their claim tables.

| Key | Sibling ledger | Pedagogical relevance |
|---|---|---|
| Carroll & Carrithers 1984 | [`design-philosophy-sources.md`](design-philosophy-sources.md#versions-read) | Parameter-loop finding (staging complexity without blocking experts); basis for rejecting rigid training wheels (`PP2.3`, §2.1). |
| Cockburn, Gutwin, Scarr & Malacria 2014 | [`design-philosophy-sources.md`](design-philosophy-sources.md#versions-read) | Novice-to-expert transitions, rehearsal, spatial memory, and avoiding competing routes (`PP2.3`, `PP4.3`). |
| Findlater & McGrenere 2007 | [`design-philosophy-sources.md`](design-philosophy-sources.md#versions-read) | Reduced-functionality interfaces trade off awareness and findability (`§2.1`, `PP2.3`). |
| Grossman, Dragicevic & Balakrishnan 2007 | [`design-philosophy-sources.md`](design-philosophy-sources.md#versions-read) | Accelerating hotkey learning without relying on passive menu labels or disruptive push tips (`PP4.3`). |
| Guo 2018 | [`design-philosophy-sources.md`](design-philosophy-sources.md#versions-read) | Bilingual terminology support for non-native English learners (`PP4.2`, `PP6.1`). |
| Head et al. 2021 (*ScholarPhi*) | [`design-philosophy-sources.md`](design-philosophy-sources.md#versions-read) | Just-in-time, position-sensitive definitions of scientific terms and symbols (`PP2.1`). |
| Jun, Seo, Heer & Just 2022 (*Tisane*) | [`design-philosophy-sources.md`](design-philosophy-sources.md#versions-read) | Eliciting study-design relationships before fitted results or *p*-values (`§2.1`, `PP3.3`). |
| Kulesza et al. 2013 | [`design-philosophy-sources.md`](design-philosophy-sources.md#versions-read) | Soundness and completeness in user-facing explanations to build accurate mental models (`PP3.1`). |
| McNamara 2018 | [`design-philosophy-sources.md`](design-philosophy-sources.md#versions-read) | Key attributes of modern statistical computing tools for learners and practitioners, including GUI-to-code/reproducibility bridges (`PP4.3`). |
| Singley & Anderson 1985 | [`design-philosophy-sources.md`](design-philosophy-sources.md#versions-read) | Positive skill transfer from shared conceptual workflow structure (`PP4.1`). |
| van Nimwegen et al. 2006 | [`design-philosophy-sources.md`](design-philosophy-sources.md#versions-read) | Paradox of the assisted user: over-assistance erodes plan-based reasoning (`PP1.3`). |
| Wacharamanotham et al. 2015 (*Statsplorer*) | [`design-philosophy-sources.md`](design-philosophy-sources.md#versions-read) | Helping students explore statistical assumptions and alternatives without black-box auto-selection (`PP1.3`). |
| Wild & Pfannkuch 1999 | [`design-philosophy-sources.md`](design-philosophy-sources.md#versions-read) | PPDAC investigative cycle and statistical thinking in empirical enquiry (`§1.1`). |

---

## Versions read (new pedagogy-specific sources)

*None yet. Add entries here only after reading and triaging each source under the protocol above.*

| Key | Source kind | Version read | Coverage |
|---|---|---|---|
| *(pending triage)* | — | — | — |

---

## Candidate reading queue

> **Unread — do not cite until read and triaged.** Topics and candidate papers to read and triage before promoting [`pedagogy-philosophy.md`](pedagogy-philosophy.md) from draft scaffold to adopted specification:

1. **Minimalist instruction & learning by doing** — e.g. Carroll (1990) *The Nurnberg Funnel* / minimalist manuals (action-oriented, error-recovery-first, zero upfront lecture).
2. **Cognitive load & worked examples** — e.g. Sweller / Paas / van Merriënboer on worked examples, fading scaffolding, and intrinsic vs. extraneous cognitive load.
3. **Cognitive apprenticeship & scaffolding** — e.g. Collins, Brown & Newman (1989) on making expert reasoning visible and fading support naturally.
4. **Statistics education & modern pedagogy** — e.g. GAISE College Report (ASA), Cobb (2007/2015) on simulation/resampling intuition, Garfield & Ben-Zvi on building statistical reasoning vs. procedural recipe-following.
5. **Interactive / explorable statistical understanding** — e.g. HCI studies on interactive statistical widgets, direct manipulation of distributions/models, and misconception repair.
6. **Onboarding without tours** — e.g. empirical HCI studies on interactive walkthroughs vs. blank-slate / example-project starting points and retention after multi-week gaps.

---

## Claim tables

*Populated as sources in `Versions read` are triaged.*

---

## Decision log

*No adopted decisions yet. Record resolved design/pedagogy trade-offs here (Decision #1, #2, …) as the philosophy is refined and adopted.*

---

## Ideas reported

*Candidate product ideas surfaced during triage that belong in [`pedagogy-philosophy-scope.md`](pedagogy-philosophy-scope.md) or [`ROADMAP.md`](ROADMAP.md) rather than in core principles:*

- **Opt-in plain-language result reading (`PP3.2`):** Collapsed-by-default 2–3 sentence summary anchored to the scientist's own units, groups, and intervals, doubling as clean draft prose for a manuscript's Results section.
- **Curated single-concept example projects (`PP5`):** 5–6 tiny sandbox `.curvebook` examples accessible from Welcome Hub / Help (e.g., *Pairing vs. unpaired*, *Pseudoreplication in nested data*, *Extrapolation traps*, *Outliers vs. log-normal skew*).
- **One-line "Why this default?" cues (`PP1.1`):** Short domain-grounded rationale visible on demand beside default statistical and figure choices.
