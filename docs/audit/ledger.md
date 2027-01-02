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

### CB-2132 — An image dropped on a figure is inserted twice (fixed)
- **Severity:** `P2` · Pass 1
- **Location:** `apps/curvebook/src/gui_window.rs`, `crates/ui-egui/src/egui_shell/canvas_view.rs`
- **Evidence:** Since `4bd9e580d` the canvas places the image at the drop point, and the window's own file-drop handler inserts it again.
- **Trigger / Impact:** Drop a picture on a graph or layout: two images appear, and undo removes only one.
- **Suggested Fix:** The window leaves out images the canvas has already queued. Test: `desktop_window_inserts_a_dropped_image_once`.

### CB-2133 — The survival reference group survives a change of cohort column (fixed)
- **Severity:** `P2` · Pass 1
- **Location:** `crates/ui-egui/src/egui_shell/stats_modals/model_formula.rs`
- **Evidence:** Changing the cohort column cleared the control and the pairs but not `reference_group`.
- **Trigger / Impact:** The analysis then fails on a level that is not in the new column.
- **Suggested Fix:** Clear it too. Test: `mv_km_cohort_column_change_resets_multiplicity_level_numbers`.

### CB-2134 — A pending study design is applied to the wrong columns after an insert (fixed)
- **Severity:** `P2` · Pass 1
- **Location:** `crates/ui-egui/src/egui_shell/trailing_studio/study_design_panel.rs`, `crates/ui-egui/src/app_commands.rs`
- **Evidence:** Roles are stored by column position, and a draft with unsaved edits was never refreshed. It also stayed when another project was opened.
- **Trigger / Impact:** Pick roles, insert a column, press Apply: each role lands one column off.
- **Suggested Fix:** Start the roles again when columns move, keep typed text, and drop the draft with the project. Test: `pending_study_design_roles_restart_when_columns_move`.

### CB-2135 — A function is inserted inside the formula of another column (fixed)
- **Severity:** `P2` · Pass 1
- **Location:** `crates/ui-egui/src/egui_shell/trailing_studio/mv_formula.rs`
- **Evidence:** The remembered caret position was kept when another formula was shown.
- **Trigger / Impact:** Select another calculated column and click a function: the text lands at the old position.
- **Suggested Fix:** Forget the caret with the old text. Test: `formula_caret_is_forgotten_when_another_column_is_shown`.

### CB-2136 — The one-sided methods text swaps the groups after the levels are reordered (fixed)
- **Severity:** `P1` · Pass 1
- **Location:** `crates/methods-report/src/describe_groups/two_group.rs`
- **Evidence:** The text read the current level order of the table, while the result keeps the order it was set up with.
- **Trigger / Impact:** The report states the opposite hypothesis to the one tested.
- **Suggested Fix:** Use the stored order. Test: `one_sided_alternative_follows_the_stored_group_order`.

### CB-2137 — The linear residual table numbers points, not table rows (fixed)
- **Severity:** `P2` · Pass 1
- **Location:** `crates/fit/src/result/linear.rs`
- **Evidence:** The column *Row* counted the points used in the fit.
- **Trigger / Impact:** After a blank or filtered row every following number names the wrong row of the data.
- **Suggested Fix:** Use the row stored with each point. Test: `residual_rows_name_the_table_row`.

### CB-2138 — The methods text names a hazard-ratio reference that was not used (fixed)
- **Severity:** `P2` · Pass 1
- **Location:** `crates/methods-report/src/describe_models/mod.rs`
- **Evidence:** The sentence depended on the setting alone. Explicit pairs set their own direction, and a single cohort has no hazard ratio.
- **Trigger / Impact:** *Hazard ratios use X as the reference denominator* is printed when it is untrue.
- **Suggested Fix:** Print it only when the reference sets the direction. Test: `km_reference_sentence_needs_a_hazard_ratio_it_directs`.

