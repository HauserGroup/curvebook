---
name: ui-harness
description: Run Anthropic's Planner → Generator ↔ Fresh-Context Evaluator iterative visual UI harness for CurveBook. Use when refining, auditing, or redesigning CurveBook's desktop GUI with real screenshot critiques instead of relying on automated layout checks alone.
argument-hint: <goal or run-slug>
---

# CurveBook Iterative UI Harness (Planner → Generator ↔ Evaluator)

This skill implements the three-agent adversarial harness pattern from Anthropic's [*Harness design for long-running application development*](https://www.anthropic.com/research/harness-design-long-running-apps) for CurveBook's cross-platform desktop GUI (`crates/ui-egui`).

It exists because **automated layout gates (`xtask ci`, `verify_egui_frame_parity`, `design-tokens`) check local invariants, not visual craft or scientific usefulness**, and a solo agent grading its own UI suffers from self-evaluation bias.

Authoritative design specs remain:
- `docs/design-language.md` (`V*` visual rules)
- `docs/interface-design.md` (`I*` interaction rules, `U1`–`U12` usability guidelines)
- `docs/implementation/gui-layout-spec.md` (cross-platform shell geometry)
- `AGENTS.md` & `docs/pitfalls.md` (Rust safety, headless-first mutations, clean-room, worktree isolation)

---

## Run Directory & File-Based Handoffs

All harness state lives in a gitignored run directory inside the active worktree:

```text
.cb-harness/<run-slug>/
├── spec.md                    # Planner output: high-level UX goal & target workflows
├── baseline/                  # Before-screenshots (desktop + macos)
├── sprint-01-contract.md      # Negotiated testable criteria for Sprint 1
├── sprint-01-handoff.md       # Generator factual summary (files + PNG paths only)
├── sprint-01-renders/         # Deterministic PNGs for Sprint 1
├── sprint-01-eval.md          # Fresh-context Evaluator verdict (PASS / FAIL)
└── ...
```

Agents communicate **strictly through these files** — never paste the Generator's reasoning or excuses into the Evaluator.

---

## Workflow

### Phase 0: Isolate & Capture Baseline
1. Ensure you are in an isolated worktree (`.cb-worktrees/<task>`), never on `main`.
2. Pick a `<run-slug>` (for example `results-polish`) and create `.cb-harness/<run-slug>/`.
3. Render baseline stress screenshots across both cross-platform chrome modes (`desktop` = Windows/Linux in-window menu bar, `macos` = merged title bar):
   ```sh
   export CARGO_TARGET_DIR=/tmp/cb-slot-1
   cargo run -p curvebook-ui-egui --example ui_harness_scenes -- \
     --out .cb-harness/<run-slug>/baseline --chrome both --ui-scale 1.0
   ```
   (If the user also supplied a live screenshot, copy it into `.cb-harness/<run-slug>/baseline/` as `user-reference.*`.)

### Phase 1: Planner (High-Level Spec)
Write `.cb-harness/<run-slug>/spec.md` covering:
- **User problem** (in scientist terms, not widget IDs).
- **Target scenes** to evaluate (dense Results with warnings, 24-table DataSheet, multi-series Graph, Split View, Dark mode, both `desktop` and `macos` chrome).
- **Explicit non-goals & subtraction opportunities** ("what can we remove or consolidate before adding?").
- Keep `spec.md` high-level — do not lock premature implementation details.

### Phase 2: Sprint Loop (Max 5 Sprints per Run)

For each sprint `N = 01, 02, ...`:

1. **Negotiate Sprint Contract (`sprint-<N>-contract.md`)**
   - Copy `.claude/skills/ui-harness/contract-template.md`.
   - Define **3–6 concrete, binary PASS/FAIL visual/usability criteria** for this sprint (plus at least one subtraction/simplification target when applicable).
   - Every criterion starts at **`FAIL`** by default.

2. **Generator (Builder) Pass**
   - Implement only the scoped sprint changes in `crates/ui-egui` (and related crates if needed, following `AGENTS.md`).
   - Run scoped verification (`cargo test -p curvebook-ui-egui ...` and `cargo xtask ci quick --direct` when ready).
   - Render fresh screenshots into `.cb-harness/<run-slug>/sprint-<N>-renders/`:
     ```sh
     cargo run -p curvebook-ui-egui --example ui_harness_scenes -- \
       --out .cb-harness/<run-slug>/sprint-<N>-renders --chrome both --ui-scale 1.0
     ```
     Also render `--ui-scale 2.0` if text density, wrapping, or toolbar fit changed.
   - Write `.cb-harness/<run-slug>/sprint-<N>-handoff.md` containing **only**:
     - List of modified files
     - List of rendered PNG paths (baseline + current sprint)
     - Verification commands run and pass/fail status
     - *No self-assessment, no excuses, no "looks great".*

3. **Fresh-Context Evaluator Pass (Read-Only Subagent)**
   - Spawn a **new** read-only subagent (`research` type — zero write/edit tools, zero shared chat history) using `.claude/skills/ui-harness/evaluator-prompt.md`.
   - Give it **only**:
     - `.claude/skills/ui-harness/rubric.md`
     - `.cb-harness/<run-slug>/sprint-<N>-contract.md`
     - The paths to the rendered PNGs in `.cb-harness/<run-slug>/sprint-<N>-renders/` (and `baseline/` for comparison)
     - `docs/design-language.md` and `docs/interface-design.md`
   - Do **not** pass the Generator's reasoning or tell the Evaluator which fixes were "hard".
   - The Evaluator inspects every PNG visually, grades every rubric dimension and sprint contract item from default-`FAIL`, and returns a structured critique report.
   - Save the Evaluator's full report verbatim to `.cb-harness/<run-slug>/sprint-<N>-eval.md`.

4. **Gate Decision**
   - **PASS:** Every Sprint Contract criterion is `PASS`, zero Severity 3–4 issues remain, and zero binding `V*`/`I*` violations remain in the rendered PNGs. Exit the loop.
   - **FAIL:** Start Sprint `N+1` targeting the Evaluator's highest-severity defects first. Never weaken a rubric rule or delete a test to pass.
   - **Cap:** If Sprint 5 still fails, stop and present the remaining trade-offs + before/after PNGs to the user.

### Phase 3: Human Sign-Off
Present to the user:
- Before/after PNG paths (or embedded comparisons) for both `desktop` and `macos` chrome
- Final `sprint-<N>-eval.md` summary
- Exact `cargo xtask` verification results
- Any open design trade-offs requiring a human decision before committing or opening a PR.
