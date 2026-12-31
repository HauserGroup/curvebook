# Pedagogy Philosophy: sources (working notes)

> **Evidence ledger (open scaffold).** The draft [Pedagogy Philosophy](pedagogy-philosophy.md) holds the tentative framing and open questions. This companion records maintenance rules, cross-referenced sources already read in sibling ledgers, new sources read and triaged, claim tables, the decision log, and triaged ideas, following the format of [`design-philosophy-sources.md`](design-philosophy-sources.md) and [`statistical-philosophy-sources.md`](statistical-philosophy-sources.md).

**Scope boundary (tentative).** These notes cover three modes: **(1) learning *the* tool**, **(2) learning *while using* the tool**, and **(3) learning *with* the tool**. Claims purely about **statistical correctness** belong in [Statistical Philosophy](statistical-philosophy.md); claims purely about **figure encodings** belong in [Visualisation Philosophy](visualisation-philosophy.md); claims purely about **chrome layout, motion, and accessibility** belong in [Design Philosophy](design-philosophy.md). Route out-of-scope papers to the right sibling spec under verdict 3 so the four philosophies stay cleanly separated.

## Maintaining these files

- **File split:** [`pedagogy-philosophy.md`](pedagogy-philosophy.md) holds the philosophy, framing, adopted principles (`PP*`), and deviations (`PPD*` once adopted). [`pedagogy-philosophy-scope.md`](pedagogy-philosophy-scope.md) maps adopted principles to phased post-`1.0.0` scope. This file holds maintenance rules, versions read, page/section-level claim locators (`stated`, `figure`, or `ours`), the decision log, CurveBook's own conventions, and ideas reported during triage.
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

Sources already read in full and triaged in [`design-philosophy-sources.md`](design-philosophy-sources.md) that touch learning, explanation, or skill transfer (listed for orientation; full citations and claim tables remain in their owning ledger):

| Key | Sibling ledger | Potential relevance (to evaluate during triage) |
|---|---|---|
| Carroll & Carrithers 1984 | [`design-philosophy-sources.md`](design-philosophy-sources.md#versions-read) | Parameter-loop finding and training-wheels trade-offs |
| Cockburn, Gutwin, Scarr & Malacria 2014 | [`design-philosophy-sources.md`](design-philosophy-sources.md#versions-read) | Novice-to-expert transitions and rehearsal |
| Findlater & McGrenere 2007 | [`design-philosophy-sources.md`](design-philosophy-sources.md#versions-read) | Reduced-functionality interfaces: findability vs. awareness |
| Grossman, Dragicevic & Balakrishnan 2007 | [`design-philosophy-sources.md`](design-philosophy-sources.md#versions-read) | On-line learning of hotkeys |
| Guo 2018 | [`design-philosophy-sources.md`](design-philosophy-sources.md#versions-read) | Non-native English learners and bilingual terminology |
| Head et al. 2021 (*ScholarPhi*) | [`design-philosophy-sources.md`](design-philosophy-sources.md#versions-read) | Just-in-time, position-sensitive definitions of terms and symbols |
| Jun, Seo, Heer & Just 2022 (*Tisane*) | [`design-philosophy-sources.md`](design-philosophy-sources.md#versions-read) | Conceptual study-design elicitation before results or *p*-values |
| Kulesza et al. 2013 | [`design-philosophy-sources.md`](design-philosophy-sources.md#versions-read) | Soundness and completeness in explanations and mental models |
| McNamara 2018 | [`design-philosophy-sources.md`](design-philosophy-sources.md#versions-read) | Attributes of modern statistical computing tools for learners and practitioners |
| Singley & Anderson 1985 | [`design-philosophy-sources.md`](design-philosophy-sources.md#versions-read) | Positive skill transfer across conceptual workflow structures |
| van Nimwegen et al. 2006 | [`design-philosophy-sources.md`](design-philosophy-sources.md#versions-read) | Paradox of the assisted user (over-assistance vs. plan-based thinking) |
| Wacharamanotham et al. 2015 (*Statsplorer*) | [`design-philosophy-sources.md`](design-philosophy-sources.md#versions-read) | Exploring statistical assumptions and alternatives without black-box auto-selection |
| Wild & Pfannkuch 1999 | [`design-philosophy-sources.md`](design-philosophy-sources.md#versions-read) | PPDAC investigative cycle and statistical thinking |

---

## Versions read

*None yet. Add entries here only after reading and triaging each source under the protocol above.*

| Key | Source kind | Version read | Coverage |
|---|---|---|---|
| *(pending triage)* | — | — | — |

---

## Candidate reading queue

> **Unread — do not cite until read and triaged.** Broad topic areas to sample and triage before drafting positions in [`pedagogy-philosophy.md`](pedagogy-philosophy.md):

1. **Minimalist instruction & learning by doing** (action-oriented documentation, error recovery, learning without upfront lectures).
2. **Cognitive load, worked examples & fading scaffolding** (intrinsic vs. extraneous load, expertise reversal effect).
3. **Cognitive apprenticeship & active learning** (making expert reasoning visible during authentic tasks).
4. **Statistics education & statistical thinking** (conceptual reasoning vs. procedural recipe-following, simulation/visual intuition, common misconceptions).
5. **Interactive / explorable statistical understanding** (direct manipulation of data/models for intuition and misconception repair).
6. **Onboarding, retention & returning users** (empirical comparisons of tours, blank slates, and example projects across multi-week gaps).

---

## Claim tables

*Populated as sources in `Versions read` are triaged.*

---

## Decision log

*No decisions yet. Record resolved trade-offs here as positions emerge from triage.*

---

## Ideas reported

*Populated during triage when a concrete product idea belongs in [`pedagogy-philosophy-scope.md`](pedagogy-philosophy-scope.md) or [`ROADMAP.md`](ROADMAP.md) rather than in core principles.*
