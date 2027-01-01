# CI stages and TCP fixture deadlines

`cargo xtask ci` remains the full local verification entry point. Hosted CI runs
the same checks as separate stages, so a failure identifies the responsible
stage and cannot prevent unrelated matrix stages from reporting their results.
The final **Workspace CI gate** requires `classify` and the selected branch to pass
(`build` and every check stage on full runs, or `docs-policy` on docs-only pull
requests); cancelled or skipped dependencies fail that gate.

On `pull_request` and `push` to `main` events, a fast `classify` job inspects
the diff and takes a `docs-policy` fast path (`cargo fmt --all -- --check` and
`cargo xtask ci policy`, skipping the native build and Rust stages) only when
every changed file matches a strict documentation allowlist (`docs/**` excluding
`docs/control-protocol.md` and `docs/schemas/**`, `.claude/skills/**`,
`.agents/skills.json`, `site/search-worker/**`, `scripts/**`, `.githooks/**`,
and root prose docs `README.md`, `CONTRIBUTING.md`, `AGENTS.md`, `CLAUDE.md`,
`SECURITY.md`). Any other path, as well as `workflow_dispatch` runs (or pushes
without a reachable base commit), runs `build`, `lint`, and `policy` in parallel,
then `tests` (4 shards) and debug `performance` consuming the `build` archive,
and emits a stage summary to `$GITHUB_STEP_SUMMARY`. On `push` to `main` and
`workflow_dispatch` (skipped on pull requests to keep PR latency low), `build`
also runs workspace `doctests` and `cargo doc`, and the standalone `features`
job runs the `--no-default-features` matrix. Release-mode performance budgets
(`--profile release-perf`) run on every `v*` tag and weekly dry run in
`.github/workflows/release.yml`, and on pull requests when the `perf` label is
added via `.github/workflows/release-perf.yml`; debug `CI / performance` still
runs on every non-docs pull request using the archived test binaries.

