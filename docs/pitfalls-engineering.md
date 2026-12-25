# Engineering Pitfalls (General Rules Adopted for CurveBook)

General Rust, tooling, persistence, and process rules mapped to CurveBook seams and gates. CurveBook-specific incidents live in [docs/pitfalls.md](pitfalls.md); read both before changing code.

Sections: [Git & PRs](#git-and-pull-requests) · [Build, CI & supply chain](#build-ci-and-supply-chain) · [Testing](#testing) · [Errors](#errors-and-failure-reporting) · [Files & atomic writes](#files-persistence-and-atomic-writes) · [Bounded input](#bounded-input-and-honest-truncation) · [Child processes & OS](#child-processes-and-os-integration) · [Concurrency](#concurrency-and-shared-state) · [Numerics](#numerics) · [Platform-specific](#platform-specific-code) · [Registries & naming](#registries-naming-and-single-sources-of-truth) · [MCP & control](#mcp-and-control-surfaces) · [UI & rendering](#ui-and-rendering) · [Shell & agent tooling](#shell-and-agent-tooling)

---

## Git and pull requests

- **Claim from `origin/main` before coding.** Read [docs/ROADMAP.md](ROADMAP.md) via `git show origin/main:docs/ROADMAP.md`, check linked PRs, and claim on a prefixed branch (`feature/`, `bugfix/`, `docs/`, …) before editing.
- **Verify branch before committing/pushing, and push by name.** Run `git branch --show-current` and `git push origin <branch>`; never commit or mutate git in a shared tree (`AGENTS.md` › Parallel Agents).
- **Run commit, push, PR creation, and merge as separate steps.** Don't chain them with `&&`/`;` where a hook failure (`.githooks/pre-commit` running `cargo xtask secrets`) can hide a partial run.
- **Merge only the CI-tested SHA.** Scripted merges use `gh pr merge --match-head-commit <sha>` from the green run, never a re-read head.
- **Write squash messages to a file with real newlines.** Escaped `\n` breaks `Co-authored-by` trailers; verify with `git log -1 --format=%B`.
- **Push only to open PRs; never force-push another contributor's branch.** Guard pushes with `gh pr view <n> --json state -q .state`; open a new PR for late fixes or superseding work.
- **Merge table conflicts into one row and check for duplicates.** `cargo xtask status` rejects duplicate first-column keys in `STATUS.md`/`ROADMAP.md`; check other tables (`ASSETS.md`, evidence) by eye.
- **Judge bug reports against the release they name, not `main`.** Check `git merge-base --is-ancestor <fix> <release-tag>` before calling an issue fixed.

## Build, CI, and supply chain

- **Test the merge result when touching a gate or shared registry.** Two green PRs can conflict after merge (e.g., `untranslated_report` in `crates/ui-egui/src/i18n.rs`, `layers`, `status`, generated files); test via `git merge-tree` + `cargo xtask ci quick` when the base moved.
- **Ship `Cargo.lock` with every `Cargo.toml` dependency change.** CI runs `--locked` and `cargo xtask licenses` reads `Cargo.lock`.
- **Run `cargo fmt --all -- --check` last**, after all scripted edits.
- **Lint with the pinned toolchain** in [rust-toolchain.toml](../rust-toolchain.toml) (`rustup show active-toolchain`).
- **Isolate `CARGO_TARGET_DIR` per concurrent worktree in per-user private slots; reuse one for sequential work.** `xtask`'s `workspace_root()` bakes in `CARGO_MANIFEST_DIR`, so sharing a target dir makes `xtask` check the wrong tree. `xtask/src/slot_lock.rs` scopes Unix slots to a per-user `0o700` directory (`$XDG_CACHE_HOME/curvebook-slots` when set and valid, otherwise `/tmp/cb-slots-<uid>`, with `O_NOFOLLOW`) to avoid cross-user lock/target tampering; pass `CARGO_INCREMENTAL=0` for one-shot gates and prune after landing.
- **Gate PR workflows on `main` and non-draft PRs.** Include `branches: [main]`, `types: [opened, synchronize, reopened, ready_for_review]`, and `if: github.event_name != 'pull_request' || github.event.pull_request.draft == false` on expensive PR workflows (e.g., `.github/workflows/windows-paths.yml`) so draft or stacked PRs don't burn uncached runners.
- **Check build requirements on every early-return path.** Keep every early return in `crates/text/build.rs` gated by `CURVEBOOK_FONTS_REQUIRED` when `bundled-fonts` is enabled.
- **Ignore secret/local files in repo [.gitignore](../.gitignore)**, not only global gitignore; `cargo xtask secrets` enforces this at pre-commit.
- **Test scanners on near-misses as well as hits, and build self-referential patterns with `concat!`.** Applies to `xtask/src/{secrets,brands}.rs`.
- **Never mask CLI exit codes before publishing or attesting.** Distinguish explicit "not found" from auth/transport errors in `.github/workflows/release.yml` instead of `... || true`.

## Testing

- **Tests never touch the network, launch GUI apps, or write outside temp dirs.** Point config at temp dirs (`CURVEBOOK_CONFIG_DIR`, `--portable-dir`, `CURVEBOOK_NO_PREFS`) and keep OS viewer/clipboard launches opt-in (`CURVEBOOK_ALLOW_OS_GUI_DIALOG`).
- **Locate binaries with `env!("CARGO_BIN_EXE_<name>")`**, never by Cargo target layout (`apps/curvebook/tests/`).
- **Make host-data dependencies explicit and required in CI.** Follow `CURVEBOOK_REQUIRE_CORPUS=1` (`crates/testkit/src/nist_strd/corpus.rs`, `cargo xtask corpus`).
- **Use `--no-fail-fast` when hunting failures, and rerun whole crates after a fix** (`cargo xtask test --no-fail-fast`).
- **Isolate process-wide mutations in a child process.** Edition 2024 forbids `unsafe` `set_var`; re-exec in a child process (see `crates/text/tests/text_suite/ui_shaping.rs`).
- **Never release a bound port and pass its number to a child.** Let the server bind `:0` and report its port, or retry on bind conflict; probe refused connections with port `0`.
- **Give each test case its own temp dir** (PID + counter/timestamp) and clean it up.
- **Loopback fixtures read full requests before replying and set socket options right after connect.** Cap read size and deadlines; set blocking before timeouts (`crates/mcp/tests/`).
- **Dispatch mock servers by request `method`, not call order** (`crates/mcp/tests/mcp_suite/mcp_e2e.rs`).
- **Wait for conditions with a deadline, never frame counts or sleeps** (`apps/curvebook/tests/desktop_suite/recovery_wiring.rs`).
- **Prove no-behaviour-change refactors by comparing output bytes** (deterministic CPU render, `egui` rasterizer, SVG/PDF).
- **Test every new guard with a failing violation case** (`xtask/src/layers.rs`, `crates/ui-egui/src/i18n.rs`).
- **Verify mocked OS/kernel filesystem layouts against real systems.** Unit tests that invent mock paths (e.g., `/sys/class/drm/card0-eDP-1/device/vendor` instead of real Linux `/sys/class/drm/card0/device/vendor`) can pass while failing on every real host.
- **A skipped test is not a pass.** Read test output and PR check conclusions, not only exit status; gates delegating to tests should assert the expected test count ran (`cmd_i18n_report`).
- **Check that an assertion can fail.** Compare small *P* values with a relative tolerance (an absolute one accepts `0`), require confidence limits to have width, check the exact error of an invalid file, and confirm the test reaches the code it is named for.
- **Keep comments, assertions, and test names self-contained** — never embed untracked local-only audit IDs that cannot be resolved from the repository.

## Errors and failure reporting

- **Errors say what ran, what failed, and the concrete next step** (`EngineError::with_remediation`, `PlatformError::Io` context).
- **Best-effort steps log why they failed instead of silent `let _ =`.** Distinguish expected unsupported OS errors from real storage failures (`sync_dir` in `crates/platform/src/fs/mod.rs`, `persist_window_preferences_best_effort`).
- **Check child exit status before parsing output** (`ProcessOutput::success` in `crates/platform/src/process.rs`, `private_fs.rs`). Test embedded interpreter scripts (e.g., PowerShell helpers) on their target OS.
- **Every request gets exactly one terminal reply, including early errors** (`crates/mcp/src/protocol.rs`, `crates/ui-egui/src/control_io/`).

## Files, persistence, and atomic writes

- **Use the one atomic writer** (`curvebook_platform::fs::write_atomic*`, [pitfalls.md #5](pitfalls.md#5-non-atomic-curvebook-saves-risking-truncation-on-crash)).
- **One owner per persisted file; secondary writers merge with disk** (`save_shortcut_preferences` in `apps/curvebook/src/main.rs`).
- **Only `NotFound` means nothing to lose.** Never overwrite an unreadable, busy, or newer-version file with defaults (`read_regular_file_bytes_if_exists`, `ensure_existing_preferences_not_newer` in `crates/format/src/versioned.rs`).
- **Persist to disk first; update in-memory state only after success** (`run_project_save` in `crates/engine/src/cmd/project.rs`).
- **Report what happened to the file, not to the last step.** Once the rename succeeds, a failed folder sync, metadata read, or recovery step is a warning, not a retryable save failure. Clear cells on Cut only after the copy succeeds.
- **Create private files with final permissions on first open** via `curvebook_platform::private_fs::write_private_secret_file` (`0o600` on Unix, protected NTFS DACL on Windows).
- **Create lock directories first and treat only `AlreadyExists` as held** (`crates/format/src/recovery/`).
- **Treat externally editable files (`.curvebook.d/`) as untrusted** and name the offending file and remediation (`crates/format/src/archive/unpacked.rs`).
- **Compare paths component-wise without lowercasing** (`WorkdirGuard::resolve` in `crates/platform/src/path_guard.rs`; test sibling prefixes like `proj-backup`, mixed case, and trailing `/` / `/.` symlinks) and avoid raw ambient `std::fs::OpenOptions`/`std::fs::canonicalize` outside `curvebook-platform` ([pitfalls.md #23](pitfalls.md#23-workdirguard-trailing-slash-symlink-normalization-and-ambient-stdfs-toctou), enforced by `cargo xtask layers`).
- **Keep machine-local paths out of portable projects.** Resolve `LinkSource::ExternalDelimitedFile` relative to the project and report missing links without failing open.
- **Detect collisions after name sanitization** instead of silently overwriting (`sanitize_sheet_id` in `crates/mcp/src/formats.rs`).

## Bounded input and honest truncation

- **Bound work before allocating, on every code path including fallbacks.** Apply `ZipLimits`, `MAX_IMPORT_CELLS`, and `read_regular_file_bytes` (rejects FIFOs/oversized files via metadata) consistently across all importers and fallback paths.
- **Give long computations a whole-run budget that fails with a typed error** (`OdeFitBudgetGuard` in `crates/fit/src/dsl/ode.rs`).
- **Report truncation alongside the full count** (e.g., `"Showing first N of M stored rows"` in `crates/engine/src/methods_report/results.rs`).
- **Keep readable content and report skipped/unknown data via typed warnings** (`ImportReport` / `ImportWarning` in `crates/format/src/error.rs`); never treat partial reads as complete.
- **Keep sender/receiver frame limits aligned** (`MAX_REQUEST_BYTES`, `MAX_CONTROL_RESPONSE_BYTES`, `MAX_CONTROL_LINE_BYTES`).
- **Anything that can be saved must open again.** Apply the reader's limits before writing, and test files at the limit from this and the previous release whenever a limit or pre-check changes.
- **Partial updates change only provided fields** (`merge_json_struct` / `de_present_opt` in `crates/engine/src/cmd/analysis/mod.rs`); test omitted, null, and explicit values.
- **An empty filter selects nothing or errors—never "everything"** (`handle_enable_toolset` in `crates/mcp/src/toolsets.rs`).

## Child processes and OS integration

- **Deadlines cover cleanup.** `ProcessCommand` ([crates/platform/src/process.rs](../crates/platform/src/process.rs)) enforces wall/idle timeouts, process groups, `kill_group_and_wait`, and bounded error-path reader draining; use `.discard_output()` for backgrounded clipboard owners (`wl-copy`, `xclip`).
- **Treat OS launchers (`open`, `xdg-open`, `Start-Process`) as hand-off**, knowing some desktops block until the viewer exits (`os_integration.rs`).
- **Pass growable payloads via stdin or staged files, never argv** (`ProcessCommand::stdin_bytes`).
- **Prevent console window flashes on Windows** by preserving `WINDOWS_CREATE_NEW_PROCESS_GROUP | WINDOWS_CREATE_NO_WINDOW` in `crates/platform/src/process.rs`.
- **Wait explicitly on Windows GUI-subsystem binaries in PowerShell.** Invoking `curvebook.exe` directly returns immediately with an unreliable `$LASTEXITCODE`; use `Start-Process -Wait -PassThru` or piped capture ([`packaging/windows/smoke-test.ps1`](../packaging/windows/smoke-test.ps1)).
- **Don't equate spawn `NotFound` with "program missing"** (it also fires for missing script interpreters); report which candidates were tried.
- **Don't rely on shell `PATH` in GUI apps.** macOS uses absolute paths (`/usr/bin/open`, `/usr/bin/osascript`); test Linux/Windows integrations from a launched app, not only a terminal.
- **Pass absolute, native `PathBuf` arguments** to child tools, not formatted relative strings.
- **Parse system tool text conservatively across OSes and locales** (`is_unix_pid_absent` defaults unrecognized output to "alive"; check FreeBSD in `release.yml`).
- **Measure elapsed durations and watchdogs with monotonic `Instant`, never wall-clock `SystemTime::now()`.** Wall-clock jumps (NTP steps, sleep/wake) trigger spurious hang reports; reserve epoch timestamps for metadata fields (`apps/curvebook/src/hang_watch.rs`).
- **Back off on persistent listener `accept()` errors and drop RAII guards before `execve`.** Avoid 100% CPU busy-spins on `EMFILE`/closed sockets (`apps/curvebook/src/single_instance.rs`), and drop `PrimaryInstanceGuard` / control-file guards before `reexec_current_exe_with_env` so `Drop` cleanup runs ([pitfalls.md #31](pitfalls.md#31-background-worker-commit-staleness-gpu-recovery-bypass-and-desktop-lifecycle-traps)).
- **Don't rely solely on `Drop` for crash-sensitive resources.** Check owner PID liveness (`crates/format/src/recovery/`) and test by killing the owner.
- **Decouple potentially blocking callbacks from socket accept threads** (via a bounded channel + worker thread) and gate discovery-file (`instance.json`) unlink on listener exit so an active listener is never left orphaned (`apps/curvebook/src/single_instance.rs`).
- **Smoke-test the packaged output, not `target/`** (`packaging/macos/verify.sh`, `packaging/linux/smoke-test.sh`).
- **Keep GPU backend selection narrow** (see [pitfalls.md #14](pitfalls.md#14-desktop-startup-failures-on-windows-wgpu-adapters-headless-unix-and-corrupt-journals)).

## Concurrency and shared state

- **Bind lock guards to locals and drop before calling back into lock-acquiring code.** Use `curvebook_platform::sync::{Mutex, RwLock}` with `::named`, explicit `LockError` handling (or `*_or_recover`), and `*_long_job` for intentionally long sections ([pitfalls.md #9](pitfalls.md#9-panicking-clamp-raw-stdsync-locks-and-eguicombobox-popup-traps)).
- **Atomic rename does not serialize cross-process read-modify-write.** Hold an exclusive lease/lock across the full load-modify-write sequence (`crates/format/src/recovery/`).
- **Co-locate lock files inside the resource's own target root** (never split locks into `$XDG_RUNTIME_DIR` while targets live under `$XDG_CACHE_HOME` or `/tmp`), so callers with different environment variables still share mutual exclusion (`xtask/src/slot_lock.rs`).

## Numerics

- **Use compensated summation from `+0.0` and normalize `-0.0` before display.** Use `curvebook_math::sum` / `sum_iter` (`crates/math/src/sum.rs`), `format_number_sig_figs`, and the grid TSV formatter.
- **Compare identity/cache-key floats by bits (`f64::to_bits`)**, not `==` (`slice_bits_eq` in `crates/fit/src/dsl/ode.rs`).
- **Guard intermediate `exp`/`sinh`/`powi` overflows on large finite inputs.** Use log-space or normalized reciprocal forms (`1.0 / (1.0 + (25.0 / c).powi(7))`, `(ln_arg + linthresh.ln()).exp()`) when the mathematical result is finite even if an intermediate term overflows `f64::MAX`.
- **Guard subnormal reciprocals, product-sign checks, NaN masking, and nanomolar scales.** Divide directly instead of `1.0 / scale`, check sign opposition without `a * b < 0.0`, avoid masking `NaN` via `.max(0.0)`, and use scale-relative denominator tolerances instead of fixed `1e-15` cutoffs ([pitfalls.md #22](pitfalls.md#22-subnormal-10--scale-overflow-a--b--00-underflow-max00-nan-masking-and-nanomolar-scale-collapse)).
- **Use scale-relative near-zero floors (`64.0 * f64::EPSILON * scale`) rather than bare `> 0.0`** so shifted near-constant data (e.g., `1e8 ± 1e-8` ULP dust) does not divide by rounding noise while tiny true signals (`1e-200`) still work; compare `w.sqrt() > dist_floor` instead of squaring `coord_scale` (`crates/stats-regression/src/glm_ext/mod.rs`, `crates/stats-multivariate/src/multivariate/kmeans_consensus.rs`).

## Platform-specific code

- **Check `cfg(windows)` / `cfg(target_os = …)` branches locally** (`cargo check --target …`) when editing cross-platform code; main CI runs on Linux, while Windows/FreeBSD build in weekly/release runs.
- **Never combine Linux and macOS raw errno integers in one `#[cfg(unix)]` match arm** (e.g., `38`/`45`/`88`/`95` map to different errnos on Linux vs macOS; split by `#[cfg(target_os = ...)]`) and never treat per-connection `PermissionDenied` on `accept(2)` as fatal to the listener (`apps/curvebook/src/live_control/transport.rs`).
- **Keep `/bin/sh` scripts strictly POSIX** (`.githooks/pre-commit`; `cargo xtask workflows` runs `shellcheck`; test `sh` with `dash`).
- **Preserve LF line endings** ([.gitattributes](../.gitattributes)); verify scripted edits with `git ls-files --eol`.

## Registries, naming, and single sources of truth

- **One implementation per rule.** Keep shared helpers (e.g., `private_fs.rs` token paths) in `curvebook-platform` rather than duplicating across front ends, and test each public entry point.
- **Build registries via one canonical function** (`cmd::registry()`, `FormatRegistry::default_registry()`; see [docs/extending.md](extending.md)).
- **Store per-item metadata on the item** (`CommandSpec::effects` -> `ToolAnnotations::from_effects`), never in parallel name lists.
- **Follow the ID scheme** ([docs/command-ids.md](command-ids.md); dotted engine IDs, snake-case MCP names checked by `per_command_mcp_names_are_valid_and_collision_free`).
- **Verify crate layer ownership before designing** ([docs/architecture.md](architecture.md), `cargo xtask layers`).
- **Every user-visible label needs translations** (`i18n::command_label`; run `cargo xtask i18n-report`).
- **Justify every new option in one sentence** (`UiCommandSpec::summary`) and measure on real projects before optimizing.

## MCP and control surfaces

- **Enforce `--workdir` and split-root confinement (`ExternalPathPolicy::Workdir` / `SplitRoots`) with explicit read/write directionality on every file-bearing entry point** (`open_file`, `save_file`, `export`, `command_run`, `command_batch`, `ui_invoke_menu`, `ui_screenshot`, external link refreshes; [pitfalls.md #30](pitfalls.md#30-disjoint-split-root-path-directionality-and-duplicated-path-sanitizers)).
- **Prefer batch-capable agent tools with actionable errors** (`table.setCells`, `EngineError::with_remediation`).
- **Keep `tools/list` lean via toolsets** (`crates/mcp/src/toolsets.rs`) and measure serialized size when adding tools.
- **Never expose secrets in inspection, errors, or logs.** Redact `CURVEBOOK_CONTROL_TOKEN` and token paths everywhere (`ui.inspect`, `doc_inspect`, logs) and test for absence.
- **Keep MCP async task lifecycles monotonic and bounded.** Measure task TTL from `completed_at`, synchronize cancel/completion transitions under one lock, and cap retained task/session counts ([pitfalls.md #24](pitfalls.md#24-mcp-async-task-ttl-from-completion-cancelcompletion-locking-and-bounded-session-retention)).
- **Deserialize the canonical tool argument struct when validating eligibility** (e.g., `CommandBatchArgs` / `CommandRunArgs`) instead of duplicating its JSON schema by hand (`crates/mcp/src/protocol/tasks.rs`).

## UI and rendering

- **Request animation repaints only while active** (`tick_animations_and_redraw` in `apps/curvebook/src/gui_window.rs`).
- **Paint strictly from memory**—no file I/O or process spawns in `crates/ui-egui/src/` (`cargo xtask layers`).
- **Lay out from the settled `!ctx.will_discard()` pass**, driving paint, hit-testing, AccessKit, and `ui.inspect` from the same pass (`verify_egui_frame_parity`).
- **Debug flicker by diffing consecutive rasterized frames** (`render_egui_screenshot_rgba`).
- **Wrap unbounded content in a scroll area**; offer collapse rather than irreversible close.
- **Verify theme contrast numerically in both themes** (`WCAG_AA_UI_MIN_RATIO` in `crates/ui-egui/src/theme.rs`).
- **Trigger scroll-into-view on selection change only**, never per frame (`ensure_coord_visible`).
- **Never drive production layout from `FrameInspectMeta::entries`**, which is disabled on normal desktop frames; use lightweight per-pass `ctx.data` hints and look up `egui` temp caches in place via `ctx.data_mut` instead of cloning via `ctx.data().get_temp()` ([pitfalls.md #33](pitfalls.md#33-inspection-coupled-ui-layout-focusdrag-gating-and-importexport-pipeline-ordering)).
- **Clip marks and curves at axis limits and breaks; do not drop or flatten them.** Test shortened, broken, log, and reversed axes, and warn about points that cannot be shown.
- **Preserve pre-BiDi logical UTF-8 slices for PDF `/ActualText`** rather than reconstructing strings from post-BiDi shaped glyph codepoints (which reverses RTL text and drops ligature codepoints).
- **Gate `consume_key` on `ActiveModalKind` and filter overlays by `ov.enabled`.** Never steal key events from an open modal or focused text editor, and always check `ov.enabled` before treating a regression overlay as active ([pitfalls.md #21](pitfalls.md#21-egui-consume_key-modal-stealing-and-ovenabled-gating)).
- **Pass explicit axis/style policy flags rather than `thread_local!` toggles** (`crates/chart-core/src/scales/`), and test rendered scenes and preflight checks under unmodified current defaults as well as `LegacyV1` fixtures.

## Shell and agent tooling

- **Write multi-line scripts to a scratch file and execute it** instead of fragile inline heredocs.
- **Never run commands that page or prompt** (`git --no-pager` / `GIT_PAGER=cat`).
- **Don't hide errors with `2>/dev/null`** when empty output is meaningful; use tool timeouts instead of GNU `timeout` (missing on macOS).
- **Pipe file lists into `xargs`** rather than relying on shell word splitting (breaks in `zsh`).
- **Validate all anchors before scripted edits and bound edits to their section**; inspect `git diff` after.
- **Build test binaries (`cargo test --no-run`) before timed runs.**
- **Use `git stash -u` and check `git status` before `git add -A`** (own worktree only).
