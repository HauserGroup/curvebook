# Desktop Usability Review (U1–U12 & U9 Key-Task Action Counts)

- **Date:** 2026-12-01 (pre-remediation baseline profile; subsequent fixes `R10.46`–`R10.49` are tracked in [`docs/ROADMAP.md`](../../ROADMAP.md))
- **Scope:** Inspection-based usability review of the CurveBook desktop application (`curvebook-ui-egui`, `apps/curvebook`) and user manual (`docs/reference/**/*.md`) against [`docs/interface-design.md` §4](../../interface-design.md#4-usability-guidelines-u1u12) (`R10.50`).
- **Method:** Direct source, menu-tree, dialog, and manual inspection (no user sessions). Each guideline U1–U12 is rated **Met**, **Partly met**, or **Not met** with concrete evidence; ratings are kept as a profile and are not collapsed into a single score.

---

## 1. Usability Profile (U1–U12)

| ID | Guideline | Rating | Evidence & open follow-ups |
|---|---|---|---|
| **U1** | **Every action shows its result.** | **Met** | Reactive recalculation updates linked result sheets and graphs automatically on cell edits and exclusions; background nonlinear fits show pending progress; failed GUI actions surface a status toast (`apps/curvebook/src/gui_window.rs:2373`). |
| **U2** | **Speak the scientist's language.** | **Partly met** | Curated menu hygiene rejects internal jargon (`Dialog`, `Archetype`, `Wizard`, `QOL-`, `R15`) in English labels (`crates/ui-egui/tests/r15_shell_suite/r15_8_curated_menus.rs:32`). Gaps: nonlinear curve fitting is listed in the Analyze picker only as `"Fit a dose–response curve"` (`crates/ui-egui/src/dialogs_canvas/analysis_catalog.rs:271`, `R10.46`), and multiple-comparison choices (`stat_anova_modal.rs`) and confidence-interval options (`fit_modal.rs`) lack one-line hover explanations (`R10.49`). |
| **U3** | **Same action, same behaviour, same words.** | **Not met** | Three structural inconsistencies remain: (1) only nonlinear fits defer sheet creation to the parameters dialog (`should_defer_nonlinear_create`, `crates/ui-egui/src/egui_shell/dialog_actions.rs:636`) while every other Analyze entry runs immediately on defaults (`R10.44`); (2) four analysis parameter dialogs build separate footers with six different commit labels (`fit_modal.rs:387-393`, `stat_anova_modal.rs:1672`, `stats_modals/stat_params.rs:742,790`, `transform_modals.rs:2079-2087`, `R10.45`); (3) label drift across concepts (`Align Panel Origins` in `Graph › Layout` vs `Align Plot Origins` in inspector/docs, mixed Title Case vs sentence case in Analyze entries, `R10.46`). |
| **U4** | **Follow the platform.** | **Met** | OS-adaptive menu placement moves **About CurveBook**, **Settings**, and **Quit** to the macOS application menu while surfacing them in **Help**, **Edit**, and **File** on Windows/Linux (`include_app_menu_items_in_top_menus`, `crates/ui-egui/src/menus/menu_bar.rs:71`; verified by `assert_os_adaptive_menu_placement` in `r15_8_curated_menus.rs:199`). Standard system shortcuts (`Cmd/Ctrl+Z`, `Cmd/Ctrl+S`, `Cmd/Ctrl+C`/`V`/`X`, `Cmd/Ctrl+W`, `Cmd/Ctrl+Q`), native file dialogs, and drag-and-drop follow platform conventions. |
| **U5** | **The obvious next step happens by default.** | **Not met** | Creating a data table automatically creates a linked graph and survival graphs show the number-at-risk table by default, but a fitted nonlinear curve is never drawn on its linked XY graph automatically; users must manually attach it under **Format** → **Data** → **Advanced** → **Regression Overlay** (`crates/ui-egui/src/egui_shell/trailing_studio/graph_inspector/data_tab.rs:322,1509`, `R10.47`). |
| **U6** | **Prevent errors; make every change reversible.** | **Met** | Document, table, analysis, and graph mutations are atomically undoable (`Edit › Undo` / `Edit › Redo`); cell exclusions are non-destructive (`Edit › Exclude Cells`, `Edit › Exclude Selection with Auditable Reason`); opening or importing into an occupied/unsaved workspace prompts **Add to current project** vs **Open as new project**; data-only `.pzfx` and `.prism` exports show a preflight summary before writing. |
| **U7** | **Messages say what happened and what to do.** | **Partly met** | Engine errors carry structured `remediation` text, but the desktop status toast (`render_status_banner_toast`, `apps/curvebook/src/gui_window.rs:2373`) renders only the message string without `remediation`, hard-codes `"Copy"` / `"Copied"` in English (`gui_window.rs:2413`), and drops subsequent failures in a multi-error batch (`R10.48`). |
| **U8** | **Recognise, don't recall.** | **Partly met** | **View › Command Palette** (`Cmd/Ctrl+K`) and the searchable **Analyze › Analyze** picker (`Cmd/Ctrl+Shift+A`) support keyword discovery. Gaps: **Regression Overlay** is hidden inside the collapsed **Advanced** section of the Graph Inspector **Data** tab (`data_tab.rs:322,1509`), and survival graphs have no **Number at Risk** toggle in the Format Inspector (`R10.47`). |
| **U9** | **Keep common tasks short; offer shortcuts.** | **Partly met** | Frequent commands show keyboard shortcuts in menus and the Command Palette (`crates/ui-egui/src/menus/menu_bar.rs`). Key-task step counts below identify avoidable friction on Task 1 (+4 actions to attach a regression overlay under **Advanced**, `R10.47`) and Task 2 (+3 actions because one-way ANOVA runs on defaults first and requires reopening **Analyze › Change Analysis Parameters** to enable Tukey, `R10.44`). |
| **U10** | **Show only what matters.** | **Partly met** | The 8-menu bar is capped at `<= 15` direct entries per menu (`r15_8_curated_menus.rs:88`) with zero trailing ellipses (`r15_8_curated_menus.rs:49-58`), and secondary graph controls sit behind progressive disclosure. Gap: several menu labels exceed the four-word target (for example **Set Viewport Color-Vision / Grayscale Preview Filter**, **Apply Journal / Presentation Canvas Preset**, **Run Publication Preflight Check**, **Exclude Selection with Auditable Reason**, **Copy Methods & Statistical Reporting**; `R10.46`). |
| **U11** | **The scientist stays in control.** | **Met** | Assumption banners report normality and equal-variance diagnostics without silently switching statistical tests; every modal dialog can be cancelled (`Cancel` / `Escape`); exports write atomic copies without changing the open `.curvebook` path or unsaved state; replacing an occupied workspace requires explicit confirmation. |
| **U12** | **Help is findable and correct.** | **Partly met** | Every curated menu item carries concise summary and beginner tooltip copy (`crates/ui-egui/src/menus/tooltips.rs`), and the tutorial and workflow guides follow rules T1–T11 with cropped per-step screenshots (`cargo xtask screenshots`) and full Steps 1–7 including **File › Save** verified by `desktop_tutorial_dose_response_exclude_export_and_file_save` (`R12.15`). In `R10.50`, all 40 bold menu-path mismatches across `docs/reference/**/*.md` were fixed and guarded by `manual_bold_menu_paths_match_curated_menu_tree` in `crates/ui-egui/tests/r15_shell_suite/manual_menu_paths.rs`. Remaining gap: in-dialog hover help for multiple-comparison and CI choices (`R10.49`). |

**Summary profile:** 4 **Met** (U1, U4, U6, U11), 6 **Partly met** (U2, U7, U8, U9, U10, U12), 2 **Not met** (U3, U5).

---

## 2. Key-Task Action Counts & KLM Estimates (U9)

Counts measure every UI click, keyboard shortcut/key press, and decision from an empty project (Welcome screen open) to the finished result, excluding bulk clipboard/cell data entry length and OS file-chooser navigation. Time estimates apply Card, Moran & Newell (1980) Keystroke-Level Model (KLM) operator times:

- **P** (point to target): `1.10 s`
- **B** (click): `0.20 s`
- **K** (keystroke or chord): `0.20 s`
- **H** (hand homing between mouse and keyboard): `0.40 s`
- **M** (mental preparation / decision): `1.35 s`

### Summary Table

| # | Key task (`interface-design.md` §4) | Clicks | Shortcuts / Keys | Decisions (`M`) | Total actions | Est. KLM time | Primary friction |
|---|---|---:|---:|---:|---:|---:|---|
| 1 | XY dose-response table → 4PL fit → curve on graph → export PDF | 19 | 1 | 9 | **29** | ~39.3 s | +4 actions to attach **Regression Overlay** under **Format › Data › Advanced** (`R10.47`) |
| 2 | Column table → one-way ANOVA with Tukey → significance brackets | 13 | 2 | 7 | **22** | ~28.4 s | +3 actions reopening **Analyze › Change Analysis Parameters** after run-first defaults (`R10.44`) |
| 3 | Import `.pzfx` file → export one table as CSV | 8 | 0 | 4 | **12** | ~15.8 s | Clean path; extra click only if **Import Warnings** opens |
| 4 | Survival table → Kaplan–Meier with log-rank | 8 | 1 | 4 | **13** | ~16.8 s | Clean path for default log-rank; adding Gehan–Breslow or pairwise log-rank needs reopen (`R10.44`) |
| 5 | Combine two graphs into a two-panel layout → export | 13 | 0 | 6 | **19** | ~25.0 s | Clean path via **Insert › New Page Layout** and **Page Layout Composer** |

---

### Task 1: XY dose-response table → 4PL fit → curve on graph → export PDF

| Step | Action | Operators |
|---|---|---|
| 1. Create XY table (1 dataset, 3 replicates) | Click **New Data Table** → **XY** → click **−** on **Data Sets** (3 → 1, 2 clicks) → **Create Table** | `5P + 5B + 2M` |
| 2. Paste data | Click X row 1 cell → press `Cmd/Ctrl+V` | `1P + 1B + 1H + 1K + 1M` |
| 3. Run 4PL fit | Click **Analyze** → choose **Fit a dose–response curve** → choose **Log-transformed** → click **OK** → click **Fit Curve** | `5P + 5B + 2M` |
| 4. Attach curve to graph *(extra friction, `R10.47`)* | Click linked graph in Navigator → click **Format** → expand **Advanced** on **Data** tab → click fit button under **Regression Overlay** | `4P + 4B + 2M` |
| 5. Export PDF | Open **File** → **Export** → **Export Figure** → choose **PDF (Vector)** → click **Export** | `4P + 4B + 2M` |
| **Total** | **19 clicks, 1 shortcut, 9 decisions (29 actions)** | **`19P + 19B + 1H + 1K + 9M` ≈ 39.3 s** |

### Task 2: Column table → one-way ANOVA with Tukey → significance brackets

| Step | Action | Operators |
|---|---|---|
| 1. Create Column table | Click **New Data Table** → **Column** → **Create Table** | `3P + 3B + 1M` |
| 2. Paste data | Click first cell → press `Cmd/Ctrl+V` | `1P + 1B + 1H + 1K + 1M` |
| 3. Run ANOVA (defaults) | Click **Analyze** → choose **One-way ANOVA and nonparametric alternatives** → click **OK** | `3P + 3B + 1M` |
| 4. Add Tukey *(extra friction, `R10.44`)* | Press `Cmd/Ctrl+Shift+P` → click **Multiple Comparisons** tab → select **Tukey HSD** → click **Update Analysis** | `3P + 3B + 1H + 1K + 2M` |
| 5. Add significance brackets | Click linked graph in Navigator → **Graph › Pairwise Comparisons** → click **Auto-Add Comparisons** | `3P + 3B + 2M` |
| **Total** | **13 clicks, 2 shortcuts, 7 decisions (22 actions)** | **`13P + 13B + 2H + 2K + 7M` ≈ 28.4 s** |

### Task 3: Import a `.pzfx` file → export one table as CSV

| Step | Action | Operators |
|---|---|---|
| 1. Import `.pzfx` file | Open **File** → **Import** → **Import .pzfx files** → confirm file in OS dialog | `3P + 3B + 1M` |
| 2. Select table | Click target data table in Navigator | `1P + 1B + 1M` |
| 3. Export CSV | Open **File** → **Export** → **CSV Table** → confirm **Export** | `4P + 4B + 2M` |
| **Total** | **8 clicks, 0 shortcuts, 4 decisions (12 actions)** | **`8P + 8B + 4M` ≈ 15.8 s** |

*(If the `.pzfx` file contains skipped proprietary blocks, dismissing **Import Warnings** adds 1 click + 1 decision, `+2.65 s`.)*

### Task 4: Survival table → Kaplan–Meier with log-rank

| Step | Action | Operators |
|---|---|---|
| 1. Create Survival table | Click **New Data Table** → **Survival** → **Create Table** | `3P + 3B + 1M` |
| 2. Paste data | Click first X cell → press `Cmd/Ctrl+V` | `1P + 1B + 1H + 1K + 1M` |
| 3. Run Kaplan–Meier (includes log-rank by default) | Click **Analyze** → choose **Kaplan-Meier Survival Analysis** → click **OK** → open results sheet | `4P + 4B + 2M` |
| **Total** | **8 clicks, 1 shortcut, 4 decisions (13 actions)** | **`8P + 8B + 1H + 1K + 4M` ≈ 16.8 s** |

### Task 5: Combine two graphs into a two-panel layout → export

*(Measured from a project containing two finished graphs.)*

| Step | Action | Operators |
|---|---|---|
| 1. Create layout | Open **Insert** → **New Page Layout** | `2P + 2B + 1M` |
| 2. Add two graphs & badges | Under **Add Graph Panel**, click Graph 1 → click Graph 2 → set panel badges **A, B** → click **Align Panel Origins** | `5P + 5B + 2M` |
| 3. Preflight check | Open **Graph** → **Run Publication Preflight Check** | `2P + 2B + 1M` |
| 4. Export figure | Open **File** → **Export** → **Export Figure** → click **Export** | `4P + 4B + 2M` |
| **Total** | **13 clicks, 0 shortcuts, 6 decisions (19 actions)** | **`13P + 13B + 6M` ≈ 25.0 s** |

---

## 3. Automated Menu-Path Verification (`R10.50`)

- **Guard test:** `manual_bold_menu_paths_match_curated_menu_tree` in [`crates/ui-egui/tests/r15_shell_suite/manual_menu_paths.rs`](../../../crates/ui-egui/tests/r15_shell_suite/manual_menu_paths.rs).
- **Coverage:** Builds the full English curated menu tree headlessly via `curated_menu_bar(&app)` (`host_draws_menu_bar = false` so OS-adaptive items `File › Quit`, `Edit › Settings`, and `Help › About CurveBook` are included), extracts every bold `**A › B …**` path outside fenced code blocks across `docs/reference/**/*.md`, and fails on any path not present in the live menu tree (with an explicit allowlist limited to OS Settings and Welcome Hub breadcrumbs). Includes negative self-tests for unknown leaves, stale trailing ellipses, and unknown top-level menus.
- **Mismatches resolved:** 40 mismatches fixed across `docs/reference/using-the-app.md`, `docs/reference/files.md`, `docs/reference/settings.md`, `docs/reference/troubleshooting.md`, and `docs/reference/automation/mcp.md` (stale trailing ellipses from `R20.15`, renamed labels such as `View › Language` → `View › Set UI Locale`, `View › Navigator` → `View › Project Navigator`, `View › Inspector` → `View › Format Inspector`, `Insert › New Layout` → `Insert › New Page Layout`, `Data › Convert Table Format` → `Data › Convert Table Type`, `Data › Randomize Subjects to Groups` → `Data › Randomize Groups`, `Data › Random Sample Rows` → `Data › Sample Rows`, `Graph › Pairwise Comparison Brackets` → `Graph › Pairwise Comparisons`, `Edit › Copy for Slides & Documents` → `Edit › Copy`, compound export paths, and reconciled with `R10.46` menu labels).
