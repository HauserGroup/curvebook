# UI Feel: Five Avenues (Scoping)

Branch: `feature/R10.65-ui-feel-press-motion` (from `main` @ `ce2e47cc`). Umbrella: [`R10.65`](ROADMAP.md) GUI polish. Status: **A1, A3 (scroll cap and `D19` only) and A4 implemented on this branch; A2 and A5 not started.** See *Implementation notes* at the end.

"Feel" here means what the desktop app does in the first ~100 ms after a hover, press, scroll or drag: how fast pixels respond, whether each state is visibly different, how things move, and how forgiving direct manipulation is. [`design-language.md`](design-language.md) already pins down most of the *look* (elevation V3.3, ghost buttons V3.6, distinct states V7.2, motion cap V9). The gaps below are about *behaviour over time*, which static screenshots cannot show.

Each avenue lists the evidence found in the code, a proposal, where it lands, how to check it without user testing, and a rough size.

---

## A1. Press feedback: a real state ladder

**Evidence.** `role_colors` in [`ui_kit/buttons.rs`](../crates/ui-egui/src/egui_shell/ui_kit/buttons.rs) is the single source for button fills, and it collapses states that V7.2 says must be distinct:

| Role | Hover | Pressed | Problem |
|---|---|---|---|
| `Primary` | `accent_hover` | `accent_hover` | Pressing the main action looks identical to hovering it. |
| `DestructiveSecondary` | `error_bg` | `error_bg` | Same. |
| `Ghost` / `Toggle` / `Picker` | `hover_bg` | `active_bg` | Pressed reuses the *selected* fill, so "I'm pushing this" and "this is chosen" read the same. Worse, in `Light` `active_bg` (OKLab L 0.915) is *lighter* than `hover_bg` (L 0.842), so pressing jumps back toward rest. |
| `Secondary` | `hover_bg` | `active_bg` | Same backwards jump in `Light`. |

Several controls also compute `pressed` themselves instead of going through `role_colors` (checkbox and radio rows in [`widgets.rs`](../crates/ui-egui/src/egui_shell/widgets.rs), gallery tiles, tabs, dock rows, page-layout controls; find them with `grep -rn is_pointer_button_down_on crates/ui-egui/src`), so a fix in one place doesn't reach them.

**Proposal.** Define a monotonic ladder per surface: *rest → hover → pressed*, each step a fixed OKLab ΔL darker (lighter in `Dark`), with *selected* as its own track that also darkens on hover and press. Add a `pressed_bg` token (and `accent_pressed`, `error_pressed`) instead of borrowing `active_bg`. Optional: a 1 px downward content nudge (or 0.98 scale) on press for the two-row toolbar anchors only, where the target is big enough to read it.

**Where.** `tokens.rs` (new tokens + derivation), `role_colors`, and the hand-rolled painters routed through it.

**Check.** Unit test on `role_colors`: for every role × theme, rest/hover/pressed/selected fills are pairwise distinct and ΔL is ordered. Extend the V2.9 contrast test to the new tokens. Specimen screenshot gains a pressed row (A5).

**Size.** S–M. Low risk; touches one function plus call sites.

---

## A2. Responsiveness: measure the real app, tighten the budget

**Evidence.** Existing budgets are measured only in the headless CPU harness: `EguiHumanPathDriver` records `max_input_to_paint_ms` ([`driver/mod.rs`](../crates/ui-egui/src/egui_shell/driver/mod.rs)), and `WorkflowRun::finish()` enforces `< 50 ms`; the `R10.22` perf suite holds `<= 16.67 ms` steady-state on a 1M-cell grid ([`gui-layout-spec.md`](implementation/gui-layout-spec.md)). Nothing measures the native `wgpu` app, and nothing measures **jitter**: an app that averages 8 ms but drops one 60 ms frame every few seconds feels worse than one that steadily takes 14 ms. Also, 50 ms is three frames; hover and press feedback should appear on the very next frame.

