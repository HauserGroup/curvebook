# Plan: a calm, tidy desktop (R29)

**Status:** Draft / Open, revised 2026-12-04 (Fluent 2 review, cross-platform pass), against `main` at `b587486` (see [`README.md`](README.md); `R29.1`–`R29.15` not yet merged to `main`). **Scope:** how the desktop app *looks*: surfaces, controls, text, icons, the top bar, the default layout, and three rendering bugs found along the way. Behaviour, statistics and file formats are out of scope.

`docs/ROADMAP.md` (branch `docs/R29-desktop-look-roadmap`) holds the claimable items `R29.1`–`R29.15` and their checklists. This file holds the **reasoning**, the **decisions to make first**, and the **exact design-guide changes** that `R29.4` lands. Once `R29.4` has landed, this file can be deleted.

---

## 1. Why: what the comparison showed

We put CurveBook (default layout, then with the side panes collapsed) next to two PowerPoint screens (Home and Draw tabs). The difference is mostly not colour or font. It is structure and discipline.

| # | PowerPoint | CurveBook today | Root cause in our code or specs |
|---|---|---|---|
| 1 | One focal object: the slide is about 70% of the window, and everything around it is quiet. | Five panes of equal weight. The data table gets about a quarter of the width. With panes collapsed, the graph is drawn at about 360 × 260 px inside a 980 × 1100 px pane. | Default layout opens every dock. Graph `Fit` is not applied in the split pane, or a stale viewport is restored (`canvas_view.rs` 628–637, 779–786). |
| 2 | Three clear layers: a light grey backdrop, a white toolbar card with a soft shadow, and white paper. | Everything sits on one flat plane. Panes are separated by dark lines. | `Light` chrome is darker than it needs to be (`app_bar` and `surface_recessed` ≈ OKLab L 0.90–0.92). Splitters paint `tokens.border` (a mid-grey) instead of `divider` (`leading_dock.rs:2768`), which breaks V6.2. V3.3 forbids shadows on anything that is not floating. |
| 3 | Controls have no fill at rest. A tint appears on hover. Only **Share** is filled. | Grey boxes everywhere: buttons, chips, `AUTO` pills, `H / B / I / Code / List`, **Folders**, the **Family** bar, and the Metadata & Hooks list. | `Tokens::to_visuals` sets `widgets.inactive.bg_fill` and `weak_bg_fill` to `button_bg`. It also sets the resting `bg_stroke` to `input_border` in `Light` and `Dark` (`tokens.rs:261–268`). So every plain egui widget gets a grey fill and a border unless its call site overrides them. There are 6+ button styles split between legacy `widgets.rs` and `ui_kit`, and two switch widgets. |
| 4 | The toolbar keeps the same frame, height and position when its contents change. It has icons with labels, labels that wrap to two lines and never truncate, and thin separators between groups. | Text-only buttons. Truncation ("Experiment …", "2024-11…"). Commands spread over about seven places. | V8.2 says icons come from our own set, yet the 22 toolbar SVGs in `assets/ui/toolbar_menus/` are never drawn. Instead, `paint_symbol` and `draw_sheet_vector_icon` draw icons from straight line segments. |
| 5 | Colour lives in the content (the pens). The chrome is grey and white plus one accent. The active tab is shown by bold text and an underline. | The accent fill marks **Graph Type**, which is a mode picker and not an action. The blue tint is used in eight or more places at once. | `gui-layout-spec.md` §3.2 names **Graph Type** as the `GraphSheet` primary call to action. |
| 6 | Text is drawn by CoreText: clean, even weight, no hinting. | Text looks thin, cramped and a little fuzzy. Group headers ("Info (1)", "Results (6)") are *smaller* than their items. | egui 0.37 renders with `skrifa` + `vello_cpu` (not `ab_glyph`). Hinting is **on** by default (`TextOptions::font_hinting = true`). We load `SFNS.ttf`, which is variable, at its default instance, and set no `FontTweak::coords`. Because there is one file, no distinct bold face is found, so `type.section` falls back to `14 pt` regular. |
| 7 | One title bar holds the traffic lights, quick actions, the document title and Share. | The native title bar sits above a second grey toolbar. | `ViewportBuilder` uses the default decorations (`gui_window.rs:2085`). |
| 8 | Tooltips are short. | The **Redo** tooltip is a 320 pt card with a title, a description, a shortcut badge and a status line, and it covers the sheet header. | `ui_kit/tooltips.rs` clamps width to 300–320 pt and always shows the summary. |
| 9 | — | The data-grid header has three rows. "X" appears three times, and there are `XY`, `#` and `<|>` labels. Selecting one cell tints the whole column. | `gui-layout-spec.md` §8.2 specifies three header tiers for every archetype. |

