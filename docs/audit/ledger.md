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
- **Finding IDs:** Sequential; never reuse a number. The next free ID is given by the highest `CB-` number in this file or in a commit title on any branch, plus one (`CB-2119` onwards: run of 2027-01-02). `CB-001`–`CB-1998` are closed apart from the entries below, and recurring classes are distilled into [docs/pitfalls.md](../pitfalls.md) and [docs/pitfalls-engineering.md](../pitfalls-engineering.md). `CB-1416`–`CB-1428` and `CB-2005`–`CB-2028` are recorded and fixed on branch `bugfix/v030-lost-findings` ([PR 650](https://github.com/HauserGroup/curvebook/pull/650)). Full text of `CB-1408`–`CB-1998`: `git show 1ddf3b12d:docs/audit/ledger.md`.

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

### Findings from the run of 2027-01-02 (general findings)

Each fix carries a test that failed on the old code. See [the run file](runs/2027-01-02-general-findings.md).

### CB-2119 — A marker drawn on its own vanishes from SVG figures (fixed)
- **Severity:** `P1` · Pass 1
- **Location:** `crates/svg/src/writer/marker_defs.rs` (`emit_item_into_body`)
- **Evidence:** `clip-path` sat on the `<use>` element, so its `x` and `y` moved the clip away with the marker.
- **Trigger / Impact:** Recoloured points, half-filled circles and colour-mapped bubbles are missing in a browser: 4 of 5 points shown, while the PNG shows 5.
- **Suggested Fix:** Put the clip on a surrounding `<g>`. Test: `svg_single_clipped_marker_keeps_its_clip_off_the_use_element`.

### CB-2120 — Cropped or resized figures lose dense scatter layers (fixed)
- **Severity:** `P1` · Pass 1
- **Location:** `crates/chart/src/crop.rs`
- **Evidence:** Crop and resize moved the picture of a dense layer but not its clip.
- **Trigger / Impact:** A 6,000-point figure exported at a target width of 700 pt has an empty plot.
- **Suggested Fix:** Move and scale `layer.clip` too. Test: `ink_bounds_and_crop_skip_background_preserve_empty_and_shift_metadata`.

### CB-2121 — Kaplan-Meier ignores the table's own status codes once any status option is set (fixed)
- **Severity:** `P1` · Pass 1
- **Location:** `crates/stats-survival/src/cox_ext.rs` (`for_survival_table`), `chart-core/.../survival_nar.rs`, `methods-report/.../describe_models/mod.rs`, `ui-egui/.../model_formula.rs`
- **Evidence:** Unset codes fell back to 1 and 0 instead of the codes stored with the table.
- **Trigger / Impact:** Codes 2 and 1 with *treat other values as censored*: median survival changes from 2.0 to 3.5.
- **Suggested Fix:** Fall back per code to the table. Test: `survival_table_codes_apply_to_every_code_the_analysis_leaves_unset`.

### CB-2122 — The live caption gives n = 3 for any mean, SD, N entry (fixed)
- **Severity:** `P1` · Pass 1
- **Location:** `crates/chart/src/caption.rs` (`collect_group_sample_counts`)
- **Evidence:** It counted the three cells of an entry as observations.
- **Trigger / Impact:** A group with N = 6 is captioned `n = 3`.
- **Suggested Fix:** Add up the recorded N, or say that n is not recorded. Test: `caption_filters_plotted_columns_...`.

### CB-2123 — A saved study design changes which columns a new test compares (fixed)
- **Severity:** `P1` · Pass 1
- **Location:** `crates/engine/src/cmd/table/study_design.rs` (`apply_study_design_defaults_for_new_analysis`)
- **Evidence:** The allocation column was filled in as the grouping column even when the request named two other columns.
- **Trigger / Impact:** *Before* against *After* becomes arm A against arm B, without a warning.
- **Suggested Fix:** Fill in only what the request leaves open. Test: `study_design_defaults_do_not_redirect_named_columns`.

### CB-2124 — Signed differences average mean, SD and N (fixed)
- **Severity:** `P1` · Pass 1
- **Location:** `crates/chart/src/figure_description.rs` (`compute_signed_xy_comparisons`)
- **Evidence:** All cells of a summary entry were averaged as if they were replicates.
- **Trigger / Impact:** The accessible description and the Word export state a wrong gap between two curves.
- **Suggested Fix:** Use the mean. Test: `figure_description_checks_log_omission_...`.

### CB-2125 — Exact values ignore the right axis and hidden points (fixed)
- **Severity:** `P2` · Pass 1
- **Location:** `crates/chart/src/figure_description.rs` (`collect_exact_values`)
- **Evidence:** Visibility was tested against the left axis only, and hidden points counted as shown.
- **Trigger / Impact:** The exact-value table lists visible points as hidden and the reverse.
- **Suggested Fix:** Use the axis of the series and the point settings. Test: as `CB-2124`.

### CB-2126 — Captions edited by the author never reach the Word export (fixed)
- **Severity:** `P1` · Pass 1
- **Location:** `crates/chart/src/figure_companion.rs` (`FigureCompanion::build`)
- **Evidence:** The export always wrote the automatic caption.
- **Trigger / Impact:** Text written in the caption editor is missing from the exported document.
- **Suggested Fix:** Use the edited caption, with linked facts at their current value, and add back required facts. Test: `preview_and_publication_89mm_parity_...`.

### CB-2127 — Two series with the same title make the caption impossible to edit (fixed)
- **Severity:** `P2` · Pass 1
- **Location:** `crates/engine/src/cmd/graph/caption.rs` (`extract_live_caption_entries`)
- **Evidence:** Caption keys were built from titles and could repeat; a repeated key is refused.
- **Trigger / Impact:** `graph.editCaption` always fails with *duplicate caption span id*.
- **Suggested Fix:** Number repeated keys, in one shared function for engine, interface and export. Test: `live_caption_stays_editable_when_series_share_a_title`.

### CB-2128 — The caption of a duplicated figure still refers to the original (fixed)
- **Severity:** `P2` · Pass 1
- **Location:** `crates/engine/src/cmd/sheet/clone_family.rs`, `crates/doc/src/graph/caption.rs` (`remap_sheet_ids`)
- **Evidence:** Links and keys kept the old sheet.
- **Trigger / Impact:** Deleting the original breaks the caption of the copy.
- **Suggested Fix:** Renumber links and keys. Test: `live_caption_of_a_duplicated_figure_refers_to_the_copy`.

### CB-2129 — Renaming a column breaks its caption link when series are reordered (fixed)
- **Severity:** `P2` · Pass 1
- **Location:** `crates/engine/src/cmd/table/titles.rs`
- **Evidence:** The position of the series was used where captions number the columns in table order.
- **Trigger / Impact:** The entry says its source was removed.
- **Suggested Fix:** Use the table order. Test: `live_caption_follows_a_renamed_column_when_series_are_reordered`.

### CB-2130 — Overriding the caption entry of a deleted group records another group's count (fixed)
- **Severity:** `P2` · Pass 1
- **Location:** `crates/engine/src/cmd/graph/caption.rs` (`override_fact`, `restore_placeholder`)
- **Evidence:** The current value was looked up by position, although the link was broken.
- **Trigger / Impact:** The reviewed value is another group's n.
- **Suggested Fix:** Keep the last known value. Test: `live_caption_entry_of_a_lost_group_takes_no_other_groups_count`.

### CB-2131 — The caption in the Word export counts hidden comparisons as shown (fixed)
- **Severity:** `P2` · Pass 1
- **Location:** `crates/chart/src/figure_companion.rs`
- **Evidence:** It counted all stored comparisons and ignored the stated selection rule.
- **Trigger / Impact:** The figure says *1 of 3 comparisons shown* and its caption says otherwise.
- **Suggested Fix:** Repeat the wording the figure shows. Small wording fixes came with it: table rows are numbered from 1, and *Empty view* is said once.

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
