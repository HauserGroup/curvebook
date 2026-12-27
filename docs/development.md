# Development

> **Last updated:** 2026-12-05 · **Change:** added `scripts/setup-dev.sh`, `cargo xtask-full`, optional `.githooks/pre-push.sample`, and local fast-build / worktree hygiene guidance.

## Prerequisites

- **Rust 1.99.1+** (`edition = "2024"`, resolver = `"3"`), pinned in [`rust-toolchain.toml`](../rust-toolchain.toml) (`profile = "minimal"`, components `rustfmt`, `clippy`).
  - Run `rustc --version` and `cargo --version` (and `rustup show active-toolchain`) inside the repository to confirm rustup's proxy selects `1.99.1` (or newer) for both the compiler and Cargo.
  - **macOS Homebrew note:** If both Homebrew `rust` and `rustup` are installed, `/opt/homebrew/bin/{cargo,rustc}` link directly to Homebrew's formula and bypass `rust-toolchain.toml` and `+<toolchain>` selection. Prepend `rustup`'s proxy bin directory (`export PATH="/opt/homebrew/opt/rustup/bin:$PATH"`) ahead of `/opt/homebrew/bin` so `rust-toolchain.toml` takes effect.
- Optional tools:
  - [`cargo-nextest`](https://nexte.st/) — used automatically by `cargo xtask test` and `cargo xtask ci quick` when installed on `PATH` or in `$CARGO_HOME/bin` (`$HOME/.cargo/bin`); falls back to `cargo test`.
  - [`actionlint`](https://github.com/rhysd/actionlint) + [`shellcheck`](https://www.shellcheck.net/) — for `cargo xtask workflows`.
  - [`cargo-llvm-cov`](https://github.com/taiki-e/cargo-llvm-cov) (`cargo install --locked cargo-llvm-cov`) + the `llvm-tools-preview` rustup component — for `cargo xtask coverage` ([Coverage reports](#coverage-reports)).
  - `resvg`, `rsvg-convert`, or ImageMagick (`magick`), plus `iconutil` (macOS) — only when regenerating `assets/app-icon/` via `packaging/icons.sh`.
  - [`rig`](https://github.com/r-lib/rig) + R 4.6.1 — only when re-running the independent R oracle scripts under `crates/*/tests/reference/*.R`. The repository-root [`rproj.toml`](../rproj.toml) pins `R == 4.6.1`, the version the oracle scripts target. Run them through rig from anywhere in the repository, for example `rig run --rscript -f crates/stats/tests/reference/lognormal_anova_kmeans_oracles.R` (scripts that take arguments, such as `nist_reparam_oracles.R`, need `.rvenv/bin/Rscript` directly because `rig run` does not forward script arguments). Plain `Rscript` uses your machine's default R instead. Only `rproj.toml` and `rproj.lock` are committed. On first use, `rig run` generates the git-ignored `.Renviron`, `.rvenvlib/`, and `.rvenv/`. rig's project support is experimental.

## Quick start (building from source)

Build the CLI runner (`curvebook-cli`, which also hosts the `mcp` subcommand) and inspect registered commands:

```sh
# Build the CLI (which also provides the MCP server) and inspect available commands
cargo build --release -p curvebook-cli
./target/release/curvebook-cli --help
./target/release/curvebook-cli commands --group analysis
```

To build or launch the native desktop application from source:

```sh
cargo build --release -p curvebook
# Or run directly:
cargo run --release -p curvebook
```

For stdio MCP server configuration, connection checks, and the end-to-end Welch's *t*-test example, see [`mcp.md`](mcp.md). For pull request guidelines and governance checks, see [`CONTRIBUTING.md`](../CONTRIBUTING.md) and [`AGENTS.md`](../AGENTS.md).

## Everyday commands

See [CI stages and TCP fixture deadlines](ci.md) for the hosted build/run split,
cache behavior, per-test timeouts, and scoped `cargo xtask ci <stage>` commands.

| Task | Command |
|---|---|
| Run the fast pre-PR tier (policy + reverse-dep Clippy + direct-crate tests; `--direct` for inner-loop lint+tests, `--transitive` for rdep tests) | `cargo xtask ci quick [--direct\|--transitive]` |
| Run the default CI gates locally | `cargo xtask ci` |
| Run unit, integration & doctests | `cargo xtask test` |
| Verify crate dependency layers (`L0`–`L7`) | `cargo xtask layers` |
| Verify asset attributions in `ASSETS.md` | `cargo xtask assets` |
| Verify no competitor trademarks in UI/packaging | `cargo xtask brands` |
| Verify clean-room fixture/header rules | `cargo xtask cleanroom` |
| Verify numerical `D1` literature citations | `cargo xtask citations` |
| Verify tool cursor catalog sync (`cursors.toml`) | `cargo test -p curvebook-tools` |
| Enforce OKLab/OKLCH design-token literal ratchet | `cargo xtask design-tokens` |
| Build or verify the offline reference manual (`--check`, `--build-manual`) | `cargo xtask-full docs-site [--check]` |
| Check translation coverage | `cargo xtask i18n-report` |
| Sync desktop UI commands to MCP catalog | `cargo xtask ui-commands` |
| Verify offline corpus & NIST StRD suites (`--fetch` to download) | `cargo xtask corpus` |
| Print per-crate LOC and test statistics | `cargo xtask stats` |
| Write a local source-coverage report (lcov + HTML) | `cargo xtask coverage [-p <crate>]` |
| Build macOS `dist/CurveBook.app` bundle | `cargo xtask bundle` |
| List every `xtask` subcommand (secrets, licences, telemetry, generated docs, …) | `cargo xtask --help` (see also [AGENTS.md](../AGENTS.md) §3) |

## Fast local builds, tooling & worktree hygiene

- **One-command tool bootstrap:** Run `scripts/setup-dev.sh` on Linux `x86_64` to install the exact CI-pinned prebuilt `cargo-nextest`, `actionlint`, `cargo-deny`, and `cargo-about` binaries (SHA-256 verified into `${CARGO_HOME:-$HOME/.cargo}/bin`) and configure `git config core.hooksPath .githooks`. Pass `--check` to audit without modifying anything.
- **Fast Linux linker (`mold` / `lld`) & shared cache (`sccache`):** Install `mold` (or `lld`) and `sccache` and wire them in your **user-global** `~/.cargo/config.toml` (never commit them to the repo's `.cargo/config.toml`, since missing binaries fail the build on CI and other machines):
  ```toml
  [build]
  rustc-wrapper = "sccache"

  [target.x86_64-unknown-linux-gnu]
  rustflags = ["-C", "link-arg=-fuse-ld=mold"]

  [env]
  SCCACHE_CACHE_SIZE = "40G"
  ```
  `sccache` shares compiled dependencies and `CARGO_INCREMENTAL=0` crate artifacts across git worktrees and `/tmp/cb-slot-*` build dirs (bypass for a one-off command with `RUSTC_WRAPPER="" RUSTFLAGS=""`).
- **Worktree target hygiene:** For one-shot verification runs in temporary worktrees (`.cb-worktrees/<task>`), set `CARGO_INCREMENTAL=0` to keep `target/` smaller and delete `target/` before removing the worktree.
- **Full `xtask` alias:** Use `cargo xtask-full <subcommand>` (defined in [`.cargo/config.toml`](../.cargo/config.toml)) instead of typing `cargo run -p xtask --features docs-site --`.
- **Optional pre-push hook:** Copy [`.githooks/pre-push.sample`](../.githooks/pre-push.sample) to `.githooks/pre-push` (`chmod +x`) to run `cargo fmt --all -- --check` and `cargo xtask ci quick --direct` before every push (bypass once with `CURVEBOOK_SKIP_PRE_PUSH=1 git push`).

## Subsystem implementation guides

Before adding or modifying behaviour in any domain crate, read its governing specification:

- [`architecture.md`](architecture.md) — `L0`–`L7` crate graph and dependency boundaries
- [`data-tables-and-transforms.md`](implementation/data-tables-and-transforms.md) — 8 data-table archetypes, subcolumns, exclusions, Info constants, Calculated Variables (`=`), and derived transforms (`crates/doc`, `crates/transform`, `crates/engine`)
- [`statistics-implementation.md`](implementation/statistics-implementation.md) — tail-safe special functions, *p*-value formatting, *t*-tests, 1/2/3-way & Multifactor ANOVA, REML mixed models, multiplicity/FDR, contingency, survival, ROC, GLMs & PCA (`crates/math`, `crates/stats`)
- [`curve-fitting-implementation.md`](implementation/curve-fitting-implementation.md) — Moré Levenberg–Marquardt, weighting, Cauchy robust & ROUT fitting, shared global parameters, Venzon–Moolgavkar profile-likelihood CIs, AICc/*F*-tests, built-in equations & custom equation VM (`crates/fit`)
- [`graphing-and-layouts.md`](implementation/graphing-and-layouts.md) — `GraphSpec -> ChartScene` compiler, nonlinear/discontinuous axes, live pairwise *p*-value brackets, style cloning, Page Layouts & SVG/PDF/PNG/TIFF export (`crates/chart`, `crates/text`, `crates/palette`, `crates/render`, `crates/svg`, `crates/pdf`)
- [`scripting-and-automation.md`](implementation/scripting-and-automation.md), [`control-protocol.md`](control-protocol.md), [`mcp.md`](mcp.md) — `.cbtemplate` batch workflows, `curvebook-cli`, `--control` TCP JSONL, and `curvebook-cli mcp`

## Fonts

Font binaries never live inside this repository ([`AGENTS.md`](../AGENTS.md) › Assets).

- **Staging fonts at build time (`CURVEBOOK_FONTS_DIR` and `fonts/manifest.txt`):** Set `CURVEBOOK_FONTS_DIR` to an absolute directory containing SIL OFL font faces and a `fonts/manifest.txt` file so `crates/text/build.rs` embeds them into `curvebook_text::BUNDLED_FONTS`. Each manifest entry declares a role:
  - `export`: figure export and canvas-preview faces. Every release build (macOS, Windows, Linux, and FreeBSD) stages **Liberation Sans 2.1.5** (Regular, Bold, Italic, Bold Italic; SIL OFL 1.1) in the `export` role with `CURVEBOOK_FONTS_REQUIRED=1`, guaranteeing identical PDF, outlined/embedded SVG, and raster figure output across operating systems. `export` faces never displace platform UI chrome fonts.
  - `ui`: desktop interface chrome faces (per [`design-language.md` V5.8](design-language.md#5-typography)). Linux release packages stage a `ui` face alongside the `export` faces; macOS and Windows release builds omit `ui`-role bundled fonts so the platform system UI face (`SFNS` / `Segoe UI Variable Text` / `Segoe UI`) always leads. On every build, bundled `ui` faces never precede the macOS or Windows system UI face, and `ui` faces never affect figure exports.
  Set `CURVEBOOK_FONTS_REQUIRED=1` to fail the `curvebook-text` build when `CURVEBOOK_FONTS_DIR` is unset, `fonts/manifest.txt` is unreadable, or a listed face is missing.
- **Runtime font loading (`CURVEBOOK_FONTS_DIR` and `--ttf-font`):** `CURVEBOOK_FONTS_DIR` is **also read at runtime** (not build-time only) to supply supplemental `.ttf`/`.otf` faces for characters outside the bundled export repertoire (for example CJK or RTL scripts) before probing host OS fonts. Pass `--ttf-font <path>` (to `curvebook` or to `curvebook-cli convert` / `export`) to override the export font with an external TrueType file embedded as `/FontFile2` in PDF exports; `--ttf-font` is export-only on both CLI and desktop and does not change the interactive canvas preview.
- **Leaving out the bundled fonts:** `curvebook-text`, `curvebook-engine`, and `curvebook-ui-egui` gate embedded font bytes behind the default-on `bundled-fonts` Cargo feature. Embedders can depend on them with `default-features = false`; `curvebook_ui_egui::theme::install_fonts()` then reports `0` bundled faces. `cargo xtask ci` (`ci features`) runs `curvebook-text` tests, compile-checks all `curvebook-ui-egui` targets and runs its `--lib`, `install_fonts`, and doctests, and checks `curvebook-mcp` with `--no-default-features`.

## Logs & environment variables (desktop app)

| Variable | Effect |
|---|---|
| `CURVEBOOK_CONTROL_PORT` | Equivalent to `--control <port>` (`1..=65535`, binds strictly to `127.0.0.1`) |
| `CURVEBOOK_CONTROL_TOKEN` | Bearer token for `--control` / `--control-port` authentication |
| `CURVEBOOK_CONFIG_DIR` | Override platform config/recovery directory (and `control-<port>.token` location) |
| `CURVEBOOK_NO_PREFS` | Skip reading/writing preferences and shared recovery directories when truthy (`1`/`true`/`yes`) |
| `CURVEBOOK_FONTS_DIR` | Build-time: external SIL OFL fonts directory (`fonts/manifest.txt` with `ui`/`export` roles) embedded by `crates/text/build.rs`. Runtime: supplemental `.ttf`/`.otf` directory read before host OS fonts for uncovered characters and UI overrides |
| `CURVEBOOK_FONTS_REQUIRED` | Build-time: fail the `curvebook-text` build when `CURVEBOOK_FONTS_DIR` is unset or a manifest face is missing |
| `CURVEBOOK_ALLOW_OS_GUI_DIALOG` | Allow print preview to launch the host OS dialog (otherwise the PDF spool is only staged) |
| `CURVEBOOK_REQUIRE_CORPUS` / `CURVEBOOK_CORPUS_DIR` | Tests: require the cached NIST StRD corpus / override its location (see below) |
| `CURVEBOOK_REQUIRE_EXTERNAL_VIEWERS` / `CURVEBOOK_REQUIRE_CJK_RTL_FONTS` / `CURVEBOOK_REQUIRE_LOOPBACK` | Tests: fail instead of skipping when `pdftoppm`/`gs`, host CJK and Hebrew/Arabic fonts, or loopback sockets are missing (viewers and loopback are also required whenever `CI` is truthy) |
| `CURVEBOOK_SKIP_LOG` | Tests: file that collects one `SKIP <test>: <reason>` line per skipped test (CI prints it in the job summary) |
| `WGPU_POWER_PREF` / `WGPU_BACKEND` | Graphics adapter overrides honoured by the third-party `wgpu` renderer used by `eframe` (not read by CurveBook code) |

To isolate configuration for test or agent runs, pass `--portable-dir <dir>` (or place a `portable.txt` next to the executable) so preferences, shortcuts, and the recovery journal live under `<dir>/curvebook-data`. CurveBook has no logging framework and reads no `RUST_LOG` filter.

## Cursors

`crates/tools/src/cursors.toml` documents every `Cursor` enum variant in plain behavioural language with its hotspot coordinates (`[x, y]`). `cargo test -p curvebook-tools` (run by `cargo xtask ci tests`) verifies that every `Cursor` variant in `crates/tools/src/lib.rs` has a matching `[[cursor]]` entry in `cursors.toml`.

## Vendor names & clean-room gates

- `cargo xtask brands` fails on competitor vendor or product trademarks in Rust string literals (outside comments and `#[cfg(test)]`), `Cargo.toml` descriptions, `cursors.toml`, and `packaging/` manifests. Use neutral scientific terms ("nonlinear regression", "grouped table", "reference application"); mark genuine file-format compatibility notes with `brand-ok`.
- **Explicit `.prism files` / `.pzfx files` allowance:** lowercase `.prism` and `.pzfx` file extensions (`.prism files`, `.pzfx files`, `.prism`, `*.prism`, `experiment.prism`) are specifically allowed by `cargo xtask brands` on **every** surface—including UI strings, dialogs, documentation, and HTML titles/descriptions—and take precedence over generic clean-room/branding euphemisms. Prefer `".pzfx files"` and `".prism files"` across user-facing documentation and GUI labels where appropriate instead of `"External Archive"` or `"XML Project"`. Bare or capitalised product names and capitalised extension spellings remain flagged.
- The same command rejects the names of external application suites and their infrastructure (`SUITE_BRANDS` in `xtask/src/brands.rs`) in every file outside `xtask/`, and `brand-ok` does not exempt them. The single exception is the non-affiliation disclaimer in `README.md`: a README line carrying `brand-ok` may name the suite itself, but still may not reference its crates or domain.
- `cargo xtask cleanroom` scans all tracked files for vendor copyright notices and vendor-authored XML/project signatures. Never copy text, equation prose, screenshots, or sample `.prism`/`.pzfx` files from proprietary products, and never copy GPL/LGPL/AGPL statistical code.

## Tests & numerical verification

- `cargo xtask test` runs workspace unit and integration tests (`cargo nextest run` when installed on `PATH` or in `$CARGO_HOME/bin`, else `cargo test --workspace --lib --bins --tests`) followed by workspace doctests (`cargo test --workspace --doc`).
- **One general integration test binary per crate (`xtask layers`):** Add new integration tests as submodules inside each crate's single general integration suite (`tests/<crate>_suite/main.rs` or `tests/core_suite/main.rs`), never as new top-level `tests/rNN_*.rs` or `tests/rem_*.rs` binaries (`cargo xtask layers` fails on extra general integration binaries). Separate integration binaries are reserved for `PERFORMANCE_FILTER` (`r10_*`, `human_wf_*`, `*perf*`), `cargo xtask corpus` (`nist_strd`), `.config/nextest.toml` isolated OS/loopback suites (`control_loopback`, `desktop_host_loop`, `macos_clipboard_live`), `ci features` (`install_fonts`), and feature-gated suites (`docs_site`).
- **Earn every test & avoid wave/audit test files:** Add a test only when you can write three lines for it: **guards** (the invariant, in one line), **breaks if** (a plausible change someone could make while fixing, refactoring, or extending the code: a reordered step, an off-by-one, a dropped case, a changed default; deleting the function does not count), and **only this test** (no other test or shared sweep would fail on that change; grep for the function and check). Write the three lines in the PR description for each new test. Prefer behavioural relations, end-to-end invariants, `D1` literature/oracle checks (for numerical routines), hostile-input `proptest!` sweeps, and five-stage `WorkflowRun` checks (for human-path GUI claims) over mirroring internal constants, wiring, or copy-pasted fixture boilerplate. Never create new wave-named or audit-named test files or submodules (`rem_*.rs`, `audit_*_s*.rs`, `wave*_*.rs`, `rNN_*.rs`); add `issue_<N>_*`, feature, and audit-remediation regressions as concise, data-driven table cases directly inside the owning module's unit tests or the crate's existing canonical domain test module, reusing `tests/common/mod.rs` helpers. Never `#[ignore]` or loosen tolerances on an existing test to make a gate green. Test bodies may be rewritten into declarative case tables and shared fixtures. Retiring a test happens only in a PR that changes nothing else and lists every removed or trimmed test on one line each, `path:line  test_name  VERDICT reason`, where the reason is one of: **readable** (the code under test is a few lines with at most one branch and no state carried between calls), **wiring** (it only shows an input reaches a function), **constant** (it asserts a default, constant, getter, or single table entry with no logic in between), **compiler-checked**, **library behaviour** (a dependency decides the outcome), **duplicate of `<surviving test>`** (which must fail on the same breaking change; a journey merely passing through the feature does not count), **combination** (same branches as a kept sibling with different values), or **no real check**. `TRIM` removes some checks from a test and keeps the rest. A maintainer can then object to a single line. Retiring is **never** allowed for `D1` or NIST StRD oracles, degenerate-input cases (`NaN`, `±Inf`, empty, zero variance, singular matrices), security/hostile-input or size-/CRC-cap tests, `proptest!`/fuzz tests, `issue_<N>_*` regressions, single-undo/atomicity regressions, or five-stage `WorkflowRun` checks (`R16.39`).
- **Repository text is a lint, not a test:** A test that only reads tracked files (workflow YAML, packaging scripts, manifests, docs) and asserts their text belongs in the matching `cargo xtask` gate (`workflows`, `policy`, `licenses`, `status`) with a message that says what to fix, not in a crate's test suite. Never repeat pinned hashes, tool versions, or file names as literals in a test; check them against their one source of truth ([`pitfalls.md` #15](pitfalls.md#15-repository-text-tests-failing-ci-on-every-legitimate-bump)).
- **Skip with a reason, and let CI require it:** A test that needs something the machine may lack (an external program, a host font, the NIST StRD corpus, loopback sockets) calls `curvebook_testkit::Requirement::skip(test, reason)` and returns, never a bare `return` or ad-hoc `eprintln!`. Each `CURVEBOOK_REQUIRE_*` variable is three-state: unset, empty, or `0` skips; `1` makes the missing resource a test failure; any other value (`true`, `yes`, a typo) fails with a message naming the variable. CI installs each resource and sets its variable to `1`, so a test that CI can run never passes by skipping, and every skip is listed in the job summary through `CURVEBOOK_SKIP_LOG`.
- Every statistical test (`crates/stats`) and regression model (`crates/fit`) must carry analytical unit tests, certified reference-dataset tests (NIST StRD) with explicit relative/ULP tolerances in `curvebook-testkit`, and property tests covering degenerate inputs.
- When adding a statistical fallback or a one-sided test, add a test that forces the fallback and checks the reported method, and a null-boundary false-positive-rate check.
- **Oracle provenance, evidence kinds & case files ([`R28.3`](ROADMAP.md#r283-oracle-rules-in-developmentmd-and-cimd)–[`R28.12`](ROADMAP.md#r2812-oracle-source-guard-in-cargo-xtask-citations)):** Every `D1` expected value is governed by six rules:
  1. **Kinds of evidence:** Every expected value carries one `kind`:
     - `certified`: NIST StRD certified values.
     - `published`: a value from a peer-reviewed paper, published table, or worked example (for example the NIST/SEMATECH e-Handbook `GEAR.DAT` examples), with its citation.
     - `tool`: a black-box call to an independently implemented and validated routine (for example `qnorm`, `t.test`, `nlme::lme`, `scipy.stats.barnard_exact`).
     - `exact`: exact or high-precision arithmetic (`mpmath`, Python `fractions`/`Decimal`) using a method different from CurveBook's.
     - `regression`: pins current behaviour only.
     A base-arithmetic transcription of the implementation's own formula (for example `sum(w*y)/sum(w)`), or exact arithmetic following the same steps, is a **white-box mirror**. It may only be labelled `regression`, never satisfies `D1`, and carries a derivation note instead of a tool name.
  2. **Allowed tools & narrow exceptions:**
     - **R:** Base R and CRAN packages under the pinned [`rproj.toml`](../rproj.toml) / [`rproj.lock`](../rproj.lock) (`R == 4.6.1`, bundled `MASS 7.3.65`, `cluster 2.1.8.2`, `nlme 3.1.169`, `survival 3.8.6`). External CRAN packages added to `rproj.toml` must pass `rig proj lock` and `rig proj sync` cleanly across platforms without silently overriding bundled recommended package versions. Test literals generated earlier under R 4.5.2 keep their `R 4.5.2` provenance comments; on 2026-12-04 every R oracle was re-run under R 4.6.1 and all asserted values stayed within their tolerances except GLM DFBETAs, which R 4.6.0 changed to the Pearson one-step form and CurveBook now matches (`R28.2`).
     - **Python:** The standard library plus `numpy`, `scipy`, `statsmodels`, `mpmath`, and `pandas` (for tabular/rolling-window semantics, as in `formula_and_reduction.py`), pinned through [PEP 723](https://peps.python.org/pep-0723/) inline metadata (exact `==` pins for every imported package, pinned `requires-python` minor version, and `[tool.uv] exclude-newer` set to the generation date so transitive dependencies resolve identically) and run with `uv run --script <file>`. Other Python packages (`pingouin`, `scikit-posthocs`, `networkx`, `scikit-learn`) are excluded. Maturity and a small, pinned surface—not licence—drive this boundary: running GPL tools as black-box test oracles is permitted.
  3. **One source of truth (case-file schema):** Oracle data lives in per-module JSON case files under `crates/<crate>/tests/oracles/<module>.json`, loaded through `curvebook_testkit::oracle` (`R28.4`) with no hand-copied literals in Rust tests. Each file records its `generator` script path and the interpreter/package `versions`. Each case holds:
     - `id`: unique case identifier within the file;
     - `kind`: one of `certified`, `published`, `tool`, `exact`, or `regression`;
     - `source`: generator script and section, NIST StRD dataset name, literature citation, or derivation note;
     - `inputs` and `settings`: shared across the case's assertions;
     - named **assertions** (or a single-assertion shorthand when a case checks one value), each pairing an `expected` value (scalar, vector, matrix, boolean, integer, enum/string, or explicit non-finite `NaN`/`+Inf`/`-Inf`) with its `comparator` and `tolerance`.
     Published values, NIST StRD certified values, and derivation notes (including `exact` and hand-derived edge cases) are valid sources without a generator script. When you touch a legacy test whose outside-software values have no case file yet, move them into a case file in the same change.
  4. **Comparators & tolerances:** Each assertion stores its exact comparator and tolerance: `abs` (absolute, matching `assert_close`), `rel` (expected-relative, matching `assert_rel_close`), `approx` (combined absolute + relative, matching `assert_approx_eq`), `lre` (`assert_lre_at_least`), `ulp` (`assert_ulp_le`), `exact` (booleans, integers, fallback flags, enums), or explicit non-finite (`NaN`, `+Inf`, `-Inf`), justified by the precision the method and reference tool can reach. Loosening a tolerance or weakening a comparator appears in the case-file diff and requires a stated reason ([`AGENTS.md`](../AGENTS.md) testing rule 4).
  5. **Disagreements:** When two independent oracles for the same value disagree beyond tolerance, stop and record the disagreement. Exact or high-precision arithmetic breaks ties for special functions. Never resolve a disagreement by picking whichever oracle CurveBook already matches.
  6. **Value-preserving migration:** Moving an existing test to case files carries every expected value over bit-for-bit with the same comparator and tolerance. The migration PR includes a ledger mapping each old assertion to its new case/assertion id and confirming decoded value bits, comparator, and tolerance are unchanged. Differences found by regenerating land in separate PRs with their cause; real defects get their own `issue_<N>_*` fix.
- **Rerunning & upgrading oracle generators:**
  - **Rerun:** Run R generators with `rig run --rscript -f <script.R>` and Python generators with `uv run --script <script.py>`, then review the `git diff` of the affected case files before committing.
  - **Upgrade R:** Bump the pinned R version in [`rproj.toml`](../rproj.toml) and lockfile [`rproj.lock`](../rproj.lock) deliberately, rerun every R generator, compare outputs against existing tolerances, investigate any move beyond tolerance (as in `R28.2`), and update version pins, headers, and regenerated case files in one change.
  - **Upgrade Python:** Mirror the R procedure—bump `[tool.uv] exclude-newer` and the exact `==` pins in the PEP 723 script headers deliberately, rerun every Python generator with `uv run --script`, compare outputs against existing tolerances, investigate any move beyond tolerance, and update pins and regenerated case files in one change.
- `cargo xtask citations` (`R0.30`, included in `cargo xtask ci policy`) enforces [`AGENTS.md`](../AGENTS.md) `D1` rule 1 across `crates/math`, `crates/stats`, `crates/fit`, and `crates/transform`: every non-test `.rs` module defining a public routine (`pub fn`) fails closed unless either its `//!` module header or each routine's `///` doc comment cites a published reference (author + year, DOI, ISBN, NIST DLMF, Abramowitz & Stegun, or NIST StRD). Modules that hold only error types, re-exports, formatting, expression syntax/DAG plumbing, or structural table-reshaping helpers are explicitly allow-listed with a stated reason in `xtask/src/citations.rs`, and nonexistent allow-list paths fail closed.

### Coverage reports

`cargo xtask coverage` (`R0.16`) runs the tests once under [`cargo-llvm-cov`](https://github.com/taiki-e/cargo-llvm-cov) instrumentation (through `cargo-nextest` when installed) and writes, under `<target dir>/llvm-cov/`:

- `lcov.info` — for editor gutters and other lcov tools;
- `html/index.html` — browsable per-file line and region report;
- `summary.json` — workspace totals, also printed at the end of the run.

```sh
cargo xtask coverage                        # whole workspace (slow: rebuilds everything instrumented)
cargo xtask coverage -p curvebook-stats     # one crate's tests
cargo xtask coverage -p curvebook-fit -- solver   # forward a test filter to the runner
```

- `-p` limits which tests run; the report still includes every workspace crate those tests reach. `xtask` and `curvebook-testkit` are always left out.
- The instrumented build lives in `<target dir>/llvm-cov-target`, separate from normal builds, and follows `CARGO_TARGET_DIR`, so parallel agents stay isolated.
- `rustup` toolchains need `rustup component add llvm-tools-preview`. Toolchains without that component (for example Homebrew Rust) can set `LLVM_COV` and `LLVM_PROFDATA` to the `llvm-cov` / `llvm-profdata` of an LLVM with the same major version as `rustc -vV` reports.
- Doctests are not measured (doctest coverage needs nightly). Inline `#[cfg(test)]` modules count towards the totals.
- Coverage runs locally on demand (`cargo xtask coverage`); it is not a hosted CI workflow or pull-request gate.

**Policy.** Coverage is a diagnostic for finding untested edge-case and error paths: `NaN`/`±Inf`, empty or degenerate input, singular matrices, and malformed-file branches in `crates/format`. It is not evidence that a routine is correct; only the `D1` oracle checks are. There is no coverage threshold, coverage reports are never uploaded to third-party services (`cargo xtask telemetry`), and coverage percentages are never written into hand-maintained docs ([pitfall #2](pitfalls.md#2-hardcoded-headline-counts-going-stale)). Do not add tests whose only purpose is to execute lines.

## Robustness: CurveBook never crashes

A crash destroys a researcher's unsaved experimental data tables, exclusions, and analyses. Everything the application reads — `.curvebook`, `.prism`, `.pzfx`, CSV/TSV files, clipboard text, user-entered equations and column formulas, MCP requests, `--control` messages, and command JSON parameters — is untrusted input. Shipped code therefore never panics and contains zero `unsafe` (`#![forbid(unsafe_code)]`).

### Enforced by lints

`Cargo.toml` denies these Clippy lints across the entire workspace (`cargo xtask ci` runs `cargo clippy --workspace --all-targets -- -D warnings`):

| Banned in shipped code | Use instead |
|---|---|
| `x.unwrap()`, `x.expect("…")` | `x?`, `x.ok_or(err)?`, `let Some(v) = x else { return … }`, `unwrap_or` / `unwrap_or_default` |
| `v.last().unwrap()`, `v.pop().unwrap()` | `if let Some(last) = v.last()`, `split_last()` |
| `panic!`, `unreachable!()` | Return a typed `Result::Err` (`StatsError`, `FitError`, `FormatError`, `EngineError`) or safe fallback |
| `todo!`, `unimplemented!` | Return an explicit `Unsupported` error variant; never merge panicking stubs |

`clippy.toml` (`allow-unwrap-in-tests = true`, `allow-expect-in-tests = true`, `allow-panic-in-tests = true`) permits unwrapping inside `#[test]` and `#[cfg(test)]`. Integration test binaries (`tests/*.rs`) and `crates/testkit` may add `#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]`.

### Not caught by lints: avoid implicit panics too

- **Indexing and slicing:** `v[i]` and `&s[a..b]` panic out of range or off UTF-8 char boundaries. Whenever row, column, subcolumn, or byte indices originate from files, selections, or parameters, use `.get(i)` / `.get_mut(i)`.
- **Floating-point & integer edge cases:** Check `f64::is_finite()` before sorting (`total_cmp` or filtered finite slices — never `partial_cmp().unwrap()`) or casting with `as`; guard integer division/modulo against zero and unsigned subtraction with `saturating_sub` or `checked_sub`.
- **Singular & non-convergent math:** Rank-deficient design matrices, zero degrees of freedom, negative log arguments, and non-convergent Levenberg–Marquardt runs are normal scientific outcomes (`FitStatus::Ambiguous`, `FitStatus::HitMaxIters`, `CiBound::Open`), never panics.
- **Bounded allocations & iterations:** Enforce explicit caps on archive decompression bytes, XML/AST nesting depth (`<= 64`), table row/column counts, and optimizer/ODE step counts.

### The safety net

`curvebook_engine::guard::run_guarded` wraps command handlers inside `Session::execute` (and therefore GUI, CLI, and `--control` commands) and MCP `tools/call` dispatch (`crates/mcp/src/tools/`) to roll back partial mutations and return an `EngineError` with `ErrorCode::InternalPanic` if an unexpected bug ever unwinds. `Result` discipline remains mandatory everywhere; the guard is defence-in-depth only.

### Fuzzing

Untrusted boundaries carry `proptest` / fuzz suites that must never panic:
- `crates/format/tests/format_suite/prop_format.rs` — lossless `.curvebook` round-trips plus truncated/mutated ZIP, CSV, XML, and JSON inputs.
- `crates/fit/tests/core_suite/dsl_fuzz_props.rs` — arbitrary/hostile user equation and formula strings.
- `crates/engine/tests/core_suite/command_sweep_props.rs` — every registered command invoked with arbitrary JSON payloads.
- `crates/mcp/tests/mcp_suite/protocol_props.rs` — malformed JSON-RPC frames.

## Verified NIST StRD corpus

Public-domain [NIST Statistical Reference Datasets (StRD)](https://www.itl.nist.gov/div898/strd/) ASCII `.dat` files across all **58 canonical datasets** (`9` Univariate, `11` ANOVA, `11` Linear Regression, and `27` Nonlinear Regression) are fetched on demand into the gitignored `corpus/nist-strd/` directory (`univ/`, `anova/`, `lls/`, `nls/`) and verified against `sha256sums.txt` (SHA-256 digest + exact byte size) and clean-room `.dat` structural parsers in `curvebook-testkit`:

- `cargo xtask corpus` runs offline. It runs the format and testkit suites and the `nist_strd` integration suites in math, stats, and fit. When the cache is present, it verifies the files and manifest and sets `CURVEBOOK_REQUIRE_CORPUS=1` for those tests.
- `cargo xtask corpus --fetch` (or `--fetch-only` to skip running tests afterwards) downloads all 58 NIST StRD `.dat` files into `corpus/nist-strd/`, verifies them against the pinned checksums and sizes, and writes `corpus/nist-strd/sha256sums.txt`.
- The [hosted CI correctness stage](ci.md#builds-caching-and-test-execution) fetches and verifies the pinned corpus, then runs the archived tests with `CURVEBOOK_REQUIRE_CORPUS=1`.
- Small analytical and canonical stiffness benchmarks (`NumAcc1`–`NumAcc4`, `BinaryStiff1e8`, `Wampler1`–`2`, `WamplerOrtho1`–`3`, `NoInt1`–`2`, `FilipScaleVandermonde`, `SmLs` ANOVA) are generated directly in `curvebook-testkit` so offline `cargo xtask ci` requires zero network access.
