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

| Key | Source kind | Version read | Coverage |
|---|---|---|---|
| Cleveland & McGill 1984 | Theoretical framework + 2 controlled paper-packet experiments ($n = 51$ usable subjects each) | Journal version, *Journal of the American Statistical Association* 79(387), "Graphical Perception: Theory, Experimentation, and Application to the Development of Graphical Methods", <https://doi.org/10.1080/01621459.1984.10478080>. Read in full apart from the reference list. **Verdict 1** (strengthens `§1.2` foundations with primary empirical evidence; resolves incoming referral) + **Verdict 3** (`Ideas reported` for `figure-design.md`). | pp. 531–554 (Figs. 1–31) |
| Franconeri et al. 2021 | Integrative narrative review (perception, graph comprehension, cognition, uncertainty & risk) | Journal version, *Psychological Science in the Public Interest* 22(3), "The Science of Visual Data Communication: What Works", <https://doi.org/10.1177/15291006211051956>. Read in full apart from the reference list. **Verdict 4** (cognitive foundations) + **Verdict 3** (`Ideas reported` for `figure-design.md`). | pp. 110–161 (Figs. 1–27, Box 1) |

---

## Cleveland & McGill (1984)

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `§1.2` | §6, pp. 552–553 | *Evidence boundary:* The two experiments tested only two-value percentage/ratio judgments on stripped-down bar and pie charts without intermediate tick marks (isolating pure geometrical decoding from mental arithmetic) and directly tested only position vs. length and position vs. angle; the rest of the 6-tier ordering is hypothesized from psychophysics and visual demonstrations, and applies to pairwise ratio extraction rather than all tasks (see Franconeri et al. 2021). | stated |
| `§1.2` | §§2–3, pp. 532–538, Fig. 1 | Hypothesizes 10 elementary perceptual tasks ranked in 6 accuracy tiers: (1) position along a common scale; (2) position along nonaligned scales; (3) length, direction, angle; (4) area; (5) volume, curvature; (6) shading, colour saturation (excluding hue/texture as categorical). Notes that tables beat graphs for reading exact decimals, but more accurate elementary decoding improves pattern perception and mental organization (p. 535). | stated; figure |
| `§1.2`, `Ideas reported` | §3, pp. 537–538 | Grounds length > area > volume in Stevens' power law ($\alpha \approx 1$ for length, $< 1$ for area, smaller for volume; Baird 1970), and explicitly advises *against* power-transforming circle areas or volumes to compensate for $\alpha < 1$ because individual viewers' $\alpha$ exponents vary substantially. Explains why framed rectangles beat unframed bars via Weber's Law (the short unfilled complement gives a larger relative difference). | stated |
| `§1.2` | §§4.2–4.5, pp. 539–546, Figs. 3–4, 13–21 | In two experiments ($n = 51$ usable subjects each; no detected accuracy difference between technical and nontechnical groups), position on a common scale was **1.4×–2.5×** more accurate than unaligned stacked-bar length (0.51–1.32 $\log_2$ error units; large errors 5.3× more frequent for length) and **1.96×** more accurate than pie-chart angle (0.97 $\log_2$ units, 95% bootstrap CI `(0.79, 1.15)`; large errors 7.3× more frequent for angle). Both length and angle showed systematic negative bias (underestimation) in the 25–50% / 30–70% middle range, whereas position was unbiased. | figure |
| `§1.2` | §4.5, §6, pp. 544, 552, Figs. 16–17 | Even within "position along a common scale" (Types 1–3), judgment error increased as horizontal separation perpendicular to the common axis grew (0 cm → 2.8 cm → 5.6 cm), motivating treating position accuracy as a continuum that degrades with separation distance. | stated; figure |
| `§1.2`, `Ideas reported` | §§5.1–5.2, pp. 545–549, Figs. 6, 22–28 | Recommends dot charts / grouped dot charts (or bar / grouped bar charts) over pie charts and divided/stacked bar charts so all parts use position on a common scale. Shows that readers judge shortest *perpendicular* distance rather than vertical distance between curves—hiding even gross qualitative patterns (Figs. 26–27; Playfair balance peak around 1760 in Fig. 28)—and concludes that curve differences should be plotted directly on their own Cartesian axis and divided/stacked line charts abandoned. | stated; figure |
| `Ideas reported` | §5.4, pp. 550–552 | Circles tolerate heavy overplotting better than squares because overlapping circles form non-circular intersections so individual points remain distinguishable (p. 551). Recommends baseline-aligned diagnostics such as hanging rootograms (converting histogram-vs-density length judgments to common-scale position) and planar scatterplot projections over multidimensional glyphs/faces (pp. 551–552). | stated |

