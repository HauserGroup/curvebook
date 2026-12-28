# CurveBook Audit Ledger

To improve CurveBook in a time-limited run instead of a full audit, see [GOAL.md](GOAL.md).

Append-only ledger for verified code-audit findings. Once findings are remediated, distill recurring classes into [docs/pitfalls.md](../pitfalls.md) and [docs/pitfalls-engineering.md](../pitfalls-engineering.md) and reset this ledger.

## Rules

- **Audit Passes:**
  1. **Pass 1:** Bugs and unintended behaviour
  2. **Pass 2:** Hardening and robustness
  3. **Pass 3:** Performance
  4. **Pass 4:** Simplification and maintainability
- **Severity Scale:**
  - `P0` — Crash, data loss, corruption, or security bypass
  - `P1` — Wrong scientific/statistical result, major functional bug, or severe robustness gap
  - `P2` — Moderate bug, edge-case gap, or meaningful performance/maintainability issue
  - `P3` — Minor issue or low-risk cleanup
- **Finding IDs:** Sequential; never reuse a number. The next free ID is `CB-2029`. `CB-001`–`CB-1998` are closed apart from the entries below, and recurring classes are distilled into [docs/pitfalls.md](../pitfalls.md) and [docs/pitfalls-engineering.md](../pitfalls-engineering.md). `CB-1416`–`CB-1428` and `CB-2005`–`CB-2028` are recorded and fixed on branch `bugfix/v030-lost-findings` ([PR 650](https://github.com/HauserGroup/curvebook/pull/650)). Full text of `CB-1408`–`CB-1998`: `git show 1ddf3b12d:docs/audit/ledger.md`.

### Entry Template

```markdown
### CB-NNN — Short description
- **Severity:** `P1` | `P2` | `P3`
- **Location:** `path/to/file.rs:line` (`symbol`)
- **Evidence:** What the code does and why it is wrong.
- **Trigger / Impact:** Concrete scenario and user/system impact.
- **Suggested Fix:** Minimal, targeted remediation.
```

---

## Findings

### Open findings

Low-severity findings and decisions left over from the second audit of PR 645 are tracked in [issue 647](https://github.com/HauserGroup/curvebook/issues/647), not here.

### CB-1773 — Date headings in Excel files are imported as serial numbers (partly fixed)
- **Severity:** `P3`
- **Location:** `crates/format-xlsx/src/xlsx/worksheet.rs` (`XlsxDateFormatKind`)
- **Evidence:** Time-only headings are now formatted, and date or date-time headings raise an `ImportWarning`. The heading text itself is still the serial number.
- **Trigger / Impact:** A workbook with dates as column headings gets titles such as `45292`, with a warning.
- **Suggested Fix:** Deferred. `AGENTS.md` §1 bans `chrono` and hand-rolled calendar math, and no date crate is in `Cargo.lock`. Needs a maintainer decision on a permitted date source.

### CB-1345 — A *P* value stack test only checks that a stored field is returned (leftover)
- **Severity:** `P3`
- **Location:** `crates/stats/src/pvalue_stack.rs:741` (`column_source_is_categorical_reflects_source_flag_for_grid_and_single_col`)
- **Evidence:** The rest of `CB-1345` is fixed; this test still guards no behaviour.
- **Trigger / Impact:** The test passes whatever the analysis does with the flag.
- **Suggested Fix:** Assert the resulting analysis, or remove the test if another one already covers it.

### Unsettled leads

Questions reviewers raised but did not confirm. They are not findings: reproduce one before giving it an ID, and delete it once settled.

- **Import and files**
  - `.prism` files: whether blank lines in stored data can shift row exclusions, and how files with CV values are read.
  - `.pzfx` title colours are imported as colour tags; dark-mode legibility and all places that show titles were not checked.
  - `.pzfx` cosmetic cell attributes count toward a 65,536-range budget that fails the import. No realistic file was shown to reach it.
  - Whether a live link drops the chosen value column, and what the import preview costs for large files.
- **Engine and automation**
  - `info.removeConstant` and `layout.removePanel` lack `MAY_DISCARD_DATA`; whether they need it is undecided. How unknown nested fields are handled was not settled.
  - Histogram setup when one graph is created per data set, and `graph.setSeries` entries that name no series.
  - Finished MCP task results are limited by number, not size.
- **Statistics dialogs**
  - Whether mixed models keep Tukey when repeated measures change, whether the 2×2 checks count blank rows, and how reversed limits are handled in ranges.
  - Whether formula drafts follow the wrong column after a reorder, and what renaming an info constant does.
- **Figures and canvas**
  - Custom model parameters named like fit statistics (AUC, BIC) may be shown as symbols in equation boxes.
  - Repeated work for model equations while an object is selected, colour bar values with a decimal comma, and the click area of rotated images.
  - Whether arrow keys in the series colour popup skip a row, and whether opening the text editor after Alt-dragging a callout is intended.
- **Platform**
  - Opening a folder on Windows when the path contains spaces.