### CB-2139 — Parentheses in a group name garble the row-wise t test text (fixed)
- **Severity:** `P3` · Pass 1
- **Location:** `crates/methods-report/src/describe_groups/two_group.rs`
- **Evidence:** The direction was cut from the column header at the last opening parenthesis.
- **Trigger / Impact:** Groups *Dose (mg)* and *Veh (mg)* give *difference (mg))*.
- **Suggested Fix:** Cut at the first one. Test: `describe_multiple_row_tests_matches_actual_test_scale_correction_and_group_names`.

### CB-2140 — An excluded row without a subject ID counts as two omitted rows (fixed)
- **Severity:** `P3` · Pass 1
- **Location:** `crates/stats/src/two_group/sheet/extract.rs`
- **Evidence:** It was counted as excluded and as missing its partner.
- **Trigger / Impact:** The omitted-row counts in the result and the report are too high.
- **Suggested Fix:** Count one reason, exclusion first. Test: `tidy_mv_paired_by_subject_id_order_invariant_omissions_duplicates_and_legacy_positional`.

### CB-2141 — A result refilled after a failure is marked as made by an earlier version (fixed)
- **Severity:** `P2` · Pass 1
- **Location:** `crates/engine/src/dag/recalc.rs`
- **Evidence:** A failed run empties the result and its version stamp. The next run then treated the empty result as one of unknown origin.
- **Trigger / Impact:** Clear a table, recalculate, paste new data: the fresh result carries a notice about historical calculations and no version.
- **Suggested Fix:** Only a result that still holds output can be historical. Test: `a_result_refilled_after_a_failure_has_no_earlier_version_notice`.

### CB-2142 — A graph with linked axes keeps an old range after its partner's data change (fixed)
- **Severity:** `P2` · Pass 1
- **Location:** `crates/ui-egui/src/egui_shell/canvas_view/async_raster/scene_cache.rs`
- **Evidence:** Linked graphs depend on each other. The one visited second was cached without the first one's data.
- **Trigger / Impact:** Two panels share a Y axis; edit the data of one and the other is still drawn with the old range. Predates v0.5.0.
- **Suggested Fix:** Hash the partners directly instead of recursing. Test: `editing_data_behind_a_linked_graph_invalidates_its_peer`.

### CB-2143 — Restore Previous Draft loses the parameter rules of the equation (fixed)
- **Severity:** `P2` · Pass 1
- **Location:** `crates/ui-egui/src/egui_shell/fit_modal/dsl_editor.rs`
- **Evidence:** Choosing a preset cleared the rules, and restoring the text cleared them again.
- **Trigger / Impact:** Bounds, constants and sharing set for the equation are gone without a word.
- **Suggested Fix:** Keep the rules with the text. Test: `restoring_an_equation_draft_brings_back_its_parameter_rules`.

### CB-2144 — The caption section compiles the whole graph on every frame (fixed)
- **Severity:** `P2` · Pass 3
- **Location:** `crates/ui-egui/src/egui_shell/trailing_studio/graph_inspector/caption_section.rs`
- **Evidence:** `compile_graph` ran in the drawing code whenever the Annotations tab was open with a custom caption.
- **Trigger / Impact:** Moving the pointer over the window repeats the full compile, which is slow for large tables.
- **Suggested Fix:** Keep the text until the document changes. Test: `live_caption_text_is_computed_once_per_document_change`.

### CB-2145 — Bessel functions of the first kind are blank for a high order and a very large X (fixed)
- **Severity:** `P3` · Pass 1
- **Location:** `crates/math/src/special/bessel/{integer,spherical,real_order}.rs`
- **Evidence:** The downward recurrence starts above X and stops at 200,000 steps.
- **Trigger / Impact:** `besselj(500, 250000)` and `sph_besselj(1000, 200000)` are missing, though the values are ordinary numbers.
- **Suggested Fix:** Use the upward recurrence, which is stable while the order is below X. Five reference values from Hankel's expansion at 120 digits, in `dlmf_bessel.json`.

