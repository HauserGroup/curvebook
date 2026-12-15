# Visualisation Philosophy: sources (working notes)

> [!CAUTION]
> **DRAFT — DO NOT REFERENCE AS POLICY.**
> These are unstable working reading notes under active iteration. **Agents and contributors MUST NOT cite this file as binding policy or implement changes from tentative triage verdicts recorded here.**

> **Evidence ledger.** The [Visualisation Philosophy](visualisation-philosophy.md) draft defines the framing and principles. This companion records their sources, the decision history, and ideas under consideration, following the format of [`statistical-philosophy-sources.md`](statistical-philosophy-sources.md) and [`design-philosophy-sources.md`](design-philosophy-sources.md).

**Scope boundary.** These notes cover **scientific figures and visual encodings** on figure paper: how data, study structure, uncertainty, scales, colour, annotations, and multi-panel layouts are visually encoded and rendered (on screen and in every export). Claims about **statistical method selection, estimands, or inference rules** belong in [Statistical Philosophy](statistical-philosophy.md); claims about **application chrome, menus, inspectors, or workspace interaction** belong in [Design Philosophy (User Experience)](design-philosophy.md) / [Interface Design](interface-design.md). Route out-of-scope claims under verdict 3 so statistics, visualisation, and UX do not get muddled.

## Maintaining these files

