# Design Philosophy: sources (working notes)

> **Evidence ledger.** The adopted [Design Philosophy (User Experience)](design-philosophy.md) defines the framing and principles. This companion records their sources, the decision history, CurveBook's own choices, and triaged ideas, following the format of [`statistical-philosophy-sources.md`](statistical-philosophy-sources.md).

**Scope boundary.** These notes cover the **user experience** (desktop interface, navigation, workflows, feedback and accessibility), starting with menu organisation and command discovery. Use the actual tasks of finding, understanding and repeating commands to judge the applicability of a source. Claims about **graphs, figures, plot encodings and chart layouts** belong in [Visualisation Philosophy](visualisation-philosophy.md); route them to [Figure Design](figure-design.md) under verdict 3 so UX and visualisation do not get muddled.

## Maintaining these files

- **File split:** [`design-philosophy.md`](design-philosophy.md) holds the philosophy, foundations, principles (`DP*`), and known deviations (`DPD*`). [`design-philosophy-scope.md`](design-philosophy-scope.md) maps adopted principles to phased [`ROADMAP.md` (`R36`)](ROADMAP.md#design-philosophy-follow-ups-r36) waves and the deferred backlog, while concrete visual/chrome defects were tracked under [`R10.65`](ROADMAP.md#r1065-gui-polish-backlog-from-the-screenshot-loop) (completed and its working inbox retired to git history; the drafting-time working log was retired on adoption). This file holds maintenance rules, versions read, page/section-level claim locators (`stated`, `figure`, or `ours`), the decision log, CurveBook's own thresholds/conventions, and ideas reported during triage.
- **Strength:** **MUST**, **SHOULD**, and **MAY** follow RFC 2119 / RFC 8174, as in [`design-language.md`](design-language.md#how-to-read-this-spec).
- **Sources first:** Record the passage here before writing the rule or decision it supports. Cite only sources listed as read; page/chapter/section locators and worked figures live here rather than cluttering the main file (keep main-text citations to at most ~3 key sources per rule).
- **Triage each paper:** Give a single-paragraph résumé of the paper before providing the triage, then pick the lightest verdict: (0) adds nothing new (record only in `Versions read`); (1) strengthens an existing rule, decision, or practice entry; (2) adds a rule or practice entry; (3) belongs elsewhere (`figure-design.md`, `interface-design.md`, `design-language.md`, `ROADMAP.md`, or `docs/reference/`); or (4) adds a foundation. Note whether the paper sharpens, challenges, or extends a position. Triage MUST always present the agent's full proposal for the user to approve first — **never edit files without explicit user approval.**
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
| Alameer, Mahajan & Halfond 2016 | Automated testing evaluation (54 web apps) | *Proceedings of IEEE ICST 2016*, "Detecting and Localizing Internationalization Presentation Failures in Web Applications", <https://doi.org/10.1109/ICST.2016.36>. Read in full apart from the reference list. **Verdict 3/1** (primarily testing/engineering for `localization.md` / `Ideas reported`; light ledger confirmation for `DP3`). | pp. 202–212 (Figs. 1–8, Tables I–II) |
| Ango 2023 (Flexoki) | Practitioner craft | Steph Ango, *Flexoki — An inky color scheme for prose and code*, <https://stephango.com/flexoki> (MIT licence, `github.com/kepano/flexoki`). **Verdict 3 referral** to `design-language.md` §2 (`design-philosophy.md` stays palette-agnostic). | OKLab perceptual scaling, inky muted accents, light/dark ramp |
| Apple HIG: Feedback | Platform guideline | Apple Developer Documentation, *Human Interface Guidelines: Feedback*, <https://developer.apple.com/design/human-interface-guidelines/feedback>. Living web doc; checked 2026-12-13. Paired with Windows Fluent & GNOME HIG. | Best practices, status integration, alerts |
| Apple HIG: Motion | Platform guideline | Apple Developer Documentation, *Human Interface Guidelines: Motion*, <https://developer.apple.com/design/human-interface-guidelines/motion>. Living web doc; checked 2026-12-13. Paired with Windows Fluent & GNOME HIG. | Best practices, providing feedback, Reduce Motion |
| Beaudouin-Lafon 2000 | Theoretical interaction model + prototype | *Proceedings of CHI 2000*, "Instrumental Interaction: An Interaction Model for Designing Post-WIMP User Interfaces", pp. 446–453 (author PDF pp. 1–8). Read in full apart from the reference list. | pp. 1–8 (Figs. 1–3, Tables 1–2) |
| Berlage 1994 | Systems/architecture design (GINA framework) | Journal version, *ACM TOCHI* 1(3), "A Selective Undo Mechanism for Graphical User Interfaces Based on Command Objects", <https://doi.org/10.1145/196699.196703>. Read in full apart from the reference list. | pp. 269–294 (Figs. 1–10) |
| Broman & Woo 2017 | Practitioner guidelines / tutorial | Accepted manuscript, *The American Statistician* 72(1) (2018), "Data organization in spreadsheets", <https://doi.org/10.1080/00031305.2017.1375989>. Read in full apart from the reference list. | pp. 1–20 (Figs. 1–11, Table 1) |
| Carroll & Carrithers 1984 | Controlled observational study (n = 12, 2 h) | Journal version, *Communications of the ACM* 27(8), "Training Wheels in a User Interface", <https://doi.org/10.1145/358198.358218>. Read in full apart from the reference list. | pp. 800–806 (Table I) |
| Carter 1982 | Empirical study (3 experiments, n = 176, 11,520 searches) | Journal version, *Journal of Experimental Psychology: Human Perception and Performance* 8(1), "Visual Search With Color", <https://doi.org/10.1037/0096-1523.8.1.127>. Read in full apart from the reference list. | pp. 127–136 (Fig. 1, Tables 1–4) |
| Chernev, Böckenholt & Goodman 2015 | Conceptual review + 3-level meta-regression (99 obs., 53 studies, n = 7,202) | Journal version, *Journal of Consumer Psychology* 25(2), "Choice overload: A conceptual review and meta-analysis", <https://doi.org/10.1016/j.jcps.2014.08.002>. Read in full apart from the reference list. | pp. 333–358 (Figs. 1–5, Tables 1–2) |
| Christ 1975 | Quantitative literature review (42 studies, 1952–1973) | Journal version, *Human Factors* 17(6), "Review and Analysis of Color Coding Research for Visual Displays", <https://doi.org/10.1177/001872087501700602>. Read in full apart from the reference list. | pp. 542–570 (Figs. 1–12, Table 1, Appendix A) |
| Ciolfi Felice et al. 2016 | Interviews (n = 12) + 2×2 study (n = 12) + observation (n = 6) | *Proceedings of UIST ’16*, "Beyond Snapping: Persistent, Tweakable Alignment and Distribution with StickyLines", <https://doi.org/10.1145/2984511.2984577>. Read in full apart from the reference list. | pp. 133–144 (Figs. 1–9) |
| Cleveland & McGill 1984 | Empirical study | Journal version, *JASA* 79(387), <https://doi.org/10.1080/01621459.1984.10478080>. **Verdict 3 referral** to Visualisation Philosophy / `figure-design.md`. | pp. 531–554 (§4.2, §4.5, §§5.1–5.2, §6, Figs. 16, 24–28) |
| Cockburn et al. 2007 | Empirical study (calibration n = 8, evaluation n = 18) | *Proceedings of CHI ’07*, "A Predictive Model of Menu Performance", <https://ir.canterbury.ac.nz/items/fd5ec0a7-03bf-4b08-a1a9-ba211be3d837/full> (pp. 627–636; author PDF pp. 1–10). Read in full apart from the reference list. | pp. 627–636 (Eqs. 1–9, Figs. 1–4) |
| Cockburn, Gutwin, Scarr & Malacria 2014 | Narrative survey (human factors + HCI) | Journal version, *ACM Computing Surveys* 47(2), Article 31, "Supporting Novice to Expert Transitions in User Interfaces", <https://doi.org/10.1145/2659796>. Read in full apart from the reference list. | pp. 31:1–31:30 (Figs. 1–11) |
| Davies & Beeharee 2012 | Empirical study (2 mobile experiments, n = 29) | *Proceedings of CHI 2012*, "The Case of the Missed Icon: Change Blindness on Mobile Devices", <https://doi.org/10.1145/2208516.2208606>. Read in full apart from the reference list. | pp. 1451–1460 (Figs. 1–10) |
| Deng & Liu 2025 | Empirical study (eye-tracking, n = 20) | Journal version, *Ergonomics* 68(11), "The effects of layout types, visual features and text labels on icon visual search performance", <https://doi.org/10.1080/00140139.2024.2440767> (published online Dec 2024). Read in full apart from the reference list. | pp. 1863–1881 (Figs. 1–9, Tables 1–8) |
| Findlater & McGrenere 2004 | Empirical study (3×3 within-subjects, n = 27) | *Proceedings of CHI ’04*, "A Comparison of Static, Adaptive, and Adaptable Menus", <https://www.cs.ubc.ca/labs/edapt/papers/findlater2004.pdf>. Read in full apart from the reference list. | pp. 89–96 (Figs. 1–5, Tables 1–3) |
| Findlater & McGrenere 2007 | Controlled between-subjects study (n = 30) | *Proceedings of INTERACT 2007*, LNCS 4662 Part I, "Evaluating Reduced-Functionality Interfaces According to Feature Findability and Awareness", <https://doi.org/10.1007/978-3-540-74796-3_59>. Read in full apart from the reference list. | pp. 592–605 (Figs. 1–4, Tables 1–2) |
| Freiberg 2023 | Practitioner essay | Rauno Freiberg, *Invisible Details of Interaction Design* (July 2023), <https://rauno.me/craft/interaction-design>. Cites Fitts 1954 and Goodman et al. 2011. Touch/mobile sections out of scope. | Metaphors, Swipe/Responsive Gestures, Frequency & Novelty, Fitts's Law, Scrolling |
| Furnas, Landauer, Gomez & Dumais 1987 | Empirical elicitation + simulation (5 domains, n = 24–337) | Journal version, *Communications of the ACM* 30(11), "The Vocabulary Problem in Human-System Communication", <https://doi.org/10.1145/32206.32212>. Read in full apart from the reference list. | pp. 964–971 (Figs. 1–2, Results Tables I–VI) |
| GNOME HIG: Feedback & Motion | Platform guideline | GNOME Developer Documentation, *Human Interface Guidelines: Feedback* (<https://developer.gnome.org/hig/patterns/feedback.html>, covering Banners, Toasts, Dialogs) and motion/reduced-motion guidance. Living web doc; checked 2026-12-15. | Banners, toasts with Undo, alert vs. action dialogs, functional motion |
| Green & Petre 1996 | Analytical framework | Author manuscript ([CiteSeerX](https://citeseerx.ist.psu.edu/document?doi=ad745bd2f3147f486f4b447fa80a3d32d75f599a&repid=rep1&type=pdf)); published article *JVLC* 7(2), <https://doi.org/10.1006/jvlc.1996.0009>. | "Hidden Dependencies" and "Visibility" sections |
| Grossman, Dragicevic & Balakrishnan 2007 | Empirical study (pilot + experiment) | *Proceedings of CHI 2007*, "Strategies for Accelerating On-line Learning of Hotkeys", <https://doi.org/10.1145/1240624.1240865>. Read in full apart from the reference list. | pp. 1591–1600 (Figs. 1–7) |
| Grudin 1989 | Critical analysis / design synthesis | Journal version, *Communications of the ACM* 32(10), "The Case Against User Interface Consistency", <https://doi.org/10.1145/67933.67934>. Read in full apart from the reference list. | pp. 1164–1173 (Figs. 1–4) |
| Guo 2018 | Qualitative international survey (n = 840, 86 countries, 74 languages) | *Proceedings of CHI 2018*, Paper 396, "Non-Native English Speakers Learning Computer Programming: Barriers, Desires, and Design Opportunities", <https://doi.org/10.1145/3173574.3173970>. Read in full apart from the reference list. | pp. 1–14 (Fig. 1, Tables 1–5) |
| Head et al. 2021 | Formative (n = 9), 4 pilots (n = 24), within-subjects study (n = 27) | *Proceedings of CHI 2021*, "Augmenting Scientific Papers with Just-in-Time, Position-Sensitive Definitions of Terms and Symbols" (*ScholarPhi*), <https://doi.org/10.1145/3411764.3445648>. Read in full apart from the reference list. | pp. 1–18 (Figs. 1–8, Tables 1–2, Appendix A) |
| Hutchins, Hollan & Norman 1985 | Foundational cognitive framework | Journal version, *Human–Computer Interaction* 1(4), "Direct Manipulation Interfaces", <https://doi.org/10.1207/s15327051hci0104_2>. Read in full apart from the reference list. | pp. 311–338 (Figs. 1–7) |
| Jun, Seo, Heer & Just 2022 | System design + 3 qualitative case studies (2 h each) | *Proceedings of CHI 2022*, "Tisane: Authoring Statistical Models via Formal Reasoning from Conceptual and Data Relationships", <https://doi.org/10.1145/3491102.3501888>. Read in full apart from the reference list. | pp. 1–16 (Figs. 1–5, Table 1) |
| Kandel et al. 2012 | Semi-structured interview study (n = 35, 25 orgs) | Journal version, *IEEE TVCG* 18(12), "Enterprise Data Analysis and Visualization: An Interview Study", <https://doi.org/10.1109/TVCG.2012.219>. Read in full apart from the reference list. | pp. 2917–2926 (Fig. 1) |
| Kulesza et al. 2013 | Qualitative 4-treatment study (n = 17 non-CS adults) | *Proceedings of IEEE VL/HCC 2013*, "Too Much, Too Little, or Just Right? Ways Explanations Impact End Users' Mental Models", <https://doi.org/10.1109/VLHCC.2013.6645235>. Read in full apart from the reference list. | pp. 3–10 (Figs. 1–14, Tables I–II) |
| Larson & Czerwinski 1998 | Empirical study (within-subjects, n = 19) | *Proceedings of CHI ’98*, "Web Page Design: Implications of Memory, Structure and Scent for Information Retrieval", <https://www.microsoft.com/en-us/research/wp-content/uploads/2016/12/chi98_webdesign.pdf>. Read in full apart from the reference list. | pp. 25–32 (Fig. 1, Tables 1–3, Appendices A–B) |
| Liu, Boukhelifa & Eagan 2020 | Semi-structured interview study (n = 12) + framework | Journal version, *IEEE TVCG* 26(1), "Understanding the Role of Alternatives in Data Analysis Practices", <https://doi.org/10.1109/TVCG.2019.2934593>. Read in full apart from the reference list. | pp. 66–76 (Figs. 1–3, Tables 1–3) |
| Maudet et al. 2017 | Interviews (n = 12) + technology probes (n = 12) | *Proceedings of CHI 2017*, "Beyond Grids: Interactive Graphical Substrates to Structure Digital Layout", <https://doi.org/10.1145/3025453.3025718>. Read in full apart from the reference list. **Verdict 3** (`Ideas reported` for Layout templates). | pp. 5053–5064 (Figs. 1–9) |
| McCrickard et al. 2003 | Empirical study (2 dual-task experiments, n = 70 + 91) | Journal version, *International Journal of Human–Computer Studies* 58(5), "Establishing tradeoffs that leverage attention for utility: empirically evaluating information display in notification systems", <https://doi.org/10.1016/S1071-5819(03)00022-3>. Read in full apart from the reference list. **Verdict 0** (cycling news/stock ticker animations do not transfer to static desktop hint bars; IRC interruption/reaction/comprehension framing aligns with `DP4`). | pp. 547–582 (Figs. 1–12, Tables 1–2) |
| McDougall, de Bruijn & Curry 2000 | Empirical study (5 experiments, 72 icons) | Journal version, *Journal of Experimental Psychology: Applied* 6(4), "Exploring the Effects of Icon Characteristics on User Performance: The Role of Icon Concreteness, Complexity, and Distinctiveness", <https://doi.org/10.1037/1076-898X.6.4.291>. Read in full apart from the reference list. | pp. 291–306 (Figs. 1–8, Tables 1–3, Appendix) |
| McGrenere & Moore 2000 | Mixed-methods study (n = 53) | *Proceedings of Graphics Interface 2000*, "Are We All in the Same 'Bloat'?", <https://graphicsinterface.org/wp-content/uploads/gi2000-25.pdf>. Read in full apart from the reference list. | pp. 187–196 (Figs. 1–6, Tables 1–4) |
| McNamara 2018 | Conceptual synthesis / position paper | Preprint `arXiv:1610.00985v2` (June 2018; published *The American Statistician* 73(4), 2019), "Key attributes of a modern statistical computing tool". Read in full apart from the reference list. | pp. 1–22 (Table 1, §§1–11) |
| Miniukovich & De Angeli 2015 | Empirical study (2 studies, 600 GUIs) | *Proceedings of CHI 2015*, "Computation of Interface Aesthetics", <https://doi.org/10.1145/2702123.2702575>. Read in full apart from the reference list. | pp. 1163–1172 (Figs. 1–2, Tables 1–11) |
| Miniukovich & Marchese 2020 | Empirical study (1,506 webpages) | *Proceedings of CHI 2020*, Paper 475, "Relationship Between Visual Complexity and Aesthetics of Webpages", <https://doi.org/10.1145/3313831.3376602>. Read in full apart from the reference list. | pp. 1–12 (Figs. 1–6, Tables 1–12) |
| Ngo, Teo & Byrne 2003 | Theoretical model + small rating study | Journal version, *Information Sciences* 152, "Modelling interface aesthetics", <https://doi.org/10.1016/S0020-0255(02)00404-8>. Read in full apart from the reference list. | pp. 25–46 (Figs. 1–5, Tables 1–4) |
| Norman 1983 | Analytical framework / design rules | Journal version, *Communications of the ACM* 26(4), "Design Rules Based on Analyses of Human Error", <https://doi.org/10.1145/2163.358092>. Read in full apart from the reference list. | pp. 254–258 (Table I) |
| Palmer 1992 | Phenomenological perception study | Journal version, *Cognitive Psychology* 24(3), "Common Region: A New Principle of Perceptual Grouping", <https://doi.org/10.1016/0010-0285(92)90014-S>. Read in full apart from the reference list. | pp. 436–447 (Figs. 1–7) |
| Parnin & DeLine 2010 | Survey (n = 371 + 43) + within-subjects lab study (n = 14) | *Proceedings of CHI 2010*, "Evaluating Cues for Resuming Interrupted Programming Tasks", <https://doi.org/10.1145/1753326.1753342>. Read in full apart from the reference list. | pp. 93–102 (Figs. 1–3, Tables 1–4) |
| Parush, Nadir & Shtub 1998 | Empirical study (2×2×2×2 factorial) | Journal version, *International Journal of Human–Computer Interaction* 10(4), "Evaluating the Layout of Graphical User Interface Screens: Validation of a Numerical Computerized Model", <https://doi.org/10.1207/s15327590ijhc1004_3>. Read in full apart from the reference list. | pp. 343–360 (Figs. 1–4, Tables 1–4) |
| Piepenbrock et al. 2013 | Empirical study (2×2 between-subjects, n = 169) | Journal version, *Ergonomics* 56(7), "Positive display polarity is advantageous for both younger and older adults", <https://doi.org/10.1080/00140139.2013.790485>. Read in full apart from the reference list. | pp. 1116–1124 (Figs. 1–3, Notes 1–3) |
| Power et al. 2012 | Empirical evaluation (32 blind users, 16 sites, 1,383 problems) | *Proceedings of CHI 2012*, "Guidelines are Only Half of the Story: Accessibility Problems Encountered by Blind Users on the Web", <https://doi.org/10.1145/2207676.2207736>. Read in full apart from the reference list. | pp. 433–442 (Figs. 1–5, Tables 1–3) |
| Raissi et al. 2020 | Interviews (n = 6 + 2) + controlled lab study (n = 54, 134,784 selections) | *Proceedings of CHI 2020*, Paper 411, "Retroactive Transfer Phenomena in Alternating User Interfaces", <https://doi.org/10.1145/3313831.3376538>. Read in full apart from the reference list. | pp. 1–14 (Figs. 1–5, Tables 1–2) |
| Reinecke et al. 2013 | Empirical study (3 online experiments, n = 548, 450 sites) | *Proceedings of CHI 2013*, "Predicting Users' First Impressions of Website Aesthetics with a Quantification of Perceived Visual Complexity and Colorfulness", <https://doi.org/10.1145/2470654.2481281>. Read in full apart from the reference list. | pp. 2049–2058 (Figs. 1–5, Tables 1–3) |
| Rosenholtz, Li & Nakano 2007 | Psychophysical study + computational models (3 experiments) | Journal version, *Journal of Vision* 7(2):17, "Measuring visual clutter", <https://doi.org/10.1167/7.2.17>. Read in full apart from the reference list. | pp. 1–22 (Figs. 1–14, Table 1) |
| Rule, Tabard & Hollan 2018 | Mixed-methods (1.23M GitHub notebooks, 145 academic notebooks, 15 interviews) | *Proceedings of CHI 2018*, "Exploration and Explanation in Computational Notebooks", <https://doi.org/10.1145/3173574.3173606> (author draft, Dec 29, 2017). Read in full apart from the reference list. | pp. 1–12 (Figs. 1–2, Tables 1–2) |
| Scarr, Cockburn, Gutwin & Bunt 2012 | Empirical study (4 studies + model) | *Proceedings of CHI 2012*, "Improving Command Selection with CommandMaps", <https://doi.org/10.1145/2207676.2207713>. Read in full apart from the reference list. | pp. 257–266 (Figs. 1–7, Table 1) |
| Schaadhardt, Hiniker & Wobbrock 2021 | Mixed-methods study (15 blind users; 12 interviews + 12 usability tests, 258 tasks) | *Proceedings of CHI 2021*, "Understanding Blind Screen-Reader Users' Experiences of Digital Artboards", <https://doi.org/10.1145/3411764.3445242>. Read in full apart from the reference list. | pp. 1–19 (Figs. 1–12, Table 1) |
| Seckler et al. 2014 | Empirical study (eye-tracking, n = 65 + 14 experts) | *Proceedings of CHI 2014*, "Designing Usable Web Forms – Empirical Evaluation of Web Form Improvement Guidelines", <https://doi.org/10.1145/2556288.2557265>. Read in full apart from the reference list. | pp. 1275–1284 (Figs. 1–4, Tables 1–10) |
| Sellen, Kurtenbach & Buxton 1992 | Empirical study (2 experiments) | Journal version, *Human–Computer Interaction* 7(2), "The Prevention of Mode Errors Through Sensory Feedback", <https://doi.org/10.1207/s15327051hci0702_1>. Read in full apart from the reference list. | pp. 141–164 (Figs. 1–8) |
| Singley & Anderson 1985 | Longitudinal empirical study (6 days, n = 24, ~500,000 keystrokes) | Journal version, *International Journal of Man–Machine Studies* 22(4), "The transfer of text-editing skill", <https://doi.org/10.1016/S0020-7373(85)80047-X>. Read in full apart from the reference list. | pp. 403–423 (Figs. 1–12, Tables 1–3) |
| Terry & Mynatt 2002 | Interaction-design & prototype paper (no formal evaluation) | *Proceedings of UIST ’02* (CHI Letters 4(2)), "Side Views: Persistent, On-Demand Previews for Open-Ended Tasks", pp. 71–80. Read in full apart from the reference list. | pp. 71–80 (Figs. 1–8) |
| Trafton et al. 2003 | Empirical lab study (between-subjects, n = 17) | Journal version, *International Journal of Human–Computer Studies* 58(5), "Preparing to resume an interrupted task: effects of prospective goal encoding and retrospective rehearsal", <https://doi.org/10.1016/S1071-5819(03)00023-5>. Read in full apart from the reference list. | pp. 583–603 (Figs. 1–6, Tables 1–3) |
| Tuch et al. 2012 | Empirical study (2 studies, n = 59 + 82) | Journal version, *International Journal of Human–Computer Studies* 70(11), "The role of visual complexity and prototypicality regarding first impression of websites: Working towards understanding aesthetic judgments", <https://doi.org/10.1016/j.ijhcs.2012.06.003>. Read in full apart from the reference list. | pp. 794–811 (Figs. 1–6, Tables 1–6) |
| Tullis 1983 | Literature review / analytical framework | Journal version, *Human Factors* 25(6), "The Formatting of Alphanumeric Displays: A Review and Analysis", <https://doi.org/10.1177/001872088302500604>. Read in full apart from the reference list. | pp. 657–682 (Figs. 1–14, Table 1) |
| Uddin & Gutwin 2021 | Qualitative interview + sketching/pointing study (n = 20, 4 desktop GUIs) | *Proceedings of CHI 2021*, "The Image of the Interface: How People Use Landmarks to Develop Spatial Memory of Commands in Graphical Interfaces", <https://doi.org/10.1145/3411764.3445050>. Read in full apart from the reference list. | pp. 1–17 (Figs. 1–9, Tables 1–4) |
| van Nimwegen et al. 2006 | Empirical study | *Proceedings of CHI 2006*, "The Paradox of the Assisted User: Guidance can be Counterproductive", <https://doi.org/10.1145/1124772.1124908>. Read in full apart from the reference list. | pp. 917–926 (Figs. 1–2, Tables 1–3) |
| W3C i18n: Text size in translation | Standards guideline | W3C Internationalization Activity (Richard Ishida), *Text size in translation*, <https://www.w3.org/International/articles/article-text-size/> (citing IBM *Guidelines to design global solutions*). Checked 2026-12-15. | Short-string expansion table, script height, fluid layouts |
| Wacharamanotham et al. 2015 | System design + AB/BA crossover study (n = 34) | *Proceedings of CHI 2015*, "Statsplorer: Guiding Novices in Statistical Analysis", <https://doi.org/10.1145/2702123.2702347>. Read in full apart from the reference list. | pp. 2693–2702 (Figs. 1–7, Tables 1–4) |
| Weissgerber et al. 2015 | Perspective | *PLoS Biology* 13(4), e1002128, <https://doi.org/10.1371/journal.pbio.1002128>. **Verdict 3 referral** to Visualisation Philosophy / `figure-design.md`. | Figs. 1–2 |
| Wiedenbeck 1999 | Empirical study (n = 60, 3 sessions) | Journal version, *Behaviour & Information Technology* 18(2), "The use of icons and labels in an end user application program: an empirical study of learning and retention", <https://doi.org/10.1080/014492999119129>. Read in full apart from the reference list. | pp. 68–82 (Figs. 1–5, Tables 1–2) |
| Wild & Pfannkuch 1999 | Empirical synthesis / framework | Journal version, *International Statistical Review* 67(3), pp. 223–265, <https://doi.org/10.1111/j.1751-5823.1999.tb00442.x>. Paper proper (pp. 223–247) and start of Smith discussion (p. 248) read; rest of discussion unread. §3 (Variation & Causation) is a **Verdict 3 referral** to `statistical-philosophy.md`. | pp. 223–248 (Figs. 1–10) |
| Windows Fluent: Feedback & Motion | Platform guideline | Microsoft Learn, *Windows App Design*: *Timing and easing* (<https://learn.microsoft.com/en-us/windows/apps/design/motion/timing-and-easing>), *InfoBar* (<https://learn.microsoft.com/en-us/windows/apps/design/controls/infobar>), and *Dialogs* (<https://learn.microsoft.com/en-us/windows/apps/design/controls/dialogs-and-flyouts/dialogs>). Living web docs; checked 2026-12-15. | Motion timing/easing, reduced motion, inline InfoBar vs. modal ContentDialog |
| Xia et al. 2016 | Qualitative expert review (n = 9, pen+touch prototype) | *Proceedings of CHI 2016*, "Object-Oriented Drawing", <https://doi.org/10.1145/2858036.2858075>. Read in full apart from the reference list. **Verdict 1/3** (confirms `DP2`; `Ideas reported`; do not adopt floating attribute cards on desktop). | pp. 4610–4621 (Figs. 1–10, Table 1) |

---

## Alameer, Mahajan & Halfond (2016), *Detecting and Localizing Internationalization Presentation Failures*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP3`, Decision 1 | §II, p. 203; Figs. 1, 5–6 | Translated text varies across three dimensions — character count, character width, and character height (citing IBM's 100–200% growth for <10-char strings) — causing Internationalization Presentation Failures (IPFs): container overflow (Fig. 1), sibling controls pushed onto extra rows (Fig. 5), or overlapping controls (Fig. 6). | stated |
| Ideas reported, `localization.md` | §§III-C–D, IV-C, pp. 205–209; Figs. 4, 7; Table I | Comparing local Layout Graph neighbourhoods while ignoring benign expected text growth inside spacious containers (Fig. 4) and minor directional shifts (< 45°) achieved 91% precision and 100% recall (median localization rank 3, 81% in top 6) in 9.75 s average, beating naive pixel/DOM diffing (WebSee, X-PERT: 55% precision) and overlap-only checks (FLB: 55% recall). | figure |
| Ideas reported, `localization.md` | §I, p. 202; §V, p. 211 | Metadata/catalog checkers (e.g., W3C i18n checker) and manual pseudo-localization cannot reliably catch rendered layout distortion at scale; automated geometry checks across locales are needed. | stated |
| Ideas reported | §IV-D, p. 210 | *Evidence boundary:* Automated web-testing tool evaluated on 54 HTML/CSS websites at one fixed viewport (1920×1080), LTR languages only (RTL mirroring explicitly unsupported); not a human-subjects UX study. | stated |

## Apple HIG — Feedback (platform guideline)

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP4`, `DP3`, §3 | Best practices (status integration) | Routine status information works best when integrated passively near the object it describes, so users can check it without leaving their context. | stated |
| `DP4`, `DP3` | Best practices (alerts) | Disruptive alerts should be reserved for critical, actionable situations (such as irreversible data loss); overusing alerts trains people to dismiss them without reading. | stated |
| `DP3`, `interface-design.md` §9 | Best practices (accessibility) | Feedback should be layered across visual, textual, and assistive-technology cues rather than relying on a single channel. | stated |

## Apple HIG — Motion (platform guideline)

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP4`, `V9.1` | Best practices | Add motion only purposefully (to clarify spatial relationships or guide attention), avoiding gratuitous animation that distracts or causes physical discomfort. | stated |
| `DP4`, `V9.1` | Providing feedback | Feedback motion should be brief, precise, and aligned with the direction of user gestures. | stated |
| `DP4`, `V9.2`, `V9.4` | Reduce Motion / optionality | Never rely on motion alone to convey vital information, and honour OS Reduce Motion by replacing large translations or zooms with minimal or static alternatives. | stated |

## Beaudouin-Lafon (2000), *Instrumental Interaction*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| §1.2 | pp. 2–5; Figs. 1–2; Table 1 | Separates *domain objects* from *interaction instruments* (two-way transducers activated spatially or temporally) and compares instruments by *degree of indirection* (spatial + temporal offset: lowest for direct handles, medium for live non-modal Inspectors, highest for modal dialogs), *degree of integration* (logical-to-physical DOF ratio), and *degree of compatibility* (action-to-response similarity). | stated |
| §1.2 | p. 4; Fig. 3, p. 7 | *Reification* turns abstract concepts (such as styles, materials, or search) into manipulable first-class objects or non-modal instruments rather than burying them in modal dialogs. | stated |
| §1.2 | pp. 1, 7 | *Evidence boundary:* Purely theoretical/analytical interaction model plus an unvalidated Tcl/Tk search prototype; no empirical user study in this paper. | stated |

## Berlage (1994), *A Selective Undo Mechanism for Graphical User Interfaces*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP4` | §1, p. 270; §2.3, p. 274 | Because undo is used in stressful situations, it must be complete (not restricted to the last action), undoable itself, and transparent about what cannot be undone (external side effects) vs. what need not be undone (view navigation such as scrolling). | stated |
| `Ideas reported` | §§3.1–3.4, pp. 276–283; Figs. 4–10 | *Direct selective undo* reverses an isolated past command by appending a reverse copy evaluated against the *current* state (checking applicability up front rather than failing silently or raising error dialogs); to beat manual repair, describe commands with action + target object + parameters, support object-scoped partial histories, and live-preview the undo on selection before committing. | stated |
| `DP4`, `Ideas reported` | §§5–6, pp. 292–293 | *Evidence boundary:* Systems/architecture design paper in the GINA Lisp framework with no empirical user study; Berlage explicitly notes that presenting command histories and solving command granularity remain empirically unvalidated. | stated |

## Broman & Woo (2017), *Data Organization in Spreadsheets*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| §1.1, `Ideas reported` | §§1, 4, 9, 12, pp. 2, 6, 16, 18 | Keep raw data strictly separate from calculations and graphs (preventing accidental typing over raw cells) and never silently coerce entered or imported strings into dates or numbers (citing Panko 2008's 88% spreadsheet audit error rate and Ziemann et al. 2016's ~20% gene-name corruption rate). | stated |
| §1.1, `Ideas reported` | §§2, 5–6, 8, 10, 13, pp. 3, 7–11, 13–19 | Distinguish known-missing values from unintentionally empty cells (avoiding numeric sentinels like `-999`), keep one datum per cell (placing units, notes, and plot labels in structured metadata/dictionaries), never encode data semantics solely in cell colour/highlighting (lost on plain-text export), use column validation, and support TSV alongside CSV for decimal-comma locales. | stated |
| §1.1, `Ideas reported` | §§1, 14, pp. 1–2, 20 | *Evidence boundary:* Practitioner tutorial / best-practice guidelines based on biostatistics consulting experience (citing Panko 2008 and Ziemann et al. 2016 secondhand); no new empirical user study or UI evaluation. | stated |

## Carroll & Carrithers (1984), *Training Wheels in a User Interface*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP5` | pp. 802–804; Table I | Training-wheels learners finished 21% faster overall (92 vs. 116 min, t(10) = 2.11, p < .05; 4/6 printed vs. 2/6; 0 failed vs. 2 failed), reached the typing area 48% faster initially (28 vs. 53.6 min, p < .05) and 3× faster in the letter phase (3.5 vs. 10.0 min, p < .005), cut blocked-error recovery from 25.2 min (22%) to 5.7 min (7%, p < .005), improved recovery even on *nonblocked* errors (> 90% of phase-over-phase gain, p < .05), and scored 41% higher on the comprehension post-test (2.7/6 vs. 1.6/6, Wilcoxon p < .05). | figure |
| `DP5`, `DP2.1` | pp. 801, 805 | In "Parameter Loop Errors," novices repeatedly got trapped respecifying default parameters they did not need to touch because the parameter prompt was more visually salient than accepting defaults — and once committed on first encounter, the error became self-sustaining. | stated |
| `DP4`, `I7.1` | p. 805 | Disablement messages that named the *blocked system mechanism* rather than the *user's intent* ("Utility key not available" when the user forgot `Alt` while trying to Cancel) confused learners; messages should speak to what the user was trying to do. | stated |
| `DP5` | pp. 804–805 | *Evidence boundary:* Very small sample (n = 12, 6 per group; one outlier accounted for nearly half of her group's errors), 1984 modal CLI/menu word processor with floppy diskettes, and 4 of the 7 blocked errors rarely occurred in the experiment. | stated |

## Carter (1982), *Visual Search With Color*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP3` | Exp. 1, p. 130; Table 2 | Search time rose strictly linearly with target class size (TCS) from 0.97–1.02 s (TCS = 1) to 2.33–2.81 s (TCS = 10), 4.82–5.66 s (TCS = 30), and 11.62 s (monochrome, density 60; linear model R² = .99, p < .01) — spreading one colour across more items destroys pop-out linearly. | figure |
| `DP3`, `V2.2` | Exp. 2, pp. 131–133; Fig. 1; Tables 1, 3 | Adding 29 or 59 background items in a perceptually dissimilar colour (CIELUV ΔE = 228) had virtually zero effect on search time (0.53 s vs. 0.62 s / 0.52 s at TCS = 1), whereas adding background items in a similar colour (ΔE = 11.8) strongly slowed search (0.53 s → 2.03 s → 2.82 s, F(4,85) = 80.92, p < .01) additively with TCS. | figure |
| `DP3` | Exp. 3, pp. 133–134 | When target-coloured items formed a continuous spatial clump, isolated targets outside the clump were found faster (4.72 s vs. 5.54 s inside, p < .005) because observers scan outside clumps first. | figure |
| `DP3` | pp. 129–130, 135 | *Evidence boundary:* Pre-announced known-colour search on dark-surround luminous 3-digit numbers with young adults at densities 30–60 (citing Cahill & Carter 1976 that colour coding loses effectiveness at densities much below 30). | stated |

## Chernev, Böckenholt & Goodman (2015), *Choice Overload*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP5` | pp. 345–349; Table 2; Figs. 2–4 | Without moderators, raw assortment size has no significant overall effect ($t(20) = -.10, p = .48$) with large heterogeneity ($\chi^2(78) = 665.5, p < .001$), and raw option count alone has no monotonic effect ($b = -.005, t(37) = -1.5, p = .13$); adding four conceptual moderators accounts for 68% of residual variance ($\chi^2(10) = 118.1, p < .001$, each $p < .001$). | figure |
| `DP5`, §2 | pp. 336–338, 346; Table 2 | *Choice-set complexity* (est. = .55, $t = 7.9, p < .001$) and *decision goal* (est. = .56, $t = 8.8, p < .001$) strongly moderate overload: overload drops when a dominant/justifiable option exists and options are *alignable* along shared comparable dimensions, and reverses when users browse categories rather than committing to one specific item. | figure |
| `DP5`, §2 | pp. 337, 343, 346; Table 2 | *Decision task difficulty* (est. = .37, $t = 4.7, p < .001$) rises with attribute count per option, time pressure, *decision accountability* (having to justify a specific pick), and unorganized or visual-only presentation (organized verbal presentation cuts search cost); *preference uncertainty* (est. = .32, $t = 4.5, p < .001$) causes overload for novices while experts with clear criteria *prefer* larger assortments. | figure |
| `DP5` | pp. 339–343, 353–354 | *Evidence boundary:* Consumer-choice experiments (jams, chocolates, mutual funds, electronics) rather than scientific software; mostly binary small-vs.-large comparisons (median 6 vs. 24), with moderators studied individually rather than in multi-factor interactions. | stated |

## Christ (1975), *Review and Analysis of Color Coding Research for Visual Displays*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP3` | pp. 544–545, 560–561; Figs. 1–2, 8–9; Table 1 | For visual search, colour beat every achromatic code (up to 40–63% faster), and adding a *known* redundant colour cut search time by up to 32–74% (increasing with display density); for identification accuracy, colour beat size/brightness/shape (+32% to +202%) but was *inferior* to alphanumeric symbols (up to −48%). | figure |
| `DP3` | p. 559 | Across all five preference studies reviewed, observers preferred colour over monochrome displays, reporting less monotony, less perceived eye strain/fatigue, and greater confidence even when objective detection did not improve. | stated |
| `DP3` | pp. 549–550, 555, 560–561; Figs. 5a, 8c; Table 1 | Adding colour to a display — whether relevant or irrelevant — interfered with identifying achromatic attributes (up to −29% size, −43% shape, −14% alphanumerics) and slowed shape counting (−10%), with interference worsening as the number of distinct colours increased. | figure |
| `DP3` | pp. 557–561; Figs. 10–12; Table 1 | Adding partially redundant colour when users do *not* know the target's colour slowed search by up to 23% relative to monochrome (and up to 72% vs. knowing the colour), worsening with more colours and density; even when the target colour is known, the advantage disappears and turns into a disadvantage (up to −23%) once > ~70% of non-targets share that colour. | figure |
| `DP3` | pp. 543, 562–565 | *Evidence boundary:* 1952–1973 lab and aircraft displays with young normal-vision adults (excludes colour-vision deficiency, noted as a decrement in Appendix A); mostly minimal-practice single-task trials; hue was often confounded with luminance/saturation; several Table 1 cells rest on only 1–2 studies. | stated |

## Ciolfi Felice, Maudet, Mackay & Beaudouin-Lafon (2016), *Beyond Snapping (StickyLines)*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `Ideas reported` | Study 1, pp. 135–136 | Across 12 regular users of vector/layout software (6 designers + 6 non-designers, including a biologist), conventional one-shot align/distribute commands suffered from lack of persistence (driving `Shift+Arrow` counting and invisible spacer workarounds) and unpredictable pivot/anchor/selection-order rules (half felt out of control; 7/12 needed manual optical tweaks that re-aligning wiped out). | stated |
| `Ideas reported` | Study 2, pp. 138–140; Fig. 5 | On hard multi-object layout tasks, persistent tweakable *StickyLines* guides were ~40% faster than align commands (152 s vs. 253 s; Technique $F(1,11) = 16.25, p = .002$; interaction $F(1,11) = 6.02, p = .032$), used ~49% fewer actions (44.5 vs. 87.6; interaction $F(1,11) = 11.70, p = .0057$), and cut purely visual single-object fallbacks from 4.9% to 0.4%. | figure |
| `Ideas reported` | pp. 138–142 | *Evidence boundary:* Small samples ($n = 12$ Study 1, $n = 12$ Study 2, $n = 6$ Study 3); Study 2 compared basic horizontal/vertical guides against a custom Java command palette rather than full commercial suites and flagged normality/homogeneity caveats on action counts (p. 140); 3/6 designers found StickyLines more mentally demanding while learning, and the Study 3 prototype lacked zoom. | stated |

## Cockburn, Gutwin & Greenberg (2007), predictive model of menu performance

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP2` | pp. 629–632 (PDF pp. 3–6); Eqs. 1–7; Figs. 1–2 | Menu selection shifts with practice from linear novice visual search ($0.08n + 0.30$ s, R² = 0.99 on random menus) to logarithmic expert Hick–Hyman decision time ($0.08\log_2(n) + 0.24$ s, R² = 0.98 on familiar static menus) plus Fitts's Law pointing ($0.37 + 0.13\,\text{ID}$, R² = 0.93). | figure |
| `DP2.2` | pp. 633–634 (PDF pp. 7–8); Fig. 4 | Cross-block model predictions matched empirical means within < 2% across all four designs (R² > 0.99); menu type had a large effect (F(3,51) = 118.8, p < .001), with spatially unstable recency-splits significantly slowest (1.47 s) vs. frequency-split (1.15 s), traditional (1.22 s), and morphing (1.24 s, Tukey HSD = 0.11 s). | figure |
| `DP2.2` | p. 634 (PDF p. 8); Fig. 4 | Stable frequency-splits improved 25% from Block 1 to 5 (predicted 24%), whereas spatially unstable recency-splits improved only 12% (predicted 11%), demonstrating that moving items caps learnability ($L$) and blocks the transition to Hick–Hyman expertise; morphing menus barely improved on traditional menus because enlarging frequent items ignores decision time and shrinks infrequent targets (p. 635). | figure |
| `DP2`, `DP2.2` | p. 635 (PDF p. 9) | *Evidence boundary:* Single-level 14-item pull-down menus with prompted Zipfian selection (cascading Eq. 8 and scrolling menus were not empirically tested); expertise Eq. 5 does not yet model menu length or chunk-based incidental learning. | stated |

## Cockburn, Gutwin, Scarr & Malacria (2014), *Supporting Novice to Expert Transitions*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP2` | §1, p. 31:2; §2.10.1, p. 31:9; §5, p. 31:18; Fig. 7 | Users persistently asymptote at suboptimal point-and-click habits (Carroll & Rosson's *paradox of the active user*; Simon's *satisficing*; Fu & Gray's preference for well-practiced incremental procedures) because switching to a higher-ceiling modality incurs a temporary *performance dip* (Scarr et al. 2011). | stated |
| `DP2` | §9.2, p. 31:28 | Providing multiple competing methods for the same operation can *slow* users down due to method-selection decision overhead (citing Olson & Nilsen 1988 for spreadsheet formula entry and Quinn et al. 2013 for cursor-wrapping shortcuts). | stated |
| `DP2` | §4.3, pp. 31:17–31:18; §6, p. 31:21; §7.2, pp. 31:24–31:25; Fig. 11 | High-ceiling interfaces combine flat command structures, terse input, *revisitation/history* support, and spatial predictability; even experts use only ~30–45 of 570–1,000 commands, and efficiency depends heavily on higher-level strategic workflows (*Detail–Aggregate–Manipulate*, e.g. reusable styles and batch operations, Bhavnani & John 2000). | stated |
| `DP2`, `DP4` | §2.9, p. 31:9; §4.2.3, p. 31:16; §5.1, pp. 31:19–31:20; §7.3, p. 31:25 | Forceful shortcut prompts and disruptive push tips ("tip of the day", Clippy) fail outside labs, whereas calm, context-relevant ambient cues avoid breaking flow; excessive continuous guidance can also impair long-term retention (*guidance hypothesis*, Schmidt 1991; Anderson & Bischof 2013). | stated |
| `DP2` | §9.1, p. 31:27; §9.5, p. 31:29 | *Evidence boundary:* Narrative survey (not a quantitative meta-analysis) synthesizing predominantly laboratory evaluations on office/CAD/mobile UIs; authors explicitly note that field validation and accuracy/work-quality outcomes are sparse compared to speed metrics. | stated |

## Davies & Beeharee (2012), *The Case of the Missed Icon*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP3`, `DP4` | Exp. 1, pp. 1455–1456; Figs. 5–6 | Visual disruptions during an icon change dropped detection from 93% to 69% (push notification), 33% (0.5 s flicker), and 21% (0.5 s orientation rotation; F(3,112) = 174.99, p < .001), and increasing onscreen icon count from 4 to 20 steadily reduced change detection (F(4,140) = 51.84, p < .001, ρ = −0.679). | figure |
| `DP4`, `DP3` | Exp. 2, pp. 1456–1460; Figs. 8–9 | During a primary visual task, 34.5% of task-relevant notifications went completely unnoticed; newly inserted cues were detected in less than half the time of in-place updates to an existing indicator (2.03 s vs. 5.32 s, F(1,55) = 17.24, p < .001), and significantly more notifications were missed on the passive bottom dashboard (1.57/3 detected ≈ 48% missed) than in the active top area (2.33/3, F(1,28) = 4.58, p < .05), even though bottom cues felt less distracting (1.28 vs. 2.93/5). | figure |
| `DP4`, `DP3` | pp. 1453–1456 | *Evidence boundary:* 4-inch smartphone screen, 29 young adults (18–24), simple icon grid and 2D driving game rather than a desktop workstation (though missing ~48% of bottom-dashboard cues on a 4-inch screen implies at least as strong a peripheral penalty on a large monitor). | ours |

## Deng & Liu (2025), *Icon Layout Types, Visual Features and Text Labels*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP3` | pp. 1871–1876; Table 5; Tables 6, 8 | Compact 2D arrangements outperformed sprawling strips and circles on search time (matrix 2.57 s, double row 2.70 s vs. single row 2.90 s, circular 3.25 s; F(3,57) = 6.54, p = .001) and fixations (2.50 and 3.24 vs. 4.42 and 5.17; F(3,57) = 52.45, p < .001) by fitting more targets within one foveal span. | figure |
| `DP3` | pp. 1871, 1877; Table 5; Table 6 | Standard dark-on-light and borderless icons (2.63–2.76 s) outperformed inverse-colour white-on-black boxed icons (3.06–3.19 s; F(4,76) = 5.13, p = .001). | figure |
| `DP2`, `DP3` | pp. 1871, 1877–1879; Table 5; Tables 6–8 | In picture-cued search of already-familiar concrete icons, omitting text labels was faster (2.57 s vs. 3.14 s; F(1,19) = 23.54, p < .001) with fewer fixations (3.40 vs. 4.26), because redundant text added visual load; authors explicitly note that text-cued/semantic search and older users still benefit from labels and suggest optional label visibility. | figure |
| `DP2`, `DP3` | §3.5, p. 1870; §5.3, pp. 1878–1879 | *Evidence boundary:* Task showed the exact target icon picture beforehand (visual template matching of everyday objects like train/bell/sun, not semantic discovery of abstract scientific commands); supports icon-only only for universally familiar concrete actions, not opaque command icons. | ours |

## Findlater & McGrenere (2004), static vs. adaptive vs. adaptable menus

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP2.2` | pp. 93–94; Table 1; Fig. 5 | Menu type significantly affected Block 2 speed (F(1.44, 34.64) = 12.54, p < .001, η² = .343) with an Order × Menu interaction (F(2.89, 34.64) = 6.14, p = .002, η² = .338): the static split menu was significantly faster than the adaptive menu in all three presentation orders (p = .002, p < .001, p < .001; 306.5 s vs. 331.6 s). | figure |
| `DP2.2`, §7 Q6 | pp. 94–95; Tables 1–2 | When users saw static or adaptive first (Orders 1–2), adaptable was significantly faster than adaptive (p = .041, p = .026) and matched static among the 22/27 customizers (300.7 s vs. 301.8 s); however, when adaptable came first (Order 3), 4 of 5 non-customizers sat in Order 3, making adaptable slower than static (p = .001) and showing users need examples to recognize the value of customizing. | figure |
| `DP2.2`, Ideas reported | p. 95; Table 3 | Overall, 55% (15/27) preferred adaptable (χ² = 6.89, p = .032; significantly preferred over static 4/27, p = .012, though not significantly over adaptive 8/27 = 30%), ranked it most efficient (16/27), and found it least frustrating (1/27 vs. 15/27 adaptive, p = .003); error rates did not differ (6.8, 6.6, 6.9). | figure |
| `DP2.2` | pp. 91–96 | *Evidence boundary:* Abstracted prompted menu selection (no real document task) with undergraduates (n = 27); the static baseline was an *ideal* pre-computed split menu (20% faster than uncustomized Word menus in Block 1), and customization time (mean 142 s) was excluded from Block 2 speed. | stated |

## Findlater & McGrenere (2007), *Evaluating Reduced-Functionality Interfaces*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP2`, `DP5` | pp. 600–601; Fig. 4; Table 2 | *Minimal* significantly beat *Control* on basic-command completion time ($F(2,27) = 4.03, p = .029, \eta^2 = .230$; 291 s vs. 466 s, $p = .027$; 0 vs. 1.6 timeouts, $p = .030$) with *no* transfer penalty when switching to the full 260-command interface in Task 2 ($F(2,27) = .708, p = .501$, mean 211 s). | figure |
| `DP2`, `DP5` | pp. 601–602; Fig. 4; Table 2 | Hiding advanced items carried a measurable *direct awareness* cost ($F(2,27) = 4.81, p = .016, \eta^2 = .263$): *Control* users recognized significantly more unused advanced features than *Minimal* users (7.1/20 = 36% vs. 3.1/20 = 16%, $p = .019$), with *Marked* in between (6.2/20 = 31%, $p = .090$ vs. *Minimal*); indirect awareness (Task 2 advanced-command speed) was n.s. ($p = .843$). | figure |
| `DP2`, `DP5` | pp. 602–603 | Visually fading and blocking advanced commands in place (*Marked*) gave no significant speed gain over *Control* (360 s), felt more overwhelming than *Minimal* ($p = .020$), and was rejected 9-to-1 in favor of the full UI ($\chi^2 = 6.4, p = .011$), whereas 9/10 *Minimal* users preferred *Minimal* ($\chi^2 = 6.4, p = .011$). | figure |
| `DP2`, `DP5` | pp. 596–599, 604 | *Evidence boundary:* Small lab study ($n = 10$/group) of PowerPoint novices with shortcuts and context menus disabled; the experimenter switched layers between tasks (users never operated a layer-switcher, which the authors warn adds its own UI complexity); indirect awareness was underpowered/n.s. | stated |

## Freiberg (2023), *Invisible Details of Interaction Design* (practitioner essay)

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP1` | "Metaphors" | Good interaction design reuses a small set of consistent metaphors rather than inventing bespoke mechanics per surface. | stated |
| `DP4` | "Swipe Gestures", "Responsive Gestures" | Lightweight previews can react mid-gesture, while destructive actions must wait for explicit release; direct manipulation should track input immediately and remain interruptible. | stated |
| `DP4`, `V9` | "Frequency & Novelty" | High-frequency, low-novelty desktop interactions (command menus, context menus, keyboard list navigation) feel slower and add cognitive burden when animated, even with snappy curves; appearing instantaneously preserves perceived speed. | stated |
| Ideas reported | "Scrolling" | On multi-pane desktops, accidental scroll-hijacking between adjacent scrollable regions is a recurring source of friction. | stated |

## Furnas, Landauer, Gomez & Dumais (1987), *The Vocabulary Problem in Human-System Communication*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP2.3`, `DP5` | §3.2, p. 966; Results Table I | Spontaneous two-person agreement on a single name for an object was < 0.20 in every domain (0.07–0.18), meaning a single designer-chosen ("armchair") name fails 80–90% of untutored first tries — and domain experts (expert cooks, experienced system designers) fared no better than novices. | figure |
| `DP2.3`, `DP5` | §§3.3–3.4, pp. 966–967; Results Tables II–IV; Fig. 2 | Even the single *mathematically optimal* empirical term still failed 65–85% of the time (hit rate 0.15–0.36; "an 'obvious,' 'self-evident,' or 'natural' term is a myth"), three armchair aliases were no better than one optimal term (0.20–0.45), and reaching 60–80% coverage required ~15 optimal aliases. | figure |
| `DP2.3`, `DP5` | §§3.5, 4, pp. 968–970; Results Tables V–VI | "Unlimited aliasing" (including full-text indexing of object descriptions, which captured ~80% of user keywords in recipes) paired with an interactive disambiguation menu — showing ranked candidates labelled by their canonical standard name plus a brief description — lifts access 3×–5× while encouraging users to learn standard terms without executing on guessed intent. | stated |
| `DP2.3`, `DP5` | pp. 965–969 | *Evidence boundary:* 1987 keyword/command elicitation tasks (5–188 objects) evaluated via statistical sampling from word-object tables rather than modern GUI browsing; disambiguation assumes users can recognise the right referent from a brief description. | stated |

## GNOME HIG — Feedback & Motion (platform guideline)

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP4`, `interface-design.md` §8 | Feedback: Banners & Toasts | Separate persistent **Banners** (ongoing states such as read-only or offline, never auto-hiding) from transient **Toasts** (short in-window confirmations of a direct user action, optionally carrying an Undo button). | stated |
| `DP4` | Feedback: Dialogs | Minimize blocking dialogs because they disrupt flow; prefer a non-blocking **Undo** toast over a confirmation dialog for reversible destructive actions, reserving Alert Dialogs for urgent warnings or irreversible choices. | stated |
| `DP4`, `V9.1`–`V9.4` | Motion / accessibility | Use motion functionally (to clarify spatial or state changes rather than as decoration), with natural acceleration/deceleration curves, and respect system reduced-motion settings. | stated |

## Green & Petre (1996), Cognitive Dimensions of Notations

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP4` | Author manuscript, "Hidden Dependencies" | Relationships that are hard to see make changes harder to reason about — illustrated by a spreadsheet source cell that gives no indication that a formula elsewhere depends on it. | stated |
| `DP4` | Author manuscript, "Visibility" | Visibility depends on how easy it is to identify and reach the information someone needs. | stated |

## Grossman, Dragicevic & Balakrishnan (2007), *Strategies for Accelerating On-line Learning of Hotkeys*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP2` | pp. 1591–1592 | Printing hotkeys next to menu items is commonly ignored once the menu is open; meaningful mappings run out quickly as command count grows, leaving arbitrary mappings that are hard to learn. | stated |
| `DP2` | pp. 1595, 1599 | In the pilot (n = 5), aggressive visual hints (hover replacement, blinking, cursor-following) failed to beat traditional menus (50.0% vs. 57.1% hotkey use) and were negatively perceived because visual attention immediately returns to the primary task; a 2 s menu delay was rated a hindrance (2.2/7). | figure |
| `DP2` | pp. 1597–1598; Fig. 5 | In the formal experiment (n = 42), 7 of 14 control participants had 0% hotkey use despite speed incentives (28.9% overall vs. 66.6% audio and 72.8% disabled, p < .0001). | figure |
| `DP2` | p. 1598; Fig. 6 | Even among participants who adopted hotkeys, hotkey use rose steeply with item frequency (from ~15% at frequency 1 to ~90% at frequency 12). | figure |
| `DP2`, §2 | pp. 1598, 1600; Fig. 7 | Learning hotkeys slowed Block 1 before paying off from Block 4 onward (2.55 s disabled / 2.62 s audio vs. 2.93 s control); even a small upfront transition cost causes users to discard faster expert techniques without motivation or a smooth bridge. | stated |

## Grudin (1989), *The Case Against User Interface Consistency*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP1` | pp. 1164–1165 | Placing objects by formal category (all knives in one drawer) is "consistent" and easy to learn, yet organizing by context of use and task makes them easier to use. | stated |
| `DP1` | pp. 1165–1166 | Consistency has three often-conflicting forms: internal (self-consistency), external (with other software the user knows), and analogic (correspondence to the world outside computing). | stated |
| `DP1` | pp. 1166–1168; Figs. 1–2 | Ease of initial learning can conflict with skilled ease of use ("we generally build user interfaces, not learner interfaces"); task- and motor-driven designs (`+` above `Enter`, inverted-T cursor keys) beat more "consistent" layouts. | stated |
| `DP1`, `DP4` | pp. 1168–1169; Fig. 3 | No blanket menu-default rule works across all tasks: "last item accessed" fits repeated formatting, toggling Copy/Paste fits clipboard work, and irreversible operations must still default to Cancel. | stated |
| `DP1`, `DP2` | pp. 1170–1171; Fig. 4 | The most available consistency is often the most harmful: mapping internal software architecture onto the UI (e.g., printing a folder as a list of pointers, or grouping menus/regions by implementation or data type) serves developer familiarity at the expense of user tasks. | stated |
| `DP1` | pp. 1171–1172 | A "fully consistent system" is unachievable; treat consistency as a fallback when task knowledge does not constrain the design and as a guard against unmotivated low-level inconsistency (e.g., `Quit` vs. `Exit`), while letting real task context override it when warranted. | stated |

## Guo (2018), *Non-Native English Speakers Learning Computer Programming*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP2.3`, `localization.md` | pp. 4–6; Tables 1, 3 | Even in an English-literate technical sample (96% read technical materials in English; 83% of non-native respondents rated reading as Proficient or Fully Fluent), non-native users still faced barriers in reading instructional text (35%), technical communication including guessing English search terms/synonyms (24% NN, 49% Native-observed), and deciphering abbreviated or overloaded technical keywords (16% NN, 38% Native). | figure |
| `DP2.3`, `documentation-design.md`, Ideas reported | pp. 7–8, 10; Table 4 (n = 464) | Non-native users most wanted simplified, plain English without culturally-specific slang or idioms (36%, universal design helping native speakers too), more visuals/diagrams (23%), culturally-agnostic examples respecting locale/Unicode conventions (21%), and inline dictionaries / bilingual terminology cues (21%), while 7% explicitly preferred English over suboptimal translations because literal or "funky" translations break comprehension and online search. | figure |
| `DP2.3`, `localization.md` | p. 4 (Limitations) | *Evidence boundary:* Self-reported online survey of self-selected autodidactic programming learners on an English website with high baseline English literacy (under-represents low-English-literacy users); programming education rather than desktop statistical software. | stated |

## Head et al. (2021), *Augmenting Scientific Papers with Just-in-Time Definitions*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP5` | §3.1, pp. 4–5 | Eight of nine readers in the formative study were confused by unfamiliar discipline or local terms/symbols yet avoided looking them up because leaving the passage caused an undesirable "context switch" out of their headspace. | stated |
| `DP5` | §§3.3, 4.1, 4.4, pp. 6–9; Table 1 | Iterative pilots yielded key in-situ definition principles: tailor definitions to the local context (M1), link to fuller context (M2), provide subtle visual scent of what is explainable (M4), keep tooltips compact and non-occluding with overflow in a sidebar (M5), and minimize visual distraction (M6). | stated |
| `DP5` | §§6.2–6.3, pp. 12–15; Table 2; Figs. 6–8 | In controlled tasks, ScholarPhi significantly outperformed Basic on Time (−45.4 s, p = .0001), Ease (+1.70/5, p < .0001), Confidence (+0.78/5, p = .020), Area viewed (−25 pp, p < .0001), and Distance scrolled (−0.90 doc lengths, p = .001); in unstructured reading (96% adoption), compact definition tooltips (median 10× symbols, 5× terms) and in-place equation diagrams (21/27) were heavily used while the upfront priming glossary was least used (6/27 for ≥ 10 s, mostly as a fallback). | figure |
| `DP5` | §6.2, p. 13; Fig. 7 | Overall accuracy did not differ significantly across interfaces, and ScholarPhi *hurt* accuracy on the `Symbols` question because its definitions list omitted an undefined sense of `T` and readers assumed the list was exhaustive — showing in-situ summaries can mislead if they imply completeness they lack. | stated |
| `DP5` | §§6.1, 7.2, pp. 11, 15 | *Evidence boundary:* Single ML paper with hand-curated clean definitions (automated extraction recall was low), 3 timed tasks, and 15–20 min remote sessions rather than longitudinal use in a desktop application. | stated |

## Hutchins, Hollan & Norman (1985), *Direct Manipulation Interfaces*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| §1.2 | §2.1, pp. 318–319; Fig. 3, p. 319 | Interface distance arises from two unidirectional gulfs: the *Gulf of Execution* (bridging user goals to system actions) and the *Gulf of Evaluation* (bridging system output to user goals). | stated |
| §1.2 | §3.1–3.3, pp. 321–324; Figs. 4–5 | *Semantic distance* measures how directly and concisely the interface expresses domain intentions on input and shows the concepts the user needs to judge on output (rather than forcing mental computation from raw values). | stated |
| §1.2 | §3.4–3.5, pp. 329–332; Fig. 6, p. 331 | *Articulatory distance* measures how non-arbitrarily the physical form of an input action or output display maps to its meaning. | stated |
| §1.2, `DP3`, `DP4` | §2.2, pp. 318–320; §4, pp. 332–334 | *Direct engagement* requires a model-world metaphor with *inter-referential I/O* (an output representation can serve directly as an input target), rapid feedback, and an unobtrusive interface that does not intrude as a third-person intermediary. | stated |
| §1.2 | §3.3, pp. 326–327 | Automatization through heavy practice can make even a poorly designed interface *feel* direct to experts without reducing semantic distance; practice gives the system undeserved credit for user effort. | stated |
| `DP2` | §3.3, pp. 325–326 | Pushing an interface closer to specialized domain intentions makes those tasks concise at the cost of generality and vocabulary growth (Lisp/UNIX warning: huge lexicons become hard to learn and maintain). | stated |
| §1.2 | §6, pp. 335–337 | Direct manipulation is not a panacea: repetitive operations (better scripted), abstractions over sets/variables, and high-precision control (better entered symbolically or system-assisted) are poorly served by mimetic action alone; an invisible interface also cannot overcome poor understanding of the task domain itself. | stated |

## Jun, Seo, Heer & Just (2022), *Tisane*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| §2, `DP5` | §§1, 4 (`DG1`–`DG2`), 5.2, pp. 1–2, 6–8 | Domain researchers know their experimental design and measurement relationships (units, nesting, repeated measures, semantic variable types) even when they lack statistical jargon (e.g., random intercepts, family/link functions); eliciting those concrete facts first lets software derive valid candidate models and explain each inferred choice in terms of the user's own study design. | stated |
| §2 | §4 (`DG1`, `DG3`), §6.4, pp. 7, 11 | Keep model-selection disambiguation separate from fitted results: do not fit/display *p*-values during setup or auto-pick a "best" model by fit score (e.g., highest R²), which encourages unintentional *p*-hacking; log setup choices for reproducibility. | stated |
| `DP5`, `statistical-philosophy.md` | §7.4, p. 13 | Although all three researchers enthusiastically liked raw-variable normality tests (Shapiro–Wilk, D'Agostino–Pearson) and simulated distribution overlays in the setup GUI, the authors *removed* them because they risked misleading non-statisticians into thinking GLM distributional assumptions apply to the raw dependent variable rather than model residuals. | stated |
| `DP2.3` | §8, p. 14 | Even across scientific disciplines, researchers use different names for the same modeling concepts ("controls" vs. "covariates"; "unbalanced" vs. "square" data), reinforcing the need for cross-discipline vocabulary support. | stated |
| §2, `DP5` | §7, pp. 11–14 | *Evidence boundary:* Only 3 qualitative case studies (2-hour sessions, no controlled experiment or quantitative usability metrics) on a Python DSL + Plotly Dash prototype scoped specifically to GLMs and GLMMs. | stated |

## Kandel, Paepcke, Hellerstein & Heer (2012), *Enterprise Data Analysis and Visualization*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| §1.1 | §§5.2–5.3, pp. 2921–2923 | Analysts cycle through *Discover, Wrangle, Profile, Model, Report*; early-stage wrangling and data profiling (missingness 22/35, mixed column types, multivariate anomalies, checking data assumptions) dominate effort and teach analysts which assumptions hold before modeling. | stated |
| §2 | §§5.5.1–5.5.2, p. 2923 | Seventeen of 35 analysts flagged poor documentation of analysis assumptions (exclusions, imputation, grouping) and noted that even tracked caveats were buried as footnotes instead of first-class results; 17/35 criticized static reports stripped of data provenance that blocked sensitivity checks. | stated |
| `DP6` | §4.3.3, pp. 2920–2921; §7.4, p. 2925 | Because 25/35 treated intermediate artifacts as ad-hoc/throwaway (most paths are dead ends), analysts resisted separate documentation chores; capturing structured metadata at *natural annotation points* (e.g., saving/naming, exclusions) reduces perceived overhead. | stated |
| §1.1, §2, `DP6` | §3.1, p. 2918; Fig. 1, p. 2919 | *Evidence boundary:* Qualitative convenience sample ($n = 35$, mostly Northern California tech/enterprise analysts, heavily skewed to programmer *Hackers* — 22/35 vs. 6 *Application Users*); does not quantify prevalence, and big-data/Hadoop/IT-warehouse findings do not transfer to desktop scientific software. | stated |

## Kulesza et al. (2013), *Too Much, Too Little, or Just Right?*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP5` | §§V.A, VI, pp. 6–10; Figs. 7–8, 12–14 | High-soundness + high-completeness (`HH`) produced the best mental models (3 of top 4 scores; only group accurately describing the full process), highest trust, and strong perceived benefit-vs-cost, whereas the expected "middle ground" (`MM`) clustered among the lowest scores. | figure |
| `DP5` | §§V.A.2, V.C–D, VI, pp. 7–10; Figs. 7, 9, 12–14 | High soundness *without* completeness (`HSLC`) yielded among the worst mental models, highest perceived cost/mental demand, and > 2× as many information-gap questions (7.0 vs. 3.3 per participant); conversely, low soundness (`LSHC`, oversimplified) had the best perceived cost/benefit ratio *but* the lowest trust (users spotted the inaccuracy and distrusted both accuracy and completeness). *(Note: abstract p. 3 attributes higher mental demand to low soundness, whereas body/Fig. 14 p. 10 shows highest mental demand in `HSLC`.)* | figure |
| `DP5` | §V.B, p. 8; Figs. 10–11 | Every participant assumed the system used inputs it did not have access to, and participants consulted concrete per-item explanations (`Why this song`) far more than abstract overviews; yet consulting the abstract `How it All Works` overview produced the highest rate of accurate process understanding (50%), motivating layered "drill-up" explanations from concrete instances to abstract overviews. | figure |
| `DP5` | §§IV.B–C, VI, pp. 5, 9 | *Evidence boundary:* Small qualitative sample (n = 17, 4–5 per treatment) with no inferential statistics, using static paper explanations of a low-stakes music recommender rather than interactive statistical software. | stated |

## Larson & Czerwinski (1998), breadth vs. depth in navigation hierarchies

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP2.1` | pp. 28–29; Fig. 1 | Depth penalized search significantly (RT: F(2,36) = 6.34, p < .01; Lostness: F(2,36) = 9.22, p < .001): the 3-level `8×8×8` tree (58 s, 9 timeouts, lostness 0.63) was significantly slower and produced significantly more lostness than both 2-level trees (`16×32`: 36 s, 2 timeouts, lostness 0.38; `32×16`: 46 s, 3 timeouts, lostness 0.49). | figure |
| `DP2.1` | pp. 29–30; Tables 2–3 | Between the two 2-level hierarchies, `16×32` was directionally faster (36 s vs. 46 s, *not* statistically significant) and marginally less disorienting on lostness (p = .067) than `32×16` (authors attribute this to fewer top-level categorical decisions), whereas forced-choice preference favored `32×16` (11/19 Best vs. 2/19 for `16×32`, with no significant Likert differences). | figure |
| `DP2.1` | pp. 27–30 | *Evidence boundary:* Web hyperlink hierarchies of 512 encyclopedia topics (not desktop pull-down menus), n = 19 Microsoft-database users, editor-built categories not user-tested for soundness, non-target items differed across trees, and 32-item pages avoided scrolling via two columns. | stated |

## Liu, Boukhelifa & Eagan (2020), *Understanding the Role of Alternatives in Data Analysis Practices*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP4`, `Ideas reported` | §§4.2–4.4, pp. 70–72; Figs. 2–3 | Data workers constantly juggle analytical alternatives along degree of attention (*Multiples* ↔ *Options* ↔ *Choices*), abstraction level (*Cognitive*, *Artifact*, *Execution*), and five processes (*Generate, Update, Reduce, Reason, Manage*); single-state undo/redo forces workarounds when users need to compare candidate models/views simultaneously (side-by-side, layered, or small-multiples) or retain older versions for safety. | stated |
| `DP6` | §4.4, p. 72; §6, p. 74 | Four of 12 participants felt acute tension between exploring and keeping work clean, and existing tools sever the link between execution/artifact variants and cognitive rationale (why a path was tried or rejected). | stated |
| `DP4`, `DP6` | §6 (Limitations), p. 74 | *Evidence boundary:* Small qualitative sample ($n = 12$, 9 junior with 1–5 yr experience) with a bimodal expertise split (*mDomainExperts* vs. *mHackers*); descriptive analytical framework rather than an evaluated UI design. | stated |

## Maudet, Jalal, Tchernavskij, Beaudouin-Lafon & Mackay (2017), *Beyond Grids (Graphical Substrates)*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `Ideas reported` | Study 1, pp. 5055–5058 | All 12 interviewed graphic designers built underlying layout rules (*graphical substrates*), 11/12 reused or adapted them across projects, and 8/12 built deliberately *"hackable"* substrates (15/52 stories) that enforce shared structure while permitting clean manual overrides for awkward edge cases. | figure |
| `Ideas reported` | Study 2, pp. 5059–5062 | In technology probes (*Contextify*, *Linkify*, $n = 12$), designers valued persistent, live-updating reusable layout rules only when they could move between concrete examples and general rules and override individual items without breaking the layout (contrasted with rigid constraint solvers, p. 5062). | stated |
| `Ideas reported` | pp. 5055, 5060–5062 | *Evidence boundary:* Qualitative interviews and short probe sessions ($n = 12$ each) with professional print/web graphic designers rather than scientists; the *StyleBlocks* prototype was not formally user-tested. | stated |

## McDougall, de Bruijn & Curry (2000), *Exploring the Effects of Icon Characteristics on User Performance*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP3` | Exp. 1, pp. 294–295; Fig. 2 | In pure visual search (picture matching), concreteness had no effect (F < 1), whereas visual complexity slowed search (F(1,19) = 35.47, p < .001, γ = 0.42) and did not diminish with practice. | figure |
| `DP3` | Exp. 2, pp. 295–296; Fig. 3 | In function-matching, concreteness drove initial accuracy (Block 1: 79% concrete vs. 48% abstract, F(1,19) = 59.15, p < .001) and initial RT (F(1,19) = 74.86, p < .001) before fading after ~9–10 exposures, whereas visual complexity permanently slowed RT across all 21 blocks (F(1,19) = 50.71, p < .001, γ = 0.46). | figure |
| `DP3` | Exps. 3–5, pp. 296–304; Figs. 4–8; Tables 2–3 | Distinctiveness is contextual and asymmetrical: simple icons stand out in complex arrays and concrete icons stand out in abstract arrays (prolonging the concreteness advantage across all 21 blocks), whereas mixed arrays eliminate distinctiveness contrasts. | stated |
| `DP3` | pp. 304–305 | Concreteness and simplicity are independent — adding visual detail does not make an icon concrete; prioritize icons that are both visually simple (permanent speed benefit for all users) and concrete (comprehension benefit for novices and infrequent commands). | stated |

## McGrenere & Moore (2000), *Are We All in the Same "Bloat"?*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP2` | §4, p. 190; Figs. 1–2; Table 1 | Users were familiar with on average 51% (135/265, range 9%–92%) of first-level functions and used 27% (72/265: 15% regularly, 12% irregularly; range 3%–45%; Usage-to-Familiarity ratio 57%); only 3.3% (12) were used regularly by >75% of users and 15.8% (42) were unused by anyone. | figure |
| `DP2` | §5.1, p. 191; Tables 2–3 | Users split roughly in thirds on feeling overwhelmed (27.5% agree, 39.2% no opinion, 33.3% disagree; n = 51), yet 62.3% found wading through unfamiliar functions frustrating and 58.5% struggled to find infrequent functions; only 24.5% wanted unused functions removed (66.0% disagreed), while 45.3% preferred them tucked away and 50.9% wanted continual discovery of new functions. | figure |
| `DP2` | §5.3, p. 193; §6, pp. 194–195; §7, p. 195 | Distinguishes *objective bloat* (unused and unwanted by anyone) from *subjective bloat* (unused and unwanted by a specific user — "my favourite function may be your 'bloat'") and *unused-but-wanted* functions (kept "just in case" or for exploration); bloat perception (Profile A vs. B) was independent of expertise and tied instead to occupational role (technical experts and academics clustered in Profile B). | stated |
| `DP4`, §2 | §§5.1–5.2, pp. 191, 193 | No participant actually used the word "bloat"; primary dissatisfaction centered on poor implementation, inconsistency, unpredictability, and almost universal disdain for automatic features that second-guess the user (e.g., AutoCorrect). | stated |
| `DP2` | §§3.1–3.3, pp. 188–189 | *Evidence boundary:* Single word processor (MS Word 97), self-reported usage on printed out-of-the-box screenshots rather than logged usage, and a non-random purposive sample (n = 53, descriptive statistics only). | stated |

## McNamara (2018), *Key Attributes of a Modern Statistical Computing Tool*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| §2, `DP6` | §9.3, pp. 18–19 (citing Biehler 1997) | Interactive GUIs often break reproducibility by saving only the *final environment state* without automatically recording the *linkage structure and sequence of steps*, making it impossible to audit the workflow or re-run it on updated data. | stated |
| §1.1, `Ideas reported` | Table 1, p. 5; §§3, 4, 7–8, pp. 7–15 | Synthesizes 10 attributes bridging tools for learning and doing statistics — notably data as a first-order visible object (citing Brown & Gould 1986: ~42% of spreadsheet time spent viewing cells), connected exploratory ("scratch paper") and confirmatory cycles, linked brushing/highlighting across views, and inherent self-documenting controls. | stated |
| §2, `DP6` | §§1, 11, pp. 2–4, 20–21 | *Evidence boundary:* Normative position paper / literature synthesis (`arXiv:1610.00985v2`) framed around an idealized data-journalist persona with no new empirical study; explicitly cautions (p. 21) that tools trying to be all things for all people often fail. | stated |

## Miniukovich & De Angeli (2015), *Computation of Interface Aesthetics*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP3` | pp. 1167–1170; Table 11a | Immediate (150 ms) and deliberate (4 s) aesthetic impressions correlated strongly on both webpages (r = .70, p < .001) and mobile apps (r = .58, p < .001), confirming that visual order is judged almost instantaneously and persists. | figure |
| `DP3` | pp. 1165–1168; Tables 3, 6–7 | Best-fit regression models explained 49% (150 ms) and 43% (4 s) of webpage aesthetic variance (42% on an independent dataset); lower clutter (r = -.30 / -.48), lower contour congestion / edge crowding (r = -.46 / -.37), higher figure–ground contrast (r = .51 / .37), and cleaner grid quality (block count, alignment points, size diversity, same-size coverage; r = -.22) all predicted higher appeal (all p < .001). | figure |
| `DP3` | p. 1168; Tables 6–7 | More distinct dominant colours negatively predicted deliberate (4 s) desktop aesthetics (r = -.20, p < .01; β = -.24, p < .001), supporting restrained colour use in UI chrome. | figure |
| `DP3` | pp. 1169–1171; Fig. 2; Table 9b | On narrow single-column mobile layouts, participants significantly disliked *partial/broken symmetry* relative to both full symmetry (diff = .32, p < .05) and deliberate asymmetry (diff = -.27, p = .05), whereas full symmetry and clean asymmetry did not differ (p = .92). | figure |
| `DP3` | pp. 1166–1171 | *Evidence boundary:* Stimuli were webpages and mobile apps rather than desktop scientific inspectors, though the narrow single-column mobile findings transfer well to vertical inspector panes. | ours |

## Miniukovich & Marchese (2020), *Relationship Between Visual Complexity and Aesthetics of Webpages*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP3` | pp. 7–8; Tables 6, 8 | Apparent inverted-U curves were confounded by low-complexity pages looking broken or archaic (technical condition correlated with aesthetics at r = -.61 GEN / -.50 EDU, p < .001); factoring out technical condition eliminated the quadratic term in 5 of 6 datasets (GEN p = .82, EDU p = .25), leaving a consistent negative linear link (lower visual complexity → higher aesthetics). | figure |
| `DP3` | pp. 7–8, 10; Table 6; Fig. 6 | Craftsmanship (r = .71 GEN / .64 EDU, p < .001) and looking intact/well-functioning correlated far more strongly with aesthetics than visual complexity alone (complexity explained 4–18% of residual variance); minimizing complexity must not make an interface look bare or broken. | figure |
| `DP3` | p. 10 | Design practice should strive to minimize visual complexity rather than aim for a "medium" complexity level, while preserving apparent craftsmanship and functional completeness. | stated |
| `DP3` | p. 10 (Limitations) | *Evidence boundary:* Static English-language webpage homepages viewed for 1–1.5 s by predominantly US English-speaking participants without interactive use. | stated |

## Ngo, Teo & Byrne (2003), *Modelling Interface Aesthetics*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP3` | §1, p. 26 | Perceived interface aesthetics correlate strongly with perceived usability and support user confidence, learnability, and comprehensibility. | stated |
| `DP3` | §2.6, p. 32 | Visual unity is achieved by using related element sizes and leaving *less* space between elements inside a layout than at the outer margins. | stated |
| `DP3` | §2.8, p. 34; §2.10, pp. 34–35 | Simplicity minimizes alignment points, and regularity pairs minimal alignment points with consistent, standardized spacing between columns and rows. | stated |
| `DP3` | §2.11, p. 35 | Visual economy uses as few distinct element sizes as possible. | stated |
| `DP3` | §3, pp. 38–43; Figs. 1–5; Tables 2–4 | Content-free wireframes (n = 79) and real screens (n = 180) yielded identical High/Medium/Low aesthetic rankings, showing spatial structure drives aesthetic judgment independent of content; low-rated screens were fragmented (poor unity), irregular, and lacked size economy. | figure |
| `DP3` | §2.1, p. 27; §4, p. 44 | Colour, darker tones, larger areas, and irregular shapes carry heavier optical weight than small, monochrome, regular controls. | stated |
| `DP3` | §3, pp. 38–40; §4, p. 44 | *Evidence boundary:* The study tested only 5 multimedia/kiosk screens on a 3-point scale with equal unweighted metrics; full-screen 4-quadrant symmetry, golden-rectangle proportions, and 50% target density do not transfer to narrow, vertical, scrollable desktop inspectors. | ours |

## Norman (1983), *Design Rules Based on Analyses of Human Error*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP4` | p. 254; Table I, p. 255 | *Mistakes* are errors in forming an intention, whereas *slips* are errors in executing a proper intention; most computer slips are system-induced and fall into mode, description, capture, and activation errors. | stated |
| `DP4` | p. 255 | Eliminating modes by creating separate controls for every operation can trade mode errors for description errors; designers must balance the tradeoff rather than treating mode elimination as free. | stated |
| `DP4` | pp. 255–256 (Rules 1C–3C) | Neat uniform rows of identical-looking controls invite description errors; organize screens and menus functionally (1C), make controls and headings perceptually distinct (2C), and make serious irreversible actions hard to do (3C). | stated |
| `DP1` | p. 256 | When users lack knowledge of an operation they rederive it by analogy with similar parts of the system, so inconsistent command structures directly induce errors. | stated |
| `DP4` | pp. 256–257 | Overlapping command sequences allow frequent actions to capture infrequent ones (capture errors); keep response sequences and menu patterns dissimilar across different classes of actions. | stated |
| `DP4` | p. 257 | Routine confirmation dialogs fail because habitual "Yes" responses become part of the same automatic slip ("Yes, yes, yes, yes. Oh dear!"); prefer reversibility (Undo, deferred deletion) and genuine friction for truly irreversible, high-consequence actions. | stated |
| `DP4`, §7 Q1 | p. 257 | Interrupted action sequences are forgotten when "out of sight, out of mind"; redisplay incomplete sequences or unanswered prompts so reminders remain visible. | stated |

## Palmer (1992), *Common Region: A New Principle of Perceptual Grouping*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP3`, `V1.2`, `V3.1` | pp. 438–440; Figs. 2B, 2G | Grouping by common region works just as strongly with a flat surface reflectance/background tint (even with occluded edges) as with a drawn enclosing border, supporting opaque surface tiers over nested box outlines. | stated |
| `DP3`, `V1.2` | pp. 438–439, 445; Figs. 2C–2D, 7 | Common region is strong enough to override both proximity and similarity — and shifting background regions alone can flip the perceived semantic grouping of identical words (Fig. 7). | stated |
| `DP3`, `V3.1`–`V3.3` | pp. 440–443; Figs. 3–5 | Common region operates after perceived depth (elements group with the surface they appear coplanar with) and supports clean hierarchical grouping when regions are consistently nested, whereas conflicting overlapping regions compete (with smaller regions dominating on one plane, Fig. 4B). | stated |
| `DP3` | pp. 438–439, 443, 446 | *Evidence boundary:* Phenomenological demonstrations (not quantitative RT/error experiments); *ceteris paribus* principle that does not quantify outcomes when multiple grouping factors compete. | stated |

## Parnin & DeLine (2010), *Evaluating Cues for Resuming Interrupted Programming Tasks*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP6` | pp. 96–97; Tables 1–2 | In the survey (n = 371), 77% took notes to track progress (47% paper, 40% electronic) and 58% resumed from their last modified location, yet notes routinely got scattered or lost; top-rated resumption aids all surfaced actual content and recent changes (Instant Diff 3.9/5, Change Summary 3.4, Code Thumbnails 3.2, Activity Explorer 3.1) over abstract tags (2.8) or prospective pop-ups (2.7). | figure |
| `DP6` | pp. 99–100; Tables 3–4 | In the lab (n = 14), either automated cue nearly doubled task completion over notes-only (7/14 and 7/14 vs. 4/14, weak significance χ², p < .10) and reduced relocation and forgotten-step errors (2 and 2 failures vs. 5 among partial completers), while resumption lags (20 s / 21 s / 23 s) and edit lags (2:30 / 3:26 / 4:28, n = 9) did not differ significantly. | figure |
| `DP6` | p. 100; Fig. 3 | Across speed, detail recall, 1-week durability, and overall preference, developers rated the content timeline > notes > DOI treeview (p < .001), noting that bare symbol/file names in a tree do not trigger memory when context is cold; 75% of notes were unsituated, and 65% of unsituated note lines were spent merely recording locations/symbols vs. 14% for situated notes. | figure |
| `DP6` | p. 101 | Persisting raw personal activity timelines into shared artifacts raises privacy/embarrassment concerns about exposing "mistakes" to coworkers; personal resumption history should be separated from clean shared rationale. | stated |
| `DP6` | pp. 99–101 | *Evidence boundary:* Small lab sample (n = 14) with weak significance (p < .10) on completion and non-significant lags; short within-session multi-tasking (~20 min) on unfamiliar C# game codebases rather than weeks-later returns to one's own scientific project. | stated |

## Parush, Nadir & Shtub (1998), *Evaluating the Layout of Graphical User Interface Screens*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP3` | §2.2, p. 347; Fig. 1, p. 348 | Evaluates GUI dialogue boxes on four layout factors: element size variation within control types, local-density uniformity (avoiding cramped clusters next to large empty gaps), alignment within/between/outside groups, and visual grouping (frames and titles). | stated |
| `DP3` | §4.2, p. 355; Table 2 & Fig. 3, p. 354 | Alignment (F(1,63) = 26.49, p < .001), Grouping (F(1,63) = 7.33, p < .01), and Local Density (F(1,63) = 4.65, p < .05) each significantly affected visual-search time, with a four-way interaction (F(1,63) = 10.96, p < .01); poor alignment combined with poor local density yielded the slowest searches (worst condition 1.68 s vs. 0.85 s best). | figure |
| `DP3` | §4.2, pp. 355–356; Table 3, p. 356 | Users preferred well-designed screens on every pair; relative preference weights ranked Alignment (.32) > Grouping (.28) > Size (.23) > Local Density (.16), showing users subjectively under-notice local-density defects even when those defects slow search. | figure |
| `DP3` | §4.4, pp. 356–357; Fig. 4, p. 357 | Distribution order (alignment and grouping) had the strongest significant regression effect on search time (p = .02), and the preference-weighted model correlated strongly with mean search times (r = .69). | figure |
| `DP3` | §5.1–5.2, pp. 357–358 | Visual search degrades nonlinearly when several layout guidelines are violated simultaneously (vs. a single minor violation); element size variation alone did not significantly affect search time. | stated |

## Piepenbrock, Mayr, Mund & Buchner (2013), *Positive Display Polarity Is Advantageous for Both Younger and Older Adults*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP3`, `V2.10`, `V3.4` | §§3.1–3.2, pp. 1120–1121; Figs. 1–3 | Positive polarity (dark on light) outperformed negative polarity (light on dark) for both younger and older adults in visual acuity (F(1,163) = 69.31, p < .01, η² = .30; younger d = 2.17, older d = 0.58) and proofreading error detection (F(1,165) = 9.92, p < .01, η² = .06, no age interaction p = .44) with identical reading rates (p = .69) and no reliable difference in subjective eyestrain or mood. | figure |
| `DP3`, `V2.10` | §§1, 4, pp. 1117, 1122 | Higher overall display luminance constricts the pupil (reducing spherical aberrations and increasing depth of field; citing Buchner, Mayr & Brandt 2009); however, low-vision observers with cloudy ocular media (cataracts, corneal scatter) can read 10–15% faster in negative polarity (citing Legge, Rubin et al. 1985; Sloan 1977), motivating an accessible polarity option. | stated |
| `DP3`, `V2.10` | §§2.1–2.2, 4, pp. 1118–1119, 1122–1123 (Note 3) | *Evidence boundary:* Dark lab room comparing pure `#000`/`#FFF` (350 vs. 1 cd/m²) rather than softer charcoal Dark themes, and excluded clinically limiting cataracts. | stated |

## Power, Freire, Petrie & Swallow (2012), *Guidelines Are Only Half of the Story*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP7` | pp. 438, 440; Figs. 3–5 | Only 50.4% of real user problems were covered by WCAG 2.0 Success Criteria (49.6% uncovered; no significant gain over WCAG 1.0's 43.3%, Wilcoxon p = 1.0), and for covered problems where WCAG 2.0 techniques *were* properly implemented, 16.7% (8.4% of all problems — e.g., 35% of unclear link destinations despite passing SC 2.4.4) still failed to solve the user's problem (Table 3, p. 439). | figure |
| `DP7` | pp. 437–438; Fig. 2 | WCAG 2.0 conformance level showed no significant reduction in mean user problems (non-conformant vs. Level A: F(1,12) = 1.107, n.s.; vs. any level: F(1,14) = 2.351, n.s.), though total distinct SCs violated correlated with problem count (r = 0.54, p < .05, excluding outlier). | figure |
| `DP7` | pp. 438–440; Table 2 | Major uncovered categories were core IA/usability problems: content found where unexpected (99) or missing where expected (88; 13.5% combined, 0% WCAG-covered), irrelevant content ahead of task content (86), missing feedback that an action took effect (72), confusing content (65), and inconsistent organization (39) — shared problems that blind users rate at higher severity than sighted peers (citing Petrie & Kheir 2007). | figure |
| `DP7` | pp. 435–437 | *Evidence boundary:* 2012 web study (WCAG 2.0, IE 8 / Firefox 3.5 on Windows XP), blind screen-reader users only, and very few AA/AAA sites in the sample (1 AA, 1 AAA). | stated |

## Raissi, Dimara, Berry, Gray & Bailly (2020), *Retroactive Transfer Phenomena in Alternating User Interfaces*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP1` | pp. 3–5 | In interviews, users alternated between tools out of necessity (external factors and complementary features), reporting 33 negative vs. 18 positive retroactive transfer incidents; all 6 participants identified *high surface similarity* as the primary driver of interference, while clearly distinct contexts (e.g., macOS Cmd vs. Inkscape Ctrl, or AZERTY vs. QWERTY) triggered a clean mental "mode switch" with rapid recovery. | stated |
| `DP1` | p. 3 | Psychology research shows retroactive interference is severe in recall-based tasks (such as shortcuts and typing) but nearly eliminated in recognition-based tasks (citing Anderson & Neely 1996), and worsens when stimuli stay constant while required responses differ (citing Osgood 1949). | stated |
| `DP1` | pp. 8–9; Figs. 3b–d; Tables 1–2 | In the lab, even moving 4 of 18 symbols (`4-change`, leaving 75% of targets untouched) significantly slowed the *entire* prior interface P on return (+52 ± 51 ms, 16% drop; `8-change` +95 ± 61 ms, 37% drop vs. control −37 ± 48 ms; F(2,51) = 6.8, p < .005), slowing even unchanged static targets (+70 ms proactive, +59 ms retroactive); repeated alternation cut retroactive interference by 31% (F(1,51) = 6.35, p < .05) but `8-change` remained significantly impaired (+91 ± 51 ms, p < .0001). | figure |
| `DP1` | pp. 5, 10 | *Evidence boundary:* Controlled experiment used an abstract 6×3 symbol grid on a touchscreen tablet with uniform target frequencies and 10-minute practice blocks (no lab error-rate effect); interviews were small (n = 6 + 2). | stated |

## Reinecke et al. (2013), *Quantification of Perceived Visual Complexity and Colorfulness*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP3` | pp. 2055–2057; Figs. 4–5 | Visual complexity and colourfulness plus demographics explained 48% of variance in 500 ms visual appeal (adj. R² = .48), with visual complexity accounting for far more variance than colourfulness; high complexity drove the sharpest drop in appeal while low and medium complexity were similarly liked. | figure |
| `DP3` | p. 2056 | Education level significantly interacted with colourfulness (F(4) = 2.61, p < .05): participants with a PhD were the group most negatively affected by high colourfulness (and older participants > 45 strongly preferred lower visual complexity, F(4) = 6.53, p < .001). | figure |
| `DP3` | p. 2054; Fig. 3(b) | Small, high-contrast coloured buttons on a clean white background registered high perceived colourfulness (5.46/9) while keeping perceived visual complexity low (2.0/9), suggesting sparse purposeful accents keep a neutral interface visually alive without adding clutter. | figure |
| `DP3` | p. 2056 | First-impression preferences varied widely even on Webby Award sites (mean 4.21–6.57/9, SD = 1.69), reinforcing that surface taste varies more than the shared penalty for high complexity. | figure |
| `DP3` | p. 2057 (Limitations) | *Evidence boundary:* 500 ms passive viewing of static websites (not interactive desktop tools or long-term use); self-selected, more-educated online sample; authors note small demographic sub-samples need larger confirmation. | stated |

## Rosenholtz, Li & Nakano (2007), *Measuring Visual Clutter*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP3` | pp. 3–5; Figs. 4–5 | Visual clutter occurs when excess or disorganized items congest local feature space (colour, luminance contrast, orientation), leaving little room for a new attention-drawing item (such as a warning or target) to stand out; organized, low-entropy repetition does not clutter the same way (pp. 4, 7). | stated |
| `DP3` | Exps. 1–2, pp. 11–13; Figs. 7, 9 | All three clutter metrics strongly predicted mean log(RT) in map search (r = .74–.83, p < .001) and target contrast thresholds (Feature Congestion r = .93, p < .001, significantly outperforming Subband Entropy r = .68, p < .05). | figure |
| `DP3` | Exp. 3, pp. 15–18; Fig. 13 | Holding edge density (12.5–13.0%) and luminance structure constant across multicoloured vs. desaturated gray and single-hue red maps, target-present search was significantly slower in the multicoloured maps (772 ms vs. 552 ms red and 619 ms gray, p < .001; target-absent 1,179 ms vs. 947 ms red, p < .001), proving colour variability itself creates clutter. | figure |
| `DP3` | pp. 9–12, 18 | *Evidence boundary:* Small psychophysical samples (n = 6, 4, 4 normal-vision observers) searching for superimposed Gabors/arrows on static geographic maps with minimized top-down location priors (not interactive desktop UIs). | stated |

## Rule, Tabard & Hollan (2018), *Exploration and Explanation in Computational Notebooks*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP6` | Study 1, pp. 4–5; Fig. 2; Table 1 | Across 1,227,573 GitHub notebooks, 27.6% had zero explanatory text (median 218 words even among those with text), explanatory text clustered at the start and faded toward the end (Fig. 2B), and 43.9% of notebooks with outputs had non-linear execution orders (a lower bound on iterative re-running). | figure |
| `DP6` | Study 2, pp. 6–7; Table 2 | Across 145 academic notebooks, 55% had an intro cell but only 3% had a concluding cell; of notebooks with non-header text (77%), 88% described analytical steps yet only 34% explained reasoning and 38% discussed results, while 50% of commented notebooks used comments to disable dead-end alternative code. | figure |
| `DP6` | Study 3, pp. 7–10 | Academic analysts treated working files as personal exploratory playgrounds, resisted deleting dead ends ("in case I might want it again"), wanted automatic provenance without overwriting past runs, felt working files were too messy to share without tedious manual cleanup, and rarely annotated unless it gave an immediate personal benefit (e.g., headers powering navigation) — noting that human interpretation can never be auto-generated. | stated |
| `DP6` | p. 10 (Limitations) | *Evidence boundary:* Studied Jupyter Notebooks (linear code-cell medium) on public GitHub and 15 academic analysts at one US university rather than GUI statistical workbooks. | stated |

## Scarr, Cockburn, Gutwin & Bunt (2012), *Improving Command Selection with CommandMaps*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP2.2`, `DP2.1` | Study 1, pp. 259–260; Fig. 3 | Experienced Word users remembered the 2D spatial locations of ~50% of ~60 familiar commands within 100 px on a blank Ribbon, yet needed >1 tab switch on 28% of trials (mean 1.95) because parent-tab memory is weaker than spatial memory. | figure |
| `DP2.2`, `DP2.1`, `DP4` | Study 2, pp. 261–263; Fig. 5; Table 1 | For knowledgeable users (90 trials, 50% parent switches), flat CommandMaps were 25% faster than the Ribbon (1.57 s vs. 2.11 s) and 34% faster than menus (2.40 s, F(2,34) = 114.0, p < .001) with one-tenth the errors (0.6% vs. 5% Ribbon, 9% menus, p < .001); the Ribbon matched CommandMaps on same-tab tasks but fell slower than menus on cross-tab switches (F(2,34) = 187.4, p < .001) and induced tab-mode errors (clicking a remembered location on the wrong tab). | figure |
| `DP2.1` | Study 3, p. 263; Fig. 6 | For novices, CommandMaps (4.45 s, 2.8% errors) matched the Ribbon (4.38 s, 5.1% errors), and both outperformed menus (5.74 s, 16% errors, p < .001). | figure |
| `DP2.2`, §7 Q2 | Study 4, pp. 263–264; Fig. 7 | Under window resizing (100% / 50% / 25%), constant-size layouts stayed fast (1.54 s), whereas scaling or reflowing command coordinates destroyed spatial memory (2.65 s, p < .001); narrow Ribbons also elide items into extra dropdowns. | figure |

## Schaadhardt, Hiniker & Wobbrock (2021), *Understanding Blind Screen-Reader Users' Experiences of Digital Artboards*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP7` | §4.2, p. 8; Figs. 3b, 4–5 | Participants described commercial artboards as "accessible, but not usable" (P4); average full+partial success was 47.5% on interpretive tasks and 58.9% on generative tasks. | figure |
| `DP7`, `DP2` | §4.3, pp. 10–12; Figs. 7–8 | Announcing raw coordinates without canvas dimensions forced mental geometry ("too much information and not enough at the same time"), and piling on complex, non-discoverable keyboard shortcuts did not solve accessibility ("sighted designers assume blind people have an elephant memory", p. 12). | stated |
| `DP7` | §4.4, pp. 12–14; Figs. 3, 9–11 | Announcing canvas objects in Z-order (insertion order) rather than left-to-right, top-to-bottom spatial order misled users (only 36.4% succeeded on relative-position tasks #5 & #11; 0% on rotated-arrow direction #8), and numeric entry allowed moving objects off-canvas without warning (Fig. 11). | figure |
| `DP7`, `DP4` | §4.5, pp. 14–15; Figs. 1, 12 | Missing feedback for colour, resize, and silent focus shifts caused 0/11 full successes confirming a shape colour change (task #16; P2 turned the whole slide red unknowingly) and induced perceived "fragility" — fear of accidentally breaking layouts while navigating; ribbon/task-pane focus traps also blocked users (§4.6). | figure |
| `DP7` | §5.1, pp. 16–17 | Recommends spatial reading order (left-to-right, top-to-bottom), glanceable relative layout summaries, explicit feedback naming *what* changed on *which* object, distinct navigation vs. editing keys, effortless Undo, and authoring cues for mixed-ability teams. | stated |
| `DP7` | §5.2, p. 17 | *Evidence boundary:* Convenience sample of 15 blind screen-reader users tested remotely over Zoom on presentation artboards (mostly PowerPoint 2016 + Google Slides), not scientific graphing/layout software directly. | stated |

## Seckler, Heinz, Bargas-Avila, Opwis & Tuch (2014), *Designing Usable Web Forms*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP4`, `DP3`, `interface-design.md` §5 | pp. 1279–1280; Tables 3, 6–8; Figs. 2–3 | Applying the form guidelines cut submission trials across all three forms (p = .035 to p < .001), reduced completion time by 18%–33% (NZZ 70 s vs. 105 s, d = 1.00, p < .001; Sueddeutsche 85 s vs. 113 s, d = .93, p < .001; Spiegel 85 s vs. 104 s, p = .111 ns), reduced fixations and saccade time on NZZ/Sueddeutsche (p < .001 / p = .014), and produced clean top-down scanpaths instead of horizontal zigzagging (Figs. 2–3). | figure |
| `DP4`, `interface-design.md` §5 | pp. 1279–1282; Tables 4–5, 9–10; Fig. 4 | Missing upfront format rules (Guideline 13) drove initial errors (17 vs. 2 on NZZ, p = .007), while poor error placement/wording (Guidelines 14, 17) drove consecutive "resubmitted without fixing" errors (14 vs. 0 on Sueddeutsche, p = .033); users rated upfront format rules (r = .49–.64), inline error messages with colour + icon + actionable fix (r = .41–.56), and required-vs.-optional cues highest in impact. | figure |
| `DP4`, §2 | p. 1277, Table 2; p. 1283 | Fourteen HCI experts ranked upfront format rules (Guideline 13) and required-vs.-optional cues (Guideline 4) only 7th and 9th of 20 in severity, yet users cited them most often — showing expert intuition underestimates how much upfront constraints prevent errors. | stated |
| `DP3`, `V7.4`, `I5.7` | p. 1276, Table 1 (Guideline 10) | The evaluated guideline set includes Guideline 10 (use radio buttons for up to 4 options and a drop-down menu for more than 4), but all 20 guidelines were tested holistically as a bundle rather than isolating individual thresholds. | stated |
| `DP4`, `DP3` | pp. 1278, 1283 | *Evidence boundary:* Holistic 20-guideline bundle (individual guidelines not isolated experimentally) on linear, one-shot German newspaper registration forms in a quiet lab, not live-apply scientific inspectors. | stated |

## Sellen, Kurtenbach & Buxton (1992), *Prevention of Mode Errors Through Sensory Feedback*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP4` | §1, p. 144 | Mode feedback varies along five dimensions: sensory modality, reactive vs. proactive, transient vs. sustained, demanding vs. avoidable, and user-maintained vs. system-maintained. | stated |
| `DP4` | §2.2–2.3, pp. 149–153; Figs. 2–5 | In Experiment 1 (12 experts, 12 novices), both sustained kinesthetic and whole-screen visual feedback reduced mode errors, but kinesthetic feedback explained ~3× more variance (11.0%–15.6% vs. 4.1%–4.8%) and was the only condition that significantly cut post-interruption resume time. | figure |
| `DP4` | §2.3, pp. 155–156; §3.3, p. 161 | Experts did not outgrow mode errors (making more on average than novices, though recovering faster) and developed defensive habits such as hitting extra `Escape` keys when mode state was uncertain. | stated |
| `DP4` | §3.2–3.3, pp. 157–160; Figs. 6–7 | In Experiment 2 (15 `vi` experts), the sustained pedal produced significantly fewer conservative mode errors (mean 1.7 vs. 5.1 latching, 5.9 keyboard) and faster completion (552 s vs. 603 s, 619 s); the latching pedal was no better than the keyboard, proving active user maintenance — not the foot limb itself — drove the gain. | figure |
| `DP4` | §4, pp. 162–163 | Because even whole-screen visual mode cues are avoidable and weaker than kinesthetic maintenance, subtle visual cues (cursor shape, menu color) are especially fragile; for frequent temporary A–B–A interim tasks, prefer user-maintained (hold-to-engage) modes over latching toggles. | stated |

## Singley & Anderson (1985), *The Transfer of Text-Editing Skill*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP1` | pp. 413–414, 421; Figs. 6–7 | Switching between `ED` and `EDT` yielded near-total positive transfer (saving ~70 s/edit on `EDT → ED` and ~150 s/edit on `ED → EDT`, equivalent to 1.8–2.0 days of prior practice, and halving time/keystroke from 2.3 s to 1.1 s, p < .05 / p < .01) even though surface command syntax was largely different — because their underlying conceptual and goal structures were nearly identical. | figure |
| `DP1` | pp. 414–418; Figs. 8–12 | Four days on line editors also transferred substantially to the different paradigm of `EMACS` (~35 s/edit saved on Day 1, F(3,20) = 5.8, p < .01; ~30 fewer keystrokes, p < .05; faster keying rate, p < .01), whereas four days of typing-only gave no significant transfer over `EMACS` controls. | figure |
| `DP1` | pp. 404, 411, 418–421; Table 3 | In the authors' ACT production-overlap model, transfer is driven by shared high-level goal and conceptual productions rather than surface syntax; moreover, `EMACS` beat both line editors asymptotically by ~20 s/edit, illustrating that designing strictly for transfer can overly restrict a superior new paradigm. | stated |
| `DP1` | pp. 406–409 | *Evidence boundary:* Small sample (n = 24, 4 per cell), 1985 CLI text editors (`ED`/`EDT`/`EMACS`) rather than modern GUIs, and experimenter/tutor was confounded with editor (explicitly noted p. 409). | stated |

## Terry & Mynatt (2002), *Side Views* (design concept)

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP4` | pp. 72–73 | Open-ended expert work relies on four intertwined practices — *experimentation, branching, evaluation, and iteration* — whereas the *Single State Document Model* imposes "interface tunnel vision," forcing workarounds such as rapid undo/redo flashing or saving duplicate copies just to compare alternatives. | stated |
| `DP4` | pp. 73–75, 77; Figs. 2–4 | Non-destructive, on-demand previews of commands and parameter ranges (*parameter spectrums*) applied to the user's current data let users clarify effects, compare alternatives side-by-side, and run "what-if" checks before committing; for non-visual commands, previews summarize the concrete settings that will be applied. | stated |
| `DP4` | pp. 72, 76, 79 | *Evidence boundary:* **Design and implementation paper with no formal user evaluation** (deferred to future work, p. 79; only informal tests of hover delay, p. 76), and motivating field observations were of graphic/UI designers with no reported sample size or protocol (p. 72). Cited strictly as an interaction-design concept, not empirical proof. | stated |

## Trafton et al. (2003), *Preparing to Resume an Interrupted Task*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP6` | §3, pp. 586–588; §4.2.1, pp. 593–594; Tables 1–2 | Interruptions reliably slowed resumption over baseline inter-click lag (F(1,16) = 22.2, p < .001); Warning participants prepared far more often than Immediate (13.5 vs. 3.1 of 30 opportunities, χ²(1) = 53.5, p < .001), predominantly via prospective goal encoding (62% vs. 38% retrospective rehearsal, p < .05) anchored to perceptually visible display elements (79% vs. 21% mental intermediates, p < .001). | figure |
| `DP6` | §4.2.5, pp. 597–598; Figs. 5–6 | Warning reduced initial disruption in Session 1 (F(1,15) = 5.0, p < .05; ~1.4 s vs. ~4.7 s) without affecting secondary-task RT or accuracy (p > .15), while Immediate participants adapted across sessions (F(1,8) = 10.6, p = .01) to match Warning by Sessions 2–3. | figure |
| `DP4` | §5.2, pp. 600–601 | Overly complex alerts (e.g., a countdown timer in pilot testing) engage attention and steal time from mental wrap-up — the more information-rich an alert becomes, the more it acts like an interruption itself. | stated |
| `DP4`, `DP6` | §§4.1, 5.1, pp. 588–592, 600 | *Evidence boundary:* Small lab sample (n = 17) with short ~30 s interruptions in a 1-hour tactical game (not weeks-long scientific returns); environmental cues were observed via verbal protocols rather than directly manipulated. | stated |

## Tuch et al. (2012), *The Role of Visual Complexity and Prototypicality*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP1`, `DP3` | Study 1, pp. 801–802; Fig. 4; Table 3 | Both VC (F(1.8,99.9) = 77.61, p < .001, η²_p = .581; negative linear) and PT (F(1,56) = 241.37, p < .001, η²_p = .812) strongly affected beauty ratings across 50–1000 ms, with a large VC × PT interaction (F(1.7,96.1) = 85.27, p < .001, η²_p = .604): low-VC + high-PT scored highest (~5.52–5.58/9), whereas low PT flattened appeal regardless of VC (~3.9–4.4/9) and high VC blunted the benefit of high PT (d = .24 vs. d = 1.96 at low VC). | figure |
| `DP1`, `DP3` | Study 2, pp. 803–804; Fig. 5; Tables 4–5 | Both VC and PT influenced aesthetic appraisals even at 17 ms masked exposure, with VC stronger at 17 ms (η²_p = .38 vs. .19) and PT matching VC by 33–50 ms (PT × time F(2,79) = 8.83, p < .05), replicating the VC × PT interaction (F(1,79) = 30.85, p < .05, η²_p = .28). | figure |
| `DP1`, `DP3` | §6.4, pp. 806, 809 | *Evidence boundary:* Passive viewing of static company website homepages (17–1000 ms) by young Swiss undergraduates without interactive use or manipulation of specific underlying UI elements. | stated |

## Tullis (1983), *The Formatting of Alphanumeric Displays*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP3` | p. 658 | Unlike narrative prose, formatted displays (menus, panels, forms) are *searched and selectively encoded* rather than read left-to-right, top-to-bottom. | stated |
| `DP3` | pp. 658–659; Figs. 1–2; Table 1, p. 679 | Redesigning a narrative display into a structured, grouped, aligned display cut mean question-answering time from 8.3 s to 5.0 s (Tullis, 1981), accompanied by lower overall density (17.9% → 10.8%), lower local density (58.0% → 35.6%), smaller discrete groups (3 groups averaging 13.3° → 13 groups averaging 5.2°), and 28% lower layout complexity (134 → 96 bits). | figure |
| `DP3` | pp. 662–664 | Empirical search and decision-making studies consistently show that adding irrelevant items beyond what the task needs degrades response time and accuracy (overall density). | stated |
| `DP3` | pp. 664–668; Figs. 3–6 | Local density (packing within the eye's ~5° high-acuity span) follows an inverted-U curve: excessive tightness degrades reading and search via lateral masking, while excessive spread increases eye-movement time. | stated |
| `DP3` | pp. 668–674; Figs. 7–10 | Breaking an undifferentiated block into small, bounded functional groups near the ~5° visual span aids lookup and isolates key items from surrounding noise. | stated |
| `DP3` | pp. 674–677; Figs. 11–12 | Layout complexity (Bonsiepe's information-theoretic distribution order of horizontal and vertical starting positions) drops sharply when items snap to a small number of vertical alignment stops ("tab stops"): Stewart's redesign cut unique horizontal positions from 22 to 6, halving horizontal complexity (140 → 67 bits) and cutting total complexity by 37% (262 → 165 bits). | figure |
| `DP3` | pp. 675, 679–680 | *Evidence boundary:* As of 1983, layout complexity itself lacked isolated controlled empirical testing (and all four metrics were confounded in Tullis 1981); pair with later GUI dialog-layout validation (e.g., Parush, Nadir & Shtub 1998). | stated |

## Uddin & Gutwin (2021), *The Image of the Interface*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP2.2`, `DP1` | §§4.2–4.3, pp. 8–11; Tables 3–4 | Users developed vivid spatial images anchored by four landmark types: **interface layout** (17/20 drew layout first; 15/20 started walkthroughs from the central main workspace), **bounded command groups** (Word/Facebook ≥ 76% verbal accuracy and ≥ 76% nearby-command recall vs. ≤ 44% verbal and ≤ 36% nearby in Reader/Photoshop's ungrouped linear bars), **external and internal corners/edges** (while flat middle menu/tab bars suffered serial-position amnesia — none recalled middle tabs accurately), and **distinctive icon visuals** (shape, size, colour). | figure |
| `DP2.2` | §§4.1.4, 5.1.3, pp. 8, 13; Fig. 9 | Two dynamic layout behaviors broke users' cognitive maps: **responsive reflow across window sizes** (Word rearranging a 2-row Font group into 3 rows on a 13.1-inch laptop, shifting item corners) and **contextually mutating toolbars** (Photoshop's Options Bar — 0/5 users could recall a single tool from it). | stated |
| `DP2.2`, `DP1` | §5.2, p. 14 | Interfaces should support *both* recognition (for novices and visual search) and landmark-backed spatial recall (for the transition to expertise), without overusing artificial landmarks that distract. | stated |
| `DP2.2`, `DP1` | §5.3, p. 14; Table 2, p. 4 | *Evidence boundary:* Small qualitative sample (n = 20, 5 per app, mostly university students aged 18–43), descriptive/correlational rather than controlled experiment (app complexity and command-use frequency co-varied with layout, e.g., Reader is mostly passive reading). | stated |

## van Nimwegen et al. (2006), *Paradox of the Assisted User*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| §2 | p. 917 | Externalizing operator applicability by greying out menu items relieves working memory but in complex software often frustrates users who do not know *why* an item is disabled. | stated |
| §2 | pp. 922–923; Tables 1–2 | Internalization subjects paused significantly longer before their first move (18.9 s vs. 14.4 s, p < .05) and between moves (4.8 s vs. 3.9 s, p < .05), and solved the tasks with significantly fewer superfluous moves (2.46 vs. 4.27, p < .05) in similar total time. | figure |
| §2 | pp. 923–924; Table 3 | Externalization subjects reported feeling stuck ("sometimes I did not know how to proceed") significantly more often (p < .02); Need for Cognition had no significant effect, and no measure favored externalization. | figure |
| §2 | pp. 924–925 | Showing only the outcome of rules (which moves are allowed) encourages display-based trial-and-error rather than plan-based thinking; in domains where errors are costly or understanding underlying rules matters, over-assisting interfaces can be counterproductive. | stated |

## W3C Internationalization — *Text size in translation* (standards guideline)

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP3`, Decision 1 | IBM expansion table | Short English UI strings expand far more in translation than prose: ≤ 10 chars expand to **200–300%** (e.g., `"views"` → German `2.8×`, Italian `3.0×`, French/Portuguese `2.6×`), 11–20 chars to **180–200%**, 21–30 chars to **160–180%**, whereas strings > 70 chars expand to ~130%. | stated |
| `DP3`, Decision 1 | Script height & layout | Non-Latin scripts (e.g., CJK, Thai, Arabic) can require taller vertical line heights or wider glyph metrics even with fewer characters; avoid fixed-width tight containers and allow layouts to reflow naturally. | stated |

## Wacharamanotham, Subramanian, Völkel & Borchers (2015), *Statsplorer*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| §2, `DP5` | pp. 2698–2700; Fig. 5 | In an AB/BA crossover study ($n = 34$ M.Sc. students in pairs; 45 min tool vs. 90 min lecture), the *Statsplorer*-first group outperformed the lecture-first group on the mid-test (+6.96% `[1.47%, 12.46%]`, $d = 0.42, p = .015$, strongest on reporting +7.4% and evaluating procedural knowledge +18.09%) and showed a strong sequence gain on the post-test for **statistical assumptions** (+25.45% `[12.10%, 38.79%]`, $r = 0.58, p = .001$) and conceptual/procedural understanding. | figure |
| §2, `Ideas reported` | pp. 2700–2701 | Participants praised visible assumption checks as a checklist (13 vs. 9), but because the studied version *auto-selected* the test without allowing overrides, users couldn't tell when each test applied (11 vs. 11) and asked for freedom with constraint explanations ("tell me no you can't because of...", 8 vs. 3); moreover, all groups skipped separate visualizations/summaries and read the prose report to understand results (and relied on it in post-test recall). | stated |
| §2, `DP5` | pp. 2697, 2700–2701 | *Evidence boundary:* Study evaluated an earlier prototype lacking the decision tree and alternative-test selector (with report generation on a separate screen); $n = 34$ students in pairs on synthetic datasets (not practicing scientists); uncalibrated custom tests (low power on 2-point over-testing); post-study alternative-test selection was not evaluated for *p*-hacking ("fishing") risk. | stated |

## Wiedenbeck (1999), *The Use of Icons and Labels in an End User Application Program*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP3` | pp. 74–76; Table 1; Figs. 2–3 | In initial learning (Session 1), icons-only users completed significantly fewer tasks, took longer, made more errors, and needed more help than labels-only or icons+labels users, whereas labels-only and icons+labels performed comparably well. | figure |
| `DP3` | pp. 76–79; Tables 1–2; Figs. 4–5 | By Session 2 and 1-week retention, icons-only users caught up on task completion and speed, but icons-only remained rated hardest and least preferred while icons+labels was rated easiest and most preferred. | figure |
| `DP3` | pp. 79–81 | On the post-retention recognition test, icons+labels users learned both the labels and the icons effectively, showing that pairing text with icons gives immediate comprehension without preventing icon learning. | stated |

## Wild & Pfannkuch (1999), *Statistical Thinking in Empirical Enquiry*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| §1.1 | §2.1, p. 225; Fig. 1(a), p. 226 | Statistical investigation follows the PPDAC cycle (Problem, Plan, Data, Analysis, Conclusions, adapted from MacKay & Oldford 1994), with early problem formulation and planning playing a decisive role. | stated |
| §1.1 | Fig. 1(a), p. 226 | Treating "Share and reproduce" as an explicit stage builds on "Communication" under Conclusions for desktop scientific software. | ours |
| §1.1, `DP4` | §2.2.1, pp. 227–228; Fig. 2(b), p. 228 | Statistical thinking relies on *transnumeration* (changing data representations to engender understanding) and continual shuttling between the context sphere and statistical sphere. | stated |
| §2, `DP2` | §2.2.2, p. 231; Fig. 4, p. 231 | Applying any technique involves (1) recognising applicability, (2) applying the method, and (3) interpreting the result in context; steps 1 and 3 are vital and much harder than mechanical application. | stated |
| §2, `DP2.1` | §4, p. 243; Figs. 9–10, pp. 244–245 | Structured thinking tools follow four principles: systemise what you can, stimulate what you cannot with trigger questions, work from overviews and zoom in for detail, and keep the number of steps in any view small. | stated |
| `DP4` | §2.2.2, pp. 229–230 | Clients/researchers are anchored by precedents (*first-in-the-field effect*) and treat raw measured variables as meaningful (*sanctity of the measured variable*), making unexplained transformations or departures hard to trust. | stated |

## Windows Fluent — Feedback & Motion (platform guideline)

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP4`, `V9.1`–`V9.4` | Motion: Timing and easing | Keep UI transitions snappy (~150 ms exit, ≤ 300 ms entrance, scaled by size/distance), use asymmetric decelerate/accelerate easing (`cubic-bezier(0,0,0,1)` entering, `cubic-bezier(1,0,1,1)` exiting), and honour OS reduced-motion preferences by replacing movement with immediate cuts or minimal fades. | stated |
| `DP4`, `interface-design.md` §8 | Controls: InfoBar | Display ongoing app- or view-wide status messages inline inside the layout flow (`InfoBar` with clear severity levels) rather than floating over content or blocking work. | stated |
| `DP4`, `interface-design.md` §8 | Controls: Dialogs (`ContentDialog`) | Reserve blocking modal dialogs sparingly for critical or destructive approvals (avoiding dialog fatigue), and never use modal dialogs for minor inline validation errors. | stated |

## Xia, Araujo, Grossman & Wigdor (2016), *Object-Oriented Drawing*

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `Ideas reported` | pp. 4617–4619; Table 1 | In a 90-min qualitative review with 9 experienced vector-illustration experts (> 5 yr), participants strongly valued reusable/linked styles (9/9 cloning/grouping, 7/9 linking) and localized per-attribute undo/history (9/9) so formatting mistakes did not require undoing geometry edits. | figure |
| `DP2`, `Ideas reported` | pp. 4611, 4618–4619 | Experts also flagged non-discoverable gestures (P6) and choice confusion from too many ways to share attributes (P7, reinforcing `DP2`), while the authors note that on desktop mouse+keyboard form-filling is fast and precise (p. 4611) and floating attribute cards risk overcrowding the canvas on dense attribute sets (p. 4619) — so CurveBook keeps desktop Inspectors rather than adopting pen+touch attribute cards. | stated |
| `DP2`, `Ideas reported` | pp. 4616–4619 | *Evidence boundary:* Small qualitative expert review ($n = 9$) after 25–30 min guided training on a Wacom Cintiq pen+touch prototype lacking path-point editing; no quantitative comparison against desktop tools. | stated |

---

## Visualisation Philosophy / Figure Design referrals

The papers below concern how data is visually encoded in graphs and figures, not application UX. They are recorded here only as Verdict 3 referrals to [Visualisation Philosophy](visualisation-philosophy.md) and [Figure Design](figure-design.md).

| Source | Locator | Routed claim | Target rules |
|---|---|---|---|
| [Weissgerber et al. 2015](https://doi.org/10.1371/journal.pbio.1002128) | Figs. 1–2 | Summary bars hide underlying distributions and paired consistency; show individual observations and connecting lines for paired small-sample continuous data. | [Figure design, F4.1 & F4.8](figure-design.md#4-honest-defaults) |
| [Cleveland & McGill 1984](https://doi.org/10.1080/01621459.1984.10478080) | pp. 531–554 (§4.2, §4.5, §§5.1–5.2, §6, Figs. 16, 24–28) | Position on a common scale beats unaligned stacked bar segments and pie slices for magnitude comparisons (n = 51 per experiment); plotting curve differences directly on their own axis exposes separation patterns hidden in raw curves. | [Figure design, F1.4 & F5.4](figure-design.md#1-principles), [Design language, V10.2](design-language.md#10-figures-and-data-colour) |

---

## Decision log

Resolved design questions settled during drafting. Future decisions continue from 8; never reuse retired IDs.

| # | Question | Decision | Rules |
|---|---|---|---|
| 1 | How do `DP3` labels, icon recognisability, and "no truncation" hold up under localization? | Short UI labels (≤ 10–20 chars) expand **2×–3×** in European languages and need taller line heights in CJK (W3C i18n / IBM; Alameer et al. 2016). In dialogs, menus, tabs, Inspector rows, and status badges, pair icons with text labels and absorb expansion via flexible label widths, stacked label-above-control rows, and clean fallbacks from horizontal peer rows to vertical stacks or dropdowns rather than truncating or breaking alignment stops. **Amended for the Tier-2 toolbar (`R36.3`):** empirical prototyping of mixed `14 pt` inline toolbar labels inside 2-row grids against `22 pt` icon cells and `32 pt` anchors caused 3 competing icon scales, ragged column stops (`V4.11`), duplicate headers (`Import`/`Export`), and forced `Text`/`Sheet`/`Insert` collapses even at `1440 pt` in German. CurveBook therefore locks the Tier-2 toolbar to the **Uniform 2×N Swiss Grid** (`22 pt` uniform icon-only cells, zero inline button labels outside `Aa` and the `Ctrl+K` Search pill, 4 colored scientific workflow landmarks on ~80% neutral ground), preserving first-use discoverability through visible localized group captions, fast rich tooltips (`TooltipSpec`), the labelled Tier-1 menu bar, and bilingual `Ctrl+K` command search (`DP2.3`). | `DP3`, `DP2.3`, `V7.7`, `V8.1`, `V8.6`, `localization.md` |
| 2 | What do scientists need to recognise when they return after time away, and does it warrant its own principle? | Yes — added **`DP6`**. Because suspended goals decay and bare sheet names or scattered notes fail once context is cold, re-orientation relies on perceptually visible content/change/stale cues and project-situated notes (Trafton et al. 2003; Parnin & DeLine 2010), paired with automatic provenance capture during messy exploration and clean separation between personal working history and shareable outputs (Rule, Tabard & Hollan 2018). | `DP6`, `DP4` |
| 3 | What should change on the toolbar when switching *between* sheet types, and how should controls be gridded? | Pin global landmarks at the outer left (`Home`, `File`, `Undo`, `Clipboard`) and right (`Export`, `Pane`, `Help`/`Search`) edges at fixed 2D coordinates across all sheet types; swap only one clearly bounded middle zone as a unit per sheet type (Data Table / Info / Results / Graph / Layout) for high-frequency sheet-level actions, placing elastic whitespace strictly **after** `MiddleContextual`'s trailing divider so no empty void is trapped inside the last middle group. **Amended (`R36.3`):** inside every standard Tier-2 group, enforce the **Uniform 2×N Swiss Grid** — strictly 2 rows per column with aligned vertical rails (`±0.5 pt`, zero 1-row dangling columns), one uniform `22 pt` icon size, zero-width corner pips (`◢`) on pure dropdowns, tight `44 × 36 pt` Mode 2 paired split columns, and 4 Flexoki workflow landmark roles (`Cyan`, `Purple`, `Orange`, `Blue`) on ~80% neutral monochrome utility groups, ensuring zero group collapses at both `1440 × 900` and `1280 × 800` in `en` and `de` while keeping detailed object formatting in the right-hand Inspector and keeping coordinates fixed within each sheet type (`I4.7` "disable, don't hide"; never mutating on sub-selection or reflowing on resize; Uddin & Gutwin 2021; Scarr et al. 2012; Raissi et al. 2020; Tullis 1983). | `DP2.2`, `DP3`, `V2.2`, `V4.8`, `V7.6`, `V7.7`, `V8.1`, `gui-layout-spec.md` |
| 4 | Should CurveBook offer user-controlled workspace or toolbar adaptability? | Defer user-controlled customization to the roadmap. Ship a clean, spatially stable static layout first (`DP2.2`) and never use automatic system-adaptive rearrangement; when customization is added later, make it explicit and user-controlled (Findlater & McGrenere 2004; McGrenere & Moore 2000). | `DP2.2`, `ROADMAP.md` |
| 5 | Where do existing menus make commands hard to find? | Audit CurveBook's menus via a principle-based cognitive walkthrough against three rules rather than blocking on external lab testing: (1) group by scientist task/object, never internal code architecture (`DP1`, Grudin 1989); (2) favour moderate breadth with named sections over deep 3+ level nesting (`DP2.1`, Larson & Czerwinski 1998); and (3) break long flat menus into small bounded sections to avoid serial-position amnesia (`DP2.2`, Uddin & Gutwin 2021; Tullis 1983), backed by command-palette synonyms (`DP2.3`). Track concrete visual/chrome defects as GitHub issues (the `R10.65` inbox was retired on completion) and track structural menu deviations in `design-philosophy.md` §5 / `interface-design.md` §14 (`R36.4`). | `DP1`, `DP2.1`, `DP2.2` |
| 6 | When does an option deserve a menu item of its own? | Keep an option inside its method dialog (`DP2.1`) when it only configures how one analysis or chart computes or displays its output; promote it to a standalone menu item when it creates or transforms a sheet/object independently across workflows or is a frequent cross-sheet action outside a single method's setup. | `DP2.1` |
| 7 | Where do palette synonyms live, and how are they translated? | Canonical English scientific synonyms live alongside the command registry (`UiCommandSpec`), localized synonyms live as `syn.<id>` rows in `crates/ui-egui/locales/catalog.tsv`, and command-palette search indexes both so non-English locales match both local vocabulary and canonical English statistical terms (`DP2.3`, Guo 2018); exact wiring belongs in `localization.md`. | `DP2.3`, `localization.md` |

---

## CurveBook's own choices

Thresholds and conventions CurveBook sets itself (where no single source states the number). Recorded here so they are not mistaken for empirical findings.

| Used in | Locator | Claim | Kind |
|---|---|---|---|
| `DP4`, `design-language.md` §9 | — | High-frequency, low-novelty desktop chrome (context menus, command palette, grid/list navigation) opens at `0 ms` with no entrance animation. | ours |
| `DP3`, `design-language.md` (`V7.4`), `interface-design.md` (`I5.7`) | Seckler et al. 2014 (Table 1, Guideline 10) | Inline horizontal peer option rows use two reconciled binding caps: `≤ 4` short text options for segmented controls (`V7.4`, single line with no wrapping pill clouds) and `≤ 3` short options for inline horizontal radio/checkbox rows in dialogs (`I5.7`), switching to a vertical stack, aligned grid, or dropdown above the cap. Seckler et al.'s Guideline 10 cites `≤ 4`, but tested all 20 guidelines as an unisolated bundle, so the exact `3` vs. `4` distinction remains CurveBook's own choice. | ours |
| `DP3`, `design-language.md` §4 | — | Standardizing control widths and heights *within* each control type is a CurveBook craft convention (Parush et al. 1998 found size variation alone did not affect search time; Ngo et al. 2003 tested only 5 kiosk screens). | ours |
| `DP3`, `design-language.md` §2 | Ango 2023 (<https://stephango.com/flexoki>) | CurveBook uses Flexoki's OKLab-derived inky accent and semantic stops (`600`/`400`/`300`) for restrained chrome chroma, while deliberately departing from Flexoki's warm paper surfaces to keep chrome strictly neutral (`c ≤ 0.004`) next to `#FFFFFF` figure paper (`V3.4`–`V3.5`). | ours |
| `DP3`, `design-language.md` (`V2.2`, `V4.8`, `V7.6`, `V7.7`, `V8.1`, `V8.6`) | Wiedenbeck 1999; Tullis 1983; Alameer et al. 2016 | **Uniform 2×N Swiss Grid Toolbar (`R36.3`):** On the dense Tier-2 toolbar, CurveBook deliberately chooses one uniform `22 pt` icon-only 2-row grid (with `0 pt` corner-pip pure dropdowns, `44 × 36 pt` Mode 2 paired split columns, 4 Flexoki workflow landmark hues on ~80% neutral monochrome chrome, visible localized group captions, rich fast tooltips, the labelled Tier-1 menu bar, and bilingual `Ctrl+K` search) over mixed inline toolbar button labels — trading button-level text for unbroken alignment stops (`V4.11`), one consistent icon scale, and zero group collapses at `1440 × 900` and `1280 × 800` in both `en` and `de` (Decisions #1 & #3). | ours |

---

## Ideas reported

Ideas a triage reported that are not yet UX philosophy principles or requirements. Each stays here until the maintainer places it (`interface-design.md`, `design-language.md`, `ROADMAP.md`, or a principle) or declines it. **Status** is one of: Open; Scheduled; Deferred; Covered by a `DP` rule; Placed (with where); or Declined.

| Idea | Source | Possible home | Status |
|---|---|---|---|
| Guard multi-pane scroll ownership across navigator, data grid, and inspector so wheel/trackpad scrolling does not accidentally hijack adjacent panes | Freiberg 2023 ("Scrolling") | `interface-design.md` / `ROADMAP.md` | Scheduled (R36.1) |
| Use the Recognise → Apply → Interpret loop (Fig. 4, p. 231) and trigger-question drill-down (§4, p. 243) when reviewing analysis setup dialogs and the Analyze menu | Wild & Pfannkuch 1999 | `design-philosophy.md` (`DP2`) / `interface-design.md` | Placed (interface-design.md I5.6) |
| Audit CurveBook's canvas tools and grid interactions for latching modes that should be hold-to-engage (A–B–A, e.g., Space-to-pan vs. sticky Pan tool) | Sellen, Kurtenbach & Buxton 1992 | `interface-design.md` / `ROADMAP.md` | Scheduled (R36.12) |
| Audit destructive actions in CurveBook: replace routine Yes/No confirmations with Undo/deferred-delete where reversible, and use explicit friction (e.g., named action button) where truly irreversible | Norman 1983 | `interface-design.md` | Scheduled (R36.5) |
| Audit CurveBook's shortcut table: reserve memorable hotkeys for genuinely frequent commands and rely on the command palette / menus for the long tail | Grossman, Dragicevic & Balakrishnan 2007 | `interface-design.md` / `crates/ui-egui` | Scheduled (R36.4) |
| Consider keyboard menu mnemonics (e.g., `Alt` menu-bar access on Windows/Linux) or an opt-in shortcut discovery aid rather than expecting passive menu labels to teach shortcuts | Grossman, Dragicevic & Balakrishnan 2007 (p. 1600) | `interface-design.md` / `ROADMAP.md` | Deferred (design-philosophy-scope.md) |
| Check high-precision canvas/inspector interactions and batch workflows against §6: every direct-manipulation drag should have an exact symbolic counterpart in the Inspector, and repetitive multi-sheet tasks should stay scriptable via CLI/MCP | Hutchins, Hollan & Norman 1985 (§6, pp. 335–336) | `interface-design.md` | Covered by DP4 / §1.2 (R36.11) |
| Review disabled menu/dialog options and setup wizards so they state the underlying statistical or structural constraint (rather than opaque greying-out or hand-holding that hides the rule) | van Nimwegen et al. 2006 (pp. 917, 924–925) | `interface-design.md` | Placed (interface-design.md I5.9); Scheduled (R36.4, R36.5) |
| Audit CurveBook's menus and dialogs for "architecture-mirroring consistency" (e.g., grouping commands by engine/crate or data-type taxonomy rather than the scientist's task) | Grudin 1989 (pp. 1170–1171) | `interface-design.md` / `docs/design-philosophy.md` | Scheduled (R36.4) |
| Audit inspectors and dialogs (starting with Graph Inspector) against `DP3`: enforce a strict alignment grid and spacing unity (outer/inter-section margins wider than intra-group gaps), eliminate partial/broken symmetry, standardize control widths, avoid contour/edge crowding, maintain clear figure–ground contrast, limit dominant colours in chrome, replace ragged wrapping pill clouds (color palettes, CVD preview) with aligned pickers/dropdowns, add explicit section boundaries inside expanded disclosures (`Advanced`), unify label conventions, eliminate truncation, and align slider ticks/labels/thumbs to their scale | Tullis 1983 (Figs. 9–12); Ngo, Teo & Byrne 2003 (§2.6, §2.10–2.11); Miniukovich & De Angeli 2015 (Tables 6, 9b) | `design-language.md` / `interface-design.md` | Scheduled (R10.65, R36.5) |
| Add a wireframe / bounding-box "squint check" to UI review (checking within/between-group alignment, explicit group boundaries, and local-density balance) before polishing colours or typography | Ngo, Teo & Byrne 2003 (Tables 3–4); Parush, Nadir & Shtub 1998 (§4.2, §5.2) | `interface-design.md` | Placed (interface-design.md §11.2) |
| Audit the top header/ribbon toolbar for unlabelled domain-specific or abstract icons (pair with short text labels unless universal and high-frequency), ornate/abstract symbols, and mixed filled/outline icon styles | Wiedenbeck 1999 (Tables 1–2, Figs. 2–5); McDougall, de Bruijn & Curry 2000 (Exps. 1–5) | `design-language.md` / `interface-design.md` | Scheduled (R36.3) |
| Verify top toolbar resize/overflow behavior preserves learned 2D coordinates (clean overflow rather than reflowing/rescaling icons) and avoid introducing multi-tab ribbon switching | Scarr, Cockburn, Gutwin & Bunt 2012 (Studies 1–4) | `interface-design.md` / Decision 3 | Scheduled (R36.2) |
| Move concrete `DP3` widget rules (vertical tab-stop alignment columns, outer margin > inner gap, banning wrapping pill clouds, standardized control widths as craft convention, icon+label sizing under 2×–3× short-label localization expansion) into binding specs once philosophy locks | Tullis 1983; Parush et al. 1998; Ngo et al. 2003; Wiedenbeck 1999; W3C i18n | `design-language.md` §4, §7–§8 / `interface-design.md` §5 | Placed (design-language.md V4.11, V7.4, V7.7, V8.2; interface-design.md I5.7) |
| Audit CurveBook's 5–6 chrome icon hues (`V2.2` + Project Navigator) against Christ's interference/unlearned-colour findings and Carter's target-class-size & perceptual-separation findings — keep colour sparse on stable, high-value landmarks/warnings with wide hue separation (watch Blue vs. Cyan and Orange vs. Red) rather than tinting every sheet category row | Christ 1975 (Figs. 5a, 10–12, Table 1); Carter 1982 (Exps. 1–2, Tables 1–3) | `design-language.md` §2 (`V2.2`) / `R10.65` (#2.5, #3.1–#3.2) | Placed (R10.65 #3.1–#3.2, #2.5; completed) |
| Extend `ui_shell_suite::i18n_theme` / `gui_sanity_sweeps` beyond `tr_or` catalog coverage to compare local widget bounding-box invariants (containment, non-overlap, no unexpected row-wrapping) between `en` and `de` | Alameer, Mahajan & Halfond 2016 (Figs. 1, 4–6; Table I) | `docs/localization.md` / `crates/ui-egui/tests` | Scheduled (R36.9) |
| Enforce plain, idiom-free English across UI copy, warnings, and Tier 1 manual pages (universal design for international scientists running in English), and consider lightweight bilingual/canonical-term glosses for statistical terms in localized builds | Guo 2018 (pp. 7–10; Table 4) | `docs/localization.md` / `docs/documentation-design.md` | Placed (localization.md); Scheduled (R36.6) |
| Surface recent-change / content-level resumption cues (e.g., modified/stale summary or situated `Info` notes) when reopening a project rather than relying on bare sheet names in the Navigator, while keeping raw personal working history out of shared exports/methods reports | Parnin & DeLine 2010 (Tables 2–4, Fig. 3, p. 101); Rule, Tabard & Hollan 2018 (pp. 7–10) | `interface-design.md` / `ROADMAP.md` | Scheduled (R36.10) |
| Audit Graph and Layout canvases for screen-reader usability beyond bare AccessKit roles: expose spatial (left-to-right, top-to-bottom) reading order rather than Z-order, announce off-canvas/overlap states and explicit target+change confirmations on edits, and verify focus never traps between canvas and Inspector | Schaadhardt, Hiniker & Wobbrock 2021 (§§4.3–4.6, §5.1); Power et al. 2012 (Tables 2–3) | `interface-design.md` §9 / `crates/ui-egui` | Scheduled (R36.11) |
| Add compact, non-occluding in-situ term/symbol definitions (subtle scent + link to method reference) for unfamiliar statistical terms (*Holm–Šídák*, *Geisser–Greenhouse*, *AICc*, *ROUT Q*) in analysis dialogs and results sheets, paired with on-demand drill-up method overviews | Head et al. 2021 (M1–M6, Table 2); Kulesza et al. 2013 (Figs. 10–14) | `interface-design.md` / `ROADMAP.md` | Scheduled (R36.7) |
| Expand command-palette search beyond single labels to index rich alias lists and plain-language method descriptions, displaying canonical name + brief description in disambiguation results | Furnas, Landauer, Gomez & Dumais 1987 (§§3.5, 4) | `crates/ui-egui` / `docs/localization.md` | Scheduled (R36.6) |
| Audit analysis setup dialogs so the sound default path is visually primary, optional specialist parameters stay subordinate (avoiding "parameter loops"), setup asks study-design facts in plain domain terms without showing live fitted *p*-values, and disabled messages speak to user intent | Carroll & Carrithers 1984 (pp. 801, 805); Jun, Seo, Heer & Just 2022 (§4, §7.4) | `interface-design.md` §5 / `crates/ui-egui` | Placed (interface-design.md I5.6); Scheduled (R36.5) |
| Support persistent, tweakable alignment/distribution guides on the multi-panel Layout canvas that survive manual optical tweaks, and make one-shot align commands reveal their pivot/anchor/selection semantics clearly | Ciolfi Felice et al. 2016 (Studies 1–2, pp. 135–140) | `interface-design.md` / `ROADMAP.md` | Deferred (design-philosophy-scope.md) |
| Design reusable multi-panel Layout templates as "hackable" substrates that propagate shared grid and typography rules while preserving clean per-panel manual overrides without detaching the layout | Maudet et al. 2017 (Studies 1–2, pp. 5055–5062) | `interface-design.md` / `ROADMAP.md` | Deferred (design-philosophy-scope.md) |
| Support linked figure styles across panels and localized style/formatting reset (reverting style without discarding geometry or annotation edits), keeping exact controls in the desktop Inspector rather than floating canvas cards | Xia et al. 2016 (pp. 4611, 4617–4619; Table 1) | `interface-design.md` / `ROADMAP.md` | Deferred (design-philosophy-scope.md; builds on R24.4) |
| Present statistical assumption checks as a visible, drillable checklist alongside the analysis, and integrate plain-language results summaries directly with numeric tables and diagnostic plots so users do not skip diagnostics | Wacharamanotham et al. 2015 (pp. 2695, 2700–2701) | `interface-design.md` / `statistical-philosophy.md` | Covered by R33 (R33.1–R33.8 landed, R33.19 in flight) |
| Surface lightweight data-profiling cues (missingness, mixed types, anomalies) in the Data Table before modeling, and capture structured provenance metadata at natural decision points (naming, exclusions, exports) | Kandel et al. 2012 (§§5.3, 5.5, 7.4) | `interface-design.md` / `ROADMAP.md` | Scheduled (R36.8) |
| Support non-destructive side-by-side comparison of candidate models/transforms (multiples → options → choices) and linked brushing/highlighting between Data Table, Graphs, and Results | Liu, Boukhelifa & Eagan 2020 (§§4.2–4.4); McNamara 2018 (§7) | `interface-design.md` / `ROADMAP.md` | Covered by split view + linked brushing; exclusion sensitivity in `R26.12` |
| Enforce Data Table integrity guardrails: never silently coerce text/IDs into dates or numbers on entry/paste/import, store exclusions/outlier flags and units as structured metadata rather than cell-only formatting, offer column validation and optional read-only raw-table protection, and support TSV alongside CSV for decimal-comma locales | Broman & Woo 2017 (§§1–2, 4–6, 8–10, 12–13) | `interface-design.md` / `ROADMAP.md` | Scheduled (R36.8) |
| Support object- or sheet-scoped selective undo (partial history filtered by target, showing action + object + parameters with live preview and up-front applicability checks) on top of `curvebook-engine` commands | Berlage 1994 (§§3.1–3.4); Xia et al. 2016 (Table 1) | `interface-design.md` / `ROADMAP.md` | Scheduled foundation (R36.12); full UI Deferred (design-philosophy-scope.md) |
| Make every binding spec rule state its reason in one line, and say plainly when the reason is convention rather than evidence, so each rule traces up to a `DP` principle | Working discussion note (2026-12-12), folded in on retirement | `design-philosophy.md` §2 / spec conventions in `design-language.md` and `interface-design.md` | Placed (design-language.md / interface-design.md conventions) |
| Residual sparkline in each row of a fit results table (with an AccessKit text equivalent such as "residuals: no trend; 1 point beyond 2 SD") so systematic lack of fit shows before R² or *p*; optionally a small distribution strip above each Data Table column to expose typos and 1000-fold unit slips during entry (overlaps the Kandel et al. 2012 profiling idea above) | Tufte, *Seeing with Fresh Eyes* (2020), via a retired working note; idea only, book not re-read, so no evidence claim | Visualisation Philosophy / `figure-design.md` / `ROADMAP.md` | Deferred (Visualisation Philosophy / design-philosophy-scope.md) |
| Optional analysis history: record analyses that were run and then deleted or replaced, offered as an appendix to the methods report. Touches the document format (versioning and migration) and what a shared file keeps; needs a design note before code | Tufte, *Seeing with Fresh Eyes* (2020), via a retired working note; idea only, book not re-read, so no evidence claim | `statistical-philosophy.md` / `file-formats.md` / `ROADMAP.md` | Deferred (design-philosophy-scope.md) |