### CB-2146 — Differences in LogTau are reported as an EC50 ratio, in the wrong direction (open)
- **Severity:** `P1` · Pass 1
- **Location:** `crates/fit/src/solver/contrasts/ratio.rs`, `crates/fit/src/result/contrasts_tab.rs`
- **Evidence:** `classify_potency_parameter` treats `LogTau` as a log concentration. Tau is the transducer ratio: a larger tau means more effect, and it is not a concentration.
- **Trigger / Impact:** `fit.run` with `operational_model_depletion_log` and `parameter_contrasts` prints *Relative potency (EC50_A / EC50_B)* and *Values > 1 indicate B is more potent* for the curve with the smaller tau.
- **Suggested Fix:** Leave tau out of the potency parameters. Two tests pin the present classification, so the maintainer has to decide.

### CB-2147 — A noisy fit is called near-exact when Y has a large offset (open)
- **Severity:** `P2` · Pass 1
- **Location:** `crates/fit/src/result/checklist.rs` (`is_near_exact_relative_rms`), `crates/fit/src/result/linear.rs` (`classify_linear_fit_precision`)
- **Evidence:** Residuals are compared with the size of Y, not with its spread. The same rule is written twice.
- **Trigger / Impact:** A line through Y = 1013 plus noise of 0.5 has R² 0.097 and is labelled near-exact.
- **Suggested Fix:** Compare with the spread of Y around its mean, in one shared function. This changes a documented criterion, so the maintainer has to decide.

### CB-2148 — `project.recalculate` ignores the link options when a sheet is named (open)
- **Severity:** `P3` · Pass 2
- **Location:** `crates/engine/src/cmd/project/io.rs`
- **Evidence:** With `sheet_id`, the command returns before it reads `include_external_links` and `authorized_external_paths`.
- **Trigger / Impact:** A script that names both gets no refresh and no warning.
- **Suggested Fix:** Refuse the combination, or refresh the links the sheet depends on.

### CB-2149 — Old recovery items are discarded in bulk without a question (open)
- **Severity:** `P2` · Pass 2
- **Location:** `crates/ui-egui/src/egui_shell/app_modals/recovery_prompt.rs`
- **Evidence:** Discarding one item asks for confirmation. *Discard items older than 30 days* does not.
- **Trigger / Impact:** One click permanently removes every older unsaved project.
- **Suggested Fix:** Ask the same question once for the group. This changes the dialog, so the maintainer has to decide.

### CB-2150 — A lost recovery lock names a *Close Anyway* button that is not there (fixed)
- **Severity:** `P2` · Pass 2
- **Location:** `apps/curvebook/src/gui_window/{file_dialog_adapter,intent_dispatch,window_switcher}.rs`, `apps/curvebook/src/gui_window.rs`, `apps/curvebook/src/desktop_host/runtime.rs`
- **Evidence:** Only two of six close paths opened the dialog. The others showed its text as a notice.
- **Trigger / Impact:** Closing from the menu, from the window list, after a save or by quitting cannot be completed, and the advice cannot be followed. A failed quit also showed its message on the wrong window.
- **Suggested Fix:** One helper for every path, and a failed quit brings the affected window to the front. Test: `every_close_path_offers_close_anyway_when_the_recovery_lock_is_lost`.

### CB-2151 — Unused automatic pruning of recovery folders (fixed)
- **Severity:** `P3` · Pass 4
- **Location:** `apps/curvebook/src/desktop_host/kept_recovery.rs`
- **Evidence:** `prune_kept_recovery_work` and its limit of 32 folders had no caller, and the comments said that CurveBook prunes on its own.
- **Trigger / Impact:** None for users. The next reader is misled about what is deleted.
- **Suggested Fix:** Removed. Only the button in the recovery prompt deletes old items.

### CB-2152 — Undo after Save As switches the project back to the original file (fixed)
- **Severity:** `P1` · Pass 1
- **Location:** `crates/engine/src/undo.rs`, `crates/engine/src/lib.rs`, `crates/engine/src/recovery.rs`
- **Evidence:** An undo step restored the file path along with the document. Already in v0.5.0.
- **Trigger / Impact:** Save As, then Undo, then Save overwrites the original file without a word.
- **Suggested Fix:** Only a step that replaced the whole document carries a file. Test: `undo_after_save_as_keeps_the_new_file`.

