# CurveBook Interface & Usability Design

> **CurveBook Design Triad:** This specification governs **interaction and usability design** (platform conventions, keyboard shortcuts, micro-copy, dialog contracts, pickers, heuristics U1–U12, Cognitive Dimensions, and Cognitive Walkthroughs). For visual tokens, surfaces, colour science, and iconography, see [`design-language.md`](design-language.md). For user-manual structure, Diátaxis page types, and tutorial authoring, see [`documentation-design.md`](documentation-design.md).

[`design-language.md`](design-language.md) governs how CurveBook looks. This specification governs how CurveBook behaves and whether a bench scientist can use it without friction. Every rule here can be checked by inspecting the running app, its source, and its text, with no user sessions required.

---

## 1. Cross-Platform Conventions & 4-Layer Keyboard Shortcut Stack

Everything in `ui_kit` stays shared across macOS, Windows, and Linux; **only three muscle-memory boundaries adapt by target OS**:

| Convention | macOS | Windows | Linux |
|---|---|---|---|
| **Menu bar** | Native `NSMenu` (`muda`): `CurveBook` app menu (`About CurveBook`, `Settings`, `Hide`, `Quit CurveBook`) plus `Window` menu ahead of `Help`; omits `About` (`Help`), `Settings` (`Edit`), and `Quit` (`File`) from top-level menus when `host_draws_menu_bar == true`. | In-window menu bar (`host_draws_menu_bar == false`): `File › Quit`, `Edit › Settings`, `Help › About CurveBook`. | Same in-window layout as Windows (or native desktop menu bar if provided). |
| **Shortcuts** | Symbolic `⌘`, `⇧`, `⌥`, `⌃` glyphs (`format_shortcut_for_os`). | `Ctrl+`, `Shift+`, `Alt+` labels (`format_shortcut_for_os`) plus secondary `Ctrl+Y` Redo alias alongside `Ctrl+Shift+Z` (`!cfg!(target_os = "macos")`). | Same `Ctrl+`/`Shift+`/`Alt+` labels and secondary `Ctrl+Y` Redo alias as Windows. |
| **Modal footer order** | Unified trailing primary: `[Leading Destructive/Secondary]     [Cancel] [Primary]` (e.g. `[Don't Save]     [Cancel] [Save]`). Lightweight panels such as `About CurveBook` dismiss on `Esc`, outside click, or top-right `×` without a blocking `OK` button. | Unified trailing primary (`[Don't Save]     [Cancel] [Save]`), keeping desktop layout parity and deterministic cross-OS verification. | Unified trailing primary (`[Don't Save]     [Cancel] [Save]`), matching GNOME/GTK4 conventions. |

### 4-Layer Keyboard Shortcut Reference Stack (Precedence Order)

Shortcuts resolve against a clean-room four-layer precedence stack so platform and accessibility ergonomics are never broken by application shortcuts:

1. **OS & Core App (Never override):** Apple HIG, Microsoft Fluent/WinUI, GNOME HIG / KDE Standard Shortcuts, and IBM CUA system actions (`New` `Cmd/Ctrl+N`, `Open` `Cmd/Ctrl+O`, `Save` `Cmd/Ctrl+S`, `Save As` `Cmd/Ctrl+Shift+S`, `Print` `Cmd/Ctrl+P`, `Close Window` `Cmd/Ctrl+W`, `Quit` `Cmd/Ctrl+Q`, `Undo` `Cmd/Ctrl+Z`, `Redo` `Cmd/Ctrl+Shift+Z` + non-macOS `Ctrl+Y`, `Cut`/`Copy`/`Paste` `X`/`C`/`V`, `Find` `Cmd/Ctrl+F`, `Settings` `Cmd/Ctrl+,`, `Zoom In`/`Out`/`Fit` `Cmd/Ctrl+=` / `-` / `0`, `Cycle Pane` `F6`/`Shift+F6`, `Esc`).
2. **Widget Navigation & Accessibility:** **W3C WAI-ARIA Authoring Practices Guide (APG)** patterns for `grid` (`Arrows`, `Shift+Arrows`, `Home`/`End`, `PageUp`/`PageDown`, `F2`, `Enter`/`Tab`, `Delete`/`Backspace`), `tree` (`↑`/`↓`, `←`/`→`), `tablist`, and `dialog`/`menu` focus containment.
3. **Spreadsheet Grid Muscle Memory:** Open tabular keyboard idioms (`Cmd/Ctrl+Arrows` block-edge navigation, `Cmd/Ctrl+Shift+Arrows` selection extension, `Shift+Space` row selection, `Ctrl+Space` column selection, `Cmd/Ctrl+Shift+V` Paste Special).
4. **Modern Workbench & Domain Actions:** Non-overloaded workbench shortcuts (`Cmd/Ctrl+K` Command Palette, `Cmd/Ctrl+B` Project Navigator, `Cmd/Ctrl+Shift+L` Family Strip, `Cmd/Ctrl+Shift+I` Format Inspector, `Cmd/Ctrl+\` Split View, `Cmd/Ctrl+Shift+T` New Data Table, `Cmd/Ctrl+Shift+P` Change Analysis Parameters, `Cmd/Ctrl+Shift+A` Analyze, `Cmd/Ctrl+Shift+G` Change Graph Type).

---

## 2. Micro-Copy, Labeling & Analysis Parameter Dialog Footers

- **Clear micro-copy & stable IDs:** write boolean checkboxes as affirmative noun phrases (`Data points`, `Fitted curve overlay`), never put `…` or `...` on buttons, menus, or text-input placeholders (reserve `…` strictly for runtime text truncation and active progress copy such as `"Listening…"` / `"Solving…"`, and `⋯` for overflow triggers per `R20.15`), prefer `".pzfx files"` and `".prism files"` naming where appropriate for imported project files (specifically allowed over clean-room and branding principles by `AGENTS.md` §1 and `cargo xtask brands`), and decouple concise visible labels (`Gallery`, `Annotations`) from longer Command Palette descriptions (`Toggle Portfolio Gallery`) without renaming stable `UI_COMMANDS` or `FrameInspectMeta` IDs.
- **Labeling, Title Case & eponym typography (`R10.46`):**
  - Use **Title Case** for menu items, commands, buttons, and `Analyze` catalog entries, keeping minor words (`and`, `of`, `for`, `to`, `with`, `by`, `in`, `as`, `from`, `on`, `the`, `a`, `an`) lowercase unless first or last, and preserving lowercase file extensions (`.pzfx file`, `.prism file`), scientific prefixes (`t-Test`, `p-Value`), units, and acronyms (`ANOVA`, `AUC`, `PCA`, `ROC`, `AICc`, `CI`).
  - Write statistical and curve-fitting `Analyze` entries as **noun phrases** (parenthetical method lists such as `Nonlinear Regression (Curve Fit)` or `Cumulative Incidence (Competing Risks)` are allowed); concise Title Case verb phrases are allowed for data-transform actions (`Prune Rows`, `Simulate Data`, `Normalize Data`).
  - Target **four words or fewer** for menu items and commands (matching **U10**).
  - Use an **en dash (`–`, `U+2013`)** for all multi-person eponyms: `Kaplan–Meier`, `Bland–Altman`, `Passing–Bablok`, `Brown–Forsythe`, `Cochran–Mantel–Haenszel`, `Lineweaver–Burk`, `Holm–Bonferroni`, `Holm–Šídák`, `Games–Howell`, `Newman–Keuls`, `Kruskal–Wallis`, `Kenward–Roger`, `Geisser–Greenhouse`. Keep an ASCII **hyphen (`-`)** for compound modifiers (`One-Way`, `Two-Way`, `Three-Way`, `Two-Group`, `One-Sample`, `Chi-Square`, `K-Means`, `t-Test`, `p-Value`).
- **Plain-language error recovery (W3C COGA):** following W3C Cognitive Accessibility guidance (Objective 5: help users avoid and correct mistakes), every validation error, toast, and failed-analysis banner states (1) what happened in plain words, (2) which sheet, column, cell, or option caused it, and (3) one concrete recovery action—never raw error codes or retired shortcut hints.

### Analysis Parameter Dialog Footers

All analysis parameter dialogs (`fit_modal`, `stat_anova_modal`, `stat_params`, and `transform_modals`) share one `ui_kit::render_analysis_param_footer` builder with a fixed button order and two-mode label contract:

- **Canonical left-to-right order:** `Cancel · [Save as Default] · [Method Reference] · [Apply] · Primary`. On wide viewports (`>= 640 pt`), `Cancel · [Save as Default] · [Method Reference]` sit left-aligned and `[Apply] · Primary` sit right-aligned; on compact viewports (`< 640 pt`), all buttons flow in `horizontal_wrapped` in the exact same order.
- **Create mode** (pending create or standalone transform creation): Primary button is **Run Analysis** (`anova.run_analysis`); **Apply** is omitted.
- **Edit mode** (modifying an existing `ResultSheet`): **Apply** (`btn.apply`, commits without closing) precedes Primary **OK** (`btn.ok`, commits and closes).
- **Stable inspection IDs:** `modal.cancel`, `dialog.button.save_default`, `dialog.button.method_ref`, `modal.apply`, and `modal.ok`.

---

## 3. Cognitive Load, Information Scent & Motor Ergonomics

Four quantitative human-factors principles explain why CurveBook structures its pickers, inspectors, and hit targets the way it does:

- **Intrinsic vs. extraneous cognitive load (Sweller, 1988):** statistical design already carries high *intrinsic* load (model choice, multiplicity adjustment, replicate structure). Chrome, redundant dialogs, hidden modes, and ambiguous wording add *extraneous* load and must be eliminated through contextual visibility, single-primary-action surfaces, and sensible defaults.
- **Information scent (Pirolli & Card, 1999):** labels in menus, `Analyze`, Command Palette, and Inspector tabs must carry strong domain cues—naming the method a bench scientist expects (`Nonlinear Regression (Curve Fit)`, `One-Way ANOVA`, `Pairwise Significance`) rather than opaque categories or internal abbreviations—so users can navigate by recognition without trial-and-error clicking.
- **Choice-set restraint (Hick, 1952; Hyman, 1953):** decision time grows logarithmically with the number of equally salient choices. `Analyze` filters by active table archetype first (with a **Show All** toggle for discovery), `New Data Table` separates primary table types from **Additional table types**, and rarely changed statistical options sit behind progressive disclosure.
- **Target size & distance (Fitts, 1954):** acquisition time scales with distance and inversely with target size. Toolbar actions keep `>= 28 pt` hit targets, standalone controls keep `>= 24 × 24 pt` (verified by `wcag_258_target_size`), and frequent next actions (e.g., `View Graph`, `Export Figure`, `Parameters`) sit near the user's current focus rather than across the window.

---

## 4. Usability Guidelines (U1–U12)

Use these twelve inspection guidelines when you design or review a dialog, menu, analysis flow, or message, and to rate the app as a whole.

**How to rate.** For each guideline, record **Met**, **Partly met**, or **Not met**, with evidence (a screen, label, or `file:line`). The ratings across U1–U12 form CurveBook's usability profile; do not collapse them into a single score.

| ID | Guideline | Check by inspection | Basis |
|---|---|---|---|
| **U1** | **Every action shows its result.** | After each command, something visible changes or a message appears. Long work shows progress. Dependent results and graphs update without a manual rerun. | Nielsen 1; Shneiderman 3–4; ISO self-descriptiveness |
| **U2** | **Speak the scientist's language.** | Labels use the term a bench scientist would search for (for example "Nonlinear regression", not only a dose-response wording). Jargon carries a one-line explanation. No internal IDs or code names appear. | Nielsen 2; ISO conformity with user expectations; Pirolli & Card 1999 |
| **U3** | **Same action, same behaviour, same words.** | Every analysis opens, runs, and commits the same way, with the same button names. One concept has one name across menus, dialogs, results, and the manual. | Nielsen 4; Shneiderman 1 |
| **U4** | **Follow the platform.** | Open, Save, drag-and-drop, Undo, Copy, and the system shortcuts behave as the platform guidelines in §1 describe. | Nielsen 4; Apple, Fluent, and GNOME HIGs |
| **U5** | **The obvious next step happens by default.** | Defaults fit the most common experiment. The expected outcome appears without extra configuration (for example a fit is drawn on its linked graph). | ISO suitability for the user's tasks and conformity with user expectations; Norman 2013 |
| **U6** | **Prevent errors; make every change reversible.** | Incompatible options are disabled with a stated reason. Risky input triggers a warning before running. Data changes can be undone, and exclusions never delete values. | Nielsen 3 and 5; Shneiderman 5–6; ISO use error robustness |
| **U7** | **Messages say what happened and what to do.** | Errors and warnings use plain words, name the sheet, cell, or option involved, and offer a fix. No message gives outdated advice (such as a retired shortcut). | Nielsen 9; W3C COGA |
| **U8** | **Recognise, don't recall.** | Options appear where they are needed. Analyses and commands can be found by search. Settings people often need are not hidden under **Advanced**. | Nielsen 6; Shneiderman 8 |
| **U9** | **Keep common tasks short; offer shortcuts.** | Count the actions for each key task below and justify every added step. Frequent actions have a shortcut that menus and the command palette display. | Nielsen 7; Shneiderman 2; Card, Moran & Newell 1980 |
| **U10** | **Show only what matters.** | Menu and button labels stay short (aim for four words or fewer). Rarely used options sit behind progressive disclosure. No two controls do the same thing in the same place. | Nielsen 8; Sweller 1988; Hick 1952 / Hyman 1953 |
| **U11** | **The scientist stays in control.** | Nothing changes the user's data, method, or file without an explicit action. Analyses never switch method silently. Every dialog can be cancelled. | Shneiderman 7; ISO controllability |
| **U12** | **Help is findable and correct.** | Tooltips, in-app hints, and the manual use the same labels as the interface. The manual follows the page-type and tutorial rules in [`documentation-design.md`](documentation-design.md). | Nielsen 10; ISO learnability |

Visual accessibility (contrast, colour-vision safety, focus visibility) is covered by [`design-language.md`](design-language.md) and WCAG 2.2, and is not repeated here.

### Key Tasks for Step Counts (U9)

Count every click, key press, and decision from an empty project to the result. To estimate time, apply the keystroke-level model operators (point, click, keystroke, mental preparation; Card, Moran & Newell 1980). Re-count whenever a change touches one of these paths:

1. Enter an XY dose-response table, fit a 4PL curve, see the curve on the graph, and export a PDF.
2. Enter a column table, run one-way ANOVA with Tukey, and add significance brackets.
3. Import a `.pzfx` file and export one table as CSV.
4. Enter a survival table and run Kaplan–Meier with log-rank.
5. Combine two graphs into a two-panel layout and export it.

---

## 5. Cognitive Dimensions Check (Green & Petre, 1996)

Heuristics U1–U12 catch single-screen issues; the Cognitive Dimensions framework catches structural friction across linked tables, analyses, graphs, and layouts. Inspect these five high-leverage dimensions whenever a workflow spans multiple sheets or revises earlier choices:

| Dimension | Check by inspection in CurveBook |
|---|---|
| **Hidden Dependencies** | Are upstream and downstream links (source tables, derived results, linked graphs, excluded cells, frozen or stale links, and cascading delete/rename effects) visible where the user acts—not only in a separate panel? |
| **Viscosity** | How much work does it take to revise a common choice (switch table archetype, change an analysis model or post-hoc test, swap a graph type, or re-point a layout slot) without deleting and recreating downstream sheets? |
| **Premature Commitment** | Does any dialog or workflow force an early choice (table structure, replicate layout, column roles, axis scale, or export target) that is hard or destructive to change after data are entered? |
| **Juxtaposability** | Can the scientist view and edit related artefacts side by side (data + graph, data + results, two fits, or layout panels) without losing selection context or flipping sheets repeatedly? |
| **Secondary Notation** | Can the scientist record non-computational context where they work (sheet/column notes, callouts, exclusion reasons, or layout labels) without altering the underlying numeric data? |

---

## 6. Streamlined Cognitive Walkthrough (Polson et al., 1992; Spencer, 2000)

To evaluate first-time learnability on the five key tasks above without user sessions, walk each task step by step as a bench scientist opening CurveBook for the first time and answer two questions at every action:

1. **Will the user know what to do at this step?** Is the right control visible, worded in domain terms, and clearly actionable without prior training?
2. **If they do the right thing, will they see progress toward their goal?** Does the interface immediately confirm the result and make the next step obvious?

Record any **No** with the task step, screen, and `file:line`; fix the affordance, label, or feedback in the UI rather than relying on the manual alone.

---

## 7. Review Rule

A pull request that adds or changes a dialog, menu, analysis flow, or user-facing message states in its description which of U1–U12 it affects and how it meets them, and notes any Cognitive Dimensions or Cognitive Walkthrough risk when changing multi-step or linked-sheet workflows.

---

## References

- **Apple Inc.** *Human Interface Guidelines.* <https://developer.apple.com/design/human-interface-guidelines/>
- **Microsoft Corp.** *Windows App Design & Keyboard Interactions (Fluent / WinUI).* <https://learn.microsoft.com/en-us/windows/apps/design/>
- **GNOME Project.** *GNOME Human Interface Guidelines.* <https://developer.gnome.org/hig/>
- **W3C WAI (2023).** *ARIA Authoring Practices Guide (APG).* <https://www.w3.org/WAI/ARIA/apg/>
- **W3C WAI COGA (2021).** *Making Content Usable for People with Cognitive and Learning Disabilities*, W3C Group Note — Objective 5 (Help Users Avoid Mistakes and Know How to Correct Them). <https://www.w3.org/TR/coga-usable/>
- **Card, S. K., Moran, T. P. & Newell, A. (1980).** The keystroke-level model for user performance time with interactive systems. *Communications of the ACM* **23**(7), 396–410. <https://doi.org/10.1145/358886.358895>
- **Fitts, P. M. (1954).** The information capacity of the human motor system in controlling the amplitude of movement. *Journal of Experimental Psychology* **47**(6), 381–391. <https://doi.org/10.1037/h0055392>
- **Green, T. R. G. & Petre, M. (1996).** Usability analysis of visual programming environments: A 'cognitive dimensions' framework. *Journal of Visual Languages & Computing* **7**(2), 131–174. <https://doi.org/10.1006/jvlc.1996.0009>
- **Hick, W. E. (1952).** On the rate of gain of information. *Quarterly Journal of Experimental Psychology* **4**(1), 11–26. <https://doi.org/10.1080/17470215208416600>
- **Hyman, R. (1953).** Stimulus information as a determinant of reaction time. *Journal of Experimental Psychology* **45**(3), 188–196. <https://doi.org/10.1037/h0056940>
- **ISO (2020).** *ISO 9241-110:2020 Ergonomics of human-system interaction — Part 110: Interaction principles.* International Organization for Standardization.
- **Nielsen, J. (1994).** Enhancing the explanatory power of usability heuristics. *Proceedings of CHI '94*, 152–158. ACM. <https://doi.org/10.1145/191666.191729> (the ten usability heuristics, numbered 1–10 above).
- **Norman, D. A. (2013).** *The Design of Everyday Things* (revised and expanded edition). Basic Books.
- **Pirolli, P. & Card, S. (1999).** Information foraging. *Psychological Review* **106**(4), 643–675. <https://doi.org/10.1037/0033-295X.106.4.643>
- **Polson, P. G., Lewis, C., Rieman, J. & Wharton, C. (1992).** Cognitive walkthroughs: A method for theory-based evaluation of user interfaces. *International Journal of Man-Machine Studies* **36**(5), 741–773. <https://doi.org/10.1016/0020-7373(92)90039-N>
- **Shneiderman, B., Plaisant, C., Cohen, M., Jacobs, S., Elmqvist, N. & Diakopoulos, N. (2016).** *Designing the User Interface: Strategies for Effective Human-Computer Interaction* (6th ed.). Pearson (the Eight Golden Rules, numbered 1–8 above).
- **Spencer, R. (2000).** The streamlined cognitive walkthrough method, working around social constraints encountered in a software development company. *Proceedings of CHI 2000*, 353–359. ACM. <https://doi.org/10.1145/332040.332456>
- **Sweller, J. (1988).** Cognitive load during problem solving: Effects on learning. *Cognitive Science* **12**(2), 257–285. <https://doi.org/10.1207/s15516709cog1202_4>