We also found three bugs that matter more than any styling:

- **Axis tick labels print raw floats.** Labels such as `0.3333333333` and `.2857142857` overflow the plot and get clipped at the page edge. The cause is that `format_decimal_value` (`crates/text/src/number.rs:171`) prints up to 10 significant digits and ignores the tick step. Reciprocal-scale ticks (`reciprocal_major_minor`, `crates/chart/src/scales/ticks.rs:849`) are not "nice" numbers. And `configure_plot_rect` uses a fixed 56 pt left margin without measuring the labels (`crates/chart/src/xy/mod.rs:194`).
- **The status bar can name a different sheet from the ones on screen.** It reads `doc.active_sheet_id`, while the split panes show `split.primary_sheet_id` and `split.secondary_sheet_id` (`status_footer.rs` 1089–1100 and 1237–1252).
- **The `100%` zoom readout is misleading.** It is a multiplier relative to Fit, not the real scale. The Fit chip only reflects the primary pane.

### What PowerPoint does that we adopt as rules

1. **Fixed toolbar frame.** Contextual contents change, but the strip's size and position never do.
2. **Colour only in content and previews.** Chrome stays neutral with one accent. Selection is shown by an underline, bold text or a faint tint, never a solid fill.
3. **Wrap, don't truncate.** Button and tab labels wrap. Truncation is only for user content, and always comes with a tooltip.
4. **One control type per meaning.** A switch for on/off, a gallery for presets, an icon-and-label button for actions, and a segmented control for view modes.
5. **Previews instead of words.** Thumbnails for graph type and colour scheme, like PowerPoint's pen tray.
6. **The work is the focus.** The active sheet takes most of the window, and the chrome recedes.

### What we deliberately do *not* copy

- **A tabbed ribbon.** It costs 95–110 pt of height. It also fights the one-home-per-action rule from `R27.1`, which is enforced by `duplicate_controls.rs`, because the Inspector already owns detailed formatting. We use one contextual action strip instead.
- **Two-tone or coloured icons.** These would break V1.1 and V2.2. Icons stay single-colour.
- **Branding or copied artwork.** Everything stays original or comes from a permissively licensed set (Phosphor, MIT licence). We follow `clean-room.md`.

---

## 2. What Fluent 2 adds

A second review read the Fluent 2 foundation pages. Most of it confirms the plan; some of it adds numbers. We take principles, never Fluent's look: no Segoe-only typography, no Fluent icons, no Microsoft colours (`clean-room.md`).

| Fluent 2 idea | Verdict | Where it lands |
|---|---|---|
| Calm, "built for focus"; neutrals carry the hierarchy; accent only for the main action and selection | **Already ours** (V1.1, V2.2, V2.3); the app just breaks it | `R29.6`, `R29.9` |
| Hover and press get darker; keyboard focus is a separate thicker ring | **Already ours** (V6.4, V7.2) | — |
| Status colours always paired with an icon or text; 4.5:1 text and 3:1 non-text contrast | **Already ours** (V2.5, V2.8, V2.9) | — |
| 4 px grid with steps 2, 4, 8, 12, 16, 24 (plus 20, 32); space before dividers | **Already ours** (§4, V4.3; `6` already retired by V4.2) | V4.3 tightened, `R29.6` |
| Resize in stages: move, shrink, hide panels | **Already ours** (layout spec §2.3 breakpoint cascade) | — |
| **Elevation as two shadows** (a sharp edge shadow plus a soft distance shadow, one light direction) and **named levels** per surface | **Adopt.** egui gives one shadow per frame; we paint two. Card ≈ Fluent 2–4, action strip ≈ 8, popovers and tooltips ≈ 16, dialogs ≈ 64 | New V3.3, `R29.6` |
| **Bars touching the window edge are not rounded** | **Adopt** | New V6.5, `R29.6` |
| **Outline icons at rest, filled icons for the selected state**; one colour; name icons by what they show | **Adopt.** This answers how a dock rail shows which panel is open. It changes the icon-set choice: Lucide has no filled variants, Phosphor (MIT) has regular and fill weights from one family | Decision C, V8.2, V8.7, `R29.11` |
| Text enlarged to 200% without clipping | **Adopt as a check**: no label clips at `ui_scale 2.0` (we already clamp `0.75–3.0`) | §12 checklist, `R29.9` |
| Semibold headings; line height about 1.3–1.4× size | **Adopt**: `type.section` becomes a real Semibold; multi-line body text gets an `18 pt` line height | V5.8, decision H, `R29.7` |
| Body 14 / 20 | **Reject the size, keep the ratio.** `13 pt` is the macOS system body size; a per-platform size would break "one look". Revisit only if the three-platform renders show Segoe or the Linux face reading small | Decision H |
| Radii 4 / 2 / 8 / 12 | **Reject.** We moved to `3 / 6 / 8` in `R10.61`, closer to macOS; changing again is churn for no gain | — |
| Smoke behind dialogs | **Already ours** (`scrim`, §3 tier 4) | — |
| "Reuse native components 80% of the time" | **Reinterpret.** egui has no native widgets; the equivalent is I1.1 (follow platform *behaviour*) plus one shared `ui_kit` | — |