- **File split:** [`visualisation-philosophy.md`](visualisation-philosophy.md) holds the philosophy, foundations, and principles (`VP*`). [`visualisation-philosophy-issues.md`](visualisation-philosophy-issues.md) logs concrete figure/chart defects spotted while drafting, until each becomes an issue or roadmap task. This file holds maintenance rules, versions read, page/section-level claim locators (`stated`, `figure`, or `ours`), the decision log, CurveBook's own thresholds/conventions, and unplaced ideas reported during triage.
- **Strength:** **MUST**, **SHOULD**, and **MAY** follow RFC 2119 / RFC 8174, as in [`design-language.md`](design-language.md#how-to-read-this-spec).
- **Sources first:** Record the passage here before writing the rule or decision it supports. Cite only sources listed as read; page/chapter/section locators and worked figures live here rather than cluttering the main file (keep main-text citations to at most ~3 key sources per rule).
- **Triage each paper:** Give a single-paragraph résumé of the paper before providing the triage, then pick the lightest verdict: (0) adds nothing new (record only in `Versions read`); (1) strengthens an existing rule, decision, or practice entry; (2) adds a rule or practice entry; (3) belongs elsewhere (`figure-design.md`, `design-language.md`, `statistical-philosophy.md`, `design-philosophy.md`, `interface-design.md`, `ROADMAP.md`, or `docs/reference/`); or (4) adds a foundation. Note whether the paper sharpens, challenges, or extends a position. Triage MUST always present the agent's full proposal for the user to approve first — **never edit files without explicit user approval.**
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

*(Empty until papers are triaged for this philosophy. Existing cross-philosophy referrals are listed below until they are formally triaged into `VP*` rules.)*

| Key | Source kind | Version read | Coverage |
|---|---|---|---|

---

## Incoming referrals from Design & Statistical philosophies

Papers already read during the [Statistical Philosophy](statistical-philosophy-sources.md) or [Design Philosophy](design-philosophy-sources.md) passes that had figure/encoding claims routed to `figure-design.md` or Visualisation Philosophy. Re-triage each into `Versions read` and claim tables here when ready to adopt it into `VP*` principles.

| Source | Origin ledger | Routed topic / claim | Current target |
|---|---|---|---|
| Cleveland & McGill 1984 | [`design-philosophy-sources.md`](design-philosophy-sources.md#visualisation-philosophy--figure-design-referrals) | Position on a common scale beats unaligned stacked bars and pie slices; plotting curve differences directly exposes separation hidden in raw curves. | `figure-design.md` (`F1.4`, `F5.4`), `design-language.md` (`V10.2`) |
| Weissgerber et al. 2015 | [`design-philosophy-sources.md`](design-philosophy-sources.md#visualisation-philosophy--figure-design-referrals), [`statistical-philosophy-sources.md`](statistical-philosophy-sources.md#weissgerber-milic-winham--garovic-2015) | Summary bars hide distributions and paired consistency; show individual observations and connecting lines for small-sample continuous data (Figs. 1–3, pp. 2–4). | `figure-design.md` (`F4.1`, `F4.8`) |
| Cumming et al. 2007 | [`statistical-philosophy-sources.md`](statistical-philosophy-sources.md#versions-read) | Legends state what error bars represent (p. 8); no error bars on a single representative experiment (p. 9); error-bar overlap rules (pp. 9–11, Figs. 5–6). | `figure-design.md` |
| Ho et al. 2019 | [`statistical-philosophy-sources.md`](statistical-philosophy-sources.md#ideas-reported) | Estimation plots for two-group, paired, and shared-control comparisons (p. 565, Fig. 1). | `figure-design.md` |
| Lord et al. 2020 | [`statistical-philosophy-sources.md`](statistical-philosophy-sources.md#ideas-reported) | SuperPlots for nested tables: technical replicates coloured by unit, larger unit means, and generated legend unit-count line (pp. 3–4, Fig. 1). | `figure-design.md` |
| Pocock et al. 2002 | [`statistical-philosophy-sources.md`](statistical-philosophy-sources.md#ideas-reported) | Cumulative-event ("going up") survival plots without broken Y-axes when event rate < 30 % (pp. 1686–1688, Fig. 1); right-tail X-axis curtailment at ~10–20 % at risk (pp. 1687–1688, Figs. 2–3). | `figure-design.md` |
| Matthews et al. 1990 | [`statistical-philosophy-sources.md`](statistical-philosophy-sources.md#ideas-reported) | Individual-trajectory ("spaghetti" / small-multiples) displays on shared axes for serial measurements (pp. 231–234, Figs. 3–4, 6). | `figure-design.md` (`SP2.4`) |
| Piepho 2018 | [`statistical-philosophy-sources.md`](statistical-philosophy-sources.md#versions-read) | Compact letter displays stop helping beyond about ten groups (p. 434). | `figure-design.md` |
| Steegen et al. 2016 | [`statistical-philosophy-sources.md`](statistical-philosophy-sources.md#versions-read) | Multiverse / stability displays (pp. 706–708, Figs. 1–2). | `figure-design.md` |
| Lakens et al. 2018 | [`statistical-philosophy-sources.md`](statistical-philosophy-sources.md#ideas-reported) | Equivalence plots showing 90 % and 95 % CIs against equivalence bounds (pp. 260–261). | `figure-design.md` |
| Rafi & Greenland 2020 | [`statistical-philosophy-sources.md`](statistical-philosophy-sources.md#ideas-reported) | Compatibility / surprisal curves across candidate effect values (pp. 8–9, Figs. 2–3). | `figure-design.md` |
| López Puga et al. 2015a | [`statistical-philosophy-sources.md`](statistical-philosophy-sources.md#ideas-reported) | Probability / mosaic-style plot for contingency tables (p. 277, Fig. 1). | `figure-design.md` |

---

## Decision log

Resolved visualisation questions settled during drafting. Decisions start at 1; never reuse retired IDs.

| # | Question | Decision | Rules |
|---|---|---|---|

---

## CurveBook's own choices

Thresholds and conventions CurveBook sets itself (where no single source states the number). Recorded here so they are not mistaken for empirical findings.

| Used in | Locator | Claim | Kind |
|---|---|---|---|

---

## Ideas reported

Ideas a triage reported that are not yet visualisation philosophy principles or requirements. Each stays here until the maintainer places it (`figure-design.md`, `design-language.md`, `ROADMAP.md`, or a `VP` principle) or declines it. **Status** is one of: Open; Scheduled; Deferred; Covered by a `VP` rule; Placed (with where); or Declined.

| Idea | Source | Possible home | Status |
|---|---|---|---|
| Residual sparkline in each row of a fit results table (with an AccessKit text equivalent) and optional distribution strip above Data Table columns to expose typos and 1000-fold unit slips during entry | Referred from [`design-philosophy-sources.md`](design-philosophy-sources.md#ideas-reported) (Tufte, *Seeing with Fresh Eyes* 2020; idea only, book not re-read, so no evidence claim) | `visualisation-philosophy.md` / `figure-design.md` / `ROADMAP.md` | Open |
