---
name: qa-gui
description: Run source-blind vision QA on real rendered CurveBook GUI screenshots using a fresh skeptical critic subagent. Use when asked to visually inspect, audit, or QA the desktop UI, themes, locales, modals, or charts (for example "/qa-gui", "/qa-gui dark-mode", or "run vision QA on the export dialog").
argument-hint: [scope or feature]
---

# Source-Blind Vision QA

This skill catches visual, layout, contrast, truncation, localization, and chart-clarity bugs that programmatic tests miss. It renders real full-window PNGs of CurveBook states and hands **only** the PNG paths (zero source code, zero docs) to a fresh read-only `research` critic subagent prompted as a skeptical bench scientist.

Policy documents win if anything here disagrees: `AGENTS.md`, `docs/design-philosophy.md`, `docs/design-language.md`, `docs/figure-design.md`, `docs/interface-design.md` §9.1, and `docs/clean-room.md`.

The optional argument is a scope (a feature, modal, theme, locale, or `full` for a broad sweep). If omitted, default to the UI surface touched by the current task or a compact cross-surface pack.

## Steps

1. **Choose a target pack of real states.**
   - **Focused feature/PR check (3–6 states):** Cover the changed surface in default Light, Dark or High-Contrast, and a stress viewport (compact width such as `1024×640` or German `de` locale for ~30% label expansion).
   - **Broad UI sweep (8–14 states):** Cover bundled example projects (e.g. dose-response curve fit, column/ANOVA comparison, survival, multi-panel layout), Light / Dark / High-Contrast themes, compact viewport + German (`de`) locale, split view, and key modals (Welcome / New Project, Analyze, Format Graph, Export).
   - Keep every filename descriptive of its state (e.g. `01_dose_response_light.png`, `02_split_view_dark.png`, `03_export_modal_de_compact.png`).

2. **Capture full-window PNGs into the conversation scratch directory.**
   - Save PNGs under `<appDataDir>/brain/<conversation-id>/scratch/vision_qa/` (and `.../scratch/vision_qa/after/` for post-fix verification).
   - **Never** write scratch PNGs under `/tmp` or `/private/tmp` (`AGENTS.md` › Parallel agents), and **never** commit them to git.
   - Use either capture path:
     - **MCP:** Call `ui_screenshot` with `{"target": "full_window"}` on each state (and capture `ui_inspect` on the same state for Step 4).
     - **In-process Rust harness:** Call `UiApp::render_egui_shell_screenshot_png(RenderTargetSpec { width_px, height_px, dpi }, ScreenshotRegionTarget::FullWindow)` (for example via `crates/ui-egui/examples/ui_harness_scenes.rs`). Do not leave temporary harness edits in `crates/`.

3. **Launch a fresh source-blind `research` critic subagent.**
   - Spawn a fresh read-only `research` subagent with **only** the absolute PNG paths — do not include source files, diffs, crate paths, design docs, or your own hypotheses.
   - Use this prompt template:
     ```text
     You are a skeptical bench scientist evaluating CurveBook screenshots for daily lab work.
     STRICT SOURCE-BLIND RULE: Do NOT read any source code, tests, docs, or git files. Inspect ONLY the PNGs listed below using read_file.

     PNGs to inspect:
     - <absolute-path-1.png>
     - <absolute-path-2.png>

     Report ONLY concrete visual defects you actually observe in the pixels (overlapping text, clipped controls, broken contrast, misaligned columns/axes, unreadable legends/labels, untranslated or truncated strings, dead space, visual hierarchy bugs, chart-clarity issues). Do not speculate about code or invent missing features. Use neutral CurveBook terminology only (no competitor product names).

     Group findings by P1 / P2 / P3. For each item include:
     - Filename and screen region (e.g. "02_split_view_dark.png — right inspector header")
     - Exact defect observed in the pixels and why it hurts a scientist's work
     ```

4. **Verify P1/P2 findings against pixels and AccessKit.**
   - Open the cited PNGs yourself to confirm each P1 and P2 finding is real (discard misunderstandings or intentional design).
   - **AccessKit pairing (`AGENTS.md` & `docs/interface-design.md` §9.1):** For every state verified via `ui_screenshot` / `ui.screenshot`, also inspect `ui_inspect` / `ui.inspect` on the same state and check roles, labels, focus, and `disabled_reason` (unlabelled icon controls, visual-only state, broken modal focus, truncated labels omitting full text, silent status updates, grid navigation).
   - Remember that `ui_screenshot` and `ui_inspect` complement — and do not replace — five-stage human-path `WorkflowRun` GUI tests (`docs/pitfalls.md` §6).

5. **Fix or log, then re-capture to confirm.**
   - Fix confirmed P1 defects (and in-scope P2 defects) in a proper worktree following `AGENTS.md`, or log out-of-scope P2/P3 items with filename, region, and severity.
   - After fixing, re-capture the affected states into `<appDataDir>/brain/<conversation-id>/scratch/vision_qa/after/` and re-check `ui_inspect`. Confirm visually (directly or with a follow-up source-blind critic pass) that each defect is resolved without introducing new clipping or overlap.

## Severity rubric

| Priority | Meaning | Action |
|---|---|---|
| **P1** | Unusable, unreadable, or misleading: clipped/overlapping interactive controls or data, illegible contrast, broken chart axes/labels, overlapping modal chrome, or truncated critical numbers/units. | Fix before shipping; re-capture to confirm. |
| **P2** | Clear polish or workflow friction: cramped spacing, awkward wrapping/ellipsizing in compact or German layouts, inconsistent alignment, weak hierarchy, or minor chart clutter. | Fix in-scope items or log with screenshot + region. |
| **P3** | Minor aesthetic nitpick that does not impair comprehension or task flow. | Log only if worthwhile; do not block shipping. |
