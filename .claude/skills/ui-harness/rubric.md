# CurveBook UI Evaluator Rubric (Default-FAIL)

Every dimension starts at **`FAIL`**. Promote a dimension to **`PASS`** only when every rendered PNG in the sprint (across both `desktop` [Windows/Linux] and `macos` chrome, Light and Dark) visibly satisfies all its checks. Automated test passes (`xtask ci`, `verify_egui_frame_parity`) are **never** evidence for visual quality.

---

## A. Visual Craft & Squint Test (`V1.1`, `V1.2`, `V2.3`, `V3.1`, `V3.6`, `V4.9`, §12)

- **Squint test:** Blur your eyes across the full window. At most three visual weights compete: (1) active data/results/figure + single primary button, (2) labels/headings, (3) muted metadata/dividers.
- **Tiers, not heavy boxes:** Content cards separate from the backdrop via subtle hairline + elevation, **not** thick `2 pt` accent frames wrapping an entire single-pane sheet (`V2.3`, `V3.1`, `V6.4`).
- **Resting restraint:** Toolbar actions, tabs, chips, and list rows have no resting grey fill or border (`V3.6`). Only editable inputs/dropdowns carry resting `1 pt` borders (`V6.3`).
- **Quiet scrollbars:** Scrollbars never dominate visual weight (no thick solid-black blocks on light surfaces; `V4.9`).
- **Optical balance:** Headings share consistent alignment rails (no stray centered headings beside left-aligned ones; `V4.11`). Controls inside cards respect `inner <= outer` padding (`V4.10`, `V6.6`).

### Calibrated `FAIL` examples (auto-fail if seen)
- A `2 pt` blue focus/accent box wrapped around the entire results or data card.
- A thick, high-contrast solid black scrollbar permanently visible on the Project Navigator.
- A centered section heading (`Inspect Details`) inside an otherwise left-aligned panel.

---

## B. Cross-Platform Chrome & Space Economy (`V1.4`, `V1.5`, `V3.7`, `V4.4`, `V4.8`)

- **Work dominates the window (`V1.4`):** Top chrome + headers leave the active sheet clearly dominant; no tall horizontal band sits 70–80% empty as a stubby island on Data, Info, Results, or Layout sheets.
- **Cross-platform parity (`V1.5`):** Both `desktop` (Windows/Linux in-window menu bar) and `macos` (merged title bar) renders look intentional, balanced, and free of duplicated chrome or orphaned empty rows.
- **Shared header datum (`V4.4`):** Navigator, center pane(s), and Trailing Studio headers align on one crisp horizontal baseline.
- **Platform polish (`I1.1`):** App/window titles and shortcut glyphs match the platform (for example `CurveBook`, never lowercase `curvebook`).

### Calibrated `FAIL` examples
- A `68 pt` action strip containing 3–5 buttons clustered on the far left with 75%+ empty grey void on macOS.
- Misaligned panel header dividers across Navigator, Center, and Inspector.

---

## C. Copy Hygiene, Truncation & Scientist Language (`V5.7`, `V5.9`, `I6.2`, `I6.8`, `I7.1`, `I7.3`, `U2`, `U12`)

- **Zero internal identifiers (`I6.8`, `U2`):** No raw snake_case option names, model IDs, command IDs, crate names, or roadmap IDs anywhere in the UI (tables, footnotes, status bar, banners, or Interpret cards).
- **Zero truncated chrome (`V5.7`):** Tabs, buttons, toolbar labels, and warning banners wrap cleanly instead of clipping mid-word with `…`. Only user content (sheet names, cell values, file paths) may truncate.
- **Consistent capitalisation (`I6.2`):** Tabs, buttons, and menus use Title Case consistently (never mixed Title Case and sentence case in the same tab bar).
- **Accurate guidance (`I7.3`, `U12`):** Every hint, warning, or diagnostic card references tabs, controls, and counts that actually exist on screen.
- **Readable prose width (`V5.9`):** Footnotes, notices, and descriptions wrap cleanly (~`540 pt` max) rather than stretching across an entire wide pane.

### Calibrated `FAIL` examples
- `Nonlinear regression (log_agonist_vs_response_normalized)` in the footer.
- `enable show_standard_errors` or `enable identify_unstable_parameters` in footnotes/cards.
- `Derived values & confidenc...` in a tab or `Also: Hougaard's ske...` in a banner.
- Advice naming `Normal Q-Q / Diagnostics tabs` when those tabs do not exist.
- Banner count contradicting the visible table (e.g., "1 of 4 unbounded" when 2 rows show `unbounded`).

---

## D. Control Roles & Real-World Density (`V1.3`, `V2.5`, `V7.4`, `U10`)

- **One cue, one meaning (`V1.3`, `V7.4`):** Section tabs (`Assumptions | Methods`) and filter controls (`All | Flagged`) use their canonical control roles — never two different roles sharing identical toggle-button outlines.
- **Dense project resilience:** With 24+ tables and 8+ results in the Navigator, the active sheet and key structure remain clear without awkward clipping or visual clutter.
- **Scannable diagnostics:** Warnings and assumption checks highlight the actionable issue first rather than repeating verbose boilerplate cards and redundant `Copy` buttons.

---

## E. Usefulness & Subtraction Check (§1 *Remove before adding*, `U5`, `U8`, `U9`)

- **Scientist test:** Imagine a bench scientist opening this exact screen to inspect a curve fit with unbounded CIs. Is the next action obvious, close to the data, and free of friction?
- **No scattered controls:** Actions for the same sheet aren't needlessly split across four unrelated screen edges.
- **Mandatory subtraction question:** List at least one visual element, chrome border, repeated button, or redundant text block that could be **removed or simplified** to make the screen calmer and more useful.

---

## Severity Scale (`interface-design.md` §11.1)

| Severity | Meaning | Blocks Sprint PASS? |
|---|---|---|
| **4 — Catastrophic** | Blocks a key task or hides critical data | Yes |
| **3 — Major** | Clear binding-rule violation, copy leak, truncated chrome, or serious visual friction | Yes |
| **2 — Minor** | Noticeable polish gap (alignment, spacing, verbosity) | Yes if in Sprint Contract |
| **1 — Cosmetic** | Small refinement, fix if time allows | No |