## 3. One look on every platform, a thin platform layer

CurveBook ships on macOS, Windows and Linux, and `R10.24` (cross-OS smoke QA) is a 1.0 gate. egui draws everything itself, so a screen looks nearly identical on every OS. That is an advantage: the visual quality comes from rules that are the same everywhere.

**Rule of thumb:** if it is how CurveBook *looks*, it is the same on every platform. If it is how the *operating system* behaves (window chrome, system font, glyph rendering, shortcuts, scroll behaviour), it follows the platform.

**The same everywhere:** spacing, type sizes and line heights, surfaces and elevation, radii and strokes, colour roles and the accent budget, the icon set and its outline/filled rule, the action strip, galleries, pane layout, grid header, contrast and focus.

**The platform layer:**

| Area | macOS | Windows | Linux | Status |
|---|---|---|---|---|
| UI font | System face (`SFNS`, variable: instanced at `wght 400` / `590`) | `Segoe UI Variable Text` (Windows 11, variable), falling back to `Segoe UI` (Windows 10) | A bundled SIL OFL face staged at build time through `CURVEBOOK_FONTS_DIR` in Linux packages (no font binaries in git), falling back to the system sans found by `fontdb` | `R29.7` |
| Glyph hinting | Off, as CoreText draws | On | On | `R29.7` |
| Title bar | Merged with the top strip, traffic lights on the leading side | Native title bar; a custom one is parked | Native title bar (Wayland and X11 differ too much to customise safely) | `R29.12` (macOS only, optional polish) |
| Menu bar | System menu bar | In-window menu bar | In-window menu bar | Already done (`R20.9`, `R20.22`) |
| Shortcut labels | `⌘ ⇧ ⌥ ⌃` | `Ctrl+Shift+…` | `Ctrl+Shift+…` | Already done (`format_shortcut_for_os`) |
| Scrollbars | Thin overlay bars that appear on scroll | Thin, always visible | Thin, always visible | `R29.6` (today every platform uses solid bars, `tokens.rs:314`) |
| Dialog button order | Trailing primary | **Trailing primary too** | Trailing primary | **Unchanged.** `interface-design.md` I1.2 chose one order on purpose; the second review's "confirm on the left on Windows" is not adopted |
| Target sizes | Mouse and keyboard: `24 pt` controls, `28 pt` toolbar (V4.6) | Same | Same | Unchanged; Fluent's touch sizes do not apply |

**Two consequences for the plan:**

- **The font work runs on all three systems.** `SFNS` exists only on macOS. Note that bundled faces are registered *ahead of* system faces in `fonts.rs` (tier 2 before tier 3), so a bundled face must only be staged into Linux packages, or the chain must prefer the system UI face first on macOS and Windows.
- **Every visual PR shows all three platforms.** CI runs on Ubuntu only (plus a Windows packaging lint), so a new item, `R29.15`, adds a manually triggered workflow that runs the existing `doc_screenshots` example on `macos-latest`, `windows-latest` and `ubuntu-latest` and uploads the images. No new `xtask` subcommand is needed. These renders also feed `R10.24`.

---

## 4. Can it be done in pieces?

Yes, as long as each piece changes **one layer across the whole app** and not one screen. A half-restyled app looks worse than a consistently plain one. Two pieces must land in a single PR:

- **`R29.6` Surfaces and fills.** Lighter chrome with grey buttons makes the buttons look heavier. Removing the fills without lifting the content loses the cue that something is clickable.
- **`R29.11` The icon swap.** A mix of new SVG icons and old line-drawn ones looks worse than either set on its own.

Everything else can land on its own. Pieces also keep gate churn reviewable. These gates move whenever sizes change:

