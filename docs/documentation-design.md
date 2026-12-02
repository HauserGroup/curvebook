# CurveBook Documentation Design

> **CurveBook Design Triad:** This specification governs **user documentation design** (Diátaxis page types, audience tiers, tutorial rules T1–T11, troubleshooting structure, menu-path verification, and release-notes conventions). For visual tokens and iconography, see [`design-language.md`](design-language.md). For interaction rules, micro-copy, and usability inspection, see [`interface-design.md`](interface-design.md).

Apply these rules whenever creating or editing hand-written user guides under `docs/reference/`, `docs/mcp-for-beginners.md`, or GitHub release notes (verified by `cargo xtask docs-site --check` and `manual_menu_paths`).

---

## 1. Core Authoring & Audience Rules

- **Lead with the user's task.** Put the steps a person needs to accomplish first. Keep crate names, Rust struct or enum names, roadmap IDs (`R*.*`), internal `QOL-*` tags, and `.rs` test filenames out of user-facing prose (`docs-site --check` fails on roadmap and `QOL-*` IDs in hand-written guides and reports `.rs` filenames). When citing statistical or fitting validation, name only verified published oracle sources and link to the matching evidence document under `docs/evidence/`.
- **Respect the two-tier audience split.** Every published page carries an `<!-- Audience: Tier 1/2 ... -->` banner (defined in [`release/github-pages.md`](release/github-pages.md#audience-tiers-scientist-guides-vs-technical-references)): **Tier 1 scientist guides** stay short and plain-language, **Tier 2 technical references** hold flags, schemas, equations, and wire formats, and crate paths or roadmap IDs stay in unpublished Tier 3 contributor docs.
- **Reserve `` `code` `` for literal input and output.** Use inline code only for commands, filenames, file extensions, CLI flags, environment variables, keyboard shortcuts, formula syntax, or exact JSON/option keys. Do not wrap ordinary English terms or menu labels in backticks; write menu paths in bold with single angle-quote separators (for example **File › Export**).
- **Write short, scannable prose and compact tables.** Aim for one idea per sentence (roughly 20–25 words or fewer) and use numbered lists for step-by-step procedures. Keep table cells to a concise value or short phrase, and place multi-sentence caveats, guards, or exceptions below the table. Use **bold** only for UI labels and key warnings.
- **Follow repository naming and stability rules.** Prefer lowercase `.pzfx files` and `.prism files` naming (`AGENTS.md` §1), never name competitor products, never hardcode mutable counts in hand-written prose ([Pitfall #2](pitfalls.md#2-hardcoded-headline-counts-going-stale)), and preserve existing `{#anchor}` IDs so inbound links never break.

---

## 2. Diátaxis Four-Quadrant Architecture

Every published page belongs to one of four quadrants (Diátaxis; Procida, [diataxis.fr](https://diataxis.fr/)). Mixing quadrants is the most common reason a page reads unnaturally—for example, a tour that lists every menu is reference material wearing a tutorial's title.

| Quadrant | Reader's question | Orientation | CurveBook home |
|---|---|---|---|
| **Tutorial** | "Teach me; I am new." | Learning-oriented, practical | `reference/desktop-gui.md`, `mcp-for-beginners.md` |
| **How-to / Workflow guide** | "Help me do this task." | Goal-oriented, practical | `reference/workflows/*.md`, `reference/get-started.md` |
| **Reference** | "What exactly does this do?" | Information-oriented, descriptive | `reference/using-the-app.md`, `tables.md`, `analyses.md`, `fitting.md`, `graphs.md`, `files.md`, `settings.md`, `qol.md`, `automation/*`, generated `registry/*` |
| **Explanation / Troubleshooting** | "Help me understand why / fix what broke." | Understanding & diagnosis | `reference/concepts.md`, `reference/troubleshooting.md`, `reference/privacy-security.md` |

Name the page type in the audience banner (for example `<!-- Audience: Tier 1 Scientist Guide (tutorial) — ... -->`). When a page needs material from another quadrant, link to that page instead of absorbing it.

---

## 3. Tutorial Rules (T1–T11)

A tutorial is a lesson, not a tour: the reader learns by doing one real task and succeeding. Apply these rules to `reference/desktop-gui.md` and any future tutorial page:

| Rule | In practice | Basis |
|---|---|---|
| **T1 Promise one concrete outcome.** | Open with what the reader will have made and roughly how long it takes ("By the end you will have fitted a dose-response curve and exported the figure"). | Merrill 2002 (problem-centred); Diátaxis *Tutorials* |
| **T2 One realistic task, one dataset, start to finish.** | Print a small clean-room dataset on the page and carry it through every step. Do not switch examples mid-page. | Carroll 1990 (real tasks first); Merrill 2002 |
| **T3 One path only.** | Give one menu route per action. Leave out alternative routes, shortcut lists, and option catalogues; at most one shortcut, after the menu path. Put the rest in reference pages. | Chandler & Sweller 1991 (extraneous load); Kalyuga et al. 2003 (extra detail that helps experts hinders novices); Carroll & Rosson 1987 |
| **T4 Each step is action plus result.** | Write a step as: the goal (if not obvious), one action, then what the reader should now see. Add "If you see … instead" only for likely mistakes. | van der Meij & Gellevij 2004 (goal, prerequisites, action, reaction, warnings) |
| **T5 Give checkable expected values.** | State the numbers the reader should see (rounded), taken from a verified oracle run of the exact page dataset, so readers know they did it right. | Merrill 2002 (feedback during application) |
| **T6 Plan one problem to notice and fix.** | Build a realistic snag into the data (for example an outlier) and let the reader find and fix it with an ordinary feature. | van der Meij & Carroll 1995 (support error recognition and recovery) |
| **T7 Explain only at the moment of need.** | One or two sentences of "why" beside the step that needs it; link to explanation or reference pages for depth. | Carroll 1990 (minimise reading); Diátaxis *Tutorials* |
| **T8 Show only what the step needs.** | Crop screenshots to the region the step refers to and place each one directly beside that step. Avoid decorative whole-window images. | Chandler & Sweller 1991 (split attention); Clark & Mayer 2016 (contiguity and coherence) |
| **T9 Close the loop.** | End with a short "What you learned" list and "Where next" links to how-to guides and reference pages. | Merrill 2002 (integration) |
| **T10 Teach only verified paths.** | Every GUI step must be performed by a passing five-stage `WorkflowRun` test, cited in an HTML comment beside the step ([Pitfall #6](pitfalls.md#6-treating-semantic-agent-harness-tests-as-proof-of-human-gui-parity)). Expected values (T5) must come from the same engine the test verifies against. | CurveBook rule |
| **T11 Walk it through as a newcomer.** | Before a release, step through the page as someone who has never used CurveBook. At each step, check that the page has already said everything the step needs, that the control is easy to spot, and that the result tells the reader it worked. Fix every gap. | Wharton et al. 1994 (cognitive walkthrough); Carroll 1990 |

How-to / workflow guides (`reference/workflows/*.md`) follow **T4**, **T7**, and **T10**, but may assume the reader knows the basics and may offer alternatives.

---

## 4. Troubleshooting Rules (Symptom → Cause → Fix)

Entries in [`reference/troubleshooting.md`](reference/troubleshooting.md) must follow a uniform three-part pattern so a blocked scientist can scan by what they see on screen:

1. **Symptom:** state the exact error message, warning, or visible behaviour the user sees (never an internal module name).
2. **Cause:** give one plain-language sentence explaining why it happened.
3. **Fix:** give numbered, concrete recovery steps using exact current UI labels or CLI flags. Never document workarounds that contradict the app or cite retired shortcuts.

---

## 5. Menu-Path & Label Sync Rules

- **One concept, one label (U3 & U12):** menu items, button labels, dialog titles, and `Analyze` entries in the manual must match the live desktop app (`crates/ui-egui/src/menus/` and `crates/ui-egui/locales/catalog.tsv`) character for character, including Title Case and en dashes (`–`) in multi-person eponyms ([`interface-design.md` §2](interface-design.md#2-micro-copy-labeling--analysis-parameter-dialog-footers)).
- **Automated verification:** [`crates/ui-egui/tests/r15_shell_suite/manual_menu_paths.rs`](../crates/ui-egui/tests/r15_shell_suite/manual_menu_paths.rs) parses bold **Menu › Item** paths across `docs/reference/**/*.md` and fails if any path drifts from the live menu bar or `Analyze` catalog. Run `cargo test --locked -p curvebook-ui-egui --test r15_shell_suite manual_menu_paths` whenever changing menus, labels, or manual steps.

---

## 6. Release-Notes Conventions

Drafted GitHub releases follow the [Release Notes Template](release/releasing.md#release-notes-template) (adapted from The Good Docs Project, `MIT-0`):

- Group changes into user-facing sections (**Highlights**, **New features**, **Improvements**, **Bug fixes**, **Breaking changes**, **Known issues**).
- Delete any empty section **except** **Known issues** (keep it even if none are new, or link to [`reference/troubleshooting.md`](reference/troubleshooting.md)).
- Write each bullet from the scientist's perspective—what changed and why it helps—without roadmap IDs, crate paths, or raw commit titles.

---

## 7. Documentation PR Checklist

Before merging any change to `docs/reference/` or `docs/mcp-for-beginners.md`, verify:

- [ ] Page has an accurate `<!-- Audience: Tier 1/2 (<Diátaxis type>) -->` banner and does not mix Diátaxis quadrants.
- [ ] Every bold **Menu › Item** path and UI label matches the live app (`manual_menu_paths` passes).
- [ ] Tutorials satisfy T1–T11 and cite passing `WorkflowRun` tests (T10) with oracle-verified expected values (T5).
- [ ] Troubleshooting entries follow **Symptom → Cause → Fix**.
- [ ] No roadmap IDs, `QOL-*` tags, crate paths, competitor names, or hardcoded mutable counts appear in user-facing prose.
- [ ] `cargo xtask docs-site --check` passes cleanly.

---

## References

- **Carroll, J. M. (1990).** *The Nurnberg Funnel: Designing Minimalist Instruction for Practical Computer Skill.* MIT Press. ISBN 978-0-262-03163-9.
- **Carroll, J. M. & Rosson, M. B. (1987).** Paradox of the active user. In J. M. Carroll (Ed.), *Interfacing Thought: Cognitive Aspects of Human-Computer Interaction* (pp. 80–111). MIT Press.
- **Chandler, P. & Sweller, J. (1991).** Cognitive load theory and the format of instruction. *Cognition and Instruction* **8**(4), 293–332. <https://doi.org/10.1207/s1532690xci0804_2>
- **Clark, R. C. & Mayer, R. E. (2016).** *e-Learning and the Science of Instruction* (4th ed.). Wiley. ISBN 978-1-119-15866-0.
- **Kalyuga, S., Ayres, P., Chandler, P. & Sweller, J. (2003).** The expertise reversal effect. *Educational Psychologist* **38**(1), 23–31. <https://doi.org/10.1207/S15326985EP3801_4>
- **Merrill, M. D. (2002).** First principles of instruction. *Educational Technology Research and Development* **50**(3), 43–59. <https://doi.org/10.1007/BF02505024>
- **Procida, D.** *Diátaxis: a systematic approach to technical documentation authoring.* <https://diataxis.fr/>
- **The Good Docs Project.** *Release notes template* (`MIT-0`). <https://gitlab.com/tgdp/templates>
- **van der Meij, H. & Carroll, J. M. (1995).** Principles and heuristics for designing minimalist instruction. *Technical Communication* **42**(2), 243–261.
- **van der Meij, H. & Gellevij, M. (2004).** The four components of a procedure. *IEEE Transactions on Professional Communication* **47**(1), 5–14. <https://doi.org/10.1109/TPC.2004.824292>
- **Wharton, C., Rieman, J., Lewis, C. & Polson, P. (1994).** The cognitive walkthrough method: A practitioner's guide. In J. Nielsen & R. L. Mack (Eds.), *Usability Inspection Methods* (pp. 105–140). Wiley.
