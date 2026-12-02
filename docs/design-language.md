# CurveBook Design Language

CurveBook is a scientific data, statistics, and graphing workstation whose interface stays quiet so tables, equations, and figures carry the visual weight. Its design system pairs perceptual colour science and accessibility standards with flat, surface-first desktop hierarchy inspired by native desktop platform conventions.

Every visual token and standard control primitive lives in one canonical theme and widget boundary—[`crates/ui-egui/src/theme.rs`](../crates/ui-egui/src/theme.rs) (`ThemeSeeds`, `UiThemeSpec`) and [`crates/ui-egui/src/egui_shell/`](../crates/ui-egui/src/egui_shell/mod.rs) (`mod.rs`, `ui_kit.rs`, `widgets.rs`)—applied uniformly across every pane, inspector, and dialog and policed by `cargo xtask design-tokens`.

This specification documents the implemented desktop design system landed across [`R15.10`](history/roadmap/r15.md#r1510-scientific-visual-design-language-derived-oklaboklch-tokens--structural-hierarchy-gates) and [`R20`](history/roadmap/r20.md#r20-desktop-gui-visual-system--layout-overhaul). For shell regions, responsive breakpoints, and split-view interaction contracts, see the [GUI layout specification](planning/gui-layout-spec.md).

---

## 1. Opaque Surface Tiers & OKLab / OKLCH Colour System

Interface colours are derived deterministically from perceptual seeds in `ThemeSeeds` (`crates/ui-egui/src/theme.rs`) rather than hand-tuned RGB triples:

- **Neutral slate ramp:** stepped evenly in OKLab lightness (`curvebook_palette::oklab_even_steps`) with near-zero chroma so chrome, panels, recessed tracks, content planes, dividers, and text share a single neutral axis across `Light`, `Dark`, and `HighContrast`.
- **Single restrained accent:** one moderate-chroma slate-indigo seed stepped in cylindrical OKLCH with chroma-reduction gamut mapping (`Oklch::to_rgba8_gamut_mapped`) so hover, active, focus, and primary-button states keep consistent hue without sRGB clipping.
- **Semantic status & provenance seeds:** dedicated lightness-calibrated seeds for `error`, `warning`, `stale`, live-link provenance, and variable-role badges (`NUM`, `CAT`, `LBL`, `FX=`).
- **Three opaque neutral surface tiers (surfaces replace borders):** instead of outlining every button, chip, and group in `1 pt` grey boxes, hierarchy comes from three opaque neutral background levels:
  1. **`surface_chrome` (`app_bar` / `panel_bg`):** top bars, leading and trailing docks, and the bottom status footer.
  2. **`surface_recessed`:** shared tracks behind segmented controls, inline filter/search wells, inset section wells, and the figure `canvas_mat`.
  3. **`surface_content` (`surface_bg`):** primary workspace sheets—the contiguous data grid, result tables, notes, and figure paper (`paper_white`).
  - *Dark Mode elevation:* higher surface tiers step **lighter** in OKLab lightness (never darker) so elevated controls, sheets, and popovers stay legible without heavy borders.
  - *HighContrast mode:* preserves explicit structural borders alongside surface steps so every interactive boundary remains unmistakably delineated.
- **Quiet `divider` vs. `input_border`:** subtle structural hairlines (`divider`—pane seams, header baselines, contiguous grid lines) are separated from higher-contrast `input_border` strokes reserved strictly for editable text fields, numeric inputs, and dropdown controls.
- **Emphasized vs. unemphasized selection:** active selection inside the focused pane uses the emphasized accent tint (`active_bg`); selection retained in an unfocused pane steps down to a neutral cool-grey fill (`selection_unemphasized_bg`) so only one region visually claims focus at a time.
- **Contrast verification (WCAG 2.2 by WCAG2ICT analogy):** CurveBook applies WCAG 2.2 criteria to its desktop GUI by analogy following W3C WCAG2ICT guidance:
  - *Text contrast (SC 1.4.3 Level AA / SC 1.4.6 Level AAA):* unit tests verify `>= 4.5:1` for foreground-on-surface text in `Light` and `Dark`, and `>= 7.0:1` (`>= 18:1` primary text) in `HighContrast` (`text_disabled` is exempt per SC 1.4.3).
  - *Non-text contrast (SC 1.4.11 Level AA):* every visual cue needed to identify an interactive UI component and its states (rest, hover, pressed, selected, checked, focused, error) achieves `>= 3.0:1` contrast against adjacent colours in `Light`, `Dark`, and `HighContrast`. A `1 pt` border alone does **not** establish conformance; borderless state cues—segmented tracks, active tab underlines, checkbox ticks, switch thumbs, hover fills, and focus rings—are verified explicitly per theme.

---

## 2. One Accent Colour — Colour Belongs to the Data

In a scientific workstation, chromatic saturation belongs to experimental curves, data groups, and statistical diagnostics—not to surrounding chrome:

1. **Neutral chrome:** toolbars, docks, inspectors, and dialogs remain predominantly neutral grey, keeping UI chrome visually separate from default **Okabe–Ito** categorical series and **Viridis** / **Cividis** / **Plasma** continuous colormaps in `crates/palette`.
2. **Strict single-accent budget & zero-exception blue-means-link rule:** the interface accent colour is limited exclusively to:
   - the single `Primary` action button fill on a surface (`on_accent` over `accent_strong`),
   - active selection cues (the active row in the focused pane, active underline-tab rule, active checkbox/segment indicator, and the `2 pt` top accent bar on the focused split-pane header),
   - the transient `2 pt` keyboard focus ring (`focus_ring`),
   - non-text `LinkedDataRegion` borders and status dots (`link_blue`, never rendered as foreground text), and
   - **clickable links exclusively** via `ui_kit::link_button` (`text_link` foreground, `CursorIcon::PointingHand`, hover underline, `>= 24 pt` target height).
   - Blue foreground text is **never** used for non-link labels (zero exceptions): static spreadsheet column headers (`X`, `Y1`) and corner archetype buttons (`XY`), `NUM` role badges (neutral `text_strong` on `surface_recessed`), section headings (`type.section`, bold `text_strong`), formula prefixes (`fx (…) =`), status/warning readouts, frozen/provenance badges (`Frozen`, `3 sources`), inline `+ New` rows, or permanent full-pane border cages around blank canvas or table space.
3. **Never colour alone:** error, warning, stale, excluded-cell, and broken-link states always combine colour with a distinct icon, stroke pattern, typography style, or text label.
4. **Decoupled figure styling:** exported chart palettes (`crates/palette`) and publication figure typography, inset placement, and axis autoranging (`crates/chart`, [`R20.5`](history/roadmap/r20.md#r205-chart-fit-summary-readability-inset-layout--axis-autoranging)) remain decoupled from UI chrome tokens.

---

## 3. Small Fixed Scales (`Tokens` & `LayoutMetrics`)

All widget dimensions read from [`LayoutMetrics`](../crates/ui-egui/src/egui_shell/layout.rs) and [`Tokens`](../crates/ui-egui/src/egui_shell/tokens.rs) at `1.0x` logical points:

- **`4`-point spacing rhythm:** `4, 8, 12, 16, 24 pt` (`space.xs`, `space.md`, `space.lg`, `space.xl`, `space.xxl`), plus a `2 pt` (`space.xxs`) micro-inset inside tight badges or icon-label pairs. Inter-group spacing is always at least twice intra-group spacing so spatial grouping replaces nested boxes.
- **Four UI type sizes:** strictly four logical sizes across all interface chrome:
  - `11.5 pt` regular (`type.small`): secondary captions, status readouts, badges, hints, and shortcut pills.
  - `13 pt` regular (`type.body`) / `13 pt` bold (`type.section`): default control labels, menus, and bold section headings (bold system UI face with `14 pt` regular fallback when no bold face exists).
  - `13 pt` aligned numerals (`type.numeral`): right-aligned data-grid and result-table numbers.
  - `15 pt` regular (`type.title`): panel and dialog titles.
  - `18 pt` regular (`type.display`): welcome and empty-state headlines only.
- **Runtime digit-width alignment check:** because `egui 0.37` does not enable OpenType `tnum` features, CurveBook measures the advance widths of ASCII `'0'..='9'` on the resolved primary proportional system sans face at runtime. When digits share uniform advance width, grid and result numerals render in the `13 pt` primary sans face; otherwise, aligned numeric columns select a uniform-digit system sans or cap-height-matched system monospace fallback without bundling font binaries.
- **Shared panel-header datum (`32 pt`):** `Project Navigator`, Center Split pane headers, and `Trailing Studio` share one aligned top header height, uniform horizontal padding, and a single `1 pt` bottom `divider` rule across the full window body. Pane splitters paint as `1 pt` `divider` lines inside an `8 pt` pointer hit zone.
- **Corner radii:** `2 pt` (`radius_sm`: badges, cell highlights), `4 pt` (`radius_md`: buttons, inputs, rows, segments), and `6 pt` (`radius_lg`: menus, popovers, dialogs).
- **Stroke widths:** `1 pt` (`stroke_thin_pt`: structural dividers and input borders) and `2 pt` (`stroke_focus_pt`: keyboard focus ring and active tab/header indicator).

---

## 4. Standard Control Kit, Vector Iconography & Writing Rules

Every interactive role maps to one recognizable visual control type instead of sharing identical outlined rectangles:

| Semantic Role | Visual Treatment | Usage Rules |
|---|---|---|
| **Primary Action** | Accent fill (`radius_md`), contrasting text | At most **one** per panel, toolbar, or dialog (`ActionRank::Primary`). |
| **Ghost Action** | Borderless at rest on `surface_chrome`; `hover_bg` fill on hover | Default for toolbar, pane-header, and footer actions; keeps chrome light. |
| **Secondary Button** | Subtle `surface_recessed` fill (quiet `1 pt` stroke in `HighContrast` or isolated dialog footers) | Cancel / Apply / isolated dialog actions that need clear button bounds. |
| **Segmented Control** | Shared `surface_recessed` track (`radius_md`) with equal-width segments and elevated `surface_content` active indicator | Mutually exclusive short option sets (e.g., `Symbol Shape`, axis scale). Never mix icons with text in one control or mix push actions with state selection. |
| **Underline Panel Tabs** | Borderless full-word labels on the panel/inspector header with a `2 pt` bottom accent indicator on the active tab | Inspector sections (`Data · Axes · Legend · Annotations · Canvas`) and multi-tab result views. Never abbreviate tabs to clipped fragments (`Leg`, `Annot`, `Can…`). |
| **Checkboxes, Switches & Radios** | Leading-aligned vector checkbox/switch/radio beside an affirmative sentence-case label | Used inside inspector and dialog bodies for boolean/exclusive settings; **never** placed in top toolbars. Replaces mixed `"Show X: On"` / `"Hide Y"` toggle buttons. |
| **Text, Search & Numeric Inputs** | `surface_content` fill with `1 pt` `input_border` (`radius_md`); `2 pt` `focus_ring` when focused | The primary resting-bordered widget family so editable inputs stand out immediately from actions. |
| **Contiguous Data Grid** | Single `surface_content` plane divided by quiet `1 pt` `divider` hairlines; neutral `header_bg` column headers; subtle alternating row fills | Uniform `X` and `Y` cells with zero individually rounded resting cell boxes; identical renderer in single-sheet and split-comparison panes. |

### Vector Iconography & Writing Conventions

- **Crisp vector disclosures & sheet icons:** paint disclosure triangles (`1.5 pt` stroke, pointing inward when collapsed and downward when expanded), sidebar collapse/expand glyphs, and frameless semantic sheet-kind icons directly from CurveBook's vector icon set ([`ASSETS.md`](../ASSETS.md)). Never use dot-like Unicode bullets for expand/collapse controls or checkbox-like framed checkmarks/slashes for sheet categories.
- **Unambiguous state markers:** reserve the bullet glyph (`•`) exclusively for unsaved document dirty state (never for active toolbar toggles such as `Split`).
- **Clear micro-copy & stable IDs:** write boolean checkboxes as affirmative noun phrases (`Data points`, `Fitted curve overlay`), never put `…` or `...` on buttons, menus, or text-input placeholders (reserve `…` strictly for runtime text truncation and active progress copy such as `"Listening…"` / `"Solving…"`, and `⋯` for overflow triggers per `R20.15`), prefer `".pzfx files"` and `".prism files"` naming where appropriate for imported project files (specifically allowed over clean-room and branding principles by `AGENTS.md` §1 and `cargo xtask brands`), and decouple concise visible labels (`Gallery`, `Annotations`) from longer Command Palette descriptions (`Toggle Portfolio Gallery`) without renaming stable `UI_COMMANDS` or `FrameInspectMeta` IDs.
- **Labeling, Title Case & eponym typography (`R10.46`):**
  - Use **Title Case** for menu items, commands, buttons, and `Analyze` catalog entries, keeping minor words (`and`, `of`, `for`, `to`, `with`, `by`, `in`, `as`, `from`, `on`, `the`, `a`, `an`) lowercase unless first or last, and preserving lowercase file extensions (`.pzfx file`, `.prism file`), scientific prefixes (`t-Test`, `p-Value`), units, and acronyms (`ANOVA`, `AUC`, `PCA`, `ROC`, `AICc`, `CI`).
  - Write statistical and curve-fitting `Analyze` entries as **noun phrases** (parenthetical method lists such as `Nonlinear Regression (Curve Fit)` or `Cumulative Incidence (Competing Risks)` are allowed); concise Title Case verb phrases are allowed for data-transform actions (`Prune Rows`, `Simulate Data`, `Normalize Data`).
  - Target **four words or fewer** for menu items and commands (matching **U10**).
  - Use an **en dash (`–`, `U+2013`)** for all multi-person eponyms: `Kaplan–Meier`, `Bland–Altman`, `Passing–Bablok`, `Brown–Forsythe`, `Cochran–Mantel–Haenszel`, `Lineweaver–Burk`, `Holm–Bonferroni`, `Holm–Šídák`, `Games–Howell`, `Newman–Keuls`, `Kruskal–Wallis`, `Kenward–Roger`, `Geisser–Greenhouse`. Keep an ASCII **hyphen (`-`)** for compound modifiers (`One-Way`, `Two-Way`, `Three-Way`, `Two-Group`, `One-Sample`, `Chi-Square`, `K-Means`, `t-Test`, `p-Value`).

### Analysis Parameter Dialog Footers

All analysis parameter dialogs (`fit_modal`, `stat_anova_modal`, `stat_params`, and `transform_modals`) share one `ui_kit::render_analysis_param_footer` builder with a fixed button order and two-mode label contract:

- **Canonical left-to-right order:** `Cancel · [Save as Default] · [Method Reference] · [Apply] · Primary`. On wide viewports (`>= 640 pt`), `Cancel · [Save as Default] · [Method Reference]` sit left-aligned and `[Apply] · Primary` sit right-aligned; on compact viewports (`< 640 pt`), all buttons flow in `horizontal_wrapped` in the exact same order.
- **Create mode** (pending create or standalone transform creation): Primary button is **Run Analysis** (`anova.run_analysis`); **Apply** is omitted.
- **Edit mode** (modifying an existing `ResultSheet`): **Apply** (`btn.apply`, commits without closing) precedes Primary **OK** (`btn.ok`, commits and closes).
- **Stable inspection IDs:** `modal.cancel`, `dialog.button.save_default`, `dialog.button.method_ref`, `modal.apply`, and `modal.ok`.

---

## 5. Action Hierarchy, Single-Owner Navigation & Three-Way Split Targeting

Visual consistency pairs with clear structural ownership so sheets and controls do not compete for attention:

1. **Data-driven action rank (`ActionRank`):** every UI command and toolbar/dialog slot carries an explicit rank—`Primary`, `Secondary`, or `Overflow`—with **at most one `Primary` action** per surface.
2. **Priority-ordered toolbar overflow (`fit_unified_toolbar` / `fit_ranked_toolbar`):** horizontal toolbars shed `Overflow` items into `"⋯"` first, then `Secondary` items, preserving left-to-right order and minimum hit dimensions (`min_toolbar_target_pt = 28 pt`, `min_hit_target_pt = 24 pt`) without arbitrarily clipping trailing buttons.
3. **Contextual visibility & control budgets (`RegionBudgets`):** toolbars and inspector panels show only actions valid for the active sheet archetype within explicit visible-control budgets.
4. **Single-owner sheet browsing:** `Project Navigator` is the sole primary sheet browser (`sheet.tab.*` tabs and Bottom Footer category jump pills are retired); `Family` remains dedicated to DAG lineage, split-pane headers control pane assignment, and the Footer provides a compact active-sheet switcher only when the Navigator is collapsed.
5. **Three-way split-view targeting:** Split Comparison separates persisted contextual command targeting (`doc.active_sheet_id`, updated via non-mutating `sheet.select` while preserving the Family anchor), materialized ephemeral pane assignment (`primary_sheet_id`, `secondary_sheet_id`), and ephemeral keyboard focus plus Inspector targeting (`inspector_target_sheet_id`, `inspector_pinned`, auto-pinned to the graph on the `Data + Graph` preset). Every Inspector and split-grid UI call site passes its explicit `sheet_id` in engine command parameters, while project-wide `Undo` / `Redo` remain document-scoped. See [`gui-layout-spec.md` §2.4](planning/gui-layout-spec.md#24-keyboard-focus-cycling--rtl-mirroring) for the full state-transition contract.

---

## 6. Repository Enforcement Gates

- **Raw-value, popup & blue-link ratchet (`cargo xtask design-tokens`):** scans `crates/ui-egui/src` outside the canonical token definitions, icon/brand vectors, and tests (honouring explicit `// design-token-exempt: <reason>` annotations for scene/canvas geometry) and fails CI if raw colour or size literals exceed the tracked ceiling, unconstrained `Area` popups appear (`R20.16`), or blue foreground text (`.accent` / `.link_blue` / `.text_link`) appears outside `ui_kit::link_button` (`R20.14`, strict zero-exception blue-means-link policy).
- **Theme non-text contrast & specimen screenshots (`cargo xtask screenshots --check`):** verifies WCAG 2.2 SC 1.4.11 (Level AA, `>= 3:1`) borderless state cues across `Light`, `Dark`, and `HighContrast` and renders the dev-only widget specimen view (`docs/images/specimen-{light,dark,high-contrast}.png`).
- **Frame geometry, non-overlap, targeting & target-size gates (`verify_egui_frame_parity` in [`driver.rs`](../crates/ui-egui/src/egui_shell/driver.rs) and [`zz_overlap_probe.rs`](../crates/ui-egui/tests/r15_shell_suite/zz_overlap_probe.rs)):** verifies on settled AccessKit + `FrameInspectMeta` trees across narrow (`640 × 420 pt`), standard (`1280 × 800 pt`), and wide (`1440 × 600 pt`) windows, `200%` scale, and long-word locales that:
  - no two enabled clickable leaf controls overlap on the same `ZLayer`,
  - neighbouring standalone controls keep `>= 2 pt` separation and scrollbars never intersect clickable children,
  - every surface honours the single-primary-action rule, `RegionBudgets`, dot-free button copy (`R20.15`), popup geometry invariants (`R20.16`), and shared header / split-targeting / unified split-grid parity (`panel_header_baseline_parity`, `split_targeting_parity`, `split_unified_datagrid_parity`), and
  - standalone interactive controls satisfy CurveBook's `wcag_258_target_size` gate (`24 × 24 pt` at `1.0x` `ui_scale`, mapping `1.0 pt` to `1 CSS px` by WCAG2ICT analogy), with **Spacing** verified for `Role::Splitter` sashes, **Equivalent** (`>= 24 × 24 pt` Inspector/Format numeric inputs) verified for canvas corner/rotation grips (`R20.4`), and default `24 pt × >= 48 pt` spreadsheet `gridcell`s meeting `24 × 24 pt` (user-narrowed `< 24 pt` columns documented as a known limitation).
- **Five-stage `WorkflowRun` split-view acceptance proof (`R20.4`):** end-to-end human-path dose-response test from an empty `UiApp` through default `Data + Graph` auto-pinned split editing, live curve refit (`D1` oracle parity), and Inspector adjustment.

---

## 7. Cross-Platform Conventions & 4-Layer Keyboard Shortcut Stack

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

## 8. Usability Guidelines

Sections 1–7 govern how CurveBook looks. This section governs whether it is easy to use. Each guideline can be judged by inspecting the running app, its source, and its text, with no user sessions required. Use them when you design or review a dialog, menu, analysis flow, or message, and to rate the app as a whole.

**How to rate.** For each guideline, record **Met**, **Partly met**, or **Not met**, with evidence (a screen, label, or `file:line`). The ratings across U1–U12 form CurveBook's usability profile; do not collapse them into a single score.

| ID | Guideline | Check by inspection | Basis |
|---|---|---|---|
| **U1** | **Every action shows its result.** | After each command, something visible changes or a message appears. Long work shows progress. Dependent results and graphs update without a manual rerun. | Nielsen 1; Shneiderman 3–4; ISO self-descriptiveness |
| **U2** | **Speak the scientist's language.** | Labels use the term a bench scientist would search for (for example "Nonlinear regression", not only a dose-response wording). Jargon carries a one-line explanation. No internal IDs or code names appear. | Nielsen 2; ISO conformity with user expectations |
| **U3** | **Same action, same behaviour, same words.** | Every analysis opens, runs, and commits the same way, with the same button names. One concept has one name across menus, dialogs, results, and the manual. | Nielsen 4; Shneiderman 1 |
| **U4** | **Follow the platform.** | Open, Save, drag-and-drop, Undo, Copy, and the system shortcuts behave as the platform guidelines in §7 describe. | Nielsen 4; Apple, Fluent, and GNOME HIGs |
| **U5** | **The obvious next step happens by default.** | Defaults fit the most common experiment. The expected outcome appears without extra configuration (for example a fit is drawn on its linked graph). | ISO suitability for the user's tasks and conformity with user expectations; Norman 2013 |
| **U6** | **Prevent errors; make every change reversible.** | Incompatible options are disabled with a stated reason. Risky input triggers a warning before running. Data changes can be undone, and exclusions never delete values. | Nielsen 3 and 5; Shneiderman 5–6; ISO use error robustness |
| **U7** | **Messages say what happened and what to do.** | Errors and warnings use plain words, name the sheet, cell, or option involved, and offer a fix. No message gives outdated advice (such as a retired shortcut). | Nielsen 9 |
| **U8** | **Recognise, don't recall.** | Options appear where they are needed. Analyses and commands can be found by search. Settings people often need are not hidden under **Advanced**. | Nielsen 6; Shneiderman 8 |
| **U9** | **Keep common tasks short; offer shortcuts.** | Count the actions for each key task below and justify every added step. Frequent actions have a shortcut that menus and the command palette display. | Nielsen 7; Shneiderman 2; Card, Moran & Newell 1980 |
| **U10** | **Show only what matters.** | Menu and button labels stay short (aim for four words or fewer). Rarely used options sit behind progressive disclosure. No two controls do the same thing in the same place. | Nielsen 8 |
| **U11** | **The scientist stays in control.** | Nothing changes the user's data, method, or file without an explicit action. Analyses never switch method silently. Every dialog can be cancelled. | Shneiderman 7; ISO controllability |
| **U12** | **Help is findable and correct.** | Tooltips, in-app hints, and the manual use the same labels as the interface. The manual follows the page-type and tutorial rules in [extending.md](extending.md#writing-user-documentation). | Nielsen 10; ISO learnability |

Accessibility (contrast, keyboard reach, colour-vision safety) is covered by §1–§4 and §7 and by WCAG 2.2, and is not repeated here.

### Key tasks for step counts (U9)

Count every click, key press, and decision from an empty project to the result. To estimate time, apply the keystroke-level model operators (point, click, keystroke, mental preparation; Card, Moran & Newell 1980). Re-count whenever a change touches one of these paths:

1. Enter an XY dose-response table, fit a 4PL curve, see the curve on the graph, and export a PDF.
2. Enter a column table, run one-way ANOVA with Tukey, and add significance brackets.
3. Import a `.pzfx` file and export one table as CSV.
4. Enter a survival table and run Kaplan–Meier with log-rank.
5. Combine two graphs into a two-panel layout and export it.

### Review rule

A pull request that adds or changes a dialog, menu, analysis flow, or user-facing message states in its description which of U1–U12 it affects and how it meets them.

---

## References

- **Apple Inc.** *Human Interface Guidelines.* <https://developer.apple.com/design/human-interface-guidelines/>
- **Microsoft Corp.** *Windows App Design & Keyboard Interactions (Fluent / WinUI).* <https://learn.microsoft.com/en-us/windows/apps/design/>
- **GNOME Project.** *GNOME Human Interface Guidelines.* <https://developer.gnome.org/hig/>
- **W3C WAI (2023).** *ARIA Authoring Practices Guide (APG).* <https://www.w3.org/WAI/ARIA/apg/>
- **W3C (2023).** *Web Content Accessibility Guidelines (WCAG) 2.2*, W3C Recommendation, 5 October 2023 — SC 1.4.3 Contrast (Minimum), SC 1.4.6 Contrast (Enhanced), SC 1.4.11 Non-text Contrast (Level AA), SC 2.4.7 Focus Visible, SC 2.4.11 Focus Not Obscured (Minimum), and SC 2.5.8 Target Size (Minimum, Level AA); applied to desktop software by analogy per *Guidance on Applying WCAG 2.2 to Non-Web Information and Communications Technologies (WCAG2ICT)*. <https://www.w3.org/TR/WCAG22/> · <https://www.w3.org/TR/wcag2ict-22/>
- **Okabe, M. & Ito, K. (2008).** *Color Universal Design (CUD): How to make figures and presentations that are friendly to colorblind people.* Jikei Medical School.
- **Ottosson, B. (2020).** *A perceptual color space for image processing* (OKLab and OKLCH). <https://bottosson.github.io/posts/oklab/>
- **Crameri, F., Shephard, G. E. & Heron, P. J. (2020).** The misuse of colour in science communication. *Nature Communications* **11**, 5444. <https://doi.org/10.1038/s41467-020-19160-7>
- **Tol, P. (2021).** *Colour Schemes*, SRON Technical Note SRON/EPS/TN/09-002, Issue 3.2.
- **Card, S. K., Moran, T. P. & Newell, A. (1980).** The keystroke-level model for user performance time with interactive systems. *Communications of the ACM* **23**(7), 396–410. <https://doi.org/10.1145/358886.358895>
- **ISO (2020).** *ISO 9241-110:2020 Ergonomics of human-system interaction — Part 110: Interaction principles.* International Organization for Standardization.
- **Nielsen, J. (1994).** Enhancing the explanatory power of usability heuristics. *Proceedings of CHI '94*, 152–158. ACM. <https://doi.org/10.1145/191666.191729> (the ten usability heuristics, numbered 1–10 above).
- **Norman, D. A. (2013).** *The Design of Everyday Things* (revised and expanded edition). Basic Books.
- **Shneiderman, B., Plaisant, C., Cohen, M., Jacobs, S., Elmqvist, N. & Diakopoulos, N. (2016).** *Designing the User Interface: Strategies for Effective Human-Computer Interaction* (6th ed.). Pearson (the Eight Golden Rules, numbered 1–8 above).
