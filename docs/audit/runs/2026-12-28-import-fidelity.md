# 2026-12-28 · import-fidelity

**Now:** complete (step 6 of 6) · ended 21:49 · deadline 00:08
**So far:** guard proven (8 of 8 known bugs) · 40 found, 39 fixed, 1 reconciled (F22), 0 left
**Decisions for you:** none (resolved 2026-12-29: **F15** confirmed — keep sequential last-write-wins matching CurveBook's `.prism` exporter; **F35** confirmed & fixed — preserve multi-digit leading-zero integer tokens `^[+-−]?0[0-9]+$` (plus optional `*` exclusion wrapper) as `Text` / inferred `Categorical` on untyped CSV/XLSX `MultipleVariables` columns across new, `replace: true`, `replace: false`, and live-link refresh while keeping `"0"`, `"-0"`, `"0.5"`, `"0,5"`, `"0e3"` numeric and honoring explicit `Continuous` columns).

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
  - `4b41010df` · `curvebook-format`: `running 8 tests` · `FAILED. 4 passed; 4 failed; 0 ignored; 0 measured; 242 filtered out; finished in 0.02s` — **CB-2037 CAUGHT** (`grouped token '1.000' (neighbor '2,5') imported as 1 (expected 1000) without warning: []`), **CB-2038 CAUGHT** (`survival date_se must warn about dropped end dates: []`), **CB-2039 CAUGHT** (`.prism Y(r=0, s=0, x_fmt=y_sd, y_fmt=y_single, missing_x=false): numeric mismatch actual=0.1 expected=-49.7`).
  - **CB-2115** is `untested-crate` (lives in `crates/ui-egui/src/import_state/preview_eval.rs`, fixed in `4b41010df`); `plate-guard` is adding a `ui-egui` guard and `archive-guard` is adding the `.prism` guard in `crates/format-archive`.
  - Exact fix commits located: `CB-1753` -> `1ddf3b12d`; `CB-2115`/`CB-2116` -> `4b41010df`; `CB-2037`/`CB-2038`/`CB-2039`/`CB-2043`/`CB-2044` -> `a15b25938`. Also noted `series_x_and_dotted_date_x` caught missing `day.month` warning on `2b4`/`4b4` (passes on `main`). F1–F6 all reproduced on old commits.
- 20:21 Starting Step 4 (fixing F1–F6) while `plate-guard` and `archive-guard` finish; opening draft PR after push.
- 20:23 Opened draft PR #716 (`https://github.com/HauserGroup/curvebook/pull/716`).
- 20:23 `archive-guard` built 7 deterministic generative tests (`SplitMix64` seed `0x2026_1228_A4C7_1F0D`) in `crates/format-archive/tests/format_suite/import_fidelity_guard.rs` (1,437 LOC, registered in `main.rs`, 0 warnings). Running `cargo test --locked -p curvebook-format-archive --test format_suite import_fidelity_guard_` gave 3 passed, 4 failed in 0.02s (build 4.93s): reproduced F1 & F2 (external `.prism` CSV) and found **F7 (P1)** and **F8 (P2)**.
- 20:23 `prover` proved `curvebook-format-archive` on `.cb-worktrees/proof-2026-12-28-4b4` (`4b41010df`, zero adaptations): `running 7 tests` · `FAILED. 1 passed; 6 failed; 0 ignored; 0 measured; 76 filtered out; finished in 0.01s` — caught **CB-2039** (`x_mode mismatch`), **CB-2043/CB-2044** `.prism` path (`got Number(2.35), expected Empty`), **CB-2038** survival date warning (`expected text time warning, got []`), dotted-date warning, and reproduced F1 & F8.
- 20:23 `xlsx-guard` fixed **F4**, **F5**, and **F6** in `crates/format-xlsx/` (`targets.rs`, `script_runs.rs`, `worksheet.rs`, plus `type_complexity` alias cleanup in `prop_import_fidelity.rs`). Full `cargo test --locked -p curvebook-format-xlsx`: 18 unit passed, 37 `format_suite` passed (8/8 `import_fidelity_guard_*`); `clippy --all-targets -- -D warnings` exit 0, repeat guard 8 passed in 0.04s.
- 20:24 `xlsx-guard` read-only check found **F9 (P2)**: `XlsxCellType::Numeric` in `crates/format-xlsx/src/xlsx/worksheet.rs:365-385` silently underflows `"1e-999"`/`"-1e-999"` to `Cell::number(0.0)`/`-0.0` with zero warning (`t="s"`, `t="inlineStr"`, `t="str"`, and preamble constants are safe). `xlsx-guard` is fixing F9 next.
- 20:24 `pzfx-guard` fixed **F1**, **F2**, and **F10** (`XAdvancedColumn` subcolumn 0 / column / cell `Excluded="1"` silently dropped on start dates in `parse_x_advanced_time_display`) in `crates/format-pzfx/` (`richtext.rs`, `import/cell_parse.rs`, `import/mod.rs`, `tests/format_suite/import_fidelity_guard.rs`). Full `cargo test --locked -p curvebook-format-pzfx`: 14 unit passed, 71 `format_suite` passed; `clippy --all-targets -- -D warnings` exit 0, repeat guard 14/14 passed in 0.01s.
- 20:25 `format-guard` fixed **F3** in `crates/format-core/src/csv/import.rs` (1169 LOC, `detect_decimal_comma_split_columns` + `is_decimal_comma_fragment` + unit test). `cargo test --locked -p curvebook-format-core`: 79 passed; `cargo test --locked -p curvebook-format --test format_suite import_fidelity_guard_csv_`: 3 passed; `clippy --all-targets -- -D warnings` exit 0. Noted sibling API limitation: `import_csv_to_datasheet*` return `Result<DataSheet, FormatError>` with no warning channel.
- 20:26 `format-guard` read-only underflow audit found **F11 (P2)**: shared `parse_import_number` (`crates/doc/src/cell.rs:270-300`) silently underflows `"1e-999"`, `"-1e-999"`, `"1,5e-999"`, `"1e-324"` to `Some(0.0)`/`Some(-0.0)` (CSV/TSV, external `.prism` CSV, and `parse_numeric_text_cell`). `preamble.rs` and HMS parser are safe. `format-guard` is fixing F11 next.
- 20:26 `xlsx-guard` guarded and fixed **F9** in `crates/format-xlsx/src/xlsx/worksheet.rs` (1,143 LOC) + `prop_import_fidelity.rs` (1,236 LOC) with red-first evidence (`bad=1e-999: Number(0.0) != Text("1e-999")`). `cargo test --locked -p curvebook-format-xlsx`: 18 unit passed, 38 `format_suite` passed (9/9 `import_fidelity_guard_*`); `clippy --all-targets -- -D warnings` exit 0.
- 20:26 `archive-guard` fixed **F7** and **F8** in `crates/format-archive/` (`schema_richtext.rs`, `schema_meta.rs`, `import/external.rs`, `analyses/import.rs`, `analyses/transform_cache.rs`, and clippy cleanup in `tests/format_suite/import_fidelity_guard.rs` at 1,475 LOC). `cargo clippy --all-targets -- -D warnings` exit 0; `cargo test --locked -p curvebook-format-archive`: 8 unit passed, 92 `format_suite` passed (7/7 `import_fidelity_guard_*`, including `embedded_pzfx_and_roundtrip_fidelity`).
- 20:29 `plate-guard` added 7 `CB-2115` plate-well import-fidelity guard tests in `crates/ui-egui/tests/ui_shell_suite/import_fidelity_plate.rs` (608 LOC, registered in `main.rs`, 0 warnings). Running `cargo test --locked -p curvebook-ui-egui --test ui_shell_suite import_fidelity_guard_plate_` gave 2 passed, 5 failed in 0.24s (build 1m 06s). Found **F12 (P1)**, **F13 (P1)**, and **F14 (P1)**; `prover` is proving `CB-2115` on `5a9cbe622` and `plate-guard` is fixing F12–F14.
- 20:29 `format-guard` fixed **F11** at the shared seam `crates/doc/src/cell.rs` (`parse_import_number`, 1,081 LOC) + `crates/format/tests/format_suite/import_fidelity_guard.rs` (1,218 LOC) with red-first evidence (`(Number(0.0), Text("1e-999"))`). `cargo test --locked -p curvebook-doc -p curvebook-format-core`: `doc` 124 unit + 113 `doc_suite` + 1 doc-test passed, `format-core` 79 unit passed; `cargo test --locked -p curvebook-format --test format_suite import_fidelity_guard_`: 9/9 passed; `clippy --all-targets -- -D warnings` exit 0.
- 20:30 `prover` proved **CB-2115** on `.cb-worktrees/proof-2026-12-28-5a9` (`5a9cbe622`, zero adaptations): `CARGO_TARGET_DIR=/tmp/cb-run-2026-12-28-proof-5a9 CARGO_INCREMENTAL=0 cargo test --locked -p curvebook-ui-egui --test ui_shell_suite import_fidelity_guard_plate_ -- --nocapture` -> `running 7 tests` · `FAILED. 1 passed; 6 failed; 0 ignored; 0 measured; 753 filtered out; finished in 0.07s` (compile ~2m18s, exit `101`). Isolating test `import_fidelity_guard_plate_reader_flags_and_blank_col1_matrix` (passed on today's code) failed: ``matrix 8x12 Csv None AllBlank: well coordinate mismatch (["A1: got=Some(1002.0) want=None", "A2: got=Some(1003.0) want=Some(1002.0)", ...])``. **All 8 of 8 known bugs in `docs/audit/classes.md` are now proven caught.** (`plate-guard` is verifying F12–F14 fixes.)
- 20:33 `plate-guard` fixed **F12**, **F13**, and **F14** in `crates/ui-egui/src/import_state/` (`preview_infer.rs` 406 LOC, `preview_eval.rs` 808 LOC) + clippy cleanup in `import_fidelity_plate.rs` (602 LOC). `cargo test --locked -p curvebook-ui-egui --lib import_state`: 23/23 passed; `import_separators`: 2/2 passed; `clippy --lib --test ui_shell_suite -- -D warnings` exit 0; `import_fidelity_guard_plate_`: 7/7 passed in 0.05s. Step 4 complete (14/14 fixed); moving to Step 5.
- 20:34 `format-guard` consolidated verification of `curvebook-format` on `c27092dda`: 12 unit + 253 `format_suite` (9/9 `import_fidelity_guard_*`) passed; `clippy --all-targets -- -D warnings` exit 0.
- 20:36 `reviewer` adversarial audit of `git diff origin/main` found **F15–F19** (zero `AGENTS.md` hard-rule violations; `format-pzfx/tests/proptest-regressions/import_fidelity_guard.txt` confirmed valid).
- 20:37 `blind-searcher` (staying strictly blind) found **7 real violations (F20–F26)** across `engine`, `transform`, `format-pzfx`, and `ui-egui`; `transform-fix`, `engine-fix`, `pzfx-guard`, `archive-guard`, `xlsx-guard`, `plate-guard`, and `format-guard` are reproducing/fixing them.
- 20:39 `format-guard` fixed **F16** in `crates/format-core/src/csv/import.rs` (1,191 LOC): `clippy --all-targets -- -D warnings` exit 0, 79/79 `format-core` tests passed.
- 20:39 `archive-guard` (#79) and `xlsx-guard` (#80) reported fixes for **F15/F18 (`format-archive`)** and **F17 (`format-xlsx`)** (awaiting next commit batch).
- 20:39 `archive-guard` (#79) verification: `clippy --all-targets -- -D warnings` exit 0, `curvebook-format-archive` 8 unit + 92 `format_suite` passed (7/7 guards). `xlsx-guard` (#80) verification (red-first `1e-999<sup>-3</sup>` flattened to `1e-999-3`): `clippy --all-targets -- -D warnings` exit 0, `curvebook-format-xlsx` 18 unit + 38 `format_suite` passed (9/9 guards).
- 20:39 `pzfx-guard` (#82) fixed **F25** with red-first evidence (`Number(1.0)` vs `Text("01")` on `MVType=Label`): `preserve_leading_zeros` in `cell_parse.rs` (947 LOC) + `import/mod.rs` (1,198 LOC) + `import_fidelity_guard_mv_leading_zero_ids_preserved_as_text` (1,153 LOC). `clippy --all-targets -- -D warnings` exit 0, `curvebook-format-pzfx` 14 unit + 72 `format_suite` passed (15/15 guards).
- 20:41 `plate-guard` (#85) fixed **F18 (`ui-egui` half)** and **F19** in `crates/ui-egui/` (`preview_eval.rs` 811 LOC, `commit/preview.rs` 619 LOC, `import_state/tests.rs` 705 LOC). `clippy --lib --test ui_shell_suite -- -D warnings` exit 0; `import_state`: 26/26 passed; `import_fidelity_guard_plate_`: 7/7 passed.
- 20:42 `transform-fix` (#87) fixed **F22**, **F23**, and **F24** in `crates/transform/` (`import.rs` 1,718 LOC ≤ 1,743 cap, `import/headers.rs` 64 LOC, `import_tests.rs` 842 LOC, `tidy.rs` 1,060 LOC) with red-first evidence (all 3 failed red: `["Treated", "B"] != ["Control", "Treated"]`, `["Dilution 1", "Dilution 1"] != ["Dilution 1:10", "Dilution 1:100"]`, `Empty/excluded:false != Empty/excluded:true`). `clippy --all-targets -- -D warnings` exit 0; `curvebook-transform`: 106 unit + 184 `transform_suite` + 1 doc-test passed.
- 20:43 `engine-fix` (#92) fixed **F20** and **F21** in `crates/engine/src/cmd/table/import/csv.rs` (706 LOC, down from 713) + `tests/core_suite/data_ingestion_locale_matrix.rs` (1,283 LOC): `replace: true` now routes through `import_csv_sheets_with_filter`, and `is_xy_temporal_x_warning` replaces the blanket `CoercedValue` filter. Red-first verified F20 (`expected dropped asterisk exclusion warning on replace: true import, got: []`); discovered **F27 (P2)** on the 2-column `"Time,Y\n0:01,1,5\n0:02,2,5\n"` fixture (`format-core/src/csv/import.rs:885-895`), now with `format-guard`. Sibling audit clean (minor note: `interchange.rs:521` `keep_link` does not append `extracted.warnings` after `import_xlsx_bytes_with_options`). `clippy --lib --test core_suite -- -D warnings` exit 0; `37 passed` in `core_suite`.
- 20:46 `format-guard` (#96) fixed **F27** in `crates/format-core/src/csv/import.rs` (1,193 LOC ≤ 1,200) + `crates/format/tests/format_suite/import_fidelity_guard.rs` (1,255 LOC) with red-first evidence (`split decimal-comma row "Time,Y\n0:01,1,1\n" emitted no warning`). `clippy --all-targets -- -D warnings` exit 0; `curvebook-format-core` 79/79 passed; `import_fidelity_guard_csv_` 5/5 passed.
- 20:50 `plate-guard` (#101) fixed **F26** in `crates/ui-egui/` (`commit/mod.rs` 379 LOC, `commit/paste.rs` 607 LOC, `wizard_stages/preview.rs` 801 LOC, `import_state/tests.rs` 781 LOC) with red-first evidence (`Reshape commit must record engine/format import warnings onto app.import_warnings (got empty)` and lossy `Empty/excluded:false`, `Empty`, `Text("foo*")/excluded:false`). `clippy --lib --test ui_shell_suite -- -D warnings` exit 0; `import_state import_wizard`: 35/35 passed; `import_fidelity_guard_plate_`: 7/7 passed. All 27 findings fixed; running `cargo xtask ci quick` next.
- 21:02 `format-guard` (#110) fixed `cargo fmt --all`, 11 `xtask brands` hits, and 2 `xtask layers` LOC splits (`import_fidelity_guard_rng.rs` 140 LOC, `format-pzfx/src/import/mod.rs` 1,149 LOC), committed as `26381d99a`. All 13 `ci quick` policy checks passed (`fmt`, `assets`, `brands`, `cleanroom`, `design-tokens`, `i18n`, `ui-commands`, `commands`, `schemas`, `layers`, `secrets`, `licenses`, `telemetry`); `ci quick` exited 1 solely because `actionlint`/`shellcheck` are not installed locally (no workflow/script files modified). Post-cleanup clippy & guard tests passed (`format` 10/10, `format-archive` 7/7, `format-pzfx` 15/15).
- 21:05 Started Round 2 (`reviewer-2`, `blind-searcher-2`, `engine-guard`). `blind-searcher-2` (#116) found **7 concrete violations (F28–F34)** on higher-level import surfaces; `transform-fix-2` is fixing `F29`, `engine-fix-2` is fixing `F30`/`F34`, and `F28`/`F31`/`F32`/`F33` are queued for `ui-egui` after `reviewer-2` reports.
- 21:07 `transform-fix-2` (#121) fixed **F29** in `crates/transform/src/tidy.rs` (1,177 LOC ≤ 1,200) with red-first evidence (`Number(1.0) != Text("001")`). Replaced `parse_finite_with_decimal_sep` with `parse_replicate_number` (`build_replicate_slot_map` + `pivot_tidy_to_mv`) and guarded `parse_exclusion_flag` via `parse_import_number`. `clippy --all-targets -- -D warnings` exit 0; `curvebook-transform`: 107 unit + 184 `transform_suite` + 1 doc-test passed. (Noted untouched raw `parse::<f64>()` sites: `plate.rs:1123`, `archetype_convert/col_grouped_xy.rs:241`.)
- 21:08 `engine-guard` (#124) built end-to-end `Session::execute` import-fidelity guard in `crates/engine/tests/core_suite/import_fidelity_guard.rs` (1,391 LOC, registered in `main.rs`, 0 clippy warnings, 0 bare brand words). `cargo test --locked -p curvebook-engine --test core_suite import_fidelity_guard_`: 5 passed, 1 failed in 0.01s — caught **F35 (P2)** (`table.importCsv` targeting `MultipleVariables` silently strips leading zeros from `"00123"`, `"0007"`, `"0042"`).
- 21:08 `reviewer-2` (#126) reviewed `git diff c27092dda..HEAD` (zero `AGENTS.md` compliance violations, zero second-import tests) and found **F36–F40**; fixes dispatched to `archive-fix-2` (`F36`), `ui-fix-2` (`F28`/`F31`–`F33`/`F37`/`F39`), `format-guard` (`F38`), and `xlsx-fix-2` (`F40`).
- 21:10 `archive-fix-2` (#133) fixed **F36** in `crates/format-archive/src/schema_meta.rs` (720 LOC ≤ 1,200) with red-first evidence (`left: [(0, 2)]`, `right: [(0, 4)]`): refcounted `active: BTreeMap<usize, (bool, usize)>`. `clippy --all-targets -- -D warnings` exit 0; `curvebook-format-archive`: 9 unit + 92 `format_suite` passed.
- 21:10 `engine-fix-2` (#135) reported fixes for **F30** and **F34** (awaiting next commit batch).
- 21:11 `xlsx-fix-2` (#140) fixed **F40** in `crates/format-xlsx/src/xlsx/script_runs.rs` (188 LOC) + `prop_import_fidelity.rs` (1,326 LOC) with red-first evidence (`expected 1,000.5e-999<sup>a</sup>, got Text("1,000.5e-999a")`). `clippy --all-targets -- -D warnings` exit 0; `curvebook-format-xlsx`: 18 unit + 39 `format_suite` passed.
- 21:12 `engine-fix-2` (#135, #142) fixed **F30** (`csv.rs` 852 LOC, red-first: `expected warning naming dropped header row 1 of 2, got warnings=[]`) and **F34** (`tidy.rs` 350 LOC, red-first: `JSON replicate 1.5 with decimal_sep=',': Text("1.5") != Number(1.5)`). `clippy --lib -- -D warnings` exit 0; `cmd::table::import`: 6/6 passed. Audited **F35** and flagged as **Decisions for you #2** (conflicts with explicit RFC-4180 contract in `xlsx_and_delimited.rs:458-470` and `data_ingestion_locale_matrix.rs:1122-1126`; no code modified for F35).
- 21:13 `format-guard` (#144) fixed **F38** in `crates/format-core/src/csv/decimal_comma.rs` (128 LOC, extracted from `import.rs` now 1,140 LOC; `mod.rs` +1) + `crates/format/tests/format_suite/import_fidelity_guard.rs` (1,297 LOC) with red-first evidence (`"Time,Y\n\"0:01\",1,5\n" emitted no decimal-comma warning: []`). `clippy --all-targets -- -D warnings` exit 0 (after clearing `clippy::indexing_slicing`); `format-core` 79/79 passed; `import_fidelity_guard_csv_` 6/6 passed.
- 21:13 `format-guard` (#150) recorded **F35** as a strict expected failure in `crates/engine/tests/core_suite/import_fidelity_guard.rs` (1,394 LOC; fails loudly if F35 changes). `curvebook-engine --test core_suite import_fidelity_guard_`: **6/6 passed** in 0.01s.
- 21:18 `ui-fix-2` (#153) fixed **F28**, **F31**, **F32**, **F33**, **F37** (noting `F37c`: kept `first_col_is_x = false` on `table.paste` into existing `Xy`, confirmed by `transform/src/import.rs:280`), and **F39** in `crates/ui-egui/src/import_state/` (`command_params.rs` 267, `commit/mod.rs` 414, `commit/paste.rs` 708, `commit/preview.rs` 675, `preview_eval.rs` 845, `tests.rs` 1,124 LOC) with red-first evidence for all 6. `clippy` 0 warnings; `ui-egui` lib: 40/40 passed; `import_fidelity_guard_plate_`: 7/7 passed.
- 21:47 `format-guard` (#162, #167) ran full final verification and fixed 4 items found by it: (1) `xtask brands` hit at `crates/engine/tests/core_suite/import_fidelity_guard.rs:1157` (renamed archive guard test to `import_fidelity_guard_archive`); (2) **F22** reconciled to `main`'s `first import == refresh` parity contract (`ColumnEqualsFilter::drop_column` defaults to `true`, guarded by `xlsx_link_refresh::row_match_counts_the_row_title_column_on_refresh`); (3) **F23** `Nested` header fix in `crates/transform/src/import.rs:1666-1685` (preserving `G1`/`G2` group titles for `G1:a`/`G1:b` while keeping `Grouped` `Dilution 1:10`/`Dilution 1:100`); (4) `xtask layers` `[lint-policy]` fix in `crates/ui-egui/src/import_state/commit/paste.rs:423` (replaced `#[allow(clippy::too_many_arguments)]` with `PostParseRestore`). Final verification: **3,335 passed; 0 failed** (`doc` 238, `format` 267, `format-archive` 101, `format-core` 79, `format-pzfx` 86, `format-xlsx` 57, `transform` 292, `engine` 785, `ui-egui` 1,430 + 6 ignored), `clippy` 0 warnings, all 13 `ci quick` policy checks passed (`actionlint`/`shellcheck`/`cargo-deny` not installed locally).
- 21:49 Step 6 complete: committed final fixes (`c7d1819b2`), marked `import-fidelity` as `guarded` in `docs/audit/classes.md` (`7dba122d0`), removed proof worktrees and `/tmp/cb-run-2026-12-28*`, updated draft PR #716, and wrote final report.
- 2026-12-29 Follow-up decisions resolved: **F15** confirmed as sequential last-write-wins (no code change); **F35** fixed across `curvebook-doc` (`is_leading_zero_integer_token`), `curvebook-format-core` (`TabularGridSource` / `assemble_tabular_datasheet` / `CsvGridSource`), `curvebook-format-xlsx` (`styles.rs`, `worksheet.rs`, `merge.rs`, `builder.rs`, `targets.rs`), `curvebook-transform` (`import/literal_reparse.rs`, `import.rs`), `curvebook-engine` (`workbook_source.rs`, `schema.rs`, `multivariate.rs`), and `curvebook-ui-egui` (preview/inline-edit parity), and strict expected-failure carve-out removed from `crates/engine/tests/core_suite/import_fidelity_guard.rs`.

## Findings
### F1: `.pzfx` `<Font Super="1">` / `<Font Sub="1">` script digits silently glued into numbers
- Severity: P1 · State: fixed (shared `font_element_script_attrs` wired into both `element_has_nonempty_script_rec` and `apply_font_element_attrs`; 14/14 guard tests pass, clippy clean)
- Location: `crates/format-pzfx/src/richtext.rs` (`element_has_nonempty_script_rec`)
- What the user sees: A cell or `<Info>` constant like `1<Font Super="1">0</Font>` is silently imported as `Number(10)` with no warning instead of preserving superscript/subscript separation (sibling of known `.pzfx` superscript bug). `element_has_nonempty_script_rec` only checks `<SUP>`/`<SUB>` tags and ignores `<Font Super="1">`/`Superscript`/`Sub`/`Subscript` attributes even though `apply_font_element_attrs` renders them as `<sup>`/`<sub>`.
- Smallest case: `base_int = 1, base_frac = None, script_val = "0", tag_idx = 2, in_info = false` -> `cell 1<Font Super="1">0</Font> glued into Number(10) (glued=Some(10.0)); warnings=[]`.
- Detected by: `import_fidelity_guard_script_numbers_never_concatenate`.

### F2: `.pzfx` nonzero floating-point underflow silently imports as `0`
- Severity: P2 · State: fixed (`mantissa_is_exact_zero` + `parse_finite_no_underflow` applied across all 3 numeric-parse sites in `cell_parse.rs` and `<Info>` constants in `import/mod.rs`; rejects `1e-999`, `-1e-999`, `1,5e-999`, `1e-324` as `MalformedNumeric` with `CoercedValue` warning while preserving `0`, `-0.0`, `0e-999`, and `5e-324`)
- Location: `crates/format-pzfx/src/import/cell_parse.rs` (`parse_finite_assembled` / `classify_pzfx_numeric_token`), `crates/format-pzfx/src/import/mod.rs`
- What the user sees: A token like `1e-999` is silently imported as `Number(0)` with no warning, whereas overflow (`1e999`) warns and preserves the value as text. The parser filters only `v.is_finite()`.
- Smallest case: `token = "1e-999", ex_attr = false` -> `` `1e-999` silently underflowed to Number(0): [] ``.
- Detected by: `import_fidelity_guard_non_finite_and_malformed_tokens_preserve_and_warn`.

### F10: `.pzfx` `XAdvancedColumn` subcolumn 0 / column / cell `Excluded="1"` silently dropped on start dates
- Severity: P2 · State: fixed (`warn_x_advanced_excluded_start_dates` wired into `parse_x_advanced_time_display`, emitting `CoercedValue` warning naming `XAdvancedColumn`, count, and dropped exclusion flag; guard extended in `startenddate_preserves_both_dates_and_exclusions`)
- Location: `crates/format-pzfx/src/import/mod.rs` (`parse_x_advanced_time_display`), `crates/format-pzfx/src/import/cell_parse.rs`
- What the user sees: `Excluded="1"` on `<XAdvancedColumn>`, subcolumn 0, or `<d Excluded="1">` start-date entries was discarded silently because `extract_raw_subcolumn_strings` returns plain `Vec<Vec<String>>` and `XTimeDisplayFormat` stores only formatted labels.
- Note: Promoted from `pzfx-guard` inspection lead; isolated red-first test hit a transient compile error in `curvebook-format-core` while `format-guard` was mid-edit, so red-first was confirmed by code path and passes now in the full suite.

### F3: CSV `delimiter=','` + `decimal_separator=','` silently splits decimal-comma numbers into extra columns
- Severity: P1 · State: fixed (`detect_decimal_comma_split_columns` + `is_decimal_comma_fragment` emit `CoercedValue` naming delimiter/decimal collision and header vs data column counts when `delimiter == ',' && decimal_separator == ','` and an unquoted numeric row overflows `header_cols`, without false positives on quoted decimals or matching column counts; 79/79 `format-core` tests and 3/3 `import_fidelity_guard_csv_` pass, clippy clean)
- Location: `crates/format-core/src/csv/import.rs:285`
- What the user sees: When importing a CSV with comma delimiter and comma decimal separator (and no `;` or `\t` in the file), unquoted decimal-comma numbers are silently split into extra columns with zero warning. The collision warning only fires when `CsvOptions::detect_delimiter_for_decimal(effective_input, ',') != ','`.
- Smallest case: `vals = [(1, 1), (1, 1)]` (CSV `"A,B\n1,1,2,2\n1,1,2,2"`, `delimiter: ','`, `decimal_separator: ','`, `header_rows: 1`) -> `comma delimiter + decimal comma split 4 columns with no warning: []`.
- Sibling audit note: `import_csv_sheets_with_filter` is the sole CSV importer in `format-core` carrying `warnings: Vec<ImportWarning>`. `import_csv_to_datasheet`, `import_csv_to_datasheet_with_x_mode`, and `import_csv_to_datasheet_with_budget` return `Result<DataSheet, FormatError>` with no warning channel (changing their public signature would be a breaking API decision).
- Detected by: `import_fidelity_guard_csv_filtered_decimal_comma_conflict`.

### F4: `.xlsx` `extract_xlsx_typed_grid` silently shifts `date1904="1"` date serials by +1462 days
- Severity: P1 · State: fixed (`extract_xlsx_typed_grid` now calls `emit_date_time_column_warning` before `has_row_titles` strips col 0; 8/8 `import_fidelity_guard_*` pass, clippy clean)
- Location: `crates/format-xlsx/src/xlsx/targets.rs` (`extract_xlsx_typed_grid`)
- What the user sees: Importing a workbook with `date1904="1"` through `extract_xlsx_typed_grid` silently shifts date serials by +1462 days with no warning because `emit_date_time_column_warning` is never called on that path.
- Smallest case: `date_1904 = true, include_totals = false, uncached = false, date_serial = 40000, num_val = 0.0` -> `shifted date serial 40000 -> 41462 (+1462 days) with NO ImportWarning!`.
- Detected by: `import_fidelity_guard_typed_grid_targets`.

### F5: `.xlsx` rich-text script runs silently flatten non-numeric scripts on numbers
- Severity: P2 · State: fixed (`scripted_number_markup` preserves `<sup>`/`<sub>` and warns when either joined text or any non-blank unscripted segment parses as a number, keeping plain text like `H2O` unchanged)
- Location: `crates/format-xlsx/src/xlsx/script_runs.rs`
- What the user sees: Rich-text cells with non-numeric superscripts/subscripts on numbers (e.g., `10` + superscript `-3`, `2.4` + superscript `a`) are silently flattened into plain text like `"10-3"` or `"2.4a"` with no warning. `script_runs.rs` only preserves `<sup>`/`<sub>` and warns when `parse_numeric_text_cell` accepts the joined text.
- Smallest case: `10` + `<vertAlign val="superscript"/>` `"-3"` (`shared=false`, A2) flattened to `"10-3"` with `warnings: []` (also reproduced for `10<sup>†</sup>`, `10<sup>−3</sup>`, `12.5<sup>-3</sup>`, `10<sup>1,a</sup>`, `2.4<sup>a</sup>`).
- Detected by: `import_fidelity_guard_rich_text_scientific_scripts`.

### F6: `.xlsx` time-only header cells convert raw serials without an `ImportWarning`
- Severity: P3 · State: fixed (`emit_date_time_column_warning` now tracks `header_time_cols` and emits `CoercedValue` naming the formatted Excel time header cells; no existing test conflicted)
- Location: `crates/format-xlsx/src/xlsx/worksheet.rs` (`emit_date_time_column_warning`)
- What the user sees: Time-only formatted header cells convert raw numeric serials (e.g. `0` -> `00:00`, `0.2778125` -> `06:40:03`) without emitting an `ImportWarning` naming the change. `emit_date_time_column_warning` omits `XlsxDateFormatKind::TimeOnly` for header cells.
- Smallest case: `date_1904 = false, date_serial = 40000, time_seconds = 0, header_is_time = true` -> `time-only header converted raw serial 0 -> 00:00 with NO ImportWarning naming it!`.
- Detected by: `import_fidelity_guard_dates_times_and_epochs`.

### F7: `.prism` `VariableDataSet` `cellAttributes` without `"NUMERIC"` silently flip numeric cells to `Text`
- Severity: P1 · State: fixed (`parse_external_replicate` now tracks `explicit_numeric_intervals` and computes `text_rows = subtract_row_sets(non_numeric, explicit_numeric)` in `O(N + M)` so overlapping non-`NUMERIC` entries like `EXCLUDED` keep explicitly numeric rows as `Number` while disjoint text overrides stay `Text`; unit test + 7/7 guard tests pass, clippy clean)
- Location: `crates/format-archive/src/schema_meta.rs:304` (`parse_external_replicate`)
- What the user sees: Any `cellAttributes` entry lacking `"NUMERIC"` (e.g., `EXCLUDED`, `SCI_NOTATION`, `BOLD`, `SECTION_TITLE`) silently flips a `commonAttributes: ["NUMERIC"]` `VariableDataSet` cell from `Number` to `Text` with zero warning, even when another entry explicitly marks those rows `"NUMERIC"`.
- Smallest case: `seed=0x20261228a4c71f0d mv_case=0 rows=5 v0_attrs=[Object {"attributes": Array [String("EXCLUDED")], "rows": String("1,3")}, Object {"attributes": Array [String("NUMERIC")], "rows": String("0~4")}] v0[1]: value kind mismatch: got Text("35.4968"), expected Number(35.4968)`.
- Detected by: `import_fidelity_guard_external_all_archetypes_and_x_drops`.

### F8: `.prism` `<Info>` constants and external CSV silently underflow `1e-999` to `Number(0.0)`
- Severity: P2 · State: fixed (added shared `is_nonzero_underflow_token` in `schema_richtext.rs` and guarded `is_lossless_info_number_text`, `parse_external_cell_token`, `analyses/import.rs::parse_result_cell_token`, and `analyses/transform_cache.rs::parse_opt_f64`; 92/92 `format_suite` and 8/8 unit pass, clippy clean)
- Location: `crates/format-archive/src/import/external.rs:1132-1145` (`is_lossless_info_number_text`), `crates/format-archive/src/schema_richtext.rs`, `crates/format-archive/src/analyses/{import,transform_cache}.rs`
- What the user sees: Nonzero underflowing scientific strings like `1e-999` silently collapse to `Number(0.0)` with zero warning in both `.prism` `<Info>` constants and external `.prism` CSV cells. `is_lossless_info_number_text` only checks `is_finite`, leading `+`/`0`, and `sig_digits <= 15`.
- Smallest case: `seed=0x20261228a4c71f0d: info constant 1e-999 silently underflowed to Number(0.0) with warnings []` (and external `.prism` CSV: `1e-999 silently underflowed to Number(0.0) with warnings []`).
- Detected by: `import_fidelity_guard_external_rich_text_headers_notes_and_info`, `import_fidelity_guard_external_csv_special_tokens`.

### F9: `.xlsx` `XlsxCellType::Numeric` silently underflows `"1e-999"` / `"-1e-999"` to `Number(0.0)` / `-0.0`
- Severity: P2 · State: fixed (added `parse_finite_no_underflow` in `worksheet.rs`, keeping exact zeros and subnormals like `5e-324` as `Cell::number` while keeping nonzero underflow verbatim as `Cell::text` with `CoercedValue` warning; red-first verified with `import_fidelity_guard_numeric_underflow_and_exact_zeros`, 9/9 guard tests and 38/38 `format_suite` pass, clippy clean)
- Location: `crates/format-xlsx/src/xlsx/worksheet.rs:365-385`
- What the user sees: In `XlsxCellType::Numeric` (`t` omitted or `t="n"`), `raw.parse::<f64>()` returns `Ok(0.0)`/`Ok(-0.0)` for `"1e-999"`/`"-1e-999"`, passing `v.is_finite()` and skipping `ws.coerced_numeric_cells` with zero warning (sibling of F2 and F8). String cells (`t="s"`, `t="inlineStr"`, `t="str"`) and preamble constants are safe.
- Detected by: `import_fidelity_guard_numeric_underflow_and_exact_zeros` (red-first: `bad=1e-999: Number(0.0) != Text("1e-999")`).

### F11: Shared `parse_import_number` silently underflows nonzero scientific tokens to `Some(0.0)`
- Severity: P2 · State: fixed (added `parse_finite_no_underflow` to both ASCII fast path and normalized path of `parse_import_number`; rejects non-finite overflow and nonzero underflow while keeping exact zeros and `5e-324`; red-first verified, 9/9 `curvebook-format` guards and full `doc`/`format-core` suites pass, clippy clean)
- Location: `crates/doc/src/cell.rs:270-300` (`parse_import_number`)
- What the user sees: CSV/TSV cells (via `format-core/src/csv/mod.rs:493,523`) and callers of `parse_import_number` / `parse_numeric_text_cell` silently collapse `"1e-999"`, `"-1e-999"`, `"1,5e-999"`, and `"1e-324"` to `Some(0.0)`/`Some(-0.0)` because both the ASCII fast path and normalized path check only `is_finite()`.
- Detected by: `import_fidelity_guard_csv_underflow_and_exact_zeros` (red-first: `(Number(0.0), Text("1e-999"))`).

### F12: `preview_mv_table` silently drops `row_titles` when `has_row_titles = true`
- Severity: P1 · State: fixed (`preview_mv_table` now emits `"Row Title"` header and prepends `t.row_titles[r]` when `t.row_titles_expanded || t.row_titles.iter().any(|s| !s.trim().is_empty())`, matching `preview_xy_table`/`preview_survival_table`/`preview_nested_table`; 7/7 plate guard tests pass, clippy clean)
- Location: `crates/ui-egui/src/import_state/preview_infer.rs:175`
- What the user sees: When `has_row_titles = true` and a table is inferred as `MultipleVariables`, `preview_mv_table` drops the `"Row Title"` column (`total_cols=12 != expected 13`, `has_rt_col` becomes `false`), causing column header `1,2` to import as well `A1=1.0, A2=2.0` and shifting `B2=2002.0` down to `C2`.
- Smallest case: `",1,2\n1,SAT,\n2,SAT,2002\n"` (`has_row_titles=true, header_rows=0`).
- Detected by: `import_fidelity_guard_plate_preview_preserves_row_titles_with_text_wells`, `import_fidelity_guard_plate_random_delimited_previews_preserve_alignment`, `import_fidelity_guard_plate_random_delimited_plates_preserve_well_coordinates`.

### F13: Mixed reader flags in column 1 of an unlabelled plate shift every well left by 1
- Severity: P1 · State: fixed (`headers_are_sequential_1_to_n(headers)` in `first_column_holds_row_labels` returns `false` when explicit headers start at index 0 with `1..=N` even if col 0 holds mixed reader flags like `OVRFLW`/`SAT`/`ND`/`LOW`; 7/7 plate guard tests pass, clippy clean)
- Location: `crates/ui-egui/src/import_state/preview_eval.rs:720` (`first_column_holds_row_labels`)
- What the user sees: An unlabelled 96-well plate with header `1,2,...,12` and mixed reader flags (`OVRFLW`, `SAT`, `ND`, `LOW`, ...) in column 1 shifts every well left by 1 (`A1` gets `102.0` instead of staying empty). `first_column_holds_row_labels` returns `labels.any(|label| label != first)` even when `width == 12` and headers start at `"1"`.
- Detected by: `import_fidelity_guard_plate_mixed_reader_flags_keep_unlabelled_wells_in_place`.

### F14: Numeric-like row labels (`1..8`) with `"Row,1..12"` header promote 96-well plate to 384-well
- Severity: P1 · State: fixed (`headers_are_sequential_1_to_n(headers)` in `first_column_holds_row_labels` returns `true` when explicit headers start at index 1 like `["Row", "1", "2", ...]` even when col 0 holds numeric-like row labels `1..8`/`1..16`; 7/7 plate guard tests pass, clippy clean)
- Location: `crates/ui-egui/src/import_state/preview_eval.rs:706`
- What the user sees: A 13-column plate with explicit `"Row,1,2,...,12"` header (`header_rows=1, has_row_titles=false`) and numeric-like row labels `1..8` is promoted to 384-well and places row label `"1"` into well `A1`.
- Detected by: `import_fidelity_guard_plate_numeric_row_labels_with_row_header_not_shifted`.

### F15: `.prism` `VariableDataSet` `cellAttributes` `subtract_row_sets` regression and disjoint lone flags
- Severity: P1 · State: fixed (replaced `subtract_row_sets` with `O(R log R)` last-write-wins sweep line `resolve_last_write_wins_text_rows`; matches CurveBook's exporter wire contract where lone `["EXCLUDED"]` encodes excluded numeric-looking text and `["NUMERIC","EXCLUDED"]` encodes excluded numbers; overlapping later `[]` stays text and later `["NUMERIC"]` stays numeric; 100/100 `format-archive` tests pass, clippy clean; maintainer decision 2026-12-29 confirmed keeping sequential last-write-wins)
- Location: `crates/format-archive/src/schema_meta.rs:303-338` (678 LOC)
- What the user sees: Because `subtract_row_sets` unconditionally lets any `explicit_numeric` interval beat any `non_numeric` interval regardless of entry order, `[{"rows":"0~4","attributes":["NUMERIC"]},{"rows":"2","attributes":[]}]` silently flips row 2 (`"123"`) to `Number(123.0)`. Conversely, a lone non-overlapping `{"rows":"2","attributes":["EXCLUDED"]}` (no `NUMERIC` entry) silently flips row 2 (`"12.5"`) to `Text("12.5")`.
- Detected by: `reviewer` (#68).

### F16: CSV `detect_decimal_comma_split_columns` missed Unicode minus, mixed quoted, and headerless splits
- Severity: P2 · State: fixed (`is_decimal_comma_fragment` now strips `['-', '+', '\u{2212}']`; mixed quoted + unquoted rows count quoted numeric cells via `parse_import_number`; headerless rows warn when all non-empty rows are even-length unquoted numeric pairs; 79/79 `format-core` tests pass, clippy clean)
- Location: `crates/format-core/src/csv/import.rs:866-901` (1,191 LOC)
- Smallest cases: `"1,5,2,5\n3,5,4,5\n"` (`header_rows: 0`); `"A,B\n\u{2212}1,5,\u{2212}2,5\n"`; `"A,B\n\"1,5\",2,5\n"`.
- Detected by: `reviewer` (#68).

### F17: `.xlsx` `scripted_number_markup` flattens underflowing/overflowing scientific bases (`F5` × `F11`)
- Severity: P2 · State: fixed (added `is_scientific_number_literal` in `script_runs.rs` covering `1e-999`, `-1e-999`, `1,5e-999`, `1e400`, `−2.5E+500`; non-standalone prose/units left unchanged per existing `H2O` contract; red-first verified, 9/9 guards and 56/56 `format-xlsx` tests pass, clippy clean)
- Location: `crates/format-xlsx/src/xlsx/script_runs.rs:75-101` (152 LOC)
- What the user sees: After `F11`, `parse_numeric_text_cell("1e-999")` and `"1e400"` return `None`, so `1e-999<sup>a</sup>` and `1e400<sup>a</sup>` flatten to `"1e-999a"` / `"1e400a"` with zero warning.
- Detected by: `reviewer` (#68).

### F18: Sibling `parse::<f64>()` underflow gaps and `parse_external_cell_token` dropping `excluded`
- Severity: P2 · State: fixed (`external.rs` preserves `cell.excluded`; `parse_plate_cell_opt` and `parse_row_predicate_threshold` now reuse `curvebook_doc::parse_import_number`; `transform_cache.rs:122` intentionally keeps unrepresentable cache entries as `None`; unit tests + 26/26 `import_state` pass, clippy clean)
- Locations: `crates/format-archive/src/import/external.rs:698-706`, `crates/ui-egui/src/import_state/preview_eval.rs:802,805` (`parse_plate_cell_opt`), `crates/ui-egui/src/import_state/commit/preview.rs:501` (`parse_row_predicate_threshold`), `crates/format-archive/src/analyses/transform_cache.rs:122`
- What the user sees: Under comma-decimal locale, `parse_plate_cell_opt("1e-999")` hits bare `.parse::<f64>()` and returns `Some(0.0)`; `parse_row_predicate_threshold("1e-999")` silently returns `Some(0.0)`; `parse_external_cell_token` discarded `cell.excluded` when returning `Cell::text(...)`.
- Detected by: `reviewer` (#68).

### F19: `headers_are_sequential_1_to_n` ignores row-width mismatches
- Severity: P3 · State: fixed (`first_column_holds_row_labels` now requires `width == table.headers.len()` in both `labeled_after_col0` and `headers_are_sequential_1_to_n(&table.headers)`; unit test `first_column_holds_row_labels_respects_row_width_mismatches` + 7/7 plate guards pass, clippy clean)
- Location: `crates/ui-egui/src/import_state/preview_eval.rs:715-724` (811 LOC)
- What the user sees: When `table.headers` is `["1",..,"12"]` (len 12) while data rows have 13 cols (`["A","101",..,"112"]`), `"A"` is treated as well `A1` and every well shifts right by 1; conversely `["Row","1",..,"12"]` with 12-col rows returns `true`.
- Detected by: `reviewer` (#68).

### F20: `table.importCsv` (`replace: true`, no `filter`, `extract_preamble_info: false`) drops all warnings and skips decimal-comma-split detection
- Severity: P1 · State: fixed (`import_into_existing_sheet` now always routes through `import_csv_sheets_with_filter`, preserving dropped asterisk-exclusion warnings and decimal-comma clash warnings; removed unused `import_csv_to_datasheet` import; red-first verified, 37/37 `core_suite` tests pass, clippy clean)
- Location: `crates/engine/src/cmd/table/import/csv.rs:293-312` (706 LOC), `crates/format-core/src/csv/import.rs:634-645`
- What the user sees: `import_csv_to_datasheet` discards warnings and `table.importCsv` hardcodes `warnings = Vec::new()`. `5.3*`/`n/d*` on `MultipleVariables` become active text with `warnings: []`, and `A,B\n1,5,2,5\n` splits into 4 columns with no warning.
- Detected by: `blind-searcher` (#73).

### F21: `table.importCsv` suppresses all `CoercedValue` warnings when `convert_x_time_unit` is set
- Severity: P1 · State: fixed (replaced blanket `CoercedValue` filter in both `replace: true` and new-sheet branches with narrow `is_xy_temporal_x_warning`; verified on 3-column `"Time,Y,Z\n0:01,1,5,2,5\n2024-01-05,3,5,4,5\n"`; 37/37 `core_suite` tests pass, clippy clean; note 2-column repro also hit **F27** in `format-core`)
- Location: `crates/engine/src/cmd/table/import/csv.rs:305-309,651-656` (706 LOC)
- What the user sees: `.filter(|w| convert_unit.is_none() || w.kind != ImportWarningKind::CoercedValue)` drops unrelated warnings such as decimal-comma-split `CoercedValue`.
- Detected by: `blind-searcher` (#73).

### F22: Live `.xlsx` link with `has_row_titles: true` and `row_match: { column: 0, drop_column: true }` double-removes column 0
- Severity: P1 · State: reconciled / reverted (`ColumnEqualsFilter::drop_column` defaults to `true` per `crates/doc/src/link_types.rs:224-233`, and on `origin/main` both first import (`format-core`) and refresh (`transform/src/import.rs`) drop col 0 during `row_match` and promote the new col 0 to `row_titles`; guarded by existing `xlsx_link_refresh::row_match_counts_the_row_title_column_on_refresh`. Reverted line 791 to `if prepended_row_titles` to preserve `first import == refresh` parity while keeping empty-`row_titles` safe; updated `import_tests.rs:725-740` Case 1 to assert `main` parity)
- Location: `crates/transform/src/import.rs:777-796` (1,735 LOC ≤ 1,743 baseline cap)
- What the user sees: Row `["BatchA", 10, 20]` loses `Control` header and shifts data left (`row_titles = ["10"]`, `Control = 20`) — intentionally matching first-import behavior on `origin/main`.
- Detected by: `blind-searcher` (#73); reconciled during final `core_suite` verification (#167).

### F23: Live `.xlsx` links (`import_layout: true`) unconditionally truncate column headers at `:`
- Severity: P1 · State: fixed (`validate_propagated_headers` uses `headers::strip_known_subcolumn_suffix` for non-Nested tables, and for `TableArchetype::Nested` strips `base_t:` when a group's `subcolumn_titles` (len ≥ 2, containing distinct entries) share prefix `base_t:`; preserves `Grouped` `"Dilution 1:10"`/`"Dilution 1:100"` AND `Nested` `"G1"`/`"G2"`; red-first verified, `xlsx_link_refresh` passes untouched, 292/292 `transform` and 785/785 `engine` pass, clippy clean; follow-up note: hoist helper into `curvebook-doc` to deduplicate)
- Location: `crates/transform/src/import.rs:1666-1685`, `crates/transform/src/import/headers.rs` (64 LOC)
- What the user sees: Headers `["Dilution 1:10", "Dilution 1:10", "Dilution 1:100", "Dilution 1:100"]` are both truncated to `"Dilution 1"` with no warning instead of using `strip_known_subcolumn_suffix`.
- Detected by: `blind-searcher` (#73).

### F24: `pivot_tidy_long_to_datasheet` silently drops `excluded` on `*`-marked missing tokens
- Severity: P2 · State: fixed (`parse_tidy_cell` now returns `Cell { value: CellValue::Empty, excluded }` matching `crates/doc/src/delimited.rs:581-589`; red-first verified: `row 1 (NA*): excluded: false != true`; 291/291 `transform` tests pass, clippy clean)
- Location: `crates/transform/src/tidy.rs:247-258` (1,060 LOC)
- What the user sees: `NA*`, `*`, `N/A*`, `NULL*`, `NaN*` become `Cell { value: Empty, excluded: false }` with no warning (unlike `crates/doc/src/delimited.rs:581-589`).
- Detected by: `blind-searcher` (#73).

### F25: `.pzfx` `MultipleVariables` coerces `MVType="Label"`/`"Categorical"` leading-zero IDs to numbers
- Severity: P2 · State: fixed (`preserve_leading_zeros` in `CellParseOptions`, enabled for `VariableRole::Label | VariableRole::Categorical`, reuses `has_redundant_leading_zero`; red-first verified with `import_fidelity_guard_mv_leading_zero_ids_preserved_as_text`, 15/15 guards and 86/86 `format-pzfx` tests pass, clippy clean)
- Location: `crates/format-pzfx/src/import/mod.rs:958-965` (1,198 LOC), `crates/format-pzfx/src/import/cell_parse.rs:592-625` (947 LOC)
- What the user sees: `"007"` and `"0012"` under `MVType="Label"` lose leading zeros and import as `Number(7.0)` / `Number(12.0)` with no warning.
- Detected by: `blind-searcher` (#73).

### F26: UI wizard/reshape commits drop `outcome.warnings` and re-serialize cells lossily
- Severity: P2 · State: fixed (wired `record_import_warnings_with_modal(..., false)` onto all 3 `commit_wizard_inner` branches and all 8 `commit/paste.rs` branches; replaced duplicated lossy formatters with shared `encode_delimited_cell_field` + `serialize_delimited_rows` encoding excluded empties as `"*"`, excluded text via `encode_quoted_excluded_text`, and active `"NA"`/starred/special text via quoting/escaping; red-first verified, 35/35 `import_state`/`import_wizard` and 7/7 plate guards pass, clippy clean)
- Location: `crates/ui-egui/src/import_state/commit/mod.rs:218-355` (379 LOC), `commit/paste.rs:442-455` (607 LOC), `egui_shell/import_wizard/wizard_stages/preview.rs:726-749` (801 LOC), `import_state/tests.rs` (781 LOC)
- What the user sees: `ImportCommitMode::Wizard` and `ImportCommitMode::Reshape` never call `record_import_warnings*`; excluded empty cells serialize as `""`, unquoted `"NA"` re-parses as `Empty`, and excluded `"foo*"` loses its literal `*`.
- Detected by: `blind-searcher` (#73).

### F27: CSV `detect_decimal_comma_split_columns` misses split numeric column beside non-numeric X column
- Severity: P2 · State: fixed (`leading_labels` counted so `unquoted >= 2 && leading_labels + unquoted + quoted > header_cols`; catches `"Time,Y\n0:01,1,5\n0:02,2,5\n"` and multi-label prefixes while keeping trailing notes and quoted `"1,5"` silent; red-first verified with `import_fidelity_guard_csv_decimal_comma_with_leading_label_column`, 79/79 `format-core` and 5/5 `import_fidelity_guard_csv_` pass, clippy clean)
- Location: `crates/format-core/src/csv/import.rs:885-895` (1,193 LOC)
- What the user sees: `"Time,Y\n0:01,1,5\n0:02,2,5\n"` with `delimiter: ','`, `decimal_separator: ','`, `header_rows: 1` emits zero warning because `"0:01"` is non-numeric so `unquoted + quoted == 2 == header_cols` despite `row.len() == 3 > header_cols == 2`.
- Detected by: `engine-fix` (#92) verifying `blind-searcher`'s 2-column F21 repro.

### F28: UI reshape/paste commit silently drops exclusion flags when `parse_asterisk_exclusions == false`
- Severity: P1 · State: fixed (passed `filter.parse_asterisk_exclusions` to `table.paste`/`table.importCsv` and generalized `restore_unexcluded_asterisk_cells` -> `restore_post_parse_cells` restoring `excluded: true` via `table.excludeCells` while keeping active `"foo*"` active; red-first verified, 40/40 lib tests pass, clippy clean)
- Location: `crates/ui-egui/src/import_state/commit/paste.rs:150,219,492-520` (708 LOC)
- What the user sees: Cells marked `excluded = true` in preview by `exclude_predicate`, `filter_pattern`, or upstream `excluded: true` serialize without `*` or `[excluded]:` when `preserve_asterisk == false`, committing silently as active (`excluded: false`) with zero warning.
- Detected by: `blind-searcher-2` (#116).

### F29: Tidy-to-`MultipleVariables` pivot silently coerces `replicate_col` IDs to numbers
- Severity: P1 · State: fixed (`parse_replicate_number` + `count_significant_digits` applied in both `pivot_tidy_to_mv` and `build_replicate_slot_map`; rejects leading zeros, `>15` sig digits, opposite-locale/mixed separators, ambiguous 3-digit single-comma tokens, and nonzero underflow via `parse_import_number`; `parse_exclusion_flag` also switched to `parse_import_number`; red-first verified: `Number(1.0) != Text("001")`, 292/292 `transform` tests pass, clippy clean)
- Location: `crates/transform/src/tidy.rs:275,456-463,793,869` (1,177 LOC ≤ 1,200)
- What the user sees: `pivot_tidy_to_mv` calls `parse_finite_with_decimal_sep` and unconditionally stores `Cell::number(n)`, stripping leading zeros (`"001"` -> `1.0`), losing precision on `>53`-bit IDs (`"00012345678901234567"`), and coercing `"1,000"` -> `1.0` / `"1.2"` -> `1.2` under `decimal_sep = ','` with zero warning.
- Detected by: `blind-searcher-2` (#116).

### F30: Existing-sheet `table.importCsv` drops top `header_rows - 1` rows for `header_rows >= 2`
- Severity: P2 · State: fixed (`format_dropped_header_rows_warning` added in `csv.rs`; emits `IgnoredSection` warning naming dropped count and 1-based row number(s) across both `replace: true, link: true` and `replace: false` since `LinkSource::ExternalDelimitedFile` / `ImportPlacementSpec` support a single header row; red-first verified, 6/6 `cmd::table::import` pass, clippy clean)
- Location: `crates/engine/src/cmd/table/import/csv.rs:185-202,253-262,402-408` (852 LOC)
- What the user sees: `configure_header_placement_for_pipeline` shifts `row_window` by `header_rows.saturating_sub(1)` instead of merging rows on `replace: true, link: true` or `replace: false`, silently dropping row 0 (`GroupA`/`GroupB`) with zero warning.
- Detected by: `blind-searcher-2` (#116).

### F31: Tidy pivot fast path routes `header_rows >= 2` into `table.importTidyLong` (hardcoded `header_rows: 1`)
- Severity: P2 · State: fixed (`is_fast_path_tidy_pivot` now requires `state.header_rows == 1`, empty `missing_sentinels`/`row_match`/`filter.filter_pattern`, and matching `x_col`/`replicate_col`/`excluded_col` buffers; `compute_tidy_pivot_preview` merges `header_rows > 1` via `collapse_merged_header_rows`; red-first verified, 40/40 lib tests pass, clippy clean)
- Location: `crates/ui-egui/src/import_state/commit/paste.rs:48-69` (708 LOC), `commit/preview.rs` (675 LOC)
- What the user sees: `is_fast_path_tidy_pivot` checks `state.header_rows > 0` instead of `== 1` (and ignores `x_col`/`replicate_col`/`excluded_col` text buffers), importing header row 1 as a data row with zero warning.
- Detected by: `blind-searcher-2` (#116).

### F32: `filter.missing_sentinels` and `filter.filter_pattern` silently cleared on non-live CSV/paste commits
- Severity: P2 · State: fixed (`parse_preview_cell_with_sentinels` honors custom `missing_sentinels` in both `try_preview_grid` and `compute_reshape_preview`; `apply_filter_and_placement_to_grid` combines both `filter_pattern` fields; `ignored_non_live_filter_warnings` warns explicitly on non-live commits that cannot honor them; red-first verified, 40/40 lib tests pass, clippy clean)
- Location: `crates/ui-egui/src/import_state/command_params.rs` (267 LOC), `commit/mod.rs` (414 LOC), `commit/paste.rs` (708 LOC), `commit/preview.rs` (675 LOC), `preview_eval.rs` (845 LOC)
- What the user sees: Commit builders clear `missing_sentinels` and `filter_pattern` before `table.importCsv`/`table.paste`, and `preview_eval.rs` ignores custom sentinels (`"BDL"` stays text, pattern-matched cells stay active) with zero warning.
- Detected by: `blind-searcher-2` (#116).

### F33: Silent filter drops and preview-vs-commit mismatches in reshape/tidy preview
- Severity: P2 · State: fixed (misspelled/missing `x_col`/`replicate_col`/`excluded_col` now set `validation_error`; `compute_tidy_pivot_preview` preserves `col_window` and `unstack_group_column`; `apply_filter_and_placement_to_grid` applies `state.filter.row_match` and uses `wrap_grid_rows_preserving_interior_blanks`; red-first verified, 40/40 lib tests pass, clippy clean)
- Location: `crates/ui-egui/src/import_state/commit/preview.rs:232-238,269-272,314-399` (675 LOC)
- What the user sees: Misspelled/missing `x_col`/`replicate_col`/`excluded_col` silently become `None`; `compute_tidy_pivot_preview` clears `col_window`/`unstack_group_column`; `apply_filter_and_placement_to_grid` omits `row_match` and wraps blank lines instead of dropping them. Zero warning emitted.
- Detected by: `blind-searcher-2` (#116).

### F34: JSON numbers in `table.importTidyLong` `rows` formatted with `.` even when `decimal_sep: ","`
- Severity: P3 · State: fixed (`json_scalar_to_string(val, decimal_sep)` now formats JSON `Value::Number` scalars using `decimal_sep` while leaving `Value::String` scalars untouched; red-first verified on `MultipleVariables` `replicate_col` (`Text("1.5") != Number(1.5)`), 6/6 `cmd::table::import` pass, clippy clean)
- Location: `crates/engine/src/cmd/table/import/tidy.rs:95-106,133-139` (350 LOC)
- What the user sees: `json_scalar_to_string` emits `"1.5"` / `"1.234"`, which `pivot_tidy_long_to_datasheet_with_warnings` parses under `decimal_sep = ','`, turning `1.5` into `Text("1.5")` and `1.234` into `Number(1234.0)` with zero warning.
- Detected by: `blind-searcher-2` (#116).

### F35: `table.importCsv` targeting `MultipleVariables` strips leading zeros from text IDs
- Severity: P2 · State: fixed (maintainer decision 2026-12-29: added shared `curvebook_doc::is_leading_zero_integer_token` matching `^[+-−]?0[0-9]+$` with optional `*` wrapper while keeping `"0"`, `"-0"`, `"0.5"`, `"0,5"`, and `"0e3"` numeric; wired into `format-core` (`import_common.rs`, `csv/import.rs`), `format-xlsx` (`styles.rs`, `worksheet.rs`, `merge.rs`, `builder.rs`, `targets.rs`), `transform` (`import/literal_reparse.rs`, `import.rs`), `engine` (`workbook_source.rs`, `schema.rs`, `multivariate.rs`), and `ui-egui` preview/inline-edit so untyped CSV/XLSX `MultipleVariables` columns preserve leading-zero IDs as `Text` and infer `Categorical` across new, `replace: true`, `replace: false`, and live-link refresh while honoring explicit `Continuous` columns; removed strict expected-failure carve-out in `crates/engine/tests/core_suite/import_fidelity_guard.rs` and added XLSX leading-zero MV coverage + MV pinning in `crates/format/tests/format_suite/xlsx_and_delimited.rs`)
- Location: `crates/doc/src/cell.rs`, `crates/format-core/src/import_common.rs`, `crates/format-core/src/csv/import.rs`, `crates/format-xlsx/src/xlsx/`, `crates/transform/src/import/literal_reparse.rs`, `crates/engine/src/cmd/table/`
- What the user sees: `"SampleID,Value\n00123,12.5\n0007,25.0\n0042,37.5*\n"` previously coerced `"00123"` -> `Number(123.0)`, `"0007"` -> `Number(7.0)`, `"0042"` -> `Number(42.0)` with `warnings: []`; now preserved verbatim as `CellValue::Text` with inferred `VariableRole::Categorical`.
- Detected by: `engine-guard` (#124, `import_fidelity_guard_csv_new_and_replace_locales_exclusions_and_edge_values`, seed `0xc1f020260001`).

### F36: `resolve_last_write_wins_text_rows` drops overlapping spans within the same `cellAttributes` entry
- Severity: P1 · State: fixed (`active` changed to `BTreeMap<usize, (bool, usize)>` refcounting active spans per `order`; red-first verified with `overlapping_comma_separated_spans_in_same_cell_attributes_entry_preserve_outer_override` (`[(0, 2)] != [(0, 4)]`), 101/101 `format-archive` tests pass, clippy clean)
- Location: `crates/format-archive/src/schema_meta.rs:356-388` (720 LOC)
- What the user sees: `active: BTreeMap<usize, bool>` is keyed only by `order` without refcounting/span ID, so `{"rows":"0~4, 2","attributes":[]}` silently drops rows 3–4's text override (and reverse for `["NUMERIC"]`).
- Detected by: `reviewer-2` (#126).

### F37: `encode_delimited_cell_field` / `restore_unexcluded_asterisk_cells` whitespace, formula-guard, `Xy` col 0, and `NaN`/`Inf` edges
- Severity: P2 · State: fixed (quoted leading/trailing whitespace `t != t.trim()`; restored leading formula-guard apostrophes post-`table.importCsv` with `parse_asterisk_exclusion: false`; serialized non-finite `Number(NaN|Inf|-Inf)` as quoted text with explicit `ImportWarningItem`; added warning on `split_by_column` when `parse_asterisk_exclusions == false`; **F37c**: confirmed `first_col_is_x = false` is correct on `table.paste` into existing `Xy` because `transform/src/import.rs:280` sets `key_width = 0` when `import_layout == false`; red-first verified, 40/40 lib tests pass, clippy clean)
- Location: `crates/ui-egui/src/import_state/commit/paste.rs:197,491-527` (708 LOC), `commit/mod.rs:248-378` (414 LOC), `command_params.rs:158-193` (267 LOC)
- What the user sees: Leading/trailing whitespace cells (`" NA "`, `" * "`, `" foo* "`, `" foo "`) are unquoted and trimmed/coerced; leading formula-guard apostrophes (`"'=1+1"`) are stripped; `Number(NaN|Inf)` serializes as `""`.
- Detected by: `reviewer-2` (#126).

### F38: `detect_decimal_comma_split_columns` misses quoted leading label, mid-row label, empty X, headerless label/missing/quoted, and thousands-dot + note
- Severity: P2 · State: fixed (extracted `crates/format-core/src/csv/decimal_comma.rs` (128 LOC) covering all 5 patterns while keeping negatives silent; red-first verified with `import_fidelity_guard_csv_decimal_comma_extended_patterns`, 79/79 `format-core` and 6/6 `import_fidelity_guard_csv_` pass, clippy clean)
- Location: `crates/format-core/src/csv/decimal_comma.rs` (128 LOC), `crates/format-core/src/csv/import.rs` (1,140 LOC)
- Smallest cases: `"Time,Y\n\"0:01\",1,5\n"`, `"X,Label,Y\n1,Ctrl,2,5\n"`, `"X,Y\n,1,5\n"`, `"Ctrl,1,5\n"`, `"1,5,2,5\n3,5,NA\n"`, `"1,5,2,5\n\"3,5\",4,5\n"`, `"A,B\n1.000,5,note\n"`.
- Detected by: `reviewer-2` (#126).

### F39: `first_column_holds_row_labels` still misaligns two width-mismatch plate shapes
- Severity: P2 · State: fixed (`header_has_label_col && width + 1 == headers.len()` returns `false` and `headers_are_sequential_1_to_n && width == headers.len() + 1` returns `true`; red-first verified, 40/40 lib and 7/7 plate guard tests pass, clippy clean)
- Location: `crates/ui-egui/src/import_state/preview_eval.rs:708-745` (845 LOC)
- What the user sees: `headers = ["1",..,"12"]` (len 12) + width-13 rows with numeric row labels `["1", 101..112]` returns `false` (shifts right); `headers = ["Row","1",..,"12"]` (len 13) + width-12 rows with `"OVRFLW"` in col 0 returns `true` (drops well col 1).
- Detected by: `reviewer-2` (#126).

### F40: `.xlsx` `is_scientific_number_literal` misses thousands-grouped and `*`-prefixed underflow/overflow literals
- Severity: P3 · State: fixed (`strip_asterisk_exclusion` + `is_grouped_integer`/`is_valid_scientific_mantissa` accepting strict 3-digit US/EU grouping while keeping `H2O`/`m2`/`Table 1` and malformed groupings silent; red-first verified with `import_fidelity_guard_grouped_and_starred_scientific_scripts`, 57/57 `format-xlsx` tests pass, clippy clean)
- Location: `crates/format-xlsx/src/xlsx/script_runs.rs:131-188` (188 LOC)
- What the user sees: `1,000.5e-999` + superscript `a` and `*1e-999` + superscript `a` silently strip script markup with zero warning.
- Detected by: `reviewer-2` (#126).

## Final report

```text
IMPROVEMENT RUN 2026-12-28 · class import-fidelity
Started / deadline / ended: 2026-12-28 20:10:05 CET (established 20:08:48 CET) / 2026-12-29 00:08:48 CET / 2026-12-28 21:49:25 CET
Result: Built 6 ground-truth import-fidelity guard suites proving 8/8 known historical bugs on old commits, found 40 violations across parsers, transforms, engine commands, and UI preview/commit (39 fixed including F35 follow-up, F22 reconciled to main parity, 0 left), and left the worktree clean and passing with 0 clippy warnings.
Guard: import_fidelity_guard_* across curvebook-format-pzfx (15 tests, 0.02s), curvebook-format-xlsx (10 tests, 0.06s), curvebook-format (11 tests, 0.05s), curvebook-format-archive (7 tests, 0.02s), curvebook-ui-egui (7 plate tests, 0.05s), curvebook-engine (6 Session::execute tests, 0.01s) · 56 guard tests total (proptest 48–256 cases/property + SplitMix64 deterministic suites) · <1s total exec
Proof on old code: 8 of 8 known bugs caught (zero adaptations to guards) · missed: none (CB-1753 on 2b4a344b1, CB-2115 & CB-2116 on 5a9cbe622, CB-2037/CB-2038/CB-2039/CB-2043/CB-2044 on 4b41010df)
Found today: 40 (15 P1, 21 P2, 4 P3) · fixed 39 (plus 1 reconciled: F22 reverted to main's first-import == refresh parity contract) · left 0
Blind search: Round 1 found 7 violations (F20–F26: table.importCsv dropped warnings/CoercedValue filter, live .xlsx row_match/colon headers, tidy NA* exclusion, .pzfx MVType=Label leading zeros, UI wizard/reshape dropped warnings & lossy serialization); Round 2 found 7 violations (F28–F34: parse_asterisk_exclusions=false dropped exclusions, tidy replicate_col ID coercion, multi-row header drops on existing-sheet CSV, fast-path header_rows>=2, ignored missing_sentinels/filter_pattern, preview-vs-commit mismatches, JSON numbers in importTidyLong with decimal_sep=','). All fixed except F22 (reconciled to main parity).
Checks: cargo test across 9 crates: 3,335 passed; 0 failed (doc 124+113+1, format 12+255, format-archive 9+92, format-core 79, format-pzfx 14+72, format-xlsx 18+39, transform 107+184+1, engine 160+625, ui-egui 631+799 with 6 ignored); cargo clippy -- -D warnings: 0 warnings across all 9 crates; cargo xtask ci quick: all 13 policy checks passed (fmt, assets, brands, cleanroom, design-tokens, i18n, ui-commands, commands, schemas, layers, secrets, licenses parity, telemetry); not run locally: actionlint, shellcheck, and cargo-deny (not installed in PATH; no workflow/script/dependency files modified)
Pull request: https://github.com/HauserGroup/curvebook/pull/716 (draft)
Decisions for you: none (resolved 2026-12-29: F15 confirmed sequential last-write-wins; F35 fixed to preserve leading-zero integer tokens as Text / inferred Categorical on untyped CSV/XLSX MultipleVariables columns)
Not done: minor non-blocking follow-ups noted in log (hoist strip_known_subcolumn_suffix into curvebook-doc, interchange.rs:521 keep_link extracted.warnings, transform raw parse::<f64>() sites plate.rs:1123 and col_grouped_xy.rs:241, format-core import_csv_to_datasheet* warning-less signatures); CI workflows (actionlint/shellcheck/cargo-deny) will run on GitHub.
Next class: untouched-dialogs
```
