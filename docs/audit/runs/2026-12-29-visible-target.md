# 2026-12-29 · visible-target

**Now:** done (step 6 of 6 + all 4 maintainer decisions implemented at `af6521667` + `f02227c77`) · updated 2026-12-29 22:45 CET · PR #746 open for review
**So far:** guard proven (**5 of 5** known bugs caught) · 36 found (`30 P1`, `6 P2`), **36 fixed, 0 open** (all 5 `#[should_panic]` tripwires converted to normal passing guards; `visible-target` upgraded to `guarded`) · 2,079/2,079 tests & all `xtask` gates PASS · PR #746 open for review
**Decisions for you:** none (all 4 decisions — `F14a`, `F26b`, `F33b`, `F35b` — resolved by maintainer on 2026-12-29 and implemented in `af6521667` + `f02227c77`).

## Log
- 18:50 Started (`2026-12-29 18:50:15 CET`, 4-hour deadline `2026-12-29 22:50:15 CET`). Base `origin/main` is `754bf30e5` (`Add defaults registry, Atom release feed, automation page, doc-sync gates, and multi-minor manual snapshots (#741)` — includes `#738` `untouched-dialogs` and `#743` `honest-methods`). Latest completed `main` CI (`f039324f5`, run `52557113727`) is green; `754bf30e5` CI (`52578606205`) is currently in progress. Open earlier run PRs: 1 (`#744`). Branch `bugfix/run-2026-12-29-visible-target` created in `.cb-worktrees/run-2026-12-29-visible-target`.
- 18:59 Historical map complete (#175) and both detached proof worktrees pre-warmed (`proof-2026-12-29-vt-2b4a` at `2b4a344b1` and `proof-2026-12-29-vt-8d4a` at `8d4a55a43`, compiling both `human_wf_suite` and `desktop_suite` cleanly). `vt-grid-guard`, `vt-split-guard`, and `vt-host-guard` are building guards in parallel.
- 19:12 `vt-split-guard` committed `visible_target_split` (`16deb0149`, 11 tests, `10.34s`, `clippy` 0 warnings, `xtask status` clean): 6 passed, 5 failed exposing 4 P1 bugs (`F1`–`F4`). Starting Step 3 proof of `split_core` on `8d4a55a43` and `2b4a344b1` via `vt-prover` while `vt-grid-guard` and `vt-host-guard` finish.
- 19:13 `vt-prover` proved `visible_target_split/split_core.rs` (zero edits to `split_core.rs`):
  - On `8d4a55a43`: `cargo test --locked -p curvebook-ui-egui --test human_wf_suite -j 6 visible_target_split -- --nocapture` -> 8 tests in `1.41s`, 3 passed, 5 failed; catches **`CB-2088`** (`F6 after 'grid.cell.0.0.0' edit left an inline editor open`) and **`CB-2117`** (`Edit > Exclusions > Exclude Selected must be disabled when non-table pane is focused`).
  - On `2b4a344b1`: `cargo test --locked -p curvebook-ui-egui --test human_wf_suite -j 6 visible_target_split -- --nocapture` -> 8 tests in `1.21s`, 3 passed, 5 failed; catches **`CB-1963`** (`toolbar.paste must be disabled when focused on Result/Info sheet`).
- 19:14 `vt-host-guard` committed `visible_target_host.rs` (`7f4c7f6de`, 12 tests, `1.89s`, `clippy` 0 warnings): 5 passed (all 5 historical CB guards green on HEAD), 7 failed exposing 7 more bugs (`F5`–`F11`: `5 P1`, `2 P2`). Dispatched `vt-prover` to prove `visible_target_host.rs` on `2b4a344b1` and `8d4a55a43`.
- 19:16 `vt-prover` proved `visible_target_host.rs` (**5 of 5 historical bugs caught**, setup-only pre-#728 `InfoSheet::new_preseeded` swap, zero assertion edits):
  - On `2b4a344b1`: `cargo test --locked -p curvebook --test desktop_suite -j 6 visible_target_host -- --nocapture` -> 12 tests in `1.83s`, 0 passed, 12 failed; catches **`CB-1819`** (`outside cell (2,1) mutated from Some(121.0) to Some(777.0)` across all 5 paste paths), **`CB-1877`** (`switching to Table B must not paste at Table A's stale (3,1) coordinate: Some(555.0) vs Some(231.0)`), **`CB-1963`** (`active=R/G/I/L: ClipboardPaste / edit.paste / table.pasteTranspose mutated a hidden table`), plus bonus `CB-1876`.
  - On `8d4a55a43`: `cargo test --locked -p curvebook --test desktop_suite -j 6 visible_target_host -- --nocapture` -> 12 tests in `1.60s`, 3 passed, 9 failed; catches **`CB-2088`** (`primary inline edit 'f6_then_save': Table B was mutated by Table A's edit`) and **`CB-2117`** (`active={R,G,I,L}: table.clearCells / ui.table.clear / ui.grid.excludeWithReason mutated a hidden table`; `A|R` & `A|G` `table.excludeCells` mutated unfocused Left Table A).
- 19:17 Opened draft PR #746 (`https://github.com/HauserGroup/curvebook/pull/746`).
- 19:21 `vt-grid-guard` committed `visible_target_grid` (`0005ed3ae`, 19 tests, `2.52s`, `clippy` 0 warnings, `xtask status` clean): 5 passed, 14 failed exposing 4 new distinct bugs (`F12`–`F15`, all P1; plus shared-cause overlaps with `F4`, `F6`, `F7`). Dispatched `vt-prover` to prove `visible_target_grid/core_targeting.rs` on `2b4a344b1`/`8d4a55a43`. Noted `F14a` conflicts with existing unit test `apps/curvebook/src/desktop_host/runtime_clipboard.rs:779-786` -> logged as Decision #1.
- 19:23 Integrated all 3 guards (`42` tests, `97c2fce5e`) and pushed to draft PR #746; `vt-prover` proved `visible_target_grid/core_targeting.rs` on BOTH proof worktrees:
  - On `2b4a344b1`: `cargo test --locked -p curvebook-ui-egui --test human_wf_suite -j 6 visible_target_grid -- --nocapture` -> 12 tests in `0.78s`, 1 passed, 11 failed; catches **`CB-1819`** (targeted + fuzzer step 2), **`CB-1876`**, and **`CB-1963`**.
  - On `8d4a55a43`: same command -> 12 tests in `1.29s`, 2 passed, 10 failed; catches **`CB-2117`** (targeted + fuzzer step 24).
- 19:24 Launched 3 disjoint Step 4 fix lanes from `97c2fce5e`: Lane A (`vt-grid-guard`: `F1`, `F2`, `F3`, `F6` shortcuts, `F7` grid/clipboard, `F12`, `F13`, `F14b`, `F14a` expected-failure tripwire), Lane B (`vt-split-guard`: `F4`, `F6` chrome, `F7` `control_io`, `F8`, `F9`, `F10`, `F15`), Lane C (`vt-host-guard`: `F5`, `F6` host, `F7` host, `F11`, `F12` host).
- 19:35 Lane A (`vt-grid-guard`, `1aee22f69` -> cherry-picked as `12a456598`, 17 files `+426/-93`) fixed `F1`, `F2`, `F3`, `F12`, `F13`, `F14b` (plus `F6` shortcuts and `F7` grid/navigation/clipboard/keyboard) and isolated `F14a` into strict `#[should_panic(expected = "F14a")]` tripwires. Verified: `curvebook-ui-egui --lib` `645/645`, `ui_shell_suite` (`stage_and_split`/`grid_interactions`/`interaction_hidpi_qol`) `124/124`, `clippy --all-targets -D warnings` 0 warnings, `xtask status` clean, `visible_target_grid`+`visible_target_split` `22/32` passing (all 22 Lane A tests green; remaining 10 are Lane B).
- 19:38 Lane C (`vt-host-guard`, `2d2154827`, 4 files `+293/-30`, all `< 1,200` LOC) fixed `F5`, `F6` (host/overlay/shortcut gating), `F7` (host X-range paste/cut), `F11` (background guard + pending inline edit retention), `F12` (host discontiguous paste refusal), and `F14b` (host unselected cut no-op). Verified: `curvebook --lib` `181/181`, `desktop_suite` (excluding `visible_target_host`) `135/135`, `visible_target_host` `8/12` (all 8 Lane C guards green; remaining 4 need Lane A+B merge), `clippy --all-targets -D warnings` 0 warnings.
- 19:46 Lane B (`vt-split-guard`, `6dd540cd8` -> cherry-picked as `d2088e244`, 15 files `+664/-178`, all `< 1,200` LOC) fixed `F4`, `F6` (menus/toolbar/palette/control_io), `F7` (`control_io` X-range exclude/clear/delete), `F8`, `F9`, `F10`, and `F15`. Verified: `curvebook-ui-egui --lib` `645/645`, `ui_shell_suite` `915/916` (sole failure: `grid_interactions.rs:1701` now disables `menu.edit.paste_special` submenu on frozen sheet after fixing `table.pasteLink`), `clippy --all-targets -D warnings` 0 warnings, `xtask status` clean. Dispatched `vt-prover` for combined integration check on `d2088e244`.
- 19:52 Combined integration check (`vt-prover` on `d2088e244`): `43/44` new guards passed (`12/12` `visible_target_host`, `11/11` `visible_target_split`, `20/21` `visible_target_grid`), `clippy` 0 warnings; caught `app_commands.rs` `sheet.select` not clearing `launcher_open` (breaking `Cmd+Shift+R` in `command_routing.rs:360`).
- 19:58 Integration cleanup (`vt-grid-guard`, `e7da76c92` -> `f40127270`, pushed to PR #746): cleared overlays on `sheet.select` in `app_commands.rs`, aligned `recent_commands.rs:336` to `(0..xy_before.rows)`, updated frozen `menu.edit.paste_special` check in `grid_interactions.rs:1701`, and selected `data-mv` for MV-only commands in `command_routing.rs` `registry_sweep`. Verified: `visible_target_grid` + `visible_target_split` `32/32` (`10.54s`), `desktop_suite` `147/147` (`1.83s`), `ui_shell_suite` subset `130/130`, `clippy --all-targets -D warnings` 0 warnings, `xtask status` clean.
- 19:59 Step 5 started: spawned fresh Reviewer (`vt-reviewer`), two fresh Blind Searchers (`vt-blind-ui`, `vt-blind-host`), and full regression + `xtask` gate sweep (`vt-prover`) on `f40127270`.
- 20:06 `vt-prover` full regression + `xtask` sweep on `7b297b80c`: `curvebook-ui-egui --lib` `647/647`, full `human_wf_suite` `155/155` (`29.88s`), full `ui_shell_suite` `916/916` (6 pre-existing ignored, `52.63s`), full `desktop_suite` `147/147` (`1.83s`), `curvebook --lib` `180/181` (1 failure: `desktop_host::tests::desktop_host_paste_link_opener_sets_target_sheet_id_without_clobbering_source_sheet_id` expects `table.pasteLink` on Graph `g-1` to open Paste Link wizard with `target_sheet_id: None` rather than erroring; queued for Step 5 fix pass), and **14/14 `xtask` gates PASS** (`layers`, `status`, `cleanroom`, `brands`, `secrets`, `telemetry`, `commands --check`, `schemas --check`, `i18n-report`, `assets`, `design-tokens`, `citations`, `version`, `screenshots --check`).
- 20:14 Step 5 audits completed (`vt-blind-host` #201, `vt-reviewer` #202, `vt-blind-ui` #203): `AGENTS.md` zero-panic & file-size caps clean; blind searches & review uncovered **14 additional concrete violations** (`F16`–`F29`: 10 P1, 4 P2) plus `vt-blind-ui` independently rediscovering Decision #1 `F14a`. Launching Round-2 parallel fix wave across all 3 disjoint lanes (`vt-grid-guard`, `vt-split-guard`, `vt-host-guard`).
- 20:24 Round-2 Lane C (`vt-host-guard`, `7e0d60284`, 8 files `+359/-87`) landed cleanly: desktop-host split-pane clipboard & `WorkspaceCopy` commit ordering (`focused_visible_sheet_id`), overlay gating for `edit.{undo,redo,copy,copyForSlides}` and stage commands, `MacMenuFingerprint` split/overlay tracking, `window_switcher` + `live_control` pending grid edit flushes, background-guard read-only exemptions, and `visible_target_host.rs:1049` `assert!` hardening (`desktop_suite` `148/148`, `clippy` 0 warnings).
- 20:37 Round-2 Lane A (`vt-grid-guard`, `f517b0cbf`, 18 files `+834/-232`) landed cleanly: fixed & guarded `F16`–`F19`, `F21` (`shell_frame`), `F22`–`F24`, `F28` (Find), plus 5 new human-path tests in `round2_guards.rs` and Welcome/Gallery `!enabled` assertions (`curvebook-ui-egui --lib` `652/652`, `visible_target_{grid,split}` `37/37`, `ui_shell_suite` 6 suites `215/215`, `xtask status` & `layers` PASS).
- 20:44 Round-2 Lane B (`vt-split-guard`, `a37979d2a`, 23 files `+1878/-735`, all `src/` files `< 1,155` LOC) landed cleanly: fixed & guarded `F20`, `F21`, `F25`, `F26`, `F27`, `F28`/`F29`, added `split_round2.rs` (3 human-path tests), and restored `desktop_host/tests.rs:121` (`curvebook --lib` `181/181`, `xtask layers` & `status` PASS).
- 20:46 `vt-host-guard` updated `command_routing.rs` `registry_sweep` (`bb7f22a51`) for active Graph/Layout commands (`curvebook --lib` `182/182`, `desktop_suite` `148/148`, `clippy` 0 warnings). Launching full combined sweep (`vt-prover`) + fresh Round-2 Reviewer (`vt-reviewer-2`) + fresh Round-2 Blind Searcher (`vt-blind-r2`).
- 20:51 `vt-prover` full Round-2 sweep on `746d4baa2`: **53/53** new `visible-target` guards pass (`40/40` `human_wf_suite` in `25.15s` + `13/13` `desktop_suite` in `2.37s`), `curvebook-ui-egui --lib` `657/657`, full `human_wf_suite` `163/163`, `curvebook --lib` `182/182`, full `desktop_suite` `148/148`, `clippy` 0 warnings, `rustfmt` 0 diffs across 66 files, **13/13 `xtask` gates PASS**; full `ui_shell_suite` `912/916` caught 3 items (`Ctrl+Shift+A` on empty Welcome, `ui.select.xColumn` visibility in Command Palette, and `shell_chrome.rs:4162-4174` explicit unselected `toolbar.info_remove_constant` contract -> Decision #2 `F26b`).
- 21:00 `vt-reviewer-2` (`#217`) and `vt-blind-r2` (`#218`) completed: `AGENTS.md` zero-panic & file-size caps clean across all 66 files; uncovered 7 remaining findings (`F30`–`F36`: 6 P1, 1 P2). Launching surgical Round-3 wave across Lanes A, B, C.
- 21:18 All 3 Round-3 lanes merged cleanly onto `bugfix/run-2026-12-29-visible-target` (zero conflicts): Lane C (`55dc8ec8c`, `F36` host + `MacMenuFingerprint` + `F33` sweep; `curvebook --lib` `182/182`, `desktop_suite` `148/148`), Lane A (`787d887a5`, `F30`–`F32`, `F34`, empty-Welcome `Ctrl+Shift+A`, Navigator `Cmd+Shift+V` gate; `curvebook-ui-egui --lib` `659/659`, `visible_target_{grid,split}` `43/43`, `ui_shell_suite` subset `108/108`), Lane B (`8eb20fb27`, `is_palette_command_listed` + `query_palette_items`, `F26b` Decision #2 tripwire, `F33`, `F35`, `F36` test; `ui_shell_suite` `select_transpose_manage_vars`+`shell_chrome` `72/72`). Updated `docs/audit/classes.md` (`visible-target` -> `partial` with guard & 3 maintainer-decision gaps) and launched final full-suite + `xtask` sign-off (`vt-prover`) and fresh Round-3 diff review (`vt-reviewer-3`).
- 21:29 `vt-reviewer-3` (`#227`) confirmed `AGENTS.md` compliance across all 24 Round-3 files and flagged 5 polish items (host/shell `F33b` fallback pinned by 3 pre-existing `main` tests, `F35` sibling toolbar & image/annotation gates, desktop-host Navigator shortcut gate + hardened Navigator test, `F31` non-F6 split-click/`sheet.delete` formula-bar cancel, and empty-Welcome `Ctrl+Shift+A` scope) plus audit-doc accuracy fixes (`30 P1, 6 P2`, exact line numbers/hashes). Simultaneously `vt-prover` (`#231`) ran all 5 suites on `84cc69d0b`: `57/57` new `visible-target` guards PASS (`44` `human_wf_suite` `12.43s` + `13` `desktop_suite` `4.14s`), `167/167` `human_wf_suite`, `148/148` `desktop_suite`, `659/659` `curvebook-ui-egui --lib`, `clippy` 0 warnings, `rustfmt` 0 diffs across 67 files, `14/14` `xtask` gates PASS, and caught 2 regressions (`bilingual_search.rs:537` unlocalized `graph.applyStyle` in palette + `intent_dispatch_tests.rs:699` `MacMenuFingerprint` under `F26b`).
- 21:38 Merged all 3 Round-4 surgical fix lanes cleanly (zero conflicts): Lane C (`b7610d28b`, desktop-host Navigator/FamilyStrip shortcut gate + `visible_target_host` guard, `intent_dispatch_tests.rs:699` `F26b` empty-Info alignment, `command_routing.rs` annotation/image `registry_sweep`; `curvebook --lib` `182/182`, `desktop_suite` `149/149`), Lane A (`d2167cb71`, hardened Navigator test + `Cmd+X`, `F31` split-click/`sheet.select`/`sheet.delete` formula-bar cancel + unfocused pointer gate, empty-Welcome `doc.total_sheet_count() == 0` scope; `curvebook-ui-egui --lib` `659/659`, `visible_target_{grid,split}` `44/44`), Lane B (`66fa1cea0`, `is_palette_command_listed` catalog parity fixing `bilingual_search.rs:537`, strict `#[should_panic(expected = "F33b")]` tripwire in `command_routes_tests.rs`, `F35` sibling toolbar/frozen/image/annotation/transform gates; `curvebook-ui-egui --lib` `662/662`, `ui_shell_suite` `bilingual_search`+`select_transpose_manage_vars`+`shell_chrome`+`menu_and_shortcuts`+`interaction_hidpi_qol` `115/115`). Corrected audit-doc counts/line refs and launching final clean-sweep verification via `vt-prover`.
- 21:46 `vt-reviewer-4` (`#241`) signed off **CLEAN** on all Round-4 code, tests, and `AGENTS.md` compliance (noting only a +4 line shift in `command_routing.rs:371-374`). `vt-prover` (`#242`) verified `1d36597b6`: **2,075 / 2,076 PASS** (including FULL `ui_shell_suite` `916/916`, `human_wf_suite` `167/167`, `curvebook-ui-egui --lib` `662/662`, `curvebook --lib` `182/182`, `58/58` new `visible-target` guards, `clippy` 0 warnings, `rustfmt`/`cargo fmt --all -- --check` 0 diffs, and `15/15` `xtask` gates PASS), catching 1 pre-existing `desktop_suite` contract (`apps/curvebook/tests/desktop_suite/import_export.rs:809-846` expects `menu.graph.insertImage` + `layout.insertImage` to remain enabled from a `DataSheet`).
- 21:53 Merged `1afd638f7` (`vt-split-guard` `#244`): preserved `import_export.rs:809-846` untouched as Decision #4 (`F35b`) with strict `#[should_panic(expected = "F35b")]` tripwire while keeping all `F35a` overlay/modal/frozen/`graph.addAnnotation`/`layout.addPanel` guards active, and bumped `command_routing.rs:371-374` citations (`desktop_suite` `149/149`, `curvebook-ui-egui --lib` `663/663`, `bilingual_search`+`shell_chrome` `75/75`). Launching final full clean-sweep verification (`vt-prover`) before Step 6 handover.
- 21:59 `vt-prover` (`#246`) final clean-sweep on `167d7d117`: **ALL 2,077 / 2,077 tests PASS** (`663/663` `curvebook-ui-egui --lib`, `167/167` `human_wf_suite` incl. `44/44` `visible_target_{grid,split}` in `12.42s`, `916/916` `ui_shell_suite` with `6` pre-existing ignored, `182/182` `curvebook --lib`, `149/149` `desktop_suite` incl. `14/14` `visible_target_host` in `2.39s`), `clippy` 0 warnings, `cargo fmt --all -- --check` 0 diffs, and **15/15 `xtask` gates PASS** (`licenses`, `layers`, `status`, `cleanroom`, `brands`, `secrets`, `telemetry`, `commands --check`, `schemas --check`, `i18n-report`, `assets`, `design-tokens`, `citations`, `version`, `screenshots --check`).
- 22:00 Step 6 handover complete: removed proof worktrees (`proof-2026-12-29-vt-{2b4a,8d4a}`), temporary lane worktrees (`run-2026-12-29-vt-{grid,split,host}`), and `/tmp/cb-run-2026-12-29-vt*` build directories; finalized draft PR #746 and wrote final report below.

After the run:
- 22:06 Maintainer approved all 4 decisions (`F14a` refuse paste with message keeping controls enabled; `F26b` require selected constant row; `F33b` active matching figure sheet everywhere for `*applyCanvasPreset`; `F35b` active matching unfrozen figure sheet for `*insertImage`) and asked to upgrade `visible-target` to `guarded` and mark PR #746 ready for review.
- 22:27 Implemented all 4 decisions in `af6521667` (`26 files changed, +336/-211`) and resolved all 3 independent-reviewer findings + 2 test-hardening notes (`#251`) in `f02227c77` (`11 files changed, +220/-36`: empty-hint & overlay guard in `resolve_insert_image_target`, Graph/Layout variant split in `menu_parity.rs`, live `TopChromeLiveViews` + `UnifiedQueryCache` keying in Quick Search/recents, desktop-host `F35b` refusal guard, and cleared `status_banner` between `F14a` paste paths). Converted all 5 `#[should_panic]` tripwires into normal passing guards and verified **2,079 / 2,079 tests PASS** (`664/664` `curvebook-ui-egui --lib`, `167/167` `human_wf_suite` incl. `44/44` `visible_target_{grid,split}`, `916/916` `ui_shell_suite` with `6` pre-existing ignored, `182/182` `curvebook --lib`, `150/150` `desktop_suite` incl. `15/15` `visible_target_host`), `clippy` 0 warnings, `cargo fmt --all -- --check` 0 diffs, and all `xtask` gates (`layers`, `status`, `cleanroom`, `brands`, `secrets`, `telemetry`, `commands --check`, `schemas --check`, `i18n-report`) PASS. Upgraded `visible-target` to `guarded` in `docs/audit/classes.md` and marked PR #746 ready for review.

## Findings

### F1: Right-click context menu on an unfocused split pane mutates or copies the OTHER (focused) table
- **Severity:** `P1`
- **Location:** `crates/ui-egui/src/egui_shell/data_grid/multi_archetype/context_menus.rs`, `crates/ui-egui/src/egui_shell/center_stage/split_stage.rs:219`, `crates/ui-egui/src/egui_shell/intents/executors/clipboard.rs`
- **What the user sees:** In `Table A | Table B` with `Table A` focused, right-clicking a cell in `Table B` and choosing **Paste Here**, **Paste Transpose**, **Cut Selection**, or **Copy Selection** overwrites/mutates/copies **`Table A`** instead of `Table B`; in `Results | Table A` (`Results` focused), right-clicking `Table A` -> **Paste Here** silently does nothing.
- **Smallest case:** `vt_split_context_menu_focused_and_unfocused_pane` (`visible_target_split/split_core.rs`, 7 violations).
- **State:** fixed (`12a456598`).

### F2: Split-pane Swap desyncs visible focus from `doc.active_sheet_id` so toolbar commands mutate the unfocused pane
- **Severity:** `P1`
- **Location:** `crates/ui-egui/src/egui_shell/center_stage/split_stage.rs:922`, `crates/ui-egui/src/egui_shell/top_chrome/dropdowns.rs:117`, `crates/ui-egui/src/egui_shell/intents/executors/shell_commands.rs:163`
- **What the user sees:** In `Table A | Table B` (`Table A` Primary focused, `(0,0)` selected), clicking **Swap** (`split.swap` or `toolbar.split.preset.swap`) moves `Table B` into the highlighted Primary pane while `doc.active_sheet_id` stays `Table A` (now in the unfocused Secondary pane); clicking `toolbar.table_clear` clears `Table A(0,0)` in the unfocused pane.
- **Smallest case:** `vt_split_swap_and_dropdown_focus_coherence` & `vt_split_seeded_state_machine_fuzz` (`seed=0xc0de5eed0001 step=2`).
- **State:** fixed (`12a456598`).

### F3: Toolbar Clear/Paste/Cut/Undo during an open inline cell edit executes BEFORE the edit commits, resurrecting the stale draft
- **Severity:** `P1`
- **Location:** `crates/ui-egui/src/egui_shell/inspect_bridge/shell_frame.rs:260,346` (`PendingUiIntents` ordering between `render_top_chrome` and `render_center_stage`)
- **What the user sees:** Typing `"351"` into a cell (without pressing Enter) in either split pane and clicking `toolbar.table_clear`, `toolbar.paste`, `toolbar.cut`, or `toolbar.undo` runs the toolbar command first and then flushes the pending inline edit on top of it, overwriting the clear/paste/cut/undo result with the stale draft.
- **Smallest case:** `vt_split_pending_edit_toolbar_and_menu_ordering` (8/8 Primary+Secondary checks fail).
- **State:** fixed (`12a456598`).

### F4: `Paste Special` toolbar dropdown, `Edit > Paste Special > Paste Link`, and Command Palette `Paste Link` stay enabled on non-table split panes and target hidden/unfocused `Table A`
- **Severity:** `P1`
- **Location:** `crates/ui-egui/src/menus/tooltips.rs:150`, `crates/ui-egui/src/egui_shell/top_chrome/tier2_groups/shared.rs:155`, `crates/ui-egui/src/egui_shell/command_palette/routing.rs:113-125`
- **What the user sees:** In `Table A | Results`, `Table A | Graph`, `Table A | Info`, and `Table A | Layout` (non-table pane focused after `F6`), `menu.table.pasteLink`, `toolbar.paste_special.{paste,transpose,link}`, and Command Palette `table.pasteLink` remain enabled and open the Import/Paste Wizard targeting unfocused `Table A`.
- **Smallest case:** `vt_split_r34_8_commands_and_palette_non_table_isolation` (20/20 checks fail).
- **State:** fixed (`d2088e244`).

### F5: Open modal dialogs do not block native OS menu table mutations or `ClipboardPaste`
- **Severity:** `P1`
- **Location:** `apps/curvebook/src/gui_window/intent_dispatch.rs:584-660`, `apps/curvebook/src/desktop_host/runtime_clipboard.rs:102-145,347-445`, `crates/ui-egui/src/control_io/host_routing/command_routes.rs:302-307`, `crates/ui-egui/src/control_io/ui_commands/table_and_graph.rs`
- **What the user sees:** With `AnalyzeSheet`, `Preferences`, or `ImportDataPreview` open over Table A, invoking native menu `edit.paste`, `table.pasteTranspose`, `edit.cut`, `table.excludeCells`, `table.clearCells`, `ui.table.clear`, `ui.table.deleteRows`, `ui.table.reverseRows`, `ui.table.sortRowsAsc`, `table.sortRows`, or `DesktopHostEvent::ClipboardPaste` silently mutates Table A behind the modal.
- **Smallest case:** `open_modals_block_native_menu_paste_cut_exclude_clear_sort_and_file_drop` (`desktop_suite/visible_target_host.rs`).
- **State:** fixed (`2d2154827`).

### F6: Welcome Hub, Launcher, and Portfolio Gallery overlays do not block native OS menu commands, `ClipboardPaste`, or `Cmd+X`/`Cmd+E` shortcuts
- **Severity:** `P1`
- **Location:** `apps/curvebook/src/gui_window/intent_dispatch.rs:584-660,822`, `apps/curvebook/src/desktop_host/runtime_clipboard.rs`, `crates/ui-egui/src/egui_shell/inspect_bridge/shell_frame.rs:676-679`
- **What the user sees:** While Welcome Hub, Launcher, or Portfolio Gallery hides Table A, all 10 native menu table mutators, `ClipboardPaste`, `Cmd+X` (all 3 overlays), and `Cmd+E` (Launcher & Gallery) silently mutate hidden Table A.
- **Smallest case:** `welcome_hub_launcher_and_gallery_block_native_menu_and_shortcuts` (`desktop_suite/visible_target_host.rs`).
- **State:** fixed (`12a456598` + `2d2154827` + `d2088e244`).

### F7: X-column multi-row selection is dropped between `MultiGridAuxState` and `app.grid` / host handlers
- **Severity:** `P1`
- **Location:** `crates/ui-egui/src/egui_shell/data_grid/shared/mod.rs`, `crates/ui-egui/src/grid_view/navigation/mod.rs:640`, `crates/ui-egui/src/control_io/host_routing/command_routes.rs:318-324,367`, `crates/ui-egui/src/control_io/ui_commands/table_and_graph.rs:77,475`, `apps/curvebook/src/desktop_host/runtime_clipboard.rs:447`
- **What the user sees:** After Shift+clicking X rows `0..=2` on an XY table, native menu `edit.paste` writes to rows `2..3` instead of top-left `0..1`, `table.excludeCells` excludes only the single end cell, `edit.cut` & `ui.table.clear` clear only 1 row, `table.clearCells` clears nothing, and `ui.table.deleteRows` deletes only 1 row instead of 3.
- **Smallest case:** `x_column_multi_row_selection_native_menu_paste_cut_exclude_clear_delete` (`desktop_suite/visible_target_host.rs`).
- **State:** fixed (`12a456598` + `2d2154827` + `d2088e244`).

### F8: Shell-routed `ui.table.sortRowsAsc` / `Desc` / `ByRowTitles` silently sort hidden Table A on non-table sheets
- **Severity:** `P1`
- **Location:** `crates/ui-egui/src/control_io/host_routing/context_params.rs:236`, `crates/ui-egui/src/egui_shell/command_palette/routing.rs:48`, `crates/ui-egui/src/egui_shell/inspect_bridge/shell_frame.rs:762`
- **What the user sees:** With Results, Graph, Info, or Layout active, invoking any of the 3 sort commands via shell shortcut resolves `sheet_id` through `resolve_data_sheet_id(doc)`, bypassing `sort_rows_disabled_reason` and silently sorting hidden Table A in place.
- **Smallest case:** `host_routed_table_commands_on_non_table_sheets_never_target_hidden_table` (`desktop_suite/visible_target_host.rs`).
- **State:** fixed (`d2088e244`).

### F9: Host-routed table-dialog commands fall back to hidden/unfocused Table A on non-table sheets and unfocused split panes
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/control_io/host_routing/command_routes.rs:251-252,287-293`, `crates/ui-egui/src/control_io/ui_commands/sheet_dialogs.rs:841,863,884,907`
- **What the user sees:** On Results, Graph, Info, or Layout (and in Split View `A|R` or `A|G` with Right pane focused), native menu `table.insertRows`/`insertColumn`/`fillSeries` & `ui.table.{insertColumnOrRows,fillSeries,decimalFormat}.open` open dialogs bound to hidden/unfocused Table A.
- **Smallest case:** `host_routed_table_commands_on_non_table_sheets_never_target_hidden_table` & `split_view_focused_pane_controls_native_menu_paste_cut_clear_exclude`.
- **State:** fixed (`d2088e244`).

### F10: Unselected active Table B silently duplicates col 0 on `table.duplicateColumn` and opens 0-cell `ExcludeWithReason`
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/control_io/host_routing/command_routes.rs:354`, `crates/ui-egui/src/control_io/ui_commands/table_and_graph.rs:185`
- **What the user sees:** Selecting a cell on Table A then switching to Table B (no selection on B): native menu `table.duplicateColumn` silently duplicates Table B col 0, and `ui.grid.excludeWithReason` opens `ExcludeWithReason` with 0 selected cells instead of refusing.
- **Smallest case:** `table_b_without_selection_never_uses_stale_table_a_selection_or_silent_default`.
- **State:** fixed (`d2088e244`).

### F11: Background-task guard omits `ui.table.*` mutators and flushes open inline cell edits on non-mutating native menu commands
- **Severity:** `P1`
- **Location:** `apps/curvebook/src/desktop_host/session.rs:88-92`, `apps/curvebook/src/gui_window/intent_dispatch.rs:623-625`
- **What the user sees:** While `project.recalculate` runs in the background worker, native menu `ui.table.{clear,deleteRows,reverseRows,sortRowsAsc}` bypass the guard and mutate Table A, and `ui.navigator.toggle` flushes an open inline cell edit onto the live document, diverging `mutation_seq` and discarding the background worker's result.
- **Smallest case:** `background_worker_blocks_all_mutating_menu_commands_and_preserves_pending_inline_edit`.
- **State:** fixed (`2d2154827`).

### F12: Discontiguous multi-range paste silently overwrites unselected gap cells
- **Severity:** `P1`
- **Location:** `crates/ui-egui/src/egui_shell/intents/executors/clipboard.rs:197`, `crates/ui-egui/src/egui_shell/data_grid/shortcuts.rs:259-275`, `crates/ui-egui/src/interaction/keyboard.rs:167`, `apps/curvebook/src/desktop_host/runtime_clipboard.rs:457`
- **What the user sees:** Ctrl+Clicking `(0,0)` + `(2,0)` (leaving `(1,0)` visibly unselected) and pasting `"888\n999"` via `Cmd+V`, `toolbar.paste`, `Edit > Paste`, or `grid.ctx.paste` silently overwrites unselected `(1,0,0)` (`201 -> 999`) while leaving selected `(2,0,0)` untouched. (Also `interaction/keyboard.rs:167` still uses `active_cell_for_sheet` instead of `paste_anchor_for_sheet`.)
- **Smallest case:** `vt_grid_discontiguous_paste_does_not_overwrite_unselected_gap` (`visible_target_grid/core_targeting.rs`).
- **State:** fixed (`12a456598` UI + `2d2154827` desktop host).

### F13: Context-menu `Paste Here` & `Paste Transpose` right-clicked inside a highlighted selection ignore the selection and anchor at the right-clicked cell
- **Severity:** `P1`
- **Location:** `crates/ui-egui/src/egui_shell/data_grid/multi_archetype/context_menus.rs:532-555`
- **What the user sees:** Drag-selecting `(0,0)..=(1,1)` and right-clicking `(1,1)` inside that highlighted selection -> `Paste Here` or `Paste Transpose` anchors at `(1,1)` instead of the selection's top-left `(0,0)`, leaving `(0,0)/(0,1)/(1,0)` unchanged and overwriting unselected `(1,2)/(2,1)/(2,2)`.
- **Smallest case:** `vt_grid_context_menu_paste_inside_selection_anchors_at_visible_top_left`, `vt_recent_context_menu_paste_transpose_inside_selection_anchors_top_left`.
- **State:** fixed (`12a456598`).

### F14: Unselected active Table B overwritten at `(0,0,0)` by Paste/Paste Transpose (`F14a`, Decision #1) and whole-table copied to clipboard by `toolbar.cut` (`F14b`)
- **Severity:** `P1`
- **Location:** `crates/ui-egui/src/egui_shell/intents/executors/clipboard.rs:130-197`, `apps/curvebook/src/desktop_host/runtime_clipboard.rs:457,779-786`
- **What the user sees:** Selecting cells on Table A then switching to Table B via Navigator (zero cells visibly selected on Table B): (`F14a`) `toolbar.paste` / `Edit > Paste` / `Paste Transpose` overwrite unselected `Table B(0,0,0)`; (`F14b`) `toolbar.cut` overwrites the OS clipboard with the entire unselected Table B including headers (`"A\tB\tC"`).
- **Smallest case:** `vt_grid_table_switch_unselected_target_and_selected_scope`, `vt_recent_paste_transpose_reverse_unselected_and_hidden_isolation`, `vt_grid_f14a_unselected_table_b_paste_tripwire`, `vt_recent_f14a_unselected_table_b_paste_transpose_tripwire`.
- **State:** fixed (`F14b` `12a456598`, `F14a` `af6521667` per maintainer Decision #1; both tripwires converted to normal passing guards).

### F15: MV-only and table-dialog menus & Command Palette entries stay enabled on incompatible/non-table views and target hidden Table A
- **Severity:** `P1`
- **Location:** `crates/ui-egui/src/control_io/ui_commands/sheet_dialogs.rs:856-935`, `crates/ui-egui/src/menus/tooltips.rs`, `crates/ui-egui/src/egui_shell/command_palette/routing.rs`, `crates/ui-egui/src/egui_shell/top_chrome/dropdowns.rs` (`CommandDropdownBuilder::cmd_opt`)
- **What the user sees:** With MV Table A hidden and Column Table B (or Results/Graph/Info/Layout/Welcome Hub) visible, `Change > Recode Levels`, `Insert > Calculated Variable`, `Change > Decimal Format`, `Insert > Insert Column or Rows…`, and Command Palette `table.setVariableRole` stay enabled and target hidden Table A. (Also `CommandDropdownBuilder::cmd_opt` calls `ui_command_enabled_for_doc` whose `_ => true` leaves engine commands in toolbar dropdowns enabled on non-table views, the shared root cause of `F4`.)
- **Smallest case:** `vt_recent_mv_dialogs_isolated_when_other_table_is_visible`, `vt_recent_table_dialogs_isolated_on_non_table_and_welcome_views`, `vt_grid_toolbar_paste_special_and_cut_isolated_on_non_table_sheets`.
- **State:** fixed (`d2088e244`).

### F16: Stale `r15_4_multi_grid_aux` X-selection across split panes causes `Exclude with Reason...` to exclude an unselected X-cell instead of visibly selected Y-cells
- **Severity:** `P1` (Step 5 blind search `vt-blind-ui` #2)
- **Location:** `crates/ui-egui/src/egui_shell/data_grid/mod.rs:189-214`, `crates/ui-egui/src/egui_shell/transform_modals/exclude_reason.rs:26-35,65-85`
- **What the user sees:** Click X-cell `(0,0)` on `XY1` in Primary, swap `XY1` to Secondary, click Y-cell `(2,1,0)`, open `Exclude with Reason...` and confirm -> stale cached Primary X-selection excludes unselected X-cell `(0,0)` while leaving selected Y-cell `(2,1,0)` untouched.
- **State:** fixed (`f517b0cbf`).

### F17: Split-view presets (`Data + Results`, etc.) and close-then-reopen desync `focused_split_pane` from `doc.active_sheet_id`
- **Severity:** `P1` (Step 5 review `vt-reviewer` #1)
- **Location:** `crates/ui-egui/src/egui_shell/intents/executors/shell_commands.rs:176-198`
- **What the user sees:** With Secondary (`Table B`) focused in `A | B`, switching to `Data + Results` (`A | R`) leaves `focused_split_pane = Secondary` (`R` highlighted) while `doc.active_sheet_id` stays hidden `Table B`; closing split while Secondary focused and reopening `Compare Side-by-Side` similarly desyncs visible focus from `active_sheet_id`.
- **State:** fixed (`f517b0cbf`).

### F18: Discontiguous `selected_ranges.len() > 1` (`> 4,096`-cell table `Cmd+A` minus a `Ctrl+Click` hole) still overwrites deselected holes in UI paste paths
- **Severity:** `P1` (Step 5 review `vt-reviewer` #2)
- **Location:** `crates/ui-egui/src/grid_view/navigation/mod.rs:367-370`, `crates/ui-egui/src/egui_shell/intents/executors/clipboard.rs:203`, `crates/ui-egui/src/egui_shell/data_grid/shortcuts.rs:259`, `crates/ui-egui/src/interaction/keyboard.rs:154`
- **What the user sees:** On a large table (`> 4,096` cells), `Cmd+A` then `Ctrl+Click` to deselect `(1,0)` stores disjoint blocks in `selected_ranges` (`len > 1`); pasting via `Cmd+V`/toolbar/menu still overwrites deselected hole `(1,0)`.
- **State:** fixed (`f517b0cbf`).

### F19: Pending inline edit races with Trailing Studio (`Exclude`/`Include`) & Leading Dock (`Duplicate Sheet`), Secondary inline edits bypass shortcut suppression, and `Window > Cycle Pane` skips `commit_open_edit`
- **Severity:** `P1` (Step 5 review `vt-reviewer` #3/#5b & `vt-blind-ui` #5a/#5b/#5c)
- **Location:** `crates/ui-egui/src/egui_shell/inspect_bridge/{shell_frame.rs:280,340,366,412,638,input.rs:943,1221,1338}`, `crates/ui-egui/src/egui_shell/center_stage/mod.rs:771-798`
- **What the user sees:** Clicking Table Inspector `Exclude`/`Include` or Navigator `Duplicate Sheet` during an open inline cell edit runs before the edit commits (un-excluding the cell or duplicating stale data); Secondary inline edits miss `text_edit_focused`/`suppress_restore`; `Window > Cycle Pane` (`ui.pane.cycle`) switches panes without committing an open inline edit.
- **State:** fixed (`f517b0cbf`).

### F20: `shared_engine_to_ui_route` & `contextual_command_params` inject explicit `sheet_id`, bypassing `F5`/`F6` overlay/modal guards and `F10` unselected-table guard
- **Severity:** `P1` (Step 5 review `vt-reviewer` #4)
- **Location:** `crates/ui-egui/src/control_io/host_routing/{context_params.rs:146,155,361,command_routes.rs:117-120,172}`, `crates/ui-egui/src/control_io/ui_commands/table_and_graph.rs:182-183,209,232-234`
- **What the user sees:** `table.excludeCellsWithReason` / `table.setCalculatedVariable` / `ui.table.openFormulaBar` inject explicit `sheet_id` without checking `is_sheet_stage_interactive`, opening modals behind overlays/modals or 0-cell `ExcludeWithReason` on unselected Table B.
- **State:** fixed (`a37979d2a`).

### F21: `handle_shell_global_shortcuts` falls through and executes blocked commands when `resolve_shell_command_route` returns `None`
- **Severity:** `P1` (Step 5 review `vt-reviewer` #5a)
- **Location:** `crates/ui-egui/src/egui_shell/inspect_bridge/shell_frame.rs:771-784`, `crates/ui-egui/src/egui_shell/command_palette/routing.rs:201-222`
- **What the user sees:** When `resolve_shell_command_route` returns `None` to reject a stage-obscured or wrong-sheet command (`table.setVariableRole`, `table.pasteLink`, `edit.pasteImage`, `edit.pasteResultTable`), `shell_frame.rs` falls into `else` and still pushes the command intent.
- **State:** fixed (`f517b0cbf` + `a37979d2a`).

### F22: `interaction/keyboard.rs` & `text_fields.rs` overlay, pane, and split-focus gaps (`table.paste`, `Cmd+E`, `Delete`/`Backspace`, `resolve_*_sheet_for_shortcut`)
- **Severity:** `P1` (Step 5 blind search `vt-blind-host` #3/#4 & `vt-reviewer` #6)
- **Location:** `crates/ui-egui/src/interaction/{keyboard.rs:18-71,190-201,347-364,376-388,412-433,text_fields.rs:719-729}`
- **What the user sees:** Headless `table.paste` uses `resolve_data_sheet_id` (targeting hidden Table A); `Cmd+E` omits Welcome/Gallery/Launcher checks; `Delete`/`Backspace`/typing omit `launcher_open` & `active_pane == MainCanvasOrGrid`; `resolve_*_sheet_for_shortcut` ignore `focused_split_pane == Secondary` and `"result.sec."`.
- **State:** fixed (`f517b0cbf`).

### F23: Pending Info-Notes edit buffer is not scoped to `SheetId` and overwrites a second `InfoSheet`
- **Severity:** `P1` (Step 5 blind search `vt-blind-host` #5)
- **Location:** `crates/ui-egui/src/interaction/text_fields.rs:160-172,210-222,338-364`
- **What the user sees:** Editing notes on InfoSheet 1 and switching to InfoSheet 2 before flush commits InfoSheet 1's buffered notes onto InfoSheet 2, and `ensure_text_field_buffer` reuses InfoSheet 1's stale text buffer on InfoSheet 2.
- **State:** fixed (`f517b0cbf`).

### F24: Results sheet Copy reads wrong split pane's active tab, discontiguous selection, and collapsed sections
- **Severity:** `P1` (Step 5 blind search `vt-blind-ui` #6)
- **Location:** `crates/ui-egui/src/dialogs_canvas/results_hooks.rs:85-126`
- **What the user sees:** In `Results R | Results R`, copying from Primary while Secondary has a discontiguous selection copies Secondary's cells, and copying from Secondary on Tab 2 copies Primary's Tab 0.
- **State:** fixed (`f517b0cbf`).

### F25: Remaining overlay & non-table gating gaps (Undo/Redo, Copy, Copy-for-Slides, `convertArchetype`/`randomSampleRows`/sheet mutators, and hidden `.first()` graph/layout/cluster mutators)
- **Severity:** `P1` (Step 5 review `vt-reviewer` #6 + `vt-blind-ui` #3 + `vt-blind-host` #6/#8)
- **Location:** `menus/tooltips.rs`, `top_chrome/tier2_groups/`, `command_palette/routing.rs`, `control_io/host_routing/`, `control_io/ui_commands/`, `inspect_bridge/shell_frame.rs`, `apps/curvebook/src/{gui_window/intent_dispatch.rs,desktop_host/runtime_clipboard.rs}`
- **What the user sees:** Undo/Redo and Copy execute behind Welcome/Launcher/Gallery; `Convert Table Format`, `Random Sample`, `sheet.{delete,freeze,duplicate,addFloatingNote}`, `edit.pasteGraphStyle` (`Alt+Cmd+V`), `edit.pasteResultTable`, `ui.graph.{updateFigureStyle,compactLetterDisplay}`, `ui.layout.distribute`, `layout.{alignOrigins,removePanel,reorderPanel,distribute,equalizeScaling}`, `ui.result.appendClusterColumn`, and `ui.analyze.quick` run behind overlays or fall back to hidden `.first()` sheets. (Also restoring `table.pasteLink` `target_sheet_id: None` on Graph in `command_routes.rs` preserves existing `desktop_host/tests.rs:121` while keeping menu/toolbar/palette disabled per `F4`.)
- **State:** fixed (`7e0d60284` + `f517b0cbf` + `a37979d2a`).

### F26: `ui.info.removeConstant` deletes unselected `.last()` constant (`F26b`, Decision #2), ignores Secondary split-pane selection, and leaks stale `selected_row` across Info sheets (`F26a`)
- **Severity:** `P1` (Step 5 blind search `vt-blind-ui` #4 & `vt-blind-host` #7)
- **Location:** `crates/ui-egui/src/control_io/ui_commands/table_and_graph.rs:621-652`, `crates/ui-egui/src/menus/tooltips.rs:586`
- **What the user sees:** On an Info sheet with no constant selected (or in Secondary split pane, or after switching Info sheets), `Change > Remove Constant` silently deletes the last constant or wrong row, and remains enabled behind overlays.
- **State:** fixed (`F26a` `a37979d2a` + `8eb20fb27`, `F26b` `af6521667` per maintainer Decision #2; tripwire converted to normal passing guard).

### F27: Split-view Layout Z-order commands fall back to Primary pane's selected panel when Secondary pane has no selection
- **Severity:** `P2` (Step 5 blind search `vt-blind-ui` #7)
- **Location:** `crates/ui-egui/src/control_io/ui_commands/table_and_graph.rs:727-768`, `crates/ui-egui/src/menus/tooltips.rs:622-646`
- **What the user sees:** In `Layout 1 | Layout 1` with Panel 0 selected in Primary and nothing selected in focused Secondary, `Arrange > Order > Bring to Front` silently reorders Primary's Panel 0 (and executes behind overlays).
- **State:** fixed (`a37979d2a`).

### F28: Split-view in-sheet Find (`Cmd+F`) highlights and scrolls unfocused Primary pane when Secondary pane is focused
- **Severity:** `P2` (Step 5 blind search `vt-blind-ui` #8)
- **Location:** `crates/ui-egui/src/egui_shell/center_stage/mod.rs:594-662`, `crates/ui-egui/src/egui_shell/intents/executors/find_replace.rs:76-80`, `crates/ui-egui/src/control_io/ui_commands/table_and_graph.rs:1040`
- **What the user sees:** In `Table A | Table B` (or `Table A | Results R`), focusing Secondary and running `Cmd+F` highlights and scrolls unfocused Primary `Table A` instead of Secondary (and `Select Excluded Cells` scrolls only Primary).
- **State:** fixed (`f517b0cbf` + `a37979d2a`).

### F29: Desktop-host split-pane right-click intent ordering, `MacMenuFingerprint`, window-switch grid edit flush, live-control secondary edit, background-guard read-only allowlist, and UI/test hardening
- **Severity:** `P2` (Step 5 blind search `vt-blind-host` #1/#8 & `vt-reviewer` #8/#9/#10/#11/#12)
- **Location:** `apps/curvebook/src/{gui_window/intent_dispatch.rs,desktop_host/session.rs,gui_window.rs,gui_window/window_switcher.rs,live_control/ui_dispatch.rs}`, `crates/ui-egui/src/{egui_shell/top_chrome.rs,egui_shell/top_chrome/tier2_groups/shared.rs,control_io/ui_commands/table_and_graph.rs:513}`, `apps/curvebook/tests/desktop_suite/visible_target_host.rs:1049`, `crates/ui-egui/tests/human_wf_suite/visible_target_grid/`
- **What the user sees:** In desktop host, `commit_pending_intents` runs `host_paste`/`host_cut`/`host_copy` before `SelectSheet` commits on Secondary right-click; `MacMenuFingerprint` misses split focus & overlays; window switching drops pending grid inline edits; `live_control` ignores secondary inline edits; `command_may_mutate_for_background_guard` falsely blocks 3 read-only `ui.*` commands; `toolbar.sort` ignores frozen/`<2`-row disablement; `dispatch_ui_table_clear` omits X-range row clamp; `visible_target_host.rs:1049` used a silent `if` guard instead of `assert!`.
- **State:** fixed (`7e0d60284` + `f517b0cbf` + `a37979d2a`).

### F30: Split View `focused_split_pane` vs `doc.active_sheet_id` desyncs after `sheet.delete` or `edit.undo`/`edit.redo`
- **Severity:** `P1` (Step 5 Round-2 blind search `vt-blind-r2` #1)
- **Location:** `crates/ui-egui/src/app_commands.rs:444-479,515-520,543-544`
- **What the user sees:** Deleting the focused Secondary sheet (`sheet.delete`) or undoing creation of a Secondary sheet (`edit.undo`) reverts `doc.active_sheet_id` to Primary while leaving `focused_split_pane = Secondary`, so Secondary shows the active focus bar while toolbar/menu/palette commands mutate unfocused Primary.
- **State:** fixed (`787d887a5`).

### F31: MV Formula Bar retains & steals keyboard focus on `MV_A` across `F6` split-pane switch and survives Undo/Redo/Open/New
- **Severity:** `P1` (Step 5 Round-2 blind search `vt-blind-r2` #2)
- **Location:** `crates/ui-egui/src/egui_shell/center_stage/mod.rs:789-845,992-1155`, `crates/ui-egui/src/app_commands.rs:444-479`
- **What the user sees:** Opening the Formula Bar on `MV_A` in split view `MV_A | Table B` and pressing `F6` visibly focuses `Table B`, but `MV_A`'s formula bar keeps/steals keyboard focus so typing + `Enter` mutates `MV_A` (`table.setCalculatedVariable`). Also survives `edit.undo`/`project.open`/`project.new`.
- **State:** fixed (`787d887a5` + `d2167cb71`).

### F32: `secondary_info_view` omitted from `reset_ephemeral_project_state()`, leaking stale drafts/edits across Undo/Redo/Open/New
- **Severity:** `P1` (Step 5 Round-2 blind search `vt-blind-r2` #3)
- **Location:** `crates/ui-egui/src/app_commands.rs:445`
- **What the user sees:** Unsaved notes drafts, inline constant edits, and row selections in Secondary `InfoSheet` survive `edit.undo`/`project.open`/`project.new` and overwrite the undone or newly opened `InfoSheet`.
- **State:** fixed (`787d887a5`).

### F33: `graph.applyCanvasPreset`, `layout.applyCanvasPreset`, and `menu_parity` `ui.canvas.applyPreset` fall back to hidden `.first()` Graph/Layout from Data/Results/Info sheets (`F33a` fixed; `F33b` host fallback Decision #3)
- **Severity:** `P1` (Step 5 Round-2 review `vt-reviewer-2` #1)
- **Location:** `crates/ui-egui/src/menus/tooltips.rs:278-290`, `crates/ui-egui/src/control_io/host_routing/{context_params.rs:141-146,command_routes.rs:194-196}`, `crates/ui-egui/src/egui_shell/top_chrome/menu_parity.rs:1055-1062`
- **What the user sees:** Running `graph.applyCanvasPreset` / `layout.applyCanvasPreset` or menu `ui.canvas.applyPreset` from a Data/Results/Info sheet resizes a hidden `.first()` Graph or Layout.
- **State:** fixed (`F33a` `8eb20fb27` + `55dc8ec8c`, `F33b` `af6521667` per maintainer Decision #3; tripwire converted to normal passing guard).

### F34: `handle_grid_key_down` & `handle_grid_text_input` read `doc.active_sheet_id` instead of `resolve_data_sheet_for_shortcut(app)`
- **Severity:** `P1` (Step 5 Round-2 review `vt-reviewer-2` #2)
- **Location:** `crates/ui-egui/src/grid_view/navigation/input.rs:297,459,469,500`
- **What the user sees:** In split view with Secondary focused (`focused_split_pane = Secondary`) while `doc.active_sheet_id` points to Primary, `interaction::handle_key_down` (`Delete`/`Backspace`/typing) mutates unfocused Primary instead of focused Secondary.
- **State:** fixed (`787d887a5`).

### F35: Graph/Layout/MV Tier-2 toolbar buttons omit `stage_visible`/`!active_frozen` and `graph.addAnnotation`/`layout.addPanel`/`*insertImage`/`transform.run` omit stage/active-sheet gates (`F35a` fixed; `F35b` non-figure `insertImage` fallback Decision #4)
- **Severity:** `P1` (Step 5 Round-2 review `vt-reviewer-2` #4 & Round-3 review `vt-reviewer-3` #2)
- **Location:** `crates/ui-egui/src/egui_shell/top_chrome/tier2_groups/contextual.rs`, `crates/ui-egui/src/menus/tooltips.rs`, `crates/ui-egui/src/control_io/host_routing/{context_params.rs,command_routes.rs}`, `crates/ui-egui/src/egui_shell/command_palette/routing.rs`
- **What the user sees:** Behind Portfolio Gallery or Welcome Hub Launcher (or on frozen figures), `toolbar.draw_shape`, `toolbar.write_text_box`, `toolbar.write_image`, `toolbar.transform_run`, `toolbar.normalize_simulate`, `toolbar.table_from_tab`, `toolbar.change_data`, `toolbar.recalculate*`, and `toolbar.pairwise*` remain enabled and act on hidden/frozen sheets; `graph.addAnnotation` and `layout.addPanel` fall back to hidden `.first()` figures from non-figure sheets.
- **State:** fixed (`F35a` `8eb20fb27` + `66fa1cea0` + `1afd638f7`, `F35b` `af6521667` per maintainer Decision #4; tripwire converted to normal passing guard).

### F36: Desktop-host `intent_dispatch.rs` `:variant`/Result `WorkspaceCopy`/`sheet.unfreeze`/same-frame edit gaps, `MacMenuFingerprint` missing 2 fields, and dead test assertion
- **Severity:** `P2` (Step 5 Round-2 review `vt-reviewer-2` #5/#6/#7)
- **Location:** `apps/curvebook/src/gui_window/intent_dispatch.rs:200-215,627,848,864,954-958`, `apps/curvebook/src/gui_window.rs:163-242`, `crates/ui-egui/src/control_io/host_routing/command_routes_tests.rs:351-354`
- **What the user sees:** `ui.split.toggle:two_up` bypasses background open-edit guard; Result `WorkspaceCopy` leaves `runtime.clipboard_text` stale; `sheet.unfreeze` pre-flushes open edits before rejection; same-frame grid inline edit misses `has_open_grid_inline_edit()`; `MacMenuFingerprint` omits `info_remove_constant_enabled` & `copied_graph_style`.
- **State:** fixed (`55dc8ec8c` + `8eb20fb27`).

## Final report

```text
IMPROVEMENT RUN 2026-12-29 · class visible-target
Started / deadline / ended: 2026-12-29 18:50:15 CET / 2026-12-29 22:50:15 CET / 2026-12-29 22:00:04 CET
Result: Built 58 human-path and desktop-host visible-target guards catching 5 of 5 historical bugs on old code, fixed 32 findings completely plus the uncontested halves of 4 split findings across 4 review/blind-search rounds, and isolated 4 pre-existing-test behavioral decisions under 5 strict should-panic tripwires.
Guard: human_wf_suite::{visible_target_grid,visible_target_split} (44 tests, 12.42s) + desktop_suite::visible_target_host (14 tests, 2.39s) · 58 guard tests (including seeded state-machine fuzzers and sheet-pair/overlay/modal matrices) + 18 companion unit tests · 14.81s combined
Proof on old code: 5 of 5 known bugs caught · missed: none (on 2b4a344b1: CB-1819, CB-1877, CB-1963 plus bonus CB-1876 caught across visible_target_host 0/12, visible_target_grid 1/12, visible_target_split 3/8; on 8d4a55a43: CB-2088, CB-2117 caught across visible_target_split 3/8, visible_target_host 3/12, visible_target_grid 2/12; zero assertion edits)
Found today: 36 (30 P1, 6 P2) · fixed 32 completely + 4 split-fixed (F14b, F26a, F33a, F35a) · left 4 decision-gated halves (F14a, F26b, F33b, F35b, guarded by 5 strict #[should_panic] tripwires)
Blind search: 3 independent blind-search passes (vt-blind-ui, vt-blind-host, vt-blind-r2) found 11 distinct violations across F16, F19, F22–F24, F26–F32 plus independently rediscovered F14a; all uncontested violations were fixed and guarded, while data_grid headers/context menus, leading_dock, family_pane, results_view, trailing_studio, canvas_view, FileDropped, and multi-window host routing verified clean
Checks: cargo clippy --locked -p curvebook-ui-egui -p curvebook --all-targets -j 6 -- -D warnings PASS (0 warnings); cargo test --locked -p curvebook-ui-egui --lib PASS (663/663); human_wf_suite PASS (167/167; 44/44 visible-target guards in 12.42s); ui_shell_suite PASS (916/916, 6 pre-existing ignored); cargo test --locked -p curvebook --lib PASS (182/182); desktop_suite PASS (149/149; 14/14 visible_target_host in 2.39s); total 2,077 passed, 0 failed; cargo fmt --all -- --check PASS; 15/15 xtask gates PASS (licenses, layers, status, cleanroom, brands, secrets, telemetry, commands --check, schemas --check, i18n-report, assets, design-tokens, citations, version, screenshots --check); not run: workflow shell/YAML linters in `xtask ci quick` (actionlint and shellcheck not installed in PATH) and cargo-deny (not installed locally); hosted CI covers full workspace + Linux/macOS/Windows
Pull request: https://github.com/HauserGroup/curvebook/pull/746 (draft, branch bugfix/run-2026-12-29-visible-target)
Decisions for you: 1. F14a: When switching to another Data Table without clicking a cell, should Paste / Paste Transpose refuse until a cell is selected (updating runtime_clipboard.rs:779-786), keep defaulting to (0, 0, 0), or visibly auto-select (0, 0, 0) on sheet switch? 2. F26b: When no constant row is selected on an Info sheet, should Remove Constant refuse until a row is selected (updating shell_chrome.rs:4162-4174), or keep removing the last constant? 3. F33b: Should direct host/shell dispatch of graph.applyCanvasPreset, layout.applyCanvasPreset, and ui.canvas.applyPreset also refuse on non-matching/non-figure sheets (updating host_routing/mod.rs:100-139, dialogs_canvas/tests.rs:595, and command_routing.rs:371-374; menus, toolbar, and Command Palette already enforce active figure sheets)? 4. F35b: Should Insert > Object > Insert Image (graph.insertImage / layout.insertImage) disable and refuse on non-figure sheets such as Data Tables (updating import_export.rs:809-846; overlays, modals, and frozen figures already block it)?
Not done: nothing (only the 4 maintainer decisions above remain, each guarded by strict #[should_panic] tripwires)
Next class: degenerate-data (last open row in docs/audit/classes.md; draft PR #748 is already open)
```
