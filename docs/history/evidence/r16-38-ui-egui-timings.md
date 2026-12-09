# R16.38 Incremental Compile & Test-Link Benchmark (`curvebook-ui-egui`)

> **Branch:** `refactor/r16-closeout` (commit `22790ccd`, combining `main` at `f6c12b55` + Wave 1 `R16.32` / `R16.37` / `R16.39` commits `759f1401`..`22790ccd`) · **Date:** 2026-12-03
>
> **Decision:** **Do not split `curvebook-ui-egui` into sub-crates.** All incremental check, build, and test-link medians are well below the `R16.38` decision thresholds (`<= 15 s` for incremental `check`/`build`; `<= 25 s` for incremental `test --no-run`).

---

## 1. Host Environment & Build Configuration

| Property | Value |
|---|---|
| **CPU** | AMD Ryzen 9 9950X 16-Core Processor (16 cores / 32 hardware threads) |
| **Memory** | 89 GiB RAM (69 GiB available), 8.0 GiB swap |
| **Toolchain** | `rustc 1.99.1 (58cf8f9c3 2026-10-13)` (`x86_64-unknown-linux-gnu`, LLVM 23.1.1) |
| **Cargo** | `cargo 1.99.1 (5f94df478 2026-08-27)` |
| **Linker** | `GNU ld (GNU Binutils for Ubuntu) 2.46` (system default; neither `mold` nor `lld` installed) |
| **Dev profile (`Cargo.toml`)** | `[profile.dev]` `opt-level = 1`, `debug = "line-tables-only"`; `[profile.dev.package."*"]` `opt-level = 2`, `debug = false` |
| **Target directory** | Fresh `/tmp/cb-slot-3` (`rm -rf /tmp/cb-slot-3` before clean build; default incremental compilation enabled, `CARGO_INCREMENTAL` unset) |

---

## 2. Benchmark Protocol

1. Wipe `/tmp/cb-slot-3` and time a clean library build:
   - `CARGO_TARGET_DIR=/tmp/cb-slot-3 cargo build --locked -p curvebook-ui-egui`
2. Warm both test targets once so `dev-dependencies` (`curvebook-testkit`, `egui_kittest`) and integration test objects are cached:
   - `CARGO_TARGET_DIR=/tmp/cb-slot-3 cargo test --locked -p curvebook-ui-egui --lib --no-run`
   - `CARGO_TARGET_DIR=/tmp/cb-slot-3 cargo test --locked -p curvebook-ui-egui --test ui_shell_suite --no-run`
3. Run 3 measured iterations (plus a 4th warm follow-up check after `--timings`), each appending a unique single-line comment (`// r16.38 benchmark probe iter N`) to `crates/ui-egui/src/egui_shell/app_modals/mod.rs` and timing in order:
   1. `cargo check --locked -p curvebook-ui-egui`
   2. `cargo build --locked -p curvebook-ui-egui`
   3. `cargo test --locked -p curvebook-ui-egui --lib --no-run`
   4. `cargo test --locked -p curvebook-ui-egui --test ui_shell_suite --no-run`
4. Measure `--timings` breakdown on an incremental build (`cargo build --locked -p curvebook-ui-egui --timings`) and revert `crates/ui-egui/src/egui_shell/app_modals/mod.rs` cleanly (`git checkout --`).

---

## 3. Cold & Warm Baseline Timings

| Phase | Command | Wall Time (s) |
|---|---|---:|
| Clean `ui-egui` lib build | `cargo build --locked -p curvebook-ui-egui` | `60.012` |
| Warm `--lib --no-run` (first compile of `dev-dependencies` + unit tests) | `cargo test --locked -p curvebook-ui-egui --lib --no-run` | `104.974` |
| Warm `--test ui_shell_suite --no-run` | `cargo test --locked -p curvebook-ui-egui --test ui_shell_suite --no-run` | `16.378` |

---

## 4. Incremental Edit Timings (Post-`R16.37` `ui-egui`)

| Command | Iter 1 (s) | Iter 2 (s) | Iter 3 (s) | Iter 4 (s) | Median (Iter 1–3) | Warm Median (Iter 2–4) | Threshold | Status |
|---|---:|---:|---:|---:|---:|---:|---:|---|
| `cargo check --locked -p curvebook-ui-egui` | `22.945`¹ | `1.568` | `1.586` | `4.758` | `1.586` | `1.586` | `<= 15.0 s` | **Pass** |
| `cargo build --locked -p curvebook-ui-egui` | `2.325` | `2.323` | `2.313` | `2.327` | `2.323` | `2.323` | `<= 15.0 s` | **Pass** |
| `cargo test --locked -p curvebook-ui-egui --lib --no-run` | `5.166` | `5.162` | `5.133` | `5.131` | `5.162` | `5.133` | `<= 25.0 s` | **Pass** |
| `cargo test --locked -p curvebook-ui-egui --test ui_shell_suite --no-run` | `1.187` | `1.176` | `1.180` | `1.202` | `1.180` | `1.180` | `<= 25.0 s` | **Pass** |

¹ *Note on Iter 1 `cargo check`:* `clean_build` and `warm_*` ran `cargo build` / `cargo test` (producing `.rlib` artifacts) rather than `cargo check` (which produces metadata-only `.rmeta` artifacts for upstream crates). Consequently, Iter 1 was the first `cargo check` invocation in `/tmp/cb-slot-3` and populated upstream `.rmeta` check caches (`22.945 s`). Subsequent warm `cargo check` runs completed in `1.568 s`–`4.758 s` (median `1.586 s`).

### `--timings` Breakdown (`cargo build --locked -p curvebook-ui-egui --timings`)

From the generated Cargo timing report (`2.332 s` total wall time; `2.27 s` rustc unit duration for `curvebook-ui-egui` with features `["bundled-fonts", "default"]`):

| Section | Start (s) | End (s) | Duration (s) | Share |
|---|---:|---:|---:|---:|
| `frontend` (type-check & MIR) | `0.00` | `1.69` | `1.69` | `74.4%` |
| `codegen` (LLVM + archive emit) | `1.69` | `2.27` | `0.58` | `25.6%` |
| **Total (`curvebook-ui-egui` unit)** | `0.00` | `2.27` | `2.27` | `100.0%` |

---

## 5. Threshold Evaluation & Closeout Decision

- **Incremental `check` median:** `1.586 s` (threshold `> 15 s` — **89.4% below threshold**).
- **Incremental `build` median:** `2.323 s` (threshold `> 15 s` — **84.5% below threshold**).
- **Incremental `--lib --no-run` median:** `5.162 s` (threshold `> 25 s` — **79.4% below threshold**).
- **Incremental `--test ui_shell_suite --no-run` median:** `1.180 s` (threshold `> 25 s` — **95.3% below threshold**).

Even with standard GNU `ld` (no `lld`/`mold`), `[profile.dev]` (`opt-level = 1`, `debug = "line-tables-only"`) combined with the `R16.37` submodule splits (`control_io/`, `import_wizard/`, `grid_view/`, `inspect_bridge/`, `ui_kit/`, `welcome_hub/`) keeps incremental `check` + `build` + test compilation/linking fast (~1.2–5.2 s per command).

**Decision:** Close `R16.38` without splitting `curvebook-ui-egui` into `curvebook-ui-kit` or additional workspace crates. Extracting sub-crates would add `pub` surface exposure and cross-crate trait/orphan-rule friction while offering negligible incremental wall-time savings over the current `1.59 s` `check` / `2.32 s` `build` / `1.18 s` `ui_shell_suite` loop.
