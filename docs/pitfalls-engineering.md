# Engineering Pitfalls (General Rules Adopted for CurveBook)

General Rust, tooling, persistence, and process rules mapped to CurveBook seams and gates. Always-on CurveBook rules live in [docs/pitfalls.md](pitfalls.md); read the relevant section below for your task.

Sections: [Rust](#rust) · [Git & PRs](#git-and-pull-requests) · [Build, CI & supply chain](#build-ci-and-supply-chain) · [Testing](#testing) · [Errors](#errors-and-failure-reporting) · [Files & atomic writes](#files-persistence-and-atomic-writes) · [Bounded input](#bounded-input-and-honest-truncation) · [Child processes & OS](#child-processes-and-os-integration) · [Concurrency](#concurrency-and-shared-state) · [Numerics](#numerics) · [Platform-specific](#platform-specific-code) · [Registries & naming](#registries-naming-and-single-sources-of-truth) · [MCP & control](#mcp-and-control-surfaces) · [UI & rendering](#ui-and-rendering) · [Shell & agent tooling](#shell-and-agent-tooling)

---

## Rust

- **Sort floats with `f64::total_cmp`, never `partial_cmp(...).unwrap_or(Ordering::Equal)`.** Rust's `sort_by` checks strict weak ordering at runtime and panics when `NaN` breaks transitivity; filter non-finite values first or use `total_cmp`.
- **Avoid lossy `as` casts at boundaries.** `-1.0_f64 as usize == 0`, `f64::NAN as usize == 0`, `f64::INFINITY as usize == usize::MAX`, and `u64::MAX as f64` rounds up to `2^64`. Use `TryFrom` for integer narrowing and explicit finite + range checks (`v.is_finite() && v >= 0.0 && v < bound`) before casting floats to integers.
- **Never depend on `HashMap` / `HashSet` iteration order.** Random per-process SipHash seeds make emitted rows, methods prose, SVG/PDF elements, warnings, and hashes non-deterministic; use `BTreeMap` / `BTreeSet` or sort explicitly whenever order is visible or hashed.
- **Use checked/saturating arithmetic and `.get()` instead of `slice[i]`, `len - 1`, or `rows * cols`.** Unchecked math panics in debug builds and silently wraps in release; use `.get()`/`.first()`/`.last()`, `.checked_sub`/`.saturating_sub`, and `.checked_mul` for dimensions and index math.
- **Never combine `#[serde(flatten)]` with `#[serde(deny_unknown_fields)]` on the same struct.** Serde breaks unknown-key validation when both appear together; also remember `#[serde(default)]` fires only on *omitted* keys, not explicit `null` (use `de_present_opt` for patch semantics).
- **Use character/boundary-aware string helpers instead of byte slicing.** Truncate or slice text containing scientific symbols (`μ`, `±`, `Δ`, `–`) or non-ASCII locales via `.chars().take(n)`, `.floor_char_boundary(n)`, or `.split_at_checked(...)` (`clippy::string_slice` denies `&s[..n]` in `src/`).
- **Prefer exhaustive matching and struct destructuring over `_ =>` and `..`** on internal domain enums and structs so adding a variant or field surfaces every handler at compile time ([pitfalls.md #18](pitfalls.md#18-schema-evolution-omissions-in-archetype-conversion-hook-sanitization-and-analysis-scope-helpers)).
- **Account for Edition 2024 temporary drop scopes.** Temporaries in `if let` scrutinees drop *before* the `else` branch, and block tail-expression temporaries drop before locals—useful for lock lifetimes, and worth checking on RAII guards.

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

- **Test the merge result when touching a gate or shared registry.** Two green PRs can conflict after merge (e.g., `untranslated_report`, `layers`, `status`, generated files); test via `git merge-tree` + `cargo xtask ci quick` when the base moved.
- **Ship `Cargo.lock` with every `Cargo.toml` dependency change.** CI runs `--locked` and `cargo xtask licenses` reads `Cargo.lock`.
- **Run `cargo fmt --all -- --check` last**, after all scripted edits, and lint with the pinned toolchain in [rust-toolchain.toml](../rust-toolchain.toml).
- **Isolate `CARGO_TARGET_DIR` per concurrent worktree in per-user private slots; reuse one for sequential work.** `xtask`'s `workspace_root()` resolves dynamically from `current_dir` (so sequential slot reuse checks the active worktree without rebuilding `xtask`), while concurrent worktrees still isolate `CARGO_TARGET_DIR` in a per-user `0o700` slot (`$XDG_CACHE_HOME/curvebook-slots` or `/tmp/cb-slots-<uid>`, `O_NOFOLLOW`, via `xtask/src/slot_lock.rs`) to avoid Cargo lock contention; pass `CARGO_INCREMENTAL=0` for one-shot gates and prune after landing.
- **Gate expensive PR workflows on `main` and non-draft PRs** (`branches: [main]`, `types: [opened, synchronize, reopened, ready_for_review]`, `if: github.event_name != 'pull_request' || github.event.pull_request.draft == false`).
- **Check build requirements on every early-return path** (`CURVEBOOK_FONTS_REQUIRED` in `crates/text/build.rs`).
- **Ignore secret/local files in repo [.gitignore](../.gitignore)**, not only global gitignore (`cargo xtask secrets`).
- **Test scanners on near-misses as well as hits, and build self-referential patterns with `concat!`** (`xtask/src/{secrets,brands}.rs`).
- **Never mask CLI exit codes before publishing or attesting** (distinguish explicit "not found" from auth/transport errors in `.github/workflows/release.yml` instead of `... || true`).

## Testing

- **Tests never touch the network, launch GUI apps, or write outside temp dirs.** Point config at temp dirs (`CURVEBOOK_CONFIG_DIR`, `--portable-dir`, `CURVEBOOK_NO_PREFS`) and keep OS viewer/clipboard launches opt-in (`CURVEBOOK_ALLOW_OS_GUI_DIALOG`).
- **Locate binaries with `env!("CARGO_BIN_EXE_<name>")`**, never by Cargo target layout.
- **Make host-data dependencies explicit and required in CI** (`CURVEBOOK_REQUIRE_CORPUS=1`, `cargo xtask corpus`).
- **Use `--no-fail-fast` when hunting failures, and rerun whole crates after a fix** (`cargo xtask test --no-fail-fast`).
- **Isolate process-wide mutations in a child process** (edition 2024 forbids `unsafe` `set_var`; see `crates/text/tests/text_suite/ui_shaping.rs`).
- **Never release a bound port and pass its number to a child.** Bind `:0` and report the port (or retry on conflict); probe refused connections with port `0`.
- **Give each test case its own temp dir** (PID + counter/timestamp) and clean it up.
- **Loopback fixtures read full requests before replying, set blocking before timeouts, and dispatch mock servers by `method`, not call order** (`crates/mcp/tests/`).
- **Wait for conditions with a deadline, never frame counts or sleeps** (`apps/curvebook/tests/desktop_suite/recovery_wiring.rs`).
- **Prove no-behaviour-change render/export refactors by comparing output bytes** (deterministic CPU render, `egui` rasterizer, SVG/PDF).
- **Test every new guard with a failing violation case** (`xtask/src/layers.rs`, `crates/ui-egui/src/i18n.rs`).
- **Verify mocked OS/kernel filesystem layouts against real systems** (e.g. real Linux `/sys/class/drm/card0/device/vendor`).
- **A skipped test is not a pass.** Read test output and PR check conclusions; gates delegating to tests must assert the expected test count ran (`cmd_i18n_report`).
- **Check that an assertion can fail.** Compare small *P* values with a relative tolerance (an absolute one accepts `0`), require confidence limits to have width, check the exact error of an invalid file, and confirm the test reaches the code it is named for.
- **Keep comments, assertions, and test names self-contained** — never embed untracked local-only audit IDs.

## Errors and failure reporting

- **Errors say what ran, what failed, and the concrete next step** (`EngineError::with_remediation`, `PlatformError::Io` context).
- **Best-effort steps log why they failed instead of silent `let _ =`.** Distinguish expected unsupported OS errors from real storage failures (`sync_dir`, `persist_window_preferences_best_effort`).
- **Check child exit status before parsing output** (`ProcessOutput::success`); test embedded interpreter scripts on their target OS.
- **Every request gets exactly one terminal reply, including early errors** (`crates/mcp/src/protocol.rs`, `crates/ui-egui/src/control_io/`).

## Files, persistence, and atomic writes

- **Use the one atomic writer** (`curvebook_platform::fs::write_atomic*`, [pitfalls.md #5](pitfalls.md#5-non-atomic-curvebook-saves-risking-truncation-on-crash)).
- **One owner per persisted file; secondary writers merge with disk** (`save_shortcut_preferences` in `apps/curvebook/src/main.rs`).
- **Only `NotFound` means nothing to lose.** Never overwrite an unreadable, busy, or newer-version file with defaults (`read_regular_file_bytes_if_exists`, `ensure_existing_preferences_not_newer`).
- **Persist to disk first; update in-memory state only after success** (`run_project_save`).
- **Report what happened to the file, not to the last step.** Once the rename succeeds, a failed folder sync, metadata read, or recovery step is a warning, not a retryable save failure; clear cells on Cut only after copy succeeds.
- **Create private files with final permissions on first open** via `curvebook_platform::private_fs::write_private_secret_file` (`0o600` Unix, protected NTFS DACL Windows).
- **Create lock directories first and treat only `AlreadyExists` as held** (`crates/format/src/recovery/`).
- **Treat externally editable files (`.curvebook.d/`) as untrusted** and name the offending file and remediation (`crates/format/src/archive/unpacked.rs`).
- **Compare paths component-wise without lowercasing** (`WorkdirGuard::resolve`; test sibling prefixes like `proj-backup`, mixed case, and trailing `/` / `/.` symlinks; see [pitfalls.md #23](pitfalls.md#23-workdirguard-trailing-slash-symlink-normalization-and-ambient-stdfs-toctou)).
- **Keep machine-local paths out of portable projects.** Resolve `LinkSource::ExternalDelimitedFile` relative to the project and report missing links without failing open.
- **Detect collisions after name sanitization** instead of silently overwriting (`sanitize_sheet_id` in `crates/mcp/src/formats.rs`).

## Bounded input and honest truncation

- **Bound work before allocating, on every code path including fallbacks.** Apply `ZipLimits`, `MAX_IMPORT_CELLS`, and `read_regular_file_bytes` (rejects FIFOs/oversized files via metadata) consistently.
- **Give long computations a whole-run budget that fails with a typed error** (`OdeFitBudgetGuard` in `crates/fit/src/dsl/ode.rs`).
- **Report truncation alongside the full count** (e.g., `"Showing first N of M stored rows"`).
- **Keep readable content and report skipped/unknown data via typed warnings** (`ImportReport` / `ImportWarning`); never treat partial reads as complete.
- **Keep sender/receiver frame limits aligned** (`MAX_REQUEST_BYTES`, `MAX_CONTROL_RESPONSE_BYTES`, `MAX_CONTROL_LINE_BYTES`).
- **Anything that can be saved must open again.** Apply the reader's limits before writing, and test files at the limit from this and the previous release whenever a limit changes.
- **Partial updates change only provided fields** (`merge_json_struct` / `de_present_opt`); test omitted, null, and explicit values.
- **An empty filter selects nothing or errors—never "everything"** (`handle_enable_toolset`).

## Child processes and OS integration

- **Deadlines cover cleanup.** `ProcessCommand` ([`crates/platform/src/process.rs`](../crates/platform/src/process.rs)) enforces wall/idle timeouts, process groups, `kill_group_and_wait`, and bounded error-path draining; use `.discard_output()` for backgrounded clipboard owners (`wl-copy`, `xclip`).
- **Treat OS launchers (`open`, `xdg-open`, `Start-Process`) as hand-off**, knowing some desktops block until exit (`os_integration.rs`).
- **Pass growable payloads via stdin or staged files, never argv** (`ProcessCommand::stdin_bytes`).
- **Prevent console window flashes on Windows** (`WINDOWS_CREATE_NEW_PROCESS_GROUP | WINDOWS_CREATE_NO_WINDOW`) and wait explicitly on Windows GUI-subsystem binaries in PowerShell (`Start-Process -Wait -PassThru` or piped capture in [`packaging/windows/smoke-test.ps1`](../packaging/windows/smoke-test.ps1)).
- **Don't equate spawn `NotFound` with "program missing"** (also fires for missing script interpreters); report candidates tried.
- **Don't rely on shell `PATH` in GUI apps** (macOS uses `/usr/bin/open`, `/usr/bin/osascript`) and pass absolute native `PathBuf` arguments.
- **Parse system tool text conservatively across OSes and locales** (`is_unix_pid_absent` defaults unrecognized output to "alive"; check FreeBSD in `release.yml`).
- **Measure elapsed durations and watchdogs with monotonic `Instant`, never wall-clock `SystemTime::now()`** (`apps/curvebook/src/hang_watch.rs`); reserve epoch timestamps for metadata.
- **Back off on persistent listener `accept()` errors, decouple blocking callbacks via a bounded channel, guard peer hang reports with PID/lock checks, and drop RAII guards (`PrimaryInstanceGuard`, control files) before `execve`** (`apps/curvebook/src/single_instance.rs`, [pitfalls.md #31](pitfalls.md#31-background-worker-commit-staleness-gpu-recovery-bypass-and-desktop-lifecycle-traps)).
- **Don't rely solely on `Drop` for crash-sensitive resources** (check owner PID liveness in `crates/format/src/recovery/` and test by killing the owner).
- **Keep GPU backend selection and startup dialogs narrow** ([pitfalls.md #14](pitfalls.md#14-desktop-startup-failures-on-windows-wgpu-adapters-headless-unix-and-corrupt-journals)): default Windows `wgpu` to `Backends::DX12` only (never `VULKAN` unless explicitly requested or stepped down via atomic `gpu-startup-state.json`), probe `is_surface_supported` lazily, gate native dialogs on `has_native_display_server` + `NativeDesktopLaunchError { dialog_shown }` (never from a catch-all panic hook), and fall back to an isolated per-instance journal when held or corrupt ([`gpu_startup.rs`](../apps/curvebook/src/gui_window/gpu_startup.rs), [`recovery.rs`](../apps/curvebook/src/desktop_host/recovery.rs)).
- **Smoke-test the packaged output, not `target/`** (`packaging/macos/verify.sh`, `packaging/linux/smoke-test.sh`).

## Concurrency and shared state

- **Bind lock guards to locals and drop before calling back into lock-acquiring code** (use `curvebook_platform::sync::{Mutex, RwLock}` per [pitfalls.md #9](pitfalls.md#9-panicking-clamp-raw-stdsync-locks-and-eguicombobox-popup-traps)).
- **Atomic rename does not serialize cross-process read-modify-write.** Hold an exclusive lease/lock across the full load-modify-write sequence (`crates/format/src/recovery/`).
- **Co-locate lock files inside the resource's own target root** (never split locks into `$XDG_RUNTIME_DIR` while targets live under `$XDG_CACHE_HOME` or `/tmp`, `xtask/src/slot_lock.rs`).

## Numerics

- **Use compensated summation from `+0.0` and normalize `-0.0` before display** (`curvebook_math::sum` / `sum_iter`, `format_number_sig_figs`, grid TSV formatter).
- **Compare identity/cache-key floats by bits (`f64::to_bits`)**, not `==` (`slice_bits_eq`).
- **Guard intermediate `exp`/`sinh`/`powi` overflows on large finite inputs** via log-space or normalized reciprocal forms (`1.0 / (1.0 + (25.0 / c).powi(7))`, `(ln_arg + linthresh.ln()).exp()`).
- **Guard subnormal reciprocals, product-sign underflow, `NaN` masking, and nanomolar scales** (see [pitfalls.md #22](pitfalls.md#22-subnormal-10--scale-overflow-a--b--00-underflow-max00-nan-masking-and-nanomolar-scale-collapse)).
- **Use scale-relative near-zero floors (`64.0 * f64::EPSILON * scale`) rather than bare `> 0.0`** so shifted near-constant data (`1e8 ± 1e-8`) does not divide by rounding noise while tiny signals (`1e-200`) still work; compare `w.sqrt() > dist_floor` instead of squaring `coord_scale`.

## Platform-specific code

- **Check `cfg(windows)` / `cfg(target_os = …)` branches locally** (`cargo check --target …`); main CI runs on Linux, while Windows/FreeBSD build in weekly/release runs.
- **Never combine Linux and macOS raw errno integers in one `#[cfg(unix)]` match arm** (split by `#[cfg(target_os = ...)]`) and never treat per-connection `PermissionDenied` on `accept(2)` as fatal to the listener (`apps/curvebook/src/live_control/transport.rs`).
- **Keep `/bin/sh` scripts strictly POSIX** (`cargo xtask workflows` runs `shellcheck`; test with `dash`) and preserve LF line endings ([.gitattributes](../.gitattributes)).

## Registries, naming, and single sources of truth

- **One implementation per rule** (shared helpers in `curvebook-platform`, canonical registries via `cmd::registry()` / `FormatRegistry::default_registry()`; see [docs/extending.md](extending.md)).
- **Store per-item metadata on the item** (`CommandSpec::effects` -> `ToolAnnotations::from_effects`), never in parallel name lists.
- **Follow the ID scheme** ([docs/command-ids.md](command-ids.md)), verify crate layers ([docs/architecture.md](architecture.md), `cargo xtask layers`), translate every user-visible label (`cargo xtask i18n-report`), and justify new options in one sentence (`UiCommandSpec::summary`).

## MCP and control surfaces

- **Enforce `--workdir` and split-root confinement (`ExternalPathPolicy::Workdir` / `SplitRoots`) with explicit read/write directionality on every file-bearing entry point and metadata probe** (`guard_for_write` / `is_write_dir` / `is_unpacked_write_project_path` for write destinations; keep JSON path sanitization single-sourced in [`crates/engine/src/path_policy/roots.rs`](../crates/engine/src/path_policy/roots.rs), [pitfalls.md #30](pitfalls.md#30-disjoint-split-root-path-directionality-and-duplicated-path-sanitizers), and test every file-bearing command under disjoint roots).
- **Prefer batch-capable tools with actionable errors** (`table.setCells`, `EngineError::with_remediation`) and keep `tools/list` lean via toolsets (`crates/mcp/src/toolsets.rs`).
- **Never expose secrets in inspection, errors, or logs** (redact `CURVEBOOK_CONTROL_TOKEN` and token paths everywhere and test for absence).
- **Keep MCP async task lifecycles monotonic and bounded** ([pitfalls.md #24](pitfalls.md#24-mcp-async-task-ttl-from-completion-cancelcompletion-locking-and-bounded-session-retention)): measure task TTL from `completed_at` (never `created_at`), serialize cancel/completion transitions under one lock, and enforce retention caps (`crates/mcp/src/protocol/tasks.rs`).
- **Deserialize the canonical tool argument struct when validating eligibility** (`CommandBatchArgs`, `CommandRunArgs`) instead of duplicating its JSON schema by hand.

## UI and rendering

- **Request animation repaints only while active** (`tick_animations_and_redraw`) and **paint strictly from memory** (no file I/O or spawns in `crates/ui-egui/src/`, enforced by `cargo xtask layers`).
- **Lay out from the settled `!ctx.will_discard()` pass**, driving paint, hit-testing, AccessKit, and `ui.inspect` from the same pass (`verify_egui_frame_parity`).
- **Debug flicker by diffing consecutive rasterized frames** (`render_egui_screenshot_rgba`), wrap unbounded content in a scroll area, verify contrast numerically in both themes (`WCAG_AA_UI_MIN_RATIO`), and trigger scroll-into-view on selection change only (`ensure_coord_visible`).
- **Never drive production layout from `FrameInspectMeta::entries`** (disabled on normal desktop frames; use per-pass `ctx.data` hints and look up temp caches via `ctx.data_mut`, [pitfalls.md #33](pitfalls.md#33-inspection-coupled-ui-layout-focusdrag-gating-and-importexport-pipeline-ordering)).
- **Clip marks and curves at axis limits and breaks; do not drop or flatten them** (test shortened, broken, log, and reversed axes, and warn about omitted points).
- **Preserve pre-BiDi logical UTF-8 slices for PDF `/ActualText`** rather than reconstructing strings from post-BiDi shaped glyph codepoints.
- **Gate `consume_key` on `ActiveModalKind` and filter overlays by `ov.enabled`** ([pitfalls.md #21](pitfalls.md#21-egui-consume_key-modal-stealing-and-ovenabled-gating)).
- **Pass explicit axis/style policy flags rather than `thread_local!` toggles** (`crates/chart-core/src/scales/`), and test scenes under current defaults as well as migrated pre-v12 fixtures.

## Shell and agent tooling

- **Write multi-line scripts to a scratch file and execute it** instead of fragile inline heredocs.
- **Never run commands that page or prompt** (`git --no-pager` / `GIT_PAGER=cat`).
- **Don't hide errors with `2>/dev/null`** when empty output is meaningful; use tool timeouts instead of GNU `timeout` (missing on macOS).
- **Pipe file lists into `xargs`** rather than relying on shell word splitting (breaks in `zsh`).
- **Validate all anchors before scripted edits and bound edits to their section**; inspect `git diff` after.
- **Build test binaries (`cargo test --no-run`) before timed runs.**
- **Use `git stash -u` and check `git status` before `git add -A`** (own worktree only).