### CB-2153 — Replacing a table from CSV leaves the study design on the old column numbers (fixed)
- **Severity:** `P1` · Pass 1
- **Location:** `crates/engine/src/cmd/table/convert/`, `crates/engine/src/cmd/table/import/csv.rs`, `crates/engine/src/cmd/table/simulate.rs`
- **Evidence:** Analyses followed moved columns on replace, the study design did not.
- **Trigger / Impact:** A file with its columns in another order makes a new test compare the wrong groups.
- **Suggested Fix:** The study design uses the same column plan as the analyses. Test: `replacing_a_table_keeps_the_study_design_on_its_columns`.

### CB-2154 — Word tables list SD and N as observations (fixed)
- **Severity:** `P2` · Pass 1
- **Location:** `crates/chart/src/figure_description.rs`
- **Evidence:** `collect_column_exact_values` looped over every subcolumn.
- **Trigger / Impact:** For mean/SD/N tables the exact-value table in a Word export shows SD and N as Y values.
- **Suggested Fix:** Only the first subcolumn of a summary table is a Y value. Test: `exact_values_of_a_summary_table_list_only_its_means`.

### CB-2155 — Figures with data are described as having none (fixed)
- **Severity:** `P2` · Pass 1
- **Location:** `crates/chart/src/figure_description.rs`
- **Evidence:** Table types without an exact-value list fell through to "No source observations are recorded for this figure."
- **Trigger / Impact:** Pie, contingency, multiple-variables and nested graphs get that sentence in Word.
- **Suggested Fix:** The sentence is used only for table types that have a list. Checked at the end of the CB-2154 test, which stops earlier on the old code, so this part was not separately seen to fail.

### CB-2156 — Ratio forest plot with a zero draws "no effect" at 0 (fixed)
- **Severity:** `P1` · Pass 1
- **Location:** `crates/chart/src/multivariate_layout/diagnostics/roc_forest.rs`
- **Evidence:** The null line was 1 only if every value was above 0.
- **Trigger / Impact:** One group without events moves the reference line of all ratios from 1 to 0.
- **Suggested Fix:** The line is at 1 for ratios unless a value is negative. Test: `a_ratio_forest_with_a_zero_estimate_keeps_its_no_effect_line_at_one`.

### CB-2157 — Diagnostic plots carry the X title of their table (fixed)
- **Severity:** `P1` · Pass 1
- **Location:** `crates/chart/src/multivariate_layout/diagnostics/scatter_common.rs`
- **Evidence:** A new graph copies the table title, and the plot took it for one the user had typed.
- **Trigger / Impact:** Quantiles, fitted values or row numbers stand under "Dose (mg)".
- **Suggested Fix:** A title equal to the one of the table counts as the default. Test: `diagnostic_plots_do_not_borrow_the_x_title_of_their_table`.

### CB-2158 — Residuals "against the predictor" are drawn against fitted values (fixed)
- **Severity:** `P1` · Pass 1
- **Location:** `crates/fit/src/result/linear.rs`
- **Evidence:** The residual table of a linear regression had no X column, and the plot fell back silently.
- **Trigger / Impact:** The axis says dose and shows fitted values.
- **Suggested Fix:** The table has an X column. Test: `linear_regression_residuals_can_be_drawn_against_the_predictor`.

### CB-2159 — Forest plot of a lognormal ANOVA does not say that it shows ln differences (fixed)
- **Severity:** `P2` · Pass 1
- **Location:** `crates/chart/src/multivariate_layout/diagnostics/contrast_forest.rs`
- **Evidence:** The plot took the "Log Mean Diff." column whatever scale was asked for.
- **Trigger / Impact:** ln differences appear as "Contrast Estimate", or as a ratio when a ratio is asked for.
- **Suggested Fix:** The title names the ln scale, and a ratio scale draws the ratio columns. Test: `a_lognormal_contrast_forest_names_its_scale_and_draws_ratios_when_asked`.

### CB-2160 — One-way methods text names the wrong control group (fixed)
- **Severity:** `P2` · Pass 1
- **Location:** `crates/methods-report/src/describe_groups/anova.rs`
- **Evidence:** The analysis resolves `reference_group` on a copy; the text read the stored column.
- **Trigger / Impact:** The text says Low was the control when High was used.
- **Suggested Fix:** The text resolves the reference the same way. Test: `the_methods_text_names_the_reference_group_that_was_used`.

