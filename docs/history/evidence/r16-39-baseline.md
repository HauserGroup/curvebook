# R16.39 Phase 0 — Test-Suite Compaction Baseline

> **Date:** 2026-12-03 · **Base `main` commit:** `ecb628f29ffbf41a42db6044ac821da7e49394a0` (`ecb628f`) · **Toolchain:** `rustc 1.99.1` (LLVM `23.1.1`) · **Coverage tooling:** `cargo-llvm-cov 0.9.1` + Homebrew `llvm@23` (`23.1.6`)

Dated measurement baseline for `R16.39` (test-suite compaction & declarative table consolidation). Recorded here rather than in `docs/ROADMAP.md` so roadmap tables stay uncluttered.

## 1. `cargo xtask stats --exact` Snapshot

Target crates (`6`) and workspace total at `ecb628f`:

| Package | Path | Layer | Files | SLOC | Prod | Test | `xtask` tests | `proptests` |
|---|---|---|---:|---:|---:|---:|---:|---:|
| `curvebook-ui-egui` | `crates/ui-egui` | L6 | 268 | 180,228 | 120,753 | 59,331 | 851 | 0 |
| `curvebook-engine` | `crates/engine` | L5 | 77 | 66,954 | 38,203 | 28,677 | 443 | 2 |
| `curvebook-stats` | `crates/stats` | L2 | 93 | 74,684 | 48,112 | 26,543 | 337 | 1 |
| `curvebook-fit` | `crates/fit` | L2 | 65 | 51,945 | 34,667 | 17,246 | 354 | 6 |
| `curvebook-format` | `crates/format` | L3 | 58 | 45,407 | 29,507 | 15,864 | 300 | 4 |
| `curvebook` | `apps/curvebook` | exempt | 35 | 19,775 | 8,763 | 10,997 | 177 | 0 |
| **Workspace TOTAL (all 21 packages)** | `.` | — | **940** | **649,152** | **417,792** | **230,557** | **3,907** | **18** |

## 2. Exact Compiled Test Counts (`cargo test --locked -p <crate> --tests -- --list`)

Counts across unit and integration test binaries (`--tests` excludes doc-tests):

| Package | Total compiled tests | Per-binary breakdown (`cargo test --tests -- --list`) |
|---|---:|---|
| `curvebook-ui-egui` | 849 | `255 + 92 + 78 + 3 + 421` |
| `curvebook-engine` | 443 | `83 + 360` |
| `curvebook-stats` | 336 | `26 + 306 + 4` |
| `curvebook-fit` | 353 | `54 + 290 + 9` |
| `curvebook-format` | 300 | `34 + 266` |
| `curvebook` (`apps/curvebook`) | 177 | `44 + 16 + 10 + 10 + 19 + 78` |
| **6-crate subtotal** | **2,458** | — |

*(Small differences of 1–2 tests vs `xtask stats --exact` reflect `#[cfg(...)]`-gated tests and macro-expanded test attributes.)*

## 3. Source Coverage (`lcov`) Baseline

