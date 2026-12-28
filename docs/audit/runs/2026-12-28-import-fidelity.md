# 2026-12-28 · import-fidelity

**Now:** step 2 of 6, `format-pzfx` guard built (12/14 pass, 2 open findings); waiting on `format-guard`, `xlsx-guard`, `archive-guard` · updated 20:16 · deadline 00:08
**So far:** `format-pzfx` guard built (not yet proven on old code) · 2 found, 0 fixed
**Decisions for you:** none

## Log
- 20:10 Started (`2026-12-28 20:10:05 CET`, established run start `2026-12-28 20:08:48 CET`, deadline `2026-12-29 00:08:48 CET`; `date -d '+4 hours'` = `2026-12-29 00:10:05 CET`).
- 20:10 `origin/main` is `7420bf881296846d882be40c15d106940e8f2a07`. CI run `52337569773` (CI), `52337569752` (Pages), and `52339960857` (Search deploy) are all `success`.
- 20:10 Open `bugfix/run-*` PRs: 1 (`#707`, `bugfix/run-2026-12-28-table-edits`, does not cover `import-fidelity`).
- 20:10 Created worktree `.cb-worktrees/run-2026-12-28` on branch `bugfix/run-2026-12-28-import-fidelity` from `origin/main`.
- 20:16 `pzfx-guard` added 14 `proptest!` properties in `crates/format-pzfx/tests/format_suite/import_fidelity_guard.rs` (1080 LOC, registered in `main.rs`, 0 warnings). Running `cargo test --locked -p curvebook-format-pzfx --test format_suite import_fidelity_guard_` gave 12 passed, 2 failed in 0.01s (compile 2.84s). Found F1 (P1) and F2 (P2); noted unasserted lead in `parse_x_advanced_time_display` (`extract_raw_subcolumn_strings` dropping `Excluded="1"` on `XAdvancedColumn` subcolumn 0).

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

## Final report