---

## Franconeri, Padilla, Shah, Zacks & Hullman (2021)

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `§1.2` | p. 112 ("The Structure of Our Review") | *Evidence boundary:* Framed around communicating quantitative data to students, coworkers, and nonspecialist audiences rather than specialist exploratory tools; secondary synthesis whose primary empirical claims (e.g., error-bar vs. density decisions, shape space, Y-axis truncation) should be checked in their primary papers before locking binding `VP*` rules. | stated |
| `§1.2` | pp. 113–114, Fig. 1 | Visualizing raw data (histograms, scatterplots) before trusting summary statistics exposes radically different distributions that share identical means, SDs, and correlations (Anscombe 1973; Matejka & Fitzmaurice 2017). | stated; figure |
| `§1.2` | pp. 114–116, 120–121, Fig. 2 | For two-value ratio judgments, perceptual precision ranks position > length > area > angle/intensity (Cleveland & McGill 1984; Heer & Bostock 2010), but the ranking is task-dependent: for judging an average across many values, intensity can outperform position (Albers et al. 2014; Correll et al. 2012). | stated; figure |
| `§1.2` | pp. 116–117, Figs. 2–3 | Truncated Y-axes on bar/length plots persistently inflate perceived differences even when attentive viewers type the exact numeric values and see a broken-axis symbol (Pandey et al. 2015; Correll et al. 2020); however, forcing zero on interval variables with no natural zero (e.g., °F temperature) can hide practically important variation. | stated; figure |
| `§1.2` | pp. 115, 118–120, Figs. 2, 4 | Recurring perceptual distortions: scaling 2D marks by diameter/height instead of area squares perceived ratios; 3D perspective inflates foreground segments; viewers judge perpendicular rather than vertical distance between steep curves (motivating explicit difference curves); simultaneous contrast distorts intensities plotted on varying intensity backgrounds; multi-hue/rainbow colormaps create categorical boundaries that exaggerate differences straddling hue transitions. | stated; figure |
| `§1.2`, `Ideas reported` | pp. 118–119, Fig. 4 | Combining two variables in a scatterplot yields integral percepts (correlation, 2D outliers) at the expense of reading each marginal distribution separately, motivating paired marginal histograms. | stated; figure |
| `§1.2`, `Ideas reported` | pp. 120, 122, Figs. 5–6 | Colour differentiates nominal groups far more efficiently than shape, and standard polygon shape sets (circle, square, triangle, diamond) are poorly separated in perceptual space compared with mixing open/closed, intersecting, and spiky shapes (Burlinson et al. 2017; Huang 2020). Redundant colour + shape adds little efficiency for typical vision and can confuse viewers into expecting two nominal variables, except when needed for CVD accessibility (where double-encoding + a CVD-safe palette is the most inclusive option). | stated; figure |
| `§1.2` | pp. 123–128, Figs. 2, 7–11 | Global ensemble statistics (min, max, mean, outliers) are extracted in parallel within a fraction of a second, whereas subset comparisons are slow and serial (a few per second, capped at ~4 interacting variables). Grouping cues control which comparisons occur roughly in order `connecting lines > proximity > hue > shape` (Fig. 8); directly plotting deltas bypasses sluggish comparisons; and presenters suffer a "curse of knowledge" that leads them to overestimate what naive viewers will notice (Xiong, Van Weelden & Franconeri 2020, Fig. 11). | stated; figure |
| `§1.2`, `Ideas reported` | pp. 129–130, Fig. 13 | Legends tax limited working memory through repeated back-and-forth lookups; direct labels speed reading and improve accuracy (Lohse 1993), except where a legend serves as an index (e.g., alphabetical/grouped lookup). Static displays generally beat animations for comprehension due to transient-information load, except animations of random draws for uncertainty (HOPs). | stated; figure |
| `§1.2`, `Ideas reported` | pp. 131–132, Fig. 15 | Empirical evidence for strict minimalism / maximizing the "data-ink ratio" is mixed for aesthetics and weak/inconsistent for objective performance; stripping elements can help or hurt depending on the element and task, whereas related pictorial elements can aid recognition memory. | stated; figure |
| `§1.2` | pp. 129, 132–137, Figs. 16–18 | Graph comprehension depends on learned schemas: unfamiliar formats require explicit learning; up = more and right = more are strong directional expectations; darker and more opaque both map cleanly to "more" on light/white backgrounds but conflict on dark backgrounds (Schloss et al. 2018, Fig. 18); bars encourage discrete comparisons while lines encourage continuous trends (Zacks & Tversky 1999, Fig. 18); and aggregating correlational data into fewer bars increases unwarranted causal inferences relative to scatterplots showing individual points (Xiong, Shapiro et al. 2020). | stated; figure |
| `§1.2` | pp. 140–147, Figs. 20–26 | Error bars and summary bars are widely misread even by trained researchers: CI-overlap fallacies (Belia et al. 2005), within-the-bar bias (points inside a bar feel more likely than equidistant points above it; Newman & Scholl 2012; Correll & Gleicher 2014b), mistaking CIs for discrete data ranges (Joslyn & LeClerc 2012), and overestimating treatment effects from 1.96 SE intervals compared with 1.96 SD predictive intervals even after Y-axis rescaling (Hofman et al. 2020, Fig. 20). Distributions (density/violin plots) and discrete frequency framings (quantile dot plots, icon arrays, HOPs) improve calibration and decisions. | stated; figure |