**Proposal.**
1. A local-only frame-time recorder in `apps/curvebook` behind a dev flag/env var: rolling p50/p95/p99, count of frames over 16.7 / 33 ms, and the top repaint causes (egui already tracks repaint causes). Shown as an overlay or written to a local log on exit. **No network, no default-on file** (zero-telemetry rule).
2. A scripted session on the realistic `.pzfx` sample (scroll grid, open Analyze, switch sheets, drag a layout panel) that reports those numbers, run by hand on macOS/Windows/Linux.
3. A spec line: *pointer feedback (hover, press) paints on the next frame; p99 frame time under X ms during the scripted session.*

**Where.** `apps/curvebook/src/gui_window/`, a short addition to [`interface-design.md`](interface-design.md) next to the response-time limits.

**Check.** The recorder itself is the check; hitches it finds become ordinary perf bugs (pitfall #20 territory).

**Size.** M. Watch-outs: keep it strictly local and opt-in; don't add an `xtask` subcommand (AGENTS §3, rule 8).

---

## A3. Motion and easing: tokens, and fix what already breaks the spec

**Evidence.**
- CurveBook paints **no animations of its own**: there are no `animate_bool*` / `animate_value*` calls in `crates/ui-egui/src`. Hover fills snap on and off in zero time.
- egui's built-ins that do animate (collapsing headers, scrollbar fade) use `animate_bool`, which in egui 0.37 is **linear** easing.
- **Programmatic scroll animation breaks V9.1 and V9.2.** egui's default `ScrollAnimation` runs 0.1–0.3 s; `Tokens::configure_style` capped `animation_time` but never touched `style.scroll_animation`, so scroll-to-cell, scroll-to-selection and find jumps could animate for twice the 150 ms cap and kept animating under OS reduce-motion. (Mouse-wheel smoothing is separate and hard-coded in egui at about 0.1 s, within the cap; trackpads are not smoothed.) Every test harness sets `ScrollAnimation::none()` (`headless_render.rs`, `driver/mod.rs`, test fixtures), which is why no test caught it.
- Known deviation `D19` (busy-bar animates under reduce-motion) is still open.

**Proposal.** Named motion tokens: `motion_instant` (0), `motion_fast` (~80 ms), `motion_base` (≤ 150 ms), and one ease-out curve. Use them for: hover fade-out (fade-in stays instant, so it still feels crisp; fade-out at `motion_fast` stops flicker when sweeping across a toolbar), popover/menu open, and dock collapse. Set `scroll_animation` from the tokens (within cap; `none()` under reduce-motion). Close `D19` in the same pass.

**Where.** `tokens.rs` (`Metrics`, `configure_style`), `widgets::paint_hover_row` and `role_colors` callers, §9 of `design-language.md`.

**Check.** Extend `v9_2_reduced_motion_disables_egui_animations_and_caps_when_disabled` to assert `scroll_animation`; a token test that every motion token ≤ `max_motion_sec`. V9.3 ("data never animates") stays untouched.

**Size.** S for the scroll/`D19` fixes (spec violations, worth doing first); M for hover fades.

---

## A4. Hover timing and tooltips

**Evidence.** `configure_style` sets `tooltip_delay = 0.28` but leaves egui defaults for `tooltip_grace_time` (0.2 s) and `show_tooltips_only_when_still` (`true`). egui already shows a neighbour's tooltip at once while one is open or within the grace time, so the rhythm is mostly right; it just isn't pinned or written down. The toolbar relies on icon-only `36 × 36 pt` buttons with tooltips, so how tooltips behave when the pointer moves *along* the toolbar matters a lot. The style test is named `r20_21_configure_style_sets_450ms_tooltip_delay_and_popup_shadow` but asserts 0.28 s, so the name is out of date.

**Proposal.** Decide the tooltip rhythm on purpose and write it down: first tooltip after the delay; while one is showing, neighbours appear immediately (raise grace time so sweeping a toolbar row "reads" each icon); tooltips never cover the control being hovered. Fix the stale test name. Consider a separate, shorter delay for icon-only controls vs. labelled ones.

**Where.** `tokens.rs`, [`interface-design.md`](interface-design.md) (tooltip rules).

**Check.** Driver test: hover A, wait past delay, move to neighbour B, assert B's tooltip on the next frame; hover-out then back in after grace, assert delay applies again.

**Size.** S.

---

## A5. A way to *see* feel: state strips and a feel checklist

**Evidence.** The design specimen ([`specimen.rs`](../crates/ui-egui/src/egui_shell/specimen.rs)) and `cargo xtask screenshots` capture controls at rest across three themes; the `hover` entry is a colour swatch, not a hovered control, and there is no pressed, focused-while-pressed, or disabled-hover rendering. The `qa-gui` skill judges single frames. So A1, A3 and A4 have no visual review path, and user pilots are off the table.

**Proposal.**
1. A **state-strip** card in the specimen: each control family (primary, secondary, ghost, toggle, picker, list row, tab, checkbox, radio, input) drawn in every state side by side (rest, hover, pressed, selected, selected+hover, focused, disabled), across `Light` / `Dark` / `HighContrast`. Forced states, so no pointer simulation is needed.
2. A **time strip** for motion: a few frames of a hover fade or popover open, captured from the driver with a fixed clock, to review easing and duration.
3. A **"Feel" checklist** added to §12 of `design-language.md`: next-frame feedback, distinct press, nothing slower than the cap, scroll obeys reduce-motion, tooltip rhythm, drags cancellable with Escape, cursor matches action (grab vs. grabbing; note there is currently no `Grabbing` cursor anywhere), click target ≥ visual.
4. Point `qa-gui` at the strips.

**Where.** `specimen.rs`, `design-language.md` §12, `.claude/skills/qa-gui/`.

**Check.** It *is* the check; the strips become part of the existing screenshot gate's review set.

**Size.** M. Best done right after A1 so it has something to show.

---

## Suggested order

1. **A3 scroll + `D19` fix**: genuine spec violations, small.
2. **A1 press ladder**: biggest perceived change for the effort.
3. **A5 state strips**: makes A1 and the rest reviewable.
4. **A4 tooltip rhythm**: small, quick.
5. **A2 frame-time recorder**: largest, but tells us where the remaining sluggishness is.

Each would be its own PR titled `… (R10.65)`.

## Not proposed

- **Sound.** Desktop analysis software shouldn't click.
- **Trackpad haptics** (macOS snap feedback): would need new Objective-C bindings in `crates/platform` for a small gain. Revisit only if A5's drag review shows snapping feels vague.
- **Changing `data never animates` (V9.3).** Recomputed results must stay instant.

## Implementation notes

What landed on `feature/R10.65-ui-feel-press-motion`:

- **A1.** New tokens `pressed_bg`, `accent_pressed`, `error_pressed_bg` (derived per theme in `theme.rs`) and `Tokens::toolbar_pressed_bg`. `role_colors`, `paint_interactive_chrome`, egui's own pressed visuals and the hand-rolled painters (checkbox/radio rows, switch, menu-button field, footer chips, page-layout buttons, ribbon search pill, launcher icon cutout, toolbar split halves) now step rest → hover → pressed and never reuse the selected fill. Test `v7_2_pressed_state_steps_past_hover_and_never_reuses_selected`; new contrast pairs in `contrast_violations`.
  - **Toolbar constraint.** In `Light` (cyan ink) and `Dark` (red ink) the hover fill already sits near the 3:1 icon-contrast floor, so the toolbar's pressed fill can only step a little further. Toolbar presses therefore also draw a 1 pt `border` inset edge.
  - The earlier claim that hovering a selected item "makes it lighter" was wrong: in `Light`, selected → selected+hover goes darker, and the selected track is already monotonic.
- **A3.** `Tokens::capped_scroll_animation` caps programmatic scrolling at `max_motion_sec` and makes it instant under reduce-motion (idempotent, keeps harness `none()`); the busy card's indeterminate bar is a still, dimmed fill under reduce-motion. `D19` row removed; V9.1, V9.2, V9.4 updated. Hover fades and motion tokens are **not** done.
- **A4.** `tooltip_grace_time = 0.3` and `show_tooltips_only_when_still` pinned in `configure_style`; rule I8.5 added to `interface-design.md`; stale `r20_21_…_450ms…` test renamed `configure_style_sets_tooltip_timing_and_popup_shadow`.
- **Not verified:** nothing has been checked by eye in the running app yet (press states are transient, so screenshots need A5's forced-state strips or a manual look).