### CB-2161 — Factorial text says the response does not vary when a cell is empty (open)
- **Severity:** `P2` · Pass 1
- **Location:** `crates/methods-report/src/describe_groups/factorial.rs`
- **Evidence:** Any blank effect size gave that sentence.
- **Trigger / Impact:** A two-way ANOVA with an empty cell gets a false statement.
- **Suggested Fix:** Use the sentence only for a constant response. The change is in and existing suites pass, but no test of its own has been written or seen to fail on the old code.

### CB-2162 — "Row" in ANOVA and ANCOVA residual tables is a running count (open)
- **Severity:** `P3` · Pass 1
- **Location:** `crates/stats-core/src/residuals.rs`
- **Evidence:** `row_order` counts analyzed observations.
- **Trigger / Impact:** After blank rows it points at the wrong row of the data.
- **Suggested Fix:** A footnote says what the number is. Carrying the real row is the full fix. The change is in and existing suites pass, but no test of its own has been written or seen to fail on the old code.

### CB-2163 — Significance brackets overprint on horizontal graphs (open)
- **Severity:** `P2` · Pass 1
- **Location:** `crates/chart-core/src/column_grouped/brackets_cld.rs`
- **Evidence:** The step added the label width twice, and the limit then put several brackets on one line.
- **Trigger / Impact:** Three or more comparisons cannot be read.
- **Suggested Fix:** Smaller steps, and brackets squeezed in order when space runs out. The change is in and existing suites pass, but no test of its own has been written or seen to fail on the old code.

### CB-2164 — Comparison badge overprints the error-bar line (open)
- **Severity:** `P3` · Pass 1
- **Location:** `crates/chart-core/src/scales/dispersion.rs`
- **Evidence:** Both stand at the top of an untitled figure.
- **Trigger / Impact:** "N of M comparisons shown" and "Error bars: 95% CI" overlap.
- **Suggested Fix:** The error-bar line moves below the badge. The change is in and existing suites pass, but no test of its own has been written or seen to fail on the old code.

### CB-2165 — Box and violin graphs of mean/SD tables do not name their bars (open)
- **Severity:** `P2` · Pass 1
- **Location:** `crates/chart-core/src/scales/dispersion.rs`
- **Evidence:** `summary_interval` bars are drawn without a label.
- **Trigger / Impact:** The reader cannot tell SD from SEM.
- **Suggested Fix:** Maintainer decision: `honest_models_f57_dispersion_and_nested_honesty` requires that these graphs have no caption at all. A label "Error bars: SD" was written and taken back for that reason.

### CB-2166 — Excluded text codes make a measurement column text (open)
- **Severity:** `P2` · Pass 1
- **Location:** `crates/format-core/src/import_common.rs`, `crates/doc/src/delimited.rs`
- **Evidence:** A code in `excluded_sentinels` is text, so the column is inferred as categorical and read again as plain text.
- **Trigger / Impact:** `QC_FAIL` is not excluded, the numbers become text, and a warning blames asterisks.
- **Suggested Fix:** Maintainer decision: letting excluded text not decide the role also changes columns with `n/d*`, which two tests pin as categorical. Tried and taken back.

### CB-2167 — A column removed from a column graph is still drawn (open)
- **Severity:** `P2` · Pass 1
- **Location:** `crates/chart-core/src/column_grouped/mod.rs`
- **Evidence:** Data sets without a series are drawn in the style of the first one.
- **Trigger / Impact:** Removing a column recolors it and does not remove it.
- **Suggested Fix:** Maintainer decision: hiding them may also hide columns added later.

### CB-2168 — Word export of large figures is refused or fills with table rows (open)
- **Severity:** `P2` · Pass 3
- **Location:** `crates/engine/src/services/export/ooxml.rs`
- **Evidence:** 16,500 rows with two series pass the 64 MiB limit.
- **Trigger / Impact:** Large figures cannot be exported to Word.
- **Suggested Fix:** Maintainer decision: cap the exact-value table and say so.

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