- `verify_egui_frame_parity`
- `RegionBudgets`
- `zz_overlap_probe.rs`
- `panel_header_baseline_parity`
- the `top_chrome_height` assertions (`tokens.rs:507–509`)
- `screenshots --check`

## 5. Order

```text
Fix first (independent):  R29.1 graph Fit · R29.2 tick labels · R29.3 status bar · R29.15 three-platform renders (before R29.6)
Rules (docs only):        R29.4 ──┬─> R29.5 one button family (refactor, no visual change)
                                  │      └─> R29.6 surfaces & fills (one PR) ─┬─> R29.7 text rendering & type hierarchy
                                  │                                           ├─> R29.8 default layout, headers, tooltips
                                  └─> R29.10 icon renderer ─────────────────────┴─> R29.11 icon swap (one PR)
                                                                                     └─> R29.9 action strip ─┬─> R29.12 macOS title bar
                                                                                                             └─> R29.13 galleries
Close-out:                R29.14 screenshots on all three platforms, step recount, review checklist
```

`R29.7` and `R29.8` can run in parallel once `R29.6` has landed. They do not share files, apart from `top_chrome.rs`, which `R29.8` does not touch.

## 6. Decisions to make before `R29.4`

Each decision has a recommended default. Changing one changes the rule text in §7.