`rustup` on this host does not include `llvm-tools-preview`, so coverage was collected with `cargo-llvm-cov 0.9.1` pointed at Homebrew `llvm@23` (matching `rustc`'s LLVM 23):

```sh
LLVM_COV=/opt/homebrew/opt/llvm@23/bin/llvm-cov \
LLVM_PROFDATA=/opt/homebrew/opt/llvm@23/bin/llvm-profdata \
cargo xtask coverage -p <crate>
```

Per-crate `lcov.info` and `summary.json` snapshots were archived out-of-tree under the session scratch directory (`r16-39-baseline-lcov/<crate>.{lcov.info,summary.json}`) for line-by-line `DA` set-diffing in Phases 1B–4:

| Package | Status | Lines covered | Functions covered | Regions covered | Notes |
|---|---|---:|---:|---:|---|
| `curvebook-stats` | PASS (`xtask coverage`) | `46,148 / 64,097` (72.0%) | `3,464 / 5,171` (67.0%) | `97,708 / 132,670` (73.6%) | Clean `cargo xtask coverage -p curvebook-stats` |
| `curvebook-fit` | PASS (`xtask coverage`) | `32,029 / 52,896` (60.6%) | `2,995 / 4,917` (60.9%) | `65,758 / 105,762` (62.2%) | Clean `cargo xtask coverage -p curvebook-fit` |
| `curvebook-format` | PASS (`xtask coverage`) | `27,669 / 45,297` (61.1%) | `3,040 / 4,795` (63.4%) | `53,202 / 89,119` (59.7%) | Clean `cargo xtask coverage -p curvebook-format` |
| `curvebook-engine` | PASS (`xtask coverage`) | `121,302 / 201,437` (60.2%) | `11,033 / 18,159` (60.8%) | `243,504 / 415,243` (58.6%) | Clean `cargo xtask coverage -p curvebook-engine` |
| `curvebook` (`apps/curvebook`) | PASS (`xtask coverage`) | `95,436 / 312,544` (30.5%) | `9,343 / 28,294` (33.0%) | `179,298 / 625,498` (28.7%) | Clean `cargo xtask coverage -p curvebook` |
| `curvebook-ui-egui` | PARTIAL (filtered `llvm-cov`) | `190,614 / 311,481` (61.2%) | `16,756 / 28,028` (59.8%) | `369,643 / 624,745` (59.2%) | Unfiltered `cargo xtask coverage -p curvebook-ui-egui` exited 100 on 2 pre-existing `ecb628f` failures in `r15_shell_suite` (`graph_presets::r16_20_desktop_picker_and_headless_set_kind_parity_undo_and_rejection`, `manual_menu_paths::manual_bold_menu_paths_match_curated_menu_tree`); baseline `lcov.info` captured via `cargo llvm-cov nextest --locked --no-report -p curvebook-ui-egui -E 'not (test(r16_20_desktop_picker_and_headless_set_kind_parity_undo_and_rejection) | test(manual_bold_menu_paths_match_curated_menu_tree))'` |

## 4. Final Post-Phase-4 Summary

> **Date:** 2026-12-03 · **Base branch commit:** `2ef76663` (`refactor/r16-39-mcp-cli-tests`) · **Toolchain:** `rustc 1.99.1` (LLVM 23 sysroot `llvm-profdata` + `llvm-cov`)

Phase 4 compacted `crates/mcp/tests/` (`common/mod.rs` plus `protocol_and_usability.rs`, `live_attach_and_parity.rs`, `mcp_surface.rs`, `mcp_e2e.rs`, `file_formats_and_export.rs`, `gui_tools_surface.rs`, `pzfx_and_archive_export.rs`) and `apps/curvebook-cli/tests/` (`common/mod.rs` plus `convert_and_info.rs`, `batch_and_direct_commands.rs`, `mcp_stdio_and_headless.rs`, `cli_v2_and_mcp_smoke.rs`, `workflow_guides.rs`, `path_policy_and_mcp_workdir.rs`) into shared fixtures and declarative tables (`RpcCase`, `ToolCallCase`, `ExportFixture`, `RecordingGuiHost`, `CliCase`, `run_json`), leaving security/property/regression/compatibility/brand/perf gates untouched.

### Phase 4 `cargo xtask stats --exact` Deltas (vs. `2ef76663` baseline)

| Package | Test files touched | Diff (`git diff --shortstat`) | Baseline SLOC (prod / test) | Post-Phase-4 SLOC (prod / test) | Test SLOC delta | Compiled tests (`--tests`) |
|---|---|---|---:|---:|---:|---:|
| `curvebook-mcp` | 8 | `+2,596 / -3,322` (`-726` lines) | `15,364` (`8,307` / `7,042`) | `14,938` (`8,307` / `6,616`) | `-426` (`-6.0%`) | `120` (`25` unit + `95` `mcp_suite`, unchanged; `1` proptest) |
| `curvebook-cli` | 7 | `+1,487 / -2,192` (`-705` lines) | `11,687` (`3,566` / `8,100`) | `11,238` (`3,566` / `7,651`) | `-449` (`-5.5%`) | `108` (`29` unit + `75` `cli_suite` + `4` `pdf17_and_perf_gate`, unchanged) |
| **Phase 4 total** | **15** | **`+4,083 / -5,514` (`-1,431` lines)** | **`27,051` (`11,873` / `15,142`)** | **`26,176` (`11,873` / `14,267`)** | **`-875` (`-5.8%`)** | **`228` (`0` retired)** |

Post-Phase-4 workspace total (`cargo xtask stats --exact`): `896` files, `661,390` SLOC, `430,216` prod, `230,362` test, `4,025` tests, `18` proptests.

### Line-by-Line Production `lcov` `DA:` (>0 Hits) Diff

`cargo-llvm-cov` was not installed on the Linux host, so baseline (`2ef76663`) and post-Phase-4 coverage profiles were captured with `RUSTFLAGS="-C instrument-coverage"`, `CARGO_INCREMENTAL=0`, `umask 0022`, and sysroot `llvm-profdata merge --failure-mode=warn -sparse` + `llvm-cov export -format=lcov` over all compiled unit/integration/binary executables (`curvebook-mcp` and `curvebook-cli`), then diffed line-by-line on `SF:` + `DA:<line>,<hits>` (`hits > 0`):

| Package | Source prefix | Baseline covered `DA` (>0) | Post-Phase-4 covered `DA` (>0) | Lost `DA` lines | Gained `DA` lines |
|---|---|---:|---:|---:|---:|
| `curvebook-mcp` | `crates/mcp/src/` | `5,831` | `5,831` | `0` | `0` |
| `curvebook-cli` | `apps/curvebook-cli/src/` | `2,866` | `2,866` | `0` | `0` |

### Retirement Ledger

- **Retired tests:** None (`0` retired in `curvebook-mcp`, `0` retired in `curvebook-cli`). All `120` `curvebook-mcp` tests and `108` `curvebook-cli` tests remain intact with declarative case compaction in place.

