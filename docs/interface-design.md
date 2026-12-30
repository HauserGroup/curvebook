# CurveBook Interface & Usability Design

> **CurveBook design specs.** Guided by the adopted [Design Philosophy](design-philosophy.md) (`DP1`–`DP7`), this spec governs how the desktop app **behaves**: platform conventions, keyboard, focus, commands, dialogs, wording, messages, feedback, non-visual accessibility, and usability review. How the app **looks** is in [`design-language.md`](design-language.md). How the **manual** is written is in [`documentation-design.md`](documentation-design.md). Shell regions and per-surface layouts are in the [GUI layout spec](implementation/gui-layout-spec.md).

The test for every rule here: can a bench scientist who has never opened CurveBook get from their data to a correct, publishable result without friction? Every rule can be checked by inspecting the running app, its source, and its text; no user studies are needed or used.

## How to read this spec

- **Rule IDs.** Interaction rules are `I<section>.<n>` (`I5.1`); usability guidelines are `U1`–`U13`. Cite IDs in reviews, code comments, and pull requests. IDs are never reused.
- **Strength.** **MUST** / **MUST NOT** are binding; **SHOULD** means "do this unless the pull request states a reason"; **MAY** is optional (RFC 2119 / RFC 8174).
- **Rationale.** New or amended rules state their rationale in one line, distinguishing empirical evidence from CurveBook craft convention (see [`design-philosophy.md` §2](design-philosophy.md#2-taking-a-position-and-showing-our-work) and [`design-philosophy-sources.md`](design-philosophy-sources.md#curvebooks-own-choices)).
- **Check.** Each rule ends with how it is checked: a named **gate**, a named **test**, or **review**.
- **Source of truth.** Shortcut bindings live in [`ui_commands.rs`](../crates/ui-egui/src/menus/ui_commands.rs) and [`shortcuts.rs`](../crates/ui-egui/src/menus/shortcuts.rs); labels live in [`catalog.tsv`](../crates/ui-egui/locales/catalog.tsv). This file sets the rules those registries must follow and does not copy their contents.
- **Deviations.** Where the app does not yet meet a rule, the rule is still binding and the gap is listed in [§14 Known deviations](#14-known-deviations).

---

## 1. Platform conventions

Everything in `ui_kit` is shared across macOS, Windows, and Linux, and the app looks the same on all three ([`design-language.md` V1.5](design-language.md#1-principles)). Only what the operating system owns adapts:

| Convention | macOS | Windows | Linux |
|---|---|---|---|
| **Menu bar** | Native menu bar (`host_draws_menu_bar == true`) with a **CurveBook** app menu (**About CurveBook**, **Settings…**, **Hide CurveBook**, **Quit CurveBook**) and a **Window** menu before **Help**. These items are not repeated in **File**, **Edit**, or **Help**. | In-window menu bar: **File › Quit**, **Edit › Settings…**, **Help › About CurveBook**. | Same as Windows. |
| **Shortcut labels** | Symbols `⌘ ⇧ ⌥ ⌃` (`format_shortcut_for_os`) | `Ctrl+`, `Shift+`, `Alt+` | Same as Windows |
| **UI face and glyph rendering** | System face, hinting off | `Segoe UI Variable Text` (else `Segoe UI`), hinting on | Bundled SIL OFL face (else the system sans), hinting on — see [`design-language.md` V5.8](design-language.md#5-typography) |
| **Title bar** | Merged with CurveBook's top strip ([`design-language.md` V3.7](design-language.md#3-surfaces-and-elevation)) | Native title bar | Native title bar |
| **Scrollbars** | Thin overlay bars, shown while scrolling or hovering | Thin, always visible | Same as Windows — see [`design-language.md` V4.9](design-language.md#4-spacing-metrics-and-target-sizes) |

- **I1.1 Follow the platform unless this spec says otherwise.** Open, Save, Undo, clipboard, drag-and-drop, and window behaviour MUST match the platform guidelines (Apple HIG, Microsoft Windows app design, GNOME HIG). Every intentional deviation MUST be listed in this section with its reason. *Check: review.*
- **I1.2 Deliberate deviation: one dialog footer order.** CurveBook uses the trailing-primary order (I5.1) on all three platforms. It matches macOS and GNOME; Windows convention puts the primary button first. Reason: one order keeps muscle memory, documentation, and automated layout checks identical across platforms. *Check: review.*
- **I1.3 Secondary Redo.** Windows and Linux also accept `Ctrl+Y` for **Redo**, alongside `Ctrl+Shift+Z`. *Check: review (fallback in `interaction.rs`).*

---

## 2. Keyboard

Shortcuts resolve through four layers. A higher layer always wins, and a lower layer MUST NOT reuse a combination a higher layer owns.

1. **System and standard application shortcuts:** owned by the operating system and the platform guidelines (I2.2).
2. **Widget navigation:** W3C WAI-ARIA Authoring Practices (APG) patterns: `grid` (arrows, `Shift+Arrows`, `Home`/`End`, `PageUp`/`PageDown`, `F2` to edit, `Enter`/`Tab` to commit, `Delete`/`Backspace` to clear), `tree` (`↑`/`↓` to move, `←`/`→` to collapse and expand), `tablist`, and focus containment in `dialog` and `menu`.
3. **Spreadsheet idioms:** `Cmd/Ctrl+Arrows` jumps to the edge of a data block, `Cmd/Ctrl+Shift+Arrows` extends the selection there, plus row selection, column selection, and **Paste Special** (I2.5).
4. **CurveBook workbench and domain commands:** command palette (`Cmd/Ctrl+K`), panels, split view, new table, analyze, and similar commands, as bound in the registry.

- **I2.1 The registry is the list.** Default bindings are defined only in `ui_commands.rs` / `shortcuts.rs`, and all host shortcuts (including `file.save_as`, `edit.cut`, and `edit.copy`) MUST be seeded in `ShortcutRegistry` rather than handled ad hoc outside it (`ID14`). Default Windows and Linux bindings MUST NOT use `Ctrl+Alt+<letter>` combinations because they collide with European `AltGr` character input (`ID14`). Docs and specs MUST NOT keep their own copy of the full list. Bindings are user-rebindable, and the rebinding editor rejects conflicts. *Rationale (platform convention):* one complete, `AltGr`-safe registry keeps menus, command palette, conflict checks, and rebinding consistent across locales (`DP1`, `DP2`). *Check: tests in `shortcuts.rs`.*
- **I2.2 System shortcuts always win.** CurveBook MUST NOT bind these combinations to anything other than their standard meaning (`Cmd` on macOS = `Ctrl` on Windows and Linux unless noted):
  - **Standard commands, all platforms:** `N` New, `O` Open, `S` Save, `Shift+S` Save As, `P` Print, `W` Close Window, `Z` Undo, `Shift+Z` Redo, `X`/`C`/`V` Cut/Copy/Paste, `A` Select All, `F` Find, `G` Find Next, `Shift+G` Find Previous, `,` Settings, `Esc` cancel or dismiss.
  - **Text styling, all platforms:** `B`, `I`, `U` (bold, italic, underline) belong to text editing whenever a text field has focus. An app-wide binding on `Cmd/Ctrl+B` MAY exist only if it never fires while a text field has focus. `Cmd+I` is also **Get Info** on macOS and MUST NOT be bound app-wide.
  - **macOS:** `Cmd+Q` Quit, `Cmd+H` Hide, `Cmd+Option+H` Hide Others, `Cmd+M` Minimize, `` Cmd+` `` next window, `Cmd+Shift+P` Page Setup, `Cmd+?` Help search, `Cmd+Ctrl+F` full screen, `Cmd+Space` and `Ctrl+Space` (Spotlight and input source), `Cmd+Ctrl+Space` character viewer, `Cmd+Shift+3/4/5` screenshots, `Cmd+Option+Esc` Force Quit.
  - **Windows and Linux:** `Alt+F4` close, `Alt+Tab`, `F1` Help, `F10` and `Alt` menu access, `Shift+F10` context menu, and any combination using the Windows or Super key.

  *Check: review; conflict tests in `shortcuts.rs` for combinations already bound.*
- **I2.3 Focus decides scope.** While a text field (cell editor, note, label, search box) has focus, keys go to text editing first: arrows move the caret, `Cmd/Ctrl+Arrows` move by word or line, and `Cmd/Ctrl+A` selects the text. Grid and workbench shortcuts apply only when the field does not consume the key. *Check: review.*
- **I2.4 Everything reachable by keyboard.** Every command MUST be reachable without a pointer, through a menu, the command palette, or a shortcut. Every frequent command (each step of the key tasks in §11.3) SHOULD have a shortcut seeded in `ShortcutRegistry` (including host shortcuts `file.save_as`, `edit.cut`, `edit.copy`, avoiding Windows/Linux `Ctrl+Alt+<letter>` `AltGr` collisions per `I2.1`, `ID14`), and menus and the palette MUST show it. *Rationale (empirical + platform convention):* reserving memorable, collision-free shortcuts for frequent tasks and displaying them consistently from one registry supports keyboard transitions across locales (`DP2.4`). *Check: tests in `shortcuts.rs`; review.*
- **I2.5 Spreadsheet idioms.** Row selection is `Shift+Space` and column selection `Ctrl+Space` on Windows and Linux. On macOS, column selection MUST use a combination that I2.2 does not reserve. **Paste Special** is `Cmd/Ctrl+Shift+V`. *Check: review.*
- **I2.6 `F6` cycles panes.** `F6` / `Shift+F6` move focus between visible panes ([GUI layout spec §2.4](implementation/gui-layout-spec.md#24-three-way-split-view-targeting--keyboard-focus-contract)). *Check: tests in `shortcuts.rs`; test `split_targeting_parity`.*

---

## 3. Focus, selection, and targeting

- **I3.1 One focused region.** Exactly one pane shows emphasized selection at a time ([`design-language.md` V2.7](design-language.md#2-colour)). *Check: review.*
- **I3.2 Focus returns.** When a dialog, popover, or menu closes, focus MUST return to the control that opened it, or to the nearest surviving control if that one is gone. *Check: review.*
- **I3.3 No focus traps.** Modal dialogs contain focus until closed; non-modal surfaces never trap it. `Esc` closes the innermost dialog, popover, or menu. *Check: review.*
- **I3.4 Split-view targeting.** In Split Comparison, three things are tracked separately and each MUST be visible: the **command target** (the sheet commands act on, `doc.active_sheet_id`, set by a non-mutating `sheet.select`), the **pane assignment** (which sheet shows in which pane), and **keyboard focus plus Inspector target** (with an optional pin, auto-pinned to the graph in the **Data + Graph** preset). Every Inspector and split-grid command passes its `sheet_id` explicitly; **Undo** and **Redo** stay project-wide. The full state table is in [GUI layout spec §2.4](implementation/gui-layout-spec.md#24-three-way-split-view-targeting--keyboard-focus-contract). *Check: test `split_targeting_parity`.*
- **I3.5 Selected-state controls.** Clicking the already-selected option of a pick-one group MUST change nothing and send no engine command (so it adds no undo step). A control whose highlight means "on" MUST turn off when clicked again (returning to the prior manual zoom for footer **Fit**, keeping the current computed width or range for **Auto** bar width and **Auto** axis range, detaching an attached fit overlay, closing an open import-warnings dialog, or closing **New calculated column** while keeping its draft). Switching a pick-one group or visibility toggle away and back within a session MUST restore the settings the user had (Series Display, **Show symbols**, and multivariate plot-mode, colour, and symbol-size channels). Control visuals follow [`design-language.md` §7 V7.4](design-language.md#7-standard-controls-and-states). *Check: tests `r27_8_pick_one_reclick_noop_and_no_undo_step`, `r27_8_on_off_controls_toggle_off_and_round_trip`, and `r27_8_switch_away_and_back_restores_prior_styles` (`ui_shell_suite`).*
- **I3.6 The command target is always on screen.** In Split Comparison, selecting a sheet that is in neither pane (from the Project Navigator, sheet history, or `sheet.select`) assigns it to the focused pane. The status footer's sheet switcher, summary, cursor readout, and zoom readout describe that same sheet. *Check: human-path test (`R29.3`).*

---

## 4. Commands and action hierarchy

- **I4.1 One primary action per surface.** Every UI command and toolbar or dialog slot carries an `ActionRank`: `Primary`, `Secondary`, or `Overflow`. A panel, toolbar, or dialog MUST have at most one `Primary`. A toolbar's primary action MUST be a verb that produces or delivers a result (**Analyze**, **Edit Parameters**, **Export Figure…**); pickers for a mode, type, or format are never primary. *Check: gate in `verify_egui_frame_parity`; review for the verb rule.*
- **I4.2 Predictable overflow.** When a toolbar runs out of room, `Overflow` items move into **⋯** first, then `Secondary` items; left-to-right order is kept and no target shrinks below its minimum ([`design-language.md` V4.6](design-language.md#4-spacing-metrics-and-target-sizes)). Buttons are never clipped. *Check: test `ranked_toolbar_drops_overflow_then_secondary_and_preserves_primary_order` (`top_bar_fit.rs`).*
- **I4.3 Show only what applies; organize menus by task and search in both languages.** Toolbars and inspectors show only actions valid for the active sheet type (within one sheet type, see I4.7), within the control budgets in `RegionBudgets`.
  - **Menu organization ([`design-philosophy-sources.md` Decision #5](design-philosophy-sources.md#decision-log)):** Menus MUST group commands by scientist task and target object — never mirroring internal crate or storage architecture (`DP1`) — break long menus into small bounded sections with named section headers (`DP2.2`), and stay **at most 2 levels deep** (top-level menu → one submenu level), even under narrow-width overflow (`DP2.1`, `ID14`).
  - **Bilingual command-palette search ([`design-philosophy-sources.md` Decision #7](design-philosophy-sources.md#decision-log)):** Command-palette search MUST index canonical English terms, rich aliases, and localized synonyms (`syn.<id>` in [`catalog.tsv`](../crates/ui-egui/locales/catalog.tsv), see [`localization.md`](localization.md)) across commands, analyses, and equations, and MUST keep both the canonical name and a brief description visible even on ellipsized rows (`DP2.3`).
  *Rationale (empirical):* task-aligned shallow menus with named sections avoid serial-position amnesia and deep-navigation overhead (Grudin, 1989; Larson & Czerwinski, 1998; Uddin & Gutwin, 2021; `DP1`, `DP2.1`–`DP2.2`), and bilingual alias indexing overcomes first-try vocabulary mismatch (Furnas et al., 1987; Guo, 2018; `DP2.3`). *Check: gate `check_region_control_budgets` in `verify_egui_frame_parity`; menu-depth and command-palette alias tests (`R36.4`, `R36.6`); review.*
- **I4.4 Primary sheet browser and footer fast-switch route.** The Project Navigator is the primary sheet browser. **Linked sheets** shows the scoped sheet's sources and downstream sheets; split-pane headers assign panes; and the bottom status footer hosts a navigation cluster (Navigator toggle, Back/Forward history, Gallery toggle, five sheet-kind buttons with per-kind MRU recall, and a permanent sheet selector) as a fast-switch shortcut route alongside the Navigator (exempted under U10). *Check: review.*
- **I4.5 Prefer Undo to confirmation.** Reversible actions — including deleting a leaf sheet that has zero downstream dependents (`ID15`) — MUST execute immediately and be reversible via Undo without a confirmation dialog. Reserve confirmation dialogs for actions with cascading downstream impact (such as deleting a sheet with downstream dependents) or truly irreversible actions (overwriting a file, discarding unsaved work). Confirmation dialogs MUST name what will be lost, use a named destructive action button (never bare **Yes**/**OK**), and MUST NOT bind bare `Return`/`Enter` to confirm destructive execution (`I5.2`, [`DP4.4`](design-philosophy.md#dp4-immediate-reversible-and-slip-resistant), `ID15`). *Rationale (empirical):* habitual Yes/No dialogs fail to stop slips, whereas immediate Undo plus deliberate friction on irreversible actions prevents accidental data loss (Norman, 1983; `DP4.4`). *Check: review; destructive-action tests (`R36.5`).*
- **I4.6 Open on the work.** A new project opens with the Project Navigator open and the Trailing Studio (Inspector) collapsed to its rail. The Inspector opens when the user selects something that has settings, or pins it, and the app remembers its last state. Graphs and layouts open at **Fit** in every pane, single or split. *Check: human-path test (`R29.1`, `R29.8`).*
- **I4.7 Disable, don't hide, within one context.** For a given sheet type, the set of toolbar and Inspector actions MUST stay the same while the selection or state changes. An action that applies to the sheet but not to the current selection (for example **Delete** with nothing selected) is shown disabled, with a tooltip that says why, rather than hidden. Hiding it moves the controls beside it and leaves the user wondering where it went. Switching to another sheet type may change the set (I4.3). *Check: human-path test that changes the selection on one sheet and asserts that the action strip's widget IDs and rectangles are unchanged.*
- **I4.8 Scroll ownership and hold-to-engage modes.** Wheel and trackpad scrolling MUST belong strictly to the topmost hit-tested layer (`layer_id_at`), so underlying canvases and frozen grid headers never hijack scrolling inside floating notes, popovers, or adjacent panes (`ID13`). Temporary canvas modes (such as panning) SHOULD use hold-to-engage interaction (`Space`-drag A–B–A) rather than latching tool toggles (`ID13`). *Rationale (empirical + craft convention):* strict topmost scroll ownership prevents accidental viewport hijacking (`DP4.1`), and kinesthetically maintained hold-to-engage modes sharply reduce mode errors compared with latching toggles (Sellen, Kurtenbach & Buxton, 1992; [`DP4.4`](design-philosophy.md#dp4-immediate-reversible-and-slip-resistant)). *Check: multi-pane scroll-isolation and `Space`-drag tests (`R36.1`, `R36.12`); review.*

---

## 5. Dialogs

- **I5.1 One footer order.** Every dialog footer reads, from leading to trailing edge:

  `[Help and secondary actions] [Destructive alternative]        [Cancel] [Apply] [Primary]`

  - Leading side: help and secondary actions such as **Method Reference**, then any destructive alternative such as **Don't Save**.
  - Trailing side: **Cancel**, then **Apply** when present, then the single primary button.
  - Below `640 pt` of available dialog width, buttons wrap in the same order.

  *Check: review.*
- **I5.2 Return and Esc.** `Return` activates the primary button unless it is destructive, in which case nothing is the default. `Esc` is **Cancel**. *Check: review.*
- **I5.3 Apply, OK, and Cancel.**
  - **Apply** commits without closing.
  - The primary commits and closes.
  - **Cancel** closes and discards only the edits made since the last **Apply**; changes already applied stay and can be undone.

  *Check: review.*
- **I5.4 Analysis parameter dialogs** (nonlinear fit, ANOVA, statistics parameters, transforms) share `ui_kit::render_analysis_param_footer`:
  - **Create** mode (new analysis): the primary is **Run Analysis**, and **Apply** is omitted.
  - **Edit** mode (changing an existing results sheet): **Apply**, then the primary **OK**. "OK" is used because the dialog edits the settings of an existing result, the usual meaning of OK in property dialogs on all three platforms.
  - Widget IDs for inspection: `modal.cancel`, `dialog.button.method_ref`, `modal.apply`, `modal.ok`.

  *Check: review.*
- **I5.5 Lightweight panels** (such as **About CurveBook**) have no OK button. They close on `Esc`, a click outside, or the **×** button. *Check: review.*
- **I5.6 Sound default path primary; no setup *p*-values.** Analysis setup dialogs MUST present study-design facts in plain domain terms and keep the recommended default path visually primary, staging specialist parameters behind bounded disclosures with modified-count badges (`DP2.4`, [`DP5`](design-philosophy.md#dp5-explain-complexity-in-place), `ID15`). Setup dialogs MUST NOT compute or display live fitted *p*-values. *Rationale (empirical):* keeping defaults visually primary avoids novice parameter loops (Carroll & Carrithers, 1984), and separating setup from fitted *p*-values prevents unintentional *p*-hacking (Jun et al., 2022; `DP5`). *Check: review.*
- **I5.7 Inline radio and checkbox row cap (`≤ 3`).** Inline horizontal radio or checkbox rows in dialogs MUST be capped at `≤ 3` short options (distinct from [`design-language.md` V7.4](design-language.md#7-standard-controls-and-states)'s `≤ 4` cap for single-line segmented controls). Above 3 options, or when labels are long (accounting for `2×–3×` translation growth per Decision #1), dialogs MUST switch to a vertical stack, aligned grid, or dropdown — never ragged multi-row wrapping pill clouds (`ID15`). *Rationale (craft convention informed by empirical form guidelines):* vertical stacks and grids preserve single-column scanning as labels expand in translation, while the exact `3` vs. `4` split is a CurveBook convention ([`design-philosophy-sources.md`](design-philosophy-sources.md#curvebooks-own-choices)). *Check: `FormCtx` layout guards (`R36.5`); review.*
- **I5.8 Explicit bounded groups inside disclosures.** Expanded **Advanced** or **More** disclosures MUST organize controls into small titled sub-groups with explicit visual separation ([`design-language.md` V4.3, V4.10](design-language.md#4-spacing-metrics-and-target-sizes)), never a flat column dump (`ID15`). *Rationale (empirical):* small bounded groups near the eye's high-acuity span speed visual lookup and isolate specialist controls (Tullis, 1983; `DP3`). *Check: review.*
- **I5.9 Stated constraints on disabled controls.** Every disabled control or option in a menu, toolbar, or dialog MUST state the underlying statistical or structural constraint in user-intent wording via both its hover tooltip and AccessKit `disabled_reason` (`DP2.2`, `DP5`, `ID15`). *Rationale (empirical):* stating the underlying rule supports plan-based understanding rather than opaque trial-and-error (van Nimwegen et al., 2006; Carroll & Carrithers, 1984; `DP5`). *Check: `ui.inspect` (`disabled_reason`) audit; review.*
- **I5.10 In-situ term definitions with subtle scent.** Unfamiliar statistical terms and symbols (*Holm–Šídák*, *Geisser–Greenhouse*, *AICc*, *ROUT Q*, test methods) MUST carry subtle visual scent for compact, non-occluding definitions paired with a drill-up link to deeper method reference context (`DP5`). *Rationale (empirical):* just-in-time definitions with subtle scent support understanding at the point of confusion without manual trips or glossary clutter (Head et al., 2021; Kulesza et al., 2013; `DP5`). *Check: `ui_shell_suite::in_situ_definitions` (`R36.7`); review.*

---

## 6. Micro-copy and labels

- **I6.1 One concept, one name.** A thing has one name across menus, the command palette, dialogs, results, messages, and the manual; the canonical terms are in the [glossary](reference/glossary.md). The command palette MUST show a command's menu label verbatim; it MAY add a muted description. A toolbar button MAY use a shorter label when its tooltip gives the full command name. *Check: review; menu paths in the manual by test `manual_menu_paths`.*
- **I6.2 Capitalisation (English).**
  - **Title Case:** menu items, commands, buttons, tabs, panel and dialog titles, field labels, and **Analyze** entries.
  - **Sentence case:** checkbox, switch, and radio labels; descriptions, hints, tooltips, placeholders, and messages.
  - **Lowercase minor words in Title Case** unless first or last: *a, an, the, and, but, or, nor, as, at, by, for, from, in, of, on, per, to, via, vs., with.*
  - **Keep as written:** file extensions (`.pzfx file`), statistical symbols (`t-Test`, `p-Value`), units, and acronyms (`ANOVA`, `AUC`, `AICc`, `CI`, `PCA`, `ROC`).
  - **All caps:** role and archetype badges (`NUM`, `CAT`, `LBL`, `FX=`, `XY`).

  *Check: test `title_case_and_eponym_en_dash_hygiene` (menus and Analyze catalog); review elsewhere.*
- **I6.3 Ellipsis.** A command label ends with "…" (U+2026, never three periods) when the command needs more input before it runs, such as opening a dialog to collect choices (**Export Figure…**, **Save As…**, **Settings…**). Commands that act at once or just open a view or panel have no ellipsis. "…" also ends truncated text and in-progress text ("Solving…"). Overflow menus use **⋯**. *Check: review.*
- **I6.4 Short labels.** Menu items and commands SHOULD have four words or fewer (U10). Statistical **Analyze** entries are noun phrases and MAY add a method in parentheses (**Nonlinear Regression (Curve Fit)**). Data-transform actions MAY be verb phrases (**Normalize Data**). *Check: review.*
- **I6.5 Eponyms.** Join the names of several people with an en dash (–, U+2013): Bland–Altman, Brown–Forsythe, Cochran–Mantel–Haenszel, Games–Howell, Greenhouse–Geisser, Holm–Bonferroni, Holm–Šídák, Kaplan–Meier, Kenward–Roger, Kruskal–Wallis, Lineweaver–Burk, Newman–Keuls, Passing–Bablok. Use the name order of the original publication. Compound modifiers keep a hyphen (One-Way, Two-Group, Chi-Square, K-Means, t-Test). *Check: test `title_case_and_eponym_en_dash_hygiene`.*
- **I6.6 Checkbox labels say what is on.** A checkbox, switch, or radio label describes the state when it is selected, in affirmative words (**Data points**, **Show all pairs (ns)**), never as a negation (**Hide…**, **Don't…**, **Disable…**) or a "Label: On" pair. *Check: review.*
- **I6.7 Show/hide commands** SHOULD be named after the thing they show (**Project Navigator**), with a checkmark showing its state in menus, rather than **Toggle …**. *Check: review.*
- **I6.8 No internal names.** Labels and messages MUST NOT show command IDs, crate or type names, roadmap IDs, or code names. *Check: review.*
- **I6.9 Imported project files** are called ".pzfx files" and ".prism files" (lowercase extension), as [AGENTS.md §1](../AGENTS.md#1-hard-rules-must) allows. *Check: gate `cargo xtask brands`.*
- **I6.10 Numbers.** Display formatting never changes stored values or calculations; raw clipboard copy and CSV/XLSX/JSON exports preserve full `f64` precision (`SP1.6`). When an estimate is paired with a standard error (SE), display formatting rounds the SE to 2 significant digits, rounds the estimate to the same number of decimal places as its SE, and rounds both confidence-interval endpoints to match the estimate's decimal places (Cole 2015); when no SE is available and no analysis-level significant-figure override is set, estimates fall back to 3 significant digits. *P* values follow the analysis's chosen format (four decimals by default, with `< 0.0001` below the floor; APA, NEJM, or custom) and render unbolded and star-free by default; bolding and `*`/`ns` annotations apply only when opt-in significance stars (`show_significance_stars`) are enabled, as described in [concepts: number formatting](reference/concepts.md#number-and-pvalue-formatting). Decimal separators follow the locale. *Check: tests in `crates/math` and `crates/doc` for `PValueFormat` and SE-driven rounding.*

---

## 7. Messages and errors

- **I7.1 Three parts.** Following W3C cognitive-accessibility guidance (COGA Objective 5), every validation error, notice, and failed-analysis message states:
  1. what happened, in plain words;
  2. which sheet, column, cell, or option caused it;
  3. one concrete way to fix it.

  If no fix exists, the message says so and points to where to get help. *Check: review.*
- **I7.2 Put it where the problem is.** Validation errors appear next to the field or cell involved. Results of an operation (save, export, analysis) appear as a notice. *Check: review.*
- **I7.3 No codes alone, no stale advice.** An error code MAY follow the message, in parentheses, for support; it MUST NOT replace the words. Messages MUST NOT name retired shortcuts or menus. *Check: review.*

---

## 8. Feedback and progress

Response-time limits follow Card, Robertson & Mackinlay (1991) and Nielsen (1993): about 0.1 s feels instant, about 1 s keeps the flow of thought, and about 10 s is the limit of attention.

- **I8.1 Every action shows its result** (U1): something visible changes, or a message appears. *Check: review.*
- **I8.2 Progress.** Work that may take longer than about 1 s SHOULD show a busy indicator where the result will appear. Work that may take longer than about 10 s SHOULD show measurable progress when possible and MUST offer **Cancel**. *Check: review.*
- **I8.3 Derived results stay current.** Results, graphs, and layouts recompute when their inputs change, and a result that cannot recompute shows its stale state (U1, U5). This automatic recomputation is not a change "without an explicit action" under U11: it carries out the user's own edit. *Check: five-stage `WorkflowRun` tests (`LiveEdit` stage).*
- **I8.4 Readouts tell the truth.** Zoom readouts show the real scale (`Fit` on a small pane reads, for example, `63%`, not `100%`), and the **Fit** control reflects the focused pane. *Check: human-path test (`R29.1`).*
- **I8.5 Tooltip rhythm.** The first tooltip appears once the pointer has rested on a control for `0.28 s`. While a tooltip is showing, and for `0.3 s` after it closes, moving to another control shows that control's tooltip at once, so a user can sweep along the icon-only toolbar and read each button without waiting again. *Check: unit test `configure_style_sets_tooltip_timing_and_popup_shadow` (`tokens.rs`).*

---

## 9. Non-visual accessibility

Visual accessibility (contrast, colour, focus visibility, target size) is in [`design-language.md`](design-language.md). This section covers people who use the keyboard only, a screen reader, or other assistive technology.

- **I9.1 Keyboard only.** Every task in §11.3 MUST be completable with the keyboard alone (I2.4). *Check: review.*
- **I9.2 Names and roles.** Every interactive element MUST expose an AccessKit role and an accessible name. The name equals the visible label; for icon-only buttons it equals the tooltip. Truncated labels expose their full text. *Check: ellipsis gate in `verify_egui_frame_parity` (truncated labels); review for the rest.*
- **I9.3 States.** Checked, expanded, selected, and disabled states MUST be exposed to assistive technology, not only drawn. *Check: review.*
- **I9.4 Announcements.** Results that arrive later (analysis finished, export done, save failed) MUST be announced through a live region without moving focus. *Check: review.*
- **I9.5 Tables.** The data grid and results tables expose grid, row, and cell roles with row and column positions. *Check: review.*
- **I9.6 Usable 2D canvas accessibility.** Graph and Layout canvases MUST expose AccessKit nodes in deterministic spatial reading order (top-to-bottom, left-to-right) rather than raw Z-order, surface relative, boundary, and overlap cues on canvas nodes, and announce async completions and explicit canvas edits (*which* object changed and *how*) via AccessKit live regions (`Live::Polite`, `I9.4`, [`DP7`](design-philosophy.md#dp7-usable-accessibility), `ID18`). *Rationale (empirical):* blind screen-reader users rely on spatial reading order, boundary/overlap cues, and explicit object-change confirmation to work effectively on 2D artboards beyond bare accessibility roles (Schaadhardt, Hiniker & Wobbrock, 2021; Power et al., 2012; `DP7`). *Check: AccessKit spatial-order and live-region tests (`R36.11`); `ui.inspect` review.*

### 9.1 Known accessibility failure modes

Check every UI pull request against these recurring `egui`/AccessKit failure modes (especially where `I9.1`–`I9.6` are review-checked):

- **Unlabelled icon or custom-painted controls (`I9.2`):** Icon-only buttons, swatch pickers, and painted hit targets missing an explicit AccessKit label or tooltip matching visible intent.
- **Visual-only state (`I9.3`):** Selected tabs, expanded disclosures, checked toggles, or disabled controls drawn differently without exposing their AccessKit state or `disabled_reason`.
- **Broken modal focus lifecycle (`I2.3`, `I5.5`, `I9.1`):** Opening a modal without moving focus inside it, letting `Tab`/`Shift+Tab` escape behind the backdrop, or closing with `Escape` without restoring sensible focus.
- **Truncated labels hiding full text (`I9.2`):** Ellipsized button/menu/header labels that omit full text from AccessKit.
- **Silent async/status updates (`I9.4`):** Analysis completion, export results, or validation errors rendered only visually without updating the announced status/banner region.
- **Table/grid navigation regressions (`I9.5`):** Data grid or results-table edits breaking grid/row/cell roles or keyboard cell traversal.
- **Raw Z-order or silent canvas edits (`I9.6`):** Graph or Layout canvas nodes emitted in raw Z-order, missing boundary/overlap cues, or changing objects without a `Live::Polite` announcement naming which object changed and how.
- **Agent verification rule (`SHOULD`):** Whenever an agent takes `ui_screenshot` / `ui.screenshot` to verify a UI change, it **SHOULD** also read the AccessKit-backed `ui_inspect` / `ui.inspect` tree on the same state and check roles, labels, focus, and `disabled_reason` (remembering that `ui.inspect` and `ui.screenshot` are diagnostic aids alongside five-stage human-path `WorkflowRun` tests; see [pitfalls.md §6](pitfalls.md#6-treating-semantic-agent-harness-tests-as-proof-of-human-gui-parity)).

---

## 10. Why: cognitive load, information scent, and motor cost

These principles explain the rules above. They are rationale, not separate rules.

- **Cognitive load** (Sweller, van Merriënboer & Paas, 1998). Statistical design already carries high *intrinsic* load: model choice, multiplicity, replicate structure. Chrome, redundant dialogs, hidden modes, and vague wording add *extraneous* load. Hence contextual visibility (I4.3), one primary action (I4.1), and sensible defaults (U5).
- **Information scent** (Pirolli & Card, 1999). People follow labels that name what they are looking for. Hence domain names such as **Nonlinear Regression (Curve Fit)** and **One-Way ANOVA**, not internal categories (U2, I6.8).
- **Menu search** (Cockburn, Gutwin & Greenberg, 2007). Newcomers scan menus item by item, so search time grows roughly linearly with length. Experts know where items are, and their choice time grows only logarithmically (Hick, 1952; Hyman, 1953). Hence **Analyze** lists the analyses that fit the active table first (with **Show All** for discovery), **New Data Table** puts the main table types first, items keep stable positions, and rare options sit behind progressive disclosure (U10).
- **Pointing cost** (Fitts, 1954). Pointing time grows with distance and shrinks with target size. Hence the target minimums in [`design-language.md` V4.6](design-language.md#4-spacing-metrics-and-target-sizes), and frequent next steps (**View Graph**, **Export Figure…**, **Parameters**) placed near where the user is working.

---

## 11. Usability guidelines

Use these guidelines when you design or review a dialog, menu, analysis flow, or message, and to rate the app as a whole.

| ID | Guideline | Check by inspection | Basis |
|---|---|---|---|
| **U1** | **Every action shows its result.** | After each command something visible changes or a message appears. Long work shows progress (I8.2). Dependent results and graphs update without a manual rerun (I8.3). | Nielsen 1; Shneiderman 3–4; ISO self-descriptiveness |
| **U2** | **Speak the scientist's language.** | Labels use the term a bench scientist would search for (**Nonlinear Regression (Curve Fit)**, not only a dose-response wording). Jargon carries a one-line explanation. No internal IDs or code names appear (I6.8). | Nielsen 2; ISO conformity with user expectations; Pirolli & Card 1999 |
| **U3** | **Same action, same behaviour, same words.** | Every analysis opens, runs, and commits the same way, with the same buttons in the same places (I5.1). One concept has one name everywhere (I6.1). | Nielsen 4; Shneiderman 1 |
| **U4** | **Follow the platform.** | Open, Save, drag-and-drop, Undo, clipboard, and system shortcuts behave as the platform guidelines describe (§1, I2.2). | Nielsen 4; Apple, Microsoft, and GNOME guidelines |
| **U5** | **The obvious next step happens by default.** | Defaults fit the most common experiment. The expected outcome appears without extra setup (a fit is drawn on its linked graph, for example). | ISO suitability for the user's tasks; Norman 2013 |
| **U6** | **Prevent errors; make every change reversible.** | Incompatible options are disabled with a stated reason. Risky input triggers a warning before running. Data changes can be undone (I4.5), and excluding values never deletes them. | Nielsen 3 and 5; Shneiderman 5–6; ISO use-error robustness |
| **U7** | **Messages say what happened and what to do.** | Messages follow I7.1–I7.3. | Nielsen 9; W3C COGA |
| **U8** | **Recognise, don't recall.** | Options appear where they are needed. Analyses and commands can be found by search. Settings people often need are not hidden under **Advanced**. | Nielsen 6; Shneiderman 8 |
| **U9** | **Keep common tasks short; offer shortcuts.** | Count the steps for each key task (§11.3) and justify every added step. Frequent actions have shortcuts that menus and the palette show (I2.4). | Nielsen 7; Shneiderman 2; Card, Moran & Newell 1980 |
| **U10** | **Show only what matters.** | Labels stay short (I6.4). Rare options sit behind progressive disclosure. **One home per action:** no two visible, enabled workspace controls perform the same user action on the same effective target (scoped per pane in split view) with the same outcome-affecting options. **Declared catalogue exemptions:** the menu bar, command palette, keyboard shortcuts, the **captioned-group toolbar band**, and the **footer navigation cluster** (Navigator/Inspector toggles, Back/Forward, Gallery toggle, five kind buttons, and permanent sheet selector) are excluded from this workspace duplicate guard as stable global command and navigation catalogues; however, the toolbar band MUST have zero internal duplicates across its own groups, and strict one-home remains enforced across all workspace surfaces (Project Navigator, Linked sheets pane, Trailing Studio, Center Stage, banners, and floating notes). Workspace inventory: [`evidence/user-interface.md`](evidence/user-interface.md#workspace-control-inventory--one-home-per-action-audit-u10-r271a). | Nielsen 8; Sweller et al. 1998; Cockburn et al. 2007 |
| **U11** | **The scientist stays in control.** | Nothing changes the user's source data, chosen method, or files without an explicit action (derived results recompute per I8.3). Analyses never switch method silently. Every dialog can be cancelled. | Nielsen 3; Shneiderman 7; ISO controllability |
| **U12** | **Help is findable and correct.** | Tooltips, in-app hints, and the manual use the interface's own labels (I6.1). The manual follows [`documentation-design.md`](documentation-design.md). | Nielsen 10; ISO learnability |
| **U13** | **Keep familiar work easy as capabilities grow.** | Compare a task that uses the change with a familiar task that does not. Use the [complexity review](#114-complexity-review-u13) to identify and justify any extra decisions, interruptions or relearning. | CurveBook design convention ([DP2.5](design-philosophy.md#dp25-grow-capability-without-growing-complexity)) |

### 11.1 Rating

For each guideline record **Met**, **Partly met** (met on some surfaces or steps but not others; name them), or **Not met**, with evidence (a screen, a label, or `file:line`). Give every problem found a severity (Nielsen, 1994):

| Severity | Meaning |
|---|---|
| 0 | Not a usability problem |
| 1 | Cosmetic; fix if time allows |
| 2 | Minor; low priority |
| 3 | Major; high priority, fix before the next release |
| 4 | Catastrophic; blocks a key task, fix before merging |

The ratings across U1–U13 form CurveBook's usability profile; do not collapse them into one score. Whole-app profiles are dated and recorded in [`evidence/user-interface.md`](evidence/user-interface.md).

### 11.2 Reviewing a change

A pull request that adds or changes a dialog, menu, analysis flow, shortcut, or user-facing message MUST fill in the **Usability** section of the [pull-request template](../.github/pull_request_template.md): which of U1–U13 and which `I` rules (including the §9.1 accessibility failure modes) it affects, how it meets them, and any Cognitive Dimensions (§12) or walkthrough (§13) risk for multi-step or linked-sheet workflows. *Check: review.*

- **Wireframe / bounding-box "squint check" (layout before polish):** Before polishing colour or typography on any new or revised panel, inspector, or dialog, evaluate the surface as plain bounding boxes and verify three structural checks: (1) alignment stops snap cleanly to at most three vertical rails ([`design-language.md` V4.11](design-language.md#4-spacing-metrics-and-target-sizes)), (2) every group has explicit visual boundaries with outer gaps wider than inner gaps (`V4.3`, `V4.10`, `I5.8`), and (3) local density stays balanced with no tight clumps or multi-row wrapping pill clouds (`I5.7`). *Rationale (empirical):* alignment stops, explicit group boundaries, and local-density balance govern visual scanning before colour or typography is applied (Tullis, 1983; Parush, Nadir & Shtub, 1998; Ngo, Teo & Byrne, 2003; `DP3`).

### 11.3 Key tasks for step counts (U9)

Count every click, key press, and decision from an empty project to the result. To estimate time, apply the keystroke-level model (point, click, keystroke, mental preparation; Card, Moran & Newell, 1980). Re-count whenever a change touches one of these paths, and compare with the recorded baseline:

1. Enter an XY dose-response table, fit a 4PL curve, see the curve on the graph, and export a PDF.
2. Enter a column table, run one-way ANOVA with Tukey's test, and add significance brackets.
3. Import a `.pzfx` file and export one table as CSV.
4. Enter a survival table and run Kaplan–Meier with the log-rank test.
5. Combine two graphs into a two-panel layout and export it.
6. Exclude an outlier from task 1 and see the fit and graph update.
7. Change the post-hoc test of the ANOVA from task 2 without recreating any sheet.

The recorded baseline lives in [`evidence/user-interface.md`](evidence/user-interface.md#usability-step-count-baseline-u9-r1060-post-overhaul-recount-r277-r2914--visual-review-12).

### 11.4 Complexity review (U13)

Walk through both tasks before and after the change. For example, when adding a fit equation, check how a scientist finds it and whether fitting a familiar curve now takes more searching or setup. Record any added effort and the reason for it in the existing **Usability** review (§11.2). In a whole-app baseline audit, compare paired routine and specialist tasks against the U9 baseline (§11.3); **Transfer** and **Disruption** apply when evaluating a proposed change.

| Question | What to check |
|---|---|
| **Necessity** | What scientific or workflow problem does this solve, and what happens if we leave it out? |
| **Visibility** | Who needs to see it, when and how often? What warrants a permanent place on screen? |
| **Defaults** | Can a defensible default remove a decision? Which facts must the scientist supply? |
| **Integration** | Can an existing command, group or workflow accommodate the capability? |
| **Impact** | What extra scanning, decisions or interruptions face someone who never uses it? |
| **Simplification** | Which steps or controls can we consolidate or remove? |
| **Discoverability** | How will a first-time user find it? How will a returning user recognise modified settings in a collapsed group, inactive tab or reopened sheet? |
| **Familiarity** | Are common commands placed where returning CurveBook users and scientists following familiar bench conventions look first? |
| **Transfer** | After this change, which existing terms, action sequences and shortcuts are preserved without regression, and which change behaviour? |
| **Disruption** | What benefit justifies any extra navigation or relearning? |
| **Scientific integrity** | Can the scientist still see consequential assumptions, exclusions, warnings, constraints and non-default settings in time to act and reconstruct how the result was obtained? |

*Rationale (CurveBook convention).* A smaller toolbar can force repeated searches. Judge the effort of completing each task, including the cost of relearning it. *Check by review.*

---

## 12. Cognitive Dimensions check (Green & Petre, 1996)

The §11 guidelines cover individual screens and the effort of completing familiar tasks. The Cognitive Dimensions catch structural friction across linked tables, analyses, graphs, and layouts. Check these five whenever a workflow spans several sheets or revises earlier choices:

| Dimension | Question for CurveBook |
|---|---|
| **Hidden dependencies** | Are upstream and downstream links visible where the user acts (source tables, derived results, linked graphs, excluded cells, frozen or stale links, effects of delete or rename), not only in a separate panel? |
| **Viscosity** | How much work does it take to revise a common choice (table type, model, post-hoc test, graph type, layout slot) without deleting and recreating downstream sheets? |
| **Premature commitment** | Does any step force an early choice (table structure, replicates, column roles, axis scale, export target) that is hard to change once data are entered? |
| **Juxtaposability** | Can related items be viewed and edited side by side (data and graph, data and results, two fits, layout panels) without losing selection or flipping sheets? |
| **Secondary notation** | Can the scientist record context where they work (sheet and column notes, callouts, exclusion reasons, layout labels) without changing the data? |

---

## 13. Cognitive walkthrough (streamlined)

To judge first-time learnability without user sessions, walk each key task (§11.3) step by step as a bench scientist opening CurveBook for the first time. At every step answer the two questions of the streamlined method (Spencer, 2000; after Polson et al., 1992):

1. **Will the user know what to do at this step?** Is the right control visible, named in domain terms, and clearly actionable without training?
2. **If they do the right thing, will they know they did it and are making progress?** Does the interface confirm the result and make the next step obvious?

Record every **No** with the task, step, screen, and `file:line`, and fix the control, label, or feedback in the app rather than relying on the manual. The manual's tutorial walkthrough ([`documentation-design.md` T11](documentation-design.md#3-tutorial-rules-t1t11)) uses the same two questions.

---

## 14. Known deviations

Binding rules the app does not yet meet. Close an entry by fixing the app (or changing the rule) and deleting the row in the same pull request.

`D1`–`D7` were closed on `feature/desktop-visual-overhaul` (`R10.60`, `R27.1`–`R27.8`), and `D8`–`D12` opened by the `R29` design rules were closed across `R29`.

| ID | Rule | Gap | Closed by |
|---|---|---|---|
| `ID13` | `I4.8` | `canvas_view` and frozen grid headers intercept wheel scroll over `FloatingNote` overlays without `layer_id_at`; hold-to-engage `Space`-drag panning is unimplemented. | `R36.1`, `R36.12` |
| `ID14` | `I2.1`, `I2.4`, `I4.3` | Long menus lack named section headers, narrow overflow nests 3 levels deep, `Change`/`Insert`/`Edit` mix unrelated tasks, `record_menu_popup_response` reports hardcoded `"modal dialog is active"` to `ui.inspect`, `Cut`/`Copy`/`Save As` are unseeded in `ShortcutRegistry`, and `Ctrl+Alt+<letter>` clashes with European `AltGr`. | `R36.4` |
| `ID15` | `I4.5`, `I5.6`–`I5.9` | `FormCtx` allows 11–15 option wrapping clouds across `two_group`, `stat_params`, `fit_modal`, and `stat_anova_modal`; specialist options are unstaged; `sheet.delete` pops a modal even on zero-dependent leaf sheets with `Enter` bound to delete; `write_conflict` mis-styles `Overwrite` and `Save As`. | `R36.5` |
| `ID18` | `I9.6` | Graph and Layout canvases emit AccessKit nodes in raw Z-order without boundary/overlap cues, and `crates/ui-egui` contains zero `set_live` live regions. | `R36.11` |
| `ID19` | `I2.4`, `V4.11` | Automated i18n checks verify single-locale overlap only and lack cross-locale (`en` vs `de`) differential geometry invariants and localized `gui_sanity_sweeps`. | `R36.9` |

---

## References

- **Apple Inc.** *Human Interface Guidelines* (including *Keyboards* and *Menus*). <https://developer.apple.com/design/human-interface-guidelines/>
- **Card, S. K., Moran, T. P. & Newell, A. (1980).** The keystroke-level model for user performance time with interactive systems. *Communications of the ACM* **23**(7), 396–410. <https://doi.org/10.1145/358886.358895>
- **Card, S. K., Robertson, G. G. & Mackinlay, J. D. (1991).** The information visualizer, an information workspace. *Proceedings of CHI '91*, 181–186. ACM. <https://doi.org/10.1145/108844.108874>
- **Cockburn, A., Gutwin, C. & Greenberg, S. (2007).** A predictive model of menu performance. *Proceedings of CHI 2007*, 627–636. ACM. <https://doi.org/10.1145/1240624.1240723>
- **Fitts, P. M. (1954).** The information capacity of the human motor system in controlling the amplitude of movement. *Journal of Experimental Psychology* **47**(6), 381–391. <https://doi.org/10.1037/h0055392>
- **GNOME Project.** *GNOME Human Interface Guidelines.* <https://developer.gnome.org/hig/>
- **Green, T. R. G. & Petre, M. (1996).** Usability analysis of visual programming environments: A 'cognitive dimensions' framework. *Journal of Visual Languages & Computing* **7**(2), 131–174. <https://doi.org/10.1006/jvlc.1996.0009>
- **Hick, W. E. (1952).** On the rate of gain of information. *Quarterly Journal of Experimental Psychology* **4**(1), 11–26. <https://doi.org/10.1080/17470215208416600>
- **Hyman, R. (1953).** Stimulus information as a determinant of reaction time. *Journal of Experimental Psychology* **45**(3), 188–196. <https://doi.org/10.1037/h0056940>
- **ISO (2020).** *ISO 9241-110:2020 Ergonomics of human-system interaction — Part 110: Interaction principles.*
- **Microsoft Corp.** *Windows app design* and *Keyboard interactions*. <https://learn.microsoft.com/en-us/windows/apps/design/>
- **Nielsen, J. (1993).** *Usability Engineering*, ch. 5 (response-time limits). Academic Press.
- **Nielsen, J. (1994a).** Enhancing the explanatory power of usability heuristics. *Proceedings of CHI '94*, 152–158. ACM. <https://doi.org/10.1145/191666.191729> (the ten heuristics, numbered 1–10 above).
- **Nielsen, J. (1994b).** Heuristic evaluation. In J. Nielsen & R. L. Mack (Eds.), *Usability Inspection Methods* (pp. 25–62). Wiley (severity ratings).
- **Norman, D. A. (2013).** *The Design of Everyday Things* (revised edition). Basic Books.
- **Pirolli, P. & Card, S. (1999).** Information foraging. *Psychological Review* **106**(4), 643–675. <https://doi.org/10.1037/0033-295X.106.4.643>
- **Polson, P. G., Lewis, C., Rieman, J. & Wharton, C. (1992).** Cognitive walkthroughs: A method for theory-based evaluation of user interfaces. *International Journal of Man-Machine Studies* **36**(5), 741–773. <https://doi.org/10.1016/0020-7373(92)90039-N>
- **Shneiderman, B., Plaisant, C., Cohen, M., Jacobs, S., Elmqvist, N. & Diakopoulos, N. (2016).** *Designing the User Interface* (6th ed.). Pearson (the Eight Golden Rules, numbered 1–8 above).
- **Spencer, R. (2000).** The streamlined cognitive walkthrough method, working around social constraints encountered in a software development company. *Proceedings of CHI 2000*, 353–359. ACM. <https://doi.org/10.1145/332040.332456>
- **Sweller, J., van Merriënboer, J. J. G. & Paas, F. G. W. C. (1998).** Cognitive architecture and instructional design. *Educational Psychology Review* **10**(3), 251–296. <https://doi.org/10.1023/A:1022193728205>
- **W3C WAI (2023).** *ARIA Authoring Practices Guide (APG).* <https://www.w3.org/WAI/ARIA/apg/>
- **W3C WAI COGA (2021).** *Making Content Usable for People with Cognitive and Learning Disabilities*, W3C Group Note — Objective 5. <https://www.w3.org/TR/coga-usable/>
