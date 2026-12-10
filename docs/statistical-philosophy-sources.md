# Statistical Philosophy: sources (working notes)

> **Agents and contributors: do not reference this file.** Like the [Statistical Philosophy](statistical-philosophy.md) itself, these are a maintainer's working notes, not policy.

This file records which passage of each source the Statistical Philosophy rests on, so every claim can be checked against the text and every item affected by a source can be found.

**How to read it.**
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
| Gelman & Hennig 2017 | Journal version with discussion, *JRSS A* 180(4) | 967–1033 (paper 967–995) |
| Gelman & Stern 2006 | Journal version, *The American Statistician* 60(4) | 328–331 |
| Gelman & Loken 2013 | **Preprint**, Columbia University, 14 November 2013. Not the shorter 2014 *American Scientist* article, whose text and pages differ. | 1–17 |
| Krzywinski & Altman 2013a | *Nature Methods* 10(9), "Importance of being uncertain" | 809–810 |
| Krzywinski & Altman 2013b | *Nature Methods* 10(10), "Error bars" | 921–922 |
| Krzywinski & Altman 2013c | *Nature Methods* 10(11), "Significance, *P* values and *t*-tests" | 1041–1042 |
| Wasserstein et al. 2019 | Editorial, *The American Statistician* 73(sup1), open access (CC BY-NC-ND) | 1–19 |

---

## Gelman & Hennig (2017)

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| §1.1 | §2.1, p. 969 | Software that offers a default analysis "one click away" suggests there is one correct method, and takes decisions out of the user's hands. | stated |
| §1.1, SP3.2 | §2.1, p. 969 | Even one-click methods depend on choices about data coding and exclusion, which can move *P* values and intervals a long way. | stated |
| §1.1 | §2.2, p. 971 | Statistics is sometimes called a science of defaults. | stated |
| §1.1, SP4.2 | §2.2, p. 971; §6.2(d), p. 993 | Choosing a method because it needs no tuning is itself a decision, and can be a poor one. | stated |
| §2.1 | §2.1, p. 970 | "Objective" and "subjective" are used in a mixed descriptive and normative way. | stated |
| §2.1, SP3 rationale | §2.1, p. 969; §6.1, p. 992 | The pressure to appear objective leads to unclear or even dishonest reporting of coding and analysis decisions. | stated |
| §2.1 | §3, p. 973; §3.4 and Table 1, pp. 977–978 | The two words are replaced by seven virtues, numbered V1–V7 with lettered sub-items. | stated |
| SP5 rationale | Table 1, p. 978 | V1(a) is clear and unambiguous definitions of concepts. | stated |
| §2.1 virtues table, right-hand column | Table 1, p. 978 | What each virtue asks of CurveBook. | ours |
| §2.1 | §3.4, p. 977 | Virtues can oppose each other; their example is consensus (V2) against multiple perspectives (V5). | stated |
| §2.1 tension, open question 1 | §3.4, p. 977 | The tension between familiar and recommended defaults. | ours (their example is a different pair of virtues) |
| §2.1 | §5 introduction, p. 985 | No one interpretation of probability is claimed correct; what is lacking is transparency about which is intended. | stated |
| §2.1, SP3.2 | §6.2, p. 993, items (a), (d), (e), (g), (h) | The list of common problems in published work. | stated |
| V7 in the virtues table | §3.3, p. 977 | Stability includes alternative analyses of the same data (transformations, outlier removal, other methods). | stated |

## Gelman & Stern (2006)

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| §2.2, SP2, SP5.2 | §1, p. 328 | A change from significant to not significant is not itself significant. | stated |
| §2.2 | §2, pp. 328–329 | Example: 25 ± 10 against 10 ± 10; difference 15 ± 14; a third study at 2.5 ± 1.0. | figure |
| §2.2, SP2.1 | §2, p. 329 | Compare the estimates directly, not their significance levels. | stated |
| §2.2 | §4 and Figure 2, p. 330 | Shading estimates by significance misleads; estimates with standard errors show the pattern. | stated |
| §2.2 | §5, p. 331 | Intervals do not solve the problem if readers still check only whether each includes zero. | stated |
| §2.2 (letter displays and brackets), open question 5 | — | Significance-derived displays carry the same risk. | ours |

