# Statistical Philosophy: sources (working notes)

> **Evidence ledger.** The [internal statistical specification](statistical-philosophy.md) defines requirements. This companion records their sources, the decision history, and ideas under consideration.

This file records which passage of each source the Statistical Philosophy rests on, so every claim can be checked against the text and every item affected by a source can be found.

## Maintaining these files

- **Two-file split:** [`statistical-philosophy.md`](statistical-philosophy.md) holds vision, foundations, positions and requirements, deviations (`SPD*`), references, and the practices lookup appendix (`SPA*`). This file holds maintenance rules, versions read, page-level claim locators (`stated`, `figure`, or `ours`), the decision log (decisions 1–18), CurveBook's own thresholds, and unplaced ideas reported during triage.
- **Strength:** **MUST**, **SHOULD**, and **MAY** follow RFC 2119 / RFC 8174, as in [`design-language.md`](design-language.md#how-to-read-this-spec).
- **Sources first:** Record the passage here before writing the rule or decision it supports. Cite only sources listed as read; page/chapter locators and worked figures live here rather than cluttering the main file (keep main-text citations to at most ~3 key sources per rule).
- **Triage each paper:** Start with a 2–3 sentence summary, then pick the lightest verdict: (0) adds nothing new (record only in `Versions read`); (1) strengthens an existing rule, decision, or `SPA` entry; (2) adds a rule or `SPA` entry; (3) belongs elsewhere (`figure-design.md`, `interface-design.md`, `ROADMAP.md`, or `docs/reference/`); or (4) adds a foundation. Note whether the paper sharpens, challenges, or extends a position, and wait for maintainer approval before editing.
- **One idea per position; never reuse IDs:** Split a position if it approaches ten requirements. Keep retired IDs marked as retired rather than reusing them; future open questions/decisions continue from 19.

**How to read the claim tables.**
- **Locator** is the page in the version read (journal pagination where there is one), plus the source's own section, figure, or table.
- **Claim** is a paraphrase, never a quotation, so the notes stay in CurveBook's own words. Check the wording against the source before relying on it.
- **Kind** says how the item uses the source:
  - **stated**: the source says it;
  - **figure**: a number read from the source's figure or worked example;
  - **ours**: CurveBook's own application or extension of the source, which the source does not itself say.
- The PDFs are kept locally and are not committed; the DOI and locator identify each passage.

---

## Versions read

| Key | Version read | Pages |
|---|---|---|
| Aguinis et al. 2013 | **OnlineFirst version**, *Organizational Research Methods*, published online 14 January 2013, paginated 1–32. The version of record is 16(2), 270–301; its pages differ, and locators here use the OnlineFirst pages. | 1–29 read (30–32 are references) |
| Altman & Royston 2006 | Journal version, *BMJ* 332(7549), "The cost of dichotomising continuous variables", <https://doi.org/10.1136/bmj.332.7549.1080>. Read in full. Triaged 2026-12-11. | 1080 |
| Baguley 2009 | Journal version, *British Journal of Psychology* 100(3). Read in full apart from the reference list. Triaged 2026-12-10. To return to: pp. 605–607 (reliability and range-restriction corrections, Fig. 1), for the register of defaults if CurveBook ever offers corrected standardized effects; p. 612 (odds ratios over φ for categorical outcomes). | 603–617 |
| Bender & Lange 2001 | Journal version, *Journal of Clinical Epidemiology* 54(4). Read in full apart from the reference list. To return to: p. 345 (Holm rather than Bonferroni; Tukey, Dunnett, and REGW after an ANOVA; Duncan's test does not control the family-wise error rate; multistage tests give no simultaneous intervals; the three-group closed-testing rule) and p. 346 (summary measures such as the area under the curve for repeated measurements) for the register of defaults. | 343–349 |
| Benjamini et al. 2021 | Journal version, *Annals of Applied Statistics* 15(3), "The ASA president's task force statement on statistical significance and replicability". Read in full; the supplements (biographies, Chinese translation) not read. | 1084–1085 |
| Burnham & Anderson 2004 | Journal version, *Sociological Methods & Research* 33(2), "Multimodel Inference: Understanding AIC and BIC in Model Selection", <https://doi.org/10.1177/0049124104268644>. Read in full apart from the reference list. Triaged 2026-12-13 (replaces textbook-summary AICc clauses in `SP6.6`, `SPA23`). | 261–304 |
| Christopoulos 1998 | Journal version, *Trends in Pharmacological Sciences* 19(9), "Assessing the distribution of parameters in models of ligand–receptor interaction: to log or not to log", <https://doi.org/10.1016/S0165-6147(98)01240-1>. Read in full apart from the reference list. Triaged 2026-12-11. | 351–357 |
| Cole 2015 | Leading article, *Archives of Disease in Childhood* 100(7), open access (CC BY 4.0). Read in full, including Table 1. To return to: p. 608 (aligning on the decimal point) for `interface-design.md`; Table 1, p. 609 (percentages, correlations, test statistics, ratios) for the register of defaults. | 608–609 |
| Cumberland et al. 2015 | Journal version, *Journal of Biopharmaceutical Statistics* 25(5), "Nonlinear calibration model choice between the four and five-parameter logistic models", <https://doi.org/10.1080/10543406.2014.920345>. Read in full apart from the reference list; supplemental materials unread. Names commercial software, which CurveBook's documents do not. Triaged 2026-12-11 (Verdict 3: adds inverse-interpolation guidance in `docs/reference/fitting.md`). | 972–983 |
| Cumming et al. 2007 | Journal version, *Journal of Cell Biology* 177(1), feature article. Read in full apart from the reference list. To return to: p. 8 (rule 1, legends say what the bars are), p. 9 (rule 3, no error bars or *P* values on a single "representative" experiment), and pp. 9–11, Figs. 5–6 (overlap rules) for `figure-design.md`. | 7–11 |
| Curran-Everett 2013 | Journal version, *Advances in Physiology Education* 37(3), "Explorations in statistics: the analysis of ratios and normalized data", <https://doi.org/10.1152/advan.00053.2013>. Read in full apart from the reference list; R companion script not read. Triaged 2026-12-10. | 213–219 |
| Delacre et al. 2017 | Journal version, *International Review of Social Psychology* 30(1), open access (CC BY 4.0). Read in full apart from the reference list; the additional file and the published correction (irsp.661) not read. To return to: pp. 92–93 and 98 (bootstrapped and trimmed *t* tests, variance checks) for the register of defaults. | 92–101 |
| Delacre et al. 2019 | Journal version, *International Review of Social Psychology* 32(1), article 13, open access (CC BY 4.0), paginated 1–12. Read in full apart from the reference list; formulas and per-figure results skimmed, supplement not read. To return to: pp. 9–10 (against Brown–Forsythe's *F*\*; when Welch's *W* loses power; small skewed samples) for the register of defaults. | 1–12 |
| Dowd & Riggs 1965 | Journal version, *Journal of Biological Chemistry* 240(2), open access (CC BY), "A Comparison of Estimates of Michaelis–Menten Kinetic Constants from Various Linear Transformations", <https://doi.org/10.1016/S0021-9258(17)45254-9>. Read in full. Triaged 2026-12-13 (replaces textbook-summary Lineweaver–Burk clauses in `SP6.5`, `SPA22`). | 863–869 |
| Ewald 2006 | Journal version, *Journal of Clinical Epidemiology* 59(8), "Post hoc choice of cut points introduced bias to diagnostic research", <https://doi.org/10.1016/j.jclinepi.2005.11.025>. Read in full apart from the reference list. Names commercial software, which CurveBook's documents do not. Methodological caveat: ran only 20 manual simulations per condition at a single Gaussian separation (*d* = 2.0), so exact percentages are rough illustrations rather than high-precision benchmarks. Triaged 2026-12-11. | 798–801 |
| Fay & Proschan 2010 | **NIH-PA Author Manuscript** (available in PMC 2010 April 21, paginated 1–37); published version of record is *Statistics Surveys* 4, 1–39 (<https://doi.org/10.1214/09-SS051>), whose page numbers differ. Locators here use the author manuscript pages. Read in full apart from the reference list and Appendices B–C. Triaged 2026-12-11. | 1–37 (manuscript) |
| Games & Howell 1976 | Journal version, *Journal of Educational Statistics* 1(2), "Pairwise Multiple Comparison Procedures with Unequal N's and/or Variances: A Monte Carlo Study", <https://doi.org/10.3102/10769986001002113>. Read in full apart from the reference list. Triaged 2026-12-11 (resolves decision 12: approximate small-*n* FWER control for Games–Howell). | 113–125 |
| Gelman & Carlin 2014 | Journal version, *Perspectives on Psychological Science* 9(6). Read in full, including the notes and appendix code. | 641–651 |
| Gelman & Hennig 2017 | Journal version with discussion, *JRSS A* 180(4) | 967–1033 (paper 967–995) |
| Gelman et al. 2009 | **Preprint**, arXiv:0907.2478v1, 13 July 2009, 30 pages. The version of record (*Journal of Research on Educational Effectiveness* 5(2), 189–211, 2012) was not read; its text and pages may differ, and locators here use the preprint pages. The caption of Fig. 4 is garbled in this version. To return to: pp. 8–12 (partial pooling) for the register of defaults, if estimates for many groups are taken up; p. 7 and Fig. 2 (errors of magnitude in noisy studies) for SP7. | 1–27 read (28–30 are references) |
| Gelman & Loken 2013 | **Preprint**, Columbia University, 14 November 2013. Not the shorter 2014 *American Scientist* article, whose text and pages differ. | 1–17 |
| Gelman & Stern 2006 | Journal version, *The American Statistician* 60(4) | 328–331 |
| Gigerenzer 2018 | Journal version, *Advances in Methods and Practices in Psychological Science* 1(2). Read: pp. 202–214 (the null ritual, the misreadings, the General Discussion); pp. 198–201 (history) and the survey tables only skimmed. To return to: p. 213, step 3 (judging models by out-of-sample prediction), for curve fitting. | 198–218 |
| Gottschalk & Dunn 2005 | Journal version, *Analytical Biochemistry* 343(1), "The five-parameter logistic: A characterization and comparison with the four-parameter logistic", <https://doi.org/10.1016/j.ab.2005.04.035>. Read in full apart from the reference list. Triaged 2026-12-11: already CurveBook's reference for 5PL. | 54–65 |
| Greenland et al. 2016 | Journal version, *European Journal of Epidemiology* 31, open access. Read in full apart from the reference list. | 337–350 |
| Helsel 2006 | Journal version, *Chemosphere* 65(11), "Fabricating data: How substituting values for nondetects can ruin results, and what can be done about it", <https://doi.org/10.1016/j.chemosphere.2006.04.051>. Read in full apart from the reference list. Names commercial software, which CurveBook's documents do not. Triaged 2026-12-11. | 2434–2439 |
| Hesterberg 2015 | Journal version, *The American Statistician* 69(4), open access, "What Teachers Should Know About the Bootstrap: Resampling in the Undergraduate Statistics Curriculum", <https://doi.org/10.1080/00031305.2015.1089789>. Read in full apart from the reference list; online supplement unread. Triaged 2026-12-11 (Verdict 3: revises `R26.13` and `SPD10` / Wave 4). | 371–386 |
| Ho et al. 2019 | Correspondence, *Nature Methods* 16, "Moving beyond *P* values: data analysis with estimation graphics", <https://doi.org/10.1038/s41592-019-0470-3>. Read in full; the supplementary notes were not read. Triaged 2026-12-10: CurveBook already draws the estimation plots it describes (Gardner–Altman and shared-control, paired, and multi-group layouts with bootstrap intervals). Its claim that bootstrapping makes the method robust (p. 566) is not qualified for very small groups. To return to: p. 565, Fig. 1 (from bar chart to estimation plot; difference axis aligned with the test group's mean). | 565–566 |
| Hoenig & Heisey 2001 | Journal version, *The American Statistician* 55(1). Read in full apart from the reference list. | 19–24 |
| Holland-Letz & Kopp-Schneider 2026 | Journal version, *Archives of Toxicology* 100, “Simple, robust and near optimal designs for the estimation of log-logistic dose response functions”, <https://doi.org/10.1007/s00204-026-04339-6>. Read including the appendix, tables, and robustness heatmaps, apart from the reference list. Triaged 2026-12-11 (Verdict 3: dose-grid assessment parked as a planning idea). | 2451–2465 |
| Jiang & Kopp-Schneider 2015 | Journal version, *Archives of Toxicology* 89(11), “Statistical strategies for averaging EC50 from multiple dose–response experiments”, <https://doi.org/10.1007/s00204-014-1350-3>. Read including the worked example and Figs. 1–8, apart from the reference list. Triaged 2026-12-11 (Verdict 3: screening view and explicit pooling decisions in `R26.17`). | 2119–2127 |
| Kolb et al. 2022 | Journal version, *British Journal of Pharmacology* 179(14), "Community guidelines for GPCR ligand bias: IUPHAR review 32", <https://doi.org/10.1111/bph.15811>. Read in full apart from the reference list. Names commercial software, which CurveBook's documents do not. Triaged 2026-12-11 (Verdict 3: domain pharmacology workflow recorded as `R26.18` in `docs/ROADMAP.md`; no change to `statistical-philosophy.md`). | 3651–3674 |
| Krzywinski & Altman 2013a | *Nature Methods* 10(9), "Importance of being uncertain" | 809–810 |
| Krzywinski & Altman 2013b | *Nature Methods* 10(10), "Error bars" | 921–922 |
| Krzywinski & Altman 2013c | *Nature Methods* 10(11), "Significance, *P* values and *t*-tests" | 1041–1042 |
| Krzywinski & Altman 2014a | *Nature Methods* 11(3), "Comparing samples—part I" | 215–216 |
| Krzywinski & Altman 2014b | *Nature Methods* 11(4), "Comparing samples—part II". To return to: p. 356 (inspecting unadjusted *P* values before correcting) for analyses with many tests. | 355–356 |
| Krzywinski & Altman 2014c | *Nature Methods* 11(5), "Nonparametric tests", with its corrigendum | 467–468 |
| Krzywinski & Altman 2014d | *Nature Methods* 11(7), "Analysis of variance and blocking". Read in full; the supplementary ANOVA tables and spreadsheet not read. The column it continues (11, 597–598, on designing comparative experiments) not read. To return to: p. 700, Fig. 2c (completely randomised, randomised complete block, and incomplete block designs) for the register of defaults, if CurveBook's guidance on choosing an analysis covers design. | 699–700 |
| Lakens 2013 | Journal version, *Frontiers in Psychology* 4, article 863, open access (CC BY), "Calculating and reporting effect sizes to facilitate cumulative science: a practical primer for *t*-tests and ANOVAs", <https://doi.org/10.3389/fpsyg.2013.00863>. Read in full including appendix, apart from the reference list; supplementary spreadsheet not read. Triaged 2026-12-10. | 1–12 |
| Lakens et al. 2018 | Journal version, *Advances in Methods and Practices in Psychological Science* 1(2), "Equivalence testing for psychological research: A tutorial", <https://doi.org/10.1177/2515245918770963>. Triaged 2026-12-10. | 259–269 |
| Lazic et al. 2018 | Journal version, *PLoS Biology* 16(4), e2005282, "What exactly is 'N' in cell culture and animal experiments?", <https://doi.org/10.1371/journal.pbio.2005282>. Triaged 2026-12-10. | 1–16 |
| Leatherbarrow 1990 | Journal version, *Trends in Biochemical Sciences* 15(12), "Using linear and non-linear regression to fit biochemical data", <https://doi.org/10.1016/0968-0004(90)90295-M>. Read in full. Names commercial software, which CurveBook's documents do not. Triaged 2026-12-13 (replaces textbook-summary linearising-transform clauses in `SP6.5`, `SPA22`). | 455–458 |
| Lew 2007 | Journal version, *British Journal of Pharmacology* 152(3), "Good statistical practice in pharmacology: Problem 2", <https://doi.org/10.1038/sj.bjp.0707372>. Read in full. Triaged 2026-12-10. | 299–303 |
| Lew & Angus 1995 | Journal version, *Trends in Pharmacological Sciences* 16(10), "Analysis of competitive agonist–antagonist interactions by nonlinear regression", <https://doi.org/10.1016/S0165-6147(00)89066-5>. Read in full. Triaged 2026-12-13 (replaces textbook-summary Schild clauses in `SP6.4`, `SP6.5`, `SPA22`). | 328–337 |
| López Puga et al. 2015a | *Nature Methods* 12(4), "Bayes' theorem", <https://doi.org/10.1038/nmeth.3335>. Read in full; the supplementary table not read. Triaged 2026-12-10: adds nothing new. It introduces Bayes' theorem through coin and diagnostic examples; its one practical point, that the probability of the data given a hypothesis is not the probability of the hypothesis given the data, is covered by SP7.1. | 277–278 |
| López Puga et al. 2015b | *Nature Methods* 12(5), "Bayesian statistics", <https://doi.org/10.1038/nmeth.3368>, with its corrigendum (likelihood curves in Fig. 2). Read in full. Triaged 2026-12-10: adds nothing new. It contrasts frequentist and Bayesian inference on a coin's bias: priors, posteriors, credible intervals, conjugate beta priors, and how the prior's influence fades with more data. Input for virtue V5 when complements to the *P* value are taken up: the prior shapes the result (Fig. 2, p. 378), which CurveBook's JZS Bayes factor already states and varies. Its wording is not a model for CurveBook's: it says a non-significant test "accepts" the null (p. 377), against SP7.2, and calls a ratio of posterior probabilities the Bayes factor (p. 378), which holds only when the prior odds are equal. | 377–378 |
| Lord et al. 2020 | Viewpoint, *Journal of Cell Biology* 219(6), e202001064, "SuperPlots: Communicating reproducibility and variability in cell biology", <https://doi.org/10.1083/jcb.202001064>. Read in full apart from the reference list; the supplement's software tutorials (Figs. S2–S5) were skimmed, and Table S1 (online only) was not read. Triaged 2026-12-10: CurveBook's nested tables and nested tests already use the experiments as *n*, but its nested-table graphs are not SuperPlots and fall back to technical replicates for a single unit (see Ideas reported). To return to: p. 3, Fig. 1, and p. S1, Fig. S1 (SuperPlot designs; colour by experiment; linking an experiment's means across conditions). | 1–5, S1–S5 |
| Matthews et al. 1990 | Journal version, *BMJ* 300(6719), "Analysis of serial measurements in medical research", <https://doi.org/10.1136/bmj.300.6719.230>. Read in full including Appendices I–II, apart from the reference list. Triaged 2026-12-11. | 230–235 |
| Mayo & Spanos 2006 | Journal version, *British Journal for the Philosophy of Science* 57, "Severe testing as a basic concept in a Neyman–Pearson philosophy of induction", <https://doi.org/10.1093/bjps/axl003>. Triaged 2026-12-10: adds nothing new; its practical points are covered by SP7.2, SP7.1, and SP7.3. Severity curves are input for virtue V5 when complements to the *P* value are taken up. | 323–357 |
| McNeish & Stapleton 2016 | Journal version, *Multivariate Behavioral Research* 51(4), open access (CC BY-NC-ND), "Modeling clustered data with very few clusters", <https://doi.org/10.1080/00273171.2016.1167008>. Read: introduction, methods overview, simulation design, results text, and discussion; results tables skimmed; motivating-data analysis and Appendices A–B not read. Names commercial software, which CurveBook's documents do not. Triaged 2026-12-11: CurveBook's nested tests already use REML with Kenward–Roger df by default. | 495–512 |
| Meeker & Escobar 1995 | Journal version, *The American Statistician* 49(1), "Teaching About Approximate Confidence Regions Based on Maximum Likelihood Estimation", <https://doi.org/10.1080/00031305.1995.10476112>. Read in full including Appendix. Names commercial software, which CurveBook's documents do not. Triaged 2026-12-13 (replaces textbook-summary profile-likelihood CI clause in `SP6.8`). | 48–53 |
| Mendeş & Akkartal 2010 | Journal version, *Kafkas Üniversitesi Veteriner Fakültesi Dergisi* 16(5), "Comparison of ANOVA F and WELCH Tests with Their Respective Permutation Versions in Terms of Type I Error Rates and Test Power", <https://doi.org/10.9775/kvfd.2009.1507>. Read in full apart from the reference list. Triaged 2026-12-11 (resolves decision 11: small-*n* skewed Welch ANOVA calibration). | 711–716 |
| Motulsky & Brown 2006 | Journal version, *BMC Bioinformatics* 7, article 123, open access (CC BY 2.0), "Detecting outliers when fitting data with nonlinear regression – a new method based on robust nonlinear regression and the false discovery rate", <https://doi.org/10.1186/1471-2105-7-123>. Read in full apart from the reference list. Triaged 2026-12-11: already CurveBook's reference for `RobustCauchy` and ROUT. | 1–20 |
| Percie du Sert et al. 2020 | Perspective, *PLoS Biology* 18(7), e3000410, "The ARRIVE guidelines 2.0: Updated guidelines for reporting animal research", <https://doi.org/10.1371/journal.pbio.3000410>, open access (CC0). Read in full apart from the reference list; the Explanation and Elaboration document and the supplements were not read. Triaged 2026-12-10. Mapped against CurveBook's methods report: it fills items 1a, 2a, 3c, 7a, 10a, and 10b; partly fills 3b (excluded-cell counts and how many have a note, for the whole analysis) and 7b (the assumption checklist, not what was done when an assumption failed); could fill 2b and 4a from a linked power analysis and the randomisation record on an Info sheet; items 1b (apart from nested tables), 3a, 4b, 5, 6, 8, 9, and 11–21 are outside its view. | 1–12 |
| Piepho 2018 | Journal version, *Agronomy Journal* 110(2), forum article. Read in full apart from the reference list. To return to: p. 434 (no pairwise comparisons for a quantitative factor such as a dose, which calls for a regression; in a factorial design with an interaction, compare one factor's levels within each level of the other) for the register of defaults; p. 434 (letter displays stop helping beyond about ten groups) for `figure-design.md`. | 431–434 |
| Pocock et al. 2002 | Journal version, *The Lancet* 359(9318), "Survival plots of time-to-event outcomes in clinical trials: good practice and pitfalls", <https://doi.org/10.1016/S0140-6736(02)08594-X>. Read in full apart from the reference list. Triaged 2026-12-11. | 1686–1689 |
| Rafi & Greenland 2020 | Journal version, *BMC Medical Research Methodology* 20, article 244, open access (CC BY 4.0), "Semantic and cognitive tools to aid statistical science: replace confidence and significance by compatibility and surprise", <https://doi.org/10.1186/s12874-020-01105-9>. Read in full apart from the reference list; supplements not read. Triaged 2026-12-10: CurveBook already cites it in `interpreting-results.md` and shows S-values on *P*-value hover. | 1–13 |
| Ritz et al. 2015 | Journal version, *PLoS ONE* 10(12), e0146021, open access (CC BY), "Dose-Response Analysis Using R", <https://doi.org/10.1371/journal.pone.0146021>. Read in full apart from the reference list; S1 File not read. Triaged 2026-12-10. | 1–13 |
| Rochon et al. 2012 | Journal version, *BMC Medical Research Methodology* 12, article 81, open access (CC BY 2.0) | 1–11 |
| Rothman 1990 | Journal version, *Epidemiology* 1(1), JSTOR copy. Read in full. | 43–46 |
| Rouder et al. 2009 | Journal version, *Psychonomic Bulletin & Review* 16(2), "Bayesian *t* tests for accepting and rejecting the null hypothesis", <https://doi.org/10.3758/PBR.16.2.225>. Read in full apart from the reference list. Triaged 2026-12-10: already CurveBook's reference for its JZS Bayes factor (one-sample, paired, and pooled two-sample *t* tests), its methods-report sentence, and its oracle cases, which reproduce the paper's B01 = 1.56 example (t = 2.03, N = 80, r = 1). Its view that confidence intervals are for reporting, not inference (p. 227), differs from SP1; it is a reference for virtue V5 when that is taken up. To return to: pp. 226–227, Fig. 1 (a *P* value of .02 can favour the null against typical effects); p. 232, Table 1 (critical *t* values for given Bayes factors); p. 233, Fig. 5 (small true effects at large *n*). | 225–237 |
| Royston & Parmar 2013 | Journal version, *BMC Medical Research Methodology* 13, article 152, open access (CC BY 2.0), "Restricted mean survival time: an alternative to the hazard ratio for the design and analysis of randomized trials with a time-to-event outcome", <https://doi.org/10.1186/1471-2288-13-152>. Read in full apart from the reference list. Names commercial software, which CurveBook's documents do not. Triaged 2026-12-11. | 1–15 |
| Sebaugh 2011 | Journal version, *Pharmaceutical Statistics* 10(2), "Guidelines for accurate EC50/IC50 estimation", <https://doi.org/10.1002/pst.426>. Read in full apart from the reference list. Triaged 2026-12-10: already CurveBook's reference for `absolute_ic50_4pl`. | 128–134 |
| Spiess & Neumeyer 2010 | Journal version, *BMC Pharmacology* 10, article 6, open access (CC BY 2.0), "An evaluation of *R*² as an inadequate measure for nonlinear models in pharmacological and biochemical research: a Monte Carlo approach", <https://doi.org/10.1186/1471-2210-10-6>. Read in full apart from the reference list; additional files unread. Names commercial software, which CurveBook's documents do not. Triaged 2026-12-13 (replaces textbook-summary *R*² clauses in `SP6.6`, `SPA23`). | 1–11 |
| Steegen et al. 2016 | Journal version, *Perspectives on Psychological Science* 11(5). Read in full apart from the reference list. To return to: pp. 706–708, Figures 1 and 2 (stability displays), for `figure-design.md`. | 702–712 |
| Tukey 1980 | Journal version, *The American Statistician* 34(1), "We need both exploratory and confirmatory", <https://doi.org/10.1080/00031305.1980.10482706>. Triaged 2026-12-10: adds nothing new; its points reach the Statistical Philosophy through Gelman & Loken and Gigerenzer, who cite it. Possible input for decision 6 (multiplicity, p. 24). | 23–25 |
| VanderWeele & Ding 2017 | **Online-first version**, *Annals of Internal Medicine*, published 11 July 2017, "Sensitivity analysis in observational research: introducing the E-value", <https://doi.org/10.7326/M16-2607>, paginated 1–7; the version of record's pages differ. Read in full apart from the reference list. Triaged 2026-12-10: adds nothing new (sensitivity to unmeasured confounding in observational studies). To return to: Table 1, p. 4, if relative risks gain a sensitivity analysis; pp. 5–6 for decision 4. Unrelated to Vovk & Wang's e-values. | 1–7 |
| Vaux 2012 | Comment, *Nature* 492, "Know when your numbers are significant", <https://doi.org/10.1038/492180a>. Read in full. Triaged 2026-12-10, revisited the same day: its main points are covered by SP8.3 and decision 8 through Cumming et al. (2007), and it adds practices SPA6–SPA8. Its glossary's definition of a confidence interval (p. 181) is not a model for CurveBook's wording. | 180–181 |
| Venzon & Moolgavkar 1988 | Journal version, *Journal of the Royal Statistical Society: Series C (Applied Statistics)* 37(1), "A Method for Computing Profile-Likelihood-Based Confidence Intervals", <https://doi.org/10.2307/2347496>. Read in full including Appendix. Triaged 2026-12-13 (supports profile-likelihood CI definition in `SP6.8`). | 87–94 |
| Vovk & Wang 2021 | Journal version, *Annals of Statistics* 49(3), "E-values: calibration, combination and applications", <https://doi.org/10.1214/20-AOS2020>. Read: §1–2, the opening of §5, and §8. Triaged 2026-12-10: adds nothing new (e-values as bets against the null). To return to: p. 1738 for virtue V5: the Bayes factor bound in Wasserstein et al. (2019) is an upper bound, not a valid e-value, and would be labelled as one. Unrelated to VanderWeele & Ding's E-value. | 1736–1754 |
| Wasserstein et al. 2019 | Editorial, *The American Statistician* 73(sup1), open access (CC BY-NC-ND) | 1–19 |
| Weissgerber et al. 2015 | Journal version, *PLoS Biology* 13(4), e1002128, perspective, open access (CC BY), paginated 1–10. Read in full apart from the reference list; the supplements (review methods and tables, templates) not read. To return to: Figs. 1–3, pp. 2–4 (one bar graph, many data sets; paired data drawn as lines) for `figure-design.md`; Box 1, pp. 5–6 (show medians when a rank test is used) for the register of defaults. | 1–10 |
| Zimmerman 2004 | Journal version, *British Journal of Mathematical and Statistical Psychology* 57(1), "A note on preliminary tests of equality of variances", <https://doi.org/10.1348/000711004849222>. Read in full apart from the reference list. Names commercial software, which CurveBook's documents do not. Triaged 2026-12-11 (resolves decision 11 and replaces the unread secondary citation under Rochon et al., 2012). | 173–181 |

---

## Aguinis, Gottfredson & Joo (2013)

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| SP5.4 | p. 3 | Choices about defining, identifying, and handling outliers change substantive conclusions, including the presence, direction, and size of an effect. | stated |
| SP5.4 | p. 3 | A cited re-analysis: of 17 significant correlations in a study of 17 CEOs, only 1 stayed significant when each CEO was dropped in turn. | figure |
| Decision 3 | pp. 5–11, Tables 1–3 | The review found 14 outlier definitions, 39 identification techniques, and 20 handling techniques, with inconsistent advice across sources. | figure |
| SP5.3 | p. 5 | Published studies are often vague about which outliers they removed, how they found them, and why. | stated |
| SP5.5 | p. 5; pp. 11–12 | Studies often define outliers one way and detect them with a technique that finds another kind; the identification technique should match the definition. | stated |
| SP5.3 | pp. 11–12 | First overarching principle: describe every outlier choice in detail, with its rationale. | stated |
| SP5.5, decision 3 | pp. 12–13, Figure 1 | Three kinds, handled in order: error outliers, interesting outliers, influential outliers. | stated |
| SP5.5 | pp. 13–15 | Identification yields candidates; the cause must then be checked (for example against the original records) before a point is called an error. | stated |
| SP5.3, SPA13, decision 3 | p. 15 | A confirmed error is corrected or removed, and the reason is explained; deleting outlying points before establishing that they are errors is incorrect. | stated |
| SP5.5 | p. 15; pp. 18–19 | Accurate but unusual (interesting) outliers should be studied rather than treated as harmful by default. | stated |
| SP5.4 | p. 22; p. 24; p. 27 | For influential outliers, report results with and without the chosen handling technique (deletion, robust methods, or respecification), and explain any difference. | stated |
| SP5.5 | Table 2, pp. 7–9 | Different techniques detect different things: single-variable extremes, distance from the centroid or the fit, or influence on estimates (Cook's *D*, DFFITS, DFBETAS). | stated |
| SP5.4, `SPD4` | — | Applying "with and without" to CurveBook's automatic outlier removal in curve fitting. | ours (the paper covers regression, SEM, and multilevel models) |

## Altman & Royston (2006), dichotomising continuous variables

Statistics Notes column in *BMJ* summarizing the statistical costs of splitting continuous predictors into two groups ("high" vs. "low").

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| SP3.4, SPA26 | p. 1080, left col. | Dichotomising a continuous variable discards information and reduces power (for a bivariate normal split at the median, comparable to discarding roughly a third of the data—a model-dependent illustration citing Cohen 1983 and MacCallum et al. 2002), can increase false-positive risk, underestimates within-group variation, treats values near opposite sides of the cutpoint as very different, and conceals nonlinearity. | stated; figure |
| SPA26 | p. 1080, left col. | Using the sample median produces different cutpoints in every study, preventing direct comparison and hampering meta-analysis. | stated |
| SP3.2, SPA26 | p. 1080, right col. | Choosing an "optimal" (minimum-*P*) cutpoint runs a high risk of a spuriously significant result, overestimates the group difference (perhaps considerably), and produces too-narrow confidence intervals; this strategy should never be used. | stated |
| SP3.4, SPA26 | p. 1080, right col. | Dichotomising a confounding variable in regression leaves substantial residual confounding; keeping predictors continuous (e.g. regression or a nonlinear/log model) is preferable (in primary biliary cirrhosis, continuous bilirubin explained 31 % more variability than median-split bilirubin). | stated; figure |
| SPA26 | — | CurveBook guides users toward modelling continuous predictors on their measured scale (`SP3.4`), never offers a minimum-*P* cutpoint finder (`SP3.2`), records any user-chosen substantive threshold and its rationale (`SP5.1`), and allows outcome-searched cutoffs brought from outside to be tagged Exploratory (`SP8.5`). | ours |

## Baguley (2009), simple and standardized effect sizes

Argues that simple effect sizes in the data's units are more robust and meaningful than standardized ones, and gives seven reporting guidelines (p. 615).

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| SP1.3 | pp. 604–605 | A standardized effect size divides a simple effect by a standard deviation, so anything that changes the SD (reliability, range restriction, design) changes it, even when the effect in the data's units is unchanged. | stated |
| SP1.3, SPA17 | p. 608, Table 1 | The same data give partial η² = .071 analysed as repeated measures and .037 as independent groups, purely because of how the partial statistic is computed. | stated |
| SP1.3, SPA17 | p. 609 | *d* computed from a paired *t* test is typically much higher than for the equivalent independent design. | stated |
| SP1.3 | pp. 610–611 | A simple effect size does not depend on the variance, is usually more meaningful in the field's own units, and is easier to compute correctly. | stated |
| SP1.3, SPA17 | p. 613 | Interpreting effect sizes through "canned" labels such as small, medium, and large is misleading and should be avoided; statements about relative size in context are better. | stated |
| SP1.1 | p. 614 | A point estimate of an effect size says nothing about its uncertainty: a correlation of .064 (29 df) is not "no relationship" when its interval runs from −.30 to .41. | stated |
| SP1.3 (check) | — | Two-group results lead with the mean difference and its interval, and add Cohen's *d* (unpaired, with an interval) or Cohen's *d*<sub>z</sub> and Hedges' *g*<sub>z</sub> (paired); generalized η² is available for ANOVA; no small, medium, or large labels were found. | ours |
| SP1.1, SPD7 (check) | — | Paired results show Cohen's *d*<sub>z</sub> without an interval, and the one-way ANOVA table shows ω² and Cohen's *f* without intervals. | ours |

## Bender & Lange (2001)

Written for clinical trials: a confirmatory study is one with a pre-specified key hypothesis for a final decision. The paper does not discuss false-discovery-rate methods. It treats the arguments against adjusting (Rothman, 1990, among them) as fundamental errors (p. 343). It names commercial software, which CurveBook's documents do not.

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| Decision 6 | p. 344, §3 | Adjusting is unnecessary if only the per-comparison error rate is to be controlled, and required if the family-wise rate is; which rate to control has no unique answer, and reasonable people differ. | stated |
| Decision 6 | p. 344, §3 | Family-wise control is needed when a well-defined family of tests supports one conclusion, and is strictly required in confirmatory studies. | stated |
| Decision 6 | p. 344, §3 | In exploratory studies they prefer no adjustment, with "significant" results clearly labelled as exploratory and tested again in confirmatory studies. | stated |
| Decision 6, decision 10 | — | If users can mark analyses as pre-specified, the multiplicity default could follow from that mark. | ours |
| SP8.4 | p. 344, §3 | Which tests form a family must be defined first: for example, comparisons with a control as one family and comparisons among the treatments as another, each adjusted separately. | stated |
| SP8.6 | p. 344, §3 | Whatever the decision, state why and how the analyses were done, and which error rate is controlled. | stated |
| §2.1 | p. 344, §3; p. 347, §6 | Data-driven analyses give exploratory results whether or not they are corrected; multiple test procedures cannot protect against the bias of data fishing. | stated |

## Benjamini et al. (2021), ASA president's task force statement

A two-page statement by a task force the ASA president appointed in 2019, written because the Wasserstein et al. (2019) editorial might be taken as ASA policy. It sets out principles, not evidence, and like the editorial it is one position, not a consensus.

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| §2.1 status | p. 1084 | The 2019 editorial is not official ASA policy; *P* values and significance tests, properly applied and interpreted, are important tools that should not be abandoned. | stated |
| SP8.3 | p. 1084 | Reports should describe the sources of variation their summaries address and, where possible, name those they do not. | stated |
| SP8.3 | — | Applied to CurveBook: whether the replicates behind an uncertainty capture the variation the question is about (for example technical against biological replicates) is something the data cannot show. | ours |
| SP4.1 | p. 1085 | Where a threshold is needed for a decision, it should be defined explicitly from the study's goals and the consequences of wrong decisions; conventions vary by discipline and purpose. | stated |
| SP4.1 | — | A default significance level is a default like any other and needs a stated reason. | ours |
| SPA14 | p. 1085 | Selective reporting, even highlighting a few persuasive results among those reported, distorts the evidence; adjusting for multiplicity can help in some settings. | stated |

## Burnham & Anderson (2004), multimodel inference with AIC and BIC

Exposition of Kullback–Leibler information-theoretic model selection, $\text{AIC}_c$, Akaike weights, evidence ratios, and comparison against BIC.

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| SP6.6 | p. 266; p. 298 | Information-theoretic model selection quantifies strength of evidence across candidate models rather than null-hypothesis testing ("significant" / "nonsignificant"). | stated |
| SP6.6 | pp. 268–270; p. 299 | For least squares with normal errors, $\text{AIC} = n \log(\hat{\sigma}^2) + 2K$ with $K$ including $\sigma^2$; use the small-sample correction $\text{AIC}_c = \text{AIC} + 2K(K+1)/(n - K - 1)$ whenever $n/K \le 40$ (and generally in practice). | stated |
| SP6.6 | pp. 270–272 | Raw AIC values contain arbitrary constants and are uninterpretable on their own; rescale to $\Delta_i = \text{AIC}_i - \text{AIC}_{\min}$ (which cancels the unknown truth constant $C = E_f[\log f(x)]$), and report Akaike weights $w_i = \exp(-\Delta_i/2)/\sum_r \exp(-\Delta_r/2)$ and evidence ratios $w_i/w_j$. | stated |
| SP6.6, SPA23 | p. 267; p. 271 | Because $\Delta_i$ relies on the data-dependent constant $C$ cancelling across models, AICc comparisons require identical data, response scale, and weights. | ours |
| SP6.6 (check) | — | `crates/fit/src/diagnostics.rs` and `crates/fit/src/solver/comparison.rs` implement exact $\text{AIC}_c$, $w_i$, and evidence ratios and withhold AICc under `RobustCauchy` and `PredictedY` IRLS; non-hypothesis-testing AICc wording landed in PR `#389`, and nonlinear fit summaries pair *R*² with residual SD (*s*<sub>*y·x*</sub>) and residual diagnostics. | ours |

## Christopoulos (1998), parameter distributions in ligand–receptor models

Monte Carlo simulation study (1,000 datasets per model) testing whether fitted parameters of four pharmacological models follow Gaussian or lognormal distributions. Names commercial software, which CurveBook's documents do not.

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| SP6.1 | p. 351; pp. 354–356, Fig. 5, Table 1 | Equilibrium dissociation constants (*K*<sub>G</sub>), allosteric cooperativity factors (α), operational efficacy (τ), and logistic Hill slopes (*n*<sub>H</sub>) are right-skewed on the linear scale and conform closely to normality after log transformation. | stated; figure |
| SP6.1 | p. 351; p. 355, Table 1; p. 357 | Not every curve parameter should be logged: receptor density (*B*<sub>max</sub>) and monoexponential dissociation rate constants (*k*<sub>off</sub>, and 1/*k*<sub>off</sub>) already conform to a Gaussian distribution on the linear scale. | stated; figure |
| SP6.1 | p. 357 | Asymptotic SEs from nonlinear regression and parametric tests at small *n* (4–6) are sensitive to non-Gaussian parameter distributions; for lognormal parameters, analyse on the log scale and report geometric means with back-transformed 95 % CIs. | stated |
| SP7.3 | p. 356 | Increasing the simulation size from 1,000 to 10,000 caused normality tests (KS) to flag trivial departures as significant on every parameter distribution, logged or unlogged. | stated |

## Cole (2015), "Too many digits"

The paper calls its rules recommendations, not requirements, and supports them with worked examples rather than evidence about how readers understand numbers. Two of its rules come from sources it cites: the mean-and-SD rule from Hopkins et al. (2011, a letter), and the rule of four for ratios from Cole's own *BMJ* paper (in press at the time).

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| SP1.6 | p. 608 | Numbers are often reported to more digits than their precision supports, which swamps the reader and obscures the message. | stated |
| SP1.6, `SPD1` | p. 608 | Rules that fix the number of decimal places fail across units and scales: two decimal places are six significant digits for birth weight in grams but three in kilograms. | stated |
| Decision 7 | p. 608 | Rules that fix significant digits alone also fail near 1: with three significant digits, 0.999 and 1.01 differ in precision by a factor of ten. | stated |
| SP1.6 | pp. 608–609 | Intermediate calculations keep full precision and rounding happens only when results are reported; rounding to two or three significant digits adds error that is small next to between-study variance, so meta-analysis does not need extra digits. | stated |
| Decision 7 | p. 609 | General principle: two or three significant digits for effect sizes, one or two for measures of variability. | stated |
| Decision 7 | Table 1, p. 609 | A mean gets enough decimal places for its SD to show two significant digits, or its SE one; a mean difference or regression coefficient, enough for its SE to show one or two. | stated |
| Decision 7 | Table 1, p. 609 | A confidence interval follows the rule for its estimate, perhaps with one significant digit fewer. | stated |
| Decision 7 | — | An estimate's digits follow its SE rather than the SD, because `SP1.2` treats the SD as describing the data, not the estimate's precision. | ours (the paper offers both forms without choosing) |
| SP1.5 | Table 1, p. 609 | *P* values are rounded up to one significant digit, within limits such as > 0.9 and < 0.001; the lower limit may be smaller, but a *P* value is never shown as 0.000. | stated |
| SP1.5, decision 7 | — | Rounding up to one significant digit turns 0.046 into 0.05, which reads as sitting exactly at the conventional level; values just under 0.05 need a decision. | ours |
| Decision 7 | p. 608 | Table columns need not share a fixed number of decimal places, and measures of variability need not be as precise as the estimate. | stated |

## Cumberland, Fong, Yu, Defawe, Frahm & De Rosa (2015), 4PL vs. 5PL calibration

Compares 4PL and 5PL standard curves by curve fit accuracy (area between curves) and back-calculated unknown concentration MSE, showing a bias–variance trade-off on flat curve regions. Names commercial software, which CurveBook's documents do not.

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `docs/reference/fitting.md` | p. 975, Eq. 8 | Bivariate delta-method variance of an inverted log concentration decomposes into unknown-response variability (scaled by the squared inverse slope $(\partial \hat{t}/\partial y)^2$) plus curve-parameter uncertainty. | stated |
| `docs/reference/fitting.md` | p. 977, Fig. 2; pp. 979–980, Fig. 4 | Even when 5PL tracks an asymmetric true curve more closely than 4PL, a steeper 4PL local slope on a flat region can yield lower concentration MSE due to smaller inverse-slope variance. | stated; figure |
| `docs/reference/fitting.md` | p. 981, Fig. 5 | Across 26 runs of a 10-point TNF-β multiplex bead assay (leave-one-standard-out validation), 4PL and 5PL concentration errors were close, with 5PL slightly better overall. | figure; stated |
| `docs/reference/fitting.md` (check) | — | CurveBook already uses the two-term delta-method inverse SE (`σ / |df/dX|`) and leaves out-of-asymptote rows empty rather than substituting fixed values as in the paper's Eq. 7; the reference guide now explains flat-region intervals and 4PL/5PL sensitivity checks. | ours |

## Cumming, Fidler & Vaux (2007), "Error bars in experimental biology"

Written for cell biologists, with eight rules for drawing and reading error bars. Its definition of a confidence interval ("a range you can be 95 % confident contains the true mean", Table I) is looser than `SP7.1` allows and is not a model for CurveBook's wording.

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| SP8.3, SPA6 | pp. 8–9, Fig. 3 | *n* is the number of independent samples or independently repeated experiments, not of replicates: triplicate wells from one stock culture, repeated in four independent experiments, give *n* = 4, not 3 or 12; error bars on replicates show pipetting precision, not whether the effect reproduces. | stated |
| SPA7 | p. 8, Fig. 3; p. 9, rule 3 | A "representative" experiment has *n* = 1: it should be shown without error bars or *P* values, and the means and errors of all the independent experiments given instead. | stated |
| SP8.3 | — | CurveBook cannot tell replicates from independent samples in a data table, so this is an assumption the data cannot check. | ours |
| SP1.4, SPA10 | pp. 9–11, Figs. 5–6 | What an overlap of error bars implies about *P* depends on the kind of bar and on *n*: for independent means with *n* ≥ 10, 95 % CI bars overlapping by half an arm give *P* ≈ 0.05, but at *n* = 3 the rules differ. | stated; figure |
| SP3.1 | p. 11, Fig. 7 | For repeated measurements of the same group, error bars on each mean say nothing about differences within the group; those need the paired differences and their own interval. | stated |
| Decision 8, SPA9 | p. 10, rule 4 | Experimental biologists usually compare groups, so inferential bars (SE or CI) usually suit better than SD; with very small *n* (for example 3), plot the individual points instead. | stated |
| Decision 8 | p. 10, rule 5 | A 95 % CI means the same at every *n*; SE bars must be doubled at *n* ≥ 10 and multiplied by about 4 at *n* = 3 to approximate it. | stated |

## Curran-Everett (2013), ratios and normalized data

A tutorial in physiology on why dividing a response *Y* by a reference variable *X* fails as a general adjustment, and how ANCOVA and Model II regression replace it.

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| SPA19 | p. 214, Table 1 | In 2009, 80 % (327 of 409) of original articles in *Journal of Applied Physiology* reported a ratio or normalized response. | figure |
| SPA19 | p. 213; p. 214, Figs. 1–2 | A ratio *Y*/*X* controls for *X* only when the relationship between *Y* and *X* is a straight line through the origin; if *Y* and *X* are unrelated, computing *Y*/*X* creates a spurious relationship with *X* (mathematical coupling). | stated |
| SPA19 | p. 214 | Transforming a ratio merely rescales it and does not fix its mathematical flaws. | stated |
| SPA19, SP3.4 | pp. 216–218, Figs. 4–6 | When group relationships have a non-zero intercept, comparing *Y*/*X* ratios can claim a difference in rate per unit *X* when the true slopes are identical and only the elevations differ, or distort the magnitude when slopes differ. | figure; stated |
| SP3.4 | pp. 217–218, Fig. 8, Table 4, Eq. 4 | Regression (ANCOVA or Model II regression) models *Y* as a function of *X* directly; even under measurement error in *X* that attenuates OLS slopes, ANCOVA estimates the group difference in slopes nearly as accurately as Model II regression. | stated; figure |
| SP2.1 | p. 218, Practical Considerations & note 8 | Before using any ratio, plot *Y* against *X* to check whether the relationship is a straight line through the origin. | stated |
| SPA19, SP3.4 (check) | — | CurveBook already implements one-way ANCOVA (`AnalysisKind::Ancova`, `crates/stats/src/anova/ancova.rs`) with homogeneity-of-slopes test, adjusted marginal means, and residual diagnostics, but has no guidance steering ratio-normalized data to it. | ours |

## Delacre, Lakens & Leys (2017)

A published correction (<https://doi.org/10.5334/irsp.661>) has not been read; check it before relying on specific figures. The paper is not consistent about scope: p. 93 recommends Welch's test by default when sample sizes are unequal, while the abstract and conclusion (p. 99) say always. Its examples are from psychology. It names software that defaults to Welch's test; CurveBook's documents say only that other software does.

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| Decision 1 | p. 92 | With equal group sizes (*n* ≥ 5), Student's *t* test is robust to unequal variances, except for very skewed, heavy-tailed distributions; with unequal sizes and unequal variances, it can be severely biased. | stated |
| Decision 1 | pp. 95–96 | When the larger variance goes with the larger group, Student's test is conservative; when it goes with the smaller group, its Type I error is inflated. | stated |
| Decision 1 | pp. 97–98, Fig. 2 | Under the null with groups of 40 and 60 and an SD ratio of 2, Student's test rejects at 0.028 or 0.083 depending on which group has the larger variance; Welch's stays at the nominal 0.05. Across their wider simulations, Student's error rate ranged from 0.02 to 0.11 (note 3). | figure |
| Decision 1 | p. 97 | Welch's test loses little power when variances are equal: with balanced groups, at most about 5 % even with extreme SD ratios and 10 per group. | figure |
| Decision 1 | pp. 94–95 | Equal variances seldom hold: groups are often pre-existing (measured, not assigned), and treatments that act differently on different individuals increase the spread in the treated group. | stated |
| Decision 1, SP5 | p. 96 | Unequal group sizes also arise in balanced designs when values are removed as outliers or are missing. | stated |
| Decision 1 | — | CurveBook's own exclusion tools can therefore turn a balanced design into the unbalanced case where Student's test goes wrong. | ours |
| SP3.4, SPA12 | p. 93 | Choosing Student's or Welch's test from a variance test of the same data makes the *t* test's error rates depend on the variance test's power. | stated |
| SP3.4 | pp. 93–94, Fig. 1 | Levene's test has little power at realistic sizes: about 120 subjects for 80 % power at an SD ratio of 1.5, and power of only 0.16 at 160 subjects for a ratio of 1.1, which already calls for Welch's test. | figure |
| SP3.4 | p. 93 | The *F* ratio test (and Bartlett's) are valid only under normality and break down with slight departures from it; they are not recommended as variance checks. | stated (cites Rakotomalala, 2008) |
| SP8.3, SPA3 | p. 93; note 6, p. 99 | Rank tests assume the two distributions are the same, so unequal variances alone can lead them to reject; the Mann–Whitney test is not a remedy for unequal variances. | stated (cites Zimmerman, 2000, and others; not read) |
| SP4.1 | p. 99 | Convention is a weak reason for keeping Student's test as the default. | stated |

## Delacre, Leys, Mora & Lakens (2019)

The one-way ANOVA companion to Delacre et al. (2017), by an overlapping group of authors, with simulations of two to five groups of roughly 20 to 100 each (three groups in the paper, the rest online). Its examples are from psychology, and its claims on robustness rest partly on reviews it cites (Harwell et al., 1992; Glass et al., 1972), not read. It names software, which CurveBook's documents do not.

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| Decision 1 | pp. 2–3 | Normality and equal variances are rarely met: treatments change a distribution's shape and spread, pre-existing groups differ in spread, and bounded measures are skewed. | stated |
| Decision 1 | p. 3; p. 5 | With more than two groups, the classical *F* test is too liberal under unequal variances even when group sizes are equal; with unequal sizes it is too conservative or too liberal depending on whether the larger group has the larger or the smaller variance. Larger samples do not fix this. | stated (secondary for the reviews cited) |
| Decision 1 | pp. 6–7, Figs. 2–6; p. 9 | In the simulations, Welch's *W* kept the Type I error rate near the nominal level under unequal variances, and lost little or no power when variances were equal; they recommend *W* instead of *F* by default. | stated; figure |
| Decision 1 | p. 10 | With skewed data and small groups (fewer than about 50 per group for up to four groups), *W* does not control the Type I error rate either; they then recommend trimmed-means or nonparametric tests unless the distributions are believed to be close to symmetric with light tails. | stated |
| Decision 4 | p. 10 | Where a distribution's shape seems to differ between groups, comparing *W* with a nonparametric test helps to understand the data. | stated |
| Decision 1 | — | For CurveBook's typical group sizes (often well under 50), Welch's ANOVA is not a complete answer: the paper's own limit leaves skewed small samples to other tests. | ours |
| Decision 1 | — | CurveBook's heteroscedastic option reports Brown–Forsythe's *F*\* and Welch's *W* together (`OneWayMethod::BrownForsytheAndWelch`), although the paper advises against *F*\*; showing two tests of one hypothesis also lets a user report the one that reached significance. | ours |

## Dowd & Riggs (1965), linear transformations of Michaelis–Menten kinetics

Monte Carlo simulation (500 experiments per error model, 5 substrate concentrations calibrated to 28 *JBC* papers) comparing unweighted and weighted linear transformations of the Michaelis–Menten hyperbola.

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| SP6.5, SPA22 | p. 863; pp. 865–867, Figs. 2–4, Tables II–III | Unweighted double-reciprocal (Lineweaver–Burk, $1/v$ vs. $1/C_S$) regression was by far the worst linear transformation under every error regime, producing extreme variance, skew, and nonsensical or negative $V_{\max}$ and $K_m$ estimates (40/500 $V_{\max}$ and 35/500 $K_m$ estimates $< 0$ or $> 100$ under large constant error). | stated; figure |
| SP6.5, SPA22 | p. 863 | Taking $1/v$ gives undue leverage to the smallest velocities (which carry the largest relative error), and plotting $v$ vs. $v/C_S$ (Eadie–Hofstee) puts error on both axes, violating ordinary least-squares assumptions. | stated |
| SP6.5, SPA22 | pp. 868–869, Fig. 5, Table IV | Paradox of closeness of fit: when the smallest velocity had a large error, Lineweaver–Burk gave the "best-fitting" straight line ($t = 6.88$) yet the worst parameter estimates ($K_m = -114$, $V_{\max} = -110$), masking poor data. | stated; figure |

## Ewald (2006), post hoc diagnostic cut points

Simulation study comparing data-driven ROC cut points (maximizing sensitivity + specificity, i.e. Youden's *J*) against a pre-specified cut point across sample sizes and prevalences, plus a 20-study review of a BNP diagnostic meta-analysis. Only 20 manual simulations were run per condition at one Gaussian separation (*d* = 2.0), so the numerical magnitudes are rough illustrations; the upward bias direction and dependence on the smaller group size are structural.

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| SP3.2, SPA26 | pp. 798, 800 | Choosing a diagnostic cut point post hoc to maximize sensitivity + specificity on the same dataset always biases apparent test accuracy upward relative to a pre-specified threshold; pre-specified cut points from prior work should be used when available, and early data-driven thresholds require validation. | stated |
| SP3.2, SPA26 | pp. 799–800, Tables 1–2 | Illustration (20 simulations per condition, Gaussian *d* = 2.0): optimism bias is governed by the smaller group size (cases or controls), with median bias of 3.5–4.0 percentage points (max 11–16 %) when the smaller group has 25–50 observations (including 25 + 225 at 10 % prevalence), falling to 1.0–1.5 % (none > 5 %) at 100 + 100 and 200 + 200. | figure |
| SPA26 | p. 800 | In a 20-study BNP diagnostic meta-analysis, 11 studies chose data-driven cut points (7 with < 50 cases) and cut points spanned an eightfold range (5.2–41 pmol/L). | figure |
| SP3.2, SPD12 (check) | — | CurveBook's ROC analysis (`crates/stats/src/roc.rs`) always reports `"Optimal cutoff (Youden J)"` and its in-sample sensitivity and specificity in `roc-summary`, with no pre-specified cutpoint input and no exploratory/optimism-bias note. | ours |

## Fay & Proschan (2010), Wilcoxon–Mann–Whitney or *t*-test?

Survey of two-sample decision rules showing how the same test statistic and *P* value support different interpretations under different null hypotheses and distributional assumptions (multiple-perspective decision rules, MPDRs).

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| SP8.3 | §1, p. 1; §3, p. 5; §4, p. 7 | A hypothesis test is a decision rule paired with a set of assumptions (a perspective) delineating the null and alternative hypotheses; the same *P* value supports different interpretations depending on which assumptions hold. | stated |
| SP8.3 | §5.1.1–5.1.2, pp. 8–12; Table 1, p. 36 | The exact Wilcoxon–Mann–Whitney test is valid under an equal-distributions null (*F* = *G*)—including stochastic ordering (Perspective 2), the Mann–Whitney functional under equal nulls (Perspective 3), and location shift / median difference (Perspective 6)—but is **invalid** for the nonparametric Behrens–Fisher null $\phi(F, G) = \tfrac{1}{2}$ when the two distributions differ (Perspective 10), where Brunner–Munzel ($\delta_{NBF_a}$, $\delta_{NBF_p}$) is asymptotically valid. | stated |
| SP8.3 (check) | — | CurveBook's two-group reference (`docs/reference/analyses/column.md`) already documents Mann–Whitney alongside Brunner–Munzel for unequal-shape stochastic superiority; `SP8.3` states the general rule to report each test's null hypothesis and supporting assumptions. | ours |

## Games & Howell (1976), pairwise comparisons under unequal variances

Monte Carlo study of all-pairs multiple comparisons under unequal *n* and heterogeneous variances introducing the Behrens–Fisher / Welch-df studentized-range procedure (Games–Howell).

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| SP8.4, decision 12 | p. 113; p. 118, Table I | With unequal *n* (≥ 6) and heterogeneous variances, only the Behrens–Fisher / Welch-df procedure controls family-wise Type I error stably across conditions, though its control is approximate (mean FWER slightly above 0.05: 95 % CI 0.0545–0.0631). | stated; figure |
| SP8.4, decision 12 | p. 113; pp. 120–122, Table III | With tiny unequal groups (*n* = `3, 4, 8, 11`), FWER control becomes dubious when the smallest group (*n* = 3) has the largest variance (FWER 0.080–0.092 at nominal 0.05), though still markedly better than pooled-variance methods (0.124–0.166). | stated; figure |

## Gelman & Carlin (2014), "Beyond power calculations"

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| SP11.1 | pp. 642–643, Fig. 1 | A design analysis takes an effect size from outside the data and computes the power, the probability that a significant estimate has the wrong sign (Type S), and the expected factor by which it overstates the effect (exaggeration ratio). | stated |
| SP11.1 | p. 642; p. 649 | The analysis can be run after the data are in, and is most informative then for significant results, but only with an effect size from external information; one estimated from the same data adds nothing. | stated |
| SP11.1, SPA16 | p. 642 | Effect sizes from pilot data or earlier small studies tend to be overestimates, so planning with them leads to studies that are too small. | stated |
| SP7.5, SPA16 | pp. 643–644, Fig. 2 | Well below 50 % power, significant estimates are greatly exaggerated; below about 10 %, their sign is unreliable. At 80 % power the exaggeration is about 1.12. | figure |
| SP11.1 | Appendix, design calculation | For four independent observations per group, a true difference of 1 SD and two-sided α = 0.05, the shifted central *t* model (fixed scale √(1/4 + 1/4) SD, 6 df) gives 17.5 % power and 2.27× mean absolute exaggeration among significant estimates. Integrating the two tails in the normal limit instead gives 29.3 % and 1.83×. These are different sampling models. | ours |
| Virtue V5 | p. 648; p. 650, note 4 | Design calculations are one of the few places classical inference formally uses outside information; a Bayesian calculation would be more direct, but the benefit does not require Bayesian inference. | stated |

## Gelman & Hennig (2017)

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| §1.2 | §2.1, p. 969 | Software that offers a default analysis "one click away" suggests there is one correct method, and takes decisions out of the user's hands. | stated |
| §1.2, SP5.1 | §2.1, p. 969 | Even one-click methods depend on choices about data coding and exclusion, which can move *P* values and intervals a long way. | stated |
| §1.2 | §2.2, p. 971 | Statistics is sometimes called a science of defaults. | stated |
| §1.2, SP3.2, SP5.1 | §2.2, p. 971; §6.2(d), p. 993 | Choosing a method because it needs no tuning is itself a decision, and can be a poor one. | stated |
| §2.1 | §2.1, p. 970 | "Objective" and "subjective" are used in a mixed descriptive and normative way. | stated |
| §2.1, SP8 rationale | §2.1, p. 969; §6.1, p. 992 | The pressure to appear objective leads to unclear or even dishonest reporting of coding and analysis decisions. | stated |
| §2.1 | §3, p. 973; §3.4 and Table 1, pp. 977–978 | The two words are replaced by seven virtues, numbered V1–V7 with lettered sub-items. | stated |
| SP7 rationale | Table 1, p. 978 | V1(a) is clear and unambiguous definitions of concepts. | stated |
| §2.1 virtues table, right-hand column | Table 1, p. 978 | What each virtue asks of CurveBook. | ours |
| §2.1 | §3.4, p. 977 | Virtues can oppose each other; their example is consensus (V2) against multiple perspectives (V5). | stated |
| §2.1 tension, decision 1 | §3.4, p. 977 | The tension between familiar and recommended defaults. | ours (their example is a different pair of virtues) |
| §2.1 | §5 introduction, p. 985 | No one interpretation of probability is claimed correct; what is lacking is transparency about which is intended. | stated |
| §2.1, SP5.1, SPA1–SPA5 | §6.2, p. 993, items (a), (d), (e), (g), (h) | The list of common problems in published work. | stated |
| V7 in the virtues table | §3.3, p. 977 | Stability includes alternative analyses of the same data (transformations, outlier removal, other methods). | stated |

## Gelman & Stern (2006)

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| §2.1, SP1, SP7.2, SPA10 | §1, p. 328 | A change from significant to not significant is not itself significant. | stated |
| §2.1 | §2, pp. 328–329 | Example: 25 ± 10 against 10 ± 10; difference 15 ± 14; a third study at 2.5 ± 1.0. | figure |
| §2.1, SP1.4 | §2, p. 329 | Compare the estimates directly, not their significance levels. | stated |
| §2.1 | §4 and Figure 2, p. 330 | Shading estimates by significance misleads; estimates with standard errors show the pattern. | stated |
| §2.1 | §5, p. 331 | Intervals do not solve the problem if readers still check only whether each includes zero. | stated |
| §2.1 (letter displays and brackets), decision 5 | — | Significance-derived displays carry the same risk. | ours |

## Gelman & Loken (2013, preprint)

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| §2.1 | Abstract, p. 1; §1.1, p. 2 | Multiple comparisons can arise with a single analysis when its details depend on the data, without any fishing. | stated |
| §2.1, SPA1 | §1.2, p. 2 | The four procedures, numbered 1–4. Their claim is that researchers do the third while believing they do the first. | stated |
| §2.1 | §1.2, p. 2 | Accepting the *P* value means accepting reasoning about what would have been done with other data. | stated |
| §2.1 | §3.1, pp. 8–10 | Examples: exclusion and coding rules, combining categories, choice of comparison. Each data-dependent choice feels predetermined. | stated |
| §2.1, vision ("records choices neutrally") | §4.1, p. 11 | The problem implies no cheating, manipulation, or incompetence. | stated |
| §2.1 | §2.1, p. 4; §4.4, p. 15 | Refining hypotheses in light of the data is reasonable, even good practice. | stated |
| §2.1, SP8.6, SPA14 | §4.3, p. 14 | Analyse all relevant comparisons, not only those that reached significance. | stated |
| SP8.6, decision 18 | — | The paper concerns analysis. Allowing a figure to show a labelled subset of a fully reported family is CurveBook's own choice. | ours |
| §2.1, decision 10 | §4.3, pp. 13–14; §4.4, p. 15 | Pre-registration; following exploration with a pre-registered replication; separating exploratory from confirmatory analysis. | stated |
| §2.1, SP3.2, SP5.1, SPA12, SPA13, decisions 1 and 3 | — | Normality-gated test choice, and outlier removal followed by a test, are data-dependent choices of the same kind. | ours (the paper's examples are from social psychology) |

## Gelman, Hill & Yajima (2009, preprint)

Written for social science and education, where the authors hold that effects are rarely exactly zero. Their remedy, Bayesian multilevel models, is not a way CurveBook compares groups today. The paper names statistics packages, which CurveBook's documents do not.

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| Decision 6 | p. 2; §3.1, p. 7 | True effects are rarely exactly zero, so Type I errors are the wrong concern; the errors that matter are claiming the wrong sign (Type S) or a badly wrong size (Type M). | stated |
| Decision 6 | p. 2; §3.2, pp. 9–11, Figs. 1 and 4 | Standard corrections leave the estimates in place and widen the intervals; a multilevel model pulls the estimates toward each other, most strongly when the groups differ little. | stated |
| Decision 6 | §4.2, pp. 18–19 | Simulation of eight groups with small true differences: 7 % of standard comparisons were significant, 63 % of them with the correct sign; with the multilevel model, 0.5 % and 89 %. | figure |
| Decision 6 | §2.4, p. 6 | False-discovery-rate control suits fields with many truly zero effects, such as gene expression, and less so where effects are rarely exactly zero. | stated |
| Decision 6 | — | CurveBook has REML mixed models for repeated-measures and nested designs, but no partially pooled estimates for comparing groups were found; the search was not exhaustive. | ours |
| SP8.6 | §2.5, p. 6 | An informal alternative to correcting: note that among 20 tests at the 0.05 level, about one significant result is expected by chance. | stated |

## Gigerenzer (2018)

The paper's own terms ("null ritual", "replication delusion", "illusion of certainty", "Bayesian wishful thinking") are quoted here as its terms; they do not belong in CurveBook's wording (§1.2 of the Statistical Philosophy).

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| SP3.2 | p. 203 | In both theories the significance level is set before the experiment, not computed afterwards from the data. | stated |
| SP1.5 | p. 203 | Rounding a *P* value up to the next conventional level is supported by neither theory; exact values keep *P* values from being confused with significance levels. | stated |
| SP7.1 | p. 204 | A *P* value is the probability of a result at least as extreme if the null hypothesis, including every assumption of the model, is true; it says little else. | stated |
| SP7.1 | p. 204 | A *P* value of 0.05 does not mean a replication will succeed with probability 0.95; whether a replication succeeds depends on the test's power and on which hypothesis is true. | stated |
| SP7.1 | pp. 204–205 | In the surveys reviewed, 20 % of psychologists teaching statistics, 39 % of other academic psychologists, and 66 % of students read 1 − *P* as the probability of a successful replication. | figure |
| SP7.1, SP7.2, SPA15 | p. 206 | Reading significance as proof that an effect exists, or *P* as the probability that the null hypothesis is true (1 − *P* that the alternative is), are both mistaken. | stated |
| SP7 rationale | p. 212 | In every study reviewed, 56 %–80 % of statistics instructors and 74 %–97 % of other academic psychologists held at least one of these misreadings. | figure |
| Decision 5 | p. 213 | Step 1: results should not be reported as "significant" or "not significant"; *P* values, if reported, as exact values. | stated |
| Decision 10 | p. 213 | Step 2: separate developing hypotheses from testing them, and report no *P* values for work that develops hypotheses. | stated |
| Virtue V5 | pp. 213–214 | Step 4: teach a toolbox (descriptive statistics, exploratory analysis, estimation, Fisher, Neyman–Pearson, Bayes) and choose the tool by informed judgment. | stated |
| SP3.2 (level from the data) | — | CurveBook never derives the significance level from the data. | ours |
| Decision 10 | — | For CurveBook, "no *P* values for exploratory work" is a choice to weigh, not a rule; the paper prescribes for journal editors. | ours |

## Gottschalk & Dunn (2005), five-parameter logistic (5PL)

Characterizes the 5PL model for asymmetric immunoassays and bioassays, its parameter geometry, ill-conditioning modes, and accuracy compared with 4PL.

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| SP6.5 | p. 55 | Interpolative cubic splines pass through every point (zero degrees of freedom), do not average out pure error, and can oscillate non-monotonically; they yield larger concentration errors than parsimonious parametric curve models. | stated |
| SP6.5 | pp. 56–57, Eqs. 1–2 | Standard-curve variance commonly spans 3–4 orders of magnitude (*V*(*r*) = *A* · *r*<sup>*B*</sup>, *B* ≈ 1.2–2.0 in immunoassays); unweighted fits can yield concentration errors of hundreds of percent relative to inverse-variance weighted fits. | stated |
| SP6.2 | pp. 59–60, Table 4 | In 5PL (*g* ≠ 1), parameter *c* is neither the ED50 (*c*(2<sup>1/*g*</sup> − 1)<sup>1/*b*</sup>) nor the inflection point (*c*(1/*g*)<sup>1/*b*</sup>), and *b* is not the sole slope parameter because *g* strongly governs the slope. | stated |
| SP6.3 | pp. 60–62, Figs. 3–5 | 5PL fits become ill-conditioned when data lie in one asymptotic region or span sparse standards (flat hyperbolic *bg* = const "trenches" or artificial "knees"); returning an incorrect result silently is the most serious solver failure mode. | stated; figure |
| SP6.3 | pp. 63–64, Fig. 6 | In simulations (101 values of *g* ∈ [0.1, 10] × 200 datasets), 5PL substantially reduced backfit bias over 4PL when curves were asymmetric (especially *g* ∈ [0.2, 0.6]), whereas 4PL was more precise when data fell in only one asymptotic region. | figure; stated |
| SP6.2, SP6.3 (check) | — | CurveBook's 5PL models (`log_agonist_vs_response_5pl`, `agonist_vs_response_5pl`) already parameterize `LogEC50`/`EC50` directly and report `LogXb`/`Xb` separately, and `IdentifyUnstableParameters` flags ill-conditioned Hessian trenches. | ours |

## Greenland et al. (2016)

Most of the paper's 25 misreadings repeat points already cited to other sources (SP1.4, SP7.1–SP1.5); only the rows below are used.

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| SP7.1 | pp. 343–344 | Misreading 19: a computed 95 % interval does not have a 95 % chance of containing the true value; it either does or does not, and the 95 % describes how often intervals from very many valid studies would. | stated |
| SP11.1 | p. 345 | Power is a pre-study probability over repetitions of a design. Power calculated from the observed data is a transformation of the null *P* value and tests no alternative. | stated |
| SP11.1 | p. 345 | Misreading 24: after a non-significant result with 90 % power, the chance of a false negative is not 10 %. | stated |
| SP11.1, SPA15 | p. 345 | Misreading 25: a non-significant null *P* value with high power at an alternative does not mean the data support the null over that alternative; the alternative can be more compatible with the data. | stated |
| SP11.1 | p. 345 | Power remains useful for designing studies, and for seeing why "significance" often fails to replicate even under ideal conditions (two studies at 80 % power both reach *P* ≤ 0.05 only 64 % of the time). | stated |
| SP11.1 (check) | — | CurveBook's power tools are prospective only; none computes power from a result's observed effect. | ours |

## Helsel (2006), nondetects and left-censored data

Demonstrates through simulation and literature review how deleting or substituting fractions of the detection limit (`DL/2`, `DL/√2`, `0`) for below-detection-limit ("nondetect") observations distorts summary statistics, correlations, regression slopes, and hypothesis tests, and outlines censored-data alternatives. Names commercial software, which CurveBook's documents do not.

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| SPA27, SP5.2 | p. 2434 | Deleting nondetects produces strong upward bias in means and medians and discards the primary signal (the proportion of observations above the reporting limit in each group). | stated |
| SPA27 | pp. 2434–2435 | Substituting a constant fraction of the detection limit (`0`, `0.5 × DL`, `DL/√2`) distorts standard deviations and parametric hypothesis tests; when detection limits vary across samples, dilutions, or runs, substitution injects artificial signals not present in the data. | stated |
| SPA27 | pp. 2436–2437, Fig. 1, Table 1 | In a 50-point simulated dataset with 66 % censoring at two detection limits, substitution across `0–1 × DL` produced means `72–258` (true `198.1`), SDs `41–106` (true `52.4`), slopes `0.62–1.12` (true `1.46`), and *t*-test *P* values `0.08–0.50` (true `0.009`), whereas censored MLE recovered mean `191.3`, SD `54.0`, and slope `1.46` without substituting values. | figure; stated |
| Ideas reported (`ROADMAP.md`) | pp. 2438–2439 | Censored MLE requires roughly ≥ 30–50 detected values; for smaller datasets, nonparametric censored methods (flipped Kaplan–Meier, censored rank-sum, Kendall's τ) are preferred. | stated |
| SP5.2, SPA27 (check) | — | CurveBook currently has no native `<DL` (left-censored) data type or censored-data tests outside right-censored survival analysis. | ours |

## Hesterberg (2015), what teachers should know about the bootstrap

Tutorial and simulation review explaining when nonparametric bootstrap intervals succeed or fail—especially small-sample narrowness bias, Monte Carlo resample counts, and matching the resampling scheme to the study design.

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `R26.13`, `SP6.8` (Wave 4) | §3.6, p. 380 | Distinguishes sampling variation in the original data from Monte Carlo variation in resampling: routine use should draw at least `r = 10,000` resamples (`≥ 15,000` for 95 % probability of being within 10 % on tail probabilities/quantiles) so two runs on the same data do not disagree. | stated |
| `R26.13` | §3.2, p. 377; §§4.1, 4.3–4.6, pp. 380–382; Fig. 10 | Ordinary percentile bootstrap intervals suffer small-sample narrowness bias and under-cover: for a normal mean at *n* = 10, a nominal 95 % percentile CI misses ~5 % on each side (~90 % coverage), and for an exponential mean it under-covers worse than ordinary *t* up to *n* = 34. Studentized bootstrap-*t* is second-order accurate and suited to location statistics (including trimmed means); quantile-based intervals should use `type = 6` (`(k + 1)/r`) quantiles to avoid further narrowing. | stated; figure |
| `R26.13`, `SP6.8` (Wave 4) | §2.5, p. 375; §5.1, pp. 383–384 | Resampling must match how the data were produced (or condition on fixed design variables): for regression with fixed *X* (such as designed doses), resampling residuals (or conditional on *X* under heteroscedasticity) avoids dropping rare *X* levels, whereas resampling `(X, Y)` observations answers a different question and can drop levels in small samples. | stated |

## Ho, Tumkaya, Aryal, Choi & Claridge-Chang (2019)

A two-page letter proposing estimation plots for two-group and related designs.

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| SP1.4 | p. 565, Fig. 1e | An estimation plot shows every observation and, on a difference axis aligned with the test group's mean, the mean difference with its 95 % CI and its resampled distribution. | stated |
| SP1.4 | p. 566 | A *P* value conflates the size of an effect with its precision; the width of a CI measures the precision on its own. | stated |
| Decision 5 | p. 565, Fig. 1a | A bar chart of means marked with an asterisk hides the observed values and shows only the test result, which draws attention away from how large the effect is. | stated |
| SP1.4 (check) | — | CurveBook draws Gardner–Altman and shared-control, paired, and multi-group estimation plots with bootstrap intervals; it is a graph to choose, not the default for a comparison. | ours |

## Hoenig & Heisey (2001)

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| SP11.1, SPA15 | p. 20 | "Observed power" is a one-to-one function of the *P* value, so it adds nothing to interpreting a result; non-significant *P* values always go with low observed power. | stated |
| SP11.1 | p. 21 | The "detectable effect size" (the effect that would have given high power, computed from the observed variability) and the power at a "biologically significant" effect are used as bounds on the true effect after a non-significant result. Both make the experiment closer to significance appear to support the null more strongly: the "power approach paradox". | stated |
| SP11.1 | p. 22 | A value inside the 95 % confidence interval can have computed power near 0.975, so power-based reasoning would wrongly treat it as ruled out. Once the interval is known, power calculations add nothing. | stated |
| SP11.1 | p. 22 | To show an effect is negligible, test equivalence: reverse the burden of proof and check whether a 1 − 2α interval lies within the bounds of a negligible effect. | stated |
| Virtue V5 | p. 23 | Researchers rarely consider which null hypothesis to test; choosing between "no difference" and "non-equivalence" decides where the burden of proof lies. | stated |
| SP11.1 (check) | — | CurveBook's power tools include a "Detectable Effect" solve target, worded as a design statement; they do not yet say that they are for planning only. | ours |

## Holland-Letz and Kopp-Schneider (2026), dose-grid robustness

The paper compares experimental designs for a four-parameter log-logistic curve while varying the assumed midpoint and slope. The heatmaps show where a candidate dose grid loses efficiency as those assumptions change.

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| Ideas reported (dose–response planning) | pp. 2453–2456, Figs. 2–3; pp. 2458–2460, Table 1, Figs. 5–6 | The heatmaps show relative D-efficiency across plausible ED50 and slope values. On the authors’ grid, mean relative D-efficiency was 0.469 for the locally optimal four-dose design and 0.732 for Equally-spaced III. The criterion measures joint information for the fitted parameters. | stated; table |
| Source discrepancy | p. 2451, abstract; pp. 2458–2461, Tables 1–2, Fig. 5 and plate example | The abstract gives 4.7 % per interior dose. The tables give 7.6 % each for eight interior doses and 19.6 % each for the control and maximum dose, consistent with the worked plate allocation. | stated; table |

## Jiang and Kopp-Schneider (2015), averaging EC50 across experiments

The authors compare two-stage pooling of run-level EC50 estimates with a joint nonlinear mixed-effects model when some runs cover only part of the dose–response curve. A worked example shows how to compare individual fits against the concentrations each run actually tested.

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| [R26.17](ROADMAP.md#r2617-two-stage-comparison-of-independent-experiment-curves) | pp. 2124–2126, Figs. 5–7 | The dose–response screening (DORES) plot shows tested concentrations, the EC50 and its CI where available, and fit annotations on one row per experiment. The worked example shows both an estimate beyond the tested range with a very wide interval and an estimate whose variance could not be calculated. | stated; figure |
| R26.17 (scope) | pp. 2121–2123, Figs. 2–4 | In the six-run simulation with two complete curves, pooling all six separate fits underestimated the average EC50, with relative bias from −19.72 % to −1.91 % across the reported meta-analysis estimators. Pooling the two complete runs reduced bias, and the joint fit of all six had the smallest bias under the simulated model. | stated |
| R26.17 (scope) | pp. 2119, 2121, 2126–2127, Fig. 8 | The abstract says more than three complete runs, while the discussion and flowchart say at least three. The mixed-quality simulations contain one or two complete curves, so they do not resolve the cutoff. The paper estimates a compound’s average EC50. Pooling matched treatment contrasts needs separate validation. | stated; figure; ours |
| R26.17 (application) | pp. 2125–2126, Figs. 6–7 | Deferred slimmer design: start with one XY sheet per run, show every run and its fit status with include/exclude screening on the extraction `ResultSheet`, emit extracted per-run parameters via `ResultSheet::analyzable_data` into existing Stage 2 tests (lognormal/ratio-paired/RM/run-blocked), and enforce `SP3.2` post-selection labelling with the unselected summary one choice away. | ours |

## Krzywinski & Altman (2013a), "Importance of being uncertain"

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| SP1, SP1.1 | p. 809 | Statistics represents data as estimates with error, not precise measurements. | stated |
| SP1.1 | p. 810 | Do not give measurements an aura of exactitude; the means of small samples call for caution. | stated |
| SP1.2 | p. 809 | Statistics splits into descriptive and inferential. | stated |
| SP1.2 | p. 810 | The spread of sample means (estimated by the SEM) is often confused with the spread of the population (the SD). | stated |
| SP1.2 (labels, no bare "±") | — | Every spread quantity is labelled as describing or inferring. | ours |
| SP8.3 | pp. 809–810 | A sample must be representative; simple random sampling; survey non-response can bias a sample. | stated |

## Krzywinski & Altman (2013b), "Error bars"

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| §2.1 tension | p. 921 | Readers misjudge error bars: in a cited survey, few estimated the separation for *P* = 0.05 within a factor of 2. | stated |
| §2.1 tension | p. 922 | No error-bar type is intuitive, yet all three will stay in use through convention. | stated |
| SP1.2 | p. 921 | In *Nature Methods* figures from 2012, 5 % of cases did not state the error-bar type. | figure |
| SP1.4, SPA10 | p. 921 | A gap between bars does not ensure significance, and overlap does not rule it out. | stated |
| SP1.4 | p. 921, Fig. 1a | With *n* = 10, SEM bars that just touch give *P* = 0.17. | figure |
| SP1.4 | p. 922, Fig. 3 | 95 % CI bars can overlap by about half and still give *P* < 0.05. | figure |
| SP7.5 | p. 921, Fig. 2b | A 95 % CI is about 4 SEM at *n* = 3 and about 2 SEM once *n* > 15. | figure |
| SP7.5 | p. 922 | Error bars for small samples are not robust; at *n* = 3, show the individual values. | stated |
| SP7.1 | p. 922 | A CI captures the mean of a second sample less often than its confidence level. | stated |
| SP3.1 | p. 922 | Related (paired) samples need other kinds of error bars, deferred to a later column. | stated |
| Decision 8 | pp. 921–922 | SD bars show the spread of the data; SEM bars the uncertainty of the mean; CI bars are more intuitive. | stated |
| Decision 8 | — | CurveBook draws the individual points by default, so SD bars partly repeat what the points already show. | ours |

## Krzywinski & Altman (2013c), "Significance, *P* values and *t*-tests"

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| SP7.1 | p. 1041, Fig. 1c | A *P* value is the probability of a value at least as far from the reference as the one observed, under the null distribution. | stated |
| SP7.1 | p. 1041 | Reading a *P* value as the probability that the null hypothesis is true is the "prosecutor's fallacy". | stated |
| SP7.2 | p. 1041 | Statistical significance suggests but does not imply biological significance. | stated |
| SP8.3 | p. 1041 | The test assumes independent measurements, a normal null distribution, and equal variances. | stated |
| SP8.2 | p. 1042, Fig. 3b | At *n* = 5 and *t* = 1.98, the *t* distribution gives *P* = 0.119 and the normal 0.048; at *n* = 50, *P* = 0.054. | figure |
| SP7.5 | p. 1042, Fig. 3b | At small *n*, *P* values from the *t* distribution vary greatly as *n* changes. | stated |
| SP7.1 | p. 1042 | A 95 % CI is the range of reference values a test at *P* = 0.05 would not reject. | stated |

## Krzywinski & Altman (2014a), "Comparing samples—part I"

The column uses "uncertainty" for the spread measured by the SD (p. 215), the opposite of `SP1.2`'s distinction; its wording is not a model for CurveBook's.

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| SP3.1, SPA11 | p. 216, Fig. 3 | The same values analysed as independent samples give *t* = 2.06, *P* = 0.073; analysed as pairs (a one-sample test on the differences), *t* = 3.77, *P* = 0.02. | figure |
| SP3.1 | p. 216, Fig. 3 | The paired analysis removes the spread within each sample, leaving only the spread of the differences, which makes the test more sensitive. | stated |
| SP3.1 | p. 216 | Positively correlated samples (from matched samples or repeated measurements) make the two-sample test conservative; negatively correlated samples raise its actual Type I error. | stated (cites Wiederman & von Eye, 2013) |
| Decision 1 | p. 216 | Normality is the least burdensome assumption: across a wide range of distributions, the actual Type I error stays between 0.03 and 0.06 at α = 0.05 for *n* ≥ 5. | stated (secondary; Ramsey, 1980, not read) |
| Decision 1 | p. 216 | With equal group sizes, the pooled *t* test is very robust to unequal variances (actual error below 0.06 at α = 0.05 for *n* ≥ 15); with unequal sizes, a variance difference matters much more and Welch's test is recommended. | stated (secondary; Ramsey, 1980, not read) |
| Decision 1 | — | The case for a Welch default for two groups therefore rests mainly on unbalanced designs; with more than two groups it does not (Delacre et al., 2019). | ours |

## Krzywinski & Altman (2014b), "Comparing samples—part II"

The simulation is omics-style screening with up to 10,000 tests; CurveBook's common case is a handful of comparisons after an ANOVA, where its figures do not transfer.

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| SP8.4, decision 6 | p. 355 | A *P* value measures how rare one outcome is; over many tests, rare outcomes are expected by chance, so *P* values must be adjusted and read differently. | stated |
| Decision 6 | p. 355 | With 10,000 tests, a 10 % effect rate, and 80 % power, about one in three discoveries is false at α = 0.05; with a 1 % effect rate, six in seven. | figure |
| Decision 6 | p. 356, Fig. 2 | Corrections that control the family-wise error rate (Bonferroni) cut power sharply as the number of tests grows (in the simulation, from 80 % to about 33 % at 10 tests); Holm and Hochberg help mainly below about 20 comparisons with a high effect rate. | stated; figure |
| Decision 6 | p. 356 | Corrections that control the false discovery rate (Benjamini–Hochberg, Storey) keep more power by accepting a small proportion of false discoveries. | stated |
| Decision 6 | p. 356 | The choice of correction depends on the tolerance for false positives (their cost against that of false negatives) and on the number of comparisons. | stated |
| SP8.6 | p. 356 | *P* values adjusted by Benjamini–Hochberg or Storey are q values: a test's q value is the lowest FDR at which it would be called significant. | stated |
| SP7.1 | p. 356 | The FDR behind a q value is a property of the whole set of tests with q at or below it, not the probability that a given test is a false positive, which is the local FDR. | stated |

## Krzywinski & Altman (2014c), "Nonparametric tests"

Corrected after print (23 May 2014) for a subscript typo only.

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| Decision 1 | p. 467 | Rank and sign tests relax assumptions about the distribution but use only order, not distance, so they are less sensitive than the *t* test. | stated |
| SP7.5 | pp. 467–468 | Exact rank tests at small *n* have coarse *P* values with a minimum that can exceed α: groups of 4 and 3 give a smallest two-tailed *P* of 0.057, so the test can never reach significance at 0.05. | stated; figure |
| SP7.5 | p. 467 | Because no attainable *P* value equals 0.05, the test's actual Type I error is below nominal (0.038 for groups of 6 and 4). | figure |
| SP7.5, decision 6 | p. 468 | After a multiplicity correction, significance can become impossible: six comparisons of groups of 6 and 4 can never give an adjusted *P* below 0.05. | stated |
| SP8.3 | p. 467 | The rank-sum test compares medians only if both distributions have the same shape. | stated |
| SP8.3, SP7 | p. 468 | A *t* test and a rank test can disagree because they ask different questions (mean and median); for asymmetric distributions these can differ widely. | stated |
| Decision 1 | p. 468, Fig. 3 | There is no unqualified answer to which test to use: under skew, the rank test is much more powerful; under normality, the *t* test is slightly better; at *n* = 5 the rank test's lower false-positive rate comes from its coarse *P* values, not better performance. | stated; figure |
| SP7.5 | — | No CurveBook code was found that flags a test which cannot reach significance at its sample size; the search was not exhaustive. | ours |

## Krzywinski & Altman (2014d), "Analysis of variance and blocking"

The column calls η² = SSB/(SSB + SSW) "the coefficient of variation (also called R²)" (p. 699); it is the coefficient of determination, so the wording is not a model for CurveBook's. Its remark that non-significant pairwise tests are expected after a non-significant ANOVA (p. 700) describes its example, not a rule CurveBook should enforce.

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| SP3.1, SPA11 | p. 700, Fig. 2 | Blocking assigns every treatment to each block (for example, aliquots of one culture), so differences between blocks shift all treatments equally and can be removed from the error; the paired *t* test is blocking on one subject. | stated |
| SP3.1 | p. 700, Figs. 3–4 | Example: the same values gave *F* = 3.1, *P* = 0.08 analysed as completely randomised, and *F* = 5.5, *P* = 0.024 with the culture as a block; without blocking, about twice the sample size would be needed for the same power. | figure |
| SP3.1 | p. 700 | Blocking does not always help: estimating the block effect costs degrees of freedom (here from 15 to 10), so blocks that explain little variation can lose power. | stated |
| SPA6 | p. 700, Fig. 2c | Technical repeats within a block are averaged, not counted as replicates. | stated |
| SP3.1 | — | CurveBook's repeated-measures one-way ANOVA partitions subjects × treatments as a randomised block, so a blocked design can be analysed as one; whether its guidance says so was not checked. | ours |

## Lakens (2013), effect sizes for *t*-tests and ANOVAs

A practical primer on the *d* and *r* families of standardized effect sizes across independent and paired designs. Names commercial software, which CurveBook's documents do not.

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| SP1.3 | p. 3; p. 5, Table 1; p. 10 | Without a subscript, "Cohen's *d*" is ambiguous across standardizers (*d*<sub>s</sub> pooled SD, *d*<sub>z</sub> SD of differences, *d*<sub>rm</sub>, *d*<sub>av</sub>, Glass's Δ); always specify which variant was computed, and use Hedges' *g* to correct small-sample positive bias (*n* < 20). | stated |
| SP1.3, SPA17 | p. 2; pp. 7–9, Table 3 | The same data (mean difference 1.0) give *d*<sub>s</sub> = 1.13 and η²<sub>p</sub> = 0.26 between-subjects, but *d*<sub>z</sub> = 1.50 and η²<sub>p</sub> = 0.71 within-subjects, while Hedges' *g*<sub>av</sub> = 1.08 and generalized η²<sub>G</sub> = 0.26 stay comparable across designs. | figure; stated |
| SP1.3, SPA17 | p. 3; p. 7 | Cohen's small/medium/large benchmarks for *d* and η² are arbitrary and should not be interpreted rigidly (and η² benchmarks do not apply to partial η²<sub>p</sub> in repeated-measures or covariate designs); relate effects to the literature or practical context instead. | stated |
| SP1.3 | p. 6; p. 7, Table 2; p. 9 | For ANOVAs, report generalized η²<sub>G</sub> (for cross-design comparison) alongside or instead of partial η²<sub>p</sub> (for power analyses); ω² / ω²<sub>p</sub> are less biased alternatives. | stated |
| SP1.1 | p. 2; pp. 7–9 | Standardized effect sizes are point estimates with wide uncertainty at small *n* (e.g. *d*<sub>s</sub> = 1.13 with 95 % CI [0.16, 2.06]) and should be reported with CIs (90 % CI for one-sided *F*-test η²<sub>p</sub>). | stated; figure |
| SP1.3 (check) | — | CurveBook's two-group sheets label Cohen's *d*, *d*<sub>z</sub>, and Hedges' *g*/*g*<sub>z</sub> explicitly, and ANOVA offers generalized η²; Hedges' *g*<sub>av</sub> and Glass's Δ are not yet offered (see Ideas reported). | ours |

## Lakens, Scheel & Isager (2018), equivalence testing

A tutorial on two one-sided tests (TOST) and setting the smallest effect size of interest (SESOI).

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| SP3.5, SP7.2 | p. 261 | The smallest effect size of interest decides what an equivalence test asks; it should be justified, ideally from an objective criterion or a cost–benefit analysis, and set before looking at the data. | stated |
| SP3.5, SPA20 | p. 262 | Using a benchmark such as *d* = 0.5 is the weakest possible justification for the bounds and should be avoided. | stated |
| SP3.2, SPA20 | pp. 266–267 | A researcher can always look at the data and then choose bounds wide enough to get "equivalent"; bounds chosen from the observed data make the test meaningless. | stated |
| SP3.5 | p. 263 | Bounds in the data's units and in SD units ask slightly different questions; the choice should be justified. | stated |
| SP3.5, SPD9 (check) | — | CurveBook's two-group dialog fills in bounds of ±0.5 in the data's units when the test is enabled (`EquivalenceSpec::default`), and the methods report states the bounds but has no field for their reason. | ours |

## Lazic, Clarke-Williams & Munafò (2018), "What exactly is 'N'?"

Defines genuine replication in cell-culture and animal experiments around the experimental unit and audits pseudoreplication in 200 published animal studies.

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| SP8.3, SPA6 | p. 6, Box 2 | The sample size is the number of experimental units, the entities randomly and independently assigned to conditions; measuring more observational units (cells, sections, trials) does not increase it. | stated |
| SP8.3 | pp. 6–9, Fig. 3 | Three criteria for a genuine replicate: units are randomised independently, the treatment is applied to each independently, and units do not influence each other. | stated |
| SPA6 | pp. 2–3 | The wrong choice of replicate cannot be fixed by analysis after the experiment; a correct reanalysis of pseudoreplicated data can leave too little power. | stated |
| SPA6 | p. 3, Fig. 1A | Of 200 randomly sampled animal studies (2011–2016) with treatments given to parents and outcomes measured in offspring, 22 % had genuine replication, 46 % pseudoreplication, and 32 % too little information to tell. | stated; figure |
| SP3.6, SP8.3 | p. 12 | A simple remedy is one value per experimental unit (a mean, slope, or area under the curve); such summary analyses often agree with hierarchical models. | stated |

## Leatherbarrow (1990), linear and non-linear regression for biochemical data

Practical review of least-squares regression, weighting, and the error-distortion pitfalls of linearising transformations in biochemistry. Names commercial software, which CurveBook's documents do not.

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| SP6.5, SPA22 | p. 456, Fig. 2 | Rearranging nonlinear equations into linear forms (Lineweaver–Burk, Eadie–Hofstee, Scatchard) distorts the error distribution (and Eadie–Hofstee puts error on both axes), invalidating ordinary linear regression; linearised plots remain useful only for visualising results, while direct nonlinear regression fits raw data without error distortion. | stated; figure |
| SP6.5 (check) | — | Resolved in PR `#389`: `crates/ui-egui/src/egui_shell/transform_modals/transform_values.rs` warns on all linearising transforms (`LineweaverBurk`, `EadieHofstee`, `HanesWoolf`, and `Scatchard`) as display-only. | ours |

## Lew (2007), percent of control and randomized blocks

A pharmacology review analysing a 6-day cell-culture experiment (control, drug 1, drug 2 per day) to compare percent-of-control normalization against randomized block ANOVA on the raw values.

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| SPA18, SP5.1 | p. 299; p. 300; p. 303, rec. 1 | Expressing data as percentage of control collapses the control group's variance to zero, violating ANOVA's equal-variance assumption, distorting relative variability, and obscuring the raw data; if percent of control is displayed for clarity, the analysis should still run on the raw values. | stated |
| SPA18, SP3.1 | pp. 301–302, Tables 3–4 | In 10,000 Monte Carlo simulations (3 groups × 6 blocks, 1 SD effect), randomized block ANOVA on raw values achieved 58 % power vs 48 % for one-way ANOVA on percent-of-control (and 28 % on raw one-way) when rows were correlated (*r* = 0.5), and 32 % vs 26 % when rows were independent—percent-of-control never beat randomized block ANOVA. | figure; stated |
| SP3.1, SP3.4 | p. 302; p. 303, recs. 2–3 | When an experiment is designed in blocks (days, plates, animals), always use randomized block ANOVA and ignore the block *P* value: in simulations with true within-block correlation (*r* = 0.5), the block *P* value failed to reject 46 % of the time. | stated; figure |
| SP2.1 | p. 300, Figs. 1–2 | Plotting every raw observation connected by experimental run (with control in the centre) conveys far more information than a percent-of-control bar chart in the same space. | stated; figure |
| SP8.4 | p. 303 | When comparing treatments against a single control, Dunnett's test controls Type I error with more power than Bonferroni or all-pairs tests by omitting irrelevant treatment-vs-treatment pairs. | stated |
| SPA18 | — | Extending Lew's zero-variance control finding to one-sample tests against 100 % on control-mean-normalized data: the control mean's own uncertainty is dropped from the test, yielding overly narrow intervals and overly small *P* values. | ours |

## Lew & Angus (1995), competitive antagonism by nonlinear regression

Compares classical linear Schild regression against global nonlinear regression for estimating antagonist affinity ($pK_b$) from agonist concentration–response curves, using worked examples and 1,000-resample bootstraps.

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| SP6.5, SPA22 | p. 328; pp. 335–336, Fig. 9, Box 3 | Linear Schild regression uses the control $pEC_{50}$ in every concentration ratio, amplifying control-curve error asymmetrically and breaking down when random leftward shifts yield $\text{CR} < 1$ ($\log(\text{CR}-1)$ undefined in 89 of 1,000 bootstrap samples); global nonlinear regression treats all curves equally (including $[B] = 0$) and had roughly half the bootstrap variance ($0.014$–$0.016$ vs. $0.026$–$0.030$). | stated; figure |
| SP6.4, SP6.5 | pp. 328, 330, 333, 337, Table 3 | Test parallelism and departures from simple competitivity (power/quadratic departures) via nested *F* tests on nonlinear curve fits; use the Clark plot strictly for visual display, not parameter estimation. | stated |
| SP6.4, SP6.5 (check) | — | `crates/fit/src/library/pharma.rs` already implements simultaneous global nonlinear `GaddumSchildConc` and `GaddumSchildUnity` (`SchildSlope = 1`) citing Lew & Angus (1995). | ours |

## Lord, Velle, Mullins & Fritz-Laylin (2020), "SuperPlots"

A viewpoint for cell biologists on choosing *n* and on plotting cell-level data with experiment-level statistics.

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| SPA6 | p. 1 | Treating each cell as *n* violates independent sampling; such *P* values can have false-positive rates above 50 % (citing Aarts et al., 2015), and the error bars do not convey reproducibility. | stated |
| SPA7 | p. 1 | Twenty neurons measured in each of two fish, one exposed to a toxin, give *n* = 1 per condition, because the exposure was done once. | stated |
| SPA6 | p. 2 | The experimental unit is what can be randomly assigned to a treatment; neighbouring cells in one treated well are not separate tests of the hypothesis. | stated |
| SPA6 | p. 2 | A simple valid analysis averages the cells within each experiment and tests the experiment means; multilevel methods such as nested ANOVA can have more power. | stated |
| SPA6 (check) | — | CurveBook's nested tables record which values are technical replicates of which unit, and its nested *t* test and nested ANOVA use the units as *n*; other tables do not say which values are replicates. | ours |
| SPA6, SPA7 (check) | — | A column graph of a nested table summarises unit means when a group has two or more units, but uses every technical value when it has one, so mean ± SEM is then computed from technical replicates without a warning. | ours |

## Matthews, Altman, Campbell & Royston (1990), serial measurements

Classic BMJ paper contrasting time-point-by-time-point two-sample testing against the two-stage summary-measures approach for serial measurements on subjects over time (peaked and growth curves).

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| SP2.4, SPA28 | pp. 231–233, Figs. 2–4, 6 | A curve joining group means at each time point can hide wide individual variation in curve shape and peak timing; plotting individual subject trajectories on shared axes is strongly recommended before summarising. | stated; figure |
| SPA28 | pp. 231–232 | Running separate two-sample tests at each time point ignores within-subject correlation, produces an artificial "significant / not significant" boundary along a smooth biological trajectory, and inflates the count of significant *P* values as sampling becomes denser. | stated |
| SP3.4, SPA28 | pp. 232–235, Appendices I–II | In the two-stage summary-measures method, each subject's curve is reduced to 1–3 pre-specified, scientifically relevant summaries (e.g. trapezoidal AUC, overall mean, peak $C_{\max}$, time to peak $T_{\max}$ for peaked curves; linear slope—after a linearising transform if needed—final/change value, or time to threshold for growth curves), and those subject-level summaries are compared across groups; *n* is the number of subjects, not total observations. | stated |
| SP3.4, SP5.2 | p. 235 | Summary measures handle missing values and unequal observation times across subjects where repeated-measures ANOVA fails, though informative early dropout or widely varying follow-up periods still bias any analysis. | stated |
| SPA28 (check) | — | CurveBook's `multiple_row_t_tests` reference (`docs/reference/analyses/grouped.md`) now notes that for repeated serial measurements on the same subjects, per-subject summary measures or repeated-measures/mixed models are preferred over separate tests at each time point; `area-under-curve` currently summarises per dataset rather than per subject (subcolumn). | ours |

## McNeish & Stapleton (2016), clustered data with very few clusters

Simulation study comparing 12 methods (ML, REML, REML + Kenward–Roger, Bayesian MCMC under three priors, GEE with corrections, and fixed-effects regression) for clustered continuous outcomes with 4–14 clusters. Names commercial software, which CurveBook's documents do not.

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| SP3.7 | p. 497; pp. 505–506 | REML reduces small-sample downward bias in variance components relative to ML (though it begins to falter around 10 clusters in moderately complex models); uncorrected likelihood intervals are too short with few clusters, and the Kenward–Roger correction largely restores nominal coverage. | stated |
| Background | pp. 511–512 | With few clusters, minor changes in the prior's hyperparameters for variance components change the posterior distribution. | stated |
| SP3.7 (check) | — | CurveBook's nested tests (`crates/stats/src/anova/nested.rs`) already fit REML with Kenward–Roger df by default (Satterthwaite selectable), report ICC, flag a zero variance estimate, and name the df method in the methods report. | ours |
| SP3.7, §1.3 | — | The paper's smallest design (4 clusters of 7–34 observations, ICC 0.20) is larger than typical bench nested tables (3–6 experimental units per group), so its findings are a guide rather than a guarantee at that size. | ours |

## Meeker & Escobar (1995), approximate confidence regions from maximum likelihood

Teaching article comparing likelihood-ratio (profile-likelihood) confidence regions/intervals against normal-theory Wald intervals across small-sample, near-singular, and boundary/flat-profile examples. Names commercial software, which CurveBook's documents do not.

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| SP6.8 | pp. 49, 52, Appendix | Wald confidence regions/intervals are equivalent to a quadratic approximation to the profile log-likelihood; their accuracy depends on parameterization, whereas profile-likelihood intervals are parameterization-invariant and generally match or beat the best reparameterization. | stated |
| SP6.8 | pp. 50–51, Table 1, Fig. 2 | In a small-sample lognormal quantile example ($n = 10$), the linear-scale Wald interval gave a nonsensical negative lower bound (`-.141` vs. exact `.014`), and even log-scale Wald missed the upper endpoint (`1.116` vs. `.793`), whereas the profile-likelihood interval (`[.020, .812]`) closely tracked the exact interval. | figure; stated |
| SP6.8 | pp. 51–52, Figs. 3–4 | When the observed information matrix is nearly singular (Example 2) or the profile likelihood flattens out near a boundary (Example 3, where Wald gave `[.0034, .0200]` despite plausibility up to `1`), Wald intervals fail or seriously mislead, while profile likelihood reveals the actual information (including open/unbounded regions). | figure; stated |
| SP6.8 (check) | — | CurveBook defaults to profile-likelihood CIs in nonlinear fitting, reports flat/unbounded profiles as `CiBound::Open`, and flags near-singular Hessians as `Ambiguous` with omitted Wald CIs (`crates/fit/src/solver/profile.rs`, `inference.rs`). | ours |

## Mendeş & Akkartal (2010), small-sample Welch ANOVA

Monte Carlo simulation (50,000 trials) comparing ordinary ANOVA *F*, Welch's *W*, and their permutation versions across symmetric (`Beta(5, 5)`) and skewed (`χ²(3)`, `Exp(0.75)`) groups down to *n* = `3:4:5` and `5:5:5`.

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| SP4.2, SP7.5, decision 11 | p. 713, Table 1 | At small skewed groups with unequal variances (1:1:9), Welch's ANOVA still beats ordinary *F* (which reaches 10.9 % or collapses to 2.0–2.2 %), but nominal 5 % rejection still drifts to 8.3 % (`χ²(3)`, `5:5:5`) and 7.2 % (`3:4:5`). | figure; stated |
| SP4.2, decision 11 | p. 713, Table 1 | Under equal variances (`1:1:1`) at `3:4:5`, Welch's nominal 5 % rejection rates were 4.8 % (`χ²(3)`), 4.4 % (`Exp(0.75)`), and 6.5 % (`Beta(5, 5)`). | figure |

## Motulsky & Brown (2006), ROUT outlier detection in nonlinear regression

Introduces the ROUT method (adaptive Lorentzian robust nonlinear regression + RSDR + Benjamini–Hochberg FDR on the largest 30 % of residuals). Names commercial software, which CurveBook's documents do not.

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| SP6.6 | p. 2; p. 7 | Pure robust nonlinear fits cannot be used to compare alternative models because each model assigns different weights to the same point depending on its distance from that curve, so models do not see the same data. | stated |
| SPD10 | p. 2; p. 7 | Their Lorentzian robust fit does not report parameter SEs or CIs because they found no reliable non-bootstrap method even under Gaussian scatter. | stated |
| SP4.1, SP5.5 | p. 4, Fig. 3; p. 8 | Default *Q* = 1 % is a subjective trade-off between 0.1 % (timid) and 10 % (aggressive); on purely Gaussian datasets, *Q* = 1 % falsely flags ≥ 1 point in 1–3 % of experiments (median 1.5 % of points) because RSDR varies more than *s*<sub>*y·x*</sub>. | stated; figure |
| SP5.5 | p. 6; p. 8 | ROUT tests at most the largest 30 % of residuals (RSDR breakdown point 32 %), never flags outliers when *df* ≤ 2, and rarely flags outliers on purely random data (1 of 132 curves). | figure; stated |
| SP5.5 | pp. 8–10, Figs. 9–11 | Four situations where ROUT creates false outliers: fitting the wrong model (e.g. sigmoid on bell-shaped data), pooling non-independent experiments/subjects, using unweighted regression on heteroscedastic data, and biological variation across individuals (where an outlier may be the most interesting finding). | stated; figure |
| SP5.5 | p. 16, Eqs. 19–22 | Under unequal variance, Stage 1 robust fitting should run unweighted (weighting Stage 1 lets low-*Y* outliers dominate), with weights applied to Stage 2 outlier residuals and Stage 2 WLS refitting. | stated |
| SP5.5, SPD4, SPD10 (check) | — | CurveBook's `crates/fit` matches the weighted Stage 2 outlier test and refit and the default *Q* = 1 %, but deliberately departs from the unweighted Stage 1: it weights the robust fit too, because an unweighted Stage 1 flagged more good points in our simulations when *Y* spanned orders of magnitude (`curve-fitting-implementation.md` §1.1, §1.4); `SPD4` (showing the all-points fit alongside ROUT `Eliminate`, kept separate from manual-exclusion `R26.12`) and `SPD10` (uncertainty on pure `RobustCauchy`, pending Open Call 1) remain explicitly parked. | ours |

## Percie du Sert et al. (2020), ARRIVE 2.0

A reporting checklist for animal research: the "Essential 10" (Table 1) and the "Recommended Set" (Table 2).

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| SP5.3 | p. 4, Table 1, items 3a–3b | Report the criteria for including and excluding animals, experimental units, and data points, and whether they were set a priori; for each experimental group, report what was not included in the analysis and why, and say so if there were no exclusions. | stated |
| SP5.2 | p. 4, Table 1, item 3c | For each analysis, report the exact *n* in each experimental group. | stated |
| SP5.3 (check) | — | CurveBook's full methods report states how many cells were excluded and how many carry a note, for the analysis as a whole; it lists neither the reasons nor the exclusions per group. | ours |

## Piepho (2018), letter displays

A short forum article from agronomy, by the author of the algorithm CurveBook uses to compute letter displays (Piepho, 2004, cited in the glossary). It names commercial software, which CurveBook's documents do not.

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| SP7.4 | pp. 431–432, Figs. 1–2 | Letters are derived from a lines display: each letter is a line joining means that do not differ significantly, so two means sharing any one letter are not significantly different. | stated |
| SP7.4 | Table 2, p. 432; pp. 432–433 | Common captions ("different letters indicate significant differences") are inaccurate: they suggest that means differ when their sets of letters differ, but means with letters `ab` and `bc` share `b` and do not differ significantly. | stated |
| SP7.4 | p. 432 | Suggested caption: means followed by a common letter are not significantly different by the named test at the named level; or, means sharing no letter are significantly different by that test at that level. | stated |
| SP7.4 | p. 433 | A shared letter does not show that the means are equal: a non-significant comparison is inconclusive, and equal means for every pair sharing a letter would contradict the differences found. | stated |
| SP7.4 | p. 433 | The meaning of the letters is the same however complex the model they come from (unbalanced designs, mixed models). | stated |
| `SPD6` | — | No caption or methods-report sentence stating what CurveBook's letters mean was found; the glossary's wording is correct but names neither the test nor the level. | ours (search not exhaustive) |

## Pocock, Clayton & Altman (2002), survival plots

Review of 35 randomised-trial survival plots published in four general medical journals in 1999, with five recommendations for survival displays and interpretation.

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| SP1.1 | p. 1686; p. 1688, Panel | Of 35 survival plots surveyed across *The Lancet*, *NEJM*, *BMJ*, and *JAMA*, 18 showed no statistical uncertainty at all (no SEs, CIs, or HR with CI); survival plots should indicate uncertainty on the plot or in the legend. | figure; stated |
| Ideas reported (`figure-design.md`) | pp. 1686–1687, Fig. 1; p. 1688, Panel | Prefer cumulative-event plots going up (especially when the event rate is < 30 %) rather than survival curves going down over 0–100 % or using a broken Y-axis, which misleads readers. | stated; figure |
| Ideas reported (`figure-design.md`) | pp. 1687–1688, Figs. 2–3, Panel | Curtail the plotted time axis once the proportion still at risk becomes unduly small (~10–20 %) because the eye is drawn to the noisy right-hand tail, while retaining all events in the statistical analysis. | stated; figure |
| SP8.3 | p. 1688, Panel | Survival plots and reports should state the extent of follow-up (median follow-up time) and show the number at risk at regular intervals beneath the time axis. | stated |
| SP3.2, SPA1 | p. 1689 | Post-hoc time-split or treatment–time interaction tests chosen after seeing where survival curves visually diverge (e.g. splitting 4S at 18 months) are data-driven subgrouping and should be avoided. | stated |
| SP1.1, SP8.3 (check) | — | CurveBook already computes Greenwood CIs, reverse-KM median follow-up (Schemper & Smith, 1996), and number-at-risk tables, but does not yet default to going-up cumulative event plots at low event rates or offer right-tail axis curtailment. | ours |

## Rafi & Greenland (2020), compatibility and S-values

Argues for cognitive and semantic reforms to frequentist reporting—compatibility intervals, binary S-values (surprisals), and compatibility curves—without abandoning *P* values.

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| SP7.1 | pp. 3–4 | A *P* value measures compatibility between the observed data and the test hypothesis together with all background assumptions; an S-value (*s* = −log₂*p*) translates it into bits of refutational information (fair-coin heads in a row) against that combined model, never in support of a hypothesis. | stated |
| SP7.1 | p. 5, Fig. 1; p. 6, Table 1 | Absolute differences in *P* values near 1 (0.9999 vs 0.90: < 0.15 bits) and near 0 (0.10 vs 0.0001: ~10 bits) mean very different things; *P* = 0.05 is only 4.32 bits (barely more surprising than 4 heads in a row), and *P* = 0.06 vs 0.03 differ by only 1 bit. | stated; figure |
| SP7.1 | pp. 7–8 | Reading a 95 % CI as a *compatibility interval* (values with *p* > 0.05, *s* < 4.32 bits under the model) avoids mistaking it for a posterior probability; compatibility is weaker than plausibility. | stated |
| Background | p. 6; p. 10 | S-values thwart the inversion fallacy without requiring subjective priors, which can yield widely varying posterior probabilities across analysts even when frequentist results agree. | stated |
| Decision 7 | p. 10 | Because Wald/normal *P*-value approximations deteriorate below 0.001, S-values above −log₂(0.001) ≈ 10 should be rounded to the nearest integer. | stated |
| Virtue V5 | pp. 8–9, Figs. 2–3 | Plotting *P*-value or *S*-value functions across candidate parameter values shows smooth gradations of compatibility (and nested CIs at 50 %, 75 %, 95 %, 99 %) rather than a single cutoff; testing multiple values of the same parameter requires no multiplicity adjustment (p. 11). | stated |
| SP7.1, SP11 (note) | p. 11 | Binary S-value (surprisal) is unrelated to Gelman & Carlin's "Type S error" (wrong sign). | stated |
| SP7.1 (check) | — | CurveBook's `interpreting-results.md` already cites Rafi & Greenland (2020) for compatibility intervals and S-values, and the UI displays S-values on hover over *P*-value cells (omitting them for *q* values). | ours |

## Ritz, Baty, Streibig & Gerhard (2015), dose-response analysis

Overview of dose–response modelling behind R's `drc` package across continuous, binary, count, and event-time responses. Names commercial software, which CurveBook's documents do not.

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| SP6.1 | pp. 3–4, Eqs. 2–3; p. 10 | On small datasets (< 15–20), parameterizing the four-parameter log-logistic model in `log(ED50)` and back-transforming CIs to the original dose scale is preferable to assuming normality on linear `ED50`. | stated |
| SP6.7, SPA21 | p. 5; p. 11 | Leave dose 0 as exact 0 during estimation rather than adding an arbitrary constant (such as 0.1 or 0.01) so `log(0)` evaluates; on a log dose axis, display dose 0 via a broken axis. | stated |
| SP6.2 | pp. 4–5 | Fixing parameters *a priori* (e.g. `c = 0`, `d = 1`, `f = 1`) is distinct from box-constrained optimisation where bounded parameters are still estimated. | stated |
| SP6.3 | p. 6, Eq. 5 | Parameter covariance comes from the scaled inverse observed information matrix; if it is not invertible, return unavailable (`NA`) standard errors rather than invalid numbers. | stated |
| SP6.8, SPD10 | p. 7 | Robust nonlinear regression downweights extreme observations and can still report information-type parameter covariance rather than omitting standard errors altogether. | stated |
| SP6.2 | pp. 9–10, Eqs. 9–10 | Distinguish relative effective doses (`ED100α`, percentage change between fitted asymptotes, typical for continuous responses) from absolute effective doses (`EDy0`, dose giving a fixed response `y0`, typical for binomial responses); fit once in a stable parameterization and derive `EDx` after fitting. | stated |
| SP6.2, SP6.4 | pp. 8–10 | Compare curves via global *F* / likelihood-ratio tests for nested models, AIC / model averaging across candidates, or direct parameter contrasts / relative potency (`ED_A / ED_B` with delta-method or Fieller CIs), noting that relative potency is constant across response levels only when curves are parallel. | stated |
| SP6.4, SPA18 | p. 11 | Normalizing a dose–response curve relative to control (dose 0) can be done from the fitted model for display without modifying the original data. | stated |
| SP6.1–SP6.4, SP6.7, SP6.8, SPD10 (check) | — | CurveBook's `crates/fit` already provides `LogEC50` and linear `EC50` models (including solver-side exact dose `0` in linear-X 4PL/5PL models), `absolute_ic50_4pl`, parallel potency fold-shift (`ec50_shift_ratio_log`), Extra-SS *F* / LRT / AICc model comparison, midpoint extrapolation notices, and `Ambiguous` flagging with omitted CIs; broken-`Log10` X-axis display of exact dose `0` is tracked in `R33.21`, while pure `FitMethod::RobustCauchy` uncertainty (`InferenceAvailability::NotApplicableInRobustMode`, `SPD10`) remains explicitly parked pending Open Call 1. | ours |

## Rochon, Gondan & Kieser (2012)

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| Decision 1 | Abstract, p. 1; pp. 1–2 | Simulation of the two-stage procedure: Shapiro–Wilk pretest, then Student's *t* test if it does not reject and Mann–Whitney *U* if it does. | stated |
| Decision 1 | Table 1, p. 4 | Exponential data, *n* = 30: a *t* test run only on samples that passed the pretest had a Type I error rate of 10.8 % (pretest level 0.005) to 17.0 % (0.100), against 4.7 % without a pretest. | figure |
| Decision 1 | Table 2, p. 5 | Pretesting the pooled residuals instead was worse, above 70 % in some settings (for example 70.9 % at *n* = 30, pretest level 0.100). | figure |
| Decision 1 | Tables 3–4, pp. 7–8 | Over the whole two-stage procedure the overall Type I error rate stayed near 5 %, and power lay between that of the two tests. | figure |
| SP7.3 | p. 8 | A sample is not normal because the pretest suggests it; the pretest only selects samples that appear normal. | stated |
| SP3.4, SPA12, decision 1 | pp. 9–10, Conclusions | Formally, pretesting for normality is incorrect and should be avoided; in practice it seems to do little harm and is mostly unnecessary. | stated |
| SP3.4, SP7.3 | p. 10 | At large *n* the *t* test is robust; at small *n* Shapiro–Wilk lacks power to detect non-normality. If the *t* test is in doubt, use a nonparametric test unconditionally. | stated |
| SP7.3 | p. 6; p. 9 | At large *n*, Shapiro–Wilk detects departures with nearly 100 % power. | stated |
| SP7.3 ("flag trivial departures") | — | That such departures may be too small to matter for the analysis. | ours |
| SP3.4 | pp. 9–10 | Support for normality should come from outside the data, such as earlier trials or pilot studies. | stated |
| Decision 1 (variance pretest) | pp. 2–3 | Citing Zimmerman (2004, now read below): choosing the pooled or separate-variance *t* test from the sample data keeps neither the significance level nor the power. | stated |

## Rothman (1990)

An editorial in epidemiology: an argument, without data.

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| Decision 6 | Abstract, p. 43 | Adjusting lowers false positives for null associations only by raising false negatives for associations that are not null. | stated |
| Decision 6 | pp. 44–45 | Routine adjustment rests on a "universal null hypothesis" that every association in the data is due to chance, which conflicts with empirical science; outside contrived settings, no adjustment is appropriate. | stated |
| Decision 6 | p. 44 | As with a screening test, whether adjusting helps depends on how many of the null hypotheses are true: if all are, adjusting may be a good idea; if some are not, it weakens the information about them. | stated |
| SP8.4 | p. 46 | The "penalty for peeking": the family's boundary is arbitrary, so a comparison of drugs A and B loses importance because a drug C was also studied, and would have kept it had C's data arrived later. | stated |
| SP8.6 | — | SP8.6's expected count assumes every null hypothesis is true, a premise Rothman rejects; the requirement states that assumption rather than adopting it. | ours |

## Rouder, Speckman, Sun, Morey & Iverson (2009)

Derives the default (JZS) Bayes factor for one- and two-sample *t* tests and argues for it as a way to state evidence for the null hypothesis as well as against it.

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| SP4.1 | p. 233 | The Cauchy prior scale *r* should be chosen before the analysis and without influence from the data; *r* = 1 is recommended as a benchmark, with smaller values when small effects are expected. | stated |
| SP4.1 | p. 235 | The default settings suit generic situations and should not be used blindly; principled inference cannot be performed by rigid adherence to defaults. | stated |
| SP4.1 (check) | — | CurveBook's default prior scale is *r* = √2/2, not the paper's *r* = 1; the code gives a later convention as its reason, and the methods report states *r* but not why it was chosen. | ours |

## Royston & Parmar (2013), restricted mean survival time

Proposes restricted mean survival time (RMST) and RMST difference as a distribution-free, time-scale alternative to the hazard ratio for designing and analysing time-to-event studies. Names commercial software, which CurveBook's documents do not.

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| SP1.7, SPA25 | pp. 1–2 | The hazard ratio assumes proportional hazards (PH); when PH fails (crossing curves, delayed or waning treatment effects), an "average HR" is uninterpretable and depends on the follow-up period. | stated |
| SP1.7, SPA25 | p. 13 | Even when PH holds, the HR is a relative-only measure that obscures absolute survival benefit: ASTEC and OE02 had nearly identical log HRs yet a 3.4-fold difference in 5-year RMST difference (0.09 vs. 0.29 years). | figure; stated |
| SP1.7 | pp. 2–3; p. 11, Table 5 | RMST μ(*t*\*) = ∫<sub>0</sub><sup>*t*\*</sup> *S*(*t*) d*t* and its difference Δ = μ<sub>1</sub>(*t*\*) − μ<sub>0</sub>(*t*\*) require no PH assumption, are expressed in absolute time units, and summarize the whole survival curve up to *t*\* (unlike median survival or a single-timepoint survival difference). | stated |
| SP3.2, SPA25 | p. 7; p. 12 | The restriction horizon *t*\* must be pre-specified—never chosen after seeing the data to minimize *P*—and must not exceed *t*<sub>max</sub> (the largest uncensored event time) to avoid extrapolation. | stated |
| SP1.7, SP3.2 (check) | — | CurveBook already implements opt-in Kaplan–Meier RMST (`compute_rmst: false` by default) alongside KM median survival, ratio of medians, Cox PH hazard ratios with Schoenfeld PH checks, and Aalen–Johansen CIF. When `rmst_horizon` is left blank (`None`), CurveBook defaults τ to the smallest cohort's maximum follow-up time (data-determined, though not *P*-value-optimised) and allows τ up to the maximum observed follow-up (including censored times) rather than restricting to the largest uncensored event time. | ours |

## Sebaugh (2011), accurate EC50/IC50 estimation

Simulation study of 40,500 four-parameter logistic (4PL) curves across 81 assay scenarios establishing minimum concentration-placement rules for relative and absolute EC50/IC50 estimates.

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| SP6.2 | p. 128; p. 129, Fig. 1, Eqs. 1–2 | Relative EC50/IC50 is the 4PL midpoint *c* between fitted asymptotes *a* and *d*; absolute EC50/IC50 is the concentration giving the 50 % control response (mean of 0 % and 100 % plate controls). | stated |
| SP6.2 | p. 128; p. 133, Table VI, §8 | Assays without a stable 100 % control, or with > 5 % error in the 50 % control mean, must use relative EC50/IC50; assays with an accurate, stable 100 % control (< 5 % error) gain efficiency and accuracy from absolute EC50/IC50. | stated; figure |
| SP6.3, SPA24 | p. 130, Fig. 2, Table I, Eq. 3 | Dropping the top two plateau concentrations shifted relative EC50 from 1.57 to 2.04 to 15.33 (fitted top = 196.1 %), while absolute EC50 shifted only from 1.32 to 1.54; bend points lie at *c* · *k*<sup>±1/*b*</sup> with *k* = 4.6805. | figure; stated |
| SP6.3, SPA24 | p. 132, Table III, §5 | In 6- and 10-concentration assays with 0 concentrations beyond at least one bend point, 25 % of relative EC50 estimates differed from truth by > 10 log units; accuracy improved significantly from 1 to 2 concentrations beyond both bend points, with no further gain at 3. | figure; stated |
| SP6.3 | p. 132, Table IV, §6; p. 133, §8 | Accurate absolute EC50/IC50 estimation requires at least 2 concentrations with predicted response below 50 % and 2 above 50 %. | figure; stated |
| SP6.2, SP6.3 (check) | — | CurveBook already implements `absolute_ic50_4pl` citing Sebaugh (2011) and emits a midpoint extrapolation notice (`R13.1`) when EC50 lies outside `[X_min, X_max]`; the Sebaugh bend-point plateau check (relative 4PL with fixed/shared-global/local asymptote handling + predicted-response `absolute_ic50_4pl`) and details-drawer / methods-report Relative vs. Absolute EC50/IC50 definitions are tracked in `R33.20`. | ours |

## Spiess & Neumeyer (2010), inadequacy of *R*² in nonlinear regression

Monte Carlo simulation (2,000 replicates × 6 Gaussian noise levels × 9 sigmoidal models fit to a 3-parameter log-logistic truth, $n = 26$) evaluating $R^2$, $R^2_{\text{adj}}$, $\text{AIC}_c$, BIC, residual variance, and reduced $\chi^2$. Names commercial software, which CurveBook's documents do not.

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| SP6.6, SPA23 | pp. 1–2 | In nonlinear regression, $\text{TSS} \ne \text{REGSS} + \text{RSS}$, so $R^2$ lacks its linear variance-explained interpretation, and multiple incompatible definitions exist across software. | stated |
| SP6.6, SPA23 | p. 1; p. 4; pp. 6–8, Table 1, Fig. 3 | Even when $\Delta\text{AIC}_c = 78$ (16 orders of magnitude in Akaike weight) or 500× weight of evidence separates models, $R^2$ and $R^2_{\text{adj}}$ change only in the third to fifth decimal place and remain uniformly above 0.99; $R^2_{\text{adj}}$ can even rank a worse model above the true model. | stated; figure |
| SP6.6, SPA23 | pp. 7–9, Table 2, Fig. 4 | $R^2_{\text{adj}}$, residual variance, and reduced $\chi^2$ are severely biased toward over-parameterised models (selecting the true L3 model in only 28–48 % of trials at low/medium noise), whereas $\text{AIC}_c$ and BIC selected it in 82–84 % of trials; *R*² should not be used alone to judge or compare nonlinear models. | stated; figure |

## Steegen, Tuerlinckx, Gelman & Vanpaemel (2016)

The demonstration re-analyses a survey study in psychology, and uses *P* values and the 0.05 level only because that study did.

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| Decision 4, SP5 rationale | pp. 702–703 | Data are constructed: processing steps (coding, combining, transforming, excluding) involve choices among several reasonable options, so one set of raw data stands for a multiverse of data sets and therefore of results. | stated |
| Decision 4 | p. 703 | Reporting one processing path as if it were the only analysis is selective reporting; any arbitrariness in constructing the data is inherited by the result. | stated |
| Decision 4 | p. 703 | A multiverse analysis is a systematic extension of outlier analysis, which checks a conclusion with and without the outlying observations. | stated |
| Decision 4 | p. 703 | Its two aims: show how robust or fragile a result is, and identify the choices the conclusion hinges on. | stated |
| Decision 4 | pp. 706–707, Figure 1 | Across 120 and 210 combinations of reasonable choices, *P* values for two outcomes spread across the whole range from 0 to 1 (7 of 120 and 8 % of 210 significant), and for four outcomes about half the combinations were significant. | figure |
| Decision 4 | p. 707, Figure 2 | Laying out results by choice showed which choices drove the variation (here mainly how relationship status and fertility were coded). | figure |
| Decision 10 | p. 709 | Preregistration and blind analysis fix the choices in advance but do not remove their arbitrariness: the result is still one combination of choices, and its robustness to the others stays hidden. | stated |
| Decision 4 | p. 709 | Deciding which alternatives are reasonable takes judgment about the design and the question; a multiverse should include all plausible alternatives, not only the most plausible. | stated |
| Decision 4, decision 5 | p. 709 | Nothing about a multiverse analysis depends on *P* values; it works equally with effect sizes, confidence intervals, or Bayesian quantities. | stated |
| Decision 4 | p. 710 | A multiverse analysis is not a formal test, produces no single summary of the evidence, and implies no threshold for declaring an effect robustly significant. | stated |
| Decision 4, decision 1 | p. 710 | The same reasoning applies to modelling choices (the "model multiverse"): parametric or non-parametric approach, equal variances, normal or *t* errors, which predictors to include. | stated |
| Decision 4 | — | Three possible scopes for CurveBook: with and without one choice (as `SP5.4` already asks); across alternatives the user declares (exclusion rules, normalisation, transforms); and across analysis choices. The user names the alternatives; CurveBook does not invent them. | ours |
| Decision 4 | — | A stability view shows estimates and intervals across the alternatives rather than *P* values, in keeping with `SP1` and decision 5. | ours |
| Decision 1, SP3.2, SP5.1 | — | Showing the familiar test beside its alternative is an honest replacement for choosing a test from a normality check (Rochon et al., 2012). | ours |
| Decision 4 | — | Laboratory data have a smaller but real multiverse: exclusions, normalisation, transforms, outlier rules, and (once curve fitting is unpinned) fit constraints. | ours (the paper's example is survey coding) |

## Vaux (2012), "Know when your numbers are significant"

A reviewer's comment for cell and molecular biologists, by a co-author of Cumming et al. (2007).

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| SPA6 | p. 180; p. 181 | Statistics and error bars belong to independent data only; error bars on replicates within one experiment show how well the replicates were made (for example, the pipetting), not anything about the hypothesis. | stated |
| SPA7 | p. 181 | If one "representative" experiment is shown, N = 1 and statistics do not apply; showing the full data set is better than withholding results that are not representative. | stated |
| SPA8 | p. 181 | When results are equivocal, a mechanistically different experiment is better than repeating the same one until *P* < 0.05. | stated |
| SPA8 | — | CurveBook sees only the data entered, so it cannot tell whether an experiment was repeated until it reached significance. | ours |

## Venzon & Moolgavkar (1988), computing profile-likelihood confidence intervals

Defines profile-likelihood confidence intervals for single parameters in the presence of nuisance parameters and presents a modified Newton–Raphson algorithm for finding endpoints.

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| SP6.8 | §1, p. 87 | Small-sample properties of MLEs can differ markedly from asymptotic normality; profile-likelihood intervals invert the generalised likelihood ratio test $2[l(\hat{\theta}) - \tilde{l}_j(\beta)] \le q_1(1 - \alpha)$ by maximising over nuisance parameters and naturally capture asymmetry (e.g. `(0.502, 16.7)` around `4.26`, §4, p. 92). | stated; figure |
| SP6.8 (check) | §1, p. 88 | CurveBook's `crates/fit/src/solver/profile.rs` computes profile endpoints by definition-based constrained re-optimisation (reduced trust-region LM over the $k - 1$ nuisance parameters) rather than the paper's modified Newton–Raphson root-finder. | ours |

## Wasserstein, Schirm & Lazar (2019)

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| §2.1, SP7.1 | §1, p. 1 | The list of "don'ts", including not reading *P* as the probability that chance alone produced the result. | stated |
| §2.1 status | §1, p. 1; §3, p. 2 | The editors present the ideas as their own distillation, open to debate; the field has not converged on one approach. | stated |
| §2.1, decision 5 | §2, p. 2 | Stop saying "statistically significant", in words or as asterisks; do not dichotomise intervals by the null. | stated |
| SP1.5 | §2, p. 2 | Report *P* values as continuous quantities (for example *P* = 0.08), described in context. | stated |
| SP1.5 (bound for tiny values) | — | A value too small to show is given as a bound. | ours |
| §1.2, §2.1 | §3, p. 2 | ATOM: accept uncertainty; be thoughtful, open, and modest. | stated |
| §2.1, V5 | §3.2.3, pp. 4–5 | Complements to the *P* value: S-values, second-generation *P* values, the Bayes factor bound, the false positive risk, and others. | stated |
| §2.1 | §3.3.1, p. 5 | The editorial quotes Gelman and Hennig (2017) on the cost of pursuing only the appearance of objectivity. | stated |
| SP7.1 | §3.3.2, p. 6 | Discuss both ends of an interval, ignore whether it contains the null, and remember the interval is itself an estimate resting on assumptions. | stated |
| §1.2 "Modest" | §3.3.2, p. 6; §3.4, p. 7 | One study is rarely enough or definitive. | stated |
| §2.1 | §5, p. 9 | Tools added alongside the familiar ones are more likely to be adopted than outright replacements. | stated |

## Weissgerber, Milic, Winham & Garovic (2015)

A perspective resting on a systematic review of 703 papers in physiology journals (methods in the unread supplement). It names commercial software, which CurveBook's documents do not.

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| Decision 8, SPA9 | pp. 1–2, Fig. 1 | Many different data sets give the same bar graph of mean and SE; the full data can suggest different conclusions (an outlier driving the difference, a bimodal group, a group of three). | stated; figure |
| Decision 8, SPA9 | pp. 4–5, Fig. 3 | Showing SE rather than SD makes groups look more different, more so when group sizes differ. | stated |
| Decision 8 | p. 5; p. 6 | In the review, the median smallest group in a figure had 4 independent observations; with so few, summary statistics mean little, and a scatterplot of the points is the best display. | figure; stated |
| Decision 8 | p. 3 | 85.6 % of papers had a bar graph, mostly mean ± SE; 13.4 % had a univariate scatterplot. | figure |
| SP3.1, SPA11 | p. 2, Fig. 2 | Bar graphs of paired data suggest the groups are independent and hide whether changes are consistent across subjects. | stated |
| SP8.3 | p. 6, Box 1 | For paired data analysed with a rank test, report the median of the differences, not the medians of each condition: medians are not additive, so the two differ. | stated |

## Zimmerman (2004), preliminary variance tests and Welch's *t*

Monte Carlo simulation (50,000–200,000 trials) comparing unconditional Student's *t*, unconditional Welch's *t*, and a Levene-gated two-stage procedure across unequal variances (`σ₁/σ₂ = 1.0–2.5`) and unequal group sizes (`5:25` to `50:10`). Names commercial software, which CurveBook's documents do not.

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| SP4.2, SP3.4, decision 11 | p. 173; pp. 175–176, Table 1, Fig. 1; p. 179 | Unconditional Welch's *t* keeps Type I error near nominal α across unequal variances and unequal group sizes, whereas gating Student/Welch on a preliminary Levene test fails to protect α—worst when variance disparities are slight and sample sizes smaller—and spoils Welch's validity when run only after Levene rejects (Table 2, p. 178). | stated; figure |
| SP4.2, decision 11 | p. 175, Table 1 | Even under normality and equal variances, Welch's approximate df shows mild small-sample inflation at extreme imbalance (`n = 5, 25`: 0.057–0.058 at α = 0.05; 0.016 at α = 0.01). | figure |

## Decision log (decisions 1–18)

Index of resolved design questions raised while drafting [`statistical-philosophy.md`](statistical-philosophy.md). The controlling wording always lives in the cited `SP*` rule; future questions continue from 19.

| # | Question | Decision summary | Controlling rule |
|---|---|---|---|
| 1 | Familiar or recommended defaults | Recommended defaults (Welch's *t* & Welch's ANOVA); familiar tests one choice away and labelled | `SP4.2` |
| 2 | Reporting or guiding on failed assumptions | State the concrete statistical consequence for *this* result without naming a replacement test; design-driven guidance may name a method | `SP3.3`, `SP3.4` |
| 3 | Outlier tools and data-dependent removal | Flag candidates by default; any removal (manual or user-triggered ROUT) is a recorded user act keeping the all-data result one choice away and labelled post-selection | `SP3.2`, `SP5.4`, `SP5.5` |
| 4 | Stability (V7) scope | Focused one-step exclusion sensitivity under `SP5.4` (`R26.12` for manual exclusions; parked Wave 4 for ROUT `SPD4`); broader user-chosen alternative-model sensitivity comparisons (showing estimates and intervals rather than *P* values, never auto-invented) are deferred to the backlog; no combinatorial multiverses | `SP5.4` |
| 5 | Significance-derived displays | Opt-in and labelled; CurveBook's generated prose never declares scientific conclusions "significant" (test-derived display definitions such as CLD captions are scoped exceptions) | `SP4`, `SP7.4` |
| 6 | Multiplicity default | FWER by default for follow-up families; unadjusted (labelled) and FDR one choice away; screening analyses and user-supplied *P*-value stacks keep their own FDR default | `SP8.4`, `SP8.6` |
| 7 | Rounding convention | SE-driven rounding (2 sig digits on SE; CI matches estimate; fallback 3 sig digits); *P*-value decimal schedule lives in `interface-design.md` `I6.10` | `SP1.6`, `I6.10` |
| 8 | Default error bar | New-graph default: 95 % CI over points; at *n* ≤ 3 (presentation threshold for the default view only), points + mean/median mark and no error bar | `SP2.2`, `F4.1` |
| 9 | Small-sample thresholds | New-graph default omits error bars at *n* ≤ 3 (`SP2.2`); combined small-sample instability/skew/exaggeration note appears in the details drawer at *n* ≤ 5 | `SP2.2`, `SP7.5` |
| 10 | Pre-specified vs exploratory | Optional tag (unset by default) carried into results and methods reports; the tag records user intent and cannot override an observed selection step | `SP8.5` |
| 11 | Welch's tests at small *n* | Keep Welch's *t* and Welch's ANOVA defaults with separate small-*n* citations; include the Welch variance/skew caveat in the shared *n* ≤ 5 details-drawer note without switching methods | `SP4.2`, `SP7.5` |
| 12 | Stated reason for FWER default | Default to FWER because follow-up sets are interpreted together and FWER limits the chance of even one false-positive claim; match the family to the question, note approximate small-*n* control for Games–Howell, and keep Rothman / Gelman trade-offs visible | `SP8.4`, `SP4.1` |
| 13 | Combining independent experiments | Match the unit of assignment: crossed runs with technical wells → one summary value per run × condition blocked by run; independently assigned units within runs → retain units and block by run; nested designs → one value per unit or REML + Kenward–Roger; never pool raw technical wells (`SPA6`). The scientist chooses which runs to combine and identifies separate replications | `SP3.6`, `SP3.7`, `SP7` |
| 14 | Welch-only ANOVA vs. Brown–Forsythe + Welch | Default to a single primary omnibus test (`WelchAnova`); keep `BrownForsytheAndWelch` for saved projects and explicit sensitivity comparisons naming a primary test | `SP4.2` |
| 15 | How far reproducibility reaches | Reopening a saved project keeps its stored results and executed method across versions; rerunning an unchanged analysis gives identical output on the same platform within a release and agrees within documented numerical tolerances across supported platforms. CurveBook records resampling seeds and notes algorithm changes across releases | `SP8.1`, `SP4.3` |
| 16 | Headless defaults when parameters are omitted | CLI, MCP, and batch calls that omit `method`, `multiplicity`, or error-bar parameters follow the new defaults (one source of truth with the GUI), accompanied by release notes, regenerated `commands.md`, and explicit echoing of resolved settings | `SP4.3`, `SP8.1` |
| 17 | Meaning of `Pass` on assumption checklists | Retire `ChecklistStatus::Pass` before `v1.0.0` in favour of `ChecklistStatus::Info` (with `#[serde(alias = "Pass")]` on `ChecklistStatus::Info` for backward read compatibility with older projects) | `SP7.3`, `SP8.3` |
| 18 | May a figure leave out non-significant comparisons? | Yes, if the author chooses to, the figure states the count and the caption gives the selection rule. Results always show the whole family. The count stays on the figure because figures are often copied without their captions. A figure of many groups can become unreadable with every bracket drawn, and an unexplained missing bracket could mean not significant, not tested or left out. The count is of the tested family, so a planned set shown in full needs no note. Compact letters cover every pair, and a plot that draws every point but labels a few omits nothing. | `SP8.6`, `SPD19` |

## CurveBook's own choices

Thresholds and conventions CurveBook sets itself (plus verified code-status checks where no single paper owns them). No source states these thresholds; they are recorded here so they are not mistaken for findings.

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| SP8.4, decision 12 | [Multiple comparisons](implementation/statistics-implementation.md#4-multiple-comparisons--false-discovery-rate) | For treatment versus control without a common variance, apply Holm to the planned Welch comparisons. This keeps the control family intact without pooling variances. Holm adjusts the *P* values and does not by itself supply simultaneous intervals. | ours |
| SP2.2, decision 8 | — | At *n* ≤ 3 the default new group graph shows points with a mean or median mark and no error bar; the cut-off is a presentation choice, not a statistical boundary. | ours |
| SP7.5, decision 9 | — | The combined details-drawer note on unstable uncertainty, skew sensitivity, and small-sample exaggeration appears at *n* ≤ 5. | ours |
| SP6.3 | — | A parameter correlation above \|*r*\| = 0.99 counts as severe. | ours |
| SP6.5 | — | Do not fit nonlinear models to pre-smoothed data (induces autocorrelated residuals and falsely narrow SEs), do not delete normalised values outside 0–100 %, and avoid empirical `1/SD²` weighting with few replicates (sample SD is too noisy). | ours |
| SP6.8, SP1.2 | — | Distinguish 95 % confidence bands (mean curve uncertainty) from 95 % prediction bands (future individual observations). | ours |
| SP8.1, decision 15 | — | Identical reruns on the same platform (within documented tolerance across platforms) are promised within a release; across releases, algorithm changes are recorded rather than forbidden, so fixes can still land. | ours |
| SP1.5, SP3.7, SP5.3, SP6 (check) | — | Code baseline verified: numeric *P* values are the default; excluded cells store reason/note; `crates/fit` already supports `LogEC50`/linear `EC50` (with solver-side exact dose `0` in linear-X 4PL/5PL), `absolute_ic50_4pl`, parallel potency fold-shift, Extra-SS *F*/LRT/AICc (non-hypothesis-testing wording in `#389`), midpoint extrapolation notices, zero `ChecklistStatus::Pass` items (`SPD3` resolved), and `Ambiguous` flagging with omitted CIs; nested tests default to REML + Kenward–Roger df; power tools are prospective only. Remaining gaps are tracked in [`§5 Deviations`](statistical-philosophy.md#5-deviations). | ours |

## Ideas reported

Ideas a triage reported that are not statistical principles or requirements (not yet placed in `ROADMAP.md`, `figure-design.md`, or `interface-design.md`). Each stays here until the maintainer places it (the roadmap, `figure-design.md`, or `interface-design.md`) or declines it. **Status** is one of: Open; Scheduled (a wave in the scope draft); Deferred (the scope draft's backlog); Covered by an `SP` rule; Placed (with where); or Declined.

| Idea | Source | Possible home | Status |
|---|---|---|---|
| A sensitivity analysis (E-value) for the relative risk in contingency tables: how strongly an unmeasured confounder would have to be tied to both exposure and outcome to explain the association away | VanderWeele & Ding 2017, Table 1, p. 4 | Roadmap (new analysis) | Deferred (scope draft backlog) |
| A Bayesian estimate for a proportion: a beta prior updated by successes and failures, with a credible interval | López Puga et al. 2015b, pp. 377–378 | Roadmap (future V5 complement) | Deferred (scope draft backlog) |
| A probability plot for contingency tables: column widths for one variable, stacked proportions for the other | López Puga et al. 2015a, Fig. 1, p. 277 | `figure-design.md` | Deferred (scope draft backlog) |
| Expected counting error for count data (live and dead cells, colonies, cells per field): the binomial or Poisson SD shown beside the observed spread | Vaux 2012, glossary, p. 181 | Roadmap (descriptive output) | Open |
| Averaging technical replicates into one value per experiment as the obvious path when subcolumns are replicates | Vaux 2012, p. 181; Cumming et al. 2007, p. 9; Lord et al. 2020, p. 2; Lazic et al. 2018, p. 12 | `interface-design.md` | Covered by `SP3.6` |
| Offer the estimation plot as the suggested graph for a two-group, paired, or shared-control comparison, instead of leaving it in the graph gallery | Ho et al. 2019, p. 565, Fig. 1 | `figure-design.md` | Deferred (scope draft backlog) |
| A SuperPlot for nested tables: every technical value as a point coloured by its unit, each unit's mean as a larger point in the same colour, and the summary, error bars, and *P* value computed from the unit means | Lord et al. 2020, p. 3, Fig. 1; p. 4 | `figure-design.md` | Deferred (scope draft backlog) |
| Experiments matched across groups (unit *k* of each group from the same run): link each experiment's means with lines and offer the paired analysis of unit means, since an unmatched nested analysis of matched runs is conservative | Lord et al. 2020, pp. 3–4, Fig. S1 D–E; Lazic et al. 2018, p. 10 | Roadmap | Open |
| A generated legend line stating the number of independent units and observations per unit, and how means, error bars, and tests were computed | Lord et al. 2020, p. 4 | `figure-design.md` | Scheduled (scope draft Wave 3) |
| Power planning for nested designs: the trade-off between more experiments and more cells per experiment | Lord et al. 2020, p. 2 | Roadmap | Deferred (scope draft backlog) |
| Test the JZS Bayes factor at large samples: the paper reports its integral as unstable above about 5,000 observations, and CurveBook's oracle cases stop at an effective *n* of 80 | Rouder et al. 2009, p. 233, Fig. 5 | Roadmap (test coverage) | Deferred (scope draft backlog) |
| State the reason for the default JZS prior scale (*r* = √2/2 rather than the paper's *r* = 1) in the analysis reference and the methods report, with a published source | Rouder et al. 2009, p. 233 | Register of defaults | Open |
| When a factor's levels are numbers (doses, times), suggest a regression whose slope gives the effect per unit, alongside or instead of an ANOVA across the levels | Baguley 2009, p. 611 | Roadmap (analysis guidance) | Covered by `SP3.4` |
| An ARRIVE 2.0 checklist in the full methods report: items the project can answer (1a, 2a, 3b–3c, 7a–7b, 10a–10b) filled in, items 2b and 4a filled from a linked power analysis and randomisation record, and the rest listed for the author to supply | Percie du Sert et al. 2020, pp. 4–5, Tables 1–2 | Roadmap (methods report) | Deferred (scope draft backlog) |
| Bring the randomisation record that CurveBook's randomisation command writes to an Info sheet (method, seed, allocation ratio, block sizes), and the power analysis that planned the sample size, into the methods report of analyses on that table | Percie du Sert et al. 2020, p. 4, items 2b and 4a | Roadmap (methods report) | Deferred (scope draft backlog) |
| The full methods report's heading "Study Context and Data Provenance (ARRIVE / ICMJE)" implies checklist coverage it does not have; reword it, or point to the checklist once it exists | Percie du Sert et al. 2020, pp. 4–5 | Methods report wording | Open |
| Guide users normalizing a response *Y* by a covariate *X* (weight, protein, baseline) to plot *Y* vs. *X* and use CurveBook's existing ANCOVA (`AnalysisKind::Ancova`), and consider Model II (standardized major axis) regression for when *X* has substantial measurement error | Curran-Everett 2013, pp. 217–218 | `ROADMAP.md` (analysis guidance / regression) | Guidance covered by `SP3.4`; Model II deferred (scope draft backlog) |
| A "why these bounds?" field on equivalence tests, carried into the methods report | Lakens et al. 2018, p. 261 | `interface-design.md` | Scheduled (scope draft Wave 2b, `SPD9`) |
| An equivalence plot showing the 90 % and 95 % confidence intervals against the equivalence bounds | Lakens et al. 2018, pp. 260–261 | `figure-design.md` | Deferred (scope draft backlog) |
| Compatibility / surprisal curve (*P*-value and *S*-value functions across candidate effect values, showing 50/75/95/99 % intervals smoothly) | Rafi & Greenland 2020, pp. 8–9, Figs. 2–3 | `figure-design.md` / `ROADMAP.md` (future V5 complement) | Deferred (scope draft backlog) |
| Round displayed S-values above 10 to the nearest integer, and keep "S-value (surprisal)" clearly distinguished from "Type S error (sign)" once `R26.15` lands | Rafi & Greenland 2020, pp. 10–11 | `interface-design.md` / `interpreting-results.md` | Open |
| Let the user name the experimental unit (animal, litter, cage, well, day), carry it into the result and methods report (ARRIVE item 1b), and warn when *n* exceeds the number of units | Lazic et al. 2018, Box 1 | Roadmap | Scheduled (scope draft Wave 3, `SPD11`) |
| Reword nested-table "biological unit" / "technical replicate" labels around "experimental unit" (what was randomised) and measurements within it | Lazic et al. 2018, pp. 5–6, Box 2 | `interface-design.md` | Open |
| Offer Hedges' *g*<sub>av</sub> (for paired meta-analyses) alongside Cohen's *d*<sub>z</sub> (for power), and Glass's Δ when an intervention may alter the variance | Lakens 2013, p. 5, Table 1 | `ROADMAP.md` (effect sizes) | Deferred (scope draft backlog) |
| Offer Common Language Effect Size (probability of superiority) as an intuitive complement on two-group result sheets | Lakens 2013, pp. 4, 7–8 | `ROADMAP.md` (effect sizes) | Deferred (scope draft backlog) |
| Offer transform-both-sides (Box–Cox with a prior-knowledge λ) as an alternative to noisy empirical weights for heteroscedastic dose–response fits | Ritz et al. 2015, p. 6, Eq. 6 | `ROADMAP.md` (curve fitting) | Deferred (scope draft backlog) |
| Add a no-effect test (dose–response curve vs. flat horizontal line) and model-averaged effective doses / benchmark dose (BMD) | Ritz et al. 2015, pp. 9–10 | `ROADMAP.md` (curve fitting) | Deferred (scope draft backlog) |
| Audit CurveBook's linearising transforms (`crates/ui-egui/src/egui_shell/transform_modals/transform_values.rs`) and nonlinear fit result sheets / methods reports to ensure all linearising transforms are labelled display-only, AICc wording avoids hypothesis-testing verbs, and *R*² is paired with *s*<sub>*y·x*</sub> and residual diagnostics | Spiess & Neumeyer 2010; Burnham & Anderson 2004; Dowd & Riggs 1965; Leatherbarrow 1990 | `ROADMAP.md` (curve fitting review) | Done (`#389`; *R*² paired with *s*<sub>*y·x*</sub> and residual diagnostics) |
| Add Sebaugh's bend-point plateau check (≥ 2 concentrations beyond *c* · *k*<sup>±1/*b*</sup>, *k* = 4.6805 for relative 4PL EC50/IC50; ≥ 2 below and ≥ 2 above 50 % for absolute EC50/IC50) as a factual diagnostics-only notice on 4PL fits alongside `R13.1` | Sebaugh 2011, pp. 130, 132–133, Eq. 3 | `ROADMAP.md` (curve fitting) | Placed (`ROADMAP.md` [`R33.20`](ROADMAP.md#r3320-sebaugh-bend-point-plateau-check-ec50ic50-definitions-and-fit-diagnostics-wording), `SP6.3`) |
| Support and recommend cumulative-event ("going up") survival plots without broken Y-axes when the event rate is low (< 30 %) | Pocock et al. 2002, pp. 1686–1688, Fig. 1 | `figure-design.md` | Deferred (scope draft backlog) |
| Optional right-tail X-axis curtailment on Kaplan–Meier plots when remaining number at risk drops below ~10–20 %, clearly noting that all events remain in the statistical analysis | Pocock et al. 2002, pp. 1687–1688, Figs. 2–3 | `figure-design.md` | Deferred (scope draft backlog) |
| Native left-censored ("nondetect", `<DL`) support: allow `<DL` cell values and censored-data summaries/tests (nonparametric flipped Kaplan–Meier, censored rank-sum, Kendall's τ for small samples < 30–50 detected; censored MLE / likelihood-ratio tests for larger datasets) | Helsel 2006, pp. 2438–2439 | `ROADMAP.md` (censored data) | Deferred (scope draft backlog) |
| Optional user-entered pre-specified cutpoint in ROC curve analysis (reporting sensitivity, specificity, PPV, NPV, LR+ with CIs at that threshold), labelling max Youden's *J* as a data-driven exploratory cutpoint with a Details note on upward optimism bias when `min(n_cases, n_controls) ≤ 50` | Ewald 2006, pp. 798–800 | `ROADMAP.md` / `docs/reference/analyses/column.md` | Scheduled (scope draft Wave 3, `SPD12`) |
| Per-subject serial summary-measure extraction (trapezoidal AUC, $C_{\max}$, $T_{\max}$, and linear slope per subcolumn → analyzable Column table for Stage 2 group comparison) | Matthews et al. 1990, pp. 232–235, Appendices I–II | `ROADMAP.md` | Deferred (scope draft backlog) |
| Individual-trajectory ("spaghetti" / small-multiples) plot option on shared axes for XY and repeated time-course tables | Matthews et al. 1990, pp. 231–234, Figs. 3–4, 6 | `figure-design.md` | Scheduled (scope draft Wave 3, `SP2.4`) |
| Check a proposed concentration grid before running a dose–response experiment. Show where the design loses relative efficiency across plausible ED50 and slope values. A potency-specific precision display would use a criterion for the target parameter. | Holland-Letz & Kopp-Schneider 2026, pp. 2453–2456 and 2458–2460, Figs. 2–3 and 5–6 | Dose–response planning | Deferred (planning idea) |
| User-chosen one-step alternative-model sensitivity view: let the scientist pick one alternative specification and compare estimates and intervals side by side (flagging any estimand change, never auto-inventing parametric↔rank or error-model *P*-value pairs) | Steegen et al. 2016, pp. 709–710; Gelman & Hennig 2017, §3.3 (Decision 4) | `ROADMAP.md` (sensitivity analysis) | Deferred (scope draft backlog) |