---

## Incoming referrals from Design & Statistical philosophies

Papers already read during the [Statistical Philosophy](statistical-philosophy-sources.md) or [Design Philosophy](design-philosophy-sources.md) passes that had figure/encoding claims routed to `figure-design.md` or Visualisation Philosophy. Re-triage each into `Versions read` and claim tables here when ready to adopt it into `VP*` principles.

| Source | Origin ledger | Routed topic / claim | Current target |
|---|---|---|---|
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
| Revisit `F2.5` default marker shape cycle (currently all closed polygons) against perceptual shape space (mixing open/closed shapes) and settle CurveBook's deliberate stance on redundant colour + shape encoding (typical-vision confusion vs. CVD accessibility) | Franconeri et al. 2021 (pp. 120, 122, Figs. 5–6; citing Huang 2020, Burlinson et al. 2017, Gleicher et al. 2013) | `visualisation-philosophy.md` / `figure-design.md` (`F2.5`) | Open |
| Revisit `F1.4` wording so clean figure defaults are grounded in working memory, illusion prevention, and comparison guidance rather than a bare "data-ink ratio" mantra | Franconeri et al. 2021 (pp. 131–132, Fig. 15) | `figure-design.md` (`F1.4`) | Open |
| Direct-labelling option/default for small-series line and curve plots to replace separate legends where unambiguous (keeping legends where indexing/lookup is needed) | Franconeri et al. 2021 (pp. 129–130, Fig. 13; citing Lohse 1993) | `visualisation-philosophy.md` / `figure-design.md` / `ROADMAP.md` | Open |
| Optional marginal histograms/distributions alongside scatterplots and explicit difference ("delta") plots for paired/curve comparisons to bypass steep-slope illusions and serial comparison limits | Franconeri et al. 2021 (pp. 115, 118–119, 124, Figs. 2, 4); Cleveland & McGill 1984 (§5.2, pp. 545–549, Figs. 6, 26–28) | `visualisation-philosophy.md` / `figure-design.md` / `ROADMAP.md` | Open |
| Prefer dot charts / grouped dot charts (or grouped bars) over pie charts, stacked bar charts, and stacked area/line charts as defaults when comparing parts or series magnitudes | Cleveland & McGill 1984 (§§5.1–5.2, pp. 545–548, Figs. 22–25) | `visualisation-philosophy.md` / `figure-design.md` | Open |
| Keep circle as the default overplotting marker (overlapping circles remain distinguishable better than squares) and keep bubble/circle area strictly linear in data rather than power-adjusted for Stevens' $\alpha$ | Cleveland & McGill 1984 (§3, p. 538; §5.4, p. 551) | `figure-design.md` (`F2.5`) | Open |
| Consider hanging rootograms / baseline-aligned distribution-fit diagnostics so model-vs-data deviations are judged as position along a common horizontal baseline | Cleveland & McGill 1984 (§5.4, p. 551) | `figure-design.md` / `ROADMAP.md` | Open |
