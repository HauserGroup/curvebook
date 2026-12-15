# Current Design Issues Spotted During Philosophy Pass *(working log)*

> [!CAUTION]
> **DRAFT — DO NOT REFERENCE AS POLICY.**
> This is an informal working log of concrete UI issues spotted in CurveBook while drafting the Design Philosophy. **Agents and contributors MUST NOT treat this file as a binding spec or implement changes directly from it** without converting an item into a scoped issue or roadmap task.

Purpose: capture real, observed interface defects as we encounter them so they stay out of `docs/design-philosophy.md` (which stays architectural) and can later be triaged into `docs/design-language.md`, `docs/interface-design.md`, `docs/ROADMAP.md`, or GitHub issues.

**Tracking (2026-12-15):** every item below is now an open `R10.65` finding in `docs/gui-polish-inbox.md` (PR #463), under *Design Philosophy pass findings*, with the same `#` numbers. Fix and tick items there; this log only keeps the mapping to draft `DP` principles.

---

## 1. Graph Inspector (`Data` tab)

*Observed 2026-12-13.*

| # | Observed issue | Relevant draft `DP` | Direction for eventual fix |
|---|---|---|---|
| 1.1 | **Ragged multi-row wrapping pill clouds for multi-option pickers:** `All Color Palettes` renders 8 variable-width text pills across 4 ragged rows (truncating `Okabe-Ito (Colorbl...` and `Paul Tol High-Contr...`), and `CVD Swatch Preview` wraps onto a second row that clips `Grayscale` in half at the bottom. | `DP3` (alignment stops, size economy, no wrapping pill clouds) | Replace multi-option/long-label pickers with an aligned dropdown/combo box (with inline swatch preview) or an inline row/segmented control only when options are short and ≤ 3 (matching the proposed `I5.7`; see #6.1). |
| 1.2 | **No consistent alignment grid or label convention:** Mixes bold vs. regular labels, colons vs. no colons (`Opacity:` vs. `Bar Border`), stacked vs. 2-column rows, and a 2-column split that truncates `Horizontal Nudg...` to fit an oversized numeric box. | `DP3` (alignment stops, regular spacing), `DP1` | Enforce one label convention per inspector surface and a clean vertical alignment axis with zero label truncation. |
| 1.3 | **Flat, unbounded `Advanced` dump:** Expanding `Advanced` reveals 8 unrelated controls in one undifferentiated column with no divider, indentation, or section headers, so its scope is unreadable. | `DP3` (explicitly bounded groups, margin > inner gap) | Break controls into small, titled sections with clear visual separation and explicit boundaries for disclosures. |
| 1.4 | **Inverted task hierarchy:** `Orientation` sits alone at the top while primary graph choices (`Series Display`, `All Color Palettes`) are buried inside `Advanced`. | `DP2` (place by frequency), `DP3` | Promote primary graph-shaping controls (`Series Display`, palette) to top-level sections and reserve `Advanced` for genuinely rare parameters (e.g., nudge, fine stroke overrides). |
| 1.5 | **Broken slider geometry:** On the `Opacity` slider, the tick marks, percentage labels (`25% 50% 75% 100%`), and thumb position (`82%` sitting nearly above `100%`) do not align. | `DP3` (control geometry & craftsmanship) | Align ticks, scale labels, and thumb position to the same coordinate scale (or drop misleading ticks if the readout already gives exact percentage). |
| 1.6 | **Accidental partial symmetry & heavy chrome colour:** Mixes 50/50 split buttons (`Orientation`, `Series Display`, `Left Y / Right Y2`) with off-axis 2-column rows and ragged pill clouds, plus bright colour swatches/pills competing with the graph. | `DP3` (no broken symmetry, dominant-colour restraint) | Commit to a consistent left-aligned inspector grid and keep swatch previews compact and restrained inside chrome. |

---

## 2. Project Navigator (left sidebar)

*Observed 2026-12-13.*

| # | Observed issue | Relevant draft `DP` | Direction for eventual fix |
|---|---|---|---|
| 2.1 | **`Family` masquerades as a 6th sheet category:** `Family` uses the exact same grey pill header, disclosure chevron, icon, and count badge (`4`) as the 5 real sheet types (`Data Tables`, `Info`, `Results`, `Graphs`, `Layouts`, which sum to `All sheets (8)`), even though it is a contextual dependency view rather than a sheet category. | `DP1`, `DP3` (clear semantic & visual grouping) | Visually separate `Family` from the 5 sheet-type sections (e.g., distinct docked bottom sub-pane or clearly differentiated secondary section) so it never reads as a 6th folder. |
| 2.2 | **Duplicate selection across `Layouts` and `Family`:** Selecting `Figure 1 — Dose-Response & Efficacy` highlights it as selected in two places simultaneously. | `DP4`, `DP3` | Maintain unambiguous single-selection focus (or use a quiet "current focus" indicator inside `Family` rather than full primary selection highlight). |
| 2.3 | **Misleading tree lines in `Family`:** `L`-connectors draw a single linear staircase (`Summary` → `ANOVA` → `Graph` → `Figure 1`) even though `Figure 1` says `2 sources` and the graph says `3 sources`, contradicting the actual multi-source DAG. | `DP4` (visibility of dependencies) | Represent multi-source relationships honestly (e.g., flat grouped list of upstream/downstream links or explicit parent/child cues) instead of a fake single-parent tree. |
| 2.4 | **Heavy grey pill headers dominate the sidebar:** All 6 section headers sit inside full-width filled grey pills with white count pills inside them, creating heavy zebra-striping and box-inside-box contour congestion louder than the sheet names themselves. | `DP3` (work carries the weight, contour congestion) | Use lightweight typographic section headers (subtle text/divider + quiet count) so sheet names carry primary visual weight. |
| 2.5 | **Redundant category icons & 5 dominant chrome colours:** Every sheet-type header shows a saturated coloured icon (blue, teal, purple, orange, brown-orange), and every child row repeats that exact same icon underneath. | `DP3` (clutter, dominant chrome colours) | Omit redundant repeated category icons on child rows inside single-type sections (keep type icons where types are mixed, such as `Family` or flat search results) and tone down chrome colour saturation. |
| 2.6 | **Every metadata subtitle is truncated at the useful word:** All four 2-line subtitles under `Results` and `Graphs` truncate with `...` (`...Nonlinear ...`, `...One-Way ...`, `...XY + Nonlinear ...`, `...Bar + One-Way ...`), and `Figure 1 — Dose-Response ...` truncates in `Family` due to indentation + `2 sources`. | `DP3` (no crowding/truncation) | Keep navigator rows compact and single-line by default (moving verbose provenance to tooltip/inspector), or format secondary text concisely so it does not systematically truncate. |
| 2.7 | **Inconsistent `+` affordances and top-bar chrome:** `Info`, `Graphs`, and `Layouts` have `+` buttons while `Data Tables` and `Results` leave empty gaps to the right of their count pills; top-right folder icon is borderless while `<<` has a heavy box; 3 stacked header rows (`Project Navigator`, `Search sheets`, `All sheets (8)` + unlabelled 4-square icon) consume vertical space before the first sheet. | `DP1`, `DP3` (alignment & regular rhythm) | Make header action buttons consistent (either uniform `+` affordance where creation makes sense, or align counts flush right) and tighten top-bar button chrome. |
| 2.8 | **Low-contrast selected icon (accessibility):** On the selected `Figure 1` rows, the 4-square layout icon turns white on pale ice-blue, making it nearly invisible. | `DP3`, `DP7` (figure–ground contrast) | Keep selected-row icon foreground at full accessible contrast against the selection tint. |

---

## 3. Chrome Colour & Token Hue Budget (`theme.rs` / `design-language.md` §2)

*Observed 2026-12-14 while auditing `ThemeSeeds::CANONICAL` against Christ (1975) and Carter (1982).*

| # | Observed issue | Relevant draft `DP` | Direction for eventual fix |
|---|---|---|---|
| 3.1 | **Tight hue separation between `error` and `warning`:** In `ThemeSeeds::CANONICAL`, `error` (`h = 27.8°`) and `warning` (`h = 45.0°`) sit only `17.2°` apart in OKLCH hue, risking near-neighbour interference during visual search (Carter 1982). | `DP3` (sparse, perceptually separated chrome colour) | Widen the hue/lightness separation between `error` and `warning` (e.g., cooler red vs. warmer amber/ochre) while keeping both paired with distinct icons/labels (`V2.5`). |
| 3.2 | **`role_cat` reuses the exact `warning` hue (`45.0°`):** Categorical variable-role badges (`CAT`) share the identical `45.0°` orange hue as `warning`, straining `V1.3` (*One cue, one meaning*) whenever a `CAT` badge sits near an assumption/clipping warning. | `DP3`, `DP1` (`V1.3`) | Move `role_cat` onto a neutral or clearly non-warning role cue so orange/amber stays reserved for warnings. |

---

## 4. Top Toolbar & Iconography (`design-language.md` §7–§8)

*Observed 2026-12-13/14 while auditing the top header screenshot and `design-language.md` §8 against `DP3` (spec/implementation cleanup, not new philosophy).*

| # | Observed issue | Relevant draft `DP` | Direction for eventual fix |
|---|---|---|---|
| 4.1 | **Unlabelled abstract/domain-specific toolbar icons:** Only 3 anchor buttons (`Save`, `Paste`, `Analyze`) carry visible text labels under `V7.7`/`V8.6`, leaving ~30+ toolbar buttons icon-only — including opaque/domain-specific symbols (snowflake, scales, checkered seal, chain link). | `DP3` (icon+label pairing, concreteness; Wiedenbeck 1999; McDougall et al. 2000) | Reserve icon-only buttons for universal, high-frequency controls (Undo, Redo, Cut, Copy, Bold, Italic, Print, Trash) and pair abstract or domain-specific actions with short text labels (accounting for 2×–3× short-label localization expansion, Decision 1). |
| 4.2 | **Mixed icon libraries & filled/outline styles:** `V8.2` splits **Material Symbols Rounded (filled)** for the toolbar and **Phosphor (regular/fill)** for the rest of the app, and the top toolbar itself mixes filled silhouettes (`Save`, `Folder`, `Trash`, `House`) with thin outlines (`Undo`, `Scissors`, `Text`, `Export`). | `DP1`, `DP3` (style consistency & distinctiveness; McDougall et al. 2000) | Unify on a single icon family and consistent weight/style across the toolbar and workspace chrome. |
| 4.3 | **Repeated category icons in the Navigator:** `V8.6` requires every Navigator row to show its sheet-kind icon even when grouped under a section header that already displays the exact same coloured icon (see also #2.5). | `DP3` (visual clutter) | Drop redundant repeated category icons on child rows inside single-type Navigator sections, keeping type icons only in mixed-type views (`Family`, flat search results). |

---

## 5. Scrollbars (`design-language.md` `V4.9`)

*Observed 2026-12-15 while reviewing `V4.9` and the Graph Inspector screenshot (spec/implementation cleanup, not new philosophy).*

| # | Observed issue | Relevant draft `DP` | Direction for eventual fix |
|---|---|---|---|
| 5.1 | **Hidden overflow on macOS overlay scrollbars:** Auto-hiding overlay scrollbars remove the visual cue that a dense Inspector or Results sheet has more controls/rows below the fold (e.g., `Grayscale` clipped in half at the bottom of the Graph Inspector with no visible scrollbar). | `DP4` (visibility), `DP1` | Keep OS overlay convention, but ensure scrollable panes show a clear subtle overflow cue (or brief reveal on open/resize) when content extends past the viewport. |
| 5.2 | **Narrow `5–6 pt` mouse grab target on long tables:** A `5–6 pt` thumb works for trackpads but is a small Fitts's-Law grab target for mouse users scrubbing long Data Tables or Results sheets. | `DP4` (direct manipulation feel), `V4.6` | Keep the `5–6 pt` resting look, but widen the pointer hit slop and/or expand the thumb slightly (e.g., `8–10 pt`) on hover. |

---

## 6. Controls & Forms (`design-language.md` §7 / `interface-design.md` §5)

*Observed 2026-12-15 while reviewing `V7.4` against the proposed `I5.7` and the Graph Inspector screenshot (spec/implementation cleanup, not new philosophy).*

| # | Observed issue | Relevant draft `DP` | Direction for eventual fix |
|---|---|---|---|
| 6.1 | **Spec threshold mismatch between `V7.4` and the proposed `I5.7`:** `design-language.md` `V7.4` caps segmented controls at `≤ 4` short options, while the proposed `I5.7` (proposed for `interface-design.md` §5 by dialog-hygiene work not yet on `main`) caps inline radio/checkbox rows at `≤ 3` short options. | `DP1`, `DP3` | Reconcile `V7.4` and `I5.7` into one clear rule (distinguishing segmented controls vs. inline radio rows if needed, or unifying on one cap) once dialog hygiene lands. |
| 6.2 | **Implementation drift against `V7.4`:** Even where `V7.4` already specifies the right control (e.g., dropdown for `> 4` options, aligned slider + numeric readout, no wrapping pill clouds), shipped inspectors still diverge (such as Graph Inspector's 8-option wrapping palette pills and misaligned `Opacity` slider — see #1.1, #1.5). | `DP3` | Audit shipped inspectors and dialogs against `V7.4` (and `I5.6`–`I5.10` once they land) and bring drifting controls into compliance. |