| Stage | Checks |
|---|---|
| `cargo xtask ci quick [--direct\|--transitive] [--base <git-ref>]` | Local pre-PR tier, not a hosted stage: every `policy` gate (`i18n-report` runs only when `curvebook-ui-egui` is directly touched or a workspace-wide build input changed), then Clippy (`-D warnings`, all targets) for the packages changed since the merge base with `main` plus their workspace reverse dependencies, and the non-performance `tests` stage filter for the **directly modified packages only** (auto-detecting `cargo-nextest` in `$CARGO_HOME/bin` / `$HOME/.cargo/bin` when absent from `PATH`). Pass `--direct` during inner-loop iteration to restrict both Clippy and tests to directly modified packages; pass `--transitive` to also run reverse-dependent tests locally (`xtask` tests stay omitted when `xtask` is only pulled in transitively). Staged, unstaged, and untracked files count as changed. Root `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, `clippy.toml`, or `.cargo/` edits select the whole workspace; documentation-only changes run `policy` alone. It skips `doctests`, `features`, and `performance`, which hosted CI runs on every non-docs-only pull request. |
| `cargo xtask ci build` | Build and archive every native workspace test target, without running tests. |
| `cargo xtask ci policy` | Formatting, assets, brands, cleanroom, exact i18n report, UI/engine command and schema sync, layers, secrets, licences, telemetry, workflow lint, screenshot integrity, numerical `D1` literature citations (`cargo xtask citations`), pending items, and status. Hosted CI also runs the full `cargo deny check`. |
| `cargo xtask ci lint` | Workspace Clippy, every target, with warnings denied. |
| `cargo xtask ci tests` | Every native test except the benchmark and wall-clock complexity suites selected by `PERFORMANCE_FILTER` in `xtask/src/ci.rs` (includes `human_wf_suite`, `r10_ui_shaping`, `desktop_suite`, and functional `r10_perf_suite` modules in parallel). |
| `cargo xtask ci performance` | Dedicated `*perf*` binaries (`chart_perf`, `chart_sci_perf`, `perf_96_and_fit_parity`, `stats_perf`, `spike_s1_grid_perf`, `pdf17_and_perf_gate`, `desktop_perf_suite`, `anova_and_1m_perf`), `grid_perf_s1::spike_s1_*`, and the `perf_gates::r10_22_b1`/`b2` startup/MV-summary latency benchmarks, serially (`--test-threads 1`). Tight millisecond budgets are enforced in `--release` builds while debug CI verifies structural virtualization, output correctness, and anti-DoS complexity bounds. |
| `cargo xtask ci doctests` | Workspace doctests, then `cargo doc --workspace --no-deps` with `RUSTDOCFLAGS="-D warnings"` so broken or private intra-doc links and other rustdoc warnings fail CI. |
| `cargo xtask ci features` | Text tests without default features; `curvebook-ui-egui` compile-check of all targets (`--all-targets`) plus library unit tests (`--lib`), the `install_fonts` integration test, and doctests without default features (avoiding repeating all integration and serial performance binaries); MCP compilation check without default features. |

The native and performance selections are exact complements. The full local
command uses nextest when available; without it, `cargo test --workspace
--all-targets` includes every performance-sensitive binary once. The standalone `r10-gate` command is
still available for scoped work. Splitting stages does not relax any statistical
oracle, performance budget, warning policy, or assertion.

## Builds, caching, and test execution

The build job creates a nextest archive before running tests and saves its cache
when that job ends, using a `shared-key` in `.github/actions/ci-setup/action.yml`
so compiling stages (`lint`, `doctests`, `features`, `policy`), `docs-policy`, `pages`,
and `search` restore the same `Swatinem/rust-cache` entry instead of
cold-compiling dependencies per job name. Archive-consuming `checks` jobs
(`tests (1/4..4/4)` using `count:1/4..4/4` round-robin sharding, and `performance`) pass `restore-cache: 'false'` and `install-linker: 'false'` so
they do not concurrently download the multi-GB `ci-build` cache or install `clang`/`lld` after `build`
finishes, and every `ci-setup` / `actions/cache/*` step sets a per-step
`timeout-minutes` ceiling (`10` / `5`) so transient cache-service TCP stalls
fail fast instead of hitting the 40-minute job limit. Shared composite actions under `.github/actions/` (`rust-toolchain` reading `rust-toolchain.toml`, `apt-install`, `setup-wix`, and `run-release-perf`) eliminate duplicated setup and toolchain pins across workflows, and `cargo xtask workflows` rejects hardcoded Rust toolchain versions. Heavy packaging workflows (`flatpak.yml` and `windows-store.yml` on manual `workflow_dispatch`, and `freebsd`/`windows-arm64` inside `release.yml` on `v*` tags and weekly dry runs) stay off the pull-request hot path while fast metadata/script checks run in `packaging-lint.yml`. The setup action also installs `clang` and `lld` on Linux for faster
linking. Later test failures therefore do not discard the completed build cache.
Only the build job writes that shared debug cache (`ci-build`, on `main` pushes).
Native correctness and performance jobs download the exact archive produced for
their revision, rather than compiling their test binaries again, and `checks`
jobs reuse prebuilt `xtask` / `xtask-docs-site` binaries from `build` (with
`--features docs-site` running `i18n-report`, `commands`, and `schemas` in
process). Other stages reuse the build cache and compile any different metadata,
feature, doctest, or target configuration they need. Jobs that build or unpack
full test archives reclaim unused preinstalled runner SDK directories beforehand
so cold-cache compilations and multi-gigabyte archive extractions do not exhaust
runner disk space. Uploaded archives are removed before the build cache is
saved, avoiding a second cached copy. Artifacts are retained for two days, and
`prune-caches` on `main` prunes superseded `ci-build`, `ci-release`, release
platform (`linux`/`windows`/`macos`/`freebsd`), `renders`, and Windows Store
(`msix-*`) caches plus stale PR caches to stay under GitHub's 10 GB cache cap.

The hosted correctness job fetches the locked workspace dependencies for audit
tests that call Cargo metadata offline, including dependencies for other targets.
Before the native correctness stage, hosted CI runs
`cargo xtask corpus --fetch-only` to download and verify the pinned NIST StRD
datasets. It runs the archived tests with `CURVEBOOK_REQUIRE_CORPUS=1` and
`CURVEBOOK_CORPUS_DIR` pointing at the checkout, so missing or invalid fixtures
fail the required check. For the same required-corpus behavior locally, fetch
the corpus first and run `CURVEBOOK_REQUIRE_CORPUS=1 cargo xtask ci`.

Hosted jobs use the pinned prebuilt `cargo-nextest`, `actionlint`, `cargo-deny`,
and `cargo-about` binaries with SHA-256 checksums in
`.github/actions/ci-setup/action.yml` (downloading `cargo-deny` only in `policy`
/ `docs-policy` / `search` and `cargo-about` only in `tests`), and `pages.yml`
caches immutable release manual snapshots keyed by release tag while
`renders.yml` caches per-OS builds and cancels superseded PR runs. `.config/nextest.toml` keeps the existing
minimum-version requirement and adds a `ci` profile: no retries, failing
five-minute per-test deadlines, and a one-minute deadline for `control_loopback`.
The live macOS clipboard test reserves all test slots while it runs, preventing
other test binaries from replacing its pasteboard contents. Its byte-for-byte
assertions are unchanged. Performance checks have their own runner and one test thread; the budget values
remain unchanged. A budget failure is still a failure and needs investigation.

To verify archive execution locally after `cargo xtask ci build`, copy the built
`xtask` executable outside the archived `target/debug/` paths and invoke that copy
with `CURVEBOOK_CI_TEST_ARCHIVE=target/ci-tests.tar.zst` and `ci tests` or
`ci performance`. Hosted jobs copy the driver into the runner temporary directory
before extraction, so restoring the archive cannot overwrite a running `xtask`. Build and execution checkouts must have the same source
revision. Hosted jobs restore archived binaries under the workspace's `target/`
paths as well as remapping nextest metadata, preserving integration tests that
use Cargo's compile-time executable paths.

## Three-platform renders

[`.github/workflows/renders.yml`](../.github/workflows/renders.yml) provides a
matrix triggered manually (`workflow_dispatch`, no inputs, pinned
`permissions: contents: read`) or on desktop UI pull requests carrying the
`renders` label across `macos-latest`, `windows-latest`, and `ubuntu-latest` for visual review
(`R29.15`). Each OS job runs `doc_screenshots` (`crates/ui-egui/examples/doc_screenshots.rs`)
into `target/renders/scale-1.0` (`--ui-scale 1.0`, `1440 x 900 pt` logical window at
`96` DPI -> `1440 x 900 px` full-window PNGs) and `target/renders/scale-2.0`
(`--ui-scale 2.0`, `1440 x 900 pt` logical window at `192` DPI -> `2880 x 1800 px`
full-window PNGs), then uploads `renders-<os>` as a workflow artifact (14-day retention).
The `--native-chrome` flag selects the macOS title-strip layout in full-window
renders. OS-drawn window controls and native window interaction require live desktop
verification. Visual pull requests link the render run for review.

## Cross-OS figure export parity

[`.github/workflows/export-parity.yml`](../.github/workflows/export-parity.yml) (`R32.3`)
verifies that release builds on `ubuntu-latest`, `macos-latest`, and `windows-latest`
satisfy the `R32.1` + `R32.2` cross-platform figure export guarantee and runs the
Ubuntu `bundled-export-fonts` test suite without adding per-PR runner load. It runs
on every `v*` release tag, weekly (`schedule`, Mondays 04:37 UTC alongside the
weekly release dry run), and on manual `workflow_dispatch`. It pins
`permissions: contents: read` and runs in three jobs:

1. **`bundled-export-fonts` (`ubuntu-latest`):** stages pinned Liberation Sans 2.1.5,
   builds a nextest archive for `curvebook-{text,render,svg,pdf,cli}` with
   `CURVEBOOK_FONTS_REQUIRED=1`, and runs the tests with `CURVEBOOK_FONTS_DIR` unset.
2. **`generate` (`ubuntu-latest`, `macos-latest`, `windows-latest`):** stages pinned
   Liberation Sans 2.1.5 using the shared release scripts
   (`packaging/fonts/stage-export-fonts.sh` on Unix,
   `packaging/fonts/stage-export-fonts.ps1` on Windows), builds and runs
   `cargo run --locked --release -p curvebook-engine --example export_parity -- generate --out-dir target/export-parity`
   with `CURVEBOOK_FONTS_DIR` and `CURVEBOOK_FONTS_REQUIRED=1` (emitting `19` parity
   artifacts per OS, including `8` OOXML `.pptx`/`.docx` exports spanning scientific
   graphs, 3-slide multi-panel layouts, native Word result tables, and `Statistical Methods`
   sections), and uploads `export-parity-<os>` (14-day retention).
3. **`compare` (`ubuntu-latest`, `needs: [generate]`, `timeout-minutes: 25`):** restores
   the three OS artifacts, installs `poppler-utils` (`pdftotext`, `pdftoppm`) via
   `.github/actions/ci-setup` (`install-pdf-qa: 'true'`) and headless LibreOffice
   (`libreoffice-writer-nogui`, `libreoffice-impress-nogui`, `libreoffice-draw-nogui`,
   `fonts-liberation`) via `./.github/actions/apt-install`, runs `export_parity compare --require-pdf-tools`
   for both `macos-latest` and `windows-latest` against the `ubuntu-latest` baseline,
   and runs `export_parity verify-ooxml --dir target/parity-artifacts/ubuntu-latest --require-tools`
   to convert every `.pptx` and `.docx` through headless LibreOffice (`SAL_USE_VCLPLUGIN=svp`,
   isolated `UserInstallation` profile) and `pdftoppm -png -r 150`, asserting exit `0`,
   exact `.pptx` slide counts (`1` / `3`), `.docx` page bounds, non-blank raster ink
   thresholds, and `pdftotext` content snippets. Both parity tables and the LibreOffice
   OOXML summary are appended to `$GITHUB_STEP_SUMMARY`, and JSON/Markdown reports plus
   rendered OOXML PNGs are uploaded as `export-parity-reports` (`if: always()`, 14-day retention).

Fixture coverage, exact structural checks, and documented numeric/pixel tolerances are
specified in [`implementation/graphing-and-layouts.md` §7.2](implementation/graphing-and-layouts.md#72-cross-os-export-parity-proof-r323).

## TCP fixture failure behavior

Tests using the in-process TCP listener run their bodies in child test processes
with a 45-second wall deadline through `curvebook-platform::ProcessCommand`.
The subprocess runner kills and reaps a stalled child. This also bounds plain
`cargo test`, independently of nextest.

The UI app is initialized before starting short client deadlines. Clients read
and validate the `app.quit` acknowledgement before closing their socket. A client
error or panic triggers a separate authenticated cleanup request; the original
error or panic remains a failing result. Negative regression tests exercise both
cleanup paths and the child-process deadline.

Linux can reset a rejected HTTP connection when unread request data remains.
The HTTP rejection test accepts that close only if it already received the exact,
complete forbidden response. It still verifies that the attack creates no file
and performs no document mutation.

## Zero-egress & workflow permissions

`cargo xtask telemetry` (part of `cargo xtask ci policy`) enforces all three privacy and supply-chain boundaries:

1. **Strict zero-telemetry & zero-egress architecture:** Never add analytics, crash reporters, telemetry SDKs, auto-updaters, or HTTP client crates anywhere in Cargo manifests or `Cargo.lock`.
2. **Loopback-only local sockets:** Non-test production Rust code may bind TCP sockets only for explicit user-initiated local loopback IPC (`127.0.0.1` / `::1` via `validate_loopback_addr` in `--control` / MCP modes).
3. **Pinned GitHub Actions workflow permissions & injection guard:** Every workflow in `.github/workflows/` must pin top-level `permissions: contents: read` and avoid unvalidated `${{ github.event.* }}` script injection. The sole permitted job-scoped write exceptions are:
   - `.github/workflows/release.yml` job `publish`: `contents: write`, `id-token: write`, `attestations: write` (tag-triggered release publishing and keyless Sigstore artifact attestations);
   - `.github/workflows/ci.yml` job `prune-caches`: `actions: write` (deleting superseded rolling CI cache entries on `main`);
   - `.github/workflows/pages.yml` job `deploy`: `pages: write`, `id-token: write` (deploying the staged documentation site).

## Website search workflows

- `.github/workflows/search.yml` is a reusable workflow that tests the search code in `site/search-worker/` (loader tests, index build, Node tests, and a bundle-size report). `ci.yml` calls it from the `search` job whenever `classify` sets `needs_search` (changes to `site/search-worker/`, site templates/publishing, `xtask/src/brands.rs`, landing pages, or published manual guides), and `gate` requires it in that case.
- `.github/workflows/search-deploy.yml` deploys the Worker to Cloudflare. It runs after the Pages workflow succeeds on `main`, on search-only pushes to `main` that do not trigger Pages, and by hand on `main`. It resolves a safe commit and reruns the tests first, and the deploy job uses the `search-worker` environment. See [`release/github-pages.md`](release/github-pages.md#search-on-searchcurvebookorg).

## Oracle regeneration

[`.github/workflows/oracles.yml`](../.github/workflows/oracles.yml) (`R28.11`) runs weekly (`schedule`, Sunday 04:00 UTC) and on demand (`workflow_dispatch`) with top-level `permissions: contents: read` and 40-character SHA-pinned actions.

- **Not a required gate:** `oracles.yml` stays outside `ci.yml` and never blocks a pull request or release. A failure signals upstream or environment drift to investigate, not a broken PR.
- **Pinned environments & dynamic discovery:** The workflow reads the pinned R version from [`rproj.toml`](../rproj.toml) (matching [`rproj.lock`](../rproj.lock), Base R plus bundled recommended packages), installs R via `r-lib/actions/setup-r` and `uv` via `astral-sh/setup-uv`, restores or fetches the verified NIST StRD corpus (`cargo xtask corpus --fetch-only`) needed by NIST-backed generators such as `nist_reparam_oracles.R`, and runs [`crates/testkit/reference/check_oracle_drift.py`](../crates/testkit/reference/check_oracle_drift.py). That runner dynamically discovers every unique `.R` and `.py` script named by `"generator"` across `crates/*/tests/oracles/*.json` and runs each once (`Rscript <script>` or `uv run --script <script>`).
- **Explicit numerical drift-check mode:** Rather than failing on raw `git diff` byte differences (cross-platform BLAS/LAPACK and optimizer builds can introduce sub-tolerance float jitter, such as ~2.5e-14 in the R stage of `transform` or ~7e-7 relative on `nls`/`BFGS` fits between macOS arm64 and Linux x86_64), `check_oracle_drift.py` snapshots the committed case files before regeneration and compares every case and assertion with explicit tolerances:
  - **Fails on:** generator execution errors, missing or extra case files/cases/assertions, changed case `kind` or assertion `comparator`, `exact`/type/list-length/non-finite (`NaN`/`+Inf`/`-Inf`) mismatches, or numeric drift exceeding `allowed_abs + allowed_rel * max(|old|, |new|)` where `allowed_abs` / `allowed_rel` combine a floor (`atol = 1e-11`, `rtol = 1e-9`) with `0.1 * comparator_tol` for non-exact comparators (`abs`, `rel`, `approx`, `lre`).
  - **Informational only:** sub-tolerance floating-point jitter is summarized per file (perturbed value count, max absolute error, max relative error, worst assertion) without failing the run.
  - For local verification without leaving float-jitter edits in the working tree, run `python3 crates/testkit/reference/check_oracle_drift.py --restore` (or `--check-only` to compare on-disk case files against `git show HEAD:<path>`).

## Weekly fuzzing, coverage, and mutation testing

Three non-blocking weekly (`schedule`, Sundays) and `workflow_dispatch` workflows complement `ci.yml` and `oracles.yml` without adding PR latency or writing multi-GB Rust build caches against the 10 GB cache cap:

- [`.github/workflows/fuzz.yml`](../.github/workflows/fuzz.yml) runs `cargo-fuzz` (libFuzzer on nightly) against the standalone `fuzz/` crate (excluded from the root workspace in `Cargo.toml`) for `open_archive`, `import_pzfx`, `import_foreign_archive` (`.prism` files via `FormatRegistry`), `import_xlsx`, `import_csv`, `parse_xml`, and `fit_dsl`, pinning `RUSTUP_TOOLCHAIN: nightly` because the root `rust-toolchain.toml` otherwise wins over the installed nightly. Each run first writes structured seeds with `fuzz/examples/make_seeds.rs`, which re-exports the tracked `.curvebook` fixtures as `.curvebook`, `.pzfx`, `.prism`, `.xlsx`, CSV and XML parts, adds hand-written CSV/XML/custom-equation edge cases and an XML-name dictionary, and fails if any target's entry point accepts none of its seeds; nothing under `fuzz/seeds/` is committed. The job caches only minimized per-target corpora and fails with uploaded crash artifacts if any target panics, hangs (`-timeout=5`), or exceeds `-rss_limit_mb=2048`.
- [`.github/workflows/coverage.yml`](../.github/workflows/coverage.yml) runs `cargo-llvm-cov` on the core headless crates (`math`, `stats`, `fit`, `transform`, `format`, `doc`, `engine`), publishing an informational crate summary to `$GITHUB_STEP_SUMMARY` and an HTML report artifact (14-day retention) with no percentage gate. It passes `--ignore-run-fail` because instrumentation slows tests past wall-clock budgets that `ci.yml` already enforces, so a failing test still yields a report (failures stay visible in the step log).
- [`.github/workflows/mutants.yml`](../.github/workflows/mutants.yml) runs diff-scoped `cargo-mutants` (`--in-diff`) over the last 7 days of changes in `crates/{math,stats,fit,transform}/src`, publishing an informational caught/missed/timeout summary and artifact (14-day retention).
- [`.github/workflows/cross-os-check.yml`](../.github/workflows/cross-os-check.yml) runs nightly (`schedule`, 03:30 UTC) and on `workflow_dispatch` on `macos-latest` and `windows-latest` (job `Check & desktop OS tests (${{ matrix.os }})`, `timeout-minutes: 45`, `CARGO_PROFILE_DEV_DEBUG: '0'`, without writing build caches): `cargo check --locked --workspace --all-targets`, `curvebook-platform` (`--lib` and `platform_suite`), `curvebook-ui-os` (`--lib`, plus live macOS `NSPasteboard` tests in `macos_clipboard_live` on macOS), and `curvebook` (`--lib`, `--bin curvebook`, `desktop_suite`, `desktop_host_loop`, `control_loopback`) covering crash recovery, concurrent-instance write-conflict locks, read-only guards, macOS `muda` menu parity, and deterministic zero-idle-repaint verification. Complementing nightly tests, [`.github/workflows/release.yml`](../.github/workflows/release.yml) clean-VM jobs (`smoke-linux`, `smoke-macos`, `smoke-windows`) run `packaging/{linux,macos,windows}/smoke-test.*` to verify install/uninstall, Gatekeeper/Authenticode signatures, end-to-end `curvebook-cli batch` 4PL fit + SVG/PDF/PNG export, and installed `curvebook --headless-once <smoke.curvebook>` (each script also provides an opt-in `--check-window-idle` / `-CheckWindowIdle` probe for desktop/local runs).

## Local verification policy

1. **Use scoped checks while iterating.** Run the tests, lints, oracle assertions, and generated-file or policy checks affected by the change; for inner-loop iteration on foundational crates, `cargo xtask ci quick --direct` runs `policy`, Clippy, and tests for only the directly modified packages without expanding to transitive reverse dependents. Documentation and workflow edits normally need their corresponding checks, not a workspace rebuild.
2. **Run `cargo xtask ci policy` before every push and `cargo xtask ci quick` before opening a PR; hosted CI is the full gate.** `cargo xtask ci policy` is the mandatory fast pre-push gate (and the default mode of the opt-in `.githooks/pre-push.sample` hook; set `CURVEBOOK_PRE_PUSH_MODE=quick` for `ci quick --direct` or `CURVEBOOK_SKIP_PRE_PUSH=1` to bypass once). Pass `--transitive` to `ci quick` when changing a shared wire, schema, or cross-crate API contract and wanting local reverse-dependent test execution. Hosted CI runs every full stage on every non-docs-only pull request, and a PR merges only when that passes. Run the full local `cargo xtask ci` only when hosted CI cannot provide the evidence you need—broad changes such as workspace renames, dependency or toolchain updates, or architecture changes; once per multi-agent integration wave; or to reproduce a hosted failure—writing its output to a shared log file so independent reviewers and verifiers inspect and cite that shared evidence instead of launching duplicate runs. Do not restart the full suite after every edit or have multiple workers repeat the same full run with identical inputs.
3. **Reuse passing results and drop covered standalone checks when inputs are unchanged.** Record the commands, source revision (including any uncommitted changes), and relevant configuration with the results. Reuse them—and skip standalone `xtask`, `clippy`, or test invocations already covered by that `cargo xtask ci` run—while the checked source, dependencies/lockfile, toolchain, target, features, flags, environment, and fixtures remain unchanged. Preserve checks that provide distinct coverage outside `cargo xtask ci` (such as live stdio/subprocess MCP smoke runs, `CURVEBOOK_REQUIRE_CORPUS=1` corpus verification, packaging scripts, and independent source reviews). A new worktree, agent handoff, or documentation-only commit does not by itself invalidate unrelated passing checks.
4. **Rerun what a fix invalidates.** After a failure, rerun the failed checks and checks affected by the fix first. Repeat full CI when subsequent changes could invalidate broader results; explain why another full run is needed. Never report a failed or partial full run as a complete pass.

### Verification check catalogue

Select the applicable checks before opening a PR or reporting completion (this is a catalogue, not a requirement to rerun every command for every change):

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings   # or `-p <touched-crate>` while iterating
cargo xtask test
cargo xtask layers
cargo xtask assets
cargo xtask brands
cargo xtask cleanroom
cargo xtask design-tokens
cargo xtask secrets
cargo xtask licenses
cargo xtask telemetry
cargo xtask workflows
cargo xtask screenshots --check
cargo xtask commands --check
cargo xtask schemas --check
cargo xtask citations
cargo xtask status
cargo xtask pending
```

For interactive MCP/control/UI workflow checks, run integration targets `human_wf_suite` in `curvebook-ui-egui`, `mcp_suite` in `curvebook-mcp`, `cli_suite` in `curvebook-cli`, and `desktop_suite` in `curvebook`.

## Parallel agents

When multiple agents work concurrently on the repository:

1. **Bound `CARGO_TARGET_DIR` to fixed slots and clean up after landing:** Never share a `CARGO_TARGET_DIR` between concurrent agents (Cargo locks would collide), and keep each worker's verification worktree and slot stable across retries during a task or wave to retain build caches unless a clean build is specifically needed. Do not invent unbounded per-task `/tmp/cb-<slug>` directories: assign each active concurrent worker a slot from the per-user private slot pool managed by `xtask/src/slot_lock.rs` (`$XDG_CACHE_HOME/curvebook-slots/cb-slot-1`..`cb-slot-3` when set and valid, otherwise `/tmp/cb-slots-<uid>/cb-slot-1`..`cb-slot-3`). `xtask`'s `workspace_root()` resolves dynamically from `current_dir`, so sequential slot reuse works across worktrees without rebuilding `xtask`. Pass `CARGO_INCREMENTAL=0` on one-shot verifier/audit/gate runs so throwaway builds do not accumulate multi-GB incremental caches, and delete or prune unused slot target directories once a wave lands so disk space is not exhausted.
2. **Strictly non-overlapping crate/file ownership:** Assign disjoint crates or files before starting. Two agents must never edit the same file simultaneously.
3. **No shared-tree git mutations:** Never run `git add`, `git commit`, `git reset`, `git checkout`, or `git config` inside a shared working copy unless you are working in your own isolated git worktree/share.
4. **Never use `/private/tmp` (or `/tmp` worktrees/file-tool paths):** On macOS `/tmp` resolves to `/private/tmp` outside the workspace, causing permission prompts and sandbox-locked leftovers. Keep `git worktree` checkouts and scratch files inside the workspace (e.g. `.cb-worktrees/<agent-name>`), never pass `/tmp` or `/private/tmp` to `read_file`/`edit_file`/`write_file`, and limit `/tmp` to `run_command` env vars (`CARGO_TARGET_DIR`, `CARGO_HOME`, `RUSTUP_HOME`).
