# CurveBook Design Language (Visual Design)

> **CurveBook design specs.** Guided by the adopted [Design Philosophy](design-philosophy.md) (`DP1`–`DP7`), this spec governs how the desktop app **looks**: colour, surfaces, spacing, type, shape, controls, icons, motion, and figure colour. How **figures** look on paper (type sizes, strokes, markers, honest defaults, layout pages) is in [`figure-design.md`](figure-design.md). How the app **behaves** (keyboard, focus, dialogs, wording, messages, usability review) is in [`interface-design.md`](interface-design.md). How the **manual** is written is in [`documentation-design.md`](documentation-design.md). Shell regions, breakpoints, and per-surface layouts are in the [GUI layout spec](implementation/gui-layout-spec.md), which defers to this file for every visual rule.

CurveBook is a workstation for scientific data, statistics, and figures. The interface stays quiet so the numbers, curves, and figures carry the visual weight.

## How to read this spec

- **Rule IDs.** Every rule has an ID (`V2.4`). Cite the ID in reviews, code comments, and pull requests. IDs are never reused; a retired rule keeps its number and says so.
- **Strength.** **MUST** and **MUST NOT** are binding. **SHOULD** means "do this unless the pull request states a reason". **MAY** is optional. (Meanings follow RFC 2119 / RFC 8174.)
- **Rationale.** New or amended rules state their rationale in one line, distinguishing empirical evidence from CurveBook craft convention (see [`design-philosophy.md` §2](design-philosophy.md#2-taking-a-position-and-showing-our-work) and [`design-philosophy-sources.md`](design-philosophy-sources.md#curvebooks-own-choices)).
- **Check.** Each rule ends with how it is checked: a named **gate** (`cargo xtask …`), a named **test**, or **review** (a person checks it during code review). A rule checked only by review says so.
- **Source of truth.** Token *values* live in code: [`LayoutMetrics`](../crates/ui-egui/src/egui_shell/layout.rs), [`Tokens`](../crates/ui-egui/src/egui_shell/tokens.rs), and [`ThemeSeeds` / `UiThemeSpec`](../crates/ui-egui/src/theme.rs). Values repeated here are for reading only. If this file and the code disagree, that is a bug: fix one of them in the same pull request.
- **Deviations.** Where the app does not yet meet a rule, the rule is still binding and the gap is listed in [§13 Known deviations](#13-known-deviations) with the roadmap item that closes it.
- **Units.** Sizes are logical points (`pt`) at `1.0×` UI scale. `ui_scale` is clamped to `0.75–3.0`.

---

## 1. Principles

- **V1.1 Colour belongs to data and meaning.** Chrome surfaces stay neutral. Saturated colour is reserved for plotted data, the single primary accent, status/provenance, and the 3 landmark toolbar icon inks (`Cyan` create, `Purple` analysis, `Blue` export on ~80% neutral ground, never on chrome surfaces, V2.2). *Check: review.*
- **V1.2 Surfaces before boxes.** Hierarchy comes from opaque surface tiers and spacing (Gestalt *common region* and *proximity*; Palmer, 1992; Wertheimer, 1923), not from outlining every group. *Check: review (§12).*
- **V1.3 One cue, one meaning.** Each visual cue (a colour, a stroke, a glyph, a weight) has exactly one job across the app. Two meanings never share an identical cue. *Check: review.*
- **V1.4 The work is the focus.** The active sheet (data grid, result table, or figure paper) MUST take most of the window at the default size. Chrome recedes: neutral, unfilled at rest (V3.6), and collapsible. When space runs out, chrome gives way before content. *Check: review (§12); `RegionBudgets`.*
- **V1.5 One look on every platform.** Everything this spec governs (spacing, type sizes and line heights, surfaces and elevation, radii and strokes, colour roles, icons, controls, and layout) MUST be the same on macOS, Windows, and Linux. Only what the operating system owns adapts: the UI face and glyph rendering (V5.8), the window title bar (V3.7), scrollbar behaviour (V4.9), the menu bar, and shortcut labels ([`interface-design.md` §1](interface-design.md#1-platform-conventions)). *Check: review of the three-platform renders (§11).*

### When the spec is silent

When laying out a new dialog, inspector section, card, or empty state that no numbered rule covers directly, use these craft checks as tie-breakers (alongside V4.10–V4.12, V5.9, V6.6–V6.7, and §12):

- **Remove before adding.** If a surface feels busy, first ask what can be deleted, merged, or tucked behind a disclosure (**Advanced**, **More…**) before adding a divider, heading, or box to organise it. Every visible control costs attention; show the common 80% path directly.
- **Keep spatial continuity.** Layers and transitions should show where things live: a popover anchors to the control that opened it, a collapsed dock folds into the rail on that same edge, and a modal clearly belongs to its document window.
- **Prefer direct manipulation; use the Inspector for precision.** When a user can act directly on the data or figure (double-click an axis title, drag a legend or split divider, click a series to select it), support that directly and keep the Inspector as the exact numeric companion.
- **Preview before committing.** Where practical (graph-type thumbnails, colour schemes, sliders), show the effect live and revert cleanly on `Esc` or **Cancel**, so users can explore without fear.
- **Signal affordance on hover.** Because actions have no resting fill or border (V3.6), hover fill and accurate cursors (pointer hand, resize arrows, I-beam) carry the cue *before* the click.
- **Give secondary surfaces the same care.** Empty states, Preferences, import warnings, and rare error dialogs follow the same alignment rails, prose width, and spacing discipline as the main workspace.

---

## 2. Colour

Chrome surfaces use crisp neutral OKLab/OKLCH steps (`c <= 0.004`, `#FFFFFF` cards in `Light` and neutral charcoal in `Dark` so chrome stays quiet next to `#FFFFFF` figure paper; Ottosson, 2020), paired with **[Flexoki](https://stephango.com/flexoki)** (Steph Ango, 2023, MIT licence, credited in [`ATTRIBUTION.md`](../ATTRIBUTION.md)) inky accents, semantic status hues (`accent`, `error`, `warning`, `stale`, `link_green`, and low-chroma `*_bg` tints in `ThemeSeeds`), and toolbar action icons (`icon_ink_*` in `Tokens`, matching light `600`, dark `400`, and high-contrast `300` stops): **Neutral** (file, edit, text, print, pane, help), **Data = blue**, **Create = cyan**, **Analysis = purple**, **Graph = orange**, and **Destructive = red** (never Flexoki's olive green). `HighContrast` preserves pure `#000000`/`#FFFFFF` AAA contrast with Flexoki `300` accent and status stops. Figure palettes (§10) are unaffected.

- **V2.1 Derive, don't pick.** UI code MUST take colours from `Tokens`. New raw colour literals in `crates/ui-egui/src` are allowed only for plotted data, palette swatches, and canvas geometry, each marked `// design-token-exempt: <reason>`. *Check: gate `cargo xtask design-tokens` (raw-colour ceiling).*
- **V2.2 Neutral surfaces, 3-tone landmark icon inks, and distinct status hues.** Toolbars, docks, inspectors, and dialogs MUST keep neutral surfaces; Flexoki inks (`icon_ink_*`) appear ONLY on icon glyphs, never as panel, card, or resting toolbar button fills. In the captioned toolbar band ~80% of glyphs stay on the softer Flexoki `icon_ink_neutral` so they recede cleanly behind 3 spaced landmark tones: **Cyan** (`New`, `+ Constant`), **Purple** (`Analyze`, `Interpret`), and **Blue** (`Export`), painted slightly bolder (`24 pt` vs. `22 pt`, or `32 pt` on the `60 × 76 pt` **Analyze** anchor button) without resting hero backgrounds. `Red` is reserved for font colour at rest and destructive buttons (`Delete`, `Clear`, `Remove Constant`, `Exclude`) on hover/press. Light-theme inks are Flexoki `600`, Dark `400`, HighContrast `300`; every ink MUST keep `>= 3:1` against the toolbar's resting, hover (`Tokens::toolbar_hover_bg`) and toggled (`Tokens::toolbar_active_bg`) fills in every theme. Semantic status hues MUST remain perceptually separated: `error` and `warning` hues MUST stay separated by `>= 30°` in OKLCH hue or a clear lightness step, and `role_cat` MUST NOT reuse the `warning` hue (`V1.3`, `DP3`). Chrome MUST NOT use the categorical data palettes. *Rationale (empirical):* keeping chrome colour sparse and perceptually separated preserves search pop-out and prevents colour-role confusion (Carter, 1982; Christ, 1975; [`design-philosophy.md` `DP3`](design-philosophy.md#dp3-the-work-carries-the-weight)). *Check: `wcag_22_sc_1_4_11_non_text_contrast_across_all_themes`, `captioned_toolbar_all_four_views_share_one_rendered_grid`, theme hue-separation test.*
- **V2.3 Accent budget.** Outside semantic toolbar icon inks (V2.2), the single UI accent colour MUST be used only for:
  1. the fill of the single primary button on a surface (`accent_strong`, with `on_accent` text);
  2. the active-selection cue: the leading bar on the selected list row, the `1 pt` outline on a selected swatch, card picker, or toolbar/footer toggle button, the active tab underline, a checked checkbox, switch, or segment, and the `2 pt` bar on the focused split-pane header;
  3. the `2 pt` keyboard focus ring (`focus_ring`);
  4. hyperlink text (V2.4).

  Anything else uses neutral or status tokens. *Check: review; V2.4 text use by gate.*
- **V2.4 Accent-coloured text means "this is a hyperlink".** Text in the accent colour (`text_link`) MUST appear only inside `ui_kit::link_button`, which also shows a pointing-hand cursor, underlines on hover, and keeps a `>= 24 pt` target height. Column headers, role badges, section headings, formula prefixes, status text, provenance badges, and `+ New` rows MUST NOT use it. The gate offers a `// blue-text-exempt: <reason>` marker; using it needs reviewer approval and a deviation entry in §13. *Check: gate `cargo xtask design-tokens` (unauthorized accent text).*
- **V2.5 Never colour alone; keep status hues distinct.** Error, warning, stale, excluded-cell, broken-link, and provenance states MUST pair colour with a second cue: an icon, a stroke pattern (dashed, for example), a type style (italic or strikethrough, for example), or a text label. Excluded cells, for example, are muted, italic, struck through, and marked with a corner triangle. In addition, the `error` and `warning` hues themselves MUST stay perceptually separated (`>= 30°` OKLCH hue or a clear lightness step), and non-status role badges such as `role_cat` MUST NOT reuse the `warning` hue (`V1.3`, `V2.2`, `DP3`). *Rationale (empirical):* redundant cues support colour-vision deficiency while separated status hues prevent false warning signals (`DP3`). *Check: review; theme hue-separation test.*
- **V2.6 Provenance is not focus.** Linked-data region borders and status dots MUST use provenance tokens (live: `link_green`, broken: `link_red` plus a broken-link glyph and dashed stroke) that cannot be mistaken for the focus ring or the selection cue. Under V1.3, a `2 pt` accent outline means keyboard focus and nothing else. *Check: review.*
- **V2.7 Emphasized vs. unemphasized selection.** Selection in the focused pane uses `active_bg`; selection kept in an unfocused pane uses the neutral `selection_unemphasized_bg`, so only one region claims focus at a time. *Check: review.*
- **V2.8 Text contrast.** Applying WCAG 2.2 by analogy, per the W3C WCAG2ICT guidance:
  - In `Light` and `Dark`, every text-on-surface pair MUST reach `>= 4.5:1` (SC 1.4.3).
  - In `HighContrast`, every text-on-surface pair MUST reach `>= 7:1` (SC 1.4.6), and primary text MUST reach `>= 18:1`. The `18:1` bar is CurveBook's own, not a WCAG level.
  - `text_disabled` is exempt (SC 1.4.3 exempts inactive components), but a disabled control MUST still look different from an enabled one.

  *Check: tests `canonical_tokens_meet_wcag_aa_and_preserve_scientific_palettes` (`tokens.rs`), `all_theme_presets_meet_wcag_aa_and_keep_paper_white` (`theme.rs`).*
- **V2.9 Non-text contrast.** Every cue needed to identify a control or its state (selected, checked, focused, error) MUST reach `>= 3:1` against the colours next to it, in every theme (SC 1.4.11). A text label identifies a text button, so in `Light` and `Dark` text buttons, rows, and tabs need no boundary, and hover (pointer feedback, not a state needed to identify the control) changes only the fill. The selected state keeps a `>= 3:1` accent cue: the leading bar on a list row, or a `1 pt` outline on a selected swatch, card picker, or toggle button. `HighContrast` draws button and hover boundaries and tests them (V2.10). A `1 pt` border alone does not establish conformance. Borderless cues (tab underlines, checkbox ticks, switch thumbs and off tracks, slider thumbs and ticks, segmented tracks, focus rings) are listed and tested one by one. *Check: test `wcag_22_sc_1_4_11_non_text_contrast_across_all_themes` (`tokens.rs`).*
- **V2.10 Three themes.** `Light`, `Dark`, and `HighContrast` MUST all be derived from the same seeds. `HighContrast` adds explicit structural borders on every surface tier and interactive boundary. *Check: tests in V2.8–V2.9.*

---

## 3. Surfaces and elevation

Four opaque tiers, from lowest to highest elevation:

| Elevation | Tier | Token(s) | Used for |
|---|---|---|---|
| 0 | Backdrop | `surface_backdrop` | The window background behind everything. The Project Navigator, dock rails, Trailing Studio body, and status footer sit directly on it, as does the figure `canvas_mat`. |
| 1 | Card | `surface_card` (`#FFFFFF` in `Light`) + `card_edge` hairline + `elevation_card` | Sheet content planes (data grid, result tables, notes), figure paper (`paper_white`, always `#FFFFFF` per V3.4), and settings cards (V7.5). The captioned-group toolbar band is a card raised to `elevation_strip`. |
| 2 | Floating | `surface_card` + `border` + `elevation_float` | Menus, popovers, tooltips |
| 3 | Modal | Dialog on a `scrim` backdrop + `elevation_modal` | Dialogs |

Recessed wells (`surface_recessed`) are not a tier. They are an inset inside a card or on the backdrop, used only for search and filter fields, segmented-control tracks, and galleries.

- **V3.1 Use the tiers, not borders.** Groups MUST be separated by tier and spacing. Bordered frames MUST NOT be nested inside bordered panels. Resting `1 pt` borders belong only on editable inputs (V6.3). *Check: review (§12).*
- **V3.2 Higher is lighter in Dark mode.** In `Dark`, each tier MUST be lighter in OKLab lightness than the tier below it. *Check: review (specimen screenshots).*
- **V3.3 Named elevation, two shadows each.** Every elevation token is two shadows cast in the same direction: a sharp *key* shadow that defines the edge (offset `0, 1`, blur `2`) and a soft *ambient* shadow that suggests distance. Levels, by ambient blur: `elevation_card` (`4`), `elevation_strip` (`8`), `elevation_float` (`16`), `elevation_modal` (`32`). In `Light`, key opacity is at most 14% and ambient at most 10%; In `Dark`, where shadows barely read, cards and floats take their edge from `card_edge` drawn slightly *lighter* than the card fill (a faint rim), and shadow opacity stays within the `Light` limits. Shadows MUST come from these tokens, and content inside a card MUST NOT cast one. *Check: review; token test that every level has two layers.*
- **V3.4 Figure paper stays white.** `paper_white` is white in every theme, so a figure on screen looks like the exported file. *Check: test `all_theme_presets_meet_wcag_aa_and_keep_paper_white`.*
- **V3.5 Light-mode surface separation.** In `Light`, the backdrop sits at OKLab `L ≈ 0.965` and cards at `L = 1.0` (`#FFFFFF`, matching `paper_white` per V3.4). A card is set apart from the backdrop by its hairline and elevation together, so this lightness step MAY be below `0.045`. Hover tint, recessed wells, and dividers MUST stay distinguishable on both backdrop and card (`ΔL >= 0.03` against the surface they sit on). Neutral chrome chroma MUST stay `<= 0.004`, so chrome reads as crisp neutral grey rather than tinted parchment next to white figure paper, while accents, semantic status hues, and toolbar icons carry the Flexoki palette. *Check: test `derived_palette_keeps_chrome_neutral_and_accent_distinct_from_okabe_ito_series` (`theme.rs`).*
- **V3.6 No resting fills on actions.** In `Light` and `Dark`, buttons, toolbar actions, list rows, chips, tabs, and inline formatting buttons MUST have no fill and no border at rest; hover adds `hover_bg`, and selection follows V2.3. egui's default widget visuals MUST match (inactive `bg_fill` and `weak_bg_fill` transparent, inactive `bg_stroke` none), so a plain `egui` widget cannot bring grey boxes back. Exceptions: the single primary button (accent fill) and dialog-footer secondary buttons (`button_bg`). `HighContrast` keeps every boundary (V2.10). *Check: unit test on `Tokens::to_visuals`; review.*
- **V3.7 One top bar on macOS.** On macOS, the window title bar and CurveBook's top strip MUST be one bar: traffic lights (dropped in fullscreen) and the centred document title with the reserved dirty marker (`•`). **Home** (CurveBook mark + Home), **New**, **Undo**, **Redo**, **Pane** (Navigator, Inspector, Split, Family), and the single **Search** (`Cmd+K`) icon button live in the Tier-2 captioned toolbar band on every platform. Windows and Linux keep the native title bar and the in-window menu bar, with the same Tier-2 toolbar band. *Check: test `top_chrome_height_for_host`; review.*

---

## 4. Spacing, metrics, and target sizes

| Token | Value | Use |
|---|---|---|
| `space_xxs` | `2 pt` | Inset inside a compact badge or icon–label pair |
| `space_xs` | `4 pt` | Icon to label; tightly coupled controls |
| `space_sm` | `6 pt` | **Transitional** compact dock/form step (V4.2) |
| `space_md` | `8 pt` | Controls within a group; form rows; dock, card, and popover padding |
| `space_lg` | `12 pt` | Between groups; dialog margins; one nesting indent |
| `space_xl` | `16 pt` | Between major sections of a dialog or inspector |
| `space_xxl` | `24 pt` | Outer margins of Welcome and empty states |

- **V4.1 Space from the scale.** Padding, gaps, and margins MUST come from the scale. Off-scale literals need `// design-token-exempt: <reason>`. *Check: gate `cargo xtask design-tokens` (raw-size ceiling).*
- **V4.2 Retire the `6 pt` step.** `space_sm` breaks the `4 pt` rhythm. New code SHOULD NOT use it; existing uses move to `space_xs` or `space_md` when their file is next edited. *Check: review.*
- **V4.3 Groups are set apart by space first.** Spacing between groups MUST be at least twice the spacing within a group, and at least `space_lg` (`12 pt`) in toolbars, the Inspector, and dialogs. The captioned toolbar places a `1 pt` divider in each `12 pt` gutter to mark its titled sections. Elsewhere, add a divider where spacing needs help. *Check: review.*
- **V4.4 Shared header datum.** The Project Navigator, centre split-pane headers, and Trailing Studio MUST share one `32 pt` header height (`panel_header_h`) with a single `1 pt` divider beneath. *Check: test `panel_header_baseline_parity` (`driver.rs`).*
- **V4.5 Splitters are gutters.** Pane splitters reserve `4 pt` of backdrop between cards (`splitter_visual_w`) and accept the pointer across an `8 pt` hit zone (`splitter_hit_slop_w`). In `Light` and `Dark` they paint nothing at rest, a `1 pt` `divider` line on hover, and an accent line while dragging. `HighContrast` paints the `divider` line at rest. A splitter MUST NOT paint `border`. *Check: review.*
- **V4.6 Target sizes.** Standalone interactive controls MUST be at least `24 × 24 pt` (WCAG 2.2 SC 2.5.8, applied by analogy with `1 pt = 1 CSS px`); toolbar controls at least `28 pt` (`min_toolbar_target_pt`). Allowed exceptions and their justifications (splitters, canvas grips, grid cells) are listed in [GUI layout spec §9.4](implementation/gui-layout-spec.md#94-mandatory-layout-verification-gates). *Check: gate `wcag_258_target_size` in `verify_egui_frame_parity`.*
- **V4.7 Dense without shrinking.** Make room by removing duplicate chrome, never by shrinking targets below V4.6. *Check: review.*
- **V4.8 Fixed toolbar frame and 3-zone spatial stability.** The captioned-group toolbar band has two fixed modes: a standard two-row band (`106 pt` card height on a `4 pt` `space_xs` backdrop margin, `114 pt` Tier 2 total) and a compact one-row band (`44 pt` card height on a `4 pt` margin, `52 pt` Tier 2 total) when the window height is below `560 pt` (`compact_toolbar_max_h_pt`) or when selected in Settings. Within the active mode, the band MUST keep an identical frame height and position across every sheet kind; switching sheets changes only its contextual middle zone, never its frame size, position, or card. Following [`design-philosophy-sources.md` Decision #3](design-philosophy-sources.md#decision-log), the band is partitioned into three spatially stable zones: (1) **left-pinned global landmarks** (`Home`, `File`, `Undo`, `Clipboard`), (2) **one bounded contextual middle zone** swapping as a unit per sheet type (never mutating on sub-selection per `I4.7`), and (3) **right-pinned global landmarks** (`Export`, `Pane`, `Help`, `Search`). Learned outer landmark coordinates MUST NOT reflow across sheet switches or viewport resizes; when space narrows, middle-zone groups collapse in priority order into captioned pickers that MUST show a dropdown chevron (`▾`) (`V4.6`, `V4.7`, `D19`). *Rationale (empirical):* fixed outer landmarks and bounded zones preserve users' spatial memory of command locations across sheet switches and resizes (Uddin & Gutwin, 2021; Scarr et al., 2012; [`DP2.2`](design-philosophy.md#dp2-a-known-place-for-everything)). *Check: test that top-chrome height and pinned outer landmark coordinates remain stable across sheet contexts and resizes within each mode.*
- **V4.9 Scrollbars are slim, muted, unified, and platform-appropriate.** Across the Project Navigator, Trailing Studio (Inspector), and centre sheet tables (DataSheet, ResultSheet), every scrollable pane MUST take its scrollbar styling exclusively from `Tokens::platform_scroll_style_for` with **no per-panel style overrides**, painting muted neutral handles (`foreground_color = false`; `border` at rest → `text_muted` on hover → `text_primary` while dragging) rather than heavy high-contrast bars. Resting bars stay slim (`5–6 pt`) and MUST widen their thumb and pointer hit area to `8–10 pt` on hover via `scroll_bar_hover_thickness`. On macOS, scrollbars are overlay bars shown while scrolling or hovering and MUST provide a subtle overflow cue or brief reveal on open/resize so hidden overflow stays discoverable; on Windows and Linux, centre-table scrollbars stay visible while side-pane scrollbars show when needed. Overlay bars MUST NOT cover a control's hit area while visible. *Rationale (empirical + craft convention):* muted `5–6 pt` bars keep chrome recessive (`DP3`), widening to `8–10 pt` on hover eases pointer acquisition, and macOS overflow cues prevent hidden-scroll blindness (`DP4.1`). *Check: "scrollbars clear of controls" gate in `verify_egui_frame_parity`; unit test on `Tokens::platform_scroll_style_for`; review.*
- **V4.10 Inner ≤ outer.** Padding inside a container MUST be at least the gap between the items inside it and no more than the space outside it: *gap within a group ≤ container padding ≤ gap between containers*. A card whose padding is tighter than the gap between its rows makes the rows look detached from it. *Check: review.*
- **V4.11 Few alignment lines (consistent edges over equal gaps).** Inside one panel, Inspector section, or dialog, labels and controls MUST align to at most three vertical lines (the labels' leading edge, the controls' leading edge, and the controls' trailing edge). Every 2-column Inspector row helper (including `studio_two_col_widths` and `render_scrub_unit_field`) MUST share one aligned right-column rail with zero horizontal jumps between sibling rows, and MUST absorb `2×–3×` short-label translation expansion (and taller CJK line heights) via flexible label widths or stacked label-above-control fallbacks rather than truncating labels or breaking alignment stops ([`design-philosophy-sources.md` Decision #1](design-philosophy-sources.md#decision-log), [`localization.md`](localization.md)). Prefer a clean, consistent leading edge over perfectly equal gaps — ragged edges disrupt perceived order far more than small spacing variations. Controls with the same role in one group share one width (for example the numeric fields for axis minimum and maximum), instead of each sizing to its contents. When a row mixes font sizes or controls, align text on shared baselines or cap height, never by line-box or widget bounding-box centres (each glyph box includes line-height padding, so box-centring mixed sizes looks crooked — fix the alignment datum, never tweak font sizes to compensate). *Rationale (empirical + craft convention):* fewer vertical alignment stops speed scanning (Tullis, 1983; Parush et al., 1998; [`DP3`](design-philosophy.md#dp3-the-work-carries-the-weight)), while uniform control widths within a group are a CurveBook craft convention. *Check: cross-locale layout tests (`R36.9`); review.*
- **V4.12 No layout jumps.** A state change MUST NOT move neighbouring controls. Cues that come and go (the `•` unsaved marker, validation messages, hover icons, live status badges) reserve their space or sit in a fixed slot, and changing numeric readouts use aligned numerals with a fixed minimum width. Within one context, an action that does not apply is disabled, not hidden ([`interface-design.md` I4.7](interface-design.md#4-commands-and-action-hierarchy)). *Check: test that toggles each such state and asserts that neighbouring widget rectangles are unchanged; review.*

---

## 5. Typography

Each platform's own UI face (V5.8). No font binaries are committed to the repository; release builds stage SIL OFL faces at build time via `CURVEBOOK_FONTS_DIR` under separate `ui` and `export` roles ([`development.md#fonts`](development.md#fonts)).

| Role | Token | Size and weight | Line height (multi-line) | Use |
|---|---|---|---|---|
| Small | `type.small` | `11.5 pt` regular | `16 pt` | Status readouts, badges, hints, shortcut pills, toolbar action labels |
| Body | `type.body` | `13 pt` regular | `18 pt` | Control labels, menus, body text |
| Section | `type.section` | `13 pt` Semibold, `text_strong` | `18 pt` | Group headings in panels and dialogs, including Navigator group headers |
| Numeral | `type.numeral` | `13 pt`, uniform digit width | — | Data-grid and result-table numbers |
| Title | `type.title` | `15 pt` Semibold, `text_strong` | `20 pt` | Panel and dialog titles |
| Display | `type.display` | `18 pt` regular | `24 pt` | Welcome and empty-state headlines only |

Single-line controls centre their text on the control's own height, by cap height (V5.8); the line heights apply to wrapped or multi-line text (notes, descriptions, settings-row descriptions, two-line toolbar labels).

- **V5.1 Four sizes.** UI text MUST use only `11.5`, `13`, `15`, and `18 pt`, on every platform. The single exception: if the UI face has neither a Semibold or Bold face nor a variable `wght` axis, `type.section` falls back to `14 pt` regular so headings still differ from body text. *Check: review; sizes come from `LayoutMetrics`.*
- **V5.2 Nothing below `11.5 pt`.** *Check: review.*
- **V5.3 At most three sizes per panel.** Section headings differ from body by weight, not size. *Check: review (§12).*
- **V5.4 One job per cue.** Size and Semibold weight mark titles (`15 pt` Semibold outranks `13 pt` Semibold section headings); Semibold weight marks section headings and the active item in a list; `text_muted` marks secondary text. Whole paragraphs MUST NOT be bold. *Check: review.*
- **V5.5 Aligned numerals.** Numeric columns MUST be right-aligned with digits of equal width. egui does not apply the OpenType `tnum` feature, so at start-up the app measures the advance widths of `0`–`9` in the primary sans face. If they are equal, numerals use that face; otherwise aligned columns use a uniform-digit system sans or a cap-height-matched system monospace. *Check: review (implemented by `fonts::aligned_numeral_font_id`).*
- **V5.6 Wording and capitalisation** follow [`interface-design.md` §6](interface-design.md#6-micro-copy-and-labels).
- **V5.7 Wrap, don't truncate.** Labels on toolbar actions, tabs, buttons, and settings rows MUST wrap to at most two lines rather than truncate. Truncation with "…" is allowed only for user content (sheet names, cell text, file paths), and MUST show the full text in a tooltip and the accessible name ([`interface-design.md` I9.2](interface-design.md#9-non-visual-accessibility)). No label may clip at `ui_scale 2.0`. *Check: ellipsis gate in `verify_egui_frame_parity`, extended to toolbar labels; review.*
- **V5.8 Each platform's own UI face, drawn as that platform draws it.**

  | Platform | Primary UI face | Fallback | Glyph hinting |
  |---|---|---|---|
  | macOS | The system face (`SFNS`, variable) | Helvetica Neue | Off, as CoreText draws |
  | Windows | `Segoe UI Variable Text` (Windows 11, variable) | `Segoe UI` | On |
  | Linux | One SIL OFL face staged into Linux packages through `CURVEBOOK_FONTS_DIR` | The system sans found by `fontdb` | On |

  A bundled face MUST NOT displace the system UI face on macOS or Windows. V5.8 governs interface typography (`ui` role) only; figure export and canvas-preview typography uses the separate `export` role (Liberation Sans 2.1.5 staged in every release build; see [`graphing-and-layouts.md` §7](implementation/graphing-and-layouts.md#7-export-typography-reproducibility--risk-spike-s2) and [`development.md#fonts`](development.md#fonts)), and interface fonts never affect exported figures. Single-line text in controls MUST be centred on the face's cap height — measured from a fixed capital reference (such as `"H"`) for that font size, not the full line box and not per-string glyph `mesh_bounds` — because ascender/descender metrics differ between platform faces and per-string ink bounds make sibling labels in one row (`px` vs. `mm` vs. `in`) bounce vertically. Variable faces MUST be instanced explicitly: `wght 400` for text and `wght 590` for the Semibold family, with `opsz` set to the text size where the axis exists. *Check: tests in `fonts.rs` that the Semibold family is registered for a variable face and that the bundled tier never precedes the system UI face on macOS or Windows; review of the three-platform renders at `1.0×` and `2.0×`.*

  **Design record (`opsz` & hinting verification):** When the primary face exposes an `opsz` axis, CurveBook instances `opsz` once at the `13 pt` body size (clamped to the axis bounds) on both the regular (`wght 400`) and Semibold (`wght 590`) font registrations. Registering four separate family entries (`11.5`, `13`, `15`, `18 pt`) per weight would quadruple egui's font-family atlas slots for minimal optical delta on a 6.5 pt span, while `13 pt` matches the primary readable tier (`type.body`, `type.section`, `type.numeral`). Glyph hinting is disabled on macOS (`TextOptions::font_hinting = false`) and enabled on Windows and Linux (`true`). Linux `1.0×` / `2.0×` renders are verified locally via `doc_screenshots`; macOS and Windows `1.0×` / `2.0×` A/B renders will be captured and inspected via the `R29.15` GitHub Actions `renders.yml` workflow once pushed.
- **V5.9 Readable line length.** Prose in the interface (dialog text, notices and messages, settings-row descriptions, tooltip descriptions, empty states) MUST wrap at most `540 pt` wide, about 75 characters of `13 pt` Latin text, however wide the window is. The limit is in points, not characters, so German and CJK text follow it too. User-written content (Experiment Notes) is exempt. *Check: review; the tooltip, notice, and settings-row builders cap their text width.*

---

## 6. Shape: radii and strokes

| Token | Value | Use |
|---|---|---|
| `radius_sm` | `3 pt` | Badges, cell highlights |
| `radius_md` | `6 pt` | Buttons, inputs, list rows, segments and segmented tracks |
| `radius_lg` | `8 pt` | Menus, popovers, cards (including grouped settings cards, V7.5), dialogs |
| `stroke_thin_pt` | `1 pt` | Dividers and input borders |
| `stroke_focus_pt` | `2 pt` | Focus ring, active tab underline, focused split-pane header bar |

- **V6.1 Radii from the scale.** Pill and switch tracks use half their height. *Check: review.*
- **V6.2 Quiet dividers.** `divider` marks structure: pane seams, header baselines, grid lines. *Check: review.*
- **V6.3 Borders mark editability.** The higher-contrast `input_border` MUST be used only on editable text and numeric fields and dropdowns, so editable fields stand out from actions at a glance. In `Light` and `Dark`, buttons, rows, and tabs MUST NOT draw a resting or hover border; take outlines from `widgets::control_stroke` and plain `egui` buttons from `widgets::text_button`. *Check: review.*
- **V6.4 `2 pt` is reserved.** A `2 pt` stroke MUST be used only for the cues in the table above. *Check: review.*
- **V6.5 Edges stay square.** Bars and panels that touch the window edge (the top strip, the in-window menu bar, docks on the backdrop, and the status footer) MUST NOT be rounded. Cards inset from the edge use `radius_lg`. *Check: review.*
- **V6.6 Nested corners.** When a rounded element sits inside a rounded container and its inset is smaller than the container's radius, its radius MUST be the container's radius minus the inset, rounded to the nearest radius token (or square when that is below `2 pt`). Example: hover highlights inset `3 pt` inside the `8 pt` action card use `radius_md` (`6 pt`). When the inset is at least the container's radius, the element keeps its own role radius. *Check: review.*
- **V6.7 Snap to the pixel grid.** Hairlines, card edges, splitter and divider lines, focus rings, and icon origins MUST land on physical pixel boundaries (using `pixels_per_point`), so a `1 pt` line is one crisp row of device pixels at `1.0×` and two at `2.0×`, and a pre-rasterised icon is never resampled. Paint through the shared rounding helpers, never with a raw fractional rectangle edge. This matters most on `1.0×` and `1.25×` Windows and Linux screens. *Check: unit test on the shared painters and the icon renderer at `1.0×`, `1.25×`, `1.5×`, and `2.0×`.*
- **V6.8 Optical centring and round overshoot.** No layout engine corrects optical illusions automatically: asymmetric shapes (play triangles, disclosure arrows, chevrons) MUST be nudged `0.5–1 pt` toward their visual mass rather than centred by bounding box, and round shapes (radio circles, circular badges) SHOULD overshoot equivalent square shapes by `0.5–1 pt` (for example a `16 pt` radio circle paired with a `15 pt` checkbox square) so both carry equal visual weight. *Check: review.*

---

## 7. Standard controls and states

Each interactive role has one recognisable look (Gestalt *similarity*) and one `ui_kit` builder. Never hand-draw a control a builder already covers.

| Role | Look | Rules |
|---|---|---|
| **Primary button** | Accent fill, `on_accent` text, `radius_md` | At most one per surface ([`interface-design.md` I4.1](interface-design.md#4-commands-and-action-hierarchy)). |
| **Ghost button** | No fill or border at rest; `hover_bg` on hover | Default for pane-header, footer, and inline actions, including note formatting (`Bold`, `Italic`, lists), which are icon-only ghost buttons with tooltips (V8.4). |
| **Secondary button** | `button_bg` fill; `1 pt` border in `HighContrast` | Dialog footers only (**Cancel**, **Apply**). |
| **Segmented control** | Shared `surface_recessed` track; equal-width segments; active segment raised on `surface_card` | Pick one of ≤ 4 short text options on a single line (no wrapping pill clouds, V7.4; distinct from `I5.7`'s ≤ 3 cap for inline dialog radio/checkbox rows). Never mixes icons with text, or actions with state. |
| **Underline tabs** | Full-word labels; `2 pt` accent underline on the active tab | Inspector sections and multi-tab results. Never abbreviated (`Leg`, `Annot`). |
| **List row** | No fill at rest; `hover_bg` on hover; selected: `active_bg` plus a leading accent bar | Navigator, Family pane, menus, and pickers (`widgets::paint_hover_row`). |
| **Swatch or card picker** | No fill at rest, because the thumbnail is the content; `hover_bg` on hover; selected: `active_bg` plus a `1 pt` accent outline (`ui_kit::control_stroke`) | Pick one visual item (palette, grid layout, graph type) (V7.4). |
| **Toggle button** | Ghost at rest; selected: `active_bg` (`toolbar_active_bg` in the toolbar band) plus a `1 pt` accent outline (`ui_kit::control_stroke`); icons switch from Material Symbols Rounded `weight 500` `fill=0` (outlined) at rest to `fill=1` (filled) when selected/open across toolbar and footer (V8.7, `D21`) | On/off in toolbar or footer (V7.4). |
| **Toolbar action** | Ghost (V3.6) inside a 3-zone pinned-landmark band (left-pinned `Home`/`File`/`Undo`/`Clipboard`, one bounded per-sheet contextual middle zone, right-pinned `Export`/`Pane`/`Help`/`Search`, V4.8, `D19`). Universal frequent actions (`Undo`, `Redo`, `Cut`, `Copy`, `Paste`, `Bold`, `Italic`, `Print`, `Delete`) stay icon-only; abstract and domain-specific toolbar actions pair their `fill=0` Material Symbols Rounded `weight 500` glyph with a short text label sized for `2×–3×` localization expansion (`D20`, `D21`). Split buttons join a default body and chevron segment with a hover-only divider; menu buttons open a menu on click anywhere (V7.6). The right-pinned **Help** group pairs a lightened Search pill (`input_bg` fill + `divider` hairline: `🔍 Ctrl+K` / `⌘K`) with **Cite** and **Help**. | Never wraps onto an extra band (V7.7, `D18`). Compact mode shows one row of `36 × 36 pt` group pickers with dropdown chevrons (`▾`) and tooltips; narrow layouts collapse middle-zone groups in priority order into chevron-marked pickers and spill into **More** (`⋯`) without shifting outer landmark coordinates (`D19`). Measurements and collapse order live in [GUI layout spec §3.2](implementation/gui-layout-spec.md#32-captioned-group-toolbar-band-106-pt-two-row--44-pt-compact). |
| **Gallery** | Popover thumbnail gallery anchored to its toolbar control inside a `surface_recessed` well with `radius_md` thumbnail cards rendering the live choice and an optional trailing **More…** link; selection as for card pickers. | Pick a visual preset without opening a modal dialog, with live preview before commit. **Graph Type** and **Palette** both open as popover thumbnail galleries from their **Change** group buttons on graph sheets so the 13-group Graph band stays compact (`~1,300 pt`). |
| **Tooltip** | Tier 2 floating card, at most `280 pt` wide: the label and shortcut on one line; at most one muted description line for icon-only controls, shortened labels ([`interface-design.md` I6.1](interface-design.md#6-micro-copy-and-labels)), and domain-help modal section titles/parameter options (`U12`, `R31.10`); a disabled reason replaces the description | Every icon-only control, every disabled control (including inside modals and open menus), and meaningful modal section headings/options. Placed below the control; MUST NOT cover the control's own pane header. |
| **Switch** | Pill track (V6.1) on the trailing edge of its row; accent track and thumb at the trailing end when on; neutral track with a visible boundary and thumb at the leading end when off | On/off in live-apply panel bodies (Inspector) where changes take effect immediately with no Cancel/OK rollback (V7.4). Never in top toolbars. Replaces toggle buttons such as "Show X: On". |
| **Checkbox** | Vector box on the leading side of a sentence-case label | On/off in OK/Apply or Cancel-revert dialogs (including Preferences), picking several items from a list (filters, columns, groups, comparisons), and table or tree rows (V7.4). |
| **Radio / Dropdown** | Leading radio vector control, or dropdown (`input_bg` fill with quiet `1 pt` `divider` hairline in `Light`/`Dark`, `input_border` in `HighContrast`) | Pick one of > 4 options (> 3 inline dialog radios per `I5.7`) or long labels (watch German) (V7.4). Visual pickers such as **Palette** use a single-row swatch dropdown (`PaletteId::ALL`) rather than multi-row button grids. |
| **Slider** | Track with labelled tick marks at suggested stops; current value shown beside it | Bounded values on a continuous scale where in-between values make sense (opacity, size, zoom, target power) (V7.4). Arrow keys step; clicking a tick jumps to it. |
| **Stepper** | Unified bordered `[ − \| value \| + ]` control (`input_bg`, `divider` hairline, `radius_md`) | Small integer counts in the Inspector (for example replicate subcolumns), aligned to the 2-column property grid. |
| **Settings row** | Sentence-case title, optional one-line `text_secondary` description under it, control on the trailing edge; rows grouped on a `radius_lg` (`8 pt`) card with `divider` lines between rows | Preferences and dialog option sections; compact form (no description, tighter spacing) in the Inspector (V7.5). |
| **Text, search, numeric input** | `input_bg` fill, quiet `1 pt` `divider` hairline in workspace side panes (`input_border` in modal dialogs and `HighContrast`), `2 pt` focus ring when focused | The only resting-bordered family (V6.3); keeping side-pane inputs at `divider` weight balances Navigator and Inspector chrome. |
| **Data grid** | One `surface_card` plane, `1 pt` divider lines, neutral `header_bg` headers (at most two tiers, [GUI layout spec §8.2](implementation/gui-layout-spec.md#82-virtualized-data-grid-datasheet)), subtle alternating rows; selecting cells highlights the cells and the matching row and column headers, never a whole column body | No per-cell rounded boxes; one renderer in single and split panes. |
| **Link** | `ui_kit::link_button` (V2.4) | Navigation only. |

- **V7.1 Use the builder.** Each role above MUST be drawn by its `ui_kit` / `widgets` builder. Popups MUST be built with `ui_kit::action_menu_popup` or have a bounded width. *Check: gate `cargo xtask design-tokens` (unconstrained-popup check); review.*
- **V7.2 Distinct states.** Every interactive control MUST show distinct rest, hover, pressed, focused, selected, and disabled states using `hover_bg`, `pressed_bg`, `active_bg`, `selection_unemphasized_bg`, `focus_ring`, and `text_disabled`; the selected, focused, and error cues meet V2.9. Pressed is one step past hover, moving further from the surface (darker in `Light`, lighter in `Dark` and `HighContrast`): `pressed_bg` for neutral controls, `accent_pressed` for the primary button, `error_pressed_bg` for destructive buttons, and `Tokens::toolbar_pressed_bg` in the toolbar band. Pressed MUST NOT reuse the selected fill (`active_bg`) or the `2 pt` focus ring (V6.4). *Check: test `v7_2_pressed_state_steps_past_hover_and_never_reuses_selected` (`tokens.rs`); test in V2.9; review.*
- **V7.3 Visible focus.** Keyboard focus MUST be shown by the `2 pt` focus ring on the focused control or grid cell. The ring MUST NOT be hidden by other content (SC 2.4.7, SC 2.4.11). *Check: review.*
- **V7.4 Choose the control by what it sets.** Pick the control from the table below:

  | What it sets | Control |
  |---|---|
  | Pick one of ≤ 4 short text options (one line) | Segmented control (raised neutral segment; never wraps into pill clouds) |
  | Pick one of ≤ 3 short options inline in a dialog | Inline horizontal radio row ([`interface-design.md` I5.7](interface-design.md#5-dialogs)) |
  | Pick one of > 4 options (> 3 inline radios) or long labels (watch German) | Vertical radio stack, aligned grid, or dropdown |
  | Pick one visual item (palette, grid layout, graph type) | Swatch or card picker (`active_bg` + `1 pt` accent outline) |
  | On/off in live-apply panel body (Inspector) | Switch |
  | On/off in OK/Apply or Cancel-revert dialog (including Preferences) | Checkbox (≤ 3 short inline options per `I5.7`, else vertical stack or aligned grid) |
  | On/off in toolbar/footer | Toggle button (`active_bg` + `1 pt` accent outline) |
  | Pick several (filters, columns) | Checkbox list, or filter chips that toggle on/off |

  Additional rules:
  - **Segmented controls vs. inline dialog radio/checkbox rows (reconciled with [`interface-design.md` I5.7](interface-design.md#5-dialogs)):** Segmented controls stay capped at `≤ 4` short text options on a single line (no wrapping pill clouds), whereas inline horizontal radio or checkbox rows in dialogs follow `I5.7` and are capped at `≤ 3` short options, switching to a vertical stack, aligned grid, or dropdown above 3 options or when `2×–3×` translation growth widens labels (`DP3`, Decision #1). *Rationale (craft convention informed by empirical form guidelines):* bounded single-row choices prevent ragged wrapping clouds while the exact `3` vs. `4` cutoff is a CurveBook craft convention ([`design-philosophy-sources.md`](design-philosophy-sources.md#curvebooks-own-choices)).
  - A switch MUST be used only where the change takes effect immediately with no Cancel/OK rollback (the Inspector). The thumb position MUST show the state as well as the track colour (V2.5), and the off track MUST meet V2.9 against its surface.
  - A checkbox MUST be used for on/off settings anywhere **Cancel** or **OK**/**Apply** can revert or commit the change (including Preferences, which has Cancel/OK rollback), as well as for picking several items from a list and in table or tree rows.
  - A bounded value on a continuous scale with suggested stops (for example 25 / 50 / 75 %) SHOULD use a slider with labelled ticks and a visible value, not a row of preset buttons. Where any value can be entered, a numeric field sits beside the slider. A slider MUST be operable by arrow keys and by clicking a tick (SC 2.5.7).
  - A fixed set of conventional choices where in-between values make no sense (confidence level 90 / 95 / 99 %, α, Linear / Log10 / Log2) stays a segmented control (≤ 4 short labels, one line) or vertical radio stack / dropdown (> 4 or long labels).
  - Statistical parameters a user types exactly (α as a free value, axis limits, starting values for fits) MUST NOT be slider-only.

  *Check: review.*

- **V7.5 Settings rows.** Preferences and dialog option sections SHOULD lay out options as settings rows: meaning on the leading side, state on the trailing edge, grouped under a short section heading on a `radius_lg` (`8 pt`) card. A description line explains what the option does in plain words, which replaces tooltip-only explanations there. The Inspector uses the compact row (no description; the explanation goes in the tooltip) so its height stays close to today's. Buttons keep `radius_md` (`6 pt`); pill-shaped buttons are not used. *Check: review.*
- **V7.6 Split buttons vs. menu buttons.** Always draw a dropdown control as **one bounded control**, never an icon plus a detached arrow cell:
  - **Choose the kind:** Use a **split button** only when one clear default covers most clicks (e.g. **New**, **New Sheet**, **Save**, **Paste**); otherwise use a **menu button** (e.g. **Export** on data sheets, **Import**, **Sort**, **Help**) where clicking anywhere opens the list.
  - **Unified chrome:** One outer outline and hover highlight covers icon, label, and chevron together. On a split button, the hairline divider between halves appears **only on hover**, so each half lights up independently while reading as one unit at rest.
  - **Geometry & targets:** On a **large two-row split button**, the icon half runs the default and the `Label ▾` half below opens the list. On a **small single-row button**, an `8–10 pt` chevron tucks directly against the right edge with no gap; both halves of a split button MUST still meet the `V4.6` minimum click-target size (`>= 24 × 24 pt`).
  - **Defaults:** Action split buttons (**New**, **Save**, **Paste**) MUST always run the same fixed default for muscle memory. Value-picker split buttons (colour, line style, marker) remember and display the **last value used**.
  - **Menu contents:** Put the default first so the list explains the button; show keyboard shortcuts; end dialog-opening items with `…` (V8.5); keep lists to roughly `<= 10` items grouped with separators; use visual galleries for visual choices (**Graph Type**, **Palette**); remove dropdowns that hold only 1–2 items (show them as direct buttons) or only rare actions (leave those to the menu bar).
  - **Keyboard & accessibility:** `Alt+Down` (`Option+Down` on macOS) opens the menu when focused. A split button MUST expose two accessible names (e.g. `"New"` and `"More New options"`).
  *Check: `wcag_258_target_size` gate; review.*
- **V7.7 Toolbar 3-zone stability, action labels, and no wrapping.**
  - **Three-zone pinned-landmark layout ([`design-philosophy-sources.md` Decision #3](design-philosophy-sources.md#decision-log)):** Left-pinned global landmarks (`Home`, `File`, `Undo`, `Clipboard`), one bounded per-sheet contextual middle zone swapping as a unit per sheet type (never mutating on sub-selection), and right-pinned global landmarks (`Export`, `Pane`, `Help`, `Search`) preserve fixed 2D coordinates across sheet switches and resizes (`V4.8`, `D19`).
  - **Icon-only universal actions vs. labelled domain actions ([`design-philosophy-sources.md` Decision #1](design-philosophy-sources.md#decision-log), `DP3`):** Keep only universal, high-frequency actions icon-only — `Undo`, `Redo`, `Cut`, `Copy`, `Paste`, `Bold`, `Italic`, `Print`, `Delete`. Pair abstract and domain-specific toolbar actions with short text labels (wrapping to at most two lines, never truncating per `V5.7`, designed to absorb `2×–3×` localization expansion, `D20`). Visible group captions identify each functional section, and every button carries a rich tooltip and accessible name (`V8.4`, `V8.6`).
  - **Trailing Help / Search block:** The right-pinned **Help** group pairs a lightened Search pill (`input_bg` + `divider` hairline: `🔍 Ctrl+K` / `⌘K`) with **Cite** and **Help**.
  - **Never wrap; explicit collapse chevrons:** The toolbar band MUST NEVER wrap onto a second band or extra row at any viewport width (`D18`). When horizontal space runs out, middle-zone groups collapse in priority order into captioned dropdown pickers that MUST show a dropdown chevron (`▾`, `D19`) and then spill into the trailing overflow menu (`⋯`), without shifting pinned outer landmarks.
  *Rationale (empirical):* pairing text labels with abstract/domain icons reduces initial errors without hindering icon learning (Wiedenbeck, 1999; `DP3`), while spatially pinned outer landmarks and clean overflow preserve spatial recall (`DP2.2`). *Check: rendered toolbar grid test (`captioned_toolbar_all_four_views_share_one_rendered_grid`), pinned-landmark stability tests (`R36.2`), and review.*
- **V7.8 Inspector & Navigator visual harmony.** Both side panes share one calm, low-contrast visual weight:
  - **Quiet chrome borders:** Side-pane dropdowns, numeric spinners, steppers, secondary buttons, and Navigator search/filter fields use `1 pt` `divider` hairlines at rest in `Light`/`Dark` (`input_border` in `HighContrast`), avoiding heavy charcoal box outlines.
  - **Section headers & property grid:** Inspector sections use sentence-case semibold headings with direct `1 pt` top hairlines (`studio_section_header`) and strict 2-column property rows whose helpers (`studio_two_col_widths`, `render_scrub_unit_field`) share one aligned right-column rail with zero horizontal jumps and `2×–3×` label-expansion fallbacks (V4.11).
  - **Compact selectors & cards:** Multi-series targeting uses a single-row recessed swatch strip (`All` + numbered color dots); graph palettes use a single-row swatch dropdown (`PaletteId::ALL`); **Interpret** uses a top `Assumptions | Methods` segmented switch, a compact status/filter header, and uniform full-width cards with a quiet top-right copy icon and recessed monospace metric badge.
  - **About CurveBook panel:** Calm 4-band layout — CurveBook mark + Name/Version header, personal message card, citation card with inline **Cite CurveBook →**, and license + official CC0 GitHub Invertocat (`20 pt`) footer (I5.5).
  *Check: review of three-platform renders and Inspector screenshots.*

---

## 8. Iconography and glyphs

All UI chrome icons unify forward onto **Material Symbols Rounded `weight 500`** (`@material-symbols/svg-500`, Apache-2.0, credited in [`ATTRIBUTION.md`](../ATTRIBUTION.md)) — retiring Phosphor `assets/ui/icons/base/` — using **`fill=0` Outlined at rest** across the toolbar, rails, tabs, footer, and dialogs, and **`fill=1` Filled strictly for `V8.7` selected/open states** (`D21`; gated in `R36.3` by a `1.0×`/`2.0×` A/B specimen check before bulk migration). Where no Material glyph reads clearly (curve fit, survival, pairwise brackets, histogram, axes), CurveBook draws its own custom scientific SVGs standardized on the matching `~2`-unit rounded stroke grid on a `24×24` viewBox (20-unit live area, rounded caps and joins), dropping `*_solid.svg` duplicates. Every toolbar glyph MUST pass the squint test: on a screenshot at 100% blurred about 3 px, each icon still reads as a distinct shape, and desaturated it is still distinguishable by shape alone. Concrete pictures beat abstract symbols (a curve through dots for "fit", never a generic gear), and no symbol is reused for a different action across the toolbar (Hicks, 2011; McDougall, Curry & de Bruijn, 1999).

- **V8.1 Sizes.** Icons are `32 pt` on `60 × 76 pt` large anchor toolbar buttons (V7.7), `22 pt` in the standard `36 pt` toolbar grid (`24 pt` for non-anchor landmark heroes), `16 pt` on other icon-only buttons and dock rails, `14 pt` beside text, and `12 pt` in badges. A `12 pt` icon is informational only, never a click target on its own. Strokes come from the icon set and scale with the icon (the `weight 500` outline is about `~2` units on `24×24`, scaling proportionally at `20 pt` and `16 pt`). *Check: review.*
- **V8.2 One unified icon set, drawn from SVG.** Icons MUST come from CurveBook's icon set in `assets/ui/icons/` (and schematic graph-type thumbnails in `assets/ui/thumbnails/`), tracked in [`ASSETS.md`](../ASSETS.md). All UI chrome unifies forward onto **Material Symbols Rounded `weight 500`** (`@material-symbols/svg-500`, Apache-2.0, credited in [`ATTRIBUTION.md`](../ATTRIBUTION.md)) — retiring Phosphor `assets/ui/icons/base/` — using **`fill=0` Outlined at rest** across toolbar, rails, tabs, footer, and dialogs, and **`fill=1` Filled strictly for `V8.7` selected/open states** (`D21`; gated in `R36.3` by a `1.0×`/`2.0×` A/B specimen check before bulk migration). CurveBook's custom scientific SVGs standardize on the matching `~2`-unit rounded stroke grid on `24×24`, dropping `*_solid.svg` duplicates. Icons are rasterised by the shared `curvebook-render` SVG icon renderer at device pixels.
  - **Toolbar-band glyphs** paint `fill=0` Outlined at rest (and `fill=1` Filled when toggled/selected per `V8.7`): neutral peers paint in `icon_ink_neutral` at `22 pt`, the 3 landmark tones (`Cyan` create, `Purple` analysis, `Blue` export) paint at `24 pt` in standard cells, and large anchor buttons paint at `32 pt` without resting button backgrounds (V2.2). Disabled buttons keep their ink at `35%` opacity rather than switching to grey.
  - **Non-toolbar action and badge icons** (menus, dock rails, tabs, footer, dialogs, inline controls, status badges) use the same Material Symbols Rounded `weight 500` set (`fill=0` at rest, `fill=1` only when selected/open per `V8.7`) and stay single-token (`icon`, `on_accent`, or a status token).
  - **Scientific/graph icons and graph-type thumbnails** MAY use CurveBook's derived semantic paint slots (`var(--cb-primary)`, `var(--cb-secondary)`, `var(--cb-muted)`) mapped to theme tokens (`graph_thumb_primary`, `graph_thumb_secondary`, `graph_thumb_muted`, or Flexoki role inks on the toolbar) so multi-series and diagnostic plot types read unmistakably while remaining colour-vision safe and theme-coherent.
  - Icons MUST NOT be hand-drawn with `Painter` line segments (disclosure triangles, V8.3, and grid glyphs excepted). Sheet-kind icons are frameless (never a checkmark or slash inside a box). Icon IDs name what the icon shows (`funnel`, `bar_chart`), not what it means.
  *Rationale (empirical + craft convention):* unifying onto one stroke grammar eliminates visual clutter between heavy filled silhouettes and thin outlines and prevents icon-family morphing on selection (`DP3`, `D21`); Material Symbols Rounded `weight 500` is CurveBook's chosen permissive set. *Check: gate `cargo xtask assets`; test that every `IconId` and `ThumbnailGlyphKind` resolves to a tracked SVG; `1.0×`/`2.0×` A/B specimen check (`R36.3`); review.*
- **V8.3 Disclosure triangles** point in the reading direction when collapsed (→ in left-to-right layouts, ← in right-to-left) and down when expanded. They are vector glyphs, never Unicode bullets. *Check: review.*
- **V8.4 Icon-only buttons** MUST have a tooltip and an accessible name ([`interface-design.md` I9.2](interface-design.md#9-non-visual-accessibility)). *Check: review.*
- **V8.5 Reserved glyphs.** Each glyph has one meaning (V1.3):
  - `•` means unsaved changes (dirty document) and nothing else.
  - `⋯` opens an overflow menu.
  - `…` ends truncated text, progress text, or the label of a command that needs more input ([`interface-design.md` I6.3](interface-design.md#6-micro-copy-and-labels)).

  *Check: gate `check_button_no_trailing_ellipsis` in `verify_egui_frame_parity`; review.*
- **V8.6 Label abstract/domain actions; omit redundant Navigator folder icons.** The standard toolbar keeps visible section captions, keeps only universal frequent actions (`Undo`, `Redo`, `Cut`, `Copy`, `Paste`, `Bold`, `Italic`, `Print`, `Delete`) icon-only, pairs abstract and domain-specific toolbar actions with short text labels designed for `2×–3×` localization expansion (`V7.7`, `D20`), and gives every icon-only action a tooltip and accessible name (`V8.4`). The menu bar keeps its text labels. Single-type Navigator folders (`Data Tables`, `Info`, `Results`, `Graphs`, `Layouts`) MUST omit redundant repeated category icons on child rows (`D22`), while retaining type icons where rows are mixed or visually informative (`Family`, flat search results, and per-plot Graph rows). Status badges pair an icon with text (`V2.5`). *Rationale (empirical):* short text labels eliminate first-use guesswork on abstract actions (Wiedenbeck, 1999; `DP3`), and omitting repeated folder-type icons reduces visual clutter without losing type identification (`DP3`). *Check: rendered toolbar grid test and review.*
- **V8.7 Outlined (`fill=0`) at rest, filled (`fill=1`) when selected.** Across toolbar, rails, tabs, footer, and dialogs, Material Symbols Rounded `weight 500` icons MUST use **`fill=0` Outlined at rest** and switch to **`fill=1` Filled strictly for selected or open states**, paired with `active_bg` / `toolbar_active_bg` and the `1 pt` accent outline (`V2.3`, `D21`). The `fill=1` variant MUST NOT be used for resting chrome or any other purpose (`V1.3`), and selection MUST NOT morph between different icon families. *Rationale (craft convention enforcing `V1.3`):* reserving `fill=1` solely for active/selected state gives one consistent selection cue across all chrome surfaces without jarring family swaps. *Check: review.*
- **V8.8 Optical icon baseline beside text.** Icons paired inline next to text MUST be nudged onto the text's baseline / cap-height midline rather than centred blindly on the row's geometric box. Because visual mass varies by silhouette (chevrons, folders, plot marks), apply per-icon vertical optical offsets where geometric centring sits visibly high or low. *Check: review.*

---

## 9. Motion

- **V9.1 Instant high-frequency chrome; short and functional motion elsewhere.** High-frequency, low-novelty chrome — context menus, popovers, the command palette, and grid/list navigation (including scroll-to-selection) — MUST open and respond at **`0 ms`** (instant, with no fade-in and no animated scroll-to-selection; [`DP4.1`](design-philosophy.md#dp4-immediate-reversible-and-slip-resistant)). Functional transitions where motion explains spatial continuity (hover states, dock expand/collapse, explicit find jumps) MUST take no longer than `150 ms` (`max_motion_sec`). *Rationale (craft convention grounded in platform guidance):* `0 ms` instant response removes theatrical lag on repeated desktop actions (`DP4.1`, [`design-philosophy-sources.md`](design-philosophy-sources.md#curvebooks-own-choices)). *Check: `Tokens::configure_style` caps egui's `animation_time` and `scroll_animation` at `max_motion_sec` and high-frequency popups/lists disable fade-in and scroll animation (`v9_2_reduced_motion_disables_egui_animations_and_caps_when_disabled`, `R36.1`); review.*
- **V9.2 Respect reduced motion.** When the operating system's reduce-motion setting is on, every transition and programmatic scroll MUST be immediate. *Check: same test as V9.1; review.*
- **V9.3 Data never animates.** Grid edits, recomputed results, and redrawn charts MUST appear immediately, without animation. *Check: review.*
- **V9.4 Nothing moves at rest.** Continuous motion draws the eye more strongly than colour or size, so anything that keeps moving outcompetes the content beside it (Wong, 2010). Only a running task's progress indicator MAY move continuously, and it stops when the task ends. Pulsing badges, looping hints, blinking carets, and animated empty states MUST NOT be used. When the reduce-motion setting is on, an indeterminate progress indicator MUST hold still (for example a static partial bar with a "Working…" label). *Check: review; the text caret's blink is off (`Tokens` visuals); under reduce-motion the busy card's indeterminate bar is a still, dimmed full-width fill.*

---

## 10. Figures and data colour

Figures (`crates/chart`, `crates/palette`) are styled separately from the UI theme: a figure looks the same whichever theme the app is in (V3.4). The colour rules below apply to figures; everything else about how figures look (type sizes, strokes, markers, honest defaults, layout pages) is in [`figure-design.md`](figure-design.md).

- **V10.1 Colour-vision-safe defaults.** The default categorical palette is Okabe–Ito (Okabe & Ito, 2008). Alternatives in `PaletteId::ALL` include Tol's Bright, Muted, High-Contrast, and Vibrant schemes (Tol, 2021), ColorBrewer `Set2` and `Dark2` (Brewer & Harrower, Apache-2.0), and Monochrome Print. Continuous data use Viridis, Plasma (Smith & van der Walt, 2015), Cividis (Nuñez, Anderton & Renslow, 2018), or Crameri scientific colour maps (Batlow, Lipari; Crameri, Shephard & Heron, 2020). Signed data use diverging maps: Diverging Blue-Red, Crameri's Bam and Berlin, or ColorBrewer PuOr, with the lightness, paper, and centring rules in [`figure-design.md` F4.10–F4.13](figure-design.md#4-honest-defaults). Rainbow and jet maps MUST NOT be offered as defaults. *Check: tests in `crates/palette`.*
- **V10.2 Position over area.** Default graph types SHOULD encode the main comparison as position on a common scale (scatter, line, dot or strip plots, aligned small multiples), not as length without a common baseline, angle, area, or colour saturation (Cleveland & McGill, 1984). *Check: review.*
- **V10.3 Ink for data.** Default figures MUST NOT add decorative backgrounds, 3-D effects, or heavy grids; points, error bars, fitted curves, and significance brackets carry the ink (Tufte, 1983). *Check: review.*
- **V10.4 True minus.** Negative numbers in figure text (ticks, labels, annotations) use the minus sign `−` (U+2212). Editable cells and copied text keep the ASCII hyphen-minus so values paste back as numbers. *Check: review.*

---

## 11. Verification gates

| Check | What it verifies | Rules |
|---|---|---|
| `cargo xtask design-tokens` | Raw colour and size literals stay under tracked ceilings outside token files; no accent text outside `ui_kit::link_button`; no unconstrained `egui::Area` popups. Exemption markers: `design-token-exempt:`, `blue-text-exempt:`, `popup-size-exempt:`. | V2.1, V2.4, V4.1, V7.1 |
| Contrast unit tests (`tokens.rs`, `theme.rs`) | Text and non-text contrast and Light-mode surface separation for every theme | V2.8–V2.10, V3.4–V3.5 |
| `verify_egui_frame_parity` ([`driver/mod.rs`](../crates/ui-egui/src/egui_shell/driver/mod.rs)) over [`zz_overlap_probe.rs`](../crates/ui-egui/tests/ui_shell_suite/zz_overlap_probe.rs) and the shell suites | Target sizes (`wcag_258_target_size`), no overlapping controls, scrollbars clear of controls, the single primary action, `RegionBudgets`, no trailing "…" on buttons, header and split-view parity (`panel_header_baseline_parity`, `split_targeting_parity`, `split_unified_datagrid_parity`), across the window sizes and scales in [GUI layout spec §9.4](implementation/gui-layout-spec.md#94-mandatory-layout-verification-gates) | V4.4, V4.6, V8.5; [`interface-design.md`](interface-design.md) I4.1 |
| `Tokens` unit tests (`tokens.rs`) | No resting fill or border in egui's default inactive widget visuals in `Light` and `Dark`; every elevation level has a key and an ambient shadow; the top-chrome height is identical across toolbar contexts within each mode | V3.3, V3.6, V4.8 |
| `fonts.rs` unit tests | A variable UI face registers a Semibold family; the bundled tier never precedes the system UI face on macOS or Windows | V5.8 |
| Icon registry test | Every `IconId` resolves to a tracked SVG and rasterises at `1.0×`, `1.5×`, and `2.0×` | V8.2 |
| Three-platform renders (desktop UI pull requests and manual runs of [`renders.yml`](../.github/workflows/renders.yml), `R29.15`) | The `doc_screenshots` example run on `macos-latest`, `windows-latest`, and `ubuntu-latest` runners at `--ui-scale` `1.0` and `2.0` (`1440 × 900 pt` logical window), uploaded as `renders-<os>` artifacts for review. **Not a pass/fail gate**; visual pull requests link the run. | V1.5, V5.7, V5.8 |
| `cargo xtask screenshots` / `--check` | Regenerates the widget specimen (`docs/images/specimen-{light,dark,high-contrast}.png`) and checks the PNG files are intact. **It does not test contrast**; the images are for review. | §12 |

---

## 12. Visual review checklist

Before a GUI change counts as done, look at the specimen, the three-platform renders, and the changed surfaces at `1280 × 800`, `1440 × 600`, and `640 × 420 pt` (and at `ui_scale > 1.0` if text density changed), in `Light`, `Dark`, and `HighContrast`:

- [ ] Hierarchy comes from surface tiers and space, not nested boxes; resting borders appear only on inputs (V3.1, V6.3).
- [ ] Gaps come from the scale, and gaps between groups are at least twice those within groups (V4.1, V4.3).
- [ ] No UI text is below `11.5 pt`, and no panel uses more than three sizes (V5.2, V5.3).
- [ ] Each surface has at most one accent-filled primary button; accent text appears only on links (V2.3, V2.4).
- [ ] No state relies on colour alone, `error` and `warning` hues stay perceptually separated (`>= 30°` OKLCH or clear lightness step), `role_cat` never reuses `warning`, and nothing else looks like the focus ring (V2.2, V2.5, V2.6).
- [ ] Disabled controls look different from enabled ones in every theme (V7.2).
- [ ] Icons are crisp, the right size, and frameless; icon-only buttons have tooltips (V8.1–V8.4).
- [ ] Truncated text ends in "…" and shows the full text in a tooltip and its accessible name; labels on actions, tabs, and buttons wrap instead (V5.7).
- [ ] No action, chip, or row has a fill or border at rest; splitters are gutters; edge bars are square (V3.6, V4.5, V6.5).
- [ ] The active sheet dominates the window, and graphs open fitted to their pane (V1.4).
- [ ] The 3-zone toolbar band keeps its frame height and pinned outer landmark coordinates (`Home`/`File`/`Undo`/`Clipboard` left; `Export`/`Pane`/`Help`/`Search` right) across sheet kinds and resizes, swaps only one bounded contextual middle zone per sheet type, labels abstract/domain actions with `2×–3×` expansion headroom while keeping universal actions icon-only, shows dropdown chevrons (`▾`) on collapsed group pickers, and never wraps onto a second band (V4.8, V7.7, V8.6).
- [ ] All chrome icons use unified Material Symbols Rounded `weight 500` (`fill=0` Outlined at rest across toolbar, rails, tabs, footer, and dialogs; `fill=1` Filled strictly for `V8.7` selected/open states) paired with matching `~2`-unit rounded custom scientific SVGs on `24×24`, with the 3 toolbar landmark tones (`Cyan`, `Purple`, `Blue`) free of resting hero backgrounds; single-type Navigator folders omit redundant repeated category icons on child rows (V2.2, V8.2, V8.6, V8.7).
- [ ] Navigator and Inspector share calm `divider`-weight resting borders, unified `Tokens::platform_scroll_style_for` muted scrollbars (`foreground_color = false`, `5–6 pt` resting / `8–10 pt` hover, macOS overflow cue), and one aligned right-column rail across every 2-column Inspector helper (`studio_two_col_widths`, `render_scrub_unit_field`) with zero horizontal jumps and `2×–3×` label-expansion headroom (V4.9, V4.11, V7.8).
- [ ] **Icon squint test.** Blur the toolbar and every icon still has a distinct outline — no symbol is reused for a different action (§8).
- [ ] No label clips at `ui_scale 2.0`.
- [ ] The change looks right in the macOS, Windows, and Linux renders, not only on the author's machine (V1.5).
- [ ] **Squint test.** Blur or squint at the screenshot: at most three visual weights show — (1) the data, figure, or single primary action; (2) labels and section headings; (3) muted metadata, units, and dividers. If a fourth competes, demote something rather than making the main thing louder.
- [ ] **Optical balance.** Single-line text aligns on a shared cap-height baseline across mixed rows (never box centres or per-string ink bounds, V4.11, V5.8); asymmetric glyphs are nudged `0.5–1 pt` toward visual mass and round controls overshoot squares slightly (V6.8); inline icons sit optically on the text baseline (V8.8); leading edges stay crisp rather than ragged (V4.11).
- [ ] Padding, nested radii, alignment lines, and line length follow V4.10, V6.6, V4.11, and V5.9; nothing moves when a state changes (V4.12); lines and icons are crisp at `1.0×` (V6.7).
- [ ] Secondary surfaces (empty states, Preferences, import warnings, rare error dialogs) match the main workspace's alignment rails, prose width, and spacing discipline (§1 *When the spec is silent*).
- [ ] High-frequency chrome (context menus, popovers, command palette, grid/list navigation) opens at `0 ms` with no fade-in or animated scroll-to-selection; nothing moves when the app is idle, and only a running task's progress indicator animates (holding still under reduce-motion) (V9.1, V9.2, V9.4).

The checklist covers appearance only. Passing it is not evidence that a person can complete a workflow ([pitfall #6](pitfalls.md#6-treating-semantic-agent-harness-tests-as-proof-of-human-gui-parity)).

### Canonical reference renders

Compare visual changes against these persisted `2.0×` desktop baselines to prevent drift:

- Light Graph + Navigator + Graph Inspector: [`docs/images/reference-workspace-graph-light.png`](images/reference-workspace-graph-light.png)
- Dark Graph + Navigator + Graph Inspector: [`docs/images/reference-workspace-graph-dark.png`](images/reference-workspace-graph-dark.png)
- Light Results + Interpret: [`docs/images/reference-workspace-results-light.png`](images/reference-workspace-results-light.png)
- Light DataSheet + Table & Selection: [`docs/images/reference-workspace-datasheet-light.png`](images/reference-workspace-datasheet-light.png)

---

## 13. Known deviations

Binding rules the app does not yet meet. Close an entry by fixing the app (or changing the rule) and deleting the row in the same pull request.

`D1`–`D4` were closed on `feature/desktop-visual-overhaul` (`R10.60`, `R10.61`, `R10.62b`), `D5`–`D14` opened by the `R29` design rules were closed across `R29`, and `D15` (Flexoki chrome migration) was closed in `ThemeSeeds`/`DerivedUiPalette`.

| ID | Rule(s) | Gap | Closed by |
|---|---|---|---|
| `D18` | V7.7 | Toolbar band overflow/sizing needs a hard non-wrapping guarantee verified visually across narrow and wide viewports so the band never wraps onto an extra row. | `R31` toolbar polish |
| `D19` | `V4.8`, `V7.7` | Top toolbar uses flat sequential groups that shift `Export`/`Pane`/`Undo`/`Analyze` coordinates across sheet switches and collapse, and collapsed group pickers omit chevrons. | `R36.2` |
| `D20` | `V7.7`, `V8.6` | Only 3 toolbar anchors (`Save`, `Paste`, `Analyze`) carry visible text labels, leaving the remaining abstract/domain toolbar actions icon-only. | `R36.3` |
| `D21` | `V8.2`, `V8.7` | Chrome still splits Material Symbols Rounded filled (toolbar) from Phosphor regular/fill (`base/`), mixing filled silhouettes with thin outlines and morphing families on Navigator selection. | `R36.3` |
| `D22` | `V8.6` | Single-type Navigator folders still repeat category icons on child rows and style `Family` identically to sheet folders. | `R10.65` |

---

## References

- **Ango, S. (2023).** *Flexoki: An inky color scheme for prose and code.* MIT Licence. <https://stephango.com/flexoki>
- **Cleveland, W. S. & McGill, R. (1984).** Graphical perception: Theory, experimentation, and application to the development of graphical methods. *Journal of the American Statistical Association* **79**(387), 531–554. <https://doi.org/10.1080/01621459.1984.10478080>
- **Crameri, F., Shephard, G. E. & Heron, P. J. (2020).** The misuse of colour in science communication. *Nature Communications* **11**, 5444. <https://doi.org/10.1038/s41467-020-19160-7>
- **Hicks, J. (2011).** *The Icon Handbook.* Five Simple Steps.
- **McDougall, S. J. P., Curry, M. B. & de Bruijn, O. (1999).** Measuring symbol and icon characteristics: Norms for concreteness, complexity, meaningfulness, familiarity, and semantic distance for 239 symbols. *Behavior Research Methods, Instruments, & Computers* **31**(3), 487–519. <https://doi.org/10.3758/BF03200730>
- **Nuñez, J. R., Anderton, C. R. & Renslow, R. S. (2018).** Optimizing colormaps with consideration for color vision deficiency to enable accurate interpretation of scientific data. *PLOS ONE* **13**(7), e0199239. <https://doi.org/10.1371/journal.pone.0199239>
- **Okabe, M. & Ito, K. (2008).** *Color Universal Design (CUD): How to make figures and presentations that are friendly to colorblind people.* Jikei Medical School.
- **Ottosson, B. (2020).** *A perceptual color space for image processing* (OKLab and OKLCH). <https://bottosson.github.io/posts/oklab/>
- **Palmer, S. E. (1992).** Common region: A new principle of perceptual grouping. *Cognitive Psychology* **24**(3), 436–447. <https://doi.org/10.1016/0010-0285(92)90014-S>
- **Smith, N. J. & van der Walt, S. (2015).** *A Better Default Colormap for Matplotlib.* SciPy 2015 (Viridis and Plasma; CC0). <https://bids.github.io/colormap/>
- **Tol, P. (2021).** *Colour Schemes*, SRON Technical Note SRON/EPS/TN/09-002, Issue 3.2.
- **Tufte, E. R. (1983).** *The Visual Display of Quantitative Information.* Graphics Press.
- **W3C (2023).** *Web Content Accessibility Guidelines (WCAG) 2.2*, W3C Recommendation — SC 1.4.3, 1.4.6, 1.4.11, 2.4.7, 2.4.11, 2.5.7, 2.5.8; applied to desktop software per *Guidance on Applying WCAG 2.2 to Non-Web Information and Communications Technologies (WCAG2ICT)*. <https://www.w3.org/TR/WCAG22/> · <https://www.w3.org/TR/wcag2ict-22/>
- **Wertheimer, M. (1923).** Untersuchungen zur Lehre von der Gestalt II. *Psychologische Forschung* **4**, 301–350. <https://doi.org/10.1007/BF00410640>
- **Wong, B. (2010).** Points of view: Salience. *Nature Methods* **7**(10), 773. <https://doi.org/10.1038/nmeth1010-773>
