# Figure aesthetics: sources (working notes)

> [!CAUTION]
> **DRAFT — DO NOT REFERENCE AS POLICY.**
> These are reading notes under active iteration. Do not implement changes from them.

This is the evidence ledger for [CurveBook figure aesthetics](figure-aesthetics.md). It records what each source says, the positions taken from them and ideas that belong elsewhere.

**Scope.** These notes cover how scientific figures look. Claims about statistics belong in [Statistical Philosophy](statistical-philosophy.md), claims about truthful and readable encoding in [Visualisation Philosophy](visualisation-philosophy.md), and claims about the application in [Design Philosophy](design-philosophy.md). Scientific accuracy takes precedence over everything recorded here ([section 1](figure-aesthetics.md#1-scientific-accuracy-comes-first)).

## Triage

The maintainer supplies the source. For each one, in chat and before any file is edited:

1. **Summarise** what it did in one paragraph.
2. **Give the lightest verdict that fits.**
   - **0** adds nothing new.
   - **1** strengthens a position or principle already here.
   - **2** adds a position or principle.
   - **3** belongs in another document.
   - **4** adds a foundation.
3. **State its limits:** who or what was studied, how, and how far that is from a scientific figure.
4. **Say whether it sharpens, challenges or extends** what is recorded, and whether it conflicts with scientific accuracy.
5. **Propose the ledger entries** and wait for approval.

Verdict 0 is a good result. Do not look for something to add.

## Recording claims

Follow the claim-table format of the [Visualisation Philosophy ledger](visualisation-philosophy-sources.md#maintaining-these-files): **Used in**, **Locator**, **Claim** and **Kind**. *Used in* names a question (`Q1`–`Q11`), decision or principle. Claims are paraphrases with a page or section. *Kind* is **stated**, **figure** or **ours**. Cite only sources listed under [Versions read](#versions-read).

Name the kind of source, because each supports a different sort of claim.

| Kind of source | What it can support |
|---|---|
| **Study** | What happened with the people, tasks and displays tested |
| **Craft** | What an experienced practitioner advises, and why |
| **Production** | What a journal, printer or screen requires |
| **Specimen** | What one published figure does. Describe it before judging it. Cite the article and figure number, and do not copy the image into the repository. |

## Versions read

| Key | Source kind | Version read | Coverage |
|---|---|---|---|
| Ajani et al. 2021 | Study (*n* = 24, mostly students) | Accepted manuscript, "Declutter and Focus: Empirically Evaluating Design Guidelines for Effective Data Communication", *IEEE TVCG*, <https://doi.org/10.1109/TVCG.2021.3068337>. **Verdict 3:** it concerns steering attention, and its passages are in the [visualisation ledger](visualisation-philosophy-sources.md#ajani-et-al-2021). It adds nothing here. | Read in full. Supplementary material not read. |
| Palmer, Schloss & Sammartino 2013 | Narrative review of preference research | Journal version, "Visual Aesthetics and Human Preference", *Annual Review of Psychology* 64, 77–107, <https://doi.org/10.1146/annurev-psych-120710-100504>. **Verdict 0:** it reviews what people prefer, and has nothing on graphs. | Read in full apart from the reference list |
| Tufte 2020 | Craft | Book, first printing, *Seeing with Fresh Eyes: Meaning, Space, Data, Truth*, Graphics Press, Cheshire, CT. Read as a scan with discoloured pages, so colour choices and pale tones could not be judged. **Verdict 2.** | Pages on grids, maps, edges, labels, annotation and showing data. The rest was skimmed. |

## Tufte (2020)

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| Decision 1 | pp. 22, 24–26, 32, 62 | Maps and scientists’ notebooks hold dense information clearly by drawing the supporting layers faintly beneath the content. A grid can stay strong enough to align things by and still be quiet enough to avoid clutter. | stated; figure |
| Decision 1 | p. 24 | Criticises a medical display because its strongest visual elements are grid bars, not data. | stated; figure |
| Decision 1 | pp. 24–25 | Clutter is therefore best judged by comparing strengths: supporting parts are visually stronger than the content they support. | ours |
| Q5 | p. 35 | A thin outline sharpens an edge and separates a shape from its background. It also changes how the fill colour appears. The examples are filled areas and maps, not plotted points. | stated; figure |
| Q5 | p. 35 | Where a fill encodes a value, an outline could therefore alter how that value is read. | ours |
| Q3, Q10 | p. 26 | Praises a set of small panels that each highlight one country, with all the others in grey behind it. | stated; figure |
| Q3, Q10 | p. 26 | Each country has its turn as the subject, so the grey context does not demote any of them. | ours |
| Q8 | pp. 62–63 | Place labels directly on the data, colour them like their lines and use size to show importance, as maps do. For groups of equal standing, keep the sizes equal (VP5.1). | stated; second sentence ours |
| Method | pp. 9, 12–13 | Compare a graphic side by side with a good map. Drawing on an account of software design, argues that disagreements of taste need concrete examples to discuss. | stated |
| Decision 1 | whole book | *Evidence boundary:* One designer’s judgement, argued through chosen examples. Nothing is tested. | ours |

## Passages already recorded elsewhere

These sources were triaged for the other philosophies. Their entries bear on the questions here but have not been re-triaged for appearance.

| Source | Where | Questions |
|---|---|---|
| Ajani et al. 2021 | [Visualisation ledger](visualisation-philosophy-sources.md#ajani-et-al-2021) | Q3 |
| Bateman et al. 2010 | [Visualisation ledger](visualisation-philosophy-sources.md#bateman-mandryk-gutwin-genest-mcdine--brooks-2010) | Q2, Q4 |
| Cleveland 1993 | [Visualisation ledger](visualisation-philosophy-sources.md#cleveland-1993) | Q5, Q7 |
| Franconeri et al. 2021 | [Visualisation ledger](visualisation-philosophy-sources.md#franconeri-padilla-shah-zacks--hullman-2021) | Q3, Q4 |
| Gelman & Unwin 2013 | [Visualisation ledger](visualisation-philosophy-sources.md#gelman--unwin-2013) | Q2, Q11 |
| Tufte 2001 | [Visualisation ledger](visualisation-philosophy-sources.md#tufte-2001) | Q4, Q6, Q7, Q8 |
| Wilke 2019 | [Visualisation ledger](visualisation-philosophy-sources.md#wilke-2019) | Q4, Q5, Q7, Q8, Q9 |
| Zeileis, Hornik & Murrell 2009 | [Visualisation ledger](visualisation-philosophy-sources.md#zeileis-hornik--murrell-2009) | Q9 |
| Miniukovich & De Angeli 2015 (interfaces) | [Design ledger](design-philosophy-sources.md#miniukovich--de-angeli-2015-computation-of-interface-aesthetics) | Q4, Q9 |
| Miniukovich & Marchese 2020 (webpages) | [Design ledger](design-philosophy-sources.md#miniukovich--marchese-2020-relationship-between-visual-complexity-and-aesthetics-of-webpages) | Q4 |
| Ngo, Teo & Byrne 2003 (interfaces) | [Design ledger](design-philosophy-sources.md#ngo-teo--byrne-2003-modelling-interface-aesthetics) | Q10 |
| Reinecke et al. 2013 (websites) | [Design ledger](design-philosophy-sources.md#reinecke-et-al-2013-quantification-of-perceived-visual-complexity-and-colorfulness) | Q4, Q9 |
| Rosenholtz, Li & Nakano 2007 | [Design ledger](design-philosophy-sources.md#rosenholtz-li--nakano-2007-measuring-visual-clutter) | Q3, Q4 |
| Tuch et al. 2012 (websites) | [Design ledger](design-philosophy-sources.md#tuch-et-al-2012-the-role-of-visual-complexity-and-prototypicality) | Q4, Q11 |

## Suggested reading

Suggestions only. A listing is no evidence for anything. The short references are for finding each source; check the details against the copy supplied. The questions say why a source was suggested, and may change once it is read. Remove a row when the source is triaged.

**Read first: craft.** What skilled people do and why.

| Source | Questions |
|---|---|
| Cleveland 1994, *The Elements of Graphing Data* (rev. ed.) | Q1, Q5, Q6, Q7 |
| Bringhurst, *The Elements of Typographic Style* | Q1, Q8 |
| Müller-Brockmann, *Grid Systems in Graphic Design* | Q1, Q10 |
| Wong 2011, *Points of View* columns on typography and layout | Q8, Q10 |
| Krzywinski & Wong 2013, *Points of View: Plotting Symbols* | Q5 |
| Published figures we admire, recorded as specimens | Q1 |

**Then: studies of seeing.** What the eye can separate, follow or notice.

| Source | Questions |
|---|---|
| Bartram & Stone 2011, *Whisper, Don’t Scream: Grids and Transparency* | Q5, Q6 |
| Li, Martens & van Wijk 2010, *A Model of Symbol Size Discrimination in Scatterplots* | Q5 |
| Burlinson, Subramanian & Goolkasian 2017, *Open vs. Closed Shapes* | Q5 |
| Talbot, Gerth & Hanrahan 2011, *Arc Length-Based Aspect Ratio Selection* | Q7 |
| Hegarty, Canham & Fabrikant 2010, *Thinking About the Weather* | Q3 |

**Low priority: studies of preference and its effects.** Read one only if a question turns on it.

| Source | Questions |
|---|---|
| Cawthon & Vande Moere 2007, *The Effect of Aesthetic on the Usability of Data Visualization* | Q2 |
| Lin & Thornton 2021, on graph beauty and trust in science, news and social media (preprint) | Q2 |
| Inbar, Tractinsky & Meyer 2007, *Minimalism in Information Visualization* | Q4, Q11 |
| Reber, Schwarz & Winkielman 2004, *Processing Fluency and Aesthetic Pleasure* | Q11 |
| Quispel, Maes & Schilperoord 2016, *Graph and Chart Aesthetics for Experts and Laymen in Design* | Q11 |
| Schloss & Palmer 2011, *Aesthetic Response to Color Combinations* | Q9 |
| Harrison, Reinecke & Chang 2015, *Infographic Aesthetics* | None now |
| He et al. 2022, *BeauVis* | None now |

## Decision log

Number decisions from 1 and never reuse a number.

| # | Question | Decision | Grounds and limits | Principles |
|---|---|---|---|---|
| 1 | Q4, Q6: how strong should supporting elements be? | Give every supporting element the least strength at which it still does its job. If it has no job, remove it. Nothing that supports the data should look stronger than the data. | Tufte 2020, pp. 22, 24–26, 32, 62. Agrees with Tufte 2001 (muted grids, pp. 112–116; heavier data lines, pp. 184–186) and Wilke 2019 (Ch. 23, removing too much leaves points floating). All are craft judgements. *Strongest objection:* making things fainter can become an excuse to keep everything, and faint lines can vanish in print. Check the figure at final size. | None yet |

## Ideas reported

None yet. Record ideas that belong in another document, with the source and the target.

| Idea | Source | Target | Status |
|---|---|---|---|
