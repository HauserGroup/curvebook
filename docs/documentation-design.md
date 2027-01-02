# CurveBook Documentation Design

> **CurveBook design triad.** This spec governs the **user manual and release notes**: audiences, page types, writing, tutorials, troubleshooting, label sync, and images. How the app **looks** is in [`design-language.md`](design-language.md); how it **behaves** and what its labels say is in [`interface-design.md`](interface-design.md). Website pages are additionally governed by [`release/github-pages.md`](release/github-pages.md).

The manual exists so a scientist can get a correct result and trust it. Every rule here serves that.

## How to read this spec

- **Scope.** Hand-written pages under `docs/reference/` (published as the manual), [`docs/mcp-for-beginners.md`](mcp-for-beginners.md), and GitHub release notes. Generated pages (`docs/commands.md`, `registry/*`) are never edited by hand; change their source registry instead.
- **Rule IDs.** Writing rules are `W<n>`, tutorial rules `T1`–`T11`, other page rules `P<n>`. Cite IDs in reviews.
- **Strength.** **MUST** / **MUST NOT** are binding; **SHOULD** means "do this unless the pull request states a reason"; **MAY** is optional (RFC 2119 / RFC 8174).
- **Check.** Each rule ends with how it is checked: a named **gate**, a named **test**, or **review**. [§8](#8-verification-and-checklist) summarises what is automated. Release notes are checked by review only.

---

## 1. Audiences and page types

**Audience tiers** (defined in [`release/github-pages.md`](release/github-pages.md#audience-tiers-scientist-guides-vs-technical-references)):

- **Tier 1 scientist guides** are short and plain.
- **Tier 2 technical references** hold flags, schemas, equations, and wire formats.
- **Tier 3** contributor docs (unpublished, like this one) hold crate paths and roadmap IDs.

**Page types** follow Diátaxis (Procida). Each published page is exactly one type:

| Type | Reader's need | Oriented to | CurveBook pages |
|---|---|---|---|
| **Tutorial** | "Teach me; I'm new." | Learning by doing | `reference/desktop-gui.md` |
| **How-to** | "Help me do this task" or "Help me fix this." | A goal | `reference/workflows/*.md`, `reference/get-started.md`, `reference/power-users.md`, `mcp-for-beginners.md`, `reference/troubleshooting.md` |
| **Reference** | "What exactly does this do?" | Information | `reference/using-the-app.md`, `tables.md`, `analyses.md`, `analyses/*`, `fitting.md`, `graphs.md`, `files.md`, `settings.md`, `glossary.md`, `automation/*` |
| **Explanation** | "Help me understand why." | Understanding | `reference/concepts.md`, `reference/defaults.md`, `reference/privacy-security.md`, `reference/interpreting-results.md` |

- **P1 One banner per page.** Every published page MUST open with `<!-- Audience: Tier 1 Scientist Guide (<type>) — … -->` or `<!-- Audience: Tier 2 Technical Reference (<type>) — … -->`, where `<type>` is `tutorial`, `how-to`, `reference`, or `explanation`. *Check: gate `cargo xtask docs-site --check` (tier prefix); review (type).*
- **P2 One type per page.** A page MUST NOT mix types. When it needs material of another type, it links to that page. A tour that lists every menu is reference material wearing a tutorial's title. *Check: review.*

---

## 2. Writing rules

- **W1 Lead with the task.** Put the steps the reader needs first; background comes after, or on an explanation page. *Check: review.*
- **W2 Voice.** Address the reader as "you", in the present tense, active voice, and imperative mood for steps ("Select **Analyze**"). *Check: review.*
- **W3 Short sentences.** One idea per sentence, about 20 words or fewer. Use numbered lists for procedures. Keep table cells to a value or short phrase; put caveats below the table. *Check: gate `cargo xtask docs-site --check` (Tier 1 average sentence length and code density ceilings, `TIER1_MAX_*` in `xtask/src/docs_site/verify/readability.rs`); review.*
- **W4 No internals.** User-facing prose MUST NOT contain roadmap IDs (`R*.*`), `QOL-*` tags, crate or Rust type names, or `.rs` file names. To cite statistical validation, name the published reference and link the evidence page under `docs/evidence/`. *Check: gate `cargo xtask docs-site --check`.*
- **W5 Interface words exactly.** Use the app's own labels, character for character, and the canonical terms in the [glossary](reference/glossary.md) ([`interface-design.md` I6.1](interface-design.md#6-micro-copy-and-labels)). *Check: test `manual_menu_paths` for menu paths; review for other labels.*
- **W6 Formatting.**
  - **Bold** marks UI labels and key warnings only.
  - Menu paths are bold with spaced `›` (U+203A) separators: **File › Export Figure…**.
  - `Code` marks literal input and output only: commands, file names and extensions, flags, environment variables, formula syntax, JSON keys. Ordinary words and menu labels are never in code.
  - Keyboard shortcuts are written once for all platforms in code: `Cmd/Ctrl+K`. Keys without a modifier are written alone: `F6`.

  *Check: review.*
- **W7 Numbers and notation.**
  - Statistical symbols are italic: *P*, *t*, *F*, *R*², *n*. Results are reported the way the app shows them ([concepts: number formatting](reference/concepts.md#number-and-pvalue-formatting)).
  - Use the minus sign `−` for negative numbers in prose; keep ASCII `-` in code and in values the reader types.
  - Put a space between a number and its unit (`10 mM`), except `%` and `°`.

  *Check: review.*
- **W8 No mutable counts.** Never hard-code counts that change (analyses, commands, locales, tests) in hand-written prose ([pitfall #2](pitfalls.md#2-hardcoded-headline-counts-going-stale)). *Check: review.*
- **W9 Stable anchors.** Keep existing `{#anchor}` IDs when a heading changes, so inbound links never break. *Check: gate `cargo xtask docs-site --check` (link and fragment check).*
- **W10 Neutral naming.** Never name competitor products (except the narrow migration heading and footer non-affiliation disclaimer on the homepage explicitly permitted in [clean-room.md](clean-room.md#clean-room-boundaries--neutral-naming)); call imported project files ".pzfx files" and ".prism files" ([AGENTS.md §1](../AGENTS.md#1-non-negotiable-principles)). *Check: gate `cargo xtask brands`.*
- **W11 Accessible pages.**
  - Headings go in order (no skipped levels).
  - Link text names the destination (never "click here").
  - Tables have a header row.
  - Every image has alt text that says what the reader should notice, not what the image is ("The fitted curve passes through all points except the 98.5 replicate", not "Screenshot of graph").

  *Check: review.*
- **W12 Screenshots.**
  - Show the actual desktop application window (`1440×900`, `Light` theme, English locale, with real app chrome such as the menu bar, toolbar, Navigator, and active sheet or dialog) rather than floating cutouts, and place each image next to the step or section it illustrates.
  - Only use a zoomed crop when a full-window screenshot cannot legibly show a tiny detail.
  - Re-capture when the interface shown changes.
  - Every screenshot must earn its place by showing a concrete state the reader should recognize.

  *Check: gate `cargo xtask screenshots --check` (dimensions and integrity); review.*
- **W13 Statistical and figure copy.** Published docs, tutorials, and release notes MUST follow [`statistical-philosophy.md`](statistical-philosophy.md) and [`visualisation-philosophy.md`](visualisation-philosophy.md):
  - Lead with the estimate, its uncertainty (e.g., 95 % CI), and *n*; never use a bare `±` or "error" without naming SD, SEM, or CI (`SP1.1`, `SP1.2`, `VP4.1`).
  - Report numeric *P* values without binary "significant / not significant" verdicts or `"small"`/`"medium"`/`"large"` effect-size labels (`SP1.3`, `SP1.5`, `SP7.2`).
  - Never describe non-rejecting assumption checks as `"passing"` or confirming an assumption (`SP7.3`), and never recommend preliminary normality or variance pretest switching (`SP3.4`).
  - Treat flagged outliers as candidates and require a recorded reason plus an all-data comparison whenever excluding data (`SP5.3`–`SP5.5`).

  *Check: review.*

---

## 3. Tutorial rules (T1–T11)

A tutorial is a lesson, not a tour: the reader learns by doing one real task and succeeding. These rules apply to every tutorial page.

| Rule | In practice | Basis |
|---|---|---|
| **T1 Promise one concrete outcome.** | Open with what the reader will have made and about how long it takes ("By the end you will have fitted a dose-response curve and exported the figure"). | Merrill 2002; Diátaxis *Tutorials* |
| **T2 One realistic task, one dataset, start to finish.** | Print a small original dataset on the page and use it in every step. Do not switch examples. | Carroll 1990; Merrill 2002 |
| **T3 One path only.** | Give one menu route per action and at most one shortcut, after the menu path. Leave alternatives, shortcut lists, and option catalogues to reference pages. | Chandler & Sweller 1991; Kalyuga et al. 2003; Carroll & Rosson 1987 |
| **T4 Each step is action plus result.** | Write the goal (if not obvious), one action, then what the reader should now see. Add "If you see … instead" only for likely mistakes. | van der Meij & Gellevij 2004 |
| **T5 Give checkable expected values.** | State the numbers the reader should see, rounded, taken from an engine run of the exact page dataset. | Merrill 2002 |
| **T6 Plan one problem to notice and address.** | Build a realistic snag into the data (for example, a documented pipetting or data-entry error that the reader inspects and excludes with a recorded reason while keeping the all-data comparison visible, or a missing unit/axis range) and let the reader resolve it with an ordinary feature (`SP5.3`–`SP5.5`, `SPA13`). | van der Meij & Carroll 1995 |
| **T7 Explain only at the moment of need.** | One or two sentences of "why" beside the step that needs it; link to explanation pages for more. | Carroll 1990; Diátaxis *Tutorials* |
| **T8 Show the real app at each key state.** | Follow W12; place a full-window app screenshot beside each step that benefits from a visual checkpoint, so the reader sees where controls live in the actual interface rather than isolated cutouts. | Chandler & Sweller 1991; Clark & Mayer 2016 |
| **T9 Close the loop.** | End with a short "What you learned" list and "Where next" links to how-to and reference pages. | Merrill 2002 |
| **T10 Teach only verified paths.** | Every GUI step MUST be covered by a passing five-stage `WorkflowRun` test. Name the test in an HTML comment directly above the first step it covers, with the step range (`<!-- Verified GUI path (steps 1–7): <test name> -->`). Expected values (T5) come from the same engine that test checks against, recorded in an HTML comment ([pitfall #6](pitfalls.md#6-treating-semantic-agent-harness-tests-as-proof-of-human-gui-parity)). | CurveBook rule |
| **T11 Walk it through as a newcomer.** | Before a release, step through the page as someone who has never used CurveBook. At each step ask the two walkthrough questions in [`interface-design.md` §13](interface-design.md#13-cognitive-walkthrough-streamlined), and also check the page has already said everything the step needs. Fix every gap. | Spencer 2000; Carroll 1990 |

*Check: test `manual_menu_paths` (`manual_t10_verified_gui_paths_exist_in_human_wf_suite`) verifies that every cited `human_wf_*::*` test exists in `crates/ui-egui/tests/human_wf_suite/`; T1–T9, T11, and step-by-step T10 coverage by review.*

---

## 4. How-to, reference, and explanation pages

- **P3 How-to guides** follow T4, T7, and T10. They MAY assume the basics and MAY offer alternatives. The title names the goal ("Convert .pzfx files to CSV"). *Check: review.*
- **P4 Reference pages** describe, completely and neutrally, what each option, analysis, or format does. They are organised like the product (one section per menu, analysis, or table type), not like a task. They do not teach or persuade. *Check: review.*
- **P5 Explanation pages** answer "why" and "what does this mean" (methods, assumptions, design choices) and link to reference pages for details. *Check: review.*
- **P12 Document defaults always.** Every new option, analysis, user preference, or CLI/MCP parameter MUST document its default value in both its code schema or registry (`preferences_schema()`, `CLI_COMMANDS`, `CommandSpec` / `SchemaNode`, MCP tool catalog) and the owning user reference page (`docs/reference/`). Deliberate statistical or figure defaults MUST also state their rationale, when they apply, and a reviewer-ready sentence in `ALL_STATISTICAL_DEFAULT_RATIONALES` (`crates/doc/src/analysis/assumptions.rs`, [`statistical-philosophy.md` `SP4.1`](statistical-philosophy.md#sp4-deliberate-transparent-defaults-familiar-methods-stay-beside-them)) and in `docs/reference/defaults.md`, with an **Action needed** entry in `docs/release/unreleased-notes.md` whenever a default changes for new analyses or graphs. *Check: gates `cargo xtask schemas --check`, `cargo xtask commands --check`, `cargo xtask docs-site --check`; review.*

---

## 5. Troubleshooting

[`reference/troubleshooting.md`](reference/troubleshooting.md) is a problem-oriented how-to page. Every entry follows **Symptom → Cause → Fix**:

- **P6 Symptom.** The heading is what the reader sees: the exact message text, or the visible behaviour. Never an internal module name. Exact message text makes the entry findable by search. *Check: review.*
- **P7 Cause.** One plain sentence on why it happened. *Check: review.*
- **P8 Fix.** Numbered steps using current interface labels or CLI flags. Never describe a workaround that contradicts the app, and never cite a retired shortcut. *Check: review.*

---

## 6. Labels and menu paths

- **P9 Match the app.** Menu items, buttons, dialog titles, tabs, and **Analyze** entries in the manual MUST match the app (`crates/ui-egui/src/menus/`, `crates/i18n/locales/catalog.tsv`) character for character, including Title Case, "…", and en dashes in eponyms ([`interface-design.md` §6](interface-design.md#6-micro-copy-and-labels)). *Check: see the scope note.*
- **Scope of the automated check.** The test suite [`manual_menu_paths`](../crates/ui-egui/tests/ui_shell_suite/manual_menu_paths.rs) checks three things automatically:
  1. Every bold **Menu › Item** path in `docs/reference/**/*.md` and `docs/mcp-for-beginners.md`, plus every `<strong>Menu › Item</strong>` path in all landing pages under `docs/*.html` (excluding `docs/404.html`), against the live curated menu bar (with explicit non-menu-bar OS, third-party client, and Welcome Hub exceptions listed in `NON_MENU_BAR_PATHS`).
  2. Selected **Analyze** catalog and dialog labels (`manual_analyze_catalog_and_dialog_labels_match_ui`).
  3. Every `T10` `<!-- Verified GUI path ... -->` citation (`human_wf_*::<fn>`) in `docs/reference/**/*.md` against `crates/ui-egui/tests/human_wf_suite/` (`manual_t10_verified_gui_paths_exist_in_human_wf_suite`).

  Other button labels, dialog titles, tabs, and step-by-step T10 coverage remain checked by review. Run it whenever you change menus, labels, or manual steps:

  ```bash
  cargo test --locked -p curvebook-ui-egui --test ui_shell_suite manual_menu_paths
  ```

---

## 7. Release notes

Draft GitHub releases follow the [release notes template](release/releasing.md#release-notes-template) (adapted from The Good Docs Project, `MIT-0`).

- **P10 Sections.** Group changes as **Highlights**, **New features**, **Improvements**, **Bug fixes**, **Breaking changes**, and **Known issues**. Delete empty sections, except **Known issues**: always keep it, and if there is nothing new to report, link to [troubleshooting](reference/troubleshooting.md). *Check: review.*
- **P11 Scientist's view.** Each bullet says what changed and why it helps, in the reader's words, without roadmap IDs, crate paths, or raw commit titles. *Check: review.*

---

## 8. Verification and checklist

| Check | Verifies | Rules |
|---|---|---|
| `cargo xtask docs-site --check` | Audience banner tier; no roadmap IDs, `QOL-*` tags, `.rs` references, or repository paths in published guides; Tier 1 readability ceilings; links and fragments | P1, W3, W4, W9 |
| `manual_menu_paths` test | Bold menu paths in `docs/reference/**/*.md`, `docs/mcp-for-beginners.md`, and all `docs/*.html` (excluding `404.html`) exist in the app; every `T10` `Verified GUI path` `human_wf_*::*` citation resolves to a real test function | W5, P9 (menu paths), T10 (test names) |
| `cargo xtask brands` | No competitor names | W10 |
| Review | Everything else, including page type, tutorial rules T1–T9 & T11, T10 step coverage, defaults prose (P12), images, and release notes | — |

Before merging a change to `docs/reference/` or `docs/mcp-for-beginners.md`:

- [ ] The banner names the right tier and page type, and the page sticks to that type (P1, P2).
- [ ] Every label matches the app, and `manual_menu_paths` passes (W5, P9).
- [ ] Tutorials satisfy T1–T11; every cited `WorkflowRun` test name passes `manual_menu_paths` and its test passes (T10).
- [ ] New or changed options, preferences, CLI/MCP parameters, or statistical/figure defaults document their default values in code schemas/registries and user reference, with `SP4.1` rationales and reviewer sentences where applicable (P12).
- [ ] Troubleshooting entries follow Symptom → Cause → Fix (P6–P8).
- [ ] No internals, competitor names, or hard-coded counts (W4, W8, W10).
- [ ] Every new image has alt text and follows W12.
- [ ] Statistical and figure copy satisfies W13 (estimates with CI and *n*, no bare `±`, no `"passing"` assumption checks, no pretest switching, and no `"small/medium/large"` effect-size labels).
- [ ] `cargo xtask docs-site --check` passes.

---

## References

- **Carroll, J. M. (1990).** *The Nurnberg Funnel: Designing Minimalist Instruction for Practical Computer Skill.* MIT Press. ISBN 978-0-262-03163-9.
- **Carroll, J. M. & Rosson, M. B. (1987).** Paradox of the active user. In J. M. Carroll (Ed.), *Interfacing Thought: Cognitive Aspects of Human-Computer Interaction* (pp. 80–111). MIT Press.
- **Chandler, P. & Sweller, J. (1991).** Cognitive load theory and the format of instruction. *Cognition and Instruction* **8**(4), 293–332. <https://doi.org/10.1207/s1532690xci0804_2>
- **Clark, R. C. & Mayer, R. E. (2016).** *e-Learning and the Science of Instruction* (4th ed.). Wiley. ISBN 978-1-119-15866-0.
- **Kalyuga, S., Ayres, P., Chandler, P. & Sweller, J. (2003).** The expertise reversal effect. *Educational Psychologist* **38**(1), 23–31. <https://doi.org/10.1207/S15326985EP3801_4>
- **Merrill, M. D. (2002).** First principles of instruction. *Educational Technology Research and Development* **50**(3), 43–59. <https://doi.org/10.1007/BF02505024>
- **Procida, D.** *Diátaxis: a systematic approach to technical documentation authoring.* <https://diataxis.fr/>
- **Spencer, R. (2000).** The streamlined cognitive walkthrough method, working around social constraints encountered in a software development company. *Proceedings of CHI 2000*, 353–359. ACM. <https://doi.org/10.1145/332040.332456>
- **The Good Docs Project.** *Release notes template* (`MIT-0`). <https://gitlab.com/tgdp/templates>
- **van der Meij, H. & Carroll, J. M. (1995).** Principles and heuristics for designing minimalist instruction. *Technical Communication* **42**(2), 243–261.
- **van der Meij, H. & Gellevij, M. (2004).** The four components of a procedure. *IEEE Transactions on Professional Communication* **47**(1), 5–14. <https://doi.org/10.1109/TPC.2004.824292>