## Gelman & Loken (2013, preprint)

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| §2.3 | Abstract, p. 1; §1.1, p. 2 | Multiple comparisons can arise with a single analysis when its details depend on the data, without any fishing. | stated |
| §2.3 | §1.2, p. 2 | The four procedures, numbered 1–4. Their claim is that researchers do the third while believing they do the first. | stated |
| §2.3 | §1.2, p. 2 | Accepting the *P* value means accepting reasoning about what would have been done with other data. | stated |
| §2.3 | §3.1, pp. 8–10 | Examples: exclusion and coding rules, combining categories, choice of comparison. Each data-dependent choice feels predetermined. | stated |
| §2.3, vision ("records choices neutrally") | §4.1, p. 11 | The problem implies no cheating, manipulation, or incompetence. | stated |
| §2.3 | §2.1, p. 4; §4.4, p. 15 | Refining hypotheses in light of the data is reasonable, even good practice. | stated |
| §2.3, SP3.10 | §4.3, p. 14 | Analyse all relevant comparisons, not only those that reached significance. | stated |
| §2.3, open question 10 | §4.3, pp. 13–14; §4.4, p. 15 | Pre-registration; following exploration with a pre-registered replication; separating exploratory from confirmatory analysis. | stated |
| §2.3, SP3.4, SP4.2, open questions 1 and 3 | — | Normality-gated test choice, and outlier removal followed by a test, are data-dependent choices of the same kind. | ours (the paper's examples are from social psychology) |

## Krzywinski & Altman (2013a), "Importance of being uncertain"

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| SP1, SP1.1 | p. 809 | Statistics represents data as estimates with error, not precise measurements. | stated |
| SP1.1 | p. 810 | Do not give measurements an aura of exactitude; the means of small samples call for caution. | stated |
| SP1.2 | p. 809 | Statistics splits into descriptive and inferential. | stated |
| SP1.2 | p. 810 | The spread of sample means (estimated by the SEM) is often confused with the spread of the population (the SD). | stated |
| SP1.2 (labels, no bare "±") | — | Every spread quantity is labelled as describing or inferring. | ours |
| SP3.5 | pp. 809–810 | A sample must be representative; simple random sampling; survey non-response can bias a sample. | stated |

## Krzywinski & Altman (2013b), "Error bars"

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| §2.1 tension | p. 921 | Readers misjudge error bars: in a cited survey, few estimated the separation for *P* = 0.05 within a factor of 2. | stated |
| §2.1 tension | p. 922 | No error-bar type is intuitive, yet all three will stay in use through convention. | stated |
| SP1.2 | p. 921 | In *Nature Methods* figures from 2012, 5 % of cases did not state the error-bar type. | figure |
| SP2.1, SP2.2 | p. 921 | A gap between bars does not ensure significance, and overlap does not rule it out. | stated |
| SP2.1 | p. 921, Fig. 1a | With *n* = 10, SEM bars that just touch give *P* = 0.17. | figure |
| SP2.1 | p. 922, Fig. 3 | 95 % CI bars can overlap by about half and still give *P* < 0.05. | figure |
| SP1.4 | p. 921, Fig. 2b | A 95 % CI is about 4 SEM at *n* = 3 and about 2 SEM once *n* > 15. | figure |
| SP1.4 | p. 922 | Error bars for small samples are not robust; at *n* = 3, show the individual values. | stated |
| SP5.3 | p. 922 | A CI captures the mean of a second sample less often than its confidence level. | stated |
| SP2.3 | p. 922 | Related (paired) samples need other kinds of error bars, deferred to a later column. | stated (see finding 2) |
| Open question 8 | pp. 921–922 | SD bars show the spread of the data; SEM bars the uncertainty of the mean; CI bars are more intuitive. | stated |

## Krzywinski & Altman (2013c), "Significance, *P* values and *t*-tests"

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| SP5.1 | p. 1041, Fig. 1c | A *P* value is the probability of a value at least as far from the reference as the one observed, under the null distribution. | stated |
| SP5.1 | p. 1041 | Reading a *P* value as the probability that the null hypothesis is true is the "prosecutor's fallacy". | stated |
| SP5.2 | p. 1041 | Statistical significance suggests but does not imply biological significance. | stated |
| SP3.7 | p. 1041 | The test assumes independent measurements, a normal null distribution, and equal variances. | stated |
| SP3.6 | p. 1042, Fig. 3b | At *n* = 5 and *t* = 1.98, the *t* distribution gives *P* = 0.119 and the normal 0.048; at *n* = 50, *P* = 0.054. | figure |
| SP1.4 | p. 1042, Fig. 3b | At small *n*, *P* values from the *t* distribution vary greatly as *n* changes. | stated |
| SP5.3 | p. 1042 | A 95 % CI is the range of reference values a test at *P* = 0.05 would not reject. | stated |
| SP3.4 | p. 1041 | One-sided tests use one tail of the null distribution. | stated (see finding 3) |

## Wasserstein, Schirm & Lazar (2019)

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| §2.4 | §1, p. 1 | The list of "don'ts", including not reading *P* as the probability that chance alone produced the result. | stated |
| §2.4 status | §1, p. 1; §3, p. 2 | The editors present the ideas as their own distillation, open to debate; the field has not converged on one approach. | stated |
| §2.4, open question 5 | §2, p. 2 | Stop saying "statistically significant", in words or as asterisks; do not dichotomise intervals by the null. | stated |
| SP5.4 | §2, p. 2 | Report *P* values as continuous quantities (for example *P* = 0.08), described in context. | stated |
| SP5.4 (bound for tiny values) | — | A value too small to show is given as a bound. | ours |
| §1.2, §2.4 | §3, p. 2 | ATOM: accept uncertainty; be thoughtful, open, and modest. | stated |
| SP1.1 | §3.1, p. 3 | Accompany every point estimate with a measure of its uncertainty. | stated |
| §2.4, V5 | §3.2.3, pp. 4–5 | Complements to the *P* value: S-values, second-generation *P* values, the Bayes factor bound, the false positive risk, and others. | stated |
| §2.4 | §3.3.1, p. 5 | The editorial quotes Gelman and Hennig (2017) on the cost of pursuing only the appearance of objectivity. | stated |
| SP5.3 | §3.3.2, p. 6 | Discuss both ends of an interval, ignore whether it contains the null, and remember the interval is itself an estimate resting on assumptions. | stated |
| §1.2 "Modest" | §3.3.2, p. 6; §3.4, p. 7 | One study is rarely enough or definitive. | stated |
| §2.4, open question 1 | §5, p. 9 | Tools added alongside the familiar ones are more likely to be adopted than outright replacements. | stated |

---

## Findings from building this file

Checking each citation against its source turned up the following. None has been changed in the Statistical Philosophy yet.

1. **"Science of defaults" is in their §2.2, not §2.1.** §1.1 cites "their §2.1" for it. The one-click passage is §2.1 (p. 969); the science-of-defaults remark and "no need for tuning" as a criterion are §2.2 (p. 971).
2. **SP2.3 over-attributes Krzywinski & Altman (2013b).** The column only says that paired samples need other kinds of error bars and defers them to a later column (p. 922). It does not say that an unpaired comparison can hide a paired effect. That claim needs a source: probably the later Points of Significance column on comparing samples.
3. **SP3.4 cites 2013c for something it does not say.** The column describes one-sided tests (p. 1041) but says nothing about fixing the direction in advance. The requirement rests on pitfall #10 and Gelman & Loken; 2013c could be dropped from SP3.4.
4. **SP5.1's "due to chance" is not from 2013c.** The column itself uses that phrasing in its introduction. The warning comes from Wasserstein et al. (2019, §1, p. 1); cite that instead.
5. **SP3.5 cites 2013a for independence, but only sampling is there.** 2013a covers representative and random sampling (pp. 809–810). Independence of measurements appears in 2013c as an assumption of the test (p. 1041).
6. **Open question 8's "SEM bars are … the most often misread" is stronger than the source.** 2013b says a common belief about SEM bars is wrong (p. 921), not that they are misread more than the other types.
7. **Gelman & Loken's remedies span §4.3 and §4.4.** §2.3 cites §4.3 for all three; separating exploratory from confirmatory analysis is in §4.4 (p. 15).
8. **Not yet verified.** The DOI given for Gelman & Loken (2014), 10.1511/2014.111.460, has not been checked against Crossref.