| # | Decision | Recommended | Alternative |
|---|---|---|---|
| A | Surface model | **Backdrop plus lifted cards.** The window, docks and status bar sit on a light backdrop (`L ≈ 0.965`). The toolbar strip, sheet content and settings cards are white cards with a two-layer shadow (a sharp edge shadow plus a soft distance shadow). | Keep the current five tiers and only lighten the values. This is less work but keeps the flat look. |
| B | Top-chrome height | **Per platform, same action card.** macOS: a `38 pt` merged title strip, plus a `52 pt` action card (icon above label, at most two label lines) on a `6 pt` backdrop margin, about `96 pt` against `66 pt` today. Windows and Linux: native title bar, the `28 pt` in-window menu bar, and the same card, about `86 pt` of in-window chrome against `66 pt`. So we spend about 20–30 pt of height to get recognisable, untruncated actions. | **Compact:** icons beside labels in a `40 pt` card (about 12 pt less). We could offer it as a View preference later, but not in R29. |
| C | Icon base set | **Phosphor** (MIT licence; `256`-unit grid). Use the **regular** weight at rest and the **fill** weight for the selected state of rails and tabs (Fluent's outline/filled rule). Regular strokes render at about `1.5 pt` at `24 pt`, `1.25 pt` at `20 pt` and `1 pt` at `16 pt`. Add CurveBook's own scientific icons, redrawn to match, in both weights where they appear in a rail or tab. | **Lucide** (ISC licence). It has outline icons only, so the selected state would need our own filled drawings or an accent tint. |
| D | `GraphSheet` and `LayoutSheet` primary action | **`Export Figure…`**, the verb that finishes the job, like PowerPoint's **Share**. **Graph Type** becomes a gallery (`R29.13`). | No primary action on graph sheets. |
| E | Inspector at first launch | **Collapsed to its rail**, opening when the user selects something that has settings or pins it. Remember the user's last state. | Open, as today. |
| F | Data-grid header | **Two tiers.** Tier 1 holds the editable column or group title. Tier 2 holds subcolumn labels and appears only when a column has replicates or roles to show. The archetype badge moves to the pane header. The `<|>` row-title toggle moves to the header context menu. | Keep three tiers and only remove the repeated "X". |
| G | Text rendering per platform | **Native look per OS.**<br>• macOS: hinting off; `SFNS` instanced at `wght 400` and `wght 590` (a real Semibold), with `opsz` set to the size where the axis exists.<br>• Windows: `Segoe UI Variable Text` (Windows 11) instanced the same way, falling back to static `Segoe UI`; hinting on.<br>• Linux: a bundled SIL OFL face staged into Linux packages only, falling back to the `fontdb` system sans; hinting on.<br>Decide after A/B renders on all three platforms. | Bundle one OFL face on every platform. That gives one exact look, but the app then no longer matches each system's own text. |
| H | Body size and line height | **Keep `13 pt`** on every platform (the macOS system body size), and give multi-line body text (notes, descriptions, settings-row descriptions) an `18 pt` line height (≈ 1.38×, as Fluent recommends). | Fluent's `14 / 20`. That fits Windows better, but would make CurveBook larger than native Mac apps. |

---

## 7. Exact design-guide changes (landed by `R29.4`)

Rule IDs are never reused. Changed rules keep their number. New rules take the next free number in their section.

### 7.1 `docs/design-language.md`

**§1 Principles: add V1.4 and V1.5**

> - **V1.4 The work is the focus.** The active sheet (grid, result table or figure paper) MUST take most of the window at the default size. Chrome recedes: neutral, unfilled at rest, and collapsible. When space runs out, chrome gives way before content does. *Check: review (§12); `RegionBudgets`.*
> - **V1.5 One look on every platform.** Everything this spec governs (spacing, type sizes and line heights, surfaces and elevation, radii and strokes, colour roles, icons, controls and layout) MUST be the same on macOS, Windows and Linux. Only what the operating system owns adapts: the UI font face and glyph rendering (V5.8), the window title bar (V3.7), scrollbar behaviour (V4.9), the menu bar, and shortcut labels ([`interface-design.md` §1](interface-design.md#1-platform-conventions)). *Check: review of the three-platform renders (§11).*

**§3 Surfaces and elevation: replace the tier table and V3.3 and V3.5** (decision A):

> Four opaque tiers, from lowest to highest elevation:
>
> | Elevation | Tier | Token(s) | Used for |
> |---|---|---|---|
> | 0 | Backdrop | `surface_backdrop` | Window background behind everything; the Navigator, Inspector rail and status footer sit directly on it; the figure `canvas_mat` |
> | 1 | Card | `surface_card` (white in `Light`) + `card_edge` hairline + `elevation_card` | The action strip (`elevation_strip`), sheet content planes (data grid, result tables, notes), figure paper (`paper_white`), and settings cards |
> | 2 | Floating | `surface_card` + `border` + `elevation_float` | Menus, popovers, tooltips |
> | 3 | Modal | Dialog on a `scrim` backdrop + `elevation_modal` | Dialogs |
>
> Recessed wells (`surface_recessed`) are not a tier. They are an *inset* inside a card or the backdrop, used only for search and filter fields, segmented-control tracks and galleries.
>
> - **V3.3 Named elevation, two shadows each.** Every elevation token is two shadows cast in the same direction: a sharp *key* shadow that defines the edge (offset `0, 1`, blur `2`) and a soft *ambient* shadow that suggests distance. Levels: `elevation_card` (ambient blur `4`), `elevation_strip` (blur `8`), `elevation_float` (blur `16`), `elevation_modal` (blur `32`); key opacity at most 14% and ambient at most 10% in `Light`, stronger in `Dark` where shadows read less. Shadows MUST come from these tokens, and inline content inside a card MUST NOT cast one. *Check: review; token test that each level has two layers.*
> - **V3.5 Light-mode surface separation.** In `Light`, the backdrop sits at OKLab `L ≈ 0.965` and cards at `L = 1.0`. A card is set apart from the backdrop by its hairline and shadow together, so the lightness step MAY be below `0.045`. Hover tint, recessed wells and dividers MUST stay distinguishable on both backdrop and card: `ΔL >= 0.03` against the surface they sit on. Neutral chroma MUST stay `<= 0.004`, so the chrome reads as neutral grey rather than tinted slate. *Check: test `derived_palette_keeps_chrome_neutral_and_accent_distinct_from_okabe_ito_series` (`theme.rs`), updated.*
> - **V3.6 No resting fills on actions.** In `Light` and `Dark`, buttons, toolbar actions, list rows, chips, tabs and inline formatting buttons MUST have no fill and no border at rest. Hover adds `hover_bg`; selection follows V2.3. The egui default widget visuals MUST match this (inactive `bg_fill` and `weak_bg_fill` transparent, inactive `bg_stroke` none), so a plain `egui` widget cannot reintroduce grey boxes. Exceptions: the single primary button (accent fill) and dialog **Cancel** and **Apply** secondary buttons (`button_bg`). `HighContrast` keeps every boundary (V2.10). *Check: unit test on `Tokens::to_visuals`; review.*
> - **V3.7 One top bar on macOS.** On macOS, the window title bar and CurveBook's top strip MUST be one bar: traffic lights, anchors (logo, New, Undo, Redo), the centred document title with the dirty marker, Search and Split. Windows and Linux keep the native title bar and the in-window menu bar; a custom Windows title bar is out of scope. *Check: review; `top_chrome_height_for_host` test.*

**§4 Spacing: change V4.3 and V4.5, and add V4.8 and V4.9**

> - **V4.3 Groups are set apart by space first.** Spacing between groups MUST be at least twice the spacing within a group, and at least `space_lg` (`12 pt`) in toolbars, the Inspector and dialogs. Add a `1 pt` divider only when space alone cannot separate them. *Check: review.*
> - **V4.5 Splitters are gutters.** Pane splitters reserve `4 pt` of backdrop between cards (`splitter_visual_w`) and accept the pointer across an `8 pt` hit zone (`splitter_hit_slop_w`). In `Light` and `Dark`, they paint nothing at rest. They paint a `1 pt` `divider` line on hover and an accent line while dragging. `HighContrast` paints the `divider` line at rest. A splitter MUST NOT paint `border`. *Check: review.*
> - **V4.8 Fixed toolbar frame.** The action strip has one height and one position for every sheet kind. Switching sheets changes only its contents, never its size, position or card. *Check: test that `top_chrome_height` is the same for every `Tier2SheetContext`.*
> - **V4.9 Scrollbars follow the platform.** On macOS, scrollbars are thin overlay bars shown while scrolling or hovering. On Windows and Linux, they are thin and always visible. Overlay bars MUST NOT cover a control's hit area while visible (the existing "scrollbars clear of controls" gate applies to both kinds). *Check: gate in `verify_egui_frame_parity`; review.*

**§5 Typography: change V5.1 and the type table, and add V5.7 and V5.8** (decisions G and H)

> Type table: add a **Line height** column. `type.body` and `type.numeral` are `13 pt` on an `18 pt` line for multi-line text; single-line controls centre on their own height. `type.section` is `13 pt` **Semibold** (`wght 590`, or the face's Semibold), not Bold.
>
> - **V5.1 Four sizes.** UI text MUST use only `11.5`, `13`, `15` and `18 pt`. The `14 pt` regular fallback for `type.section` applies only when no bold face *and* no variable `wght` axis is available. *Check: review; sizes come from `LayoutMetrics`.*
> - **V5.7 Wrap, don't truncate.** Labels on toolbar actions, tabs, buttons and settings rows MUST wrap to at most two lines rather than truncate. Truncation with "…" is allowed only for user content (sheet names, cell text, file paths), and it MUST show the full text in a tooltip and the accessible name (I9.2). *Check: ellipsis gate in `verify_egui_frame_parity`, extended to toolbar labels; review.*
> - **V5.8 Each platform's own UI face, drawn as that platform draws it.** The primary face is the platform's UI face: the macOS system face (`SFNS`), `Segoe UI Variable Text` on Windows 11 (else `Segoe UI`), and on Linux a SIL OFL face bundled into Linux packages through `CURVEBOOK_FONTS_DIR` (else the `fontdb` system sans). A bundled face MUST NOT displace the system UI face on macOS or Windows. Variable faces MUST be instanced explicitly: `wght 400` for body text and `wght 590` for the Semibold family, with `opsz` set to the size where the axis exists. Glyph hinting is off on macOS (as CoreText draws) and on for Windows and Linux. *Check: test in `fonts.rs` that the Semibold family is registered for a variable face and that the bundled tier never precedes the system UI face on macOS or Windows; review of the three-platform A/B renders.*

**§6 Shape: add V6.5**

> - **V6.5 Edges stay square.** Bars and panels that touch the window edge (the top strip, the in-window menu bar, docks on the backdrop, the status footer) MUST NOT be rounded. Cards inset from the edge use `radius_lg`. *Check: review.*

**§7 Standard controls: edit table rows and add three**

- **Ghost button:** unchanged ("No fill or border at rest; `hover_bg` on hover"). It now also covers inline formatting buttons (`H`, `B`, `I`, lists), which become icon-only ghost buttons with tooltips.
- **Secondary button:** "Dialog footers only (**Cancel**, **Apply**)."
- **Swatch or card picker:** "No fill at rest, because the thumbnail is the content. `hover_bg` on hover. Selected: `active_bg` plus a `1 pt` accent outline."
- **Toggle button:** "Ghost at rest. Selected: `active_bg` plus a `1 pt` accent outline." (Drop "`button_bg` or".)
- **New: Toolbar action.** "Icon (`20 pt`) above a **Small** label, wrapping to at most two lines (V5.7), ghost (V3.6), at least `28 pt` wide. Groups are separated by `space_lg` and a `1 pt` `divider` hairline. Icon-only (`16 pt`) is used only for universal anchors (Undo, Redo, Search, Split, dock rails) and needs a tooltip (V8.4)."
- **New: Gallery.** "A row of up to 6 thumbnail cards in a `surface_recessed` well inside the action strip, with a trailing **More…** that opens the full picker dialog. Used to pick a visual preset (graph type, colour scheme). Thumbnails render the real choice, not a generic glyph."
- **New: Tooltip.** "Label and shortcut on one line. At most one muted description line, only for icon-only controls or when the label is shortened (I6.1). A disabled reason replaces the description. Width at most `280 pt`. Placed below the control, and MUST NOT cover the control's own pane header."
- **Data grid:** "One `surface_card` plane, `1 pt` divider lines, at most two header tiers (`gui-layout-spec.md` §8.2), subtle alternating rows. Selecting cells highlights the cells and their row and column *headers* only, not the whole column body."

**§8 Iconography: replace V8.1 and V8.2, and add V8.6 and V8.7** (decision C)

> - **V8.1 Sizes.** Icons are `20 pt` on toolbar actions with a label below, `16 pt` on icon-only buttons and dock rails, `14 pt` beside text, and `12 pt` in badges. `12 pt` icons are informational only, never a click target on their own. Strokes come from the icon set and scale with the icon (Phosphor regular: about `1.5 pt` at `24`, `1.25 pt` at `20`, `1 pt` at `16`). *Check: review.*
> - **V8.2 One icon set, drawn from SVG.** Icons MUST come from CurveBook's icon set in `assets/ui/icons/`, tracked in [`ASSETS.md`](../ASSETS.md). The set combines a curated subset of **Phosphor** (MIT licence; credited in [`ATTRIBUTION.md`](../ATTRIBUTION.md)) for general actions with CurveBook's own icons for scientific concepts, drawn to match. Icons are rasterised by the shared icon renderer at device pixels and tinted with a single token (`icon`, `on_accent` or a status token). They MUST NOT be hand-drawn with `Painter` line segments; disclosure triangles (V8.3) and grid glyphs are the exceptions. They MUST NOT use two tones or data colours (V1.1). Sheet-kind icons are frameless. Icon IDs name what the icon shows (`funnel`, `bar_chart`), not what it means. *Check: gate `cargo xtask assets`; test that every `IconId` resolves to a tracked SVG; review.*
> - **V8.6 Show icons with words.** Toolbar actions show an icon and a label (§7 *Toolbar action*). Navigator rows show their sheet-kind icon. Status badges pair an icon with text (V2.5). *Check: review.*
> - **V8.7 Outline at rest, filled when selected.** Rail, tab and toggle icons use the regular (outline) weight at rest and the fill weight when selected or open, together with `active_bg` (V2.3). The fill weight MUST NOT be used for anything else. *Check: review.*

**§11 Verification gates:** add the `Tokens::to_visuals` no-resting-fill test (V3.6), the two-layer elevation test (V3.3), the fixed-frame height test (V4.8), the `IconId` resolution test (V8.2), the font-instance and font-tier test (V5.8), and a row for the **three-platform renders** (`R29.15`: the `doc_screenshots` example run on macOS, Windows and Linux runners, uploaded as artifacts; for review, not a pass/fail gate).

**§12 Review checklist: add**

> - [ ] No action, chip or row has a fill or border at rest (V3.6); splitters are gutters (V4.5).
> - [ ] The active sheet dominates the window; graphs open fitted to their pane (V1.4).
> - [ ] The action strip keeps its frame across sheet kinds; labels wrap and never truncate (V4.8, V5.7).
> - [ ] Every icon comes from the SVG set and is single-colour; selected rail and tab icons use the fill weight (V8.2, V8.7).
> - [ ] No label clips at `ui_scale 2.0` (text enlarged to 200%).
> - [ ] The change looks right in the macOS, Windows and Linux renders, not only on the author's machine (V1.5).

**§13 Known deviations:** add one row per rule that the app does not yet meet, each pointing to its closing item:

- `D5`: V3.6, V3.3, V3.5 and V4.9 → `R29.6`
- `D6`: V4.5 and V6.5 → `R29.6`
- `D7`: V5.7, V5.8 and the type-table line height → `R29.7` and `R29.9`
- `D8`: V8.2 → `R29.11`
- `D9`: V4.8 → `R29.9`
- `D10`: V3.7 → `R29.12`
- `D11`: V1.4 → `R29.1` and `R29.8`

### 7.2 `docs/interface-design.md`

- **I4.1** append: "A toolbar's primary action MUST be a verb that produces or delivers a result (**Analyze**, **Edit Parameters**, **Export Figure…**). Pickers for mode, type or format are never primary." (decision D)
- **New I3.x (focus and targeting):** "The status footer, the zoom readout and the sheet switcher describe the **focused pane**. In split view they follow focus, not the document's last active sheet."
- **New I8.x (feedback):** "Zoom readouts show the real scale, so `Fit` on a small window shows `63%`, not `100%`."
- **New I4.6 Open on the work.** "A new project opens with the Navigator open and the Inspector collapsed to its rail. The Inspector opens when the user selects something with settings or pins it, and the app remembers the last state. Graphs and layouts open at `Fit` in every pane." (decision E)
- **§1 Platform conventions table:** add rows for **UI font** (V5.8), **Title bar** (V3.7) and **Scrollbars** (V4.9), and a sentence pointing to V1.5: everything else looks the same on every platform. I1.2 (one dialog footer order) is unchanged.

### 7.3 `docs/implementation/gui-layout-spec.md`

- **§2.1 anatomy diagram:** redraw it with the macOS combined title-bar strip, the floating action card, the backdrop gutters, and the Inspector rail as the default.
- **§3.1 and §3.2:** add the heights from decision B:
  - macOS: `top_strip_h 38` + `action_strip_h 52` + `card_margin 6` (about `96 pt`).
  - Windows and Linux (in-window menu, native title bar): `28` + `52` + `6` (about `86 pt` inside the window).
  - Update the contextual action table: `GraphSheet` and `LayoutSheet` primary becomes **Export Figure…**, and **Graph Type** becomes a gallery.
- **§7 status footer:** "follows the focused split pane"; the zoom readout shows absolute scale.
- **§8.2 data grid:** replace the three-tier diagram with the two-tier header (decision F). The archetype badge moves to the pane header, and the row-title toggle moves to the header context menu.
- **§8.11 A:** state that Fit applies to **both** split panes on open and on pane resize until the user zooms.
- **§9.1 tokens table:** add `surface_backdrop`, `surface_card`, `card_edge`, `elevation_card`, `elevation_strip`, `elevation_float`, `elevation_modal`, `top_strip_h`, `icon_toolbar_pt (20)`, `icon_inline_pt (16)` and `line_height_body (18)`.

### 7.4 Other files

- **`ASSETS.md`:** add the `assets/ui/icons/` rows (`R29.11`). The `toolbar_menus/` rows are replaced, not duplicated.
- **`ATTRIBUTION.md`:** add a Phosphor entry with its MIT copyright notice (`R29.11`).
- **`docs/licences.md`:** MIT is already allowed. Add "icon assets" to the scope of the MIT row (`R29.11`).
- **`docs/clean-room.md`:** add one line saying that permissively licensed icon sets are allowed as assets, while icons imitating a competitor's product artwork are not (`R29.4`).
- **Site screenshots and the manual:** reshoot in `R29.14`. The manual's toolbar wording changes where **Graph Type** becomes a gallery (`R29.13`).
- **`docs/development.md#fonts`:** document that Linux packages stage one SIL OFL UI face through `CURVEBOOK_FONTS_DIR`, and that macOS and Windows builds do not (`R29.7`).
- **`.github/workflows/`:** one `workflow_dispatch` job with an OS matrix that runs the existing `doc_screenshots` example and uploads the images, with `permissions: contents: read` (`R29.15`).

---

## 8. Risks

- **Gate churn.** Each visual PR moves layout gates. Keep widget IDs stable (`toolbar.*`, `split.header.*`), and redirect `WorkflowRun` tests to new controls without loosening their assertions (AGENTS testing rule 4).
- **Contrast.** Lighter chrome makes hover tints and dividers harder to see. V2.8–V2.9 tests must stay green, and the new V3.5 `ΔL >= 0.03` floor guards hover and dividers.
- **Height.** Decision B spends about 30 pt. Check the `1440 × 600` and `640 × 420` cases in §9.4 of the layout spec: the action card must shed labels (icon only, with a tooltip) before it sheds actions.
- **The font change differs per platform.** Hinting off suits Retina macOS but may look soft on `1.0×` external displays; Segoe UI Variable and the Linux face need their own A/B. Decide only from the three-platform renders at `1.0×` and `2.0×`.
- **Icon licence hygiene.** Copy Phosphor SVG sources (MIT) in whole files with their notice. Never trace icons from other products, and do not use Fluent or other vendor icon sets.

- **Screenshot drift across platforms.** Font metrics differ per OS, so the same layout can wrap differently. The wrap rule (V5.7) and the `ui_scale 2.0` check catch most of it. The three-platform renders catch the rest before merge, not after.
