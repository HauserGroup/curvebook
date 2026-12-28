# 2026-12-28 · import-fidelity

**Now:** step 3/4 of 6, 7 of 8 known bugs proven, opening draft PR and starting fixes for F1–F6 · updated 20:21 · deadline 00:08
**So far:** guard proven (7 of 8 known bugs caught, zero adaptations; `CB-2115` guard in progress) · 6 found, 0 fixed
**Decisions for you:** none

## Log
- 20:10 Started (`2026-12-28 20:10:05 CET`, established run start `2026-12-28 20:08:48 CET`, deadline `2026-12-29 00:08:48 CET`; `date -d '+4 hours'` = `2026-12-29 00:10:05 CET`).
- 20:10 `origin/main` is `7420bf881296846d882be40c15d106940e8f2a07`. CI run `52337569773` (CI), `52337569752` (Pages), and `52339960857` (Search deploy) are all `success`.
- 20:10 Open `bugfix/run-*` PRs: 1 (`#707`, `bugfix/run-2026-12-28-table-edits`, does not cover `import-fidelity`).
- 20:10 Created worktree `.cb-worktrees/run-2026-12-28` on branch `bugfix/run-2026-12-28-import-fidelity` from `origin/main`.
- 20:16 `pzfx-guard` added 14 `proptest!` properties in `crates/format-pzfx/tests/format_suite/import_fidelity_guard.rs` (1080 LOC, registered in `main.rs`, 0 warnings). Running `cargo test --locked -p curvebook-format-pzfx --test format_suite import_fidelity_guard_` gave 12 passed, 2 failed in 0.01s (compile 2.84s). Found F1 (P1) and F2 (P2); noted unasserted lead in `parse_x_advanced_time_display` (`extract_raw_subcolumn_strings` dropping `Excluded="1"` on `XAdvancedColumn` subcolumn 0).
- 20:17 `format-guard` added 8 `proptest!` properties in `crates/format/tests/format_suite/import_fidelity_guard.rs` (1178 LOC, registered in `main.rs`, 0 warnings). Running `cargo test --locked -p curvebook-format --test format_suite import_fidelity_guard_` gave 7 passed, 1 failed in 0.05s (compile 12.14s). Found F3 (P1).
- 20:17 `xlsx-guard` added 8 `proptest!` properties in `crates/format-xlsx/tests/format_suite/prop_import_fidelity.rs` (1168 LOC, registered in `main.rs`, 0 warnings). Running `cargo test --locked -p curvebook-format-xlsx --test format_suite import_fidelity_guard_` gave 5 passed, 3 failed in 0.01s (cold build 47.29s, repeat 1.88s). Found F4 (P1), F5 (P2), and F6 (P3).
- 20:21 Step 3 proof (`prover`, zero adaptations to guards) caught 7 of 8 known bugs:
  - `2b4a344b1` · `curvebook-format-pzfx`: `running 14 tests` · `FAILED. 6 passed; 8 failed; 0 ignored; 0 measured; 43 filtered out; finished in 0.01s` — **CB-1753 CAUGHT** (`import_fidelity_guard_script_numbers_never_concatenate`: ``cell `1<SUP>0</SUP>` glued into Number(10) (glued=Some(10.0)); warnings=[]``).
  - `5a9cbe622` · `curvebook-format-xlsx`: `running 8 tests` · `FAILED. 4 passed; 4 failed; 0 ignored; 0 measured; 28 filtered out; finished in 0.01s` — **CB-2116 CAUGHT** (`import_fidelity_guard_rich_text_numeric_scripts`: ``numeric-risk script must keep markup `<sup>1</sup>10`, got `110` (joined `110`)``).
  - `4b41010df` · `curvebook-format-pzfx`: `running 14 tests` · `FAILED. 6 passed; 8 failed; 0 ignored; 0 measured; 47 filtered out; finished in 0.01s` — **CB-2037 CAUGHT** (`sep=comma r=0 raw='1.177': expected 1177.0, got 1.177`), **CB-2043 / CB-2044 CAUGHT** (`.pzfx` path: `expected -0.1, got 10.1`, `col1 slot 1: expected -0.1, got 4.1`, `X err median-iqr rev=true slot 1: expected -0.1, got 5.1`).
  - `4b41010df` · `curvebook-format`: `running 8 tests` · `FAILED. 4 passed; 4 failed; 0 ignored; 0 measured; 242 filtered out; finished in 0.02s` — **CB-2037 CAUGHT** (`grouped token '1.000' (neighbor '2,5') imported as 1 (expected 1000) without warning: []`), **CB-2038 CAUGHT** (`survival date_se must warn about dropped end dates: []`), **CB-2039 CAUGHT** (`prism Y(r=0, s=0, x_fmt=y_sd, y_fmt=y_single, missing_x=false): numeric mismatch actual=0.1 expected=-49.7`).
  - **CB-2115** is `untested-crate` (lives in `crates/ui-egui/src/import_state/preview_eval.rs`, fixed in `4b41010df`); `plate-guard` is adding a `ui-egui` guard and `archive-guard` is adding the `.prism` guard in `crates/format-archive`.
  - Exact fix commits located: `CB-1753` -> `1ddf3b12d`; `CB-2115`/`CB-2116` -> `4b41010df`; `CB-2037`/`CB-2038`/`CB-2039`/`CB-2043`/`CB-2044` -> `a15b25938`. Also noted `series_x_and_dotted_date_x` caught missing `day.month` warning on `2b4`/`4b4` (passes on `main`). F1–F6 all reproduced on old commits.
