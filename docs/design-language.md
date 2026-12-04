# CurveBook Design Language (Visual Design)

> **CurveBook design triad.** This spec governs how the desktop app **looks**: colour, surfaces, spacing, type, shape, controls, icons, motion, and figure colour. How the app **behaves** (keyboard, focus, dialogs, wording, messages, usability review) is in [`interface-design.md`](interface-design.md). How the **manual** is written is in [`documentation-design.md`](documentation-design.md). Shell regions, breakpoints, and per-surface layouts are in the [GUI layout spec](implementation/gui-layout-spec.md), which defers to this file for every visual rule.

CurveBook is a workstation for scientific data, statistics, and figures. The interface stays quiet so the numbers, curves, and figures carry the visual weight.

## How to read this spec

- **Rule IDs.** Every rule has an ID (`V2.4`). Cite the ID in reviews, code comments, and pull requests. IDs are never reused; a retired rule keeps its number and says so.
- **Strength.** **MUST** and **MUST NOT** are binding. **SHOULD** means "do this unless the pull request states a reason". **MAY** is optional. (Meanings follow RFC 2119 / RFC 8174.)
- **Check.** Each rule ends with how it is checked: a named **gate** (`cargo xtask …`), a named **test**, or **review** (a person checks it during code review). A rule checked only by review says so.
- **Source of truth.** Token *values* live in code: [`LayoutMetrics`](../crates/ui-egui/src/egui_shell/layout.rs), [`Tokens`](../crates/ui-egui/src/egui_shell/tokens.rs), and [`ThemeSeeds` / `UiThemeSpec`](../crates/ui-egui/src/theme.rs). Values repeated here are for reading only. If this file and the code disagree, that is a bug: fix one of them in the same pull request.
- **Deviations.** Where the app does not yet meet a rule, the rule is still binding and the gap is listed in [§13 Known deviations](#13-known-deviations) with the roadmap item that closes it.
- **Units.** Sizes are logical points (`pt`) at `1.0×` UI scale. `ui_scale` is clamped to `0.75–3.0`.

---

## 1. Principles

- **V1.1 Colour belongs to the data.** Chrome is neutral. Saturated colour is reserved for plotted data, the single accent, and status. *Check: review.*
- **V1.2 Surfaces before boxes.** Hierarchy comes from opaque surface tiers and spacing (Gestalt *common region* and *proximity*; Palmer, 1992; Wertheimer, 1923), not from outlining every group. *Check: review (§12).*
- **V1.3 One cue, one meaning.** Each visual cue (a colour, a stroke, a glyph, a weight) has exactly one job across the app. Two meanings never share an identical cue. *Check: review.*

---

## 2. Colour

All interface colours are derived from perceptual seeds in `ThemeSeeds`: a near-neutral cool slate, one clear mid-blue accent, and status seeds for error, warning, stale, and live-link provenance. Ramps step evenly in OKLab lightness; hue steps use OKLCH with chroma-reduction gamut mapping so no colour clips in sRGB (Ottosson, 2020).

- **V2.1 Derive, don't pick.** UI code MUST take colours from `Tokens`. New raw colour literals in `crates/ui-egui/src` are allowed only for plotted data, palette swatches, and canvas geometry, each marked `// design-token-exempt: <reason>`. *Check: gate `cargo xtask design-tokens` (raw-colour ceiling).*
- **V2.2 Neutral chrome.** Toolbars, docks, inspectors, and dialogs MUST stay neutral. Chrome MUST NOT use the categorical data palettes. *Check: review.*
- **V2.3 Accent budget.** The accent colour MUST be used only for:
  1. the fill of the single primary button on a surface (`accent_strong`, with `on_accent` text);
  2. the active-selection cue: the leading bar on the selected list row, the `1 pt` outline on a selected swatch, card picker, or toolbar/footer toggle button, the active tab underline, a checked checkbox, switch, or segment, and the `2 pt` bar on the focused split-pane header;
  3. the `2 pt` keyboard focus ring (`focus_ring`);
  4. hyperlink text (V2.4).

  Anything else uses neutral or status tokens. *Check: review; V2.4 text use by gate.*
- **V2.4 Accent-coloured text means "this is a hyperlink".** Text in the accent colour (`text_link`) MUST appear only inside `ui_kit::link_button`, which also shows a pointing-hand cursor, underlines on hover, and keeps a `>= 24 pt` target height. Column headers, role badges, section headings, formula prefixes, status text, provenance badges, and `+ New` rows MUST NOT use it. The gate offers a `// blue-text-exempt: <reason>` marker; using it needs reviewer approval and a deviation entry in §13. *Check: gate `cargo xtask design-tokens` (unauthorized accent text).*
- **V2.5 Never colour alone.** Error, warning, stale, excluded-cell, broken-link, and provenance states MUST pair colour with a second cue: an icon, a stroke pattern (dashed, for example), a type style (italic or strikethrough, for example), or a text label. Excluded cells, for example, are muted, italic, struck through, and marked with a corner triangle. *Check: review.*
- **V2.6 Provenance is not focus.** Linked-data region borders and status dots MUST use provenance tokens (live: `link_green`, broken: `link_red` plus a broken-link glyph and dashed stroke) that cannot be mistaken for the focus ring or the selection cue. Under V1.3, a `2 pt` accent outline means keyboard focus and nothing else. *Check: review.* **Deviation:** §13 D1.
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

Five opaque tiers, from lowest to highest elevation:

| Elevation | Tier | Token(s) | Used for |
|---|---|---|---|
| 0 | Recessed | `surface_recessed` | Segmented-control tracks, search and filter wells, inset sections, the figure `canvas_mat` |
| 1 | Chrome | `surface_chrome` (`app_bar`, `panel_bg`) | Top bars, leading and trailing docks, the status footer |
| 2 | Content | `surface_content` (`surface_bg`) | Data grid, result tables, notes, figure paper (`paper_white`) |
| 3 | Floating | `surface_content` + `border` + soft shadow | Menus, popovers, tooltips |
| 4 | Modal | Dialog on a `scrim` backdrop + soft shadow | Dialogs |

- **V3.1 Use the tiers, not borders.** Groups MUST be separated by tier and spacing. Bordered frames MUST NOT be nested inside bordered panels. Resting `1 pt` borders belong only on editable inputs (V6.3). *Check: review (§12).*
- **V3.2 Higher is lighter in Dark mode.** In `Dark`, each tier MUST be lighter in OKLab lightness than the tier below it. *Check: review (specimen screenshots).*
- **V3.3 Shadows only float.** Shadows MUST appear only on tiers 3–4, never on inline panel content. *Check: review.*
- **V3.4 Figure paper stays white.** `paper_white` is white in every theme, so a figure on screen looks like the exported file. *Check: test `all_theme_presets_meet_wcag_aa_and_keep_paper_white`.*
- **V3.5 Light-mode surface separation.** In `Light`, content planes MUST lift visibly off chrome and borderless secondary buttons (`button_bg`) MUST read cleanly against both chrome and content: `surface_bg > panel_bg > app_bar > surface_recessed = button_bg` in OKLab lightness, with minimum steps `ΔL >= 0.045` between `surface_bg` and `panel_bg` (`0.051`), between `panel_bg` and `surface_recessed` (`0.051`), and between `panel_bg` and `button_bg` (`0.051`; `0.102` against `surface_bg`). *Check: test `derived_palette_keeps_chrome_neutral_and_accent_distinct_from_okabe_ito_series` (`theme.rs`).*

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
- **V4.3 Groups are set apart by space first.** Spacing between groups MUST be at least twice the spacing within a group. Add a `1 pt` divider only when space alone cannot separate them. *Check: review.*
- **V4.4 Shared header datum.** The Project Navigator, centre split-pane headers, and Trailing Studio MUST share one `32 pt` header height (`panel_header_h`) with a single `1 pt` divider beneath. *Check: test `panel_header_baseline_parity` (`driver.rs`).*
- **V4.5 Splitters.** Pane splitters reserve `4 pt` of layout width (`splitter_visual_w`), paint a centred `1 pt` divider, and accept the pointer across an `8 pt` hit zone (`splitter_hit_slop_w`). *Check: review.*
- **V4.6 Target sizes.** Standalone interactive controls MUST be at least `24 × 24 pt` (WCAG 2.2 SC 2.5.8, applied by analogy with `1 pt = 1 CSS px`); toolbar controls at least `28 pt` (`min_toolbar_target_pt`). Allowed exceptions and their justifications (splitters, canvas grips, grid cells) are listed in [GUI layout spec §9.4](implementation/gui-layout-spec.md#94-mandatory-layout-verification-gates). *Check: gate `wcag_258_target_size` in `verify_egui_frame_parity`.*
- **V4.7 Dense without shrinking.** Make room by removing duplicate chrome, never by shrinking targets below V4.6. *Check: review.*

---

## 5. Typography

System UI fonts only; no font binaries are bundled ([`development.md#fonts`](development.md#fonts)).

| Role | Token | Size and weight | Use |
|---|---|---|---|
| Small | `type.small` | `11.5 pt` regular | Status readouts, badges, hints, shortcut pills |
| Body | `type.body` | `13 pt` regular | Control labels, menus, body text |
| Section | `type.section` | `13 pt` bold, `text_strong` | Group headings in panels and dialogs |
| Numeral | `type.numeral` | `13 pt`, uniform digit width | Data-grid and result-table numbers |
| Title | `type.title` | `15 pt` regular, `text_strong` | Panel and dialog titles |
| Display | `type.display` | `18 pt` regular | Welcome and empty-state headlines only |

- **V5.1 Four sizes.** UI text MUST use only `11.5`, `13`, `15`, and `18 pt`. The single exception: if the system has no bold face, `type.section` falls back to `14 pt` regular so headings still differ from body text. *Check: review; sizes come from `LayoutMetrics`.*
- **V5.2 Nothing below `11.5 pt`.** *Check: review.*
- **V5.3 At most three sizes per panel.** Section headings differ from body by weight, not size. *Check: review (§12).*
- **V5.4 One job per cue.** Size marks titles; weight marks section headings and the active item in a list; `text_muted` marks secondary text. Whole paragraphs MUST NOT be bold. *Check: review.*
- **V5.5 Aligned numerals.** Numeric columns MUST be right-aligned with digits of equal width. egui does not apply the OpenType `tnum` feature, so at start-up the app measures the advance widths of `0`–`9` in the primary sans face. If they are equal, numerals use that face; otherwise aligned columns use a uniform-digit system sans or a cap-height-matched system monospace. *Check: review (implemented by `fonts::aligned_numeral_font_id`).*
- **V5.6 Wording and capitalisation** follow [`interface-design.md` §6](interface-design.md#6-micro-copy-and-labels).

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
- **V6.4 `2 pt` is reserved.** A `2 pt` stroke MUST be used only for the cues in the table above. *Check: review.* **Deviation:** §13 D1.

---

## 7. Standard controls and states

Each interactive role has one recognisable look (Gestalt *similarity*). Use the `ui_kit` and `widgets` builders; never hand-draw a control a builder already covers.

| Role | Look | Rules |
|---|---|---|
| **Primary button** | Accent fill, `on_accent` text, `radius_md` | At most one per surface ([`interface-design.md` I4.1](interface-design.md#4-commands-and-action-hierarchy)). |
| **Ghost button** | No fill or border at rest; `hover_bg` on hover | Default for toolbar, pane-header, and footer actions. |
| **Secondary button** | `button_bg` fill; `1 pt` border in `HighContrast` | Dialog actions that need visible bounds (**Cancel**, **Apply**). |
| **Segmented control** | Shared `surface_recessed` track; equal-width segments; active segment raised on `surface_content` | Pick one of ≤ 4 short text options (V7.4). Never mixes icons with text, or actions with state. |
| **Underline tabs** | Full-word labels; `2 pt` accent underline on the active tab | Inspector sections and multi-tab results. Never abbreviated (`Leg`, `Annot`). |
| **List row** | No fill at rest; `hover_bg` on hover; selected: `active_bg` plus a leading accent bar | Navigator, Family pane, menus, and pickers (`widgets::paint_hover_row`). |
| **Swatch or card picker** | `button_bg` fill; selected: `active_bg` plus a `1 pt` accent outline (`widgets::control_stroke`) | Pick one visual item (palette, grid layout, graph type) (V7.4). |
| **Toggle button** | `button_bg` or ghost fill; selected: `active_bg` plus a `1 pt` accent outline (`widgets::control_stroke`) | On/off in toolbar or footer (V7.4). |
| **Switch** | Pill track (V6.1) on the trailing edge of its row; accent track and thumb at the trailing end when on; neutral track with a visible boundary and thumb at the leading end when off | On/off in live-apply panel bodies (Inspector) where changes take effect immediately with no Cancel/OK rollback (V7.4). Never in top toolbars. Replaces toggle buttons such as "Show X: On". |
| **Checkbox** | Vector box on the leading side of a sentence-case label | On/off in OK/Apply or Cancel-revert dialogs (including Preferences), picking several items from a list (filters, columns, groups, comparisons), and table or tree rows (V7.4). |
| **Radio / Dropdown** | Leading radio vector control, or dropdown (`input_border`, V6.3) | Pick one of > 4 options or long labels (watch German) (V7.4). |
| **Slider** | Track with labelled tick marks at suggested stops; current value shown beside it | Bounded values on a continuous scale where in-between values make sense (opacity, size, zoom, target power) (V7.4). Arrow keys step; clicking a tick jumps to it. |
| **Settings row** | Sentence-case title, optional one-line `text_secondary` description under it, control on the trailing edge; rows grouped on a `radius_lg` (`8 pt`) card with `divider` lines between rows | Preferences and dialog option sections; compact form (no description, tighter spacing) in the Inspector (V7.5). |
| **Text, search, numeric input** | `surface_content` fill, `1 pt` `input_border`, `2 pt` focus ring when focused | The only resting-bordered family (V6.3). |
| **Data grid** | One `surface_content` plane, `1 pt` divider lines, neutral `header_bg` headers, subtle alternating rows | No per-cell rounded boxes; one renderer in single and split panes. |
| **Link** | `ui_kit::link_button` (V2.4) | Navigation only. |

- **V7.1 Use the builder.** Each role above MUST be drawn by its `ui_kit` / `widgets` builder. Popups MUST be built with `ui_kit::action_menu_popup` or have a bounded width. *Check: gate `cargo xtask design-tokens` (unconstrained-popup check); review.*
- **V7.2 Distinct states.** Every interactive control MUST show distinct rest, hover, pressed, focused, selected, and disabled states using `hover_bg`, `active_bg`, `selection_unemphasized_bg`, `focus_ring`, and `text_disabled`; the selected, focused, and error cues meet V2.9. Pressed MUST NOT reuse the `2 pt` focus ring (V6.4). *Check: test in V2.9; review.*
- **V7.3 Visible focus.** Keyboard focus MUST be shown by the `2 pt` focus ring on the focused control or grid cell. The ring MUST NOT be hidden by other content (SC 2.4.7, SC 2.4.11). *Check: review.*
- **V7.4 Choose the control by what it sets.** Pick the control from the table below:

  | What it sets | Control |
  |---|---|
  | Pick one of ≤ 4 short text options | Segmented control (raised neutral segment) |
  | Pick one of > 4 or long labels (watch German) | Dropdown or radio |
  | Pick one visual item (palette, grid layout, graph type) | Swatch or card picker (`active_bg` + `1 pt` accent outline) |
  | On/off in live-apply panel body (Inspector) | Switch |
  | On/off in OK/Apply or Cancel-revert dialog (including Preferences) | Checkbox |
  | On/off in toolbar/footer | Toggle button (`active_bg` + `1 pt` accent outline) |
  | Pick several (filters, columns) | Checkbox list, or filter chips that toggle on/off |

  Additional rules:
  - A switch MUST be used only where the change takes effect immediately with no Cancel/OK rollback (the Inspector). The thumb position MUST show the state as well as the track colour (V2.5), and the off track MUST meet V2.9 against its surface.
  - A checkbox MUST be used for on/off settings anywhere **Cancel** or **OK**/**Apply** can revert or commit the change (including Preferences, which has Cancel/OK rollback), as well as for picking several items from a list and in table or tree rows.
  - A bounded value on a continuous scale with suggested stops (for example 25 / 50 / 75 %) SHOULD use a slider with labelled ticks and a visible value, not a row of preset buttons. Where any value can be entered, a numeric field sits beside the slider. A slider MUST be operable by arrow keys and by clicking a tick (SC 2.5.7).
  - A fixed set of conventional choices where in-between values make no sense (confidence level 90 / 95 / 99 %, α, Linear / Log10 / Log2) stays a segmented control (≤ 4 short labels) or dropdown/radio (> 4 or long labels).
  - Statistical parameters a user types exactly (α as a free value, axis limits, starting values for fits) MUST NOT be slider-only.

  *Check: review.* **Deviation:** §13 D4.
- **V7.5 Settings rows.** Preferences and dialog option sections SHOULD lay out options as settings rows: meaning on the leading side, state on the trailing edge, grouped under a short section heading on a `radius_lg` (`8 pt`) card. A description line explains what the option does in plain words, which replaces tooltip-only explanations there. The Inspector uses the compact row (no description; the explanation goes in the tooltip) so its height stays close to today's. Buttons keep `radius_md` (`6 pt`); pill-shaped buttons are not used. *Check: review.* **Deviation:** §13 D4.

---

## 8. Iconography and glyphs

- **V8.1 Sizes.** Icons are `16 pt` in toolbars, `14 pt` beside text, and `12 pt` in badges. Line icons use a `1.5 pt` stroke. *Check: review.*
- **V8.2 Own vector set.** Icons MUST come from CurveBook's own vector icon set (tracked in [`ASSETS.md`](../ASSETS.md)) and use the `icon` token. Sheet-kind icons are frameless (never a checkmark or slash inside a box). *Check: gate `cargo xtask assets`; review.*
- **V8.3 Disclosure triangles** point in the reading direction when collapsed (→ in left-to-right layouts, ← in right-to-left) and down when expanded. They are vector glyphs, never Unicode bullets. *Check: review.*
- **V8.4 Icon-only buttons** MUST have a tooltip and an accessible name ([`interface-design.md` I9.2](interface-design.md#9-non-visual-accessibility)). *Check: review.*
- **V8.5 Reserved glyphs.** Each glyph has one meaning (V1.3):
  - `•` means unsaved changes (dirty document) and nothing else.
  - `⋯` opens an overflow menu.
  - `…` ends truncated text, progress text, or the label of a command that needs more input ([`interface-design.md` I6.3](interface-design.md#6-micro-copy-and-labels)).

  *Check: gate `check_button_no_trailing_ellipsis` in `verify_egui_frame_parity`; review.* **Deviation:** §13 D3.

---

## 9. Motion

- **V9.1 Short and functional.** Hover, expand, and collapse transitions MUST take no longer than `150 ms` (`max_motion_sec`). *Check: `Tokens::apply_to_ctx` caps egui's `animation_time` at this value; review.*
- **V9.2 Respect reduced motion.** When the operating system's reduce-motion setting is on, every transition MUST be immediate. *Check: review.* **Deviation:** §13 D2.
- **V9.3 Data never animates.** Grid edits, recomputed results, and redrawn charts MUST appear immediately, without animation. *Check: review.*

---

## 10. Figures and data colour

Figures (`crates/chart`, `crates/palette`) are styled separately from the UI theme: a figure looks the same whichever theme the app is in (V3.4).

- **V10.1 Colour-vision-safe defaults.** The default categorical palette is Okabe–Ito (Okabe & Ito, 2008). Tol's Bright, Muted, High-Contrast, and Vibrant schemes are alternatives (Tol, 2021). Continuous data use Viridis, Plasma (Smith & van der Walt, 2015), or Cividis (Nuñez, Anderton & Renslow, 2018), with a diverging map for signed data. Rainbow and jet maps MUST NOT be offered as defaults (Crameri, Shephard & Heron, 2020). *Check: tests in `crates/palette`.*
- **V10.2 Position over area.** Default graph types SHOULD encode the main comparison as position on a common scale (scatter, line, dot or strip plots, aligned small multiples), not as length without a common baseline, angle, area, or colour saturation (Cleveland & McGill, 1984). *Check: review.*
- **V10.3 Ink for data.** Default figures MUST NOT add decorative backgrounds, 3-D effects, or heavy grids; points, error bars, fitted curves, and significance brackets carry the ink (Tufte, 1983). *Check: review.*
- **V10.4 True minus.** Negative numbers in figure text (ticks, labels, annotations) use the minus sign `−` (U+2212). Editable cells and copied text keep the ASCII hyphen-minus so values paste back as numbers. *Check: review.*

---

## 11. Verification gates

| Check | What it verifies | Rules |
|---|---|---|
| `cargo xtask design-tokens` | Raw colour and size literals stay under tracked ceilings outside token files; no accent text outside `ui_kit::link_button`; no unconstrained `egui::Area` popups. Exemption markers: `design-token-exempt:`, `blue-text-exempt:`, `popup-size-exempt:`. | V2.1, V2.4, V4.1, V7.1 |
| Contrast unit tests (`tokens.rs`, `theme.rs`) | Text and non-text contrast and Light-mode surface separation for every theme | V2.8–V2.10, V3.4–V3.5 |
| `verify_egui_frame_parity` ([`driver.rs`](../crates/ui-egui/src/egui_shell/driver.rs)) over [`zz_overlap_probe.rs`](../crates/ui-egui/tests/ui_shell_suite/zz_overlap_probe.rs) and the shell suites | Target sizes (`wcag_258_target_size`), no overlapping controls, scrollbars clear of controls, the single primary action, `RegionBudgets`, no trailing "…" on buttons, header and split-view parity (`panel_header_baseline_parity`, `split_targeting_parity`, `split_unified_datagrid_parity`), across the window sizes and scales in [GUI layout spec §9.4](implementation/gui-layout-spec.md#94-mandatory-layout-verification-gates) | V4.4, V4.6, V8.5; [`interface-design.md`](interface-design.md) I4.1 |
| `cargo xtask screenshots` / `--check` | Regenerates the widget specimen (`docs/images/specimen-{light,dark,high-contrast}.png`) and checks the PNG files are intact. **It does not test contrast**; the images are for review. | §12 |

---

## 12. Visual review checklist

Before a GUI change counts as done, look at the specimen and the changed surfaces at `1280 × 800`, `1440 × 600`, and `640 × 420 pt` (and at `ui_scale > 1.0` if text density changed), in `Light`, `Dark`, and `HighContrast`:

- [ ] Hierarchy comes from surface tiers and space, not nested boxes; resting borders appear only on inputs (V3.1, V6.3).
- [ ] Gaps come from the scale, and gaps between groups are at least twice those within groups (V4.1, V4.3).
- [ ] No UI text is below `11.5 pt`, and no panel uses more than three sizes (V5.2, V5.3).
- [ ] Each surface has at most one accent-filled primary button; accent text appears only on links (V2.3, V2.4).
- [ ] No state relies on colour alone, and nothing else looks like the focus ring (V2.5, V2.6).
- [ ] Disabled controls look different from enabled ones in every theme (V7.2).
- [ ] Icons are crisp, the right size, and frameless; icon-only buttons have tooltips (V8.1–V8.4).
- [ ] Truncated text ends in "…" and shows the full text in a tooltip and its accessible name.

The checklist covers appearance only. Passing it is not evidence that a person can complete a workflow ([pitfall #6](pitfalls.md#6-treating-semantic-agent-harness-tests-as-proof-of-human-gui-parity)).

---

## 13. Known deviations

Binding rules the app does not yet meet. Close an entry by fixing the app (or changing the rule) and deleting the row in the same pull request.

*None — all previously tracked deviations (`D1`–`D4`) were closed on `feature/desktop-visual-overhaul` (`R10.60`, `R10.61`, `R10.62b`).*

---

## References

- **Cleveland, W. S. & McGill, R. (1984).** Graphical perception: Theory, experimentation, and application to the development of graphical methods. *Journal of the American Statistical Association* **79**(387), 531–554. <https://doi.org/10.1080/01621459.1984.10478080>
- **Crameri, F., Shephard, G. E. & Heron, P. J. (2020).** The misuse of colour in science communication. *Nature Communications* **11**, 5444. <https://doi.org/10.1038/s41467-020-19160-7>
- **Nuñez, J. R., Anderton, C. R. & Renslow, R. S. (2018).** Optimizing colormaps with consideration for color vision deficiency to enable accurate interpretation of scientific data. *PLOS ONE* **13**(7), e0199239. <https://doi.org/10.1371/journal.pone.0199239>
- **Okabe, M. & Ito, K. (2008).** *Color Universal Design (CUD): How to make figures and presentations that are friendly to colorblind people.* Jikei Medical School.
- **Ottosson, B. (2020).** *A perceptual color space for image processing* (OKLab and OKLCH). <https://bottosson.github.io/posts/oklab/>
- **Palmer, S. E. (1992).** Common region: A new principle of perceptual grouping. *Cognitive Psychology* **24**(3), 436–447. <https://doi.org/10.1016/0010-0285(92)90014-S>
- **Smith, N. J. & van der Walt, S. (2015).** *A Better Default Colormap for Matplotlib.* SciPy 2015 (Viridis and Plasma; CC0). <https://bids.github.io/colormap/>
- **Tol, P. (2021).** *Colour Schemes*, SRON Technical Note SRON/EPS/TN/09-002, Issue 3.2.
- **Tufte, E. R. (1983).** *The Visual Display of Quantitative Information.* Graphics Press.
- **W3C (2023).** *Web Content Accessibility Guidelines (WCAG) 2.2*, W3C Recommendation — SC 1.4.3, 1.4.6, 1.4.11, 2.4.7, 2.4.11, 2.5.7, 2.5.8; applied to desktop software per *Guidance on Applying WCAG 2.2 to Non-Web Information and Communications Technologies (WCAG2ICT)*. <https://www.w3.org/TR/WCAG22/> · <https://www.w3.org/TR/wcag2ict-22/>
- **Wertheimer, M. (1923).** Untersuchungen zur Lehre von der Gestalt II. *Psychologische Forschung* **4**, 301–350. <https://doi.org/10.1007/BF00410640>