- 20:21 Starting Step 4 (fixing F1–F6) while `plate-guard` and `archive-guard` finish; opening draft PR after push.

## Findings
### F1: `.pzfx` `<Font Super="1">` / `<Font Sub="1">` script digits silently glued into numbers
- Severity: P1 · State: open
- Location: `crates/format-pzfx/src/richtext.rs` (`element_has_nonempty_script_rec`)
- What the user sees: A cell or `<Info>` constant like `1<Font Super="1">0</Font>` is silently imported as `Number(10)` with no warning instead of preserving superscript/subscript separation (sibling of known `.pzfx` superscript bug). `element_has_nonempty_script_rec` only checks `<SUP>`/`<SUB>` tags and ignores `<Font Super="1">`/`Superscript`/`Sub`/`Subscript` attributes even though `apply_font_element_attrs` renders them as `<sup>`/`<sub>`.
- Smallest case: `base_int = 1, base_frac = None, script_val = "0", tag_idx = 2, in_info = false` -> `cell 1<Font Super="1">0</Font> glued into Number(10) (glued=Some(10.0)); warnings=[]`.
- Detected by: `import_fidelity_guard_script_numbers_never_concatenate`.

### F2: `.pzfx` nonzero floating-point underflow silently imports as `0`
- Severity: P2 · State: open
- Location: `crates/format-pzfx/src/import/cell_parse.rs` (`parse_finite_assembled` / `classify_pzfx_numeric_token`)
- What the user sees: A token like `1e-999` is silently imported as `Number(0)` with no warning, whereas overflow (`1e999`) warns and preserves the value as text. The parser filters only `v.is_finite()`.
- Smallest case: `token = "1e-999", ex_attr = false` -> `` `1e-999` silently underflowed to Number(0): [] ``.
- Detected by: `import_fidelity_guard_non_finite_and_malformed_tokens_preserve_and_warn`.

### Unasserted lead (from `pzfx-guard` inspection)
- `parse_x_advanced_time_display` calls `extract_raw_subcolumn_strings` for start dates, dropping `Excluded="1"` on `XAdvancedColumn` subcolumn 0. Not yet reproduced by an active guard assertion.

### F3: CSV `delimiter=','` + `decimal_separator=','` silently splits decimal-comma numbers into extra columns
- Severity: P1 · State: open
- Location: `crates/format-core/src/csv/import.rs:285`
- What the user sees: When importing a CSV with comma delimiter and comma decimal separator (and no `;` or `\t` in the file), unquoted decimal-comma numbers are silently split into extra columns with zero warning. The collision warning only fires when `CsvOptions::detect_delimiter_for_decimal(effective_input, ',') != ','`.
- Smallest case: `vals = [(1, 1), (1, 1)]` (CSV `"A,B\n1,1,2,2\n1,1,2,2"`, `delimiter: ','`, `decimal_separator: ','`, `header_rows: 1`) -> `comma delimiter + decimal comma split 4 columns with no warning: []`.
- Detected by: `import_fidelity_guard_csv_filtered_decimal_comma_conflict`.

### F4: `.xlsx` `extract_xlsx_typed_grid` silently shifts `date1904="1"` date serials by +1462 days
- Severity: P1 · State: open
- Location: `crates/format-xlsx/src/xlsx/targets.rs` (`extract_xlsx_typed_grid`)
- What the user sees: Importing a workbook with `date1904="1"` through `extract_xlsx_typed_grid` silently shifts date serials by +1462 days with no warning because `emit_date_time_column_warning` is never called on that path.
- Smallest case: `date_1904 = true, include_totals = false, uncached = false, date_serial = 40000, num_val = 0.0` -> `shifted date serial 40000 -> 41462 (+1462 days) with NO ImportWarning!`.
- Detected by: `import_fidelity_guard_typed_grid_targets`.

### F5: `.xlsx` rich-text script runs silently flatten non-numeric scripts on numbers
- Severity: P2 · State: open
- Location: `crates/format-xlsx/src/xlsx/script_runs.rs`
- What the user sees: Rich-text cells with non-numeric superscripts/subscripts on numbers (e.g., `10` + superscript `-3`, `2.4` + superscript `a`) are silently flattened into plain text like `"10-3"` or `"2.4a"` with no warning. `script_runs.rs` only preserves `<sup>`/`<sub>` and warns when `parse_numeric_text_cell` accepts the joined text.
- Smallest case: `10` + `<vertAlign val="superscript"/>` `"-3"` (`shared=false`, A2) flattened to `"10-3"` with `warnings: []` (also reproduced for `10<sup>†</sup>`, `10<sup>−3</sup>`, `12.5<sup>-3</sup>`, `10<sup>1,a</sup>`, `2.4<sup>a</sup>`).
- Detected by: `import_fidelity_guard_rich_text_scientific_scripts`.

### F6: `.xlsx` time-only header cells convert raw serials without an `ImportWarning`
- Severity: P3 · State: open
- Location: `crates/format-xlsx/src/xlsx/worksheet.rs` (`emit_date_time_column_warning`)
- What the user sees: Time-only formatted header cells convert raw numeric serials (e.g. `0` -> `00:00`, `0.2778125` -> `06:40:03`) without emitting an `ImportWarning` naming the change. `emit_date_time_column_warning` omits `XlsxDateFormatKind::TimeOnly` for header cells.
- Smallest case: `date_1904 = false, date_serial = 40000, time_seconds = 0, header_is_time = true` -> `time-only header converted raw serial 0 -> 00:00 with NO ImportWarning naming it!`.
- Detected by: `import_fidelity_guard_dates_times_and_epochs`.

## Final report
