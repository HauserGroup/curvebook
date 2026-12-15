# CurveBook Audit Ledger

Append-only ledger for verified code-audit findings. Once findings are remediated, distill recurring classes into [docs/pitfalls.md](../pitfalls.md) and [docs/pitfalls-engineering.md](../pitfalls-engineering.md) and reset this ledger.

> **Status:** `CB-831`–`CB-1155` were remediated in PRs #384–#420 and recurring classes were distilled into [docs/pitfalls.md](../pitfalls.md) (#25–#27). This ledger is intentionally retained for now pending reset (next sequential ID: `CB-1156`).

## Rules

- **Audit Passes:**
  1. **Pass 1:** Bugs and unintended behaviour
  2. **Pass 2:** Hardening and robustness
  3. **Pass 3:** Performance
  4. **Pass 4:** Simplification and maintainability
- **Severity Scale:**
  - `P0` — Crash, data loss, corruption, or security bypass
  - `P1` — Wrong scientific/statistical result, major functional bug, or severe robustness gap
  - `P2` — Moderate bug, edge-case gap, or meaningful performance/maintainability issue
  - `P3` — Minor issue or low-risk cleanup
- **Finding IDs:** Sequential starting at `CB-831` (`CB-001`–`CB-830` were remediated). Zero gaps or duplicates.
- **Cycle 2026-12-14 (`CB-1102`+):** regression review of the remediation PRs #362–#380 plus a full audit of under-covered crates (`mcp`, `apps/curvebook-cli`, `render`, `pdf`, `svg`, `tools`, `testkit`, `palette`, `xtask`). Locations and line numbers refer to commit `aca7ae20`.
- **Cycle 2026-12-14b (`CB-1156`+, Pass 3 — Performance):** performance and speed audit of the full codebase, starting with code outside the core math crates (`ui-egui`, `engine`, `format`, `text`, `chart`, `render`, `svg`, `pdf`, `palette`, `doc`, `platform`, `tools`, `mcp`, `apps/*`), then `math`, `stats`, `fit`, `transform`. Findings target hot paths (per-frame GUI work, per-command/recalc work, import/export, rendering, solvers) with a concrete trigger and estimated cost. Locations and line numbers refer to commit `9c4eca66`.

### Entry Template

```markdown
### CB-NNN — Short description
- **Severity:** `P1` | `P2` | `P3`
- **Location:** `path/to/file.rs:line` (`symbol`)
- **Evidence:** What the code does and why it is wrong.
- **Trigger / Impact:** Concrete scenario and user/system impact.
- **Suggested Fix:** Minimal, targeted remediation.
```

---

## Findings

### CB-831 — `bessel_k0_small` / `bessel_k1_small` produce `+Inf` / `NaN` on positive subnormal `x`
- **Severity:** `P1`
- **Location:** `crates/math/src/special/bessel.rs:509` (`bessel_k0_small`), `crates/math/src/special/bessel.rs:531` (`bessel_k1_small`)
- **Evidence:** `bessel_y0_series` (`bessel.rs:351`) and `bessel_y1_series` (`bessel.rs:377`) compute `x.ln() - core::f64::consts::LN_2` because `half_x = 0.5 * x` underflows to `0.0` for positive subnormals, but `bessel_k0_small` and `bessel_k1_small` still compute `half_x.ln()`.
- **Trigger / Impact:** For `x = f64::from_bits(1)`, `bessel_k(0, x)` returns `+Inf` instead of `~744.44` and `bessel_k(1, x)` returns `NaN` instead of `+Inf`.
- **Suggested Fix:** Replace `half_x.ln()` with `x.ln() - core::f64::consts::LN_2` in both `bessel_k0_small` and `bessel_k1_small`.

### CB-832 — Work-budget aborts (`WORK_BUDGET_ALGORITHM`) swallowed or re-tagged in `dist/core.rs` and `dist/noncentral.rs`
- **Severity:** `P1`
- **Location:** `crates/math/src/dist/core.rs:416,789,803,824,861,875,896,992,1016` (`student_t_two_sided_isf`, `f_isf`, `f_ppf`, `chi2_ppf`, `chi2_isf`), `crates/math/src/dist/noncentral.rs:96,108,125` (`reg_gamma_eval_safe`, `reg_beta_eval_safe`, `ln_reg_beta_eval_safe`)
- **Evidence:** Twelve `Err(MathError::NotConverged { .. })` catch arms match unconditionally instead of guarding `algorithm != WORK_BUDGET_ALGORITHM` (unlike `special/inc_beta.rs` and `special/hypergeom.rs:1577`). `reg_beta_eval_safe` and `ln_reg_beta_eval_safe` also duplicate `inc_beta.rs`'s Temme fallback for `a, b >= 1e6`.
- **Trigger / Impact:** Under `with_math_work_budget`, a budget abort is silently converted into an `Ok(...)` asymptotic approximation or re-tagged with `iterations: 0`, breaking callers that detect `WORK_BUDGET_ALGORITHM`.
- **Suggested Fix:** Guard every `NotConverged` fallback in `dist/core.rs` and `dist/noncentral.rs` with `if algorithm != WORK_BUDGET_ALGORITHM`, and remove the redundant normal-approximation fallbacks in `reg_beta_eval_safe` / `ln_reg_beta_eval_safe`.

### CB-833 — `harrell_davis_dot_sorted` fails to validate `weights` for non-finite values
- **Severity:** `P1`
- **Location:** `crates/math/src/quantile.rs:173-207` (`harrell_davis_dot_sorted`)
- **Evidence:** The doc comment promises `Err(MathError::DomainError)` if any element is non-finite, and lines 183–187 validate `sorted`, but `weights` is never checked for finiteness. Non-finite weights propagate `NaN` through `acc.add(...)` and `clamp_or_lo(first, last)` into `Ok(f64::NAN)`.
- **Trigger / Impact:** Violates documented error contract and silently leaks `NaN` into downstream quantile/bootstrap results.
- **Suggested Fix:** Validate `weights.iter().all(|w| w.is_finite())` alongside `sorted`, returning `MathError::DomainError { name: "weights", value: w }`.

### CB-834 — `sample_large_custom_stops` subsampled fingerprint can serve stale cached colors and hashes already-normalized ramps
- **Severity:** `P1`
- **Location:** `crates/palette/src/colormap.rs:541-644` (`sample_custom_stops`, `fingerprint_stops`, `sample_large_custom_stops`)
- **Evidence:** When `stops.len() > MAX_CUSTOM_STOPS` (256), `fingerprint_stops` only hashes 256 subsampled indices; mutating an unsampled element in-place leaves `len` and the fingerprint unchanged, serving stale colors from `CUSTOM_RAMP_CACHE`. Additionally, `sample_custom_stops` only checks `is_normalized_stops` for `stops.len() <= 64`, forcing 65..=256-stop pre-normalized ramps through hashing + clone/sort, and lines 628–635 duplicate `normalize_custom_stops`.
- **Trigger / Impact:** Silent cache poisoning on in-place mutation of >256-stop ramps and unnecessary allocation/hashing for 65..=256-stop normalized ramps.
- **Suggested Fix:** Check `is_normalized_stops` before caching, restrict caching to `stops.len() <= MAX_CUSTOM_STOPS` with a full hash (falling back to `sample_custom_stops_unsorted` for oversized unvalidated ramps), and share the normalization helper.

### CB-835 — `Oklch::new` can produce `h_deg == 360.0`, violating its `[0, 360)` invariant
- **Severity:** `P2`
- **Location:** `crates/palette/src/space.rs:267-269` (`Oklch::new`)
- **Evidence:** `Oklab::to_oklch` (`space.rs:240-241`) guards `if raw_h_deg >= 360.0 || raw_h_deg == 0.0 { 0.0 }` because `(-1e-17_f64).rem_euclid(360.0) == 360.0`, whereas `Oklch::new` returns `sanitize_finite(h_deg).rem_euclid(360.0)` without that guard.
- **Trigger / Impact:** Tiny negative hue inputs violate `Oklch`'s documented `[0, 360)` invariant.
- **Suggested Fix:** Extract a shared `normalize_hue_deg(h_deg: f64) -> f64` helper used by both `Oklch::new` and `Oklab::to_oklch`.

### CB-836 — Unvalidated tolerances in `brent_root` / `integrate_adaptive` and uncompensated `total_err` drift
- **Severity:** `P2`
- **Location:** `crates/math/src/quad.rs:187-240` (`integrate_adaptive`), `crates/math/src/roots.rs:35-131` (`brent_root`)
- **Evidence:** Neither function validates `options.rel_tol` / `options.abs_tol` (`is_finite() && >= 0.0`); negative `tol` in `brent_root` reverses minimum step direction and `NaN` poisons `x_b`. In `integrate_adaptive`, `err_l`/`err_r` are not checked for finiteness and `total_err` is updated via incremental subtraction `total_err += (err_l + err_r) - worst.err` without recomputing from `pool` via `NeumaierSum`.
- **Trigger / Impact:** Cancellation drift can under-estimate quadrature error (or go negative); invalid tolerances cause silent misbehavior instead of `MathError::InvalidParameter`.
- **Suggested Fix:** Validate `abs_tol`/`rel_tol` at entry in both functions, check `err_l.is_finite() && err_r.is_finite()`, and recompute `total_err` with `NeumaierSum` over `pool`.

### CB-837 — ~115-line log-space Halley + subnormal bit-bisection solver duplicated in `inc_beta.rs` and `inc_gamma.rs`
- **Severity:** `P2`
- **Location:** `crates/math/src/special/inc_beta.rs:556-676` (`polish_beta_log_root`, `solve_beta_log_space`), `crates/math/src/special/inc_gamma.rs:553-665` (`polish_gamma_log_root`, `solve_gamma_log_space`)
- **Evidence:** Both files carry near-identical copies of the 4-iteration linear-space Halley polisher, subnormal bit-bisection fallback, and 64-iteration log-space safeguarded Halley/bisection loop.
- **Trigger / Impact:** Fixes, tolerance adjustments, or work-budget updates must be synchronized across two 115-line copies.
- **Suggested Fix:** Extract a crate-private `solve_monotone_log_space` + `polish_log_root` helper in `crates/math/src/roots.rs`.

### CB-838 — Duplicated core numerical primitives across `crates/math`
- **Severity:** `P2`
- **Location:** `crates/math/src/special/inc_beta.rs:27-35`, `crates/math/src/special/inc_gamma.rs:40-64,77-102,290-298`, `crates/math/src/special/gamma.rs:29-51,108-136`, `crates/math/src/dist/studentized_range.rs:381-389`, `crates/math/src/dist/core.rs:84-101,714-720`, `crates/math/src/sum.rs:143-156`, `crates/math/src/linalg/matrix.rs:369-382`, `crates/math/src/dist/noncentral.rs:32-74`
- **Evidence:** Foundational helpers are re-implemented across modules: `ln_one_minus_exp` (4x), `ldexp` / `scale_pow2` (3x), Euler-Maclaurin zeta table (2x), Loader deviance series (`deviance_bd0` vs `gamma_deviance`, differing in cutoff `0.1` vs `0.45`), and `noncentral::gauss_legendre_24` duplicating `quad::build_even_gauss_legendre` / `gl32_nodes_weights()`.
- **Trigger / Impact:** Unnecessary code surface and edge-case divergence risk across numerical kernels.
- **Suggested Fix:** Promote `ln_one_minus_exp`, `scale_pow2`, and `zeta_minus_one_table` to `pub(crate)`, unify `deviance_bd0` / `gamma_deviance`, and reuse `quad::gl32_nodes_weights()` in `noncentral.rs`.

### CB-839 — Monolithic `special/hypergeom.rs` (2,059 LOC) with duplicated adaptive log-sum-exp quadrature and 17 `classify_nonpos_int` matches
- **Severity:** `P2`
- **Location:** `crates/math/src/special/hypergeom.rs:40-144,994-1067,1826-1895` (`Dd`, `confluent_u_positive_a_ln`, `hyp2f1_euler_integral_scaled`, `classify_nonpos_int`)
- **Evidence:** A single 2,059-line file bundles a double-double `Dd` module, `bessel_j_seq_dd`, `hyp1f1`, `confluent_u`, and `hyp2f1`. `confluent_u_positive_a_ln` and `hyp2f1_euler_integral_scaled` duplicate the same ~70-line bracket-scan + log-sum-exp trapezoidal rule (recomputing all `0..=steps` nodes on each doubling instead of reusing even nodes). Seventeen identical `match classify_nonpos_int(...)` blocks add ~100 LOC of boilerplate.
- **Trigger / Impact:** High maintenance burden, duplicated quadrature code, and ~2x redundant integrand evaluations per doubling level.
- **Suggested Fix:** Split into `special/hypergeom/{mod.rs, dd.rs, confluent.rs, gauss.rs}`, share `integrate_log_sum_exp_trap` (reusing even nodes), and replace `classify_nonpos_int` with `try_nonpos_int_deg(v, algo) -> Result<Option<usize>, MathError>`.

### CB-840 — Duplicated Householder QR / `solve_basic` loops and wasted `x_sub` allocation in `linalg/qr.rs`
- **Severity:** `P2`
- **Location:** `crates/math/src/linalg/qr.rs:179-211,223-314,726-752,1053,1083-1107` (`qr_col_pivoted_into`, `factor_householder`, `PivotedQrWorkspace::solve_basic_into`, `PivotedQr::solve_basic`, `extract_basic_submatrix`)
- **Evidence:** `extract_basic_submatrix` allocates and fills `x_sub = DenseMatrix::zeros(n, r)?` that its sole caller at line 1053 immediately discards (`_x_sub`). `qr_col_pivoted_into` and `solve_basic_into` duplicate the full Householder loop and back-substitution/unpermutation logic of `factor_householder` and `PivotedQr::solve_basic`.
- **Trigger / Impact:** Wasted `n x r` allocation/copy per rank-deficient least-squares call and dual maintenance of core QR kernels.
- **Suggested Fix:** Drop `x_sub` from `extract_basic_submatrix` and factor shared Householder and back-substitution helpers between `PivotedQr` and `PivotedQrWorkspace`.

### CB-841 — Redundant hot-path evaluations in `noncentral.rs`, `dunnett.rs`, `studentized_range.rs`, and `palette/src/space.rs`
- **Severity:** `P2`
- **Location:** `crates/math/src/dist/noncentral.rs:688-740` (`nct_positive_t_eval`), `crates/math/src/dist/dunnett.rs:277-291,344-358`, `crates/math/src/dist/studentized_range.rs:673-687`, `crates/palette/src/space.rs:391-398` (`oklab_even_steps`)
- **Evidence:** `nct_lower_pos_t_log_space_if_underflowing` evaluates 4 special functions (`reg_beta_xy` and `ln_beta_kernel` twice) and returns `Ok(None)`, then `nct_bidirectional_lower_sum` immediately recomputes them. `dunnett.rs` and `studentized_range.rs` re-evaluate both 2D bracket-endpoint integrals after the expansion loop already checked them. `oklab_even_steps` recomputes `start.to_oklab()` and `end.to_oklab()` on every loop step.
- **Trigger / Impact:** Avoidable 2x–3x overhead on hot statistical root-finding and palette generation paths.
- **Suggested Fix:** Pass precomputed terms into `nct_bidirectional_lower_sum`, track bracket success flags out of the expansion loops in `dunnett.rs` / `studentized_range.rs`, and hoist `to_oklab()` outside the loop in `oklab_even_steps`.

### CB-842 — Duplication, missing subnormal guard, and `#[allow(clippy::too_many_arguments)]` in `linalg/svd.rs`
- **Severity:** `P3`
- **Location:** `crates/math/src/linalg/svd.rs:167,317-332,370-426` (`orthogonalize_transposed_pair`, `vec_norm2`, `pseudoinverse`, `solve_least_squares`, `ata_pseudoinverse`)
- **Evidence:** `vec_norm2` omits the `scale < f64::MIN_POSITIVE` subnormal guard used by `matrix.rs:311,340`; `pseudoinverse` and `ata_pseudoinverse` duplicate `V * Sigma^+`; `solve_least_squares` manually re-implements `self.v.matvec(&coeff)`; `orthogonalize_transposed_pair` suppresses `clippy::too_many_arguments` across 8 unpacked parameters.
- **Trigger / Impact:** Minor subnormal precision hazard and avoidable duplication/suppression in SVD internals.
- **Suggested Fix:** Share a subnormal-safe `slice_norm2`, extract `Svd::v_scaled`, call `self.v.matvec(&coeff)`, and group Jacobi parameters into a `JacobiState` struct.

### CB-843 — Fourfold duplicated `NotConverged` asymptotic fallback in `special/inc_beta.rs`
- **Severity:** `P3`
- **Location:** `crates/math/src/special/inc_beta.rs:263-406` (`reg_beta_xy`, `ln_reg_beta_xy`)
- **Evidence:** Both functions duplicate validation, asymptotic fast-paths, reflection, and four identical copies of the 3-arm `NotConverged` fallback (Temme, large-`b` gamma, large-`a` gamma).
- **Trigger / Impact:** Unnecessary duplication in a sensitive special-function kernel.
- **Suggested Fix:** Extract a shared internal `NotConverged` asymptotic fallback helper parameterized by `log_space: bool`.

### CB-844 — Minor API ergonomics & missing root re-exports in `crates/palette` and `crates/math`
- **Severity:** `P3`
- **Location:** `crates/palette/src/lib.rs:31-34`, `crates/math/src/format.rs:47,59,132,156`, `crates/math/src/dist/noncentral.rs:332-337` (`alpha_from_confidence`)
- **Evidence:** `crates/palette/src/lib.rs` re-exports `ColorRamp` and `MAX_DISCRETE_SAMPLES` but omits `ColorRampError` and `MAX_CUSTOM_STOPS`. `format_significant_digits` takes `sig_figs: u8` while sibling functions take `usize` and includes a dead `abs_v.log10().floor()` fallback on line 59. `noncentral.rs::alpha_from_confidence` duplicates `ConfidenceLevel::from_percent`.
- **Trigger / Impact:** Inconsistent public ergonomics and small dead/duplicated helpers.
- **Suggested Fix:** Re-export `ColorRampError` and `MAX_CUSTOM_STOPS`, reuse `ConfidenceLevel::from_percent`, and remove the dead `log10()` fallback.

### CB-845 — `reveal_in_file_manager` captures stdio pipes, causing Linux `xdg-open` to time out and kill the launched file manager
- **Severity:** `P1`
- **Location:** `crates/platform/src/process.rs:336-370` (`reveal_in_file_manager`)
- **Evidence:** `ProcessCommand::discard_output` (`process.rs:196-206`) documents that launchers like `xdg-open` must redirect stdio to `Stdio::null()`, yet `reveal_in_file_manager` runs `xdg-open` with default piped stdout/stderr and a 5s wall/idle timeout. Also, there is no `#[cfg(not(any(unix, windows)))]` fallback, and Windows `explorer.exe /select,<path>` commonly exits with status `1` on successful handoff, failing `if output.success`.
- **Trigger / Impact:** On Linux desktops where the file manager inherits stdout/stderr, `ProcessCommand::run()` waits for pipe EOF, hits the 5s timeout, kills the process group (`kill -s KILL -- -<pgid>`), closing the user's file manager and returning `TimedOut`.
- **Suggested Fix:** Call `.discard_output()` in `reveal_in_file_manager`, add a non-unix/windows fallback error, and handle `explorer.exe`'s status-code-1 handoff on Windows.

### CB-846 — `open_regular_file_readonly` omits `O_NONBLOCK` on Unix, allowing a FIFO to hang `open(2)` indefinitely
- **Severity:** `P1`
- **Location:** `crates/platform/src/fs/read.rs:66-76` (`open_regular_file_readonly`)
- **Evidence:** Unlike `open_regular_file_bounded`, `read_regular_file_inner`, `FileFingerprint::capture`, and `ConfinedDir::open_nonblocking_regular_file` (which pre-stat and open with `O_NONBLOCK`), `open_regular_file_readonly` calls `File::open(path)` directly before checking `is_file()`.
- **Trigger / Impact:** Opening a Unix FIFO without a writer blocks the thread indefinitely in `open(2)`.
- **Suggested Fix:** Delegate `open_regular_file_readonly` to `open_regular_file_bounded(path, usize::MAX).map(|(f, _)| f)` (or `open_nonblocking_regular_file`).

### CB-847 — `WorkerHandle::spawn` uses panicking `std::thread::spawn` inside fallible `ProcessCommand::run`
- **Severity:** `P1`
- **Location:** `crates/platform/src/process.rs:238-240,953-965` (`WorkerHandle::spawn`, `ProcessCommand::run`)
- **Evidence:** `WorkerHandle::spawn` calls `std::thread::spawn(...)`, which panics on OS thread-creation failure (`EAGAIN`/`ENOMEM`), despite `ProcessCommand::run` returning `Result<ProcessOutput, PlatformError>`.
- **Trigger / Impact:** Under thread or memory pressure, `ProcessCommand::run` panics instead of returning `Err(PlatformError::Io)`, violating the zero-panic invariant.
- **Suggested Fix:** Use `std::thread::Builder::new().spawn(...)`, return `Result<WorkerHandle, PlatformError>`, and propagate with `?`.

### CB-848 — `current_unix_uid` and `current_windows_user_sid` permanently cache transient failures in `OnceLock`
- **Severity:** `P2`
- **Location:** `crates/platform/src/private_fs.rs:582-603` (`current_unix_uid`), `crates/platform/src/private_fs.rs:954-974` (`current_windows_user_sid`)
- **Evidence:** Both functions store `Result<..., String>` inside a `OnceLock` around subprocess fallbacks (`id -u`, `whoami.exe /user /fo csv /nh`).
- **Trigger / Impact:** A single transient timeout or spawn error on first call permanently latches `Err(...)` for the process lifetime, breaking all subsequent write locks, atomic writes, and secret-file operations.
- **Suggested Fix:** Cache only `Ok` values (`OnceLock<u32>` / `OnceLock<String>`) so transient errors can recover on retry.

### CB-849 — `read_private_secret_file_{unix,windows}` mishandles TOCTOU `NotFound` and Unix `ELOOP` on `open`
- **Severity:** `P2`
- **Location:** `crates/platform/src/private_fs.rs:883-942` (`read_private_secret_file_unix`), `crates/platform/src/private_fs.rs:1161-1196` (`read_private_secret_file_windows`)
- **Evidence:** Both return `Ok(None)` if `symlink_metadata` reports `NotFound`, but map `NotFound` from the subsequent `open` call to `Err(PlatformError::Io)`. On Unix, `ELOOP` from `O_NOFOLLOW` on line 924 is mapped to `PlatformError::Io` instead of `PlatformError::InvalidPath` (unlike `fs/locks.rs:207-208` and `confined_fs.rs:444-445`).
- **Trigger / Impact:** Concurrent deletion or symlink replacement between stat and open returns the wrong error variant.
- **Suggested Fix:** Map `ErrorKind::NotFound` from `open` to `Ok(None)` on both platforms and `is_unix_eloop(&err)` to `PlatformError::InvalidPath` on Unix.

### CB-850 — Duplication and temp-file naming drift across `crates/platform` (`fs/`, `confined_fs.rs`, `private_fs.rs`, `sync/graph.rs`)
- **Severity:** `P2`
- **Location:** `crates/platform/src/fs/read.rs:329-336`, `crates/platform/src/confined_fs.rs:343-364,903-912`, `crates/platform/src/private_fs.rs:277-289,315-366,535-547,935-941,1008-1053,1189-1195`, `crates/platform/src/fs/locks.rs:78-86,141-153`, `crates/platform/src/control_auth.rs:77-87`, `crates/platform/src/fs/sweep.rs:98`, `crates/platform/src/process.rs:698`, `crates/platform/src/sync/graph.rs:324-344,434-457`
- **Evidence:** Multiple helpers are duplicated across modules: bounded `Read::take` + `FileTooLarge` (4x), streaming SHA-256 `FileFingerprint` (2x), verified Unix `ConfinedDir` open (2x), Windows `icacls.exe` wrappers (2x), lowercase hex encoding (3x), Unix `kill` binary lists (2x), fast-path lock acquisition (2x), and unconfined temp-file staging (`private_fs.rs:324` uses `.{file_name}.{pid}.{seq}.tmp` vs `fs/atomic.rs:438`'s `.{stem}.tmp.{pid}.{seq}`).
- **Trigger / Impact:** Maintenance duplication and real behavioral drift: `sweep_stale_temp_files` (`fs/sweep.rs:68-82`) will never recognize or clean up orphaned unconfined secret temp files.
- **Suggested Fix:** Consolidate `pub(crate)` helpers (`read_bounded_to_end`, `fingerprint_open_file`, `open_verified_unix_confined_dir`, `apply_windows_private_acl`, `UNIX_KILL_BINS`), reuse `sha256::digest_to_hex`, and route `write_private_secret_file_unconfined` through `fs::atomic::create_unique_sibling_temp_with` + `StagedSibling`.

### CB-851 — Monolithic `private_fs.rs` (1,852 LOC) mixes four concerns with heavy `#[cfg]` interleaving
- **Severity:** `P2`
- **Location:** `crates/platform/src/private_fs.rs:1-1852`
- **Evidence:** Combines cross-platform token-dir resolution, Unix UID/UPG/file I/O, Windows SID/SDDL/`icacls` logic, a ~280-line CSV/SDDL parser, and 370 lines of tests in one file with 15 `#[cfg]`-gated imports.
- **Trigger / Impact:** Difficult to navigate and audit platform-specific security invariants cleanly.
- **Suggested Fix:** Split into `crates/platform/src/private_fs/{mod.rs, unix.rs, windows.rs, sddl.rs, tests.rs}`.

### CB-852 — No-op `if/else if` in macOS ACL preservation and redundant re-stat in `WorkdirGuard::new`
- **Severity:** `P3`
- **Location:** `crates/platform/src/fs/atomic.rs:314-320` (`preserve_macos_metadata_best_effort`), `crates/platform/src/path_guard.rs:80-90` (`WorkdirGuard::new`)
- **Evidence:** `preserve_macos_metadata_best_effort` strips `"group:"`/`"user:"` and immediately re-prepends the identical prefix via `format!`. `WorkdirGuard::new` catches `PlatformError::InvalidPath` from `ConfinedDir::open_ambient` and re-runs `fs::metadata(workdir)`, discarding the underlying OS `{err}` detail.
- **Trigger / Impact:** Dead string formatting on macOS and lost OS error diagnostics (`PermissionDenied` vs `NotFound`) on workdir open failure.
- **Suggested Fix:** Pass `entry` directly to `chmod +a` and preserve `open_ambient`'s error detail in `WorkdirGuard::new`.

### CB-853 — Opaque `Result<_, String>` error types in `control_auth.rs` and `private_fs.rs`
- **Severity:** `P3`
- **Location:** `crates/platform/src/control_auth.rs:50` (`ControlAuth::from_token`), `crates/platform/src/private_fs.rs:411,434,466` (`read_control_token_file`, `parse_whoami_user_sid_csv`, `validate_windows_private_sddl`)
- **Evidence:** These public APIs return `Result<_, String>` rather than typed error enums, unlike the rest of `crates/platform` (`PlatformError`, `Base64Error`, `LockError`).
- **Trigger / Impact:** Callers cannot distinguish missing files, permission errors, and syntax failures programmatically.
- **Suggested Fix:** Introduce structured error variants on `PlatformError` (or a dedicated `ControlAuthError`).

### CB-854 — Two `#[allow(clippy::too_many_arguments)]` suppressions in `sync/graph.rs`
- **Severity:** `P3`
- **Location:** `crates/platform/src/sync/graph.rs:160,517` (`LockGraph::expand_lock_neighbors`, `handle_timeout`)
- **Evidence:** Both functions unpack 8 waiter-identity and BFS-state parameters instead of grouping them.
- **Trigger / Impact:** Minor readability and signature maintenance friction.
- **Suggested Fix:** Group into small internal `WaiterCtx<'a>` and `BfsState` structs and remove both `#[allow(clippy::too_many_arguments)]` attributes.

### CB-855 — Validation and non-finite float drift across `ProjectDocument`, `GraphSpec`, `ResultSheet`, `DataSheet`, and `InfoConstant`
- **Severity:** `P1`
- **Location:** `crates/doc/src/project.rs:365-408,778-805,854-877,1425-1444`, `crates/doc/src/graph.rs:2371-2705,2844`, `crates/doc/src/links.rs:489-521`, `crates/doc/src/info.rs:80-98`
- **Evidence:** `ProjectDocument::deserialize_with_mode` validates `figure_style` but skips `validate_axis_link_groups()`, whereas `ProjectDocument::validate()` validates `axis_link_groups` and skips `figure_style`. `GraphSpec::validate()`, `validate_geometry_and_bounds()`, and `first_non_finite_float()` never check `self.figure_style`. `ProjectDocument::first_non_finite_float()` omits `figure_style`, `axis_link_groups`, and `ResultSheet::bootstrap_distributions`. `DataSheet::validate()` never validates `exclusion_notes`, and `InfoConstant::validate()` leaves `ConstantValue::Date(String)` unbounded.
- **Trigger / Impact:** In-memory mutations or deserialized JSON can carry `NaN`/`±Inf`, invalid style dimensions, or unbounded strings past `validate()` and `first_non_finite_float()`.
- **Suggested Fix:** Validate `figure_style` inside `GraphSpec::validate_geometry_and_bounds()` and `ProjectDocument::validate()`; cover `figure_style`, `axis_link_groups`, and `bootstrap_distributions` in `first_non_finite_float()`; validate `axis_link_groups` on deserialize, `exclusion_notes` in `DataSheet::validate()`, and `ConstantValue::Date` length in `InfoConstant::validate()`.

### CB-856 — Unreachable dead function `first_non_finite_nonlinear_bounds` in `crates/doc/src/project.rs`
- **Severity:** `P3` (downgraded from `P1` in Phase 0 triage)
- **Location:** `crates/doc/src/project.rs:1404-1423,1440-1443` (`first_non_finite_nonlinear_bounds`, `first_non_finite_result_float`)
- **Evidence:** `first_non_finite_result_float` calls `res.analysis.first_non_finite_float()` (which delegates to `nonlinear_fit_first_non_finite_float` in `analysis/finite.rs:279-310`, checking the exact superset of fields) immediately before calling `first_non_finite_nonlinear_bounds`.
- **Trigger / Impact:** `first_non_finite_nonlinear_bounds` is unreachable dead code duplicating `analysis/finite.rs`.
- **Suggested Fix:** Delete `first_non_finite_nonlinear_bounds` and rely directly on `res.analysis.first_non_finite_float()`.

### CB-857 — Catch-all overloading of `DocError::InvalidCellValue` and `DocError::InvalidIdentifier` with dummy `TableKind` arguments
- **Severity:** `P2`
- **Location:** `crates/doc/src/project.rs:665-670`, `crates/doc/src/layout.rs:518-520,590-595`, `crates/doc/src/image.rs:140-145,185-190,278-287`, `crates/doc/src/graph.rs:486`, `crates/doc/src/result/mod.rs:646-845`, `crates/doc/src/info.rs:90,175,230`, `crates/doc/src/ids.rs:233,242,313,319`
- **Evidence:** Image asset collisions, layout geometry, result sheets, info constants, and floating notes fabricate `DocError::InvalidCellValue { archetype: TableKind::Xy/Column, row: 0, col: 0, ... }` or `DocError::InvalidIdentifier`. `CropInsetsPt::validate`, `ImageBorderSpec::validate`, and `EmbeddedTableStyle::validate` carry dummy/unused `TableKind` parameters solely to build `InvalidCellValue`.
- **Trigger / Impact:** Misleading error messages (e.g. reporting an image asset collision as an invalid `Xy` cell at `(0, 0)`), polluted signatures, and impaired structured error classification.
- **Suggested Fix:** Add dedicated `DocError` variants (`InvalidLayoutSpec`, `InvalidResultSheet`, `InvalidImageAsset`, `InvalidInfoSheet`, `InvalidFloatingNote`, `InvalidAnalysisSpec`) and remove the dummy `TableKind` parameters.

### CB-858 — Lockstep parallel traversals for `AnalysisKind` hooks/sheet IDs, `GraphSpec` text fields, and paired-`InfoSheet` chain walks
- **Severity:** `P2`
- **Location:** `crates/doc/src/analysis.rs:339-394`, `crates/doc/src/remap.rs:189-250,287-304,402-444`, `crates/doc/src/project.rs:698-722,1009-1067,1122-1152`, `crates/doc/src/graph.rs:2853-2889`
- **Evidence:** Three separate match blocks enumerate the same `AnalysisKind` variants for hook extraction, merge remapping, and DAG dependency collection; two separate traversals enumerate `GraphSpec` hookable text fields; and the cycle-guarded paired-`InfoSheet` chain walk is implemented four times across `project.rs` and `remap.rs`.
- **Trigger / Impact:** Adding a new hookable field or `SheetId`-bearing `AnalysisKind` variant requires lockstep edits; missing one silently breaks project merge or DAG invalidation.
- **Suggested Fix:** Introduce canonical `visit_hooks[_mut]` / `visit_sheet_ids[_mut]` on `AnalysisKind` and `visit_text_fields[_mut]` on `GraphSpec`, and replace `remap::PairedInfoIndex` with `SheetIndex::paired_info_sheet_id`.

### CB-859 — Duplicate boolean state `GraphSpec::estimation_paired_lines` vs `estimation.paired_lines` with one-way OR deserialization
- **Severity:** `P2`
- **Location:** `crates/doc/src/graph.rs:1579,1794-1799,2804-2808` (`EstimationPlotSpec::paired_lines`, `GraphSpec::estimation_paired_lines`, `GraphSpec::deserialize`)
- **Evidence:** Both booleans are public serialized fields, and `GraphSpec::deserialize` ORs them together so if either is `true`, both become `true`.
- **Trigger / Impact:** Setting only one of the two fields to `false` and saving causes reload to silently flip both back to `true`.
- **Suggested Fix:** Make `estimation.paired_lines` the single serialized source of truth and keep `estimation_paired_lines: Option<bool>` only on `RawGraphSpec` for legacy migration.

### CB-860 — Monolithic `graph.rs` (3,396 LOC) and `archetypes.rs` (2,538 LOC) with duplicated boilerplate
- **Severity:** `P2`
- **Location:** `crates/doc/src/graph.rs:1728-1812,2679-2705,2746-2843,3254-3272`, `crates/doc/src/archetypes.rs:400-441,1723-1736,1930-2194`
- **Evidence:** `graph.rs` packs ~45 types, a 33-field `GraphSpec` + hand-mirrored `RawGraphSpec`, a manual `GraphSheet` deserializer duplicating `impl_validated_sheet_deserialize!`, and double-validation in `GraphSpec::validate()` vs `validate_geometry_and_bounds()`. `archetypes.rs` repeats identical 6-variant `DataSetColumn` match arms across 7+ methods, duplicates `GeneratedSequence` math in `x_value_at`/`raw_x_value_at`, and re-implements `truncate_utf8_to_bytes` in `format_nested_subcolumn_title`.
- **Trigger / Impact:** High merge-conflict surface and brittle multi-place updates.
- **Suggested Fix:** Split `graph.rs` and `archetypes.rs` into submodules, use `impl_validated_sheet_deserialize!` for `GraphSheet`, deduplicate `GraphSpec::validate()`, add `TableArchetype::data_set_columns[_mut]`, and reuse `raw_x_value_at` and `truncate_utf8_to_bytes`.

### CB-861 — `SurvivalTable::validate` permits `event_code == censored_code`
- **Severity:** `P3`
- **Location:** `crates/doc/src/archetypes.rs:1195-1199,1213-1220` (`SurvivalTable::cohort_observations`, `SurvivalTable::validate`)
- **Evidence:** `SurvivalTable::validate()` does not reject `self.event_code == self.censored_code`, causing `cohort_observations()` to silently classify every matching observation as `SurvivalStatus::Event`.
- **Trigger / Impact:** Silent misclassification if mutated or deserialized with colliding codes.
- **Suggested Fix:** Reject `self.event_code == self.censored_code` in `SurvivalTable::validate()`.

### CB-862 — Duplicated serde default/predicate helpers, `rect_is_finite`, and `SubcolumnMode::role_at` in `crates/doc`
- **Severity:** `P3`
- **Location:** `crates/doc/src/analysis.rs:41`, `crates/doc/src/graph.rs:403,1481,1563,1596,1660,1719,2990`, `crates/doc/src/layout.rs:13,17-20,700`, `crates/doc/src/links.rs:107`, `crates/doc/src/cell.rs:558-635`
- **Evidence:** `default_true` is duplicated 8 times, bespoke `is_default_*` helpers duplicate `analysis::is_default<T>`, `layout::is_false` carries `#[allow(clippy::trivially_copy_pass_by_ref)]` instead of `std::ops::Not::not`, `rect_is_finite` is duplicated/inlined 5 times, and `SubcolumnMode::role_at` duplicates `subcolumn_roles` in a 60-line match.
- **Trigger / Impact:** Unnecessary boilerplate and lockstep maintenance risk on `SubcolumnMode`.
- **Suggested Fix:** Centralize `pub(crate)` serde helpers, add `RectPt::is_finite(self)`, and derive `SubcolumnMode::role_at` from a single const role-slice helper.

### CB-863 — Hand-duplicated enum lists in `schema.rs` and unsorted-`Vec` binary search hazard in `ResultSheet::cell_detail`
- **Severity:** `P3`
- **Location:** `crates/doc/src/schema.rs:554,575,795,870-886,1109,1139-1161`, `crates/doc/src/result/mod.rs:582-592` (`ResultSheet::cell_detail`)
- **Evidence:** `schema.rs` hardcodes string lists for 6 enums instead of deriving from `::ALL` constants. `ResultSheet::cell_detail` performs `binary_search_by` on `pub cell_details: Vec<ResultCellDetail>` without enforcing sortedness.
- **Trigger / Impact:** Schema enum drift when variants are added, and silent `None` lookups if callers push to `pub cell_details` without calling `sort_cell_details()`.
- **Suggested Fix:** Derive schema lists from `::ALL` constants where available; either encapsulate `cell_details` mutation or fall back to linear scan when unsorted.

### CB-864 — Wave/audit-prefixed test names and 424-line monolithic round-trip test in `crates/doc/tests/doc_suite/`
- **Severity:** `P3`
- **Location:** `crates/doc/tests/doc_suite/analysis_and_format_invariants.rs:17-732`, `crates/doc/tests/doc_suite/prop_serde.rs:154-578,808-1157`
- **Evidence:** Numerous tests carry historical wave/audit/ticket prefixes (`audit_04_*`, `r1_s05_07_*`, `wave20_*`, `cb_132_*`), and `full_project_document_covers_all_eight_archetypes_...` spans 424 lines constructing every document type inline.
- **Trigger / Impact:** Harder to locate behavioral coverage and diagnose test failures.
- **Suggested Fix:** Rename legacy-prefixed tests to domain-behavioral names when touching those files and extract reusable fixture builders from the 424-line round-trip test.


### CB-865 — Unbatched per-column `plate_well_origins` sorting in normalization and baseline removal
- **Severity:** `P2` (downgraded from `P1` in Phase 0 triage)
- **Location:** `crates/transform/src/ops/normalize_baseline.rs:56,67,172` (`execute_normalize`, `execute_remove_baseline`), `crates/transform/src/randomize.rs:917,934`, `crates/transform/src/ops/mod.rs:686`
- **Evidence:** Both `execute_normalize` and `execute_remove_baseline` accumulate `all_swapped` and call `remap_swapped_error_notes_batch` once after the loop (lines 72, 174), but still call unbatched `remap_swapped_error_origins(&mut out.plate_well_origins, &swapped, c)` inside the per-column loop, allocating a `HashSet` and re-sorting the full vector per column.
- **Trigger / Impact:** `O(C * M log M)` time and repeated allocations on wide plate-derived tables during `Normalize`/`RemoveBaseline`, while keeping single-column helpers alive despite `remap_swapped_error_origins_batch` already existing.
- **Suggested Fix:** Replace lines 56, 67, and 172 with a single `remap_swapped_error_origins_batch(&mut out.plate_well_origins, &all_swapped)` call after the loop and delete both unbatched helpers.

### CB-866 — Per-row formula evaluation and repeated linear header scans in `import::apply_row_exclusion_predicate`
- **Severity:** `P1`
- **Location:** `crates/transform/src/import.rs:987-1055` (`ImportRowEnv`, `apply_row_exclusion_predicate`)
- **Evidence:** Inside the per-row loop, `apply_row_exclusion_predicate` allocates a fresh `ScalarEnv` and invokes `eval_scalar_expr` (fresh `FormulaEvalBudget`) per row, while `ImportRowEnv::resolve_column_index` performs up to three linear scans over `header_row` and `col_labels` for every variable reference on every row.
- **Trigger / Impact:** Large imported grids with row-exclusion predicates degrade to `O(rows * cols * var_refs)` with per-row allocations, bypass the aggregate `MAX_FORMULA_ROW_OPS` budget, and lack cooperative cancellation.
- **Suggested Fix:** Implement a grid-level `FormulaContext` with a pre-indexed column-title map and virtual `$row`/`$index` columns, and evaluate `expr` once via `eval_column_expr_with_budget`.

### CB-867 — `preview_datasheet_conversion` materializes and discards the entire converted `DataSheet`
- **Severity:** `P2` (downgraded from `P1` in Phase 0 triage)
- **Location:** `crates/transform/src/archetype_convert.rs:86-89` (`preview_datasheet_conversion`)
- **Evidence:** Calls `let (_, preview) = build_converted_datasheet(sheet, target)?; Ok(preview)`, allocating the full target `TableArchetype`, cloning every cell/string, remapping notes/origins, and running full validation only to drop the `DataSheet`.
- **Trigger / Impact:** UI conversion previews on large tables perform full `O(cells)` allocation and cloning just to compute counts and warnings.
- **Suggested Fix:** Separate conversion planning/accounting (`ConversionAcc`) from cell-grid materialization (or add a dry-run mode) so previews do not allocate the output table.

### CB-868 — Coordinate-remapping logic duplicated 14 times for `CellExclusionNote` vs `PlateCellOrigin` and misplaced in `randomize.rs`
- **Severity:** `P2`
- **Location:** `crates/transform/src/randomize.rs:873-949`, `crates/transform/src/ops/mod.rs:686-718`, `crates/transform/src/ops/reshape_select.rs:90-168,1600-1630,1724-1775,1840-1873`
- **Evidence:** Every coordinate remapper (row subsetting, swapped error subcolumns, transpose, `BTreeMap`, column selection/projection) is written twice—once for `CellExclusionNote` and once for `PlateCellOrigin`. Moreover, `ops/math.rs`, `ops/normalize_baseline.rs`, and `ops/reshape_select.rs` all depend on `crate::randomize::remap_*` for general sheet-metadata remapping.
- **Trigger / Impact:** Maintenance burden, drift (which directly led to `CB-865`), and inverted module boundaries.
- **Suggested Fix:** Define a crate-internal `trait HasCellCoord` in `sheet_helpers.rs` (or `coord_remap.rs`) and consolidate all 14 functions into ~5 generic helpers.

### CB-869 — Monolithic 4,671-line `formula/eval.rs` combining five distinct subsystems
- **Severity:** `P2`
- **Location:** `crates/transform/src/formula/eval.rs:1-4671`
- **Evidence:** Packs `FormulaEvalBudget`, `FormulaContext` + 6 adapters, AST evaluation, window/partition/framing, SWAG streaming aggregators, and scalar built-in functions into one 4,671-line file with 34 `#[allow(...)]` attributes, two `too_many_arguments` functions (`:1655`, `:2977`), and 150+ LOC functions.
- **Trigger / Impact:** High cognitive load and unintended coupling across formula subsystems.
- **Suggested Fix:** Split into `formula/{context.rs, window.rs, agg.rs, builtins.rs}` and a slim `formula/eval.rs`.

### CB-870 — Multi-domain 2,500–2,800 LOC files in `crates/transform` (`curve.rs`, `plate_and_tidy.rs`, `ops/reshape_select.rs`)
- **Severity:** `P2`
- **Location:** `crates/transform/src/curve.rs:1-2814`, `crates/transform/src/plate_and_tidy.rs:1-2524`, `crates/transform/src/ops/reshape_select.rs:1-2594`
- **Evidence:** Each file bundles 2–3 distinct domains (AUC + smoothing + calculus; microplate mapping + tidy pivoting; transpose + prune + select) with 110–166 LOC individual functions.
- **Trigger / Impact:** Slow navigation, blurred domain boundaries, and merge-conflict hotspots.
- **Suggested Fix:** Split into `curve/{mod,auc,smooth,calculus}.rs`, `plate.rs` + `tidy.rs`, and `ops/{transpose,prune,select}.rs`, preserving `lib.rs` re-exports.

### CB-871 — Ten `#[allow(clippy::too_many_arguments)]` functions, 4× duplicated asymmetric-CI loop, and double cell cloning in `ops/math.rs`
- **Severity:** `P2`
- **Location:** `crates/transform/src/ops/math.rs:618,672-696,794,826-920,953-970,992,1072,1101,1162,1188,1286,1415`
- **Evidence:** Ten functions thread 7–11 loose parameters under `#[allow(clippy::too_many_arguments)]`; the 25-line `AsymmetricEndpoints` + `transform_dataset_vec` loop is copy-pasted 4× across `Xy`/`Column`/`Grouped` and `apply_pharmacology_preset`; the `MultipleVariables` arm clones every cell into `[cell.clone()]` and clones it back instead of `std::slice::from_mut(cell)`.
- **Trigger / Impact:** Brittle 10–11 parameter signatures, ~100 lines of duplicated control flow, and avoidable double-cloning on MV cells.
- **Suggested Fix:** Introduce `MathTransformState<'a>`, extract `transform_datasets_with_ci`, and use `std::slice::from_mut(cell)` for MV cells.

### CB-872 — Duplicated ~200-line pivot builders in `crates/transform/src/mv_pivot.rs`
- **Severity:** `P2`
- **Location:** `crates/transform/src/mv_pivot.rs:763-1003,1093-1319,1445-1797,1912-2032` (`prepare_xy_pivot`, `prepare_column_pivot`, `prepare_grouped_*_pivot`, `prepare_contingency_pivot`)
- **Evidence:** Five 120–240 LOC pivot builders repeat manual `mv.variables.get(idx)` checks (~15×) and dropped-cell/response-parsing accounting; `prepare_xy_pivot` and `prepare_grouped_replicate_pivot` duplicate replicate extraction, `slot_buckets` slotting, and collision/unbalanced warning logic nearly line-for-line.
- **Trigger / Impact:** Replicate-slotting or accounting changes must be synchronized across multiple large functions.
- **Suggested Fix:** Extract `mv_var(mv, idx, label)`, a `PivotAccounting` helper, and a shared replicate-extraction/slotting helper.

### CB-873 — Duplicated 3-color iterative DFS cycle finder (`import.rs` vs `formula/dag.rs`) and repeated column-window slicing
- **Severity:** `P2`
- **Location:** `crates/transform/src/import.rs:134-193,647-657,683-709`, `crates/transform/src/formula/dag.rs:455-504`
- **Evidence:** Both `import.rs` and `formula/dag.rs` implement the exact same iterative 3-color DFS cycle extractor over `adj: &[Vec<usize>]`. In `import.rs:683-709`, `apply_stage2_filter` repeats the same `c0..=end` slice-and-clear loop three times right below generic `slice_rows_window` (`:647`).
- **Trigger / Impact:** Duplicated graph algorithm and avoidable boilerplate inside a 132-line `too_many_arguments` function.
- **Suggested Fix:** Share `find_directed_cycle` in `sheet_helpers.rs` (or `graph_util.rs`) and reuse `slice_rows_window` (as `slice_window_in_place`) for the `col_window` loops.

### CB-874 — Duplicated `build_analyzable_sheet` builders and scattered crate-internal utilities in `crates/transform`
- **Severity:** `P2`
- **Location:** `crates/transform/src/ops/fraction_of_total.rs:398-455`, `crates/transform/src/ops/row_stats.rs:700-775`, `crates/transform/src/curve.rs:847,1358`, `crates/transform/src/spline.rs:34,795`, `crates/transform/src/formula/eval.rs:953`, `crates/transform/src/ops/mod.rs:388`, `crates/transform/src/archetype_convert.rs:2133`, `crates/transform/src/randomize.rs:469`
- **Evidence:** `fraction_of_total.rs` and `row_stats.rs` duplicate `build_analyzable_sheet` (cloning `Xy`/`Grouped`/`Column` shell metadata); `check_cancelled` is duplicated 4×; `set_mv_cell` is duplicated 2× outside `sheet_helpers.rs`; two 1-line forwarding wrappers (`resolve_active_columns`, `resolve_auc_columns`) wrap `ops::resolve_selected_columns`.
- **Trigger / Impact:** Metadata fields added to table archetypes can be missed in one copy, and small utilities are fragmented.
- **Suggested Fix:** Move `check_cancelled`, `set_mv_cell`, and a shared `clone_analyzable_shell` helper into `sheet_helpers.rs` and inline the 1-line wrappers.

### CB-875 — 10-argument positional `simulate_xy_sheet*` APIs with adjacent same-typed parameters
- **Severity:** `P3`
- **Location:** `crates/transform/src/simulate.rs:252-264,358-370` (`simulate_xy_sheet_with_report`, `simulate_xy_sheet`)
- **Evidence:** Both public functions carry `#[allow(clippy::too_many_arguments)]` and take 10 positional arguments including adjacent `(row_count: usize, replicates: usize, x_min: f64, x_max: f64)`, unlike sibling `simulate_contingency_2x2` / `simulate_column_sheet` which take typed spec structs.
- **Trigger / Impact:** Easy to transpose adjacent `usize`/`f64` arguments at call sites; inconsistent public API style.
- **Suggested Fix:** Introduce an `XySimulationSpec` struct matching the sibling simulation functions.

### CB-876 — Misleading collision note in `pivot_tidy_to_column` and `2^64` cast saturation in `formula/eval.rs`
- **Severity:** `P3`
- **Location:** `crates/transform/src/plate_and_tidy.rs:1939,1952-1960` (`pivot_tidy_to_column`, `append_tidy_collision_note`), `crates/transform/src/formula/eval.rs:117-121,3257-3264` (`seed_from_f64`, `eval_nonneg_int_arg`)
- **Evidence:** `pivot_tidy_to_column` shifts colliding entries into overflow rows, but `append_tidy_collision_note` reports they were `"shifted to adjacent subcolumns"`. In `formula/eval.rs`, `v > (usize::MAX as f64)` / `<= (u64::MAX as f64)` compare against `2^64` (due to `f64` rounding), allowing `v == 2^64` to silently saturate to `MAX` instead of returning `InvalidSpec`.
- **Trigger / Impact:** Inaccurate QC note on tidy Column pivots; silent saturation at `2^64` in formula integer arguments.
- **Suggested Fix:** Parameterize `append_tidy_collision_note` with the shift target (`"overflow rows"` vs `"adjacent subcolumns"`), and use strict `< (usize::MAX as f64)` / `< (u64::MAX as f64)` bounds.

### CB-877 — Off-by-one `u64::MAX as f64` overflow check in CMH count parser
- **Severity:** `P1`
- **Location:** `crates/stats/src/categorical/cmh.rs:352-358` (`parse_nonneg_int_count`) vs `crates/stats/src/categorical/sheet.rs:676-683` (`validate_integer_count`)
- **Evidence:** `parse_nonneg_int_count` checks `v > (u64::MAX as f64)` where `u64::MAX as f64 == 2^64`, unlike `categorical/sheet.rs:677-678` which rejects `v >= TWO_POW_64`.
- **Trigger / Impact:** `v = 2^64` passes the check and `v.round() as u64` silently saturates to `u64::MAX` (`2^64 - 1`), corrupting the count instead of returning `StatsError::InvalidParameter`.
- **Suggested Fix:** Consolidate `parse_nonneg_int_count` and `validate_integer_count` into one `pub(super)` helper using `v >= TWO_POW_64`.

### CB-878 — Seven divergent `MultipleVariables` categorical cell tokenizers across `crates/doc` and `crates/stats`
- **Severity:** `P1`
- **Location:** `crates/doc/src/archetypes.rs:1593-1603`, `crates/stats/src/common.rs:911-927`, `crates/stats/src/categorical/cmh.rs:334-350`, `crates/stats/src/two_group/sheet.rs:1579-1594`, `crates/stats/src/manova.rs:516-537`, `crates/stats/src/competing_risks.rs:677-703`, `crates/stats/src/survival.rs:3636-3649,3673-3676`
- **Evidence:** Seven separate implementations tokenize `Cell` into categorical level strings with conflicting rules: `doc/archetypes.rs` and `two_group/sheet.rs` use raw `format!("{v}")` (producing `"-0"`, contradicting `two_group/sheet.rs`'s doc comment); `common.rs` rounds `(vn - rounded).abs() <= 1e-12`; `cmh.rs` checks `vn.fract().abs() < 1e-12` (missing `0.9999999999999`); `survival.rs` omits `-0.0` and near-integer normalization. Separately, `manova::column_is_numeric` accepts `VariableRole::Categorical` columns while `competing_risks::mv_column_is_numeric_candidate` excludes them.
- **Trigger / Impact:** In `cmh.rs:485`, `col.ordered_levels()` produces `"-0"` or `"1.0000000000001"` while `mv_token` produces `"0"` or `"1"`, breaking `LevelOrderSpec` matching; the same MV table produces inconsistent group labels across analyses.
- **Suggested Fix:** Expose a single canonical `Cell::categorical_token()` in `curvebook-doc` (normalizing `-0.0` consistently) and consolidate MV column/cell helpers into `crates/stats/src/common.rs`.

### CB-879 — ANCOVA XY extraction silently drops out-of-range and duplicates repeated `selected_data_sets`
- **Severity:** `P1`
- **Location:** `crates/stats/src/anova/ancova.rs:818` (`extract_ancova_observations`), `crates/stats/src/pvalue_stack.rs:461-471` (`resolve_target_columns`), `crates/stats/src/common.rs:148-170,896-907`
- **Evidence:** `ancova.rs:818` still calls `resolve_selected_indices` (which silently ignores out-of-range indices and retains duplicates) instead of `try_resolve_selected_indices`. `pvalue_stack.rs:461-471` hand-rolls a `HashSet` loop that silently deduplicates instead of rejecting duplicates. `common.rs` has both `O(n^2)` `try_resolve_selected_indices` and `HashSet`-based `validate_selected_data_sets`.
- **Trigger / Impact:** `selected_data_sets: vec![0, 0]` silently duplicates dataset 0 as two ANCOVA groups, and `999` is silently ignored instead of returning `StatsError::MissingColumn`.
- **Suggested Fix:** Switch `ancova.rs:818` and `pvalue_stack.rs:461` to `try_resolve_selected_indices`, unify it with `validate_selected_data_sets` using a `HashSet`, and remove `resolve_selected_indices`.

### CB-880 — Unscaled variance squaring in Welch/Brown–Forsythe ANOVA and post-hoc helpers breaks scale invariance
- **Severity:** `P1`
- **Location:** `crates/stats/src/anova/one_way.rs:278-311` (`unequal_variance_one_way_anova`), `crates/stats/src/anova/posthoc.rs:117-143` (`satterthwaite_two_term_df`, `welch_stats_from_weighted_terms`, `welch_two_slice_stats`), `crates/stats/src/anova/sheet/one_way.rs:1823-1830,1901-1908` (`append_welch_dunnett_vs_control`, `append_welch_linear_trend`)
- **Evidence:** Unlike `two_group/parametric.rs:188` and `multiplicity.rs:1413` (which scale by `s_max`/`r_max` before squaring), these five ANOVA sites square raw SDs/variances directly (`g.sd * g.sd`, `(v * v) / df`). At `sd ~ 1e160`, `v0 / sum_v` becomes `NaN` and `.clamp_or_lo(0.0, 0.999_999)` silently clamps Welch Dunnett loadings to `0.0`.
- **Trigger / Impact:** Welch/Brown–Forsythe ANOVA, Welch Dunnett loadings, and factorial post-hoc Satterthwaite `df` fail with `DomainError(NaN)` or emit wrong `df = 1.0` / loading `0.0` at large (`~1e80..1e160`) or tiny (`~1e-160`) scales.
- **Suggested Fix:** Extract a single scale-safe `welch_satterthwaite_terms` / `welch_pair_se_df` in `common.rs` and route all ANOVA, post-hoc, multiplicity, and two-group callers through it.

### CB-881 — Zero-SE ROC comparison reports `z = 0.0, p = 1.0` when `auc_a != auc_b`
- **Severity:** `P1`
- **Location:** `crates/stats/src/roc.rs:540` (`compare_roc_delong_paired`), `crates/stats/src/roc.rs:551` (`compare_roc_unpaired`)
- **Evidence:** Both functions compute `let z = if se_diff > 0.0 { auc_diff / se_diff } else { 0.0 }; let p = norm_two_sided_p(z);`.
- **Trigger / Impact:** Comparing two perfectly separated classifiers with opposite AUCs (`AUC_A = 1.0` vs `AUC_B = 0.0`) yields `se_diff = 0.0, auc_diff = 1.0` and falsely returns `z = 0.0, p = 1.0` ("no difference").
- **Suggested Fix:** When `se_diff == 0.0`, return `(0.0, 1.0)` only if `auc_diff == 0.0`; otherwise return `(auc_diff.signum() * f64::INFINITY, 0.0)` (or documented indeterminate handling) with a regression test.

### CB-882 — ~85% duplication between `multiple_linear_regression` and `multiple_linear_regression_weighted` with wrong dimension-mismatch diagnostic
- **Severity:** `P2` (downgraded from `P1` in Phase 0 triage)
- **Location:** `crates/stats/src/regression.rs:369-511` (`multiple_linear_regression`) vs `crates/stats/src/glm_ext.rs:665-888` (`multiple_linear_regression_weighted`)
- **Evidence:** Both functions duplicate validation, QR/OLS solve, `R^2`/adj-`R^2`, omnibus F-test, Dot2 residuals, Durbin-Watson, aliasing, VIFs, AIC/AICc/BIC, and result assembly. Moreover, `regression.rs:379-380` checks `y.len() != n || term_names.len() != p` and returns `StatsError::Math(MathError::DimensionMismatch { expected: n, actual: y.len() })` even when `term_names.len() != p` failed.
- **Trigger / Impact:** Dual maintenance of OLS/WLS core and misleading error diagnostics when `term_names.len() != p`.
- **Suggested Fix:** Extract a shared OLS/WLS core parameterized by `weights: Option<&[f64]>` and unify `StatsError::DimensionMismatch` checks.

### CB-883 — Duplicated GLM IRLS, offset-nuisance Newton, and profile-CI bound solvers across `regression.rs`, `glm_ext.rs`, and `simple_logistic.rs`
- **Severity:** `P2` (downgraded from `P1` in Phase 0 triage)
- **Location:** `crates/stats/src/regression.rs:1110-1181,1629-1701`, `crates/stats/src/glm_ext.rs:1165-1216,1342-1421,1555-1653`, `crates/stats/src/simple_logistic.rs:629-707`
- **Evidence:** `run_negbin_irls_loop` clones `run_poisson_irls_loop` (even returning `PoissonIrlsSolution`) while hand-rolling `grad`/`info` accumulation instead of `accumulate_glm_grad_and_info`. `solve_negbin_offset_nuisance` is a ~100-line clone of `solve_glm_offset_nuisance`. `simple_logistic.rs::solve_profile_bound` duplicates `glm_ext::solve_profile_ci_bound` (which `cox_ext.rs:429` already reuses).
- **Trigger / Impact:** Maintenance burden and subtle convergence tolerance drift (`1e-7` vs `1e-8`, secant/bisection vs `brent_root`).
- **Suggested Fix:** Parameterize `accumulate_glm_grad_and_info` and `solve_glm_offset_nuisance` with a `(y_r, mu_r) -> (score, weight)` closure, unify count-GLM IRLS, and reuse `solve_profile_ci_bound` in `simple_logistic.rs`.

### CB-884 — Duplicate Brown–Forsythe homogeneity-of-variance implementation in `anova/effect_sizes.rs`
- **Severity:** `P2`
- **Location:** `crates/stats/src/anova/effect_sizes.rs:176-237` (`variance_homogeneity_tests`) vs `crates/stats/src/two_group/variance.rs:172-230` (`levene_variance_core`)
- **Evidence:** `anova/effect_sizes.rs` computes median-centered absolute deviations and calls full `ordinary_one_way_anova_slices` (computing effect sizes and Steiger noncentral-*F* CIs only to discard them) with different roundoff clamping than `levene_variance_core`.
- **Trigger / Impact:** Wasted noncentral-*F* root-finding on every one-way ANOVA and subtle disagreement with standalone Brown–Forsythe on near-constant groups.
- **Suggested Fix:** Delegate `anova/effect_sizes.rs`'s Brown–Forsythe branch to `two_group::levene_variance_core(groups, true)`.

### CB-885 — Verbatim ~85-line REML cluster preparation duplicated between `reml.rs` and `reml_unstructured.rs`
- **Severity:** `P2`
- **Location:** `crates/stats/src/anova/reml.rs:1773-1857` (`ar1_prepare_clusters`) vs `crates/stats/src/anova/reml_unstructured.rs:389-474` (`unstructured_prepare_clusters`)
- **Evidence:** Both functions repeat 85 lines of dimension/finiteness validation, active timepoint discovery, `unstructured_reduce_design`, `y_scale` standardization, `BTreeMap` clustering, timepoint sorting, duplicate rejection, and `DenseMatrix` construction, differing by only 5 lines.
- **Trigger / Impact:** Longitudinal REML preprocessing fixes must be applied twice and can drift.
- **Suggested Fix:** Extract a shared `prepare_longitudinal_reml_clusters(..., compact_timepoints: bool)` helper.

### CB-886 — Duplicate Johnson–Mizoguchi monotone-matrix `k`-th selection and `weighted_median` in `crates/stats`
- **Severity:** `P2`
- **Location:** `crates/stats/src/common.rs:495-607` (`weighted_median_pivot`, `select_kth_monotone_matrix`) vs `crates/stats/src/column/robust_spread.rs:271-455` (`weighted_median`, `qn_scale_from_sorted`)
- **Evidence:** ~160 lines of weighted-median and monotone-matrix row-partitioning selection are duplicated between `common.rs` and `column/robust_spread.rs`.
- **Trigger / Impact:** Subtle algorithmic code maintained in two places.
- **Suggested Fix:** Widen weight accumulation in `common::weighted_median_pivot` to `u128` and reuse `select_kth_monotone_matrix` in `qn_scale_from_sorted`.

### CB-887 — Verbatim copy-paste of scaled Welch SE/df helper and `sample_variance().sqrt()` inconsistency
- **Severity:** `P2`
- **Location:** `crates/stats/src/two_group/parametric.rs:188-208,521-524` (`welch_se_and_df_from_sds`, `welch_t_test_with_alternative`) vs `crates/stats/src/multiplicity.rs:1413-1438` (`welch_pair_se_df`)
- **Evidence:** Both functions implement the exact same rescaled Welch–Satterthwaite formula; `welch_t_test_with_alternative` also calls `ma.sample_variance()?.sqrt()` instead of `ma.sample_sd()?`, risking overflow before scaling.
- **Trigger / Impact:** Duplication and partial loss of overflow safety in `welch_t_test_with_alternative`.
- **Suggested Fix:** Consolidate in `common.rs` (alongside `CB-880`) and use `ma.sample_sd()?` in `welch_t_test_with_alternative`.

### CB-888 — Split `DimensionMismatch` error taxonomy across `crates/stats` (23 sites wrapping `MathError::DimensionMismatch`)
- **Severity:** `P2`
- **Location:** `crates/stats/src/anova/reml.rs:891,894,1471,1500,1784,1787,1790`, `crates/stats/src/anova/rm_two_way.rs:193,198,453,896,900,904`, `crates/stats/src/anova/reml_unstructured.rs:399,402,405`, `crates/stats/src/anova/one_way.rs:426,582`, `crates/stats/src/anova/nonparametric.rs:956`, `crates/stats/src/categorical/contingency.rs:68,828`
- **Evidence:** `StatsError` has a first-class `StatsError::DimensionMismatch` variant, yet 23 input-validation sites wrap `StatsError::Math(MathError::DimensionMismatch)`—even within the same file (`reml.rs:1749` vs `reml.rs:1784`).
- **Trigger / Impact:** Callers matching `StatsError::DimensionMismatch` miss half of the crate's dimension-mismatch errors.
- **Suggested Fix:** Return `StatsError::DimensionMismatch` directly at all input-validation sites, reserving `StatsError::Math` for propagated `curvebook_math` errors.

### CB-889 — `extract_paired_values_with_report` returns `EmptyInput` on incompatible tables; `sanitize_result_sheet_floats` maps `NaN` CI bounds to `Open`
- **Severity:** `P2`
- **Location:** `crates/stats/src/common.rs:266-292` (`extract_paired_values_with_report`), `crates/stats/src/common.rs:447-458` (`sanitize_result_sheet_floats`)
- **Evidence:** `extract_paired_values_with_report` silently maps unsupported archetypes to `None` inside its cell closure, returning `StatsError::EmptyInput` instead of `StatsError::IncompatibleTable`. `sanitize_result_sheet_floats` maps any non-finite `CiBound::Finite(v)` (including `NaN`) to `CiBound::Open`, contradicting `finite_ci_cell` (`common.rs:965-973`).
- **Trigger / Impact:** Misleading error on wrong table types; stray `NaN` CI bounds render as `±∞` instead of empty.
- **Suggested Fix:** Guard `Column | MultipleVariables` at entry of `extract_paired_values_with_report`; in `sanitize_result_sheet_floats`, map `v.is_nan()` to `ResultCell::Empty` and only `v.is_infinite()` to `CiBound::Open`.

### CB-890 — Monolithic `crates/stats` files (2,300–4,776 LOC) and 51 `#[allow(clippy::too_many_arguments)]` suppressions
- **Severity:** `P2`
- **Location:** `crates/stats/src/survival.rs` (4,776L, 8 allows), `crates/stats/src/regression.rs` (4,764L, 6 allows), `crates/stats/src/power.rs` (3,519L), `crates/stats/src/two_group/sheet.rs` (3,391L, 5 allows), `crates/stats/src/anova/posthoc.rs` (3,114L, 5 allows), `crates/stats/src/anova/sheet/one_way.rs` (2,569L, 6 allows), `crates/stats/src/anova/reml.rs` (2,298L, 5 allows), `crates/stats/src/glm_ext.rs` (5 allows), `crates/stats/src/anova/sheet/factorial/reml.rs` (3 allows), `crates/stats/src/multivariate/sheet/clustering.rs` (2 allows)
- **Evidence:** Seven files exceed 2,200 LOC (~24,400 lines combined), mixing unrelated engines (e.g., Passing-Bablok inside `regression.rs`, shared REML emitters inside `anova/sheet/one_way.rs`, three REML engines in `anova/reml.rs`) with `ResultSheet` builders, and 51 functions suppress `clippy::too_many_arguments` by passing 8–12 unpacked positional spec fields.
- **Trigger / Impact:** High merge-conflict surface, slow navigation, and error-prone positional `Option<usize>`/`Option<f64>` signatures.
- **Suggested Fix:** Split these monolithic files into domain submodules (mirroring `multivariate/`) and group unpacked spec fields into internal context structs to remove the `too_many_arguments` suppressions.

### CB-891 — Duplicated bracketing/Brent root-finding boilerplate in `power.rs` and silent `NaN` spin
- **Severity:** `P2`
- **Location:** `crates/stats/src/power.rs:2078-2245,2301-2322` (`solve_chi2_lambda`, `solve_t_delta`, `solve_welch_mean_diff`, `solve_anova_f`, `solve_correlation_r`, `solve_two_proportions_h`)
- **Evidence:** `solve_t_delta` / `solve_welch_mean_diff` duplicate a 50-line signed doubling + `brent_root` solver, and `solve_correlation_r` / `solve_two_proportions_h` duplicate a 22-line bounded solver. In `solve_chi2_lambda:2083` and `solve_anova_f:2214`, `eval(hi) >= 0.0` treats `NaN` as `false` and spins through all 48 doublings up to `~1e19`.
- **Trigger / Impact:** Duplicated solver edge cases and wasted iterations on non-finite evaluations.
- **Suggested Fix:** Extract `bracket_and_solve_signed_effect` and `solve_bounded_signed_effect` helpers and fail fast on `!f_hi.is_finite()`.

### CB-892 — Triple duplication of Lloyd's k-means loop across `clustering.rs` and `kmeans_consensus.rs`
- **Severity:** `P2`
- **Location:** `crates/stats/src/multivariate/clustering.rs:304-328,473-497` (`kmeans_pp`, `kmeans_pp_lloyd_unchecked`), `crates/stats/src/multivariate/kmeans_consensus.rs:361-394` (`run_lloyd`)
- **Evidence:** Three implementations of Lloyd's assignment, empty-cluster repair, and centroid update loop; `kmeans_consensus.rs:387` also allocates a fresh `Vec<Vec<f64>>` per iteration instead of reusing `CentroidUpdateScratch`.
- **Trigger / Impact:** Convergence/tie-breaking fixes must be synchronized in three places, plus avoidable heap churn in multi-start consensus k-means.
- **Suggested Fix:** Consolidate on a single `run_lloyd_with_distance` using `CentroidUpdateScratch`.

### CB-893 — Opaque `Result<..., String>` in public bootstrap summaries and asymmetric paired/unpaired validation
- **Severity:** `P2`
- **Location:** `crates/stats/src/bootstrap.rs:1273,1407,1422,1444,1471` (`dist_result`, `bootstrap_two_group_*`)
- **Evidence:** `TwoGroupBootstrapDistributions` and `TwoGroupBootstrapSummary` stringify `StatsError` into `Result<..., String>`. Moreover, `bootstrap_two_group_paired*` validates finiteness up front and returns `Err(StatsError)`, whereas `bootstrap_two_group_unpaired*` skips upfront validation and returns `Ok(struct)` with all four fields as `Err(String)`.
- **Trigger / Impact:** Callers cannot match error variants programmatically, and paired vs unpaired entry points behave inconsistently on invalid inputs.
- **Suggested Fix:** Store typed `StatsError` in per-effect results and validate `group_a`/`group_b` up front in `bootstrap_two_group_unpaired*`.

### CB-894 — Duplicate raw-`P` multiplicity validation in `two_group/multiple_row.rs`
- **Severity:** `P3`
- **Location:** `crates/stats/src/two_group/multiple_row.rs:45-71` (`validate_raw_p_multiplicity_procedure`) vs `crates/stats/src/multiplicity.rs:705-721` (`try_adjust_p_values`)
- **Evidence:** `validate_raw_p_multiplicity_procedure` copies the exact 10-variant rejection match and 180-char error message from `try_adjust_p_values` (unlike `lognormal.rs:383`, which calls `try_adjust_p_values(&[], procedure, threshold)?`).
- **Trigger / Impact:** Lockstep risk when adding a `MultiplicityProcedure` variant.
- **Suggested Fix:** Export `validate_raw_p_procedure` from `multiplicity.rs` (or call `try_adjust_p_values(&[], ...)`) and delete the duplicate.

### CB-895 — Redundant `ln` validation and moment recomputation in ratio-paired multiple-row loops
- **Severity:** `P3`
- **Location:** `crates/stats/src/lognormal.rs:403-407` (`multiple_row_lognormal_t_tests`), `crates/stats/src/two_group/sheet.rs:2059-2063` (`run_single_row_comparison`)
- **Evidence:** Both call `ratio_paired_t_test` (which validates and computes `ln(a_i)`/`ln(b_i)`) and immediately re-run `validate_and_ln_transform` + `SummaryMoments::from_slice` on both slices per row solely to obtain geometric means.
- **Trigger / Impact:** Unnecessary double `O(n)` allocation and `ln()` passes per row in large volcano-plot tables.
- **Suggested Fix:** Return per-arm log/geometric means from `ratio_paired_t_test` or compute them in one pass.

### CB-896 — Dead public export `ci_cell_from_option` with misleading doc comment
- **Severity:** `P3`
- **Location:** `crates/stats/src/multivariate/sheet/mod.rs:680-687` (`ci_cell_from_option`), `crates/stats/src/multivariate/mod.rs:61`
- **Evidence:** Documented as `"Expose Pearson r helper directly for pairwise convenience"` while formatting a CI `Option<(f64, f64)>`, and has zero call sites across the entire workspace.
- **Trigger / Impact:** Dead public API surface with misleading documentation.
- **Suggested Fix:** Remove `ci_cell_from_option` and its re-export.

### CB-897 — Redundant ROC/Hosmer-Lemeshow recomputation in logistic GLM sheet and test-only `execute_passing_bablok` wrapper
- **Severity:** `P3`
- **Location:** `crates/stats/src/regression.rs:923,927,3419,4027,4106` (`multiple_logistic_regression_with_options`, `execute_passing_bablok`, `populate_logistic_glm_sheet`)
- **Evidence:** `multiple_logistic_regression_with_options` computes `hosmer_lemeshow_test` and `roc_curve_analysis`, discards the bins/`RocResult`, and `populate_logistic_glm_sheet` immediately recomputes both from scratch. `execute_passing_bablok` is a 4-line public wrapper called only once in tests.
- **Trigger / Impact:** Duplicate `O(n log n)` work per logistic GLM sheet and minor public API inconsistency.
- **Suggested Fix:** Retain `roc` and `hl_bins` on `LogisticFitBundle` for sheet population; migrate the single test to `run_passing_bablok_analysis` and remove `execute_passing_bablok`.

### CB-898 — Raw 4-tuple `&[(f64, bool, Vec<f64>, usize)]` repeated across 10 Cox functions instead of a named struct
- **Severity:** `P3`
- **Location:** `crates/stats/src/survival.rs:1071,1400,1432,1447,1460,1856,1936,1964,2186,2266`, `crates/stats/src/cox_ext.rs:289` (`OrderedCoxSubject`, `solve_cox_nuisance_ll`)
- **Evidence:** `OrderedCoxSubject` is a raw tuple alias `(f64, bool, Vec<f64>, usize)` and 10 functions spell out the tuple type explicitly and index `.0`, `.1`, `.2`, `.3`.
- **Trigger / Impact:** Lower readability and tuple-index confusion risk in partial-likelihood and Schoenfeld-residual code.
- **Suggested Fix:** Convert `OrderedCoxSubject` to a named `pub(crate) struct` and update all 10 signatures.


### CB-899 — Unchecked slice indexing in public `ParametricModel::eval`/`grad` across 33 built-in models
- **Severity:** `P0`
- **Location:** `crates/fit/src/library/nist.rs:154,294` (`NistModel::eval`, `NistModel::grad`), `crates/fit/src/library/curves.rs:1046` (`WeibullPeak::eval`), `crates/fit/src/library/pharma.rs:1613,1922,2062,2105,2432` (`OneSiteBinding`, `DissociationOnePhase`, `AssociationTwoConc`, `AssocThenDissoc`, `MorrisonKi`)
- **Evidence:** `NistModel::eval` and `NistModel::grad` index `b[0..=8]` and `out[0..=8]` without checking `b.len() >= self.param_count()` or `out.len() >= self.param_count()`; the 6 models in `curves.rs`/`pharma.rs` likewise index `params[0..=4]` directly. All are masked by `#![allow(clippy::indexing_slicing)]` in `crates/fit/src/lib.rs:2`.
- **Trigger / Impact:** Calling `eval`/`grad` on any of these 33 public built-in models with a short `params` or `out` slice triggers an out-of-bounds panic, violating the zero-panic `MUST` invariant.
- **Suggested Fix:** Guard `b.len() < self.param_count()` and `out.len() < self.param_count()` at entry to `NistModel::eval`/`grad`, migrate the 6 models to `checked_eval_1d::<N>` / `checked_grad_1d::<N>`, and add a test invoking `eval`/`grad` with empty/truncated slices across all `list_builtin_equations()`.

### CB-900 — Poisson Hougaard skewness drops `rep_n` replicate weights on grouped / row-mean Poisson fits
- **Severity:** `P1`
- **Location:** `crates/fit/src/solver/fit.rs:629-630` (`compute_fit_hougaard`), `crates/fit/src/solver/irls.rs:46-51` (`assign_poisson_irls_weights`), `crates/fit/src/diagnostics.rs:598-603`
- **Evidence:** Poisson IRLS weights observations by `sqrt(rep_n.max(1) / mu)` so `lm_out.j_mat` includes `sqrt(rep_n)`, but `compute_fit_hougaard` constructs `sqrt_w` as `1.0 / yh.sqrt()`, omitting `rec.rep_n`.
- **Trigger / Impact:** On Poisson fits with `rep_n > 1` (`RowMeansOnly` or pre-summarized tables), Hougaard skewness is biased by `1 / sqrt(rep_n)`.
- **Suggested Fix:** Zip `obs` with `lm_out.y_hat` and compute `((rec.rep_n.max(1) as f64) / yh).sqrt()`.

### CB-901 — Contrast Poisson profile step-halving violates `theta[slot_b] = theta[slot_a] + delta` during deviance evaluation
- **Severity:** `P1`
- **Location:** `crates/fit/src/solver/contrasts.rs:1399-1422` (`solve_contrast_profile_subproblem_poisson`), `crates/fit/src/solver/irls.rs:82` (`poisson_deviance_step_halving`)
- **Evidence:** `solve_contrast_profile_subproblem_poisson` delegates step-halving against `full_bounds` (projecting `slot_a` and `slot_b` independently) and only overwrites `hit.theta[slot_b] = hit.theta[slot_a] + delta` afterward without re-evaluating `y_hat`/`deviance` or checking `full_bounds[slot_b]`.
- **Trigger / Impact:** If box bounds clip `slot_a` or `slot_b` during step-halving, the accepted deviance corresponds to an infeasible parameter vector, corrupting contrast profile CIs.
- **Suggested Fix:** Run step-halving in the reduced contrast parameterization (`sub_bounds`) and enforce `blended[slot_b] = blended[slot_a] + delta` before evaluating residuals and deviance.

### CB-902 — Three-way duplicated trust-region LM loop and two-way duplicated reduced Poisson IRLS loop with convergence bug drift
- **Severity:** `P1`
- **Location:** `crates/fit/src/solver/lm.rs:544-763`, `crates/fit/src/solver/profile.rs:26-159,281-369`, `crates/fit/src/solver/contrasts.rs:1138-1281,1329-1437`
- **Evidence:** `run_reduced_lm_with_domain` and `run_contrast_reduced_lm` duplicate the Moré trust-region LM loop from `lm.rs` and missed its domain-wall stationarity guard (`lm.rs:725-735`), unconditionally returning `converged: true` when trust-region collapse occurs at a domain wall. The 65-line reduced Poisson IRLS loop is also copied verbatim between `profile.rs` and `contrasts.rs`.
- **Trigger / Impact:** 500+ duplicated solver lines and silent false-convergence on profile/contrast CI subproblems near implicit domain walls.
- **Suggested Fix:** Extract a shared `run_reduced_trust_region_lm` driver (with scatter/eval/Jacobian callbacks) and a shared `run_reduced_poisson_irls` helper.

### CB-903 — Monolithic 4,965-line `crates/fit/src/result.rs` with drifted duplicate GOF tab builders
- **Severity:** `P2`
- **Location:** `crates/fit/src/result.rs:1-4965,1396-1831` (`append_independent_nonlinear_gof_tab`, `append_nonlinear_gof_tab`)
- **Evidence:** Combines linear/Deming execution, nonlinear orchestration, log-X heuristics, checklist formatting, 10+ `ResultSheet` tab builders, and numerical AUC integration in one 244 KB file. Its two GOF tab builders duplicate ~20 row definitions and already drifted on `"Poisson Deviance (grouped means)"` and pre-summarized Poisson footnotes (`:1495-1509` vs `:1725`).
- **Trigger / Impact:** High cognitive load and inconsistent GOF output between single/shared and independent multi-dataset fits.
- **Suggested Fix:** Split into `result/{mod,linear,nonlinear,tabs,checklist,scale_checks,auc}.rs` and unify GOF row emission via a shared row descriptor.

### CB-904 — Parallel log-X/conc equation ID tables in `result.rs` allocating `Box<dyn ParametricModel>` per lookup
- **Severity:** `P2`
- **Location:** `crates/fit/src/result.rs:1983-2064` (`non_log_counterpart_equation_id`, `log_x_counterpart_equation_id`, `is_log_x_equation_id`)
- **Evidence:** Two mirrored 19-arm string matches and an 11-arm `matches!` live in `result.rs` disconnected from `PHARMA_SPECS`, and call `get_builtin_model(id)` (heap-allocating a `Box<dyn ParametricModel>`) solely to read `.id()` instead of calling `library::canonical_builtin_equation_id`.
- **Trigger / Impact:** Fragile multi-place updates on equation renames and unnecessary heap allocations on lookup paths.
- **Suggested Fix:** Replace with a single `const LOG_CONC_EQUATION_PAIRS` table (or fields on `BuiltinEquationSpec`) using `canonical_builtin_equation_id`.

### CB-905 — Monolithic 5,140-line `library/pharma.rs` with 9 duplicated log-X vs linear-concentration model pairs
- **Severity:** `P2`
- **Location:** `crates/fit/src/library/pharma.rs:786,946,1027,1105,1153,1206,1257,1323,1417,3338-4553`
- **Evidence:** Nine pharmacological model pairs duplicate full `ParametricModel` impls (~1,500 LOC) for log-X vs linear-concentration variants, even though three sibling models in the same file (`GaddumSchildUnity`, `Ec50ShiftRatio`, `OperationalDepletion`) cleanly parameterize via `log_x: bool`.
- **Trigger / Impact:** Dual maintenance of `eval`/`grad`/`initial_guess`/`format_tex` and 5.1K-line file bloat.
- **Suggested Fix:** Consolidate the 9 pairs into `log_x: bool` / `normalized: bool` structs and split `pharma.rs` into `dose_response.rs`, `binding.rs`, `enzyme.rs`, and `operational.rs`.

### CB-906 — `tex_format.rs` re-implements DSL line classification and comment stripping with divergent `//` semantics
- **Severity:** `P2`
- **Location:** `crates/fit/src/tex_format.rs:405-519` (`select_dsl_script`, `classify_dsl_line`, `strip_dsl_comment`) vs `crates/fit/src/dsl/statements/filters.rs:68-94` (`strip_comment`)
- **Evidence:** `tex_format.rs` duplicates section-header scanning, filter-limit accounting, ODE LHS classification, and comment stripping, and strips `//` comments (`:511`) even though the DSL compiler only strips `#` and `;`.
- **Trigger / Impact:** Equations containing `//` or new DSL syntax can render differently in TeX than what the solver compiles.
- **Suggested Fix:** Share a lightweight statement/comment pre-pass from `dsl::statements` between `CompiledDslModel::compile` and `tex_format`.

### CB-907 — 32 `#[allow(clippy::too_many_arguments)]` and 3 anonymous 8-tuple returns in `crates/fit`
- **Severity:** `P2`
- **Location:** `crates/fit/src/linear.rs:787,839,1531` (`fit_with_intercept`, `fit_through_fixed_point`, `fit_deming_core_with_moments`), plus 32 `too_many_arguments` sites across `solver/{lm,contrasts,curves,datasets,profile,assembly,comparison,fit,identifiability,poly}.rs`, `types.rs`, `diagnostics.rs`, `linear.rs`, `result.rs`
- **Evidence:** Solver internals thread `(model, layout, obs, sweep_order, cancelled)` as 5+ loose positional args (up to 13 args at `contrasts.rs:1138`), and `linear.rs` returns anonymous 8-tuples of homogeneous `f64` moments under `#[allow(clippy::type_complexity)]`.
- **Trigger / Impact:** Silent argument/tuple transposition risk and verbose signatures.
- **Suggested Fix:** Introduce `SolverEvalCtx<'a>` in `solver/` and named `LinearMoments` / `DemingMoments` structs in `linear.rs`.

### CB-908 — Duplicated post-solve uncertainty/assembly pipeline in `solver/datasets.rs` and dataset preprocessing in `fit.rs`/`comparison.rs`
- **Severity:** `P2`
- **Location:** `crates/fit/src/solver/datasets.rs:34-160,275-470` (`fit_single_or_shared`, `solve_single_dataset_unit`), `crates/fit/src/solver/fit.rs:97-113`, `crates/fit/src/solver/comparison.rs:1217-1232`
- **Evidence:** `fit_single_or_shared` and `solve_single_dataset_unit` repeat ~90 lines of identical post-LM centering, Jacobian transform, uncertainty, studentized residuals, and result assembly; `RowMeansOnly` + range-filter preprocessing is duplicated between `fit.rs` and `comparison.rs`.
- **Trigger / Impact:** Post-solve fixes must be synchronized across single/shared and independent dataset paths.
- **Suggested Fix:** Extract `finalize_solved_unit(...)` in `solver/datasets.rs` and `preprocess_datasets(datasets, config)` shared by `fit.rs` and `comparison.rs`.

### CB-909 — Dead no-op queries and 3-way duplicated eval loop in `eval_predictions_with_flat_params`
- **Severity:** `P3`
- **Location:** `crates/fit/src/solver/lm.rs:75-158` (`eval_predictions_with_flat_params`, lines 102, 125, 149)
- **Evidence:** Three nearly identical evaluation loops repeat cancellation checks, `model.eval(...)`, and a dead `let _ = is_cancelled(cancelled) || explicit_fit_budget_exceeded().is_some();` no-op.
- **Trigger / Impact:** Misleading dead code and 3× duplication in the hottest solver loop.
- **Suggested Fix:** Extract an inline `eval_at(idx)` helper and remove the three dead `let _ = ...` statements.

### CB-910 — Metric-vs-outline font fallback divergence when no primary export face is loaded (and on fallback whitespace)
- **Severity:** `P1`
- **Location:** `crates/text/src/metrics.rs:223-252` (`char_advance_em_with_typography`), `crates/text/src/glyph_paths.rs:463-529` (`ExportTypographyResolver::resolve_whitespace_advance_em`, `build_glyph_commands`)
- **Evidence:** When `!typography.has_primary_face()`, `metrics.rs` skips `runtime_dir_fonts`/`host_fonts` and returns `core14_advance_em`, whereas `glyph_paths.rs` still falls through to `runtime_dir_fonts` and `host_fonts`. On missing whitespace codepoints (e.g. NBSP, thin space), `metrics.rs` returns Core-14 directly while `glyph_paths.rs` queries runtime/host fonts first.
- **Trigger / Impact:** In builds without compiled `EXPORT_FONTS`, measured text widths (Core-14 Helvetica) disagree with outlined glyph positions (OS/runtime fonts), breaking bounding boxes and collision checks.
- **Suggested Fix:** Unify character advance and fallback resolution onto `ExportTypography` so measurement and outlining execute the exact same fallback order.

### CB-911 — `ExportTypography::with_custom_ttf` has unreachable `.ttc` handling and triple-parses the SFNT binary
- **Severity:** `P1`
- **Location:** `crates/text/src/shaping.rs:1700-1723` (`ExportTypography::with_custom_ttf`), `crates/text/src/metrics.rs:766-785` (`TrueTypeFont::parse_checked`, `parse_checked_at`)
- **Evidence:** `with_custom_ttf` calls `TrueTypeFont::parse_checked(bytes)?` (`parse_checked_at(bytes, 0)`), which always fails on `.ttc` collections because no sub-face offset in a TTC header is `0`. Thus the subsequent `CollectionRef::new(bytes)` branch is unreachable (and hardcodes `sfnt_offset = 0`). Standalone `.ttf`/`.otf` files are parsed and inspected three times.
- **Trigger / Impact:** Custom `.ttc` fonts always fail despite explicit handling code, and standalone custom TTF loading performs 2×–3× redundant SFNT parsing.
- **Suggested Fix:** Resolve `(sfnt_offset, face_index, font_ref)` once (reading the first TTC table directory offset), validate once via `TrueTypeFont::from_font_ref`, and build `LoadedFontFace` directly.

### CB-912 — Decimal truncation instead of rounding (and signed `-0.000000`) in tick-series formatting
- **Severity:** `P1`
- **Location:** `crates/text/src/number.rs:113-140,488-514,614-644` (`format_axis_tick_series_with_options`, `format_fixed_decimal_dp`, `format_scientific_e_dp`)
- **Evidence:** Both `format_fixed_decimal_dp` (`:511`) and `format_scientific_e_dp` (`:625`) enforce `dp` via `frac_digits.truncate(dp)` instead of rounding, and `format_fixed_decimal_dp` captures `is_neg` before truncation without suppressing negative zero.
- **Trigger / Impact:** Tick labels with >6 fractional digits floor-truncate (`0.1234569` -> `"0.123456"`), and tiny negative values format as `"-0.000000"`.
- **Suggested Fix:** Delegate `format_fixed_decimal_dp` to `format_decimal_fixed` (which rounds and suppresses `-0`), and pass `mantissa_dp.min(sig_frac_digits)` directly to `decompose_scientific_abs_with_sig` in `format_scientific_e_dp`.

### CB-913 — Monolithic `crates/text` files (1,908–2,463 LOC) and 4 `#[allow(clippy::too_many_arguments)]` suppressions
- **Severity:** `P2`
- **Location:** `crates/text/src/metrics.rs:1-2405`, `crates/text/src/glyph_paths.rs:1-2463` (allow at `:1094`), `crates/text/src/shaping.rs:1-1908` (allows at `:545,601,875`)
- **Evidence:** `metrics.rs` mixes rich-text measurement, Core-14 tables, `TrueTypeFont` parser, `skrifa` metrics, and an 850-line SFNT binary builder; `glyph_paths.rs` mixes layout, SFNT outline decoding, stroke thickening, and 1,040 lines of cleanroom stroke tables; `shaping.rs` mixes UI shaping, thread-local caches, host font discovery, and `ExportTypography`.
- **Trigger / Impact:** Bidirectional coupling across all three files and high maintenance friction.
- **Suggested Fix:** Split into submodule directories (`sfnt/`, `metrics/`, `glyph_paths/`, `shaping/`) and group origin/font parameters into small structs to drop all 4 `too_many_arguments` allows.

### CB-914 — Duplicated glyph-outlining, font-family classification, and span-coalescing logic in `crates/text`
- **Severity:** `P2`
- **Location:** `crates/text/src/shaping.rs:353-367,530-636,1092-1116,1827-1884`, `crates/text/src/metrics.rs:192-204,1253-1285`, `crates/text/src/glyph_paths.rs:772-784`, `crates/text/src/markup/parser.rs:1014-1062`
- **Evidence:** `span_font_family_kind` and `font_family_for_span` are identical copies that both omit `"new york"` present in `inspect_sfnt_face_meta` / `classify_face_family`; three outlining methods copy-paste the same 15-line lookup/cache/slant/materialize body; `push_rich_span` and `push_styled` duplicate the 7-field style-equality check.
- **Trigger / Impact:** Family and outline policies must be updated in 3–5 places and have already drifted.
- **Suggested Fix:** Extract `LoadedFontFace::outline_char`, a single `FontFamilyKind::from_family_name`, and delegate `push_styled` to `push_rich_span`.

### CB-915 — Dead R32.1 seam, `#[cfg(test)]`-only `font_vertical_em`, and test-only `LegacyFontsResolver` in `crates/text`
- **Severity:** `P2`
- **Location:** `crates/text/src/metrics.rs:76-96,459-485`, `crates/text/src/glyph_paths.rs:117-125,160-170,212-238,532-607`, `crates/text/src/shaping.rs:546-599`
- **Evidence:** `USE_EXPORT_FONT_FOR_SYMBOL_WIDTHS = true` makes `symbol_override_advance_em` unconditionally return `None` (dead code across 4 call sites). `font_vertical_em` is `#[cfg(test)]`-only, so the `i16::MIN` descender regression test tests dead code instead of `ExportTypography::primary_vertical_em`. `LegacyFontsResolver` and the `*_with_fonts*` wrappers have zero production callers.
- **Trigger / Impact:** ~200 lines of obsolete parallel code in shipped crates and a regression test that does not exercise the production code path.
- **Suggested Fix:** Remove `symbol_override_advance_em`, retarget the `i16::MIN` test to `ExportTypography::with_custom_ttf` + `primary_vertical_em`, delete `font_vertical_em`, and retire `LegacyFontsResolver` after migrating `crates/text/tests/`.

### CB-916 — `emit_parsed_fraction` leaks numerator style state into the denominator
- **Severity:** `P2`
- **Location:** `crates/text/src/markup/parser.rs:881-894` (`emit_parsed_fraction`)
- **Evidence:** Creates one `let mut math_state = state.with_math();` and passes `&mut math_state` to both numerator and denominator (unlike `equation.rs:157-162`, which uses separate `num_state` and `den_state`).
- **Trigger / Impact:** An unclosed inline tag in a numerator (`\frac{<b>a}{b}`) leaks bold/italic/script/color into the denominator in `parse_markup`.
- **Suggested Fix:** Construct separate `num_state` and `den_state` in `emit_parsed_fraction`.

### CB-917 — Multi-line outlining hardcodes `1.20` line step instead of matching `measure_text_pt_with_typography`
- **Severity:** `P3`
- **Location:** `crates/text/src/glyph_paths.rs:274` (`outline_visual_rich_text_rotated_inner`), `crates/text/src/metrics.rs:42,167`, `crates/text/src/shaping.rs:682,712,800`
- **Evidence:** `outline_visual_rich_text_rotated_inner` hardcodes `base_size * 1.20` without `RICH_TEXT_LINE_HEIGHT_MULT` or `(max_ascent + max_descent)` adjustment, and `shaping.rs` repeats literal `1.20` three times.
- **Trigger / Impact:** Multi-line rich text with superscripts/subscripts or tall fonts can have measured height disagree with outlined baseline advance.
- **Suggested Fix:** Reference `RICH_TEXT_LINE_HEIGHT_MULT` consistently and match `measure_text_pt_with_typography`'s line-step formula in outlining.

### CB-918 — Uncached `has_bundled_or_ttf_font()`, cliff-evicting `NON_ASCII_CHAR_CACHE`, and double-parsed `\frac` in `equation.rs`
- **Severity:** `P3`
- **Location:** `crates/text/src/metrics.rs:1476-1478`, `crates/text/src/shaping.rs:307-313,349`, `crates/text/src/markup/equation.rs:101-109,138-164`
- **Evidence:** `has_bundled_or_ttf_font()` re-parses `BUNDLED_FONTS` on every call; `NON_ASCII_CHAR_CACHE` calls `map.clear()` on >512 entries instead of FIFO eviction like `UNIT_OUTLINE_CACHE`; `parse_equation_segments_inner` parses `\frac` arguments twice (`is_frac_prefix` then `try_parse_frac_segment`).
- **Trigger / Impact:** Redundant SFNT parsing, CJK cache thrashing, and 2× `\frac` parsing.
- **Suggested Fix:** Memoize `has_bundled_or_ttf_font()` in `OnceLock<bool>`, share a generic bounded FIFO cache, and factor `parse_frac_prefix` in `equation.rs`.

### CB-919 — Unused `_sig_digits` parameter in `format_decimal_value` and truncated doc comments in `markup/mod.rs`
- **Severity:** `P3`
- **Location:** `crates/text/src/number.rs:333-334,470-472`, `crates/text/src/markup/mod.rs:63-64,156-157`
- **Evidence:** `format_decimal_value` ignores `_sig_digits` (callers pass `10`) and hardcodes `9`; `sanitize_metadata_text` and `expand_template_hooks` doc comments start mid-sentence.
- **Trigger / Impact:** Misleading internal helper signature and broken `rustdoc` summaries.
- **Suggested Fix:** Call `format_decimal_value_sig` directly and restore the opening sentences in both doc comments.

### CB-920 — Integer overflow panic risk in overplotting spatial grid (`check_overplotting`)
- **Severity:** `P1`
- **Location:** `crates/chart/src/advisory.rs:291,303-315` (`check_overplotting`)
- **Evidence:** `sampled` does not filter non-finite coordinates, and `cx = (x / cell_size).floor() as i32` / `cy` are added to `dx, dy in -1..=1` via unchecked `cx + dx` / `cy + dy` at line 315.
- **Trigger / Impact:** Extreme coordinates (`|x / cell_size| >= i32::MAX`) or `±Inf` saturate to `i32::MAX`/`i32::MIN`, causing `cx + 1` or `cx - 1` to panic in debug builds (and wrap in release), violating the zero-panic invariant.
- **Suggested Fix:** Filter non-finite points when building `sampled` and use `cx.checked_add(dx)` / `cy.checked_add(dy)` before probing `grid`.

### CB-921 — `O(N^2)` full scene recompilations on linked-axis multi-panel layouts
- **Severity:** `P1`
- **Location:** `crates/chart/src/lib.rs:402-486` (`resolve_linked_graph_for_compile`), `crates/chart/src/multivariate_layout/layout_sheet.rs:377-384` (`compile_layout_scene_with_typography`)
- **Evidence:** For each graph in an auto-ranged `AxisLinkGroup`, `resolve_linked_graph_for_compile` loops over `[X, Y]` and compiles every group member from scratch with `apply_axis_links: false`, and `compile_layout_scene_with_typography` compiles every panel with no shared domain cache.
- **Trigger / Impact:** An `N`-panel layout linked on X and Y triggers up to `N * (2N + 1)` full graph compilations (e.g. 300 full compilations for 12 panels).
- **Suggested Fix:** Cache unlinked `(resolved_x_domain, resolved_y_domain)` per `SheetId` across a layout compile pass and deduplicate member compilations across X and Y in `resolve_linked_graph_for_compile`.

### CB-922 — Secondary Y (`Y2`) axis title overlaps outside-right legends
- **Severity:** `P1`
- **Location:** `crates/chart/src/xy/mod.rs:403-408,1021-1033,1475-1495` (`configure_plot_rect_for_y_ticks_with_bottom`, `render_cartesian_chrome_full`, `render_legend_and_annotations_with_offset`)
- **Evidence:** Right margin reserves `48.0 + box_w + 12.0` and places the outside-right legend at `r.right() + 48.0 + 8.0`, but `render_cartesian_chrome_full` anchors the Y2 title at `(scene.width_pt - 14.0).max(r.right() + 26.0)`.
- **Trigger / Impact:** On dual-Y graphs with an outside-right legend, `scene.width_pt - 14.0` falls inside the legend box, painting the rotated Y2 title over the legend text.
- **Suggested Fix:** Anchor the Y2 title relative to `r.right()` within the 48 pt Y2 gutter (e.g. `(r.right() + 34.0).min(scene.width_pt - 10.0)` or measured Y2 tick width + gap).

### CB-923 — `SegmentedAxis::map_clamped_to_nearest` mishandles `NaN` and `+Inf` on broken axes
- **Severity:** `P2`
- **Location:** `crates/chart/src/xy/mod.rs:151-178` (`SegmentedAxis::map_clamped_to_nearest`)
- **Evidence:** Computes `d = if value < seg_lo { ... } else if value > seg_hi { ... } else { 0.0 }` and updates `best_idx` on `d < best_dist`.
- **Trigger / Impact:** `NaN` hits `else { 0.0 }` and silently maps onto segment 0; `+Inf` produces `d = Inf` (`Inf < Inf` is `false`), leaving `best_idx = 0` and clamping `+Inf` to the lowest segment instead of the highest.
- **Suggested Fix:** Handle `!value.is_finite()` explicitly (`+Inf` -> highest-domain segment, `-Inf` -> lowest-domain segment, explicit `NaN` handling).

### CB-924 — Circular `xy` <-> `survival_cat` dependency and duplicated plot-margin pipelines with full `GraphSpec` clone
- **Severity:** `P2`
- **Location:** `crates/chart/src/xy/mod.rs:349-432,1529`, `crates/chart/src/survival_cat/shared.rs:18,174-260`
- **Evidence:** Generic cartesian helpers live in `survival_cat/shared.rs` and import `crate::xy::*`, while `xy/mod.rs` calls back into `survival_cat::{update_plot_rect_for_labels, SheetGrid}`. `configure_plot_rect_for_y_ticks_with_bottom` deep-clones the entire `GraphSpec` (`:378`) just to expand `y_axis.title`, reads only `plot_rect_pt.x`, and recomputes the other three margins with slightly different thresholds (`> 15.0` vs `> 10.0`).
- **Trigger / Impact:** Unnecessary deep clones on every XY/Column/Grouped/Histogram compile, circular module coupling, and margin drift across families.
- **Suggested Fix:** Move shared cartesian margin/chrome/`SheetGrid` helpers to a neutral `cartesian.rs` module, unify margin calculation, and pass `y_title_override: Option<&str>` instead of cloning `GraphSpec`.

### CB-925 — Duplicate `LegendItem` vs `LegendEntry` types and duplicated GDO/title helpers in `crates/chart`
- **Severity:** `P2`
- **Location:** `crates/chart/src/xy/mod.rs:1413-1446`, `crates/chart/src/column_grouped/mod.rs:1199-1285`, `crates/chart/src/scales/annotations.rs:119-199`
- **Evidence:** `xy/mod.rs` defines `LegendItem` and converts it to `scales::LegendEntry`; `column_grouped/mod.rs` duplicates `data_set_title` and `legend_item_from_gdo` with a wildcard `_` fallback (`:1285`) emitting blank swatches for `ScatterAndLine` / `KaplanMeierStep`.
- **Trigger / Impact:** Redundant conversions, family drift, and silent blank legend swatches.
- **Suggested Fix:** Delete `xy::LegendItem`, `legend_item_to_entry`, and `column_grouped::{data_set_title, legend_item_from_gdo}`, and reuse `pub(crate)` `scales::annotations::{data_set_title, entry_from_gdo}` everywhere.

### CB-926 — ~80% duplicated vertical vs horizontal column/grouped compilation and inverted `RenderedSlotBound` fields
- **Severity:** `P2`
- **Location:** `crates/chart/src/column_grouped/mod.rs:139-310` vs `crates/chart/src/column_grouped/horizontal.rs:17-193`
- **Evidence:** Both functions duplicate item extraction, CLD/bracket resolution, legend reservation, domain collection, connectors, and rendering even though downstream renderers already accept `is_horizontal: bool`. `horizontal.rs:154-162` stores `y_pt` in `x_pt` and `right_x` in `top_y_pt`.
- **Trigger / Impact:** Dual maintenance and coordinate-swap hazard.
- **Suggested Fix:** Merge into one orientation-parameterized pipeline and rename `RenderedSlotBound::{x_pt, top_y_pt}` to `{cat_pt, val_ext_pt}`.

### CB-927 — Hidden `thread_local!` `AxisLabelSuppression` misses explicit additional ticks
- **Severity:** `P2`
- **Location:** `crates/chart/src/scene.rs:436-461`, `crates/chart/src/xy/mod.rs:841,896-951`
- **Evidence:** `AxisLabelSuppression` is smuggled via a `thread_local!` cell, and `render_cartesian_chrome_full` only applies it to regular tick labels while `emit_additional_{x,y}_tick_primitives` (`:915,937`) emit labels unconditionally.
- **Trigger / Impact:** Hidden global state and duplicate additional-tick labels on suppressed inner axes in linked multi-panel grids.
- **Suggested Fix:** Pass `AxisLabelSuppression` explicitly on `ChartScene`/compile context and respect it in additional-tick emission.

### CB-928 — Kaplan-Meier curves and CI bands bridge across broken Y-axis gaps
- **Severity:** `P2`
- **Location:** `crates/chart/src/survival_cat/survival.rs:874-903,1002-1065` (`draw_single_km_cohort`, `draw_km_ci_band`)
- **Evidence:** Both functions break curves across `x_axis.segments` but discard the Y segment index from `y_axis.map_value(...)` (`Some((_, yb))`, `Some((_, y_hi))`, `Some((_, y_lo))`).
- **Trigger / Impact:** On broken Y-axis survival plots, step drops and filled CI polygons draw straight across the visual axis break gap.
- **Suggested Fix:** Split step paths and CI bands across `(x_seg, y_seg)` cells reusing `scales::segments::clip_edge_to_segment_cell`.

### CB-929 — Split segmented-axis abstraction (`xy::SegmentedAxis` vs `scales::ResolvedAxis`) and dead `GraphFamily` enum
- **Severity:** `P2`
- **Location:** `crates/chart/src/xy/mod.rs:35-179`, `crates/chart/src/scales/segments/mod.rs:409-446`, `crates/chart/src/lib.rs:250-259`
- **Evidence:** Parallel segmented-axis abstractions coexist (`xy::SegmentedAxis` infers orientation from `span_end < span_start`), `ResolvedAxis::{map_error_bar, split_polyline_across_segments}` have no production callers, and `pub enum GraphFamily` is referenced only by its own unit test.
- **Trigger / Impact:** Duplicate axis-mapping semantics, brittle orientation inference, and dead public API surface.
- **Suggested Fix:** Consolidate `xy::SegmentedAxis` onto `scales::ResolvedAxis` with explicit `AxisOrientation`, remove dead `GraphFamily` (if not externally committed), and adopt or prune unused `ResolvedAxis` helpers.

### CB-930 — Duplicated estimation-plot strip emission (rebuilding `PointOverrideIndex` per group) and duplicated right-gutter legend sizing
- **Severity:** `P3`
- **Location:** `crates/chart/src/multivariate_layout/diagnostics/estimation_plot/two_group.rs:262-298`, `multi_group.rs:450-485`, `crates/chart/src/scales/annotations.rs:388-410,573-595`
- **Evidence:** Both estimation-plot strip emitters duplicate beeswarm/marker emission and rebuild `PointOverrideIndex::new(&graph.spec)` per group; `scales/annotations.rs` copy-pastes the right-gutter shrink-to-fit calculation between `auto_legend_reserve` and `render_legend_with_placement`.
- **Trigger / Impact:** Redundant `HashMap` rebuilds per group and risk of legend reserve/render drift.
- **Suggested Fix:** Extract `emit_estimation_obs_strip` taking a prebuilt `&PointOverrideIndex` and extract `fit_right_gutter_legend` in `scales/annotations.rs`.

### CB-931 — 11 `#[allow(clippy::too_many_arguments)]` suppressions and 200+ line monolithic chart compilers
- **Severity:** `P3`
- **Location:** `crates/chart/src/xy/mod.rs:322,348,809`, `xy/series.rs:1404`, `multivariate_layout/multivariate.rs:862`, `multivariate_layout/diagnostics/heatmap_grid.rs:123`, `scales/annotations.rs:365,983`, `scales/ticks.rs:202`, `scales/segments/build.rs:524,552`
- **Evidence:** 11 internal functions suppress `too_many_arguments` with 8–10 positional parameters (including adjacent `f64`/`bool` params), and 6 compiler functions exceed 200 LOC (`compile_bubble_scatter` 249L, `render_before_after_connectors_oriented` 236L, `compile_layout_scene_with_typography` 230L, `render_xy_series` 224L, `render_pairwise_brackets_oriented` 209L, `render_cartesian_chrome_full` 206L).
- **Trigger / Impact:** Positional argument swap risk and reduced readability.
- **Suggested Fix:** Group related parameters into small context structs (mirroring `ChromeAxes`) to remove all 11 suppressions and split 200+ LOC compilers into extract/layout/emit helpers.


### CB-932 — `VirtualWorkspaceFolder` bypasses bounded JSON parsing, diverges from native archive format, and returns opaque `String` errors
- **Severity:** `P1`
- **Location:** `crates/format/src/virtual_workspace.rs:37-79,185-477` (`normalize_rel_path`, `write_file`, `validate_manifest_and_assets`, `save_unpacked_snapshot`, `open_unpacked_snapshot`)
- **Evidence:** `open_unpacked_snapshot` and `validate_manifest_and_assets` call unbounded `serde_json::from_slice::<Value>` (bypassing `JsonDomBudget` and `MAX_MANIFEST_BYTES`). `save_unpacked_snapshot` skips `schema_version > CURRENT_SCHEMA_VERSION` and newer-schema overwrite protection, emits a non-standard manifest, and leaves `image_assets` inline. `normalize_rel_path` misses Windows drive prefixes, `write_file`/`validate_limits` hardcode 64 MiB `ZipLimits::default()` instead of 256 MiB `native_archive_zip_limits()`, and every public method returns `Result<_, String>`.
- **Trigger / Impact:** Untrusted JSON can cause DOM explosion; >64 MiB native projects fail in virtual workspaces; newer-schema snapshots can be silently overwritten; structured error variants are erased.
- **Suggested Fix:** Return `Result<_, FormatError>`, delegate path validation to `zip::sanitize_zip_path`, add an in-memory `ArchiveSource` to reuse `archive::io::{open_from_source, build_archive_entries}` and `parse_bounded_json_outcome`, and enforce newer-schema overwrite guards.

### CB-933 — Overwrite protection and journal lease contention rely on English substring matching on error messages
- **Severity:** `P1`
- **Location:** `crates/format/src/archive/io.rs:371-401` (`ensure_existing_archive_not_newer_bytes`), `crates/format/src/zip.rs:1087-1091,1135-1139`, `crates/format/src/recovery/lease.rs:185-194` (`is_lease_contention_error`)
- **Evidence:** `ensure_existing_archive_not_newer_bytes` detects ZIP64 archives via `reason.contains("ZIP64")` (forcing `zip.rs` to `.replace("invalid ZIP archive:", "invalid ZIP64 archive:")`) and lets `FormatError::UnsupportedFormat` (encrypted ZIP) and `FormatError::ZipBomb` fall through `_ => Ok(())`. `is_lease_contention_error` matches three English substrings on `FormatError::Io(String)`.
- **Trigger / Impact:** Rewording error prose silently breaks future-release overwrite protection or multi-instance recovery isolation; encrypted archives on disk are not protected from overwrite.
- **Suggested Fix:** Add typed `FormatError::LeaseContention` and `FormatError::UnsupportedZip64` variants, match on variants instead of substrings, and fail closed on `FormatError::UnsupportedFormat` in `ensure_existing_archive_not_newer_bytes`.

### CB-934 — `xlsx::clamp_title` misclassifies control-character titles as oversized and returns still-invalid titles
- **Severity:** `P1`
- **Location:** `crates/format/src/xlsx/mod.rs:1346-1358` (`clamp_title`)
- **Evidence:** When `trimmed.len() <= MAX_TITLE_BYTES` but `validate_title(trimmed)` fails (e.g. `\n`/`\r`/control char), `clamp_title` does not sanitize control characters; it emits a false `TruncatedTitle` warning ("truncated oversized ... title to 1024 bytes") and returns a string still containing the control character.
- **Trigger / Impact:** Importing `.xlsx` workbooks with control characters in sheet names or split columns emits a misleading truncation warning and fails downstream in `DataSheet::new` / `build_preamble_info_sheet`.
- **Suggested Fix:** Sanitize control characters (via `validate_title_with_mode` in `ValidationMode::Normalize`) before byte-length truncation, and emit `TruncatedTitle` only when the input exceeded `MAX_TITLE_BYTES`.

### CB-935 — Parallel 8-archetype grid assembly and split/filter/preamble pipelines duplicated across `csv.rs` and `xlsx/mod.rs` with drift
- **Severity:** `P2`
- **Location:** `crates/format/src/csv.rs:1173-1250,1727-1957,2164-2195`, `crates/format/src/xlsx/mod.rs:782-964,1108-1329`
- **Evidence:** Both modules implement separate ~180-line 8-`TableKind` assemblers plus separate `split_by_column`/`row_match`/preamble pipelines, and have already drifted (`csv.rs:1910` groups `Nested` by `Group:Sub` colon prefix and strips `:suffix` at `:2176`, whereas `xlsx/mod.rs:1241,1315` does neither).
- **Trigger / Impact:** Doubled maintenance for `TableKind`/subcolumn changes and inconsistent CSV vs XLSX import behavior on identical tables.
- **Suggested Fix:** Extract a shared tabular grid assembler and split/filter/preamble pipeline into `crates/format/src/import_common.rs`.

### CB-936 — Inconsistent `FormatError` variants for identical `JournalLimits` violations across write, memory-stream, and replay paths
- **Severity:** `P2`
- **Location:** `crates/format/src/recovery/mod.rs:549-555,689-709`, `crates/format/src/recovery/replay.rs:130-152,179-193,237-243`
- **Evidence:** `record_command` returns `FormatError::JournalLimitExceeded`, `MemoryJournalBackend::open_journal_stream` returns `FormatError::InvalidJournal`, and `replay.rs` returns `FormatError::Io` for the exact same `max_bytes`/`max_line_bytes`/`max_records` limits.
- **Trigger / Impact:** Callers cannot reliably match `JournalLimitExceeded` to trigger auto-checkpointing or distinguish capacity limits from disk I/O errors.
- **Suggested Fix:** Return `FormatError::JournalLimitExceeded` consistently across all `JournalLimits` checks.

### CB-937 — Monolithic `crates/format` modules (`csv.rs`, `archive/streaming.rs`, `zip.rs`, `xlsx/mod.rs`) and 12 `#[allow(clippy::too_many_arguments)]` suppressions
- **Severity:** `P2`
- **Location:** `crates/format/src/csv.rs:840,1172,1671,1726` (2,235L), `crates/format/src/xlsx/worksheet.rs:19,43,208,263,412,830`, `crates/format/src/xlsx/mod.rs:781,1107` (1,399L), `crates/format/src/zip.rs:620-883` (1,667L), `crates/format/src/archive/streaming.rs` (1,800L)
- **Evidence:** `xlsx/worksheet.rs` threads 8–11 loose parameters through 6 functions; `csv.rs` packs 7 concerns in 90 KB; `zip.rs` duplicates `read_entry_bounded`, `verify_unread_entries_streaming`, and EOCD/CD helpers between `ZipIndex` and `ZipFileIndex`.
- **Trigger / Impact:** High maintenance burden, parameter-transposition risk, and dual bugfix risk across `ZipIndex`/`ZipFileIndex`.
- **Suggested Fix:** Introduce `WorksheetParser` and `CsvImportContext` to remove the 12 `too_many_arguments` allows; split `csv.rs`/`zip.rs` into submodules and unify `ZipIndex`/`ZipFileIndex` via a shared internal helper trait.

### CB-938 — `xlsx/worksheet.rs` buffers `<v>`/`<t>` cell payloads before checking `MAX_IMPORT_TEXT_BYTES` or `parsed_range`
- **Severity:** `P2`
- **Location:** `crates/format/src/xlsx/worksheet.rs:150-164,426-429,576-578,654-676` (`append_captured_text`, `append_captured_entity`, `commit_cell`)
- **Evidence:** Streaming text/entity callbacks push unbounded chunks into `value_buf`/`inline_buf` without checking `parsed_range` or `MAX_IMPORT_TEXT_BYTES` until `</c>` in `commit_cell`.
- **Trigger / Impact:** A crafted worksheet with a 64 MiB `<is><t>` cell outside `parsed_range` temporarily allocates up to ~192 MiB before discarding or rejecting it.
- **Suggested Fix:** Mark out-of-range non-anchor cells `ignore_payload = true` at `<c>` start and check remaining `MAX_IMPORT_TEXT_BYTES` budget incrementally inside `append_captured_*`.

### CB-939 — `archive::validate_asset_rel_path` hardcodes allowed image extensions instead of deriving from `ImageMimeKind`
- **Severity:** `P2`
- **Location:** `crates/format/src/archive/mod.rs:281-308` (`validate_asset_path`, `validate_asset_rel_path`), `crates/format/src/zip.rs:398-402`, `crates/format/src/schemas.rs:81`
- **Evidence:** `validate_asset_path` uses `media_type.extension()`, whereas `validate_asset_rel_path` hardcodes `!matches!(ext, "png" | "jpg" | "tif")` (with separate hardcoded lists in `zip.rs:398` and `schemas.rs:81`).
- **Trigger / Impact:** Adding a new `ImageMimeKind` variant succeeds on save but fails `validate_tracked_subpath` during unpacked-directory pruning and delta-tx recovery.
- **Suggested Fix:** Expose `ImageMimeKind::from_extension(ext: &str) -> Option<Self>` in `curvebook-doc` and call it from `validate_asset_rel_path`.

### CB-940 — Parallel XML 1.0 writers (`xml::XmlWriter` vs `ooxml::opc::OoxmlXmlWriter`) with divergent invalid-character semantics
- **Severity:** `P2`
- **Location:** `crates/format/src/xml/writer.rs:16-440` (`XmlWriter`) vs `crates/format/src/ooxml/opc.rs:43-103` (`OoxmlXmlWriter`)
- **Evidence:** `XmlWriter` enforces strict XML 1.0 name/char validation and open-tag matching, while `OoxmlXmlWriter` wraps `quick_xml::Writer` directly, silently strips invalid chars, and omits open-tag matching.
- **Trigger / Impact:** Duplicate XML writing infrastructure in one crate with inconsistent guarantees.
- **Suggested Fix:** Make `OoxmlXmlWriter` a thin sanitizing wrapper around `xml::XmlWriter`.

### CB-941 — Dead exported hand-rolled XML tag parser `xml::parse_xml_tag_header`
- **Severity:** `P3`
- **Location:** `crates/format/src/xml.rs:285-333` (`parse_xml_tag_header`), `crates/format/src/lib.rs:113`
- **Evidence:** Re-exported at crate root with zero callers anywhere in `crates/`, `apps/`, or `xtask/`, and silently truncates attributes on malformed syntax.
- **Trigger / Impact:** Dead public API surface duplicating `quick-xml`.
- **Suggested Fix:** Delete `parse_xml_tag_header` and its re-export in `lib.rs`.

### CB-942 — `FormatRegistry` file-backed archive adapters buffer entire `.curvebook`/`.cbtemplate` files in RAM, and copy-pasted error mapping in `archive/unpacked/mod.rs`
- **Severity:** `P3`
- **Location:** `crates/format/src/registry.rs:147-150,422-432,480-490`, `crates/format/src/archive/unpacked/mod.rs:404-467`
- **Evidence:** `CurveBookArchiveAdapter` and `CbtemplateAdapter` inherit default `Importer::import_path` (buffering up to 128 MiB in RAM) instead of streaming via `open_*_file_with_warnings` / `ZipFileIndex`. `read_contained_file_if_exists` and `read_contained_file_with_fingerprint_if_exists` duplicate identical path/budget/error-mapping boilerplate.
- **Trigger / Impact:** Up to 128 MiB avoidable peak RAM on registry-routed archive opens and duplicated error-mapping boilerplate.
- **Suggested Fix:** Override `import_path` on both archive adapters to use streaming file opens, and unify the `archive/unpacked/mod.rs` read wrapper.

### CB-943 — Unbounded `table.dataSets` decompression and JSON-parsing loop before `MAX_DATA_SETS` check in `.prism` import
- **Severity:** `P1`
- **Location:** `crates/format/src/prism/import.rs:511-542` (`import_external_data_sheet`), `crates/format/src/prism/schema.rs:592-596`
- **Evidence:** Line 511 caps `Vec::with_capacity` to `MAX_DATA_SETS`, but lines 512–517 decompress and JSON-parse every UID in `sheet_meta.table.data_sets` before line 540 checks `ds_count > MAX_DATA_SETS`.
- **Trigger / Impact:** A crafted `.prism` archive repeating a tiny dataset UID 50,000 times forces 50,000 ZIP reads and JSON parses while staying under byte caps before failing with `TooManyDataSets`.
- **Suggested Fix:** Check `sheet_meta.table.data_sets.len() > MAX_DATA_SETS` immediately before line 511 and return `FormatError::Doc(DocError::TooManyDataSets { .. })`.

### CB-944 — `.prism` rich-text import fails to escape literal CurveBook tags and drops `underline`/`color` from CurveBook's own `.prism` exporter
- **Severity:** `P1`
- **Location:** `crates/format/src/prism/schema.rs:1055-1170` (`parse_rich_text_value`) vs `crates/format/src/prism/export/richtext.rs:118-174`
- **Evidence:** Unformatted return paths (`:1056-1058,1063-1065,1118-1120`) return `plain.to_owned()` without calling `crate::richtext::escape_literal_curvebook_tags(plain)` (violating `CB-519`), and `:1087-1095` only decodes `bold`/`italic`/`superscript`/`subscript`, dropping `underline` and `color` written by `crates/format/src/prism/export/richtext.rs:140-150`.
- **Trigger / Impact:** Plain text like `"Literal <b>tag</b>"` becomes live formatting on `.prism` import, while `<u>` and `<color=...>` are lost on `.prism` round-trip.
- **Suggested Fix:** Escape plain return paths with `escape_literal_curvebook_tags` and decode `underline`/`color` in `parse_rich_text_value`.

### CB-945 — `.pzfx` markup exporter re-implements inline tag parsing and corrupts extended CurveBook tags into literal text
- **Severity:** `P2`
- **Location:** `crates/format/src/pzfx/richtext.rs:600-677` (`tokenize_balanced_inline_markup`, `parse_inline_tag_prefix`) vs `crates/format/src/richtext.rs:34-106` (`parse_curvebook_inline_tag`)
- **Evidence:** `pzfx/richtext.rs` hand-rolls a tag parser recognizing only `<b>`/`<i>`/`<sup>`/`<sub>` instead of calling `crate::richtext::parse_curvebook_inline_tag`.
- **Trigger / Impact:** Extended CurveBook tags (`<u>`, `<color=...>`, `<font=...>`, `<size=...>`, `<scale=...>`, `<align=...>`) are written as literal XML-escaped tags and then backslash-escaped on re-import, permanently corrupting text.
- **Suggested Fix:** Reuse `crate::richtext::parse_curvebook_inline_tag` in `pzfx/richtext.rs` to strip or map extended tags cleanly.

### CB-946 — Monolithic 4,028-line `crates/format/src/prism/analyses.rs` with duplicated 3-hop archive loader
- **Severity:** `P2`
- **Location:** `crates/format/src/prism/analyses.rs:1-4028,3386-3496,3498-3510,3624-3767`
- **Evidence:** Combines 5 subsystems (mapping tables, crosswalk diagnostics, 12+ parameter translators, 3-hop result-tab import, cached transform-table loading) in one 4K-line file; `load_cached_transform_table` duplicates the 3-hop loader in `load_single_result_tab`, and `read_dataset_replicate_width` duplicates `read_dataset_meta`.
- **Trigger / Impact:** High maintenance burden and drift risk on 3-hop archive resolution.
- **Suggested Fix:** Split into `crates/format/src/prism/analyses/{registry,crosswalk,translate,import,transform_cache}.rs`, share one 3-hop view-table loader, and implement `read_dataset_replicate_width` via `read_dataset_meta`.

### CB-947 — Silent error swallowing in 3-hop `.prism` cached result-tab loader
- **Severity:** `P2`
- **Location:** `crates/format/src/prism/analyses.rs:3386-3460` (`load_single_result_tab`)
- **Evidence:** Silently returns `Ok(None)` without pushing to `warnings` on malformed result-sheet JSON (`:3415`), missing/ambiguous view `sheet.json` (`:3430-3431`), malformed view JSON (`:3439`), missing/ambiguous `data.csv` (`:3447-3448`), non-UTF-8 CSV (`:3453`), and CSV parse failure (`:3457`).
- **Trigger / Impact:** Corrupt or broken cached result tabs vanish silently during `.prism` import.
- **Suggested Fix:** Emit `ImportWarningKind::MissingMetadata` / `UnsupportedChunk` warnings on each failure path.

### CB-948 — Duplicated export preflight skeleton, `Pzfx`-named types in `.prism` API, and duplicate `.prism` export warnings
- **Severity:** `P2`
- **Location:** `crates/format/src/prism/export/preflight.rs:43-200`, `crates/format/src/prism/export/mod.rs:353-373`, `crates/format/src/prism/export/data.rs:646-650`, `crates/format/src/pzfx/export.rs:529-624,791-831`
- **Evidence:** `preflight_archive_export` returns `PzfxExportPreflight` and duplicates ~80 lines of drop collection + numeric-looking-text scanning from `pzfx/export.rs`; `write_info_sheet_entry` and `write_xy_x_dataset` re-emit warnings already pushed by `push_preflight_warnings`.
- **Trigger / Impact:** `.prism` API leaks `.pzfx` type names, drop categories must be maintained twice, and `.prism` export reports emit duplicate warnings.
- **Suggested Fix:** Extract a format-neutral `ExportPreflight` + shared drop collector (aliasing `PzfxExportPreflight` if needed) and deduplicate the three warnings.

### CB-949 — Duplicated `sheet.json` metadata and raster preview/media ingestion across `crates/format/src/prism/graphs.rs` and `crates/format/src/prism/layouts.rs`
- **Severity:** `P2`
- **Location:** `crates/format/src/prism/graphs.rs:63-139` (`import_external_graphs`), `crates/format/src/prism/layouts.rs:34-149` (`import_external_layouts`)
- **Evidence:** Both functions repeat ~70 lines of identical `sheet.json` loading, warning handling, title/highlight fallback, `preview.png`/`media/*` raster ingestion, and `data.bin` presence checks.
- **Trigger / Impact:** Visual-sheet metadata or preview changes must be maintained in two places.
- **Suggested Fix:** Extract a shared `load_visual_sheet_assets` helper in `crates/format/src/prism/`.

### CB-950 — Seven `#[allow(clippy::too_many_arguments)]` suppressions in `.pzfx`/`.prism` import/export helpers
- **Severity:** `P3`
- **Location:** `crates/format/src/pzfx/import.rs:1003,1112,1194,1374`, `crates/format/src/prism/import.rs:401,1320`, `crates/format/src/prism/export/data.rs:793`
- **Evidence:** Seven internal helpers pass 8–9 loose parameters despite `GraphImportContext` and `AnalysisImportContext` already establishing the context-struct pattern in the same directory.
- **Trigger / Impact:** Verbose call sites with adjacent `&str`/`usize`/`bool` swap risk.
- **Suggested Fix:** Introduce `ExternalImportCtx`, `PzfxTableCtx`, and `YMetaAccumulator` to remove all 7 suppressions.

### CB-951 — Repeated `ArchiveIdIndex` lookup boilerplate and duplicated `pzfx/richtext.rs` entry-point branching
- **Severity:** `P3`
- **Location:** `crates/format/src/prism/schema.rs:221-322`, `crates/format/src/pzfx/richtext.rs:237-276`
- **Evidence:** Four `ArchiveIdIndex::find_*` methods repeat identical folder-scoped lookup logic; `pzfx_element_to_markup` duplicates the 14-line fast-path and `escape_literal_curvebook_tags` branching from `pzfx_element_to_plain_and_markup`.
- **Trigger / Impact:** Minor duplication with drift risk.
- **Suggested Fix:** Add `ArchiveIdIndex::find_scoped_entry` and share the plain-text-escape helper in `pzfx/richtext.rs`.

### CB-952 — Duplicated preamble key-validation rules and silent constant drops in `preamble.rs`
- **Severity:** `P3`
- **Location:** `crates/format/src/preamble.rs:64-72,103-112,149-153` (`try_parse_preamble_kv`, `extract_preamble_info`, `build_preamble_info_sheet`)
- **Evidence:** `extract_preamble_info` re-implements `try_parse_preamble_kv`'s key validation with slight divergence; `build_preamble_info_sheet` discards constants rejected by `validate_title` or `set_constant` (`let _ = ...`) without preserving them in `notes_markdown`.
- **Trigger / Impact:** Instrument-preamble metadata beyond `MAX_INFO_CONSTANTS` or with special key chars is silently lost.
- **Suggested Fix:** Share `is_valid_preamble_key` and append rejected constants to `info.notes_markdown`.

### CB-953 — Per-character TrueType SFNT re-parsing during PDF text encoding
- **Severity:** `P1`
- **Location:** `crates/pdf/src/writer/fonts.rs:117-128,754,786` (`EmbeddedTrueTypeFace::lookup_unicode_glyph`, `default_width_1000`, `split_span_into_pdf_segments`)
- **Evidence:** `lookup_unicode_glyph` calls `TrueTypeFont::parse(self.raw_bytes)?` on every invocation, and `split_span_into_pdf_segments` invokes it inside the per-character loop for every character of every text span.
- **Trigger / Impact:** Text-heavy or multi-panel PDF exports re-parse the SFNT header and table directory thousands of times per export.
- **Suggested Fix:** Parse `TrueTypeFont<'a>` once on `EmbeddedTrueTypeFace<'a>` construction (or once per span outside the character loop).

### CB-954 — `PdfExportOptions::embedded_truetype_font` silently ignored by `*_with_typography` entrypoints
- **Severity:** `P1`
- **Location:** `crates/pdf/src/writer/mod.rs:115-198` (`render_pdf_with_typography`, `render_pdf_pages_with_typography`, `render_pdf_page_refs_with_typography`, `render_pdf_page_refs_with_limits`)
- **Evidence:** Only `render_pdf_page_refs_with_limits` (`:183-196`) inspects `options.embedded_truetype_font`; the three public `*_with_typography` entrypoints bypass it and call `render_pdf_page_refs_with_limits_and_typography` directly.
- **Trigger / Impact:** Callers passing `options.embedded_truetype_font = Some(...)` to typography-aware PDF APIs silently get different font embedding behavior with no error.
- **Suggested Fix:** Resolve `options.embedded_truetype_font` uniformly inside `render_pdf_page_refs_with_limits_and_typography` (or reject conflicting inputs explicitly).

### CB-955 — Outlined SVG text bypasses `MAX_SVG_PATH_COMMANDS` and per-glyph byte budget, and emits invisible zero-alpha glyphs
- **Severity:** `P1`
- **Location:** `crates/svg/src/writer/text.rs:150-203` (`write_outlined_text`)
- **Evidence:** The per-glyph loop never increments `ctx.total_path_commands` against `MAX_SVG_PATH_COMMANDS`, never calls `ctx.check_output_budget(...)` until the entire primitive finishes, and emits `<path fill-opacity="0.000"/>` when `color.a == 0` (unlike rasterizer and PDF).
- **Trigger / Impact:** A single long outlined `PositionedText` primitive can allocate far past `MAX_SVG_OUTPUT_BYTES` (32 MiB) and bypass `MAX_SVG_PATH_COMMANDS` (2M); zero-alpha spans bloat SVG output.
- **Suggested Fix:** Skip `color.a == 0`, charge `glyph.commands.len()` against `MAX_SVG_PATH_COMMANDS`, and call `ctx.check_output_budget` per glyph.

### CB-956 — Diverged non-finite clip handling in EMF renders unclipped instead of empty/error
- **Severity:** `P1`
- **Location:** `crates/render/src/emf/path.rs:30-35` (`EmfWriter::emit_path`), `crates/render/src/emf/image.rs:265-271` (`EmfWriter::emit_raster_image`)
- **Evidence:** Both guard `if let Some(clip_rect) = clip && rect_is_finite(clip_rect) { self.push_clip(clip_rect)?; }`, so `Some(non_finite_rect)` skips clipping and draws unclipped geometry — diverging from EMF `PushClip` (empty clip), CPU rasterizer (draws nothing), and SVG/PDF (`InvalidScene` error).
- **Trigger / Impact:** Degenerate/non-finite local clip rects leak unclipped paths/images across the entire EMF export.
- **Suggested Fix:** Return `Ok(())` (or `Err(RenderError::InvalidTarget)`) immediately when `clip` is `Some(r)` and `!rect_is_finite(r)` or `r.width <= 0.0 || r.height <= 0.0`.

### CB-957 — CPU rasterizer lacks primitive-count and `clip_stack` depth ceilings
- **Severity:** `P1`
- **Location:** `crates/render/src/rasterizer/mod.rs:463-540` (`render_scene_with_options_and_typography`)
- **Evidence:** EMF, SVG, and PDF all enforce a `500_000` primitive cap, whereas the CPU rasterizer checks neither `scene.primitives.len()` nor `clip_stack.len()`.
- **Trigger / Impact:** Hostile or malformed scenes with millions of primitives or deeply nested `PushClip` records cause unbounded CPU time and `clip_stack` growth during raster export/preview.
- **Suggested Fix:** Add `MAX_RASTER_PRIMITIVES` (`500_000`) and a `clip_stack` depth ceiling returning `RenderError::InvalidTarget`.

### CB-958 — Unreachable/shadowed hit-test branch for `Y2` axis `Min` endpoint
- **Severity:** `P1`
- **Location:** `crates/tools/src/canvas.rs:986-1007` (`hit_test_plot_axes`)
- **Evidence:** Lines 988–996 test `(plot_rect.right(), plot_rect.bottom())` for `AxisKind::X` `Max` with `tol * 1.5` and return early, unconditionally shadowing lines 998–1006 which test the exact same point and tolerance for `AxisKind::Y2` `Min`.
- **Trigger / Impact:** The bottom-right `Y2::Min` endpoint handle is unreachable dead code.
- **Suggested Fix:** Disambiguate `Y2::Min` (e.g., slight upward offset along the right spine or approach-angle check) or remove the dead entry if `X::Max` owns the corner.

### CB-959 — `build_add_comparison_brackets_intent` silently drops all brackets after index 0
- **Severity:** `P2` (downgraded from `P1` in Phase 0 triage)
- **Location:** `crates/tools/src/canvas.rs:560-575` (`build_add_comparison_brackets_intent`)
- **Evidence:** Accepts `brackets: &[PairwiseBracketSpec]` but reads only `brackets.first()`, silently ignoring `brackets[1..]` and emitting a malformed `{"sheet_id": ...}` intent if `brackets` is empty.
- **Trigger / Impact:** Multi-bracket callers silently lose brackets after the first; empty slice emits an invalid engine command.
- **Suggested Fix:** Accept a single `bracket: &PairwiseBracketSpec` (matching `GraphAddComparisonBracketsParams`) or return `Vec<ToolCommandIntent>` / `Option<ToolCommandIntent>`.

### CB-960 — `GridToolState::format_visible_window` drops selection highlight when an endpoint is out-of-bounds
- **Severity:** `P2`
- **Location:** `crates/tools/src/grid.rs:812-816` (`GridToolState::format_visible_window`)
- **Evidence:** Uses `coord_to_flat_col` with `?` instead of `normalized_flat_rect` (used by quick stats, exclude, and copy), so an out-of-bounds endpoint after deleting a trailing column clears the visual selection highlight while actions still operate on the clamped selection.
- **Trigger / Impact:** Visual selection disappears after column deletion even though copy/exclude/stats remain active.
- **Suggested Fix:** Use `self.active.and_then(|a| normalized_flat_rect(sheet, a, self.anchor.unwrap_or(a)))`.

### CB-961 — Legacy `emit_exclude_selection_intent` over-selects unselected subcolumns across column groups
- **Severity:** `P2`
- **Location:** `crates/tools/src/grid.rs:477-484,958-964` (`selection_box_bounds`, `emit_exclude_selection_intent`)
- **Evidence:** Emits a single component-wise `min`/`max` `(col, subcol)` box; a flat selection from `(0, 0, 2)` to `(0, 1, 0)` in a 3-subcolumn table excludes 4 unselected subcolumns (`(0,0,0)`, `(0,0,1)`, `(0,1,1)`, `(0,1,2)`), whereas `emit_exclude_selection_intents_for_sheet` (`:967-995`) handles this accurately.
- **Trigger / Impact:** Any caller invoking `emit_exclude_selection_intent` on multi-subcolumn tables corrupts exclusion flags outside the user's selection.
- **Suggested Fix:** Deprecate/remove `emit_exclude_selection_intent` and `selection_box_bounds` in favor of `emit_exclude_selection_intents_for_sheet`.

### CB-962 — Unbounded field byte allocation in `split_tsv_records` and wasted full parse in `emit_paste_intent`
- **Severity:** `P2`
- **Location:** `crates/tools/src/grid.rs:998-1024,1155-1201` (`emit_paste_intent`, `split_tsv_records`)
- **Evidence:** `split_tsv_records` caps cell count (`MAX_CLIPBOARD_CELLS`) but not total/field bytes; `emit_paste_intent` parses the entire clipboard into `Vec<Vec<Cell>>`, checks `is_empty()`, and immediately drops it to forward `raw_tsv`.
- **Trigger / Impact:** Giant single-cell clipboard strings allocate unbounded memory, and every paste parses TSV twice (`tools` + `engine`).
- **Suggested Fix:** Enforce `MAX_CLIPBOARD_BYTES` up front in `parse_tsv_clipboard`/`split_tsv_records` and validate non-emptiness/limits without materializing `Vec<Vec<Cell>>` in `emit_paste_intent`.

### CB-963 — `scene_id_prefix` allocates a `String` per float; embedded SVG fonts bypass pre-encode budget check
- **Severity:** `P2`
- **Location:** `crates/svg/src/writer/mod.rs:357-464,688-693` (`scene_id_prefix`, `SceneHasher::feed_f64`, `render_svg_core`)
- **Evidence:** `SceneHasher::feed_f64` allocates a new `String` for every float in every primitive (hundreds of thousands of heap allocations on large scenes). `write_defs` base64-encodes embedded TTF faces into `out` before checking `max_output_bytes` at line 690.
- **Trigger / Impact:** Heavy allocation churn on large SVG exports and temporary over-allocation beyond `max_output_bytes` when `embed_fonts: true`.
- **Suggested Fix:** Quantize floats directly into `[u8; 8]` (or reuse one scratch `String`) in `SceneHasher`, and check `out.len() + estimated_b64_len > max_output_bytes` before base64-encoding each font in `write_defs`.

### CB-964 — Monolithic `crates/tools/src/{canvas.rs, grid.rs}` with duplicated state machines and missing non-finite `TextCallout` drag guard
- **Severity:** `P2`
- **Location:** `crates/tools/src/canvas.rs:243-321,441-450,718,920-928,1239-1415,1623-1687` (2,055L), `crates/tools/src/grid.rs:296-358,1552-1558` (1,784L)
- **Evidence:** `canvas.rs` bundles 5 domains and `PanZoomInertiaState` duplicates `CanvasToolState`'s zoom/pan math and `sanitized_zoom`. `end_drag` checks finiteness for `ArrowCallout` (`:446-450`) but not for `TextCallout` (`normalized_rect_from_drag`, `:441-444`), allowing `NaN`/`Inf` bounds into `GraphAnnotation::TextBox`. `grid.rs` duplicates `SelectionQuickStats` accumulation and `finite_or_zero`/`finite_non_neg` from `canvas.rs`.
- **Trigger / Impact:** High maintenance burden, pan/zoom divergence, and invalid JSON intents on non-finite `TextCallout` drags.
- **Suggested Fix:** Split `canvas.rs` and `grid.rs` into focused submodules, deduplicate pan/zoom, quick-stats, and float-sanitization helpers, and guard finiteness in `normalized_rect_from_drag`.

### CB-965 — Cross-backend duplication, inconsistent error taxonomies, and minor dead code across `render`, `svg`, and `pdf`
- **Severity:** `P3`
- **Location:** `crates/render/src/rasterizer/{mod.rs:178-283, text.rs:114-118, image.rs:35-55}`, `crates/render/src/emf/{mod.rs:191-195,427, path.rs:186-187, image.rs:196-218}`, `crates/render/src/jpg.rs:15-18`, `crates/svg/src/writer/mod.rs:74-77,358-381`, `crates/pdf/src/writer/{images.rs:29-47, fonts.rs:404-416, stream.rs:307-310,869-911}`, `crates/tools/src/grid.rs:242-246`
- **Evidence:** Four hand-rolled FNV-1a 64-bit hashers (2 inside `crates/pdf`), duplicated rotated-cropped AABB, duplicated PDF fill/stroke color writers, duplicated BT.709 luminance and quad-to-cubic formulas, unused `_reserved` parameter in `EmfWriter::patch_header`, manual bg-rect check in `emf/mod.rs:191` instead of `scene.has_matching_full_bg_rect(bg)`, and `SvgError` conflating resource limits and PNG encoding errors into `InvalidScene`.
- **Trigger / Impact:** Unnecessary duplication and drift risk across export backends.
- **Suggested Fix:** Consolidate shared backend helpers (`fnv1a_64`, `write_pdf_color`, `rotated_cropped_aabb_pt`, `scene.has_matching_full_bg_rect`), drop `_reserved`, and separate resource-limit/encoding variants on `SvgError`.


### CB-966 — Redundant full-archive disk reads and ZIP parses on every guarded project/template save
- **Severity:** `P2` (downgraded from `P1` in Phase 0 triage)
- **Location:** `crates/engine/src/path_policy.rs:543-548,562-567,971-979,1048-1067,1130-1146` (`write_guarded_bytes`, `inspect_existing_native_archive_kind*`, `ensure_existing_archive_not_newer*`)
- **Evidence:** In `Workdir` mode, `write_guarded_bytes` reads the entire existing archive inside `guard_non_project_write_target_confined` (checking newer schema + ZIP), then immediately calls `ensure_existing_archive_not_newer_confined` (2nd full read). In `Unconstrained` mode, `inspect_existing_native_archive_kind` reads the file twice, `write_guarded_bytes` reads it a 3rd time, and `write_atomic_guarded` reads it a 4th time for `FileFingerprint`.
- **Trigger / Impact:** Every save over an existing `.curvebook`/`.cbtemplate` archive performs 3–4 full-file reads and repeated ZIP parses before writing.
- **Suggested Fix:** Read existing target bytes at most once per save in a single pass that validates schema version and determines `Option<ArchiveKind>`.

### CB-967 — OS-specific `O_NONBLOCK`/`O_NOFOLLOW`/`ELOOP` syscall bitmasks duplicated inside L5 `crates/engine`
- **Severity:** `P1`
- **Location:** `crates/engine/src/services/equation_library.rs:507-611` (`unix_store_open_flags`, `unix_store_open_flags_for`, `is_unix_eloop`, `read_store_bytes_no_symlink`)
- **Evidence:** Hand-rolls raw OS/arch `fcntl.h` bitmasks and `ELOOP` errno numbers in `crates/engine` even though `crates/platform/src/fs/read.rs` already implements them. Furthermore, `is_unix_eloop` (`:545`) hardcodes `40` for all Linux arches despite `unix_store_open_flags_for` handling Linux MIPS (`ELOOP == 90`) and SPARC (`ELOOP == 62`).
- **Trigger / Impact:** Violates `AGENTS.md §1` (OS shims belong in `crates/platform`), duplicates brittle kernel ABI constants, and misclassifies `ELOOP` on Linux MIPS/SPARC.
- **Suggested Fix:** Expose `read_regular_file_bytes_no_symlink_if_exists` in `curvebook_platform::fs` and delete lines 495–617 from `services/equation_library.rs`.

### CB-968 — Stringly-typed command ID allowlists for undo omission and WAL checkpointing drift from `cmd::registry()`
- **Severity:** `P1`
- **Location:** `crates/engine/src/undo.rs:248-281` (`command_may_modify_checkpoints`, `command_may_modify_image_assets`), `crates/engine/src/lib.rs:354-359` (`command_requires_wal_checkpoint`), `crates/engine/src/services/batch.rs:181-187`
- **Evidence:** `undo.rs:257` already contains a stale non-existent command ID (`"project.renameCheckpoint"`). `lib.rs:1271-1283` relies on these hardcoded string lists to `std::mem::take` checkpoints/image assets out of `self.doc` before cloning undo/rollback snapshots.
- **Trigger / Impact:** Any new or renamed command mutating checkpoints or image assets that isn't added to these string lists silently corrupts undo and error rollback.
- **Suggested Fix:** Move these properties onto declarative `Effects` bitflags on `CommandSpec` (`MODIFIES_CHECKPOINTS`, `MODIFIES_IMAGE_ASSETS`, `REQUIRES_WAL_CHECKPOINT`).

### CB-969 — Heavy `Workdir` vs `Unconstrained` duplication in `path_policy.rs` and `services/formats.rs` with drift
- **Severity:** `P2`
- **Location:** `crates/engine/src/path_policy.rs:178,540-579,626-796,981-1146,1174-1190`, `crates/engine/src/services/formats.rs:42,149-344`, `crates/engine/src/lib.rs:788`
- **Evidence:** `guard_non_project_write_target_confined` and `guard_non_project_write_target` duplicate ~60 lines; `services/formats.rs` duplicates non-policy vs `*_with_policy` wrappers across 3 functions; `has_unpacked_dir_suffix` is defined 3 times; `sanitize_path_field` duplicates `enforce_path_string`. Drift already exists: `open_merge_via_policy` under `Workdir` (`:681-684`) omits the non-directory check present in `open_project_via_policy`, returning `IoError` instead of `BadInput` for a regular file named `*.curvebook.d`.
- **Trigger / Impact:** ~400+ lines of duplicated policy dispatch with already-visible behavioral drift.
- **Suggested Fix:** Delegate non-policy functions in `services/formats.rs` to `*_with_policy(&ExternalPathPolicy::Unconstrained, ...)`, unify `guard_non_project_write_target*`, and share `has_unpacked_dir_suffix` and `enforce_path_string`.

### CB-970 — Duplicated recalculation loops and 5-site manual checkpoint/asset restoration in `dag/recalc.rs`
- **Severity:** `P2`
- **Location:** `crates/engine/src/dag/recalc.rs:52-177,372-394,646-698`, `crates/engine/src/dag/topo.rs:25-65`
- **Evidence:** `recalculate_project_scoped` duplicates the topological loop and outcome handler between fast and staged paths, and manually restores `std::mem::take`'d `doc.checkpoints`/`doc.image_assets` at 5 separate return sites (`:107,131,158,169,173`). `recompute_result_sheet` duplicates 6-field metadata preservation (`:647` vs `:686`), and `walk_origin_info_sheet_id` duplicates `dag/topo.rs::walk_origin_info_sheet_id_indexed`.
- **Trigger / Impact:** Adding any early `?` in the staged path would silently wipe `doc.checkpoints` and `doc.image_assets`.
- **Suggested Fix:** Wrap the staged path in an inner closure so restoration happens unconditionally in one place, share the loop body, and extract a `ResultSheet` metadata-preservation helper.

### CB-971 — Duplicated built-in equation formula registries across `equation_library.rs` and `methods_report/describe_regression.rs`
- **Severity:** `P2`
- **Location:** `crates/engine/src/services/equation_library.rs:870-1150`, `crates/engine/src/methods_report/describe_regression.rs:1040-1104`
- **Evidence:** `equation_library.rs` hardcodes ~130 built-in model IDs across 3 functions (including a stale `#[allow(clippy::too_many_lines)]` on the 8-line `builtin_dsl_body`), while `describe_regression.rs` maintains a second 26-model shadow table. They already diverge on `agonist_vs_response_4pl` and `one_site_competition_ligand_depletion` emits an implicit equation without `Y = ...`.
- **Trigger / Impact:** Adding or renaming built-in models in `curvebook_fit` silently degrades to generic fallback formulas unless shadow tables in `crates/engine` are updated in lockstep.
- **Suggested Fix:** Move DSL template and plain/LaTeX display formula metadata onto `curvebook_fit`'s `ParametricModel` descriptor and delete the shadow tables.

### CB-972 — Monolithic 2,561-line `services/export.rs`, 25-field `ExportOptionsSpec`, and duplicated `ResultCell` formatting
- **Severity:** `P2`
- **Location:** `crates/engine/src/services/export.rs:198-448,1912-1994`, `crates/engine/src/methods_report/results.rs:158-198`
- **Evidence:** Combines 7 export concerns in one 2.5K-line file; `ExportOptionsSpec::pdf_title` is silently repurposed as PPTX/DOCX title (`:409,438`); `format_docx_result_cell` duplicates `methods_report/results.rs::format_result_cell` while omitting `p_format.stars_at_alpha` recomputation; `result_sheet_to_docx_tabs` materializes unbounded coordinate tabs into `Vec<Vec<String>>` before byte limits run.
- **Trigger / Impact:** Misleading API (`pdf_title` controlling Word/PowerPoint), inconsistent p-value stars in DOCX tables, and memory spikes on large coordinate tabs.
- **Suggested Fix:** Split `services/export.rs` into `services/export/{mod,options,resolve,pdf,raster,tabular,ooxml}.rs`, rename `pdf_title` -> `document_title`, and share one `ResultCell` formatter.

### CB-973 — Monolithic 2,203-line `monte_carlo.rs` mixing numerical sampling, custom topo-sort, and 13-arg result builder
- **Severity:** `P2`
- **Location:** `crates/engine/src/monte_carlo.rs:133-346,820-975,1211-1331,1682-1850`
- **Evidence:** Carries 11 `#[allow(clippy::...)]` suppressions (including 13-arg `build_monte_carlo_result_sheet`), embeds a 95-line BTPE binomial sampler in L5 `crates/engine` instead of `curvebook_math`/`curvebook_stats`, re-implements Kahn's topo-sort (`topo_sort_chain`) with `ready.sort()` + `ready.remove(0)`, and clones `sim_ds` on every iteration (`:221`) even when unused after injection.
- **Trigger / Impact:** Numerical sampler lacks L0/L2 `D1` isolation, duplicated DAG sorting, and avoidable per-iteration `DataSheet` cloning.
- **Suggested Fix:** Split into `monte_carlo/{mod,resample,chain,report}.rs`, move `sample_binomial` to `curvebook_math`/`curvebook_stats`, introduce `MonteCarloSummaryInput<'a>`, and avoid unnecessary `sim_ds.clone()`.

### CB-974 — `examples.rs` clones full `ProjectDocument` into undo history on every step only to discard the `Session`
- **Severity:** `P3`
- **Location:** `crates/engine/src/examples.rs:235-313` (`build_example_session_with_mode`)
- **Evidence:** Each of the 10 example builders executes 10–25 untyped `session.execute("...", json!({...}))` calls (each cloning the document into `undo_stack`), then clones `session.document()` again into a fresh `Session::from_document(doc)` at lines 310–312.
- **Trigger / Impact:** Unnecessary allocations when opening examples and 1,477 lines of untyped JSON payloads.
- **Suggested Fix:** Add `Session::into_document(self)` or a no-undo internal builder mode using typed `EngineCommand`s, and split `examples.rs` into submodules.

### CB-975 — `services/fit_diagnostics.rs` flattens all `FitError` variants into `ErrorCode::BadInput`
- **Severity:** `P3`
- **Location:** `crates/engine/src/services/fit_diagnostics.rs:52-53` (`compare_result_vs_horizontal_line`)
- **Evidence:** `.map_err(|err| EngineError::with_code(ErrorCode::BadInput, err.to_string()))` bypasses `From<FitError> for EngineError`, collapsing `SolverFailed`, `InsufficientData`, `ResourceLimit`, and `Cancelled` into `BadInput` and dropping `details`/`remediation`.
- **Trigger / Impact:** Callers receive the wrong `ErrorCode` and lose remediation metadata on horizontal-line comparison failures.
- **Suggested Fix:** Propagate via `.map_err(EngineError::from)` / `?`.

### CB-976 — `execute_mutating_typed_with_hook` skips rollback when `res.mutated == false` and `after_commit` fails
- **Severity:** `P3`
- **Location:** `crates/engine/src/lib.rs:1352-1354` (`execute_mutating_typed_with_hook`) vs `1075-1083` (`execute_typed_checked_with_hook`)
- **Evidence:** When `res.mutated == false`, `after_commit(self, &res)?;` returns directly without invoking `restore_before(...)` (unlike the `read_only` branch at `:1075-1083`).
- **Trigger / Impact:** Inconsistent transactional rollback if a mutating-declared command updates selection or `file_path` with `mutated: false` and `after_commit` fails.
- **Suggested Fix:** Call `restore_before(...)` on `after_commit` error in the `else` branch as well.

### CB-977 — Duplicated graph/layout dependency extraction in `dag/topo.rs` (missing layout inline-hook self-cycle check)
- **Severity:** `P3`
- **Location:** `crates/engine/src/dag/topo.rs:102-177,345-392` (`check_explicit_self_cycles`, `validate_graph_spec_acyclic`, `validate_layout_spec_acyclic`)
- **Evidence:** `check_explicit_self_cycles` duplicates the sheet-reference walks of `validate_*_spec_acyclic` and omits `layout.spec.inline_hooks()`.
- **Trigger / Impact:** New sheet-reference fields on `GraphSpec`/`LayoutSpec` must be maintained in 3+ places.
- **Suggested Fix:** Share `collect_graph_spec_deps` / `collect_layout_spec_deps` (or reuse `SheetIndex::upstream_dependencies`).

### CB-978 — `table.importPrism`, `table.importPzfx`, and `table.importXlsx` (`merge: false`) replace `session.doc` without clearing `file_path` or `authorized_external_link_paths`
- **Severity:** `P1`
- **Location:** `crates/engine/src/cmd/table/import.rs:1176-1179,1232-1235,1506-1512` (`finish_project_import_report`, the `.prism` import-with-params entry point, `exec_import_xlsx`)
- **Evidence:** When `merge` is `false`, all three replace `session.doc` without calling `clear_authorized_external_link_paths()` or `set_file_path(None, false)` (unlike `project.new`, `project.open`, and `project.instantiateTemplate`).
- **Trigger / Impact:** Importing a `.prism`/`.pzfx`/`.xlsx` file while another `.curvebook` project is open leaves `session.file_path()` pointing to the prior project, so a subsequent Save silently overwrites the prior project; previously authorized external-link paths also carry over to the imported untrusted document.
- **Suggested Fix:** Route all three through a shared `replace_session_document` helper that clears `file_path` and `authorized_external_link_paths`, checks cell budget, and runs `normalize_loaded_document`.

### CB-979 — `table.exportCsv` bypasses `MAX_MCP_INLINE_RETURN_BYTES` and silently discards tidy-CSV warnings
- **Severity:** `P1`
- **Location:** `crates/engine/src/cmd/table/cells.rs:878-903` (`exec_export_csv`)
- **Evidence:** Drops `.1` (warnings) from `try_export_result_sheet_tidy_csv_with_warnings_and_neutralization` (`:893`) and unconditionally returns full `csv_text` inline in JSON even when `path` is provided, without calling `check_mcp_inline_return_budget`.
- **Trigger / Impact:** `Caller::Mcp` calls on large tables bypass the 6 MiB `MAX_MCP_INLINE_RETURN_BYTES` ceiling, and ResultSheet tidy-CSV warnings are lost.
- **Suggested Fix:** Add `return_bytes: Option<bool>` (defaulting to `p.path.is_none()`), enforce `check_mcp_inline_return_budget`, and attach warnings to `CommandOutcome::warnings`.

### CB-980 — Sheet creation/duplication/extraction undercounts project cell budget by ignoring `ResultSheet::analyzable_data`
- **Severity:** `P1`
- **Location:** `crates/engine/src/cmd/sheet/create_delete.rs:170-172,430`, `crates/engine/src/cmd/sheet/clone_family.rs:68,356`, `crates/engine/src/cmd/sheet/order_extract.rs:333` (`document_used_cells`)
- **Evidence:** `document_used_cells` only sums `doc.data_sheets`, ignoring `result_sheets[*].analyzable_data` (counted by `ProjectDocument::total_allocated_cells()`).
- **Trigger / Impact:** Projects with large transform/normalize result tables can exceed `MAX_PROJECT_CELLS` via `sheet.createData`/`duplicate`/`duplicateFamily`/`clonePipeline`/`extractResultTab`, producing a document that later fails `validate_project_document` on save.
- **Suggested Fix:** Delete `document_used_cells` and call `doc.total_allocated_cells()?`.

### CB-981 — `table.insertRows` evaluates calculated variables against `doc.info_sheets.first()` instead of `ds.info_sheet_id`
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/table/structure.rs:456,495,790-793,1249`, `crates/engine/src/cmd/table/multivariate.rs:497,655`
- **Evidence:** `exec_insert_rows` unconditionally uses `doc.info_sheets.first().cloned()`, ignoring `ds.info_sheet_id`; `exec_duplicate_column` uses `ds.info_sheet_id` with fallback to `first()`; `exec_sort_rows` and `multivariate.rs` use only `ds.info_sheet_id`; `structure.rs` also calls non-cancellable formula evaluation.
- **Trigger / Impact:** Inserting rows into a `MultipleVariables` sheet paired with a non-first `InfoSheet` evaluates info-constant formulas against the wrong `InfoSheet`.
- **Suggested Fix:** Extract a single `resolve_info_sheet_for_data_sheet(doc, ds)` helper in `helpers.rs` and use `evaluate_data_sheet_calculated_variables_cancellable` across all four handlers.

### CB-982 — `table.pasteLink` reads external delimited files from disk twice (double I/O and TOCTOU)
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/table/import.rs:89,333-339,360-362` (`build_paste_link_spec`, `exec_paste_link`, `resolve_initial_link_source_payload`)
- **Evidence:** `build_paste_link_spec` reads the full file via `policy.read_delimited_text_file` to infer delimiter/decimal and discards the buffer, then `exec_paste_link` reads the exact same file from disk a second time.
- **Trigger / Impact:** Doubles disk I/O and allocation for large CSV/TSV files and introduces a TOCTOU window between dialect inference and ingestion.
- **Suggested Fix:** Return `(ImportLinkSpec, Option<OwnedSourcePayload>)` from `build_paste_link_spec` and pass the already-read buffer into `run_import_pipeline`.

### CB-983 — Warning-dropping `recalculate_dirty_with_links` wrapper hides link warnings and failed dependent analyses across 7 call sites
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/project.rs:33,93-101` (`recalculate_dirty_with_links`), `sheet/create_delete.rs:606,1016`, `sheet/clone_family.rs:88,411`, `table/import.rs:1271`, `table/simulate.rs:196,603`
- **Evidence:** Despite `RecalcSummary` being `#[must_use]`, `recalculate_dirty_with_links` drops `link_warnings`, and 4 call sites (`let _ = ...`) also drop `failed_result_sheets`.
- **Trigger / Impact:** Dependent analysis failures and link-refresh warnings triggered by sheet/import/simulate commands are silently swallowed.
- **Suggested Fix:** Remove `recalculate_dirty_with_links` and route all callers through `recalculate_dirty_with_links_and_warnings`, propagating warnings and `failed_result_sheets`.

### CB-984 — `table.setCell` fast path returns a different JSON payload schema than the general path
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/table/cells.rs:192-205,228-252,294-303` (`fast_set_cell_outcome`, `exec_set_cell`)
- **Evidence:** `fast_set_cell_outcome` omits `failed_count` and `failed_result_sheets` that `exec_set_cell` includes on the general path.
- **Trigger / Impact:** Automation/MCP callers parsing `table.setCell` responses see inconsistent schemas depending on internal fast-path eligibility.
- **Suggested Fix:** Include `"failed_count": 0_usize, "failed_result_sheets": []` in `fast_set_cell_outcome` (or construct via `TableRecalcOutcome::default()`).

### CB-985 — Hand-rolled leap-year calendar math and duplicated UTC timestamp validation in `cmd/project.rs`
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/project.rs:105-123,1052-1119,1163-1179`, `crates/engine/src/cmd/table/exclude_clear.rs:259-269`
- **Evidence:** `is_valid_iso8601_utc_timestamp` (`project.rs:1077-1089`) hand-rolls Gregorian leap-year/month-day math (conflicting with `AGENTS.md §1`), `exec_project_create_checkpoint` duplicates `resolve_optional_merged_at`, and `exec_exclude_cells_with_reason` skips ISO-8601 format validation on `timestamp_utc`.
- **Trigger / Impact:** Policy violation and inconsistent UTC timestamp validation across commands.
- **Suggested Fix:** Consolidate optional UTC timestamp resolution across `project.merge`, `project.createCheckpoint`, and `table.excludeCellsWithReason` without hand-rolled leap-year calendar math in `crates/engine`.

### CB-986 — Monolithic `cmd/{table/import.rs, project.rs, helpers.rs}` with `too_many_arguments` and unnecessary `GraphSpec` cloning
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/table/import.rs:675` (2,373L), `crates/engine/src/cmd/project.rs` (1,541L), `crates/engine/src/cmd/helpers.rs:726-1052` (1,314L; `gs.spec.clone()` at `:918`)
- **Evidence:** `table/import.rs` packs 7 import commands and a 9-arg `too_many_arguments` helper; `project.rs` mixes merge, I/O, `.pzfx`/`.prism` export, recalculation, and checkpoints; `helpers.rs` houses 325 lines of graph point-override logic that deep-clones `GraphSpec` at `:918` to avoid split-borrowing.
- **Trigger / Impact:** High maintenance friction and avoidable `GraphSpec` clones when pruning point overrides.
- **Suggested Fix:** Split `table/import.rs` and `project.rs` into submodules, group `import_into_existing_sheet` args into a struct, move point-override helpers into `cmd/graph/`, and split-borrow `gs.spec` fields.

### CB-987 — Shadow schema structs (`ImportFilterSchema` vs `FilterObj`), manual JSON style parsing, and double schema validation in `cmd/`
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/table/schema.rs:312-327,405-434`, `crates/engine/src/cmd/edit.rs:70-71,80-149`, `crates/engine/src/cmd/image.rs:28-65,178-227`, `crates/engine/src/cmd/project.rs:877,888`
- **Evidence:** `#[allow(dead_code)] ImportFilterSchema` duplicates all 12 fields of `FilterObj` and already drifts on `decimate_every_k: 0`; `edit.rs` hand-parses 9 style keys in `parse_embedded_table_style`; `image.rs` rebuilds schemas and calls `parse_params` a second time on already-validated `Value`s; `project.rs:877` has a redundant `#[allow(dead_code)]`.
- **Trigger / Impact:** Schema/deserializer drift and redundant runtime schema generation.
- **Suggested Fix:** Merge `ImportFilterSchema` + `FilterObj` into one `#[derive(Deserialize, JsonSchema)]` struct, use typed structs directly in `edit.rs` and `image.rs`, and remove the stale `#[allow(dead_code)]`.

### CB-988 — Duplicated unique-sheet-ID generators, redundant `HashMap -> BTreeMap` remap wrappers, and inconsistent `path`+`bytes_base64` handling
- **Severity:** `P3`
- **Location:** `crates/engine/src/cmd/helpers.rs:137-165,553-574,697-700`, `crates/engine/src/cmd/sheet/create_delete.rs:23-47`, `crates/engine/src/cmd/project.rs:185-199,568-585,641-655,831-941`, `crates/engine/src/cmd/table/simulate.rs:214-224`
- **Evidence:** Four separate unique-sheet-ID generators (`table/simulate.rs` returns `Conflict` instead of `AlreadyExists`); 4 remap wrappers in `helpers.rs` copy `&HashMap` into a fresh `BTreeMap` on every call; `exec_project_export_pzfx` and its `.prism` sibling duplicate export boilerplate; `project.rs` silently prefers `path` when both `path` and `bytes_base64` are supplied (unlike `image.rs:107-113`).
- **Trigger / Impact:** Inconsistent error codes, redundant allocations during cloning, and silent parameter ignoring.
- **Suggested Fix:** Consolidate unique-ID allocation on `ErrorCode::AlreadyExists`, use `BTreeMap` directly in `clone_family.rs`, share a `.pzfx`/`.prism` export helper, and reject mutually exclusive `path` + `bytes_base64`.

### CB-989 — Raw `AnalysisSpec` creation bypasses semantic validation rules that only live in `apply_*_overrides`
- **Severity:** `P1`
- **Location:** `crates/engine/src/cmd/analysis/mod.rs:903-984,1025-1049`, `crates/engine/src/cmd/analysis/descriptive.rs:512-598,689-731`, `crates/engine/src/cmd/analysis/regression_fit.rs:643-741,1131-1138,1208-1235,1271-1273`
- **Evidence:** When a caller passes a raw `spec: { ... }`, `build_analysis_spec` skips `apply_*_overrides` and runs only `validate_*_spec_semantics`. Rules for `PValueStack.threshold`, `PowerAnalysis.{info_sheet_id, assumed_true_effect*}`, `LinearRegression.{fixed_point, deming_error}`, `Transform.{every_k_rows, sample_size, row_count, replicates}`, and `NonlinearRegression.max_iters >= 1` live only in `apply_*_overrides`.
- **Trigger / Impact:** Raw `spec` payloads with `max_iters: 0`, `every_k_rows: 0`, `threshold: 2.0`, or invalid `info_sheet_id` bypass validation and commit invalid `AnalysisSpec`s.
- **Suggested Fix:** Move all post-construction semantic checks into `validate_*_spec_semantics` and remove the duplicates from `apply_*_overrides`.

### CB-990 — `graph.linkAxes` with `manual_limits` mutates `segments[0]` on broken axes without validating `GraphSpec`
- **Severity:** `P1`
- **Location:** `crates/engine/src/cmd/graph/runners.rs:1574-1582,1661-1670` (`exec_graph_link_axes`)
- **Evidence:** Writes `seg.min = Some(lo); seg.max = Some(hi)` directly to `segments.first_mut()` without checking `segments.len() == 1` (unlike `sync_linked_axis_after_edit:1491`) and without calling `g.spec.validate()`.
- **Trigger / Impact:** Linking graphs with broken axes and `manual_limits` where `hi >= segments[1].min` commits an invalid `GraphSpec` (`InvalidAxisSegmentOrder`) that fails subsequent commands or save/reload.
- **Suggested Fix:** Reject `manual_limits` when `segments.len() != 1` with `bad_input_ptr("/manual_limits", ...)` and validate every mutated member `GraphSpec` before committing.

### CB-991 — `graph.formatSelectedPoints` silently treats arbitrary unknown `mode` strings as `"merge"`
- **Severity:** `P1`
- **Location:** `crates/engine/src/cmd/graph/runners.rs:444-500` (`exec_graph_format_selected_points`)
- **Evidence:** Compares `mode` only against `"clear"` and `"replace"`; any other string (e.g. `"delete"`, `"remove"`, `"reset"`) falls through into `"merge"` without error.
- **Trigger / Impact:** Misspelled or unsupported `mode` values silently mutate `point_overrides` instead of returning `BadInput` at `/mode`.
- **Suggested Fix:** Parse `params.mode` into a closed `PointFormatMode { Merge, Replace, Clear }` enum rejecting unknown values with `bad_input_ptr("/mode", ...)`.

### CB-992 — `layout.create` and `layout.setSpec` silently ignore unknown JSON fields due to `#[serde(flatten)]`
- **Severity:** `Disproven` (was `P1`) — mitigated upstream by `parse_params` / `additionalProperties: false`
- **Location:** `crates/engine/src/cmd/layout.rs:42-133` (`LayoutSpecFieldsParams`, `LayoutCreateParams`, `LayoutSetSpecParams`)
- **Evidence:** Unlike the other 8 params structs in `layout.rs`, these three omit `#[serde(deny_unknown_fields)]` because of `#[serde(flatten)]`.
- **Trigger / Impact:** Misspelled shorthand keys on `layout.create`/`layout.setSpec` are silently dropped instead of returning `BadInput`.
- **Suggested Fix:** Either capture extra keys in `#[serde(flatten)] extra: Map<String, Value>` and reject non-empty `extra`, or share fields via a small macro with `#[serde(deny_unknown_fields)]`.

### CB-993 — `apply_graph_preset_inner` updates `histogram.cumulative` without synchronizing `histogram.output_mode`
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/graph_presets.rs:826-834` (`apply_graph_preset_inner`)
- **Evidence:** Sets `spec.histogram.cumulative = cum` without calling `spec.histogram.output_mode = spec.histogram.output_mode.with_cumulative(cum)` (unlike `annotation_patch.rs:474-486`).
- **Trigger / Impact:** Switching a histogram to `hist.cumulative` or `histogram_cumulative: true` leaves `cumulative` and `output_mode` out of sync.
- **Suggested Fix:** Synchronize `spec.histogram.output_mode = spec.histogram.output_mode.with_cumulative(cum);` in `apply_graph_preset_inner`.

### CB-994 — `layout.removePanel` leaves dangling panel IDs in `keep_own_axis_label_panel_ids`
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/layout.rs:556-558,945-950` (`exec_layout_add_panel`, `exec_layout_remove_panel`)
- **Evidence:** `exec_layout_remove_panel` removes the item from `candidate_spec.items` without pruning `removed_id` from `keep_own_axis_label_panel_ids`.
- **Trigger / Impact:** Removing an opted-out panel leaves stale IDs that a newly added panel with a recycled `panel-N` ID silently inherits.
- **Suggested Fix:** Add `candidate_spec.keep_own_axis_label_panel_ids.retain(|pid| pid != &removed_id);` in `exec_layout_remove_panel`.

### CB-995 — `graph.unlinkAxes` reports `mutated: true` on no-ops; `layout.addPanel` skips `margin_pt`/`gutter_pt` validation
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/graph/runners.rs:1732-1736` (`exec_graph_unlink_axes`), `crates/engine/src/cmd/layout.rs:166-172,1182-1183` (`resolve_panel_bounds`)
- **Evidence:** `exec_graph_unlink_axes` always returns `CommandOutcome::mutated(...)` even when `removed_count == 0`. `resolve_panel_bounds` uses `margin_pt`/`gutter_pt` without checking `is_finite() && >= 0.0` despite `#[schemars(range(min = 0.0))]`.
- **Trigger / Impact:** No-op unlinks push spurious undo entries and mark sessions dirty; negative/non-finite margins produce off-page or `NaN` panel bounds.
- **Suggested Fix:** Set `mutated: removed_count > 0` in `exec_graph_unlink_axes` and validate `margin_pt`/`gutter_pt` in `resolve_panel_bounds`.

### CB-996 — Brittle global string allowlists and JSON round-trip patching in `cmd/analysis/mod.rs`
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/analysis/mod.rs:300-330,713-728,1543-1938` (`patch_analysis_kind_fields` and 5 global key tables)
- **Evidence:** ~270 lines of global flat string tables shared across every `AnalysisKind` variant have already required ad-hoc `&& !matches!(kind, ...)` collision carve-outs (`:1907-1911,1923`), silently ignore `null` for unlisted non-nullable keys (`:1917`), and serialize/deserialize the entire `AnalysisKind` through JSON on every patch.
- **Trigger / Impact:** High lockstep maintenance cost and silent `null`-swallowing / cross-variant collision bugs.
- **Suggested Fix:** Replace global flat string lists with per-variant metadata or typed per-family patch structs and reject `null` on non-nullable fields consistently.

### CB-997 — Verbatim duplication across `cmd/layout.rs`, `cmd/graph/runners.rs`, and `cmd/analysis/descriptive.rs`
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/layout.rs:407-950,1256-1270,1469-1595`, `crates/engine/src/cmd/graph/runners.rs:202-230`, `crates/engine/src/cmd/graph/annotation_patch.rs:490-501`, `crates/engine/src/cmd/analysis/descriptive.rs:298-308,334-345`
- **Evidence:** Panel selector resolution is duplicated 3× in `layout.rs` (with `NotFound` vs `BadInput` drift in `layout.updateImage`); clone-mutate-validate-commit is repeated 8× without `mutate_layout_sheet`; `is_default_frequency_y_title` is duplicated verbatim; histogram graph init is duplicated 3×; `parse_u8_count` and inline alphanumeric lowercasing duplicate `cmd/analysis` helpers.
- **Trigger / Impact:** Error-semantics drift and unnecessary boilerplate across layout/graph/analysis commands.
- **Suggested Fix:** Extract `resolve_layout_panel_index`, `mutate_layout_sheet`, `configure_histogram_from_frequency_spec`, and share `is_default_frequency_y_title`, `norm_alnum_lower`, and `parse_u64_json_value`.

### CB-998 — Dead no-op `band_log_spacing`, stale `#[allow(dead_code)]`, and redundant lookups in `cmd/{analysis,layout}`
- **Severity:** `P3`
- **Location:** `crates/engine/src/cmd/analysis/regression_fit.rs:933,1270`, `crates/engine/src/cmd/analysis/mod.rs:597-598,683-684,906,1552`, `crates/engine/src/cmd/analysis/descriptive.rs:139-141`, `crates/engine/src/cmd/layout.rs:682-687,704-706`
- **Evidence:** `band_log_spacing` is parsed and immediately discarded (`let _ = ...`); `StatsPvalueStackParams` has a stale `#[allow(dead_code)]`; `exec_analysis_update_params` resolves `source_sheet_id` twice; `try_raw_analysis_spec` takes unused `_combined`; `layout_item_id` duplicates `item.id()`.
- **Trigger / Impact:** Silent no-op parameter and minor dead/redundant code.
- **Suggested Fix:** Wire or remove `band_log_spacing`, delete stale `#[allow(dead_code)]`, `_combined`, duplicate lookup, and `layout_item_id`, and reuse `layout_item_bounds_ref`.

### CB-999 — Monolithic `cmd/{analysis,graph,layout}` files (1,709–1,996 LOC) and 9-arg `persist_mv_km_defaults`
- **Severity:** `P3`
- **Location:** `crates/engine/src/cmd/analysis/mod.rs` (1,996L), `crates/engine/src/cmd/graph/runners.rs` (1,841L), `crates/engine/src/cmd/analysis/regression_fit.rs` (1,808L), `crates/engine/src/cmd/layout.rs` (1,709L), `crates/engine/src/cmd/analysis/survival_multivariate.rs:130-141`
- **Evidence:** Four files exceed 1,700 LOC mixing schemas, runners, parsers, and diagnostics; `persist_mv_km_defaults` suppresses `too_many_arguments` by unpacking 7 fields of `SurvivalAnalysisSpec::KaplanMeier` into 9 args.
- **Trigger / Impact:** High cognitive load and merge-conflict hotspots.
- **Suggested Fix:** Pass `&mut SurvivalAnalysisSpec` to `persist_mv_km_defaults` and split the 4 large files into focused submodules.

### CB-1000 — Minor validation and error-message drift in `cmd/analysis/compare_groups.rs`
- **Severity:** `P3`
- **Location:** `crates/engine/src/cmd/analysis/compare_groups.rs:176-178,527-531,633-635,697-718`
- **Evidence:** `parse_opt_expected_proportions` accepts `>= 0.0` while `validate_contingency_spec_semantics` rejects `<= 0.0`; duplicated `control_column` error text omits `Scheffe` at `:177` while listing it at `:634`.
- **Trigger / Impact:** Conflicting validation messages and inaccurate supported-method list.
- **Suggested Fix:** Align `parse_opt_expected_proportions` with `> 0.0` and share one constant for the `control_column` supported-methods message.


### CB-1001 — Modal input gate in `interaction.rs` ignores non-`CanvasDialog` modals
- **Severity:** `P1`
- **Location:** `crates/ui-egui/src/interaction.rs:1387,1679` (`handle_text_input`, `handle_key_down`)
- **Evidence:** Both functions compute `let modal_open = app.canvas_dialogs.active_dialog != ActiveDialog::None;` instead of calling `app.has_open_modal()` (`lib.rs:1023-1078`), which covers all 11 `ActiveModalKind` layers (`Preferences`, `FindReplace`, `UnsavedChanges`, `ImportWizard`, `ManageVariables`, `TransformModal`, etc.).
- **Trigger / Impact:** When any non-`CanvasDialog` modal is open, workspace shortcuts (`Cmd+E`, `Cmd+C`, `Delete`, arrow navigation, inline typing) can fire behind the blocking modal.
- **Suggested Fix:** Replace `app.canvas_dialogs.active_dialog != ActiveDialog::None` with `app.has_open_modal()` and route Escape/blocking via `app.active_modal_kind()`.

### CB-1002 — Divergent `sheet.select` split-pane sync and post-command bookkeeping across 7 `UiApp::execute_*` methods
- **Severity:** `P1`
- **Location:** `crates/ui-egui/src/lib.rs:710-723,1353-1411,1427-1450,1499-1514,1852-1874` (`finish_ui_command_execution`, `execute_control_command`, `execute_session_*`, `execute_*_with_journal`)
- **Evidence:** `finish_ui_command_execution` passes `None` to `sync_split_after_sheet_select(None)`, dropping `prev_active`, whereas `execute_control_command` captures `prev_active` before execution and passes it — while bypassing `finish_ui_command_execution` and skipping `surface_figure_export_warnings`, `surface_pzfx_export_status`, and `surface_analysis_failure_status`.
- **Trigger / Impact:** Split-pane focus differs between UI and control-driven `sheet.select`; figure-export and analysis notices are dropped on control-driven runs.
- **Suggested Fix:** Capture `prev_active` in one unified private `execute_session_inner` helper and route all 7 methods through it and `finish_ui_command_execution`.

### CB-1003 — Full `ProjectDocument` deep-clones on 29 hot UI/intent paths instead of disjoint field borrows
- **Severity:** `P1`
- **Location:** `crates/ui-egui/src/lib.rs:1415,1443,1509`, `crates/ui-egui/src/interaction.rs:1361,1615-1619,1704`, `crates/ui-egui/src/egui_shell/intents/executors/workspace.rs:58,70,94,114,138`, `modals.rs:501,505,513,519,530`, `executors.rs:60,63,88`, `intents/mod.rs:1152,1155`, `find_replace.rs:38,46`, `shell_commands.rs:193,296,347,371`, `inspect_bridge/input.rs:1535`
- **Evidence:** 29 hot interactive sites call `app.session.document().clone()` / `app.document().clone()` solely to pass `&doc` while mutating a disjoint field (`app.split`, `app.grid`, `app.nav`, `app.canvas_dialogs`). `finish_engine_intent_side_effects` (`executors.rs:59-64`) also duplicates `sync_split_after_sheet_select` / `sync_pin_invariants` already run in `finish_ui_command_execution` (cloning twice on `sheet.select`/`sheet.delete`).
- **Trigger / Impact:** Every formula-bar keystroke, gallery search keystroke, `Cmd+E` exclusion, and sheet selection/deletion deep-clones the entire project document.
- **Suggested Fix:** Borrow `let doc = app.session.document();` directly alongside `&mut app.<disjoint_field>` and deduplicate `finish_engine_intent_side_effects` vs `finish_ui_command_execution`.

### CB-1004 — `sync_info_notes_text_field` dispatches an engine command per keystroke and swallows errors
- **Severity:** `P1`
- **Location:** `crates/ui-egui/src/interaction.rs:1033-1041` (`sync_info_notes_text_field`)
- **Evidence:** Invoked on every `TextInput`, `Backspace`, or `Delete` event in info-sheet notes textboxes, immediately calling `let _ = app.execute_command("info.setNotes", ...)`.
- **Trigger / Impact:** Typing 100 characters creates 100 undo entries, 100 `sync_views()` passes, and silently drops any `EngineError`.
- **Suggested Fix:** Buffer edits in `text_field_buffers`, commit `info.setNotes` on blur/Enter/save (or debounce/coalesce), and surface errors via `canvas_dialogs.publish_notice`.

### CB-1005 — Per-frame uncached Command Palette and inline search rebuilds (up to 3×/frame)
- **Severity:** `P1`
- **Location:** `crates/ui-egui/src/egui_shell/command_palette.rs:116-155,214-294` (`curated_menu_labels`, `filter_palette_commands`, `render_command_palette`), `crates/ui-egui/src/egui_shell/top_chrome/right_group.rs:291-304` (`consume_inline_search_keys`)
- **Evidence:** Every frame the command palette is open, `query_unified` rebuilds the entire `curated_menu_bar(app)` tree into a fresh `HashMap`, clones `app.canvas_dialogs.command_palette`, runs `sync_shortcuts`, and fuzzy-ranks everything — up to 3× in one frame if ghost text, query edit, or scope pill activates. `consume_inline_search_keys` likewise re-runs `query_unified` every frame while focused.
- **Trigger / Impact:** Heavy per-frame CPU and allocation churn whenever the command palette or inline search is open.
- **Suggested Fix:** Cache `curated_menu_labels` and `query_unified` results keyed by `(query, doc_mutation_seq, active_sheet_id, locale, recents_len)`.

### CB-1006 — Mutating command `ui.graph.updateFigureStyle` is misclassified as read-only
- **Severity:** `P1`
- **Location:** `crates/ui-egui/src/control_io/host_routing.rs:167` (`is_read_only_ui_command`), `crates/ui-egui/src/control_io/ui_commands.rs:54-65` (`lookup_ui_command_handler`)
- **Evidence:** `is_read_only_ui_command` includes `"ui.graph.updateFigureStyle"`, causing `is_command_read_only` to return `true`, even though `lookup_ui_command_handler` executes `graph.updateFigureStyle` and mutates `ProjectDocument`.
- **Trigger / Impact:** Policy, batch, or host guards classify a document-mutating command as read-only.
- **Suggested Fix:** Remove `"ui.graph.updateFigureStyle"` from `is_read_only_ui_command` and add a regression test.

### CB-1007 — `active_dialog_fingerprint` omits `ImportDataPreview`/`ImportReshape` state and allocates `Debug` strings every frame
- **Severity:** `P1`
- **Location:** `crates/ui-egui/src/dialogs_canvas/mod.rs:193-202,493-545` (`active_dialog_fingerprint`), `crates/ui-egui/src/egui_shell/inspect_bridge/mod.rs:205-231`
- **Evidence:** `ImportDataPreview` and `ImportReshape` return `true` from `allows_clean_backdrop_dismiss()`, yet `active_dialog_fingerprint` places both in the empty no-op arm (`:536-537`) because their draft state lives on `app.grid.import` / `import_reshape`. For all other dialogs, it calls `format!("{:?}", ...)` into a fresh heap `String` on every frame.
- **Trigger / Impact:** Edits in Import Data Preview or Import Reshape are silently discarded on outside backdrop click; large modals incur per-frame `Debug` string allocations.
- **Suggested Fix:** Include `app.grid.import` / `import_reshape` revision state in the fingerprint, and hash via a zero-allocation `fmt::Write` adapter or per-dialog revision counters.

### CB-1008 — Duplicate `is_batch_readonly_step` allowlist skips atomic rollback snapshots for UI-mutating and path-writing steps
- **Severity:** `P1`
- **Location:** `crates/ui-egui/src/control_io/dispatch.rs:309-327,666-673` (`is_batch_readonly_step`, `handle_command_batch`)
- **Evidence:** `is_batch_readonly_step` duplicates `host_routing::is_command_read_only` and unconditionally marks `ui.result.inspectDiagnostics`, `doc.export`, `render.pdf`, and `table.exportCsv` as read-only without checking params, skipping `rollback.baseline_session` / `rollback.ui_shell` snapshots in `atomic: true` batches.
- **Trigger / Impact:** If step 0 is `ui.result.inspectDiagnostics` (mutating inspector UI state) and step 1 fails, `ui_shell` was never snapshotted and partial UI mutations are not rolled back; path-writing exports also diverge from `host_routing`.
- **Suggested Fix:** Remove `is_batch_readonly_step` and gate rollback snapshots via `host_routing::is_command_read_only(&cmd_id, Some(&cmd_params))` (excluding UI-mutating commands from skipping `ui_shell` snapshots).

### CB-1009 — `UiApp` (33 fields) manually duplicated in `UiShellSnapshot` (26 fields) with cache-clearing drift
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/lib.rs:255-282,397-431,542-629,1744-1778` (`UiShellSnapshot`, `UiApp`, `snapshot_ui_shell`, `restore_ui_shell`, `replace_session_preserving_policies`)
- **Evidence:** `UiShellSnapshot` manually mirrors 26 fields of `UiApp`; `restore_ui_shell` clears `headless_egui` but not `screenshot_egui`, and `replace_session_preserving_policies` clears neither.
- **Trigger / Impact:** Stale offscreen egui/screenshot caches survive rollbacks and session replacements; adding any `UiApp` field requires 4–5 manual lockstep edits.
- **Suggested Fix:** Embed a single `UiShellState` struct inside `UiApp` so snapshot/restore is a single clone/assignment, and centralize `clear_offscreen_caches()`.

### CB-1010 — `evaluate_edit_params_widget` eagerly scans RM table blocks on every widget evaluation
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/modal_predicates.rs:126-174,1120` (`evaluate_edit_params_widget`, `is_reml_mixed_effects_active`)
- **Evidence:** Line 1120 unconditionally computes `is_reml_mixed_effects_active(edit, doc)` (allocating a `Vec<usize>` and scanning all rows of the source `DataSheet`) before branching on `widget_id`, even for unrelated widgets.
- **Trigger / Impact:** Repeated `O(rows * cols)` scans and allocations per widget per frame on large repeated-measures tables.
- **Suggested Fix:** Compute `reml_active` lazily only inside sphericity/post-hoc branches (or cache once per frame/dialog revision).

### CB-1011 — `handle_key_down` resolves the same shortcut candidate up to 5 times per loop iteration
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/interaction.rs:1787-1840` (`handle_key_down`)
- **Evidence:** Calls `resolve_result_sheet_for_shortcut` inside the loop and calls `app.shortcuts.handle_key_combo_for_context` up to 5 times (`:1791,1796,1804,1810,1829`) for the exact same candidate.
- **Trigger / Impact:** Redundant string normalization/registry scans on every keypress and fragile repeated conditions.
- **Suggested Fix:** Hoist `on_result_sheet` above the loop, resolve `matched` once per candidate, and `match matched.command_id.as_str()`.

### CB-1012 — `with_screenshot_output` drops warm `ScreenshotEguiCache` on errors and clobbers `egui_views`; `inspect_egui_shell_snapshot` rebuilds `egui::Context` every call
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/headless_render.rs:107-133,148-228` (`inspect_egui_shell_snapshot`, `with_screenshot_output`)
- **Evidence:** `with_screenshot_output` takes `self.screenshot_egui` at `:148` and drops it if `render_fn(...)?` at `:218` returns `Err`; `:215` overwrites all of `self.egui_views` after `run_settled_egui_on_ctx` commits settled intents. `inspect_egui_shell_snapshot` constructs and drops a fresh `egui::Context::default()` on every call instead of reusing `self.headless_egui`.
- **Trigger / Impact:** Cold font/texture rebuilds after any failed screenshot crop, lost `egui_views` updates on settlement, and per-call `egui::Context` churn on `ui.inspect`.
- **Suggested Fix:** Restore `cache` into `self.screenshot_egui` before propagating `Err`, restore only screenshot-specific flags on `egui_views`, and reuse `self.headless_egui` in `inspect_egui_shell_snapshot`.

### CB-1013 — Inaccurate `read_only` metadata, wrong frozen-sheet disabled reason, and duplicated lockstep tables in `menus/tooltips.rs`
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/menus/tooltips.rs:103-118,185-311,464-568`
- **Evidence:** Line 197 marks mutating UI commands (`ui.table.clear`, `ui.info.removeConstant`, `ui.layout.bringToFront`, `ui.graph.updateFigureStyle`, `ui.canvas.applyPreset`, etc.) as `read_only: true`. Line 521 reports `"tooltip.disabled.need_sheet"` for `"sheet.delete"` even when disabled because `ds.frozen == true`. `sort_rows_disabled_reason_*` is duplicated twice, and `ui_command_menu_info` (108 lines) is a separate lockstep match over `UI_COMMANDS` scanned linearly per menu item.
- **Trigger / Impact:** Wrong `read_only` metadata, misleading disabled tooltip on frozen sheets, and 4-way lockstep table maintenance.
- **Suggested Fix:** Move `menu_key`, `menu_path`, and `read_only` onto `UiCommandSpec`, check `ds.frozen` for `"sheet.delete"`, unify `sort_rows_disabled_reason`, and index `UI_COMMANDS` via `OnceLock<HashMap>` or binary search.

### CB-1014 — Monolithic stringly-typed widget/predicate dispatch in `interaction.rs` and `modal_predicates.rs`
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/interaction.rs:25-72,829-1450` (2,251L), `crates/ui-egui/src/modal_predicates.rs:203,268,1039-1076,1249-1341` (1,748L)
- **Evidence:** `interaction.rs` maintains 7 separate textbox widget-ID matchers with duplicate entries already creeping in (`:1425-1436`); `modal_predicates.rs` duplicates a 20-variant `MultiplicityMethod` parser twice (`:1265-1336`), duplicates bootstrap CI validation (`:1039-1076`), and passes an unused `control_col` parameter to `apply_r2_gaussian_toggle`.
- **Trigger / Impact:** High defect surface when adding/renaming widget IDs or multiplicity methods.
- **Suggested Fix:** Split `interaction.rs` into submodules backed by a declarative widget-field table, unify `MultiplicityMethod` lookup and `validate_bootstrap_ci`, and remove unused `control_col`.

### CB-1015 — ~460 lines of dead legacy toolbar fit solvers in `egui_shell/top_bar_fit.rs`
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/top_bar_fit.rs:12-89,172-479` (`fit_right_group`, `fit_unified_toolbar`, `fit_unified_toolbar_with_gallery`)
- **Evidence:** Zero production callers anywhere in `crates/` or `apps/`; live chrome uses `fit_captioned_toolbar_band` and `specimen.rs` uses `fit_ranked_toolbar`.
- **Trigger / Impact:** ~460 production lines (+ ~200 test lines) of superseded dead code.
- **Suggested Fix:** Delete `fit_right_group`, `fit_unified_toolbar*`, and their dead helper types/tests.

### CB-1016 — Unreachable vestigial `kind_menu` code and duplicate per-frame `summarize_sheet_links` in `status_footer.rs`
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/status_footer.rs:603,636,659,832-841,1292,1322-1367,1475,1658-1659,1708,2222-2269,2531,2570`
- **Evidence:** `render_footer_navigation_cluster` unconditionally sets `kind_menu_open = false; kind_menu_anchor = None;` and `solve_footer_collapse_state` hardcodes `collapse_kind_buttons: true`, leaving ~110 lines of `FooterKindDef`/popover code unreachable. `render_status_footer` also calls `summarize_sheet_links` at `:2531` just for `.is_some()` and then `render_footer_navigation_cluster` calls it again at `:1708`.
- **Trigger / Impact:** Dead state/popover code in a 2,918-line file and redundant per-frame link-region scanning.
- **Suggested Fix:** Remove dead `kind_menu` code and compute `summarize_sheet_links` once per frame in `render_status_footer`.

### CB-1017 — Monolithic 916-line `collect_captioned_groups` with dead `params_btn` allocation and 35+ unlocalized English labels
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/top_chrome/tier2_groups.rs:75-122,208-1123` (`quick_analysis_shortcuts_for_sheet`, `collect_captioned_groups`)
- **Evidence:** 916-line function constructs `params_btn` at `:429-432` every frame and immediately discards it at `:465` (`let _ = params_btn;`), and hardcodes 35+ user-facing ribbon labels and disabled reasons in English instead of calling `tr(locale, ...)`.
- **Trigger / Impact:** Broken localization across the Tier-2 ribbon in non-English locales, wasted per-frame allocation, and high maintenance cost.
- **Suggested Fix:** Delete `params_btn`, route all visible labels/disabled reasons through `tr(locale, ...)`, and split `collect_captioned_groups` into per-context helpers.

### CB-1018 — Navigator delete-confirm modal bypasses `ui_kit` buttons and `show_modal_shell` footer slot
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/leading_dock/context_menu.rs:442-535` (`render_navigator_delete_confirm_modal`)
- **Evidence:** Passes an empty footer closure `|_, _, _| {}` to `show_modal_shell` and renders raw `ui.button(...)` inside the body with hardcoded `10.0` spacing and two hand-rolled 20-line `meta.record_response` blocks.
- **Trigger / Impact:** Destructive confirmation buttons lose `ui_kit` hit-target sizing, `ButtonRole::Danger` styling, keyboard focus ring, and pinned modal footer alignment.
- **Suggested Fix:** Move Cancel and Delete into `show_modal_shell`'s footer closure using `ui_kit::secondary_button` / `ui_kit::button(ButtonRole::Danger)`.

### CB-1019 — Duplicated intent pre-/post-processing and divergent `sheet_id` backfill in `egui_shell/intents/`
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/intents/mod.rs:1117-1158`, `crates/ui-egui/src/egui_shell/intents/executors.rs:46-91,121-174`, `crates/ui-egui/src/egui_shell/intents/executors/modals.rs:626-707`
- **Evidence:** `executors.rs` inlines copies of `fill_default_sheet_id_for_exec` and `fill_default_sheet_id_for_wire` (with drift: `Exec` backfills empty `""` while wire `EngineCommand` only checks `is_none()`), duplicates `finish_incremental_engine_side_effects` with an unused `_select_mode_is_family` parameter, and `ResolveUnsavedChanges` repeats the same 20-line save-handoff block three times.
- **Trigger / Impact:** Drift risk between typed, wire, and incremental commit paths.
- **Suggested Fix:** Reuse the shared backfill/finalizer helpers (aligning empty-string handling), drop `_select_mode_is_family`, and extract `save_before_transition` in `modals.rs`.

### CB-1020 — Hardcoded dark-mode scrim and raw `egui::Window` constants in `command_palette.rs`
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/command_palette.rs:172-248,286-298` (`render_command_palette`)
- **Evidence:** Hardcodes `Color32::from_black_alpha(150)` for dark mode instead of `tokens.scrim` and hardcodes spacing/row heights (`4.0`, `34.0`, `32.0`) instead of `tokens.metrics`.
- **Trigger / Impact:** Dark/High-Contrast scrim opacity and spacing drift from the rest of the modal system.
- **Suggested Fix:** Use `tokens.scrim` unconditionally and derive layout constants from `tokens.metrics`.

### CB-1021 — Monolithic `status_footer.rs` (2,918L) and `icons.rs` (2,573L)
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/status_footer.rs:1-2918`, `crates/ui-egui/src/egui_shell/icons.rs:1-2573`
- **Evidence:** `status_footer.rs` bundles quick-stats math/telemetry, link-health aggregation, collapse solver, and 300+ LOC widget/popover renderers; `icons.rs` bundles the icon catalog, a 1,300-line SVG path parser, rasterizer, and texture caching (with duplicated cache-insert logic in `icon_texture` / `icon_texture_colored`).
- **Trigger / Impact:** High cognitive load and merge-conflict hotspots.
- **Suggested Fix:** Split into `status_footer/{mod,quick_stats,links,layout_fit,popovers}.rs` and `icons/{mod,catalog,svg_parser,raster,cache}.rs`.

### CB-1022 — Every control-channel request parses JSON twice (up to 3× for pre-auth inline token)
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/control_io/transport.rs:503-509,582-583,1077-1095,1221-1226` (`guard_control_line`, `handle_authenticated_control_line_outcome`, `extract_best_effort_request_id`)
- **Evidence:** `extract_best_effort_request_id(line)` runs a full `serde_json::from_str::<Value>(line)` *before* `catch_unwind` even though the result is only used inside the `Err(payload)` panic arm, and the normal path immediately parses `line` again.
- **Trigger / Impact:** Doubles JSON parsing CPU and heap allocations on every control request (up to 16 MiB frames).
- **Suggested Fix:** Move `extract_best_effort_request_id(line)` inside the `Err(payload)` arm of `catch_unwind`.

### CB-1023 — `ImportState` retains multi-megabyte raw file buffers after commit and deep-clones them on commit and `snapshot_ui_shell()`
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/import_state/mod.rs:356-358`, `crates/ui-egui/src/import_state/commit/mod.rs:72,189,220,234,335`, `crates/ui-egui/src/lib.rs:542-546`
- **Evidence:** `commit_spreadsheet_import_preview` clones the entire `ImportState` (including `raw_text` and `raw_bytes_cache`) at `:72`, and neither `commit_spreadsheet_import_preview` nor `commit_wizard` clears those buffers on close; `snapshot_ui_shell()` subsequently deep-clones them on every atomic batch.
- **Trigger / Impact:** Peak memory doubles during import commit and raw file buffers remain resident and get re-cloned on subsequent rollbacks.
- **Suggested Fix:** Clear `raw_text`/`raw_bytes_cache` on commit/cancel and store `raw_bytes_cache` in `Arc<[u8]>` (or borrow fields instead of cloning `ImportState`).

### CB-1024 — `serve_control_stream_loop` / `read_bounded_control_line` duplicates framing with weaker pre-auth limits, unchecked slicing, and no `EINTR` retry
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/control_io/transport.rs:459-463,1019-1061,1291-1314` (`serve_control_stream_loop`, `read_bounded_control_line`, `run_headless_accept_loop`)
- **Evidence:** `read_bounded_control_line` duplicates `read_bounded_control_line_with_eviction` without `EINTR` retry and with unchecked `&avail[..take]` (`:1303`); `serve_control_stream_loop` passes 16 MiB `MAX_CONTROL_LINE_BYTES` even before auth instead of 64 KiB `MAX_PRE_AUTH_CONTROL_LINE_BYTES`; `run_headless_accept_loop` duplicates `build_control_stream_evict_hook`.
- **Trigger / Impact:** Stream-based control connections abort on `EINTR` and accept 16 MiB pre-auth frames; security-hardening drift between TCP and stream paths.
- **Suggested Fix:** Consolidate onto one bounded reader with `EINTR` retry and checked slicing, enforce `MAX_PRE_AUTH_CONTROL_LINE_BYTES` pre-auth in `serve_control_stream_loop`, and reuse `build_control_stream_evict_hook`.

### CB-1025 — Dead duplicate struct `GridQuickStats` and write-only `GridViewState::extended_stats`
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/grid_view/quick_stats.rs:16-141`, `crates/ui-egui/src/grid_view/mod.rs:66`
- **Evidence:** `GridQuickStats` mirrors `curvebook_tools::SelectionQuickStats` 1:1 and is populated on every selection refresh, with zero production readers anywhere in the workspace.
- **Trigger / Impact:** Dead state cloned on every `snapshot_ui_shell()` and unnecessary wrapper code.
- **Suggested Fix:** Remove `GridQuickStats` and `GridViewState::extended_stats`, updating the 3 test files to read `SelectionQuickStats` directly.

### CB-1026 — Divergent cell-clearing behavior between keyboard `Delete`/`Backspace` and `ui.table.clear`
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/grid_view/navigation/input.rs:357-388` (`prepare_clear_selected_cells`) vs `crates/ui-egui/src/control_io/ui_commands/table_and_graph.rs:285-378` (`dispatch_ui_table_clear`)
- **Evidence:** Keyboard `Delete`/`Backspace` checks `ds.frozen` and `linked_regions` but ignores `active_x_cell`, whereas `ui.table.clear` handles `active_x_cell` but omits `ds.frozen` / `linked_regions` pre-checks.
- **Trigger / Impact:** Pressing `Delete` on an X-column cell fails to clear it, while `ui.table.clear` behaves inconsistently on frozen/linked sheets.
- **Suggested Fix:** Share one grid-clear planner in `grid_view` that checks `ds.frozen`, `active_x_cell`, `linked_regions`, and Y-cell selection uniformly.

### CB-1027 — Monolithic `control_io`/`dialogs_canvas`/`import_state` modules and 4× duplicated `TableKind` wire-name helpers
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/control_io/host_routing.rs` (1,828L), `transport.rs` (1,685L), `dialogs_canvas/edit_params.rs` (1,591L), `import_state/mod.rs` (1,580L), `dialogs_canvas/workspace_dialogs.rs:386` (1,324L), `import_state/reshape.rs:343`, `import_state/commit/paste.rs:62`, `import_state/commit/mod.rs:97`
- **Evidence:** Four separate `TableKind` -> wire-string converters exist across `dialogs_canvas` and `import_state`, and five 1.3K–1.8K LOC files bundle unrelated routing/dialog concerns.
- **Trigger / Impact:** Merge-conflict hotspots and risk of wire-name drift when adding `TableKind` variants.
- **Suggested Fix:** Expose a single `TableKind::as_wire_name()` helper and split the monolithic modules along cohesive responsibilities.

### CB-1028 — Duplicated 17-locale match tables, dead `EXTRA_SHARD_CATALOGS`, and mixed-concern `theme.rs`
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/i18n.rs:17-74,85-272,382-441`, `crates/ui-egui/src/theme.rs:648-1024`
- **Evidence:** `i18n.rs` repeats 17 locale codes across 4 match tables with magic `idx == 15 || idx == 16` in `is_rtl_locale`, plus permanently-empty `EXTRA_SHARD_CATALOGS` loops; `theme.rs` mixes color tokens with ~380 lines of TrueType `FontBook` loading/shaping.
- **Trigger / Impact:** Adding/reordering locales requires 5 lockstep edits and risks breaking RTL detection; `theme.rs` mixes unrelated domains.
- **Suggested Fix:** Consolidate locales into a single `const LOCALE_META` table, delete dead `EXTRA_SHARD_CATALOGS`, and extract `FontBook` to `font_book.rs`.

### CB-1029 — Duplicated BiDi isolation loop, fragmented `preferences.rs`, redundant slot wrappers, and legacy module aliases
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/text_bridge.rs:615-706`, `crates/ui-egui/src/preferences.rs:1-48`, `crates/ui-egui/src/headless_render.rs:13-81`, `crates/ui-egui/src/lib.rs:13,21-22,285-330`
- **Evidence:** `isolate_rtl_scientific_spans` duplicates `isolate_rtl_scientific_spans_with_spans`; `preferences.rs` (48L) splits one `PreferencesFile.extra` helper out of `workspace_prefs.rs`; 5 hand-rolled equality-ignoring slot wrappers repeat identical boilerplate; 3 legacy module aliases (`dialogs_r9`, `import_paste`, `import_preview_state`) remain only for 2 test files.
- **Trigger / Impact:** Unnecessary duplication and module sprawl.
- **Suggested Fix:** Share one BiDi isolation core, fold `preferences.rs` into `workspace_prefs.rs`, use a generic `EqIgnore<T>` slot wrapper, and remove legacy aliases after updating the 2 test imports.

### CB-1030 — Positional argument bloat and 13 `#[allow(clippy::too_many_arguments)]` in `egui_shell/form_ctx.rs`
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/form_ctx.rs:275,291,324,355,372,405,479,831,891,924,968,1010,1144`
- **Evidence:** Six `record_*` helpers unpack 8–9 positional args only to build `FrameInspectEntryInput`, and six numeric input helpers take 8–10 positional args despite `F64InputSpec` already existing in the same file.
- **Trigger / Impact:** Positional `&str`/`bool` swap risk and 13 clippy suppressions.
- **Suggested Fix:** Accept `FrameInspectEntryInput<'_>` directly on `record_*` and bundle numeric field params into `ValidatedF64Spec<'_>` / `DraftF64Spec<'_>`.

### CB-1031 — Duplicated fixed-point span rasterizer and dead artifact in `egui_shell/rasterizer.rs`
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/rasterizer.rs:356-565` (`rasterize_axis_aligned_white_tex_span`, `rasterize_axis_aligned_tinted_tex_span`, dead `let _ = &mut u;` at `:477`)
- **Evidence:** Both functions duplicate ~100 lines of UV clamping, row slicing, nearest fast-path, and 4-tap bilinear fixed-point math, with a dead `let _ = &mut u;` on line 477.
- **Trigger / Impact:** Dual maintenance of low-level fixed-point sampling math.
- **Suggested Fix:** Consolidate into `rasterize_axis_aligned_tex_span<const TINTED: bool>` and remove line 477.

### CB-1032 — Redundant `#[allow(...)]` suppressions, `single_step` underflow hazard, and double quick-stats refresh in `grid_view` / `control_io`
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/grid_view/mod.rs:23,31,38`, `crates/ui-egui/src/grid_view/navigation/input.rs:16-23,90,451-476`, `crates/ui-egui/src/grid_view/navigation/mod.rs:739`, `crates/ui-egui/src/control_io/transport.rs:255`
- **Evidence:** `grid_view/mod.rs` hides dead re-exports behind `#[allow(unused_imports)]`; `admit_pre_auth` erases 3 failure modes into `Result<_, ()>`; `single_step` uses unchecked `total_rows - 1`/`total_flat - 1`; `apply_grid_nav_event` calls `refresh_selection_stats` twice per keypress.
- **Trigger / Impact:** Masked dead re-exports, opaque admission errors, underflow risk on zero-dimension tables, and redundant stats work per keypress.
- **Suggested Fix:** Remove dead re-exports, return typed `ControlAdmissionError`, use `saturating_sub(1)` in `single_step`, and drop the duplicate `refresh_selection_stats` call.


### CB-1033 — Unconditional full `ProjectDocument` deep-clone on every buffered studio edit flush
- **Severity:** `P1`
- **Location:** `crates/ui-egui/src/egui_shell/trailing_studio/mod.rs:861-901,951` (`take_next_queued_buffered_command*`, `take_pending_buffered_command*`, `take_all_pending_buffered_commands`)
- **Evidence:** `take_next_queued_buffered_command` and `take_pending_buffered_command` wrap `doc` in `Cow::Borrowed(doc)`, then call `apply_pending_op_to_staged_doc(staged_doc.to_mut(), ...)` (deep-cloning `ProjectDocument`) before immediately returning `Some(cmd)` and dropping `staged_doc`. `take_all_pending_buffered_commands` likewise calls `staged_doc.to_mut()` even on the final edit.
- **Trigger / Impact:** Every studio spinner/slider settle deep-clones the entire workbook only to discard it immediately, causing frame hitches on large projects.
- **Suggested Fix:** Only call `staged_doc.to_mut()` when additional queued/pending edits remain, or stage only the affected `GraphSheet`/`LayoutSheet` in a per-sheet overlay map.

### CB-1034 — Copying `GeneratedSequence` X cells copies empty strings; sequence evaluation duplicated with unchecked `row as i32`
- **Severity:** `P1`
- **Location:** `crates/ui-egui/src/egui_shell/data_grid/shortcuts.rs:29-46` (`copy_x_range_to_clipboard`), `data_grid/multi_archetype/body.rs:249-260`, `sheet_find_bar.rs:480-494`
- **Evidence:** `body.rs` and `sheet_find_bar.rs` duplicate `XColumnMode::GeneratedSequence` evaluation with unchecked `row as i32`, whereas `copy_x_range_to_clipboard` calls `ds.archetype.x_or_time_cell(row, subcol)` and ignores `GeneratedSequence`.
- **Trigger / Impact:** Copying X-column cells on `GeneratedSequence` XY tables copies empty strings despite displaying and finding generated numbers; `row as i32` wraps if `row > i32::MAX`.
- **Suggested Fix:** Add one canonical `effective_x_or_time_cell(ds, row, subcol)` using `i32::try_from(row)` with `powf` fallback and call it from `body.rs`, `sheet_find_bar.rs`, and `shortcuts.rs`.

### CB-1035 — `sheet_find_bar.rs` passes query value as AccessKit label and bypasses `tr()` / `show_tooltip`
- **Severity:** `P1`
- **Location:** `crates/ui-egui/src/egui_shell/sheet_find_bar.rs:761,780-912` (`render_toggle_pill`, `render_find_bar_controls`)
- **Evidence:** Lines 799–800 pass `q_val` (the user's query text) to `WidgetInfo::labeled(egui::Role::TextInput, true, q_val.clone())` instead of `"Find in sheet"`. All strings in the Find bar are hardcoded English bypassing `tr()`, and tooltips call raw `on_hover_text` instead of `ui_kit::show_tooltip`.
- **Trigger / Impact:** When opened with an empty query, AccessKit reports an empty accessible name `""` on the search box (violating `docs/interface-design.md §9.1`), and non-English locales render an entirely English Find bar.
- **Suggested Fix:** Label the search input with the localized `"Find in sheet"` string, migrate all Find bar copy to `tr()`, and use `ui_kit::show_tooltip`.

### CB-1036 — Unbounded `ctx.data` scene/GPU texture cache leak, sync failure retry loop, and `paper_white` tint in `canvas_view/async_raster.rs`
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/canvas_view/async_raster.rs:286-303,448-465,490-590` (`resolve_cached_scene_entry`, `upload_canvas_texture`, `render_gallery_scene_thumbnail`)
- **Evidence:** `CachedCompiledScene` and `GalleryThumbSlotMeta` + GPU `TextureHandle` are stored in `ctx.data` keyed by `sheet_id` with no eviction on sheet deletion or project switch. The sync failure branch (`:534-549`) never caches `failed: true`, re-running `render_scene` every frame. Lines 523/546/564 pass `tokens.paper_white` as `painter.image` tint instead of `Color32::WHITE`.
- **Trigger / Impact:** Long sessions leak scenes and GPU textures; failing gallery thumbnails burn CPU every frame in sync mode; non-`#FFFFFF` `paper_white` themes tint thumbnails.
- **Suggested Fix:** Bound/prune scene and thumbnail caches against active document sheet IDs on `mutation_seq` change, cache `failed: true` in sync mode, and pass `Color32::WHITE` tint.

### CB-1037 — Per-frame wasted Kaplan-Meier cohort/tick recomputation and dead struct fields in `canvas_view/graph_overlays.rs`
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/canvas_view/graph_overlays.rs:345-370,456-501` (`KmCohortRiskRow`, `render_km_number_at_risk_track`, `build_km_risk_rows`)
- **Evidence:** Every frame on a survival graph, `render_km_number_at_risk_track` scans `scene.primitives` and runs `build_km_risk_rows` (allocating per-cohort vectors, strings, and counts) solely to read `rows.len()` for AccessKit metadata and immediately drops the `Vec<KmCohortRiskRow>` (`#[allow(dead_code)]` at `:346`).
- **Trigger / Impact:** Avoidable `O(cohorts * rows * ticks)` per-frame allocations on survival graphs and suppressed dead code.
- **Suggested Fix:** Compute only the cohort count (or cache on `CachedCompiledScene` per `mutation_seq`) and delete unused `KmCohortRiskRow` fields / `#[allow(dead_code)]`.

### CB-1038 — ~100-line duplication between Graph and Layout inline text editors with Cmd+Z drift
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/canvas_view/embedded_objects.rs:486-578` (`render_inline_textbox_editor`) vs `canvas_view/layout_hud.rs:1066-1169` (`render_layout_inline_callout_editor`)
- **Evidence:** Both duplicate ~95 lines of rect clamping, painting, `multiline_text_edit`, focus, and Escape/Enter commit logic with hardcoded English labels. Only `layout_hud.rs` handles unmodified `Cmd+Z` undo (`:1098-1099,1146-1150`) and requires `#[allow(clippy::too_many_arguments)]`.
- **Trigger / Impact:** Inconsistent undo UX between graph textboxes and layout callouts and doubled maintenance surface.
- **Suggested Fix:** Extract a shared `render_canvas_inline_markdown_editor` returning a typed outcome enum with localized labels via `tr()`.

### CB-1039 — `compute_auto_axis_bounds` produces inverted `(min > max)` bounds for constant negative `Reciprocal` axes
- **Severity:** `P3` (downgraded from `P2` in Phase 0 triage)
- **Location:** `crates/ui-egui/src/egui_shell/trailing_studio/graph_inspector/axes_tab.rs:72,160-170` (`is_valid_seeded_min_for_scale`, `compute_auto_axis_bounds`)
- **Evidence:** `Reciprocal` accepts negative values (`val != 0.0`), but when `lo == hi < 0.0` (e.g. `-5.0`), `:166-168` groups `Reciprocal` with positive-only log scales and returns `(1e-6, -4.0)` (`min > max`).
- **Trigger / Impact:** Switching a constant negative reciprocal axis from Auto to Manual seeds an invalid inverted bound pair.
- **Suggested Fix:** Handle `Reciprocal` separately when `lo < 0.0`: return `((lo * 2.0).min(lo - 1.0), (hi * 0.5).min(-1e-6))`.

### CB-1040 — Systemic `tr()` and `show_tooltip` bypasses across Views & Studio (including inline `match locale` tables and raw emoji)
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/trailing_studio/graph_inspector/{advanced_mv_heatmap.rs:855-868, legends_annotations_canvas.rs:252-268, axes_tab.rs:35-45}`, `trailing_studio/helpers.rs:1741-1759`, `info_view.rs:565-621,770,1085`, `results_view.rs:879,901,1023,1190`, `welcome_hub/{mod.rs:923,999, gallery/preview.rs:60-113}`, `portfolio_gallery/card_thumb.rs:394`, `canvas_view/layout_hud.rs:625`, `data_grid/{headers.rs:297,676,798,800, multi_archetype/mod.rs:380, linked_regions.rs:107}`
- **Evidence:** Two inline `match locale` tables bypass `tr()` (and `advanced_mv_heatmap.rs` maps `zh-Hans` to Traditional `"上一項"`); validation errors, badges, and `info_view.rs:621` (`"Type / 🔗"`) hardcode English/emoji; 16 sites call raw `on_hover_text(...)` instead of `ui_kit::show_tooltip`.
- **Trigger / Impact:** Untranslated UI chrome and inconsistent tooltip styling in non-English locales.
- **Suggested Fix:** Move all strings and inline locale tables to `tr()`/`tr_fmt()`, replace the raw emoji header with an icon/localized label, and route tooltips through `ui_kit::show_tooltip`.

### CB-1041 — Monolithic inspector/view functions (320–547 LOC) and 24 `#[allow(clippy::too_many_arguments)]` suppressions
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/trailing_studio/{helpers.rs:1288-1780, mod.rs:1155-1577, page_layout.rs:645,829, graph_inspector/{data_tab.rs, axes_tab.rs:269-1327, advanced_mv_heatmap.rs:85-853}}`, `results_view.rs:340-712`, `portfolio_gallery/toolbar.rs:120-438`, plus 12 more `too_many_arguments` sites in `canvas_view/`, `data_grid/`, `results_view/`, `info_view.rs`, `sheet_find_bar.rs`, `welcome_hub/`
- **Evidence:** `trailing_studio/helpers.rs` carries 10 `too_many_arguments` helpers (up to 13 args) threading `(ui, app, tokens, meta, state, intents)`; `data_tab.rs` is 2,416 LOC and 7 functions span 319–547 LOC each.
- **Trigger / Impact:** High merge-conflict surface and parameter-threading bloat.
- **Suggested Fix:** Introduce `StudioCtx<'a>` in `trailing_studio/` to eliminate the `too_many_arguments` suppressions and split `data_tab.rs` / `render_axes_advanced_section` into domain submodules.

### CB-1042 — Duplicated local utility wrappers (`ensure_solid_scrollbar_style`, `paint_dashed_rect`, `paint_ellipsized_*`, `parse_egui_key_token`) and dead re-export
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/data_grid/{shared/geometry.rs:96, shared/formatting.rs:363, shortcuts.rs:587}`, `results_view/table_paint.rs:1104`, `info_view.rs:1309,1329`, `canvas_view/{layout_hud.rs:918, ../canvas_view.rs:27-28}`, `portfolio_gallery/card_thumb.rs:28`
- **Evidence:** Three identical 1-line `ensure_solid_scrollbar_style` wrappers forward to `ui_kit::apply_platform_scroll_style`; `paint_dashed_rect`, `paint_ellipsized_*`, and `parse_egui_key_token` duplicate existing helpers; `canvas_view.rs:28` suppresses `unused_imports` on unused `paint_chart_scene_vector_preview`.
- **Trigger / Impact:** Unnecessary wrapper boilerplate and divergence risk.
- **Suggested Fix:** Call `ui_kit::apply_platform_scroll_style` and `ui_kit::elided_galley` directly, lift `paint_dashed_rect` to `ui_kit`, share `parse_egui_key`, and drop the unused re-export.

### CB-1043 — Create-mode ANOVA RM/REML block summary passes `result_sheet_id` instead of `source_sheet_id`
- **Severity:** `P1`
- **Location:** `crates/ui-egui/src/egui_shell/stat_anova_modal.rs:840` (`render_tab_repeated_measures`)
- **Evidence:** Calls `source_table_shape(rc.doc, Some(rc.result_sheet_id))` instead of `rc.ep.draft.as_ref().and_then(|d| d.source_sheet_id.as_ref())` (as line 545 does); in create mode `result_sheet_id` doesn't exist yet, so `source_table_shape` falls back to `(2, 2, 1)`.
- **Trigger / Impact:** Create-mode One-Way ANOVA Repeated Measures tab always displays `"2 rows x 2 groups"` regardless of actual table dimensions.
- **Suggested Fix:** Pass `rc.ep.draft.as_ref().and_then(|d| d.source_sheet_id.as_ref()).or(Some(rc.result_sheet_id))`.

### CB-1044 — `render_stat_params_modal` ANOVA delegation drops transient state every frame
- **Severity:** `P2` (downgraded from `P1` in Phase 0 triage)
- **Location:** `crates/ui-egui/src/egui_shell/stats_modals/stat_params.rs:619-634` (`render_stat_params_modal`)
- **Evidence:** Constructs a temporary `AnovaModalEguiState { ..Default::default() }` on the stack and discards `selected_pairs_filter`, `selected_pairs_cache`, `more_post_hoc_open`, and `saved_default_spec` after rendering.
- **Trigger / Impact:** Any path reaching One-Way ANOVA through `render_stat_params_modal` loses filter input and disclosure state every frame.
- **Suggested Fix:** Pass `&mut AnovaModalEguiState` directly or enforce single-point dispatch in `shell_frame.rs` and remove the lossy wrapper.

### CB-1045 — Non-blocking validation gaps in Nonlinear Fit modal allow committing invalid `R^2` threshold and inverted Y/plot bounds
- **Severity:** `P1`
- **Location:** `crates/ui-egui/src/egui_shell/fit_modal/helpers.rs:208-213,284-293` (`check_draft_numeric_alerts`, `compute_fit_alerts`)
- **Evidence:** Invalid `r2_threshold_draft`, `ymin >= ymax`, and `plot_x_min >= plot_x_max` push messages to the red `alerts` banner without setting `blocking = Some(...)` (unlike `x_min`/`x_max` and `lo >= hi`).
- **Trigger / Impact:** OK / Apply / Enter remain enabled despite a red error banner, silently committing stale or invalid values.
- **Suggested Fix:** Route all three checks through `record_blocking` (or explicitly distinguish non-blocking warnings from blocking errors).

### CB-1046 — Unmemoized per-frame data extraction, `initial_guess()`, and 3–4× redundant DSL compilation in `fit_modal`
- **Severity:** `P1`
- **Location:** `crates/ui-egui/src/egui_shell/fit_modal/constrain_initial.rs:254-256`, `fit_modal/helpers.rs:188-198,228-232`, `fit_modal/model_data.rs:215`
- **Evidence:** `render_fit_initial_tab` re-extracts fit data points and recomputes `initial_guess()` every frame; when `custom_dsl_enabled` is true, `CompiledDslModel::compile` runs 3–4 times per frame across `resolve_parameter_names`, `check_draft_numeric_alerts`, `render_fit_model_tab`, and `resolve_model_from_spec`.
- **Trigger / Impact:** Stalls the UI thread on pointer moves/hover repaints for large datasets or complex custom ODE/implicit DSL equations.
- **Suggested Fix:** Memoize compiled custom DSL and initial-guess heuristics on `FitModalEguiState` (mirroring `cached_dose_response_x_scale_warning`).

### CB-1047 — Per-frame TeX reparsing, `O(2^d)` fraction re-measurement, and hardcoded `Color32::BLACK` in `stats_modals/helpers.rs`
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/stats_modals/helpers.rs:179-300` (`render_tex_equation_preview`, `measure_equation_segments`, `paint_equation_segments`)
- **Evidence:** `parse_equation_segments(tex)` runs every frame; `measure_equation_segments` is called repeatedly inside `paint_equation_segments` for every nested `Fraction` (`O(2^d)` work) and uses hardcoded `Color32::BLACK` without italic/bold `extra_letter_spacing`.
- **Trigger / Impact:** Redundant per-frame text layout allocations, slight centering/clipping mismatch on bold/italic TeX, and a token bypass.
- **Suggested Fix:** Build a single measured layout tree once (or cache galleys keyed by `(tex, font_size_bits, color)`) using `tokens.text_strong`.

### CB-1048 — Magic integer discriminants and stringly-typed JSON in `transform_modals` silently drop `Add`/`Multiply`
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/transform_modals/mod.rs:312-331,580-655`, `transform_modals/remove_baseline.rs:24-31`
- **Evidence:** `RemoveBaselineDraft::op` encodes `BaselineOperation` as `usize`; `sync_transform_edit_state` maps `Add => 4, Multiply => 5`, but `build_standalone_transform_params` only matches `1 | 2 | 3` and silently maps `4`/`5` to `"difference"`, while mixing `serde_json::to_value(AnalysisKind::Transform(...))` with hand-built JSON objects.
- **Trigger / Impact:** Silent fallback to `"difference"` if `Add`/`Multiply` is selected in standalone mode and fragile wire-format drift.
- **Suggested Fix:** Store typed enums in `transform_modals/state.rs` and serialize `AnalysisKind::Transform(...)` uniformly in `build_standalone_transform_params`.

### CB-1049 — Hardcoded English strings bypassing `tr()` in `power_studio.rs`, `stat_anova_modal.rs`, `stats_modals/`, and `fit_modal/`
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/power_studio.rs:126-1416`, `stat_anova_modal.rs:202-1558`, `stats_modals/{stat_params.rs:130-1318, helpers.rs:411-435}`, `fit_modal/mod.rs:258-365`
- **Evidence:** Modals mix `tr()` headers with hardcoded English banners, radio labels, options cards, method references, and narrative output; `stats_modals/helpers.rs::multiplicity_short_label` duplicates `stat_anova_modal.rs::post_hoc_method_key` in English.
- **Trigger / Impact:** Non-English locales render mixed-language scientific dialogs.
- **Suggested Fix:** Consolidate shared enum labels into localized `tr()` helpers and migrate remaining copy to i18n keys.

### CB-1050 — Cross-modal duplication of shell wrappers, footers, P-value/REML cards, checklists, and inconsistent Escape handling
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/stats_modals/{helpers.rs:21-97,315-400, stat_params.rs:789-811,1176-1217, analyze_picker.rs:731-784}`, `stat_anova_modal.rs:303-362,685-698,798-837,1124-1182,1319-1341,1520`, `fit_modal/{mod.rs:326-377,436-455, helpers.rs:70}`, `transform_modals/{mod.rs:110-196,251, exclude_reason.rs:31-110}`
- **Evidence:** `exclude_reason.rs` hand-rolls a 45-line header instead of `show_close_x`; `transform_modals` consumes `Key::Escape` *before* `show_modal_shell` (potentially stealing Escape from popups/text edits) while other modals handle it *after*; `Wave4ModalShell`, analysis footers, P-value/REML cards, dataset checklists, X-scale warning banners, and `resolve_source_data_sheet` are duplicated 2–4×.
- **Trigger / Impact:** Divergent keyboard/close UX and multiplied maintenance cost across scientific modals.
- **Suggested Fix:** Retire `Wave4ModalShell` into a neutral `ModalShellSpec` preset, adopt `show_close_x` in `exclude_reason.rs`, unify post-render Escape handling, and extract shared analysis modal components.

### CB-1051 — `transform_modals/helpers.rs` bypasses `FormCtx` reuse with per-widget `Tokens::get` wrappers and duplicate float formatting
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/transform_modals/helpers.rs:23-112`, `fit_modal/helpers.rs:38`
- **Evidence:** `modal_text_field`, `modal_checkbox`, and `modal_secondary_btn` each look up `Tokens::get(ui.ctx())` and build a throwaway `FormCtx::modal` per widget despite `TransformModalCtx` already holding `tokens`; three separate float-draft formatters coexist (`format_draft_f64`, `format_localized_draft_f64`, `format_fit_number`).
- **Trigger / Impact:** Unnecessary per-widget lookups and diverging float-draft formatting.
- **Suggested Fix:** Construct one `FormCtx::modal` per transform modal body and consolidate on `grid_view::format_localized_draft_f64`.

### CB-1052 — Monolithic scientific modal files and 10 `#[allow(clippy::too_many_arguments)]` suppressions
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/stat_anova_modal.rs` (1,755L), `power_studio.rs` (1,417L), `stats_modals/stat_params.rs` (1,320L), `stats_modals/analyze_picker.rs:498` (1,181L), `transform_modals/extract.rs:125,362,440,521` (899L), `stats_modals/{helpers.rs:35,100, linear_regression.rs:74}`, `fit_modal/{output.rs:119, helpers.rs:121}`
- **Evidence:** `stat_anova_modal.rs` and `power_studio.rs` pack all tabs, schematics, curve plots, and tests into single 1.4K–1.7K LOC files; `extract.rs` unpacks `TransformModalCtx` into 8–10 positional parameters across 4 functions.
- **Trigger / Impact:** High cognitive load and parameter-threading fragility.
- **Suggested Fix:** Split `stat_anova_modal.rs` and `power_studio.rs` into submodules and pass context structs to eliminate all 10 `too_many_arguments` allows.

### CB-1053 — Dead state fields, redundant `NumericBounds` wrapper, per-row `cur_means` clone, and hardcoded `"95%"` fit band labels
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/stat_anova_modal.rs:102-103,262-282`, `stats_modals/linear_regression.rs:16-35`, `power_studio.rs:588-600`, `fit_modal/output.rs:164-166`
- **Evidence:** `AnovaModalEguiState::{custom_title_draft, confidence_percent_draft}` are unused in rendering; `linear_regression.rs` duplicates `form_ctx::NumericBounds`; `power_studio.rs:600` clones `cur_means` per group row per frame even without clicks; `fit_modal/output.rs:164-166` hardcodes `"Plot 95% confidence/prediction bands"` ignoring the selected 90%/99% CI level.
- **Trigger / Impact:** Misleading 95% band labels at 90%/99% CI, dead fields, and minor per-frame allocations.
- **Suggested Fix:** Remove dead fields, use `form_ctx::NumericBounds` directly, hoist/defer `cur_means` cloning into the click handler, and format band labels from `spec.confidence_level.percent()`.

### CB-1054 — Per-frame deep clones of `ImportState` (including raw file bytes) and `SpreadsheetPreviewSnapshot` in `import_preview.rs`
- **Severity:** `P1`
- **Location:** `crates/ui-egui/src/egui_shell/import_preview.rs:103-113,146,192,395` (`preview_for`, `render_import_data_preview_modal`)
- **Evidence:** Line 146 executes `let st = app.grid.import.clone();` every frame (unlike `import_wizard/mod.rs:297-305`, which uses `Cow::Borrowed`), `preview_for` clones the entire `SpreadsheetPreviewSnapshot` on every cache hit, and line 192 clones `shared.st` a second time when dirty.
- **Trigger / Impact:** Multi-megabyte heap allocations at 60 Hz while previewing large `.xlsx`/`.csv` files.
- **Suggested Fix:** Borrow `Cow<'a, ImportState>`, store `cached_snapshot: Option<Arc<SpreadsheetPreviewSnapshot>>`, and move `shared.st` on commit.

### CB-1055 — Per-frame JSON deserialization of up to 384 plate wells and unculled `FrameInspectMeta` entries in `plate_editor.rs`
- **Severity:** `P1`
- **Location:** `crates/ui-egui/src/egui_shell/plate_editor.rs:31,72-82,465,794-863` (`parse_role_value`, `materialize_plate_roles`, `render_plate_interactive_grid_section`)
- **Evidence:** Line 465 calls `materialize_plate_roles`, invoking `serde_json::from_value::<PlateWellRole>(val.clone())` per well every frame; lines 799–800 and 860–861 format strings and push up to 384 `gridcell` entries into `FrameInspectMeta` unconditionally outside `if grid_ui.is_rect_visible(rect)`.
- **Trigger / Impact:** Sustained per-frame CPU/allocation overhead on 384-well plates and bloated `ui_inspect` snapshots with off-screen cells.
- **Suggested Fix:** Store typed `Vec<PlateWellRole>` on `ImportReshapeState` (or cache parsed roles by revision) and gate `record_modal`/tooltip formatting on `grid_ui.is_rect_visible(rect)`.

### CB-1056 — Visually enabled buttons vs disabled metadata and silent `0.0` overwrite on invalid number input in `plate_editor.rs`
- **Severity:** `P1`
- **Location:** `crates/ui-egui/src/egui_shell/plate_editor.rs:591-613,665-704,1057-1076,1128-1147`
- **Evidence:** Four action buttons (`apply_treatment`, `fill_dilution`, `load_layout_sheet`, `apply_grids`) omit `.with_enabled(...)` on `ButtonSpec` while recording `enabled = false` in `FormCtx::record_modal`. On `:605`, `parse_plate_f64(&state.const_x_draft, ...).unwrap_or(0.0)` silently overwrites all selected wells with `dilution_x = 0.0` on any typo/non-finite input; `:676-680` silently drops clicks on invalid dilution start/step.
- **Trigger / Impact:** Rendered button state disagrees with AccessKit/inspect metadata, and typos silently corrupt plate concentrations to `0.0`.
- **Suggested Fix:** Pass `.with_enabled(...)` to all four `ButtonSpec`s and validate numeric drafts with inline errors and disabled buttons when invalid.

### CB-1057 — Stale `commit_params` snapshot and unconditional modal close on error in `app_modals/export_office.rs`
- **Severity:** `P1`
- **Location:** `crates/ui-egui/src/egui_shell/app_modals/export_office.rs:134-145,179,277` (`render_office_export_modal`, `render_export_pptx_modal`, `render_export_docx_modal`)
- **Evidence:** `commit_params` is built *before* `render_body` runs; clicking Export or pressing Enter emits `push_engine(..., commit_params)` + `CloseAllModals`, bypassing `dialog_actions.rs:283-290`.
- **Trigger / Impact:** Same-frame edits before pressing Enter/Export are ignored, and the modal closes even if export fails.
- **Suggested Fix:** Route Export/Enter through `UiIntent::DialogButtonAction { action: "ok" }` so `dialog_actions.rs` reads current state and closes only on success.

### CB-1058 — Duplicated multi-sheet / multi-PDF export orchestration with drift between `export_figure.rs` and `dialog_actions.rs`
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/app_modals/export_figure.rs:71-103` (`emit_export_figure_commits`) vs `dialog_actions.rs:239-282` (`commit_active_dialog_action`)
- **Evidence:** Both duplicate multi-sheet / multi-page PDF loop orchestration; `export_figure.rs:101-102` unconditionally saves defaults and closes without resetting spinner state or checking export success, whereas `dialog_actions.rs:276-277` does so only on success.
- **Trigger / Impact:** Divergent export behavior between GUI button clicks and Enter/programmatic/MCP commits.
- **Suggested Fix:** Extract a shared `build_export_figure_intents` planner used by both paths with uniform post-commit reset.

### CB-1059 — Repeated full `ProjectDocument::clone()` in `dialog_actions.rs` (including solely to read `checkpoints.len()`)
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/dialog_actions.rs:189,334,355,483,805,845,946,1016`
- **Evidence:** Eight non-test sites deep-clone the entire `ProjectDocument` to bypass borrowing `app.session` alongside `app.canvas_dialogs` — at `:355`, solely to compute `doc.checkpoints.len() + 1`.
- **Trigger / Impact:** Latency and memory spikes on large projects when committing checkpoints or analysis/graph dialogs.
- **Suggested Fix:** Use split-field borrows (`app.session.document()` alongside `&mut app.canvas_dialogs`) and read `checkpoints.len() + 1` directly into a `usize`.

### CB-1060 — Duplicated modal-draft reset sequence with missing resets on Cancel and monolithic dispatch in `dialog_actions.rs` (1,625L)
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/dialog_actions.rs:45-79,152-382,497-505,809-817,1003-1008`
- **Evidence:** The 6–9-line modal draft cleanup sequence is copy-pasted 4×, and the Cancel branch (`:45-58`) omits `clear_fit_parameter_inputs`, `synced_edit_sheet_id = None`, and `extracted_result_tab_id = None`. `try_execute_internal_modal_action` relies on 6 magic `"__*"` string sentinels.
- **Trigger / Impact:** Cancelling Fit/Transform/Analyze modals leaks stale drafts into the next modal session; adding modals requires editing multiple match arms.
- **Suggested Fix:** Extract `reset_analysis_modal_drafts(app)` called by all 4 sites (including Cancel), replace `"__*"` sentinels with typed `UiIntent` variants, and split `dialog_actions.rs` by domain.

### CB-1061 — Bespoke `LocalizedNumericStepper` overflows `add_sized` bounds, violates hit-target tokens, and omits a11y/inspect recording
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/graph_modals/canvas_modals.rs:30-115,740,752,768,780,823,868` (`LocalizedNumericStepper`)
- **Evidence:** Hardcodes `20×22 pt` buttons (below `min_hit_target_pt`) and `120 pt` minimum total width inside `72–88 pt` `add_sized` slots, with no AccessKit labels or `FrameInspectMeta` recording for `−`/`+`.
- **Trigger / Impact:** Layout overflow/clipping in Format Image and Equalize Scaling modals and accessibility/inspect blind spots.
- **Suggested Fix:** Replace `LocalizedNumericStepper` with `unit_spinners::render_scrub_unit_field` or `graph_modals::helpers::render_length_spinner_pt`.

### CB-1062 — Unrecorded dropdowns, render-time clipboard side effects, and monolithic `app_modals/shell_actions.rs` (1,280L)
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/app_modals/shell_actions.rs:679,807,841-855,1007-1010`, `app_modals/about_cite.rs:383`
- **Evidence:** `render_decimal_format_body:679` and `render_recode_levels_body:807` discard `widgets::dropdown` responses without recording them in `FormCtx`/`FrameInspectMeta`; `render_feedback_section:1008` and `about_cite.rs:383` call `app.write_clipboard_text` directly during render instead of emitting a `UiIntent`; `shell_actions.rs` bundles 7 unrelated modals with a 12-arg `#[allow(clippy::too_many_arguments)]` `render_insert_body`.
- **Trigger / Impact:** Accessibility/test blind spots on two comboboxes, render-pass side effects, and high maintenance friction.
- **Suggested Fix:** Record both dropdowns via `FormCtx::modal`, emit `UiIntent::CopyText` for clipboard writes, extract `InsertColumnOrRowsState`, and split `UserManual`/`HelpLinks` out of `shell_actions.rs`.

### CB-1063 — Hardcoded English copy and brittle English-substring error styling in `plate_editor.rs`, `manage_vars_modal.rs`, and `shell_actions.rs`
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/plate_editor.rs:141-191,239-435,1163-1220`, `manage_vars_modal.rs:37-909`, `app_modals/shell_actions.rs:115-1145`
- **Evidence:** `plate_editor.rs:191` styles status messages as errors via `msg.contains("failed") || msg.starts_with("Enter ")`; `manage_vars_modal.rs` and `shell_actions.rs` import `tr()` but leave most titles, headings, labels, and validation strings in hardcoded English.
- **Trigger / Impact:** Broken localization across non-English locales and error styling that breaks if status messages are translated or reworded.
- **Suggested Fix:** Store typed `(PlateStatusKind, String)` instead of substring matching and move hardcoded copy to `tr(locale, ...)` keys.

### CB-1064 — Stringly-typed `execute_command` / `push_engine` JSON payloads where typed `EngineCommand` exists
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/dialog_actions.rs:600-606,682-704,953-959`, `app_modals/shell_actions.rs:1173-1277`, `manage_vars_modal.rs:124-140,571,598,610,938-941`, `app_modals/checkpoints.rs:148,207`
- **Evidence:** 18+ sites construct ad-hoc `json!({...})` payloads for commands that already have typed `EngineCommand` variants (even right next to typed `execute_typed` calls in `dialog_actions.rs:565` vs `:600`).
- **Trigger / Impact:** Parameter renames/type changes in `curvebook-engine` fail only at runtime instead of compile time.
- **Suggested Fix:** Migrate to `UiIntent::Exec(EngineCommand::...)` / `app.execute_typed(EngineCommand::...)`.

### CB-1065 — Dead fields (`level_merge_target_draft`, `RenameSheet::original_title`), hand-rolled `bound_*`, and unused `show_modal_shell` footer slot
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/manage_vars_modal.rs:72,841`, `app_modals/shell_actions.rs:32,83-101,173`, `import_wizard/mod.rs:334-372`
- **Evidence:** `level_merge_target_draft` and `RenameSheet::original_title` are write-only/never read; `bound_u8`/`bound_usize` duplicate `Ord::clamp`; `render_import_or_convert_modal` passes an empty footer closure to `show_modal_shell` and manually renders the footer inside the body with hardcoded `6.0`/`4.0` spacing.
- **Trigger / Impact:** Dead state and inconsistent modal footer spacing/alignment.
- **Suggested Fix:** Remove dead fields and `bound_*` helpers, and move `render_wizard_footer` into `show_modal_shell`'s footer closure using `tokens.metrics`.


### CB-1066 — Unbounded `sheet://` MCP resource serialization bypasses inline and wire byte budgets
- **Severity:** `P1`
- **Location:** `crates/mcp/src/resources.rs:553-589,672-673` (`read_sheet_resource`), `crates/mcp/src/protocol/live_resources.rs:148-157` (`read_live_resource`)
- **Evidence:** Unlike `read_result_resource` (`:904-915`) and `read_graph_resource` (`:452,462`), `read_sheet_resource` calls unbounded `serde_json::to_string(&val)` and `read_live_resource` calls `serde_json::to_string_pretty(&val)` with zero size checks on unbounded `pairwise_comparisons`, `fitted_curves`, and `InfoSheet::notes_markdown`.
- **Trigger / Impact:** Reading `sheet://<id>` on a large result or info sheet can allocate unbounded JSON and overflow the 16 MiB `MAX_RESPONSE_BYTES` frame cap with generic `-32603` instead of `ResourceError::ResourceLimit`; live pretty-printing also diverges from headless compact JSON.
- **Suggested Fix:** Serialize `sheet://` through `BoundedVecWriter::new(MAX_INLINE_EXPORT_BYTES)` (compact JSON in both modes) and enforce `check_resource_text_budget`.

### CB-1067 — `curvebook-cli perf --json` emits two concatenated JSON documents to stdout on budget failure
- **Severity:** `P1`
- **Location:** `apps/curvebook-cli/src/cmd_bench_perf.rs:141-169` (`run_perf`), `apps/curvebook-cli/src/main.rs:23-32` (`main`)
- **Evidence:** When a G12 budget fails, `run_perf` prints the full JSON report to stdout via `emit_report` and returns `Err(CliError::Runtime(...))`; `main` then checks `wants_json_output(&args)` and prints `err.to_json_string()` to stdout as a second JSON object.
- **Trigger / Impact:** CI/automation running `curvebook-cli perf --json` receives invalid concatenated JSON (`{...}\n{...}`) on failure, breaking JSON parsers.
- **Suggested Fix:** Emit a single valid JSON envelope on budget failure (either embedding the error in the `perf` report without a second print, or attaching `report` to `CliError::Engine(...).with_details(report)`).

### CB-1068 — Duplicated and divergent extra-path sanitization across `crates/mcp` and `apps/curvebook-cli`
- **Severity:** `P1`
- **Location:** `crates/mcp/src/formats/mod.rs:54-107,146-156` (`EXTRA_PATH_PARAM_KEYS`, `enforce_path_keys_recursive`, `sanitize_command_params`), `apps/curvebook-cli/src/sandbox.rs:49-50,97-134` (`EXTRA_CLI_PATH_PARAM_KEYS`, `sanitize_extra_path_keys`)
- **Evidence:** Both duplicate the exact same 8-key list and separate recursive JSON walkers on top of `curvebook_platform::path_guard::PATH_PARAM_KEYS`. Under `Workdir`, MCP walks the tree twice and silently ignores empty/whitespace strings and non-string values on those 8 keys, whereas `sandbox.rs:118` rejects them with `CliError::Schema`.
- **Trigger / Impact:** Sandbox policy drift between CLI and MCP, double canonicalization overhead in MCP, and silent acceptance of malformed values on the 8 extra path keys in MCP.
- **Suggested Fix:** Move the 8 keys into `curvebook_platform::path_guard::PATH_PARAM_KEYS` with `RejectExternal` support in one shared sanitizer pass and delete both duplicates.

### CB-1069 — Live-attached `doc_inspect` performs N+1 synchronous `doc.export` RPCs per `ResultSheet`
- **Severity:** `P1`
- **Location:** `crates/mcp/src/live_inspect.rs:36-44,223-239` (`fetch_exported_result_sheet`, `build_live_overview_summary`)
- **Evidence:** Whenever `detail != InspectDetail::Compact` (including default `standard`), `build_live_overview_summary` issues a synchronous TCP `doc.export { format: "json" }` RPC for every `ResultSheet`, base64-decoding and deserializing dense `fitted_curves` solely to summarize the sheet.
- **Trigger / Impact:** Projects with 50+ result sheets trigger `O(R)` synchronous TCP round-trips and dense curve transfers on a single default `doc_inspect`.
- **Suggested Fix:** Return bounded scalar/tab summary metadata directly from desktop `doc.inspect` (or add `include_curves: false` / batch summary support).

### CB-1070 — Live-attached `open_file` parses `.prism`/`.pzfx`/`.xlsx`/`.csv`/`.tsv` locally, discards the document, and re-parses on desktop
- **Severity:** `P2` (downgraded from `P1` in Phase 0 triage)
- **Location:** `crates/mcp/src/formats/open.rs:93-108,521-565` (`handle_open_file`, `apply_imported_payload_live`)
- **Evidence:** Live-attached mode calls `import_registered_path_with_policy` (`:103`), reading and fully parsing the file in the MCP process, then sends `resolved_path` to desktop via `table.import*` so desktop reads and parses the file a second time while discarding the local parse.
- **Trigger / Impact:** Double disk I/O, CPU parsing, and peak memory on large imported files in live-attached MCP sessions.
- **Suggested Fix:** Short-circuit live-attached `.prism`/`.pzfx`/`xlsx`/`csv`/`tsv` imports directly to `apply_imported_payload_live` using `resolved_path`.

### CB-1071 — `render_preview` omits inline/wire byte budget enforcement and double-compiles `VisualScene` headlessly
- **Severity:** `P2`
- **Location:** `crates/mcp/src/formats/export.rs:42-119` (`handle_render_preview`)
- **Evidence:** Returns base64 PNG `ContentBlock::Image` without checking `MAX_INLINE_EXPORT_BYTES` / `MAX_TOOL_RESULT_WIRE_BYTES`. Headlessly, line 76 calls `compile_visual_scene_for_sheet` and line 90 calls `export_document_artifact`, compiling the scene twice.
- **Trigger / Impact:** High-resolution previews can overflow the 16 MiB MCP frame cap with an opaque framing error, and headless previews pay 2× scene compilation cost.
- **Suggested Fix:** Enforce `MAX_INLINE_EXPORT_BYTES` / `MAX_TOOL_RESULT_WIRE_BYTES` on live and headless previews, and render from the already-compiled scene (or return scene metadata from `export_document_artifact`).

### CB-1072 — `cmd_info::build_info_json` silently swallows `inspect_project_summary` errors and exits 0 with `{}`
- **Severity:** `P2`
- **Location:** `apps/curvebook-cli/src/cmd_info.rs:57-61` (`build_info_json`)
- **Evidence:** `let Ok(summary) = inspect_project_summary(doc, false, None, None) else { return json!({}); };`.
- **Trigger / Impact:** `curvebook-cli info <file> --json` prints `{}` and exits `0` on `inspect_project_summary` failures.
- **Suggested Fix:** Return `Result<Value, CliError>` from `build_info_json` and propagate `EngineError` via `?`.

### CB-1073 — Duplicated unpacked-dir and archive persistence logic in `cmd_commands.rs` vs `cmd_convert.rs`
- **Severity:** `P2`
- **Location:** `apps/curvebook-cli/src/cmd_commands.rs:674-739` (`persist_session_output`) vs `apps/curvebook-cli/src/cmd_convert.rs:406-447` (`export_from_document_with_policy`)
- **Evidence:** `persist_session_output` duplicates `.curvebook.d` policy dispatch and archive/template/delimited export handling from `export_from_document_with_policy` before falling back to it on line 723.
- **Trigger / Impact:** Write-guard or template persistence fixes must be applied twice, risking drift between `convert`/`batch` and `<command-id> --out`.
- **Suggested Fix:** Support `cbtemplate` in `export_from_document_with_policy` and route `persist_session_output` through it.

### CB-1074 — Redundant double `WorkdirGuard` construction in `run_mcp` and `run_script` (plus dead no-op)
- **Severity:** `P2`
- **Location:** `apps/curvebook-cli/src/main.rs:104-119` (`run_mcp`), `apps/curvebook-cli/src/cmd_run_batch/mod.rs:196,202-204` (`run_script`)
- **Evidence:** `run_mcp` constructs and drops `WorkdirGuard::new(workdir)?` (`:106`) then calls `state.set_workdir(Some(workdir))` (`:118`, opening it again) and has dead `let _ = curvebook_mcp::SERVER_NAME;` (`:104`). `run_script` builds `resolver` (`:196`) then ignores it to call `ExternalPathPolicy::workdir(...)` (`:203`) instead of `resolver.to_engine_policy()`.
- **Trigger / Impact:** Double directory canonicalization/open and a TOCTOU window between validation and policy attachment.
- **Suggested Fix:** Use `resolver.to_engine_policy()` in `run_script`, construct `WorkdirGuard` once in `run_mcp`, and delete line 104.

### CB-1075 — `ReadLineError::Oversized` maps to `ErrorCode::IoError`, forcing brittle substring matching in `execute_live_command_batch`
- **Severity:** `P2`
- **Location:** `crates/mcp/src/tools/gui_tools.rs:178-180,663` (`execute_live_command_batch`, `PooledControlConnection::send_request`)
- **Evidence:** Line 663 maps `ReadLineError::Oversized` to `ErrorCode::IoError`, forcing `:178-180` to match `lower_msg.contains("control response") && lower_msg.contains("exceeds")`.
- **Trigger / Impact:** Clients receive `io_error` instead of `resource_limit` on oversized control responses, and batch-rollback detection breaks if error wording changes.
- **Suggested Fix:** Emit `ErrorCode::ResourceLimit` for `ReadLineError::Oversized` at `:663` and match on `ErrorCode::ResourceLimit`.

### CB-1076 — Lockstep stringly-typed command, UI, and prompt tables scattered across `crates/mcp`
- **Severity:** `P2`
- **Location:** `crates/mcp/src/protocol/mod.rs:740-784`, `crates/mcp/src/tools/gui_tools.rs:274-279`, `crates/mcp/src/prompts.rs:48-200`, `crates/mcp/src/completions.rs:85-98`
- **Evidence:** `payload_reports_sheet_change` hardcodes 17 command IDs; `is_readonly_ui_catalog_command` hardcodes 5 UI command IDs instead of reading `ui_catalog::UI_COMMANDS`; prompt names, argument lists, and completions are maintained in 3 separate `match` blocks across `prompts.rs` and `completions.rs`.
- **Trigger / Impact:** Adding/renaming commands or prompts can silently drop `notifications/resources/list_changed` or break `completions/complete`.
- **Suggested Fix:** Consolidate prompts into one declarative `PromptSpec` table and derive read-only/sheet-mutation metadata from `UI_COMMANDS` / `CommandSpec`.

### CB-1077 — `gui_tools.rs` filename collision, duplicated `ResultSheet` JSON mirror in `resources.rs`, 6 hand-rolled CLI parsers, and `too_many_arguments` allows
- **Severity:** `P3`
- **Location:** `crates/mcp/src/gui_tools.rs` vs `crates/mcp/src/tools/gui_tools.rs`, `crates/mcp/src/resources.rs:723-805`, `crates/mcp/src/formats/open.rs:329,520`, `crates/mcp/src/tools/batch.rs:277`, `apps/curvebook-cli/src/{main.rs:132, cmd_convert.rs:585, cmd_commands.rs:189,257, cmd_info.rs, cmd_bench_perf.rs, cmd_run_batch/mod.rs:347}`
- **Evidence:** Two distinct files share the name `gui_tools.rs`; `resources.rs` manually mirrors `ResultSheet` fields and float validation in `FilteredResultSheetJson`; 6 CLI modules hand-roll flag-parsing loops; 3 functions suppress `too_many_arguments`.
- **Trigger / Impact:** Higher cognitive load, risk of `FilteredResultSheetJson` drifting from `curvebook_format`, and redundant CLI parsing boilerplate.
- **Suggested Fix:** Rename `tools/gui_tools.rs` to `live_control.rs`, move filtered `ResultSheet` export into `curvebook_format`, extract a small `FlagCursor` helper in `curvebook-cli`, and introduce context structs to remove the 3 `too_many_arguments` allows.

### CB-1078 — Pointer-address key in `preference_baselines` always misses on first save and leaks unbounded entries
- **Severity:** `P1`
- **Location:** `apps/curvebook/src/paths_and_prefs.rs:357-373` (`preference_baselines`, `record_preference_baseline`, `get_preference_baseline`), `apps/curvebook/src/desktop_host/runtime_events.rs:505,513-515,559-585` (`install_window_session`)
- **Evidence:** `install_window_session` records `std::ptr::from_ref(app) as usize` while `app` is on the stack (`:505,513-515`), then moves `app` into `self.windows` (`BTreeMap` on the heap at `:559-585`). On save, `get_preference_baseline(&win.app, paths)` hashes the heap address, always missing and falling back to `PreferenceBaseline::default_app()`, and entries are never evicted when windows close (or after `BTreeMap` node rebalances).
- **Trigger / Impact:** Breaks 3-way preference merge on every window's first save (Instance B clobbers Instance A's disk changes to `theme`/`locale`), leaks entries per opened window, and introduces ABA pointer-reuse collisions.
- **Suggested Fix:** Store `PreferenceBaseline` directly on `DesktopWindowSession` (or key by monotonic window ID and evict on close), never by `&UiApp` memory address.

### CB-1079 — `handle_menu_action` mutates `UiApp` on `UiCommand`/`UiDialogOpener` routes without rollback protection on recovery-journal failure
- **Severity:** `P2`
- **Location:** `apps/curvebook/src/desktop_host/runtime_events.rs:1103-1131` (`DesktopHostRuntime::handle_menu_action`) vs `apps/curvebook/src/desktop_host/session.rs:659-679` (`with_rollback_checkpoint`)
- **Evidence:** Both `UiCommand` and `UiDialogOpener` arms mutate `win.app` directly and then call `win.record_ui_mutation_checkpoint(...)` without wrapping in `with_rollback_checkpoint` (unlike `commit_ui_intent_batch` and `run_direct_live_mutation`).
- **Trigger / Impact:** If a mutating menu/shortcut action fails to renew its lease or write a recovery checkpoint, `handle_menu_action` returns `Err` while leaving the unjournaled mutation committed in memory (`R17.11` rollback gap).
- **Suggested Fix:** Route both arms through `win.with_rollback_checkpoint(...)`.

### CB-1080 — Every `project.save` checkpoints the crash-recovery journal twice
- **Severity:** `P2`
- **Location:** `apps/curvebook/src/desktop_host/runtime.rs:744,785` (`execute_native_save_at_path`), `apps/curvebook/src/desktop_host/session.rs:107-113,149,270-278,575-586` (`finish_desktop_command_bookkeeping`, `apply_control_journal_steps`, `dispatch_live_control_frame_with_hook`)
- **Evidence:** Native save runs `checkpoint_recovery_journal()` inside `finish_desktop_command_bookkeeping` (`session.rs:583`) and immediately calls it a second time at `runtime.rs:785`; `--control` save runs `checkpoint_session_into_journal` at `session.rs:149` and immediately calls `checkpoint_recovery_journal()` again at `session.rs:277`.
- **Trigger / Impact:** Every save serializes the full `.curvebook` archive and performs atomic write + fsync twice consecutively, doubling save latency on large projects.
- **Suggested Fix:** Consolidate post-save bookkeeping so `checkpoint_recovery_journal()` runs once after `set_file_path` and `refresh_cached_file_identity`.

### CB-1081 — `saved_export_figure_default` omitted from multi-window preference sync and new-window inheritance
- **Severity:** `P2`
- **Location:** `apps/curvebook/src/desktop_host/runtime.rs:1021-1068` (`sync_preferences_from_window`), `apps/curvebook/src/desktop_host/runtime_events.rs:516-525` (`install_window_session`)
- **Evidence:** Both functions manually copy 8 preference fields and omit `saved_export_figure_default`, even though `DesktopPrefFingerprint`, `intent_dispatch.rs`, and `paths_and_prefs.rs` all track and persist it.
- **Trigger / Impact:** Sticky Export Figure defaults changed in Window 1 never propagate to open or newly created windows.
- **Suggested Fix:** Extract a single `copy_window_preferences(dst: &mut UiApp, src: &UiApp)` helper including `saved_export_figure_default` and call it from both sites.

### CB-1082 — `--ttf-font` is read from disk twice on startup (wasted I/O up to 64 MiB + TOCTOU)
- **Severity:** `P2`
- **Location:** `apps/curvebook/src/main.rs:272,372-379` (`launch_application_with_env`), `apps/curvebook/src/paths_and_prefs.rs:301-306` (`load_validated_ttf_font`)
- **Evidence:** Line 272 reads up to 64 MiB and validates the TTF file via `load_validated_ttf_font`, discards `(Vec<u8>, TrueTypeFontInfo)`, and lines 372–379 read the same path from disk a second time without re-validating.
- **Trigger / Impact:** Double startup disk I/O and a TOCTOU window between validation and `build_egui_font_definitions`.
- **Suggested Fix:** Retain the validated `Vec<u8>` from line 272 and pass it directly to `run_native_desktop_with_control`.

### CB-1083 — Redundant JSON round-tripping in `live_control/ui_dispatch.rs` and synthetic plaintext-token re-auth hack in `desktop_host/session.rs`
- **Severity:** `P2`
- **Location:** `apps/curvebook/src/live_control/ui_dispatch.rs:85-93,147-155,445-484,579-602,1203-1250`, `apps/curvebook/src/desktop_host/session.rs:227-228,261-267,282` (`build_control_reauth_line`)
- **Evidence:** `prepare_settled_live_request_bytes` parses, injects screenshot defaults, re-serializes, and `flush_deferred_live_requests` immediately re-parses (even though `handle_live_ui_screenshot` already computes the exact same defaults); a single 16 MiB frame is parsed 3–5×. `dispatch_live_control_frame_with_hook` synthesizes a plaintext bearer-token `{"id":"__reauth__","method":"auth",...}` line on every frame and strips the first response line.
- **Trigger / Impact:** UI-thread CPU/memory churn on large `--control` payloads and fragile protocol-layering debt.
- **Suggested Fix:** Delete `prepare_settled_live_request_bytes`, cache parsed `ControlFrameKind`/`ControlRequest` on `LiveControlRequest`, and pass `conn_authenticated: bool` into `serve_control_stream_with_quit_and_hook` to eliminate `build_control_reauth_line`.

### CB-1084 — Duplicated Unix UID and private-directory security checks between `apps/curvebook/src/paths_and_prefs.rs` and `curvebook-platform::private_fs`
- **Severity:** `P2`
- **Location:** `apps/curvebook/src/paths_and_prefs.rs:163-238,273-277` vs `crates/platform/src/private_fs.rs:91-120`
- **Evidence:** `paths_and_prefs.rs` re-implements ~75 lines of `/proc/self` + `id -u`, ownership/mode `0o077` verification, and `XDG_RUNTIME_DIR`/`TMPDIR` fallback logic already in `curvebook_platform::private_fs`, and already drifts by omitting `XDG_CONFIG_HOME` symlink/ownership validation (`:273-277`).
- **Trigger / Impact:** Security-sensitive path/permission checks maintained in two places with drift.
- **Suggested Fix:** Export the Unix private-directory helpers from `curvebook_platform::private_fs` and reuse them in `paths_and_prefs.rs`.

### CB-1085 — Duplicated crash-recovery contention matching and isolated-fallback orchestration across `main.rs` and `desktop_host/`
- **Severity:** `P2`
- **Location:** `apps/curvebook/src/main.rs:185-194,443-531`, `apps/curvebook/src/desktop_host/runtime_events.rs:248-280`, `apps/curvebook/src/desktop_host/recovery.rs:127-129,154-158`
- **Evidence:** The 3-branch open/isolate recovery orchestration, 3 lease-contention error substrings, and `now_epoch_ms`/`current_epoch_ms` are copy-pasted across `main.rs` and `desktop_host/`.
- **Trigger / Impact:** Lock-contention wording or fallback policy changes can silently diverge between startup recovery and secondary-window recovery.
- **Suggested Fix:** Extract a single `open_or_isolate_recovery_dir` helper in `desktop_host/recovery.rs`, reuse `current_epoch_ms`, and match on a typed contention error variant (see `CB-933`).

### CB-1086 — `mac_menu.rs` unbounded menu queue, leaked `egui::Context` static, hardcoded 16-locale tables, and misplaced cross-platform `OsOpenFileQueue`
- **Severity:** `P2`
- **Location:** `apps/curvebook/src/mac_menu.rs:18-66,253,370-403,792-1021`, `apps/curvebook/src/gui_window.rs:611-620`
- **Evidence:** `MAC_MENU_EVENT_QUEUE` is unbounded; `MAC_MENU_REPAINT_CTX` is never cleared in `finish_exit` (pinning `egui::Context` in a static); `localized_app_submenu_labels` / `localized_window_submenu_title` hardcode 16-locale tables outside `i18n`; line 253 has dead `let _ = Code::KeyA;`; cross-platform `OsOpenFileQueue` + URL parser live inside `mac_menu.rs` (1,332L).
- **Trigger / Impact:** Static `egui::Context` retention after exit, locale drift, and confusing module boundaries.
- **Suggested Fix:** Cap `MAC_MENU_EVENT_QUEUE`, clear `MAC_MENU_REPAINT_CTX` in `finish_exit`, move menu strings into `curvebook_ui_egui::i18n`, delete line 253, and extract `os_open_file.rs`.

### CB-1087 — Dead redundant branch in `dispatch_key_event` and inconsistent `CI` env handling in duplicated display-server check
- **Severity:** `P3`
- **Location:** `apps/curvebook/src/gui_window/intent_dispatch.rs:585-614`, `apps/curvebook/src/gui_window/scale_and_app.rs:478-490`, `apps/curvebook/src/main.rs:121-141`
- **Evidence:** In `intent_dispatch.rs:589-613`, both `if` blocks execute the identical `self.execute_menu_command(...)` body, making the 18-line command whitelist dead code. `scale_and_app.rs:478-490` duplicates `has_native_display_server` from `main.rs` and checks `var_os("CI").is_none()` instead of `parse_env_truthy`, suppressing error dialogs when `CI=0`/`CI=false`.
- **Trigger / Impact:** Misleading dead code and inconsistent error-dialog suppression on `CI=0`.
- **Suggested Fix:** Collapse `intent_dispatch.rs:589-613` to one `if !already_queued_edit_params` check and share one `has_native_display_server` + truthy `CI` helper.

### CB-1088 — Monolithic `CurveBookNativeApp` (39 fields), 298-line `dispatch_native_file_command_with_params`, and duplicated clipboard metadata JSON
- **Severity:** `P3`
- **Location:** `apps/curvebook/src/gui_window.rs:65-107`, `apps/curvebook/src/desktop_host/runtime.rs:323-621`, `apps/curvebook/src/desktop_host/runtime_events.rs:1282-1357`
- **Evidence:** `CurveBookNativeApp` flattens 6 unrelated subsystems into 39 fields; `dispatch_native_file_command_with_params` inlines ~20 file/import/export flows; `handle_clipboard_copy` and `handle_clipboard_copy_for_slides` duplicate the 12-field `ClipboardBundle` JSON metadata map.
- **Trigger / Impact:** Risk of missed state resets on window switch and metadata drift between clipboard endpoints.
- **Suggested Fix:** Group `CurveBookNativeApp` into cohesive sub-structs, split `dispatch_native_file_command_with_params` by category, and extract `clipboard_bundle_meta_json`.

### CB-1089 — Silent I/O error swallowing (fail-open) in `xtask` lint-policy and test-binary gates
- **Severity:** `P1`
- **Location:** `xtask/src/layers/lint_policy.rs:141,154,189,235` (`check_integration_test_binaries_cached`, `check_lint_policy_cached`)
- **Evidence:** Four sites discard `read_dir_paths_sorted` / `walk_file_paths` errors (`if let Ok(...)`, `else { continue }`, `let _ = ...`, `.unwrap_or_default()`), unlike `layers/mod.rs:92` (`walk_rs_fail_closed`) which records `io-error` violations.
- **Trigger / Impact:** Unreadable directories or walk errors silently bypass `test-binary-sprawl`, `banned-test-filename`, and `indexing_slicing` gates instead of failing closed.
- **Suggested Fix:** Record `push_hyg(violations, rel, 1, "io-error", err)` on every `Err` from `read_dir_paths_sorted` / `walk_file_paths`.

### CB-1090 — `check_pdf_metadata` silently swallows PDF header/parse errors as zero brand hits
- **Severity:** `P1`
- **Location:** `xtask/src/brands.rs:1959,1963,2067` (`check_svg_metadata`, `check_html_metadata`, `check_pdf_metadata`)
- **Evidence:** `check_pdf_metadata` wraps `check_pdf_metadata_checked(source, pdf_bytes).unwrap_or_default()`, returning empty hits when `%PDF-` is missing; called by `brand_surface_sweep.rs:327,332,336`.
- **Trigger / Impact:** Truncated, empty, or corrupt PDF/SVG/HTML payloads silently pass `brand_surface_sweep` with zero hits instead of failing.
- **Suggested Fix:** Expose `check_*_metadata_checked` as `pub` and assert `Ok(hits)` in callers (or emit a fail-closed `BrandHit` on `Err`).

### CB-1091 — `xtask telemetry` network-primitive scan omits `tools/` workspace crates
- **Severity:** `P1`
- **Location:** `xtask/src/telemetry.rs:263` (`check_rust_network_primitives`)
- **Evidence:** Scans only `["crates", "apps"]`, whereas `check_banned_crates` (`:82`) scans all workspace `Cargo.toml`s including `tools/`.
- **Trigger / Impact:** `std::net` / non-loopback sockets added to `tools/interop-corpus` or future `tools/*` crates bypass the zero-egress gate.
- **Suggested Fix:** Change `["crates", "apps"]` to `["crates", "apps", "tools"]`.

### CB-1092 — `xtask cleanroom` scans `.tar.gz`/`.tgz` archives as raw compressed bytes instead of decompressing or rejecting them
- **Severity:** `P1`
- **Location:** `xtask/src/cleanroom.rs:174` (`scan_non_zip_bytes`)
- **Evidence:** Explicitly excludes `.tar.gz`/`.tgz` from `inflate_gzip_bounded(bytes)` (`!lp.ends_with(".tar.gz") && !lp.ends_with(".tgz")`) and falls through to `scan_text_bytes` on raw compressed bytes.
- **Trigger / Impact:** A `.tar.gz`/`.tgz` committed to the repo or nested inside a dist ZIP skips decompression, allowing forbidden notices/paths to pass undetected.
- **Suggested Fix:** Decompress `.tar.gz`/`.tgz` via `inflate_gzip_bounded` and inspect entries/bytes, or fail closed on uninspected compressed tarballs.

### CB-1093 — `xtask secrets` line-based Rust parser misses `rustfmt`-wrapped and `String::from` secret assignments
- **Severity:** `P2`
- **Location:** `xtask/src/secrets.rs:351-391` (`detect_inline_secret_assignment`)
- **Evidence:** Scans one trimmed line at a time, requiring all-uppercase `lhs` (`:378`) and `raw_rhs` on the same line starting with a string/char literal (`:389`).
- **Trigger / Impact:** Multi-line `rustfmt`-wrapped `const API_KEY: &str =\n "...";`, `let api_key = "..."`, or `String::from("...")` silently evade the inline secret gate.
- **Suggested Fix:** Tokenize `.rs` files via `rust_lex::RustLexer` (or join statements through `;`) and inspect string-literal arguments inside constructors.

### CB-1094 — Monolithic `xtask` gate files (`brands.rs` 3,028L, `release_scan.rs` 1,674L, `telemetry.rs` 1,263L, `design_tokens.rs` 1,156L) with unchecked allowlist paths
- **Severity:** `P2`
- **Location:** `xtask/src/brands.rs:89-118,264-895,1632-2069`, `xtask/src/release_scan.rs:1-1674`
- **Evidence:** `brands.rs` bundles 8 binary metadata parsers, markup/PDF scanning, Rust/MCP scanning, dist visiting, and hardcoded repo allowlist paths; `release_scan.rs` mixes CLI, SBOM/MCPB validation, 5 unpackers, and `CombinedDistVisitor`.
- **Trigger / Impact:** High maintenance/review friction and allowlist paths that can silently stale on file renames.
- **Suggested Fix:** Split `brands.rs` and `release_scan.rs` into submodules and add a unit test asserting all hardcoded allowlist paths exist.

### CB-1095 — Triplicated top-level delimiter splitters and duplicated Rust-expression helpers across `xtask/src/`
- **Severity:** `P2`
- **Location:** `xtask/src/telemetry.rs:453,460,489,508,590`, `xtask/src/design_tokens.rs:36,561,565,586,614,627`, `xtask/src/citations/oracles.rs:379`, `xtask/src/status/workflow_runs.rs:98`
- **Evidence:** Three hand-rolled delimiter splitters (with `telemetry.rs:489` forgetting `{}` brace tracking), duplicated outer-paren/cast strippers, `design_tokens::has_word` duplicating `scan_util::words_has`, `telemetry::skip_ws_ascii` duplicating `rust_lex::skip_ws`, and three `fn` span scanners.
- **Trigger / Impact:** Violates `AGENTS.md` ("Keep `xtask` thin: reuse `scan_util.rs`") and causes brace-tracking drift in `telemetry.rs`.
- **Suggested Fix:** Consolidate `split_top_level_delim`, `unwrap_outer_parens`, and `strip_trailing_as_cast` in `rust_lex.rs`, and reuse `scan_util::words_has` / `rust_lex::skip_ws`.

### CB-1096 — `xtask design-tokens` skips test files via filename heuristics instead of `CfgTestSubmoduleCache`
- **Severity:** `P2`
- **Location:** `xtask/src/design_tokens.rs:88` (`scan_sources`)
- **Evidence:** Uses `rel.ends_with("/tests.rs") || rel.contains("/tests/")` instead of `rust_lex::CfgTestSubmoduleCache::is_cfg_test_only_submodule` (used by `telemetry.rs:270`).
- **Trigger / Impact:** `#[cfg(test)] mod foo_tests;` files are scanned as production code (false positives), while a non-test file named `tests.rs` would be exempted.
- **Suggested Fix:** Filter `#[cfg(test)]`-only submodules via `CfgTestSubmoduleCache`.

### CB-1097 — Two parallel, divergent strict-`xfail` implementations sharing the type name `XfailEntry` in `crates/testkit`
- **Severity:** `P2`
- **Location:** `crates/testkit/src/xfail.rs:11-72` vs `crates/testkit/src/metamorphic/runner.rs:1041-1125`
- **Evidence:** Both define `pub struct XfailEntry` for `CB-*` strict xfail tracking; `xfail.rs` validates `CB-<digits>` IDs and non-empty failure details while `metamorphic::runner::XfailLedger` validates neither.
- **Trigger / Impact:** Confusing dual APIs with the same struct name in one crate and unvalidated ledger IDs in `XfailLedger`.
- **Suggested Fix:** Unify both under `crates/testkit/src/xfail.rs` and reuse `is_valid_ledger_id` / `evaluate_strict_xfail`.

### CB-1098 — Duplicated `DataSheet` builder and `TableArchetype` transform dispatch in `crates/testkit`
- **Severity:** `P2`
- **Location:** `crates/testkit/src/metamorphic/runner.rs:50-99,467` (`transform_shift_y`, `transform_scale_y`, `build_column_sheet`) vs `crates/testkit/src/harness.rs:154` (`column_sheet_with_hint`)
- **Evidence:** `build_column_sheet` verbatim duplicates `harness::column_sheet_with_hint`; `transform_shift_y` and `transform_scale_y` repeat the same 6-arm `TableArchetype` match.
- **Trigger / Impact:** Redundant fixture/transform code in `crates/testkit`.
- **Suggested Fix:** Delegate `build_column_sheet` to `harness::column_sheet_with_hint` and extract a shared `map_sheet_y` helper.

### CB-1099 — Duplicated elapsed-time parsing in `tools/interop-corpus` copied from `crates/format`
- **Severity:** `P2`
- **Location:** `tools/interop-corpus/src/conformance/fidelity.rs:553-586` (`elapsed_unit_seconds_factor`, `parse_elapsed_hms_to_unit`) vs `crates/format/src/prism/schema.rs:720-758`
- **Evidence:** Verbatim copy-paste of `pub(crate)` helpers from `curvebook-format`, which `tools/interop-corpus` already depends on.
- **Trigger / Impact:** Unit/HMS parsing changes in `curvebook-format` silently drift from the interop fidelity verifier.
- **Suggested Fix:** Make both helpers `pub` in `crates/format/src/prism/schema.rs` and delete the copies in `fidelity.rs`.

### CB-1100 — Dead `#[allow(dead_code)]` public functions in `xtask/src/status/workflow_runs.rs` and raw `read_dir` in `xtask/src/msix.rs`
- **Severity:** `P3`
- **Location:** `xtask/src/status/workflow_runs.rs:64-67,148-173` (`collect_workspace_tests`, `scan_human_wf_completion`), `xtask/src/msix.rs:105-109,161`
- **Evidence:** Both functions in `workflow_runs.rs` have zero callers (superseded by `collect_workspace_tests_and_wf`); `msix.rs:105-109` hand-rolls `read_dir` + sort instead of `scan_util::read_dir_paths_sorted`.
- **Trigger / Impact:** Dead code and unnecessary `#[allow(dead_code)]` suppressions.
- **Suggested Fix:** Delete both dead functions and reuse `scan_util::read_dir_paths_sorted` in `msix.rs`.

### CB-1101 — Oversized `tools/interop-corpus/src/lib.rs` (1,588L) and `#[allow(clippy::too_many_arguments)]` sprawl across tooling/testkit
- **Severity:** `P3`
- **Location:** `tools/interop-corpus/src/{lib.rs:1-1588, conformance/diagnostics.rs:72, conformance/pipeline.rs:409}`, `xtask/src/docs_site/sitemap.rs:1063`, `crates/testkit/src/{metamorphic/applicability.rs:270, relations.rs:156}`
- **Evidence:** `interop-corpus/src/lib.rs` bundles CLI, provenance TSV parsing, discovery, orchestration, and 897 lines of inline tests; 5 tooling/testkit functions suppress `too_many_arguments` with 8+ loose params.
- **Trigger / Impact:** Reduced readability and parameter-threading noise.
- **Suggested Fix:** Extract `interop-corpus`'s inline tests/discovery into submodules and group parameters into small context structs to remove the 5 `too_many_arguments` allows.

### CB-1102 — Shared Welch helpers treat an overflowed (`+Inf`) variance/SD as zero, so RM post-hoc `welch_two_slice_stats` reports `se = 0` (p = 0) instead of `se = Inf`
- **Severity:** `P2`
- **Location:** `crates/stats/src/common.rs:921-945` (`scaled_satterthwaite`, `welch_se_and_df_from_sds`), `crates/stats/src/anova/posthoc.rs:118-127` (`welch_two_slice_stats`), `crates/stats/src/anova/sheet/one_way.rs:1903-1912` (`append_welch_linear_trend`)
- **Evidence:** `scaled_satterthwaite` maps every term through `clean = |v| if v.is_finite() && v > 0.0 { v } else { 0.0 }`, so a `+Inf` variance term is silently dropped; `welch_se_and_df_from_sds` returns `None` when `s_max` is non-finite (doc says "None when both SDs are zero"). The new `welch_two_slice_stats` takes `sd = ma.sample_sd()?` (which is `scale * sqrt(css_s/(n-1))` and overflows to `+Inf` once the true SD exceeds `f64::MAX`) and then does `welch_se_and_df_from_sds(..).unwrap_or((0.0, dfa.max(dfb)))`, i.e. an infinite SD becomes `se = 0.0`. The replaced code used `va = ma.css / (n-1) / n` (`css` is `+Inf` on overflow) and `welch_stats_from_weighted_terms` kept `v_sum = Inf`, giving `se = Inf` (conservative). `zero_se_stat_p` / `diff / se` then turn the new `se = 0` into `|t| = Inf`, `p = 0`. Same `Inf`-as-zero masking applies to every `welch_satterthwaite_terms` caller (pitfall #22 NaN/Inf masking); U038 adds `append_welch_linear_trend`, which now computes `s_max` over finite SDs only, so a group with `sd = +Inf` yields an `Inf` term that `scaled_satterthwaite` zeroes (old code: `var_l = Inf`, `se = Inf`, `F = 0`, `P = 1`; new: finite `se` from the other groups, inflated `F`, small `P`), and when every SD is non-finite `s_max = 0` gives `se = 0`, `F = Inf`, `P = 0`. Regression of CB-880 (#367).
- **Trigger / Impact:** Two-way RM ANOVA with a between-subject factor (`ColumnFactorMatched`, target factor 0) whose subject-marginal values for one level span e.g. `[-1.5e308, 1.5e308]` (SD 2.1e308 > `f64::MAX`) and another level `[0, 1]`: the Welch between-level contrast now gets `se = 0`, `p = 0` ("highly significant") where the old code gave `se = Inf`, `p = 1`. Only near-overflow data (pitfall #19 `1e308` class), but the result flips from conservative to maximally anti-conservative.
- **Suggested Fix:** In `welch_two_slice_stats` (and `welch_se_and_df_from_sds`), distinguish `!s_max.is_finite()` from `s_max == 0` — return `(Inf, df)` or a typed error for non-finite SDs; in `scaled_satterthwaite` propagate `+Inf`/`NaN` terms (return `se = Inf`/`NaN`) rather than zeroing them. Add a 1e308 regression test.

### CB-1103 — CMH auto-count detector still uses the old lenient/off-by-one rule, so a column it auto-selects is then hard-rejected by the new strict `validate_integer_count`
- **Severity:** `P2`
- **Location:** `crates/stats/src/categorical/cmh.rs:444-456` (`column_is_valid_auto_count`) vs `crates/stats/src/categorical/cmh.rs:529` and `crates/stats/src/categorical/sheet.rs:696-703` (`validate_integer_count`)
- **Evidence:** #367 replaced `parse_nonneg_int_count` (tolerance `(v - v.round()).abs() > 1e-9`, bound `v > u64::MAX as f64`) with the strict `validate_integer_count` (`v.fract() != 0.0 || v >= 2^64`) for the per-row count parse, but left the identical old predicate inline in `column_is_valid_auto_count` (line 451). The auto-detector (used when `CmhSpec::count_column` is `None`, line 487) therefore accepts near-integer values (e.g. `3.0000000000000004`) and exactly `2^64`, selects the column as the frequency weight, and the extraction loop then calls `validate_integer_count(v, "cmh_count")?` (line 529) on the same value, which returns `InvalidParameter`. Before #367 both sides agreed (lenient), so the value was accepted and rounded; the two predicates now disagree. Regression of CB-877 (#367).
- **Trigger / Impact:** Multiple-variables table with three categorical columns and a continuous/calculated column titled "Count" whose cells come from a formula such as `=0.1*30` (stored as `3.0000000000000004`). With no explicit `count_column`, CMH auto-selects "Count" and the whole analysis fails with `InvalidParameter { name: "cmh_count" }` instead of either using the column (old behaviour) or declining to auto-select it and weighting each row 1. User-visible hard failure introduced by the fix; the auto-detector also keeps the CB-877 `2^64` off-by-one.
- **Suggested Fix:** Make `column_is_valid_auto_count` call `validate_integer_count(v, "cmh_count").is_ok()` so detection and parsing share one predicate; add a regression test with a near-integer "Count" column and no explicit `count_column`.

### CB-1104 — `Rgba8::from_hex` accepts a leading `+` in each byte pair, so malformed colours like `#+F+F+F` parse as `#0F0F0F`
- **Severity:** `P3`
- **Location:** `crates/palette/src/space.rs:40-58` (`Rgba8::from_hex`); caller `crates/text/src/markup/parser.rs:214-228` (`parse_hex_rgba8`)
- **Evidence:** `from_hex` only checks `raw.len()` (6 or 8 bytes) and then parses each 2-byte slice with `u8::from_str_radix(.., 16)`. `from_str_radix` for unsigned integers accepts an optional leading `+` sign, so the slice `"+F"` parses to `15`. Nothing in `from_hex` requires every byte to be an ASCII hex digit. `crates/format/src/richtext.rs:291` guards with `is_ascii_hexdigit()` before calling, but `crates/text/src/markup/parser.rs:216-227` (`parse_hex_rgba8`) only checks `is_ascii()` before delegating, and `from_hex` is a public API of the palette crate.
- **Trigger / Impact:** Markup colour `#+F+F+F` (or `+0+0+0+0` for an 8-digit form) is accepted and rendered as `#0F0F0F` / transparent black instead of being rejected as an invalid colour, which hides typos in user-entered colour specs. No crash; only the validation is wrong.
- **Suggested Fix:** In `from_hex`, reject unless `raw.bytes().all(|b| b.is_ascii_hexdigit())` (as `richtext::parse_hex_color` already does), and add `"+F+F+F"` to the `hex_parsing_and_formatting_round_trip` negative cases.

### CB-1105 — `check_scalar_relation` applies an unscaled `abs_tol` to `ScaledBy(factor)`, so the `1e-200` stress Scale-Y relation passes for any value near zero
- **Severity:** `P3` (adjusted from `P2` in verification)
- **Location:** `crates/testkit/src/metamorphic/runner.rs:602-607` (`check_scalar_relation`, `ScalarExpectation::ScaledBy`); caller `crates/engine/tests/core_suite/metamorphic_coherence.rs:221-238`
- **Evidence:** For `ScaledBy(factor)` the check is `approx_eq(actual, base_val * factor, check.abs_tol, check.rel_tol)`, and `approx_eq` (`crates/testkit/src/metrics.rs:16-24`) accepts `|diff| <= abs_tol.max(rel_tol * scale)`. The absolute tolerance is not multiplied by `factor`. The two-group driver runs `ShiftFunction` with `ScaledBy(scale)` and the stress tier `(atol, rtol) = (1e-7, 1e-6)` over `stress_scale_y_factors() = [2^900, 1e-200]`. At `scale = 1e-200` the expected `ShiftMedian` is about `1e-200 * O(1)`, so `limit = 1e-7` and any `actual` in `[-1e-7, 1e-7]` passes. That includes `0.0`, a wrong sign, or a value off by 1e100.
- **Trigger / Impact:** Introduce a scale-equivariance bug in the shift-function estimator, for example a flush of results below `1e-15` to zero (the absolute denominator floor of pitfall #22). The `two_group/shift_function/scale_y/stress/1e-200` case still passes, so the stress tier gives no protection at small scales, which is exactly the regime it exists to cover. Any other `ScaledBy` user with a nonzero `abs_tol` has the same gap.
- **Suggested Fix:** In `ScaledBy`, scale the absolute tolerance (`check.abs_tol * factor.abs()`), or reject `abs_tol > rel_tol * |expected|` for that expectation. Alternatively make the engine driver pass `abs_tol: 0.0` for `ScaledBy` stress cases. Add a testkit unit test showing that `ScaledBy(1e-200)` rejects `actual = 0.0` for a nonzero base.

### CB-1106 — Coherence check `ci_inverted` uses an absolute `1e-12` slack, so inverted CIs are undetected on the `1e-200` stress-scaled sheets it is run on
- **Severity:** `P3`
- **Location:** `crates/testkit/src/metamorphic/runner.rs:686-691` (`check_tab_cells`)
- **Evidence:** A finite CI is flagged only when `*lo > *hi + 1e-12`. The engine metamorphic driver calls `check_coherence_ok` on every transformed sheet, including `transform_scale_y(.., 1e-200, ..)` outputs (`crates/engine/tests/core_suite/metamorphic_coherence.rs:222-228`, `371`, `637-641`). At that scale every CI bound is about `1e-200`, so an inverted interval such as `[2e-200, 1e-200]` satisfies `lo <= hi + 1e-12` and is reported as coherent. The slack is absolute rather than relative to `max(|lo|, |hi|)` (pitfall #22, scale-relative tolerances).
- **Trigger / Impact:** A kernel that swaps CI bounds only after scaling, for example through a sign or ordering bug in a small-magnitude branch, passes the "universal" coherence pass on the 1e-200 stress tier. Test-only, so the impact is a false negative in a guard.
- **Suggested Fix:** Use a relative slack such as `*lo > *hi + 1e-12 * lo.abs().max(hi.abs())` (or exact `lo > hi`), and add a `check_result_sheet_coherence` unit test with an inverted CI at `1e-200` magnitude.

### CB-1107 — `check_correlation_diagonal_sanity` indexes `rows[j][i]` before row `j` is length-checked, so a ragged `corr-matrix-r` panics instead of reporting `corr_matrix_not_square`
- **Severity:** `P3`
- **Location:** `crates/testkit/src/metamorphic/runner.rs:899-930` (`check_correlation_diagonal_sanity`)
- **Evidence:** The loop checks only `tab_r.rows[i].len() != n` for the current row `i` (line 903), then for `j in (i + 1)..n` reads `tab_r.rows[j][i]` (line 919). Row `j` has not been length-checked yet (that happens on a later outer iteration), so a short later row is indexed out of bounds. The function exists to turn a malformed matrix into a `corr_matrix_not_square` violation, but the first ragged row after row 0 aborts the whole coherence pass with an index panic instead.
- **Trigger / Impact:** A correlation result whose `corr-matrix-r` tab has rows of lengths `[3, 0, 3]` (for example a kernel that emits an empty row for an all-missing variable): at `i = 0`, row 0 passes the length check and `j = 1` reads `rows[1][0]`, which panics. The engine metamorphic correlation driver (`metamorphic_coherence.rs:621-689`) reports an opaque index panic rather than the intended typed violation, and the remaining violations for that sheet are lost. Test-only.
- **Suggested Fix:** Validate that every row has length `n` before the pairwise loop (collect `corr_matrix_not_square` violations and skip the symmetry pass if any row is ragged), or use `.get(j).and_then(|r| r.get(i))`.

### CB-1108 — Strict `XfailLedger` never reports ledger entries whose `case_key` is never evaluated, so a renamed case silently retires an xfail
- **Severity:** `P3`
- **Location:** `crates/testkit/src/metamorphic/runner.rs:1073-1124` (`XfailLedger::evaluate`, `assert_outcomes`); entries at `crates/engine/tests/core_suite/metamorphic_coherence.rs:38-79`
- **Evidence:** `assert_outcomes` only inspects the outcomes it is handed; it never checks that each `XfailEntry` in the ledger matched an evaluated case. The engine keys are built from formatted strings (`format!("two_group/{sub}/scale_y/{tier}/{scale:.0e}")`, line 224), so the ledger keys `".../stress/8e270"` and `".../stress/1e-200"` depend on the sub-method slug, the tier name and the `:.0e` rendering of `stress_scale_y_factors()`. If any of those changes (or the applicability table stops marking `ScaleY` applicable for that method), the entry is never looked up, the case either passes or fails as an untracked case, and the stale entry remains forever. The module doc promises the ledger "turns red as soon as a tracked CB-* bug is fixed", which holds only while keys stay in sync. This is distinct from CB-1097 (two divergent implementations): neither implementation has a used-entry check.
- **Trigger / Impact:** Rename the `unpaired_t` slug or change the stress factor from `2^900` to `2^901` (renders `2e271`): the three `CB-R28-17-01` entries silently stop being checked; if the case still fails it is reported as an unexpected failure (noisy but visible), but if the underlying overflow was also fixed the ledger entries are never flagged for removal, defeating the strict-xfail contract. Test-only bookkeeping gap.
- **Suggested Fix:** Track matched keys in `evaluate` (or have `assert_outcomes` take the ledger prefix for the suite) and fail when any ledger entry under that suite prefix was not evaluated; also reject duplicate `case_key`s at construction.

### CB-1109 — `dose_response_5pl` fixture claims generating parameters that do not reproduce its data
- **Severity:** `P3`
- **Location:** `crates/testkit/src/wf_datasets.rs:653-677` (`dose_response_5pl`)
- **Evidence:** The comment at line 657 states the data were "Generated with Bottom=4, Top=104, LogXb=-5.4, Hill=1.35, Symmetry=1.8 plus small deterministic replicate spreads". Evaluating the 5PL curve with those values gives a mean response at `log10 x = -6` of 6.7 (`Y = B + (T-B)/(1+10^((LogXb-x)*H))^S`), 36.8 (symmetry as `1/S`), 12.1 (EC50-parameterised form with `LogXb = -5.4` as LogEC50) or 24.7, and at `-5` of 67.4 / 90.9 / 83.6 / 78.1. The fixture rows are 42.1 and 84.6. The `-4` row (99.2) is also well below every variant's 101.7-103.3. No common 5PL parameterisation matches the stated generator, so the provenance note is wrong. By contrast the other fixtures' stated properties check out: Michaelis-Menten `Vmax`/`Km`, the 2x2 `OR ≈ 8.14`, and the qPCR `ΔΔCt = -2`.
- **Trigger / Impact:** No test currently asserts recovery of these parameters (`human_wf_13_18.rs:555` compares against a headless `Session` fit), so nothing fails today. A contributor adding a 5PL parameter-recovery check or a D1 sanity test from this note (Bottom≈4, LogXb≈-5.4) would get a false failure or loosen tolerances to pass. This is a misleading provenance claim on a shared numerical fixture.
- **Suggested Fix:** Regenerate the rows from the stated parameters with an explicit formula, or replace the comment with the parameterisation and values that actually produced the data (or drop the generator claim).

### CB-1110 — CB-989 fix moved PowerAnalysis, LinearRegression and Transform checks into match arms the dispatcher never reaches
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/analysis/mod.rs:1249-1273` (`validate_analysis_spec_semantics`); `crates/engine/src/cmd/analysis/descriptive.rs:598-620`; `crates/engine/src/cmd/analysis/regression_fit.rs:738-772`
- **Evidence:** #364 deleted these checks from `apply_descriptive_overrides` / `apply_regression_fit_overrides` / `apply_transform_custom_overrides`: PowerAnalysis `info_sheet_id`, `assumed_true_effect[_range]` (finite, `lo <= hi`), `assumed_effect_source` <= 512 B; LinearRegression `fixed_point`, Deming `resolved_lambda`; Transform `every_k_rows`, `sample_size`, `row_count`, `replicates` >= 1. It re-added them as new arms in `validate_descriptive_spec_semantics` (`AnalysisKind::PowerAnalysis`) and `validate_regression_fit_spec_semantics` (`AnalysisKind::LinearRegression`, `AnalysisKind::Transform`). The only caller, `validate_analysis_spec_semantics` (mod.rs:1249), sends a kind to `descriptive::` only for Outlier/RowStatistics/Frequency/Descriptive/PValueStack/MonteCarlo, and to `regression_fit::` only for CurveCalculus/Nonlinear/Spline/AUC. `PowerAnalysis`, `LinearRegression` and `Transform` fall into `_ => Ok(())`, so the new arms never run and the old checks are gone. The new test `raw_analysis_spec_enforces_all_semantic_validation_rules` (statistical_analyses_and_validation.rs:1697) does not catch this. Its PruneRows, RandomSample and Simulate cases omit required fields (`average_window`, `seed`, `x_min`, ...), so `deserialize_strict` returns BadInput before any semantic rule runs, and `assert_bad_inputs` checks only the error code. Regression of CB-989 (#364).
- **Trigger / Impact:** `transform.run {"kind":"prune_rows","every_k_rows":0}`, `stats.run` LinearRegression with `deming_error: {"VarianceRatio":{"lambda":-1}}`, or PowerAnalysis with `assumed_true_effect_range: [2,1]` used to return BadInput with a pointer. Now (on both the params path and the raw-`spec` path) the command succeeds, creates a result sheet and marks the document dirty and undoable, and recalc then produces a `Failed` sheet from the kernel error (`FitError::InvalidParameter`, `TransformError::InvalidSpec`). `analysis.updateParams` likewise accepts these values on existing sheets.
- **Suggested Fix:** Add `AnalysisKind::PowerAnalysis(_)` to the `descriptive::` arm and `AnalysisKind::LinearRegression(_) | AnalysisKind::Transform(_)` to the `regression_fit::` arm of `validate_analysis_spec_semantics`, and make the dispatcher exhaustive (no `_ =>`, pitfall #18). Fix the test cases to supply all required fields so each one reaches its semantic rule.

### CB-1111 — Headless MCP `open_file` re-fingerprints the project after parsing, defeating the save-time external-modification guard
- **Severity:** `P2`
- **Location:** `crates/mcp/src/formats/open.rs:340-357` (`apply_imported_payload`, `"curvebook" | "curvebook.d"` arm); `crates/engine/src/lib.rs:762-786` (`set_file_path_with_fingerprint`)
- **Evidence:** The engine's `project.open` (engine `cmd/project.rs:568-591`) gets the `FileFingerprint` from `open_project_via_policy` for the same bytes it parsed. It installs that with `set_file_path_with_fingerprint(opened_path, opened_fingerprint, ..)`. The MCP headless `open_file` path parses through `import_registered_path_with_policy`, builds a fresh `Session::from_document(doc)`, and then calls `set_file_path(Some(resolved_path), true)`. That passes `fingerprint: None`, so `set_file_path_with_fingerprint` reads the file from disk a second time (`capture_project_fingerprint`, l.782-785), after the parse has finished. Later saves take this fingerprint as `expected_fingerprint` for `AtomicWriteGuard` (`path_policy.rs:551-559`), the pitfall #11 guard against clobbering external changes.
- **Trigger / Impact:** An MCP agent runs `open_file` on `shared.curvebook`. While the archive is read and parsed (seconds for a large project), the desktop app or a sync client saves a new version B. The MCP session holds document A but fingerprint B. When the agent later calls `save_file` with no path, the guard sees B on disk, treats it as unchanged, and atomically overwrites it with A plus the agent's edits. B's changes are lost without any conflict error. `project.open` over the same path does not have this window.
- **Suggested Fix:** Route the headless native-project open through the engine (`session.execute("project.open", {path, unpacked})` on a fresh session), or return the fingerprint captured with the read bytes from the importer and pass it to `set_file_path_with_fingerprint`.

### CB-1112 — Every `command_batch` is task-eligible, so async tasks perform irreversible file writes that conflict/cancel never rolls back
- **Severity:** `P2`
- **Location:** `crates/mcp/src/protocol/tasks.rs:535-541` (`is_task_eligible_tool`), `:309-356` (`submit_tool_task` worker), `:457-471` (`cancel_task`), `:403-410` (`get_task` conflict path)
- **Evidence:** `is_task_eligible_tool` returns `true` for `"command_batch"` whatever the batch contains, while `command_run` is limited to `CommandGroup::Analysis` plus `analysis.add`/`project.recalculate`. The worker runs the batch against a cloned session (`snapshot_for_async_task`) and performs `project.save`, `export.*` or `table.exportCsv` writes to disk immediately. The task model only guards the in-memory session: a concurrent synchronous mutation turns the outcome into `Failed{conflict}` (lines 200-204, 405-408), and `tasks/cancel` flips the record to `Cancelled` straight away (line 470). In both cases the retained session, with its new `file_path`/`FileFingerprint`, is dropped, but the file the worker already wrote stays on disk.
- **Trigger / Impact:** The client submits `tools/call command_batch {commands:[stats.run…, project.save {path:"p.curvebook"}]}` with `task:{}`, then runs a synchronous `command_run sheet.createData` before polling. `tasks/get` reports `failed/conflict, re-run the task`, yet `p.curvebook` was already overwritten with the pre-edit snapshot. The live session keeps its old fingerprint, so the suggested re-run, or a later `save_file`, hits the external-modification guard on a file CurveBook wrote itself. A `tasks/cancel` acknowledged as `cancelled` can likewise still leave a completed save or export behind.
- **Suggested Fix:** Make `command_batch` task-eligible only when every step's `CommandSpec` lacks `WRITES_FILESYSTEM`/`LAUNCHES_PROCESS` and is not `project.open`-style session replacement (reuse `is_task_eligible_command_id` per step). Otherwise run the call synchronously, or reject the `task` opt-in with `-32602`.

### CB-1113 — Non-atomic `command_batch` reports an already-executed step as failed (and drops all earlier outcomes) when its result overflows the byte budget
- **Severity:** `P2`
- **Location:** `crates/mcp/src/tools/batch.rs:81-103` (`execute_batch_items`), `:319-346` (`build_non_atomic_failure_result`); parallel copy in `crates/mcp/src/tools/dispatch.rs:85-111,125-127` (`encode_bounded_command_result`, used by `command_run` and direct command tools)
- **Evidence:** `execute_single_command` has already run step `idx` and committed it to the live session (non-atomic batches have no rollback) when `serialized_json_len_bounded(&entry, remaining)` returns `None`. The code then calls `build_non_atomic_failure_result(idx, command_id, &err, Vec::new())`, which emits `{"index": idx, "ok": false, ...}`, `failed_index: idx`, `completed: idx` and an empty `results` list. The step that actually succeeded is reported as failed, and the outcomes of steps `0..idx` (also committed) are discarded. Only `details.completed_count` hints that earlier steps ran, and nothing says step `idx` itself ran. The single-command path has the same problem: `encode_bounded_command_result` turns an oversized outcome of an already-committed mutating command into a bare `isError:true` `ResourceLimit` result. That result has no `committed`/`mutated` detail, unlike the atomic-batch overflow at `batch.rs:204-211`, which does report `"committed": true`.
- **Trigger / Impact:** A non-atomic batch whose step 3 is a mutating command with a large payload (for example `stats.run`/`fit.run` on a big sheet, or `table.importCsv` echoing parsed data) crosses the 7 MiB cumulative budget. The client sees `ok:false` at index 3 and `completed: 3`. A retry of "the failed step" or of the batch's tail re-applies a mutation that already happened, giving duplicate result sheets or columns, and a `WRITES_FILESYSTEM` step is retried after already writing.
- **Suggested Fix:** When a successful step's entry does not fit, report it as executed with a truncated outcome (`{"index": idx, "ok": true, "outcome_truncated": true, "command_id": ..., "mutated": ...}`). Then stop with a distinct `ResourceLimit` marker whose `completed` is `idx + 1`, and keep the already-accepted earlier entries (they fit by construction).

### CB-1114 — Post-write control-socket failures of mutating live RPCs are flagged `retryable: true`, inviting duplicate execution
- **Severity:** `P2`
- **Location:** `crates/mcp/src/tools/gui_tools.rs:646-662` (`PooledControlConnection::send_request`), `:770-776` (`send_control_pooled`)
- **Evidence:** Once the request bytes have been written, any later write-tail, flush, read-timeout, EOF or I/O failure becomes `SendRpcError::PostWriteIo(StructuredErrorPayload::new(ErrorCode::IoError, msg).with_retryable(true))`. `send_control_pooled` itself correctly refuses to auto-retry these unless the method is in `is_read_only_control_method`, because the desktop may already have run the request. The `retryable: true` flag is still passed through unchanged to the MCP client in the structured error, for `engine.execute`, `command.batch`, `project.save` and UI mutations alike.
- **Trigger / Impact:** A live-attached `command_run fit.run` (bootstrap CIs on a large sheet) or a `command_batch` runs longer than `HEAVY_IO_TIMEOUT` (120 s), or the desktop closes the socket after executing but before replying. The desktop finishes the mutation, but the MCP client gets `isError: true, code: io_error, retryable: true`. Agents that honour `retryable` re-issue the call and create duplicate result sheets or columns, or repeat a file write, which is the double-execution the pooled-retry logic was designed to avoid.
- **Suggested Fix:** Set `retryable` on `PostWriteIo` (and on `ReadLineError::Eof`/`Io` after a write) only when `is_read_only_control_method(method, params)` holds. Otherwise return `retryable: false` with a remediation saying the request may have been applied, and suggest `doc_inspect` before retrying.

### CB-1115 — Direct `curvebook-cli <command-id> --in <file>` discards the input file's import warnings
- **Severity:** `P2`
- **Location:** `apps/curvebook-cli/src/cmd_commands.rs:135-142,147-172` (`run_direct_command_with_cancel`)
- **Evidence:** The `--in` path is loaded with `let (loaded, _) = load_project_from_path_with_policy(&policy, &raw_in, true, None)?;` and only `loaded.doc` is kept (`Session::from_document(loaded.doc)`). `LoadedProject::warnings` (`crates/engine/src/services/formats.rs:36-37`, the non-fatal ingestion warnings from `.pzfx`/`.prism`/`.xlsx`/CSV adapters) is dropped. Only the command's own `outcome.warnings` reach stderr and the JSON `warnings` field. The sibling paths keep them: `convert`/`export` (`cmd_convert.rs:206`), `info` (`cmd_info.rs:86,304-306`) and `run`/`batch` (`cmd_run_batch/exec.rs:67-68`).
- **Trigger / Impact:** `curvebook-cli stats.run --in legacy.pzfx --out results.curvebook --json ...` on a `.pzfx` whose import drops unsupported columns or coerces cells. The analysis runs on the altered data and the JSON reports `ok: true` with no warning, so the user never learns the input was changed. This is the pitfall #10 rule, which requires import warnings to propagate through every open path.
- **Suggested Fix:** Keep `loaded.warnings`, print each one to stderr as `warning: ...`, and merge them (prefixed, for example `input:`) with `outcome.warnings` in the JSON payload, as `cmd_run_batch/exec.rs` does.

### CB-1116 — Exporting to `.curvebook.d` re-walks the whole target directory after the commit, so a tree with more than 10,000 entries (e.g. an embedded `.git`) fails an export that already succeeded
- **Severity:** `P2`
- **Location:** `apps/curvebook-cli/src/cmd_convert.rs:414-432` (`export_from_document_with_policy`), `crates/engine/src/services/formats.rs:72-139` (`dir_size_bytes`), `crates/platform/src/confined_fs.rs:803-828` (`ConfinedDir::dir_size_bytes`)
- **Evidence:** After the transactional unpacked save has committed (`exporter.export_path(...)` at l.430, or `save_project_unpacked_dir_in` at l.419), `bytes_written` is computed by walking the entire output directory: `dir_size_bytes(req.out_path)?` (l.431) in the unconstrained path and `dir.dir_size_bytes()?` (l.420) in the workdir path. The ambient walker counts every entry, including `.git` and the user files the unpacked writer is documented to leave alone. It returns `ErrorCode::ResourceLimit` once `visited_entries > MAX_DIR_SIZE_ENTRIES` (10,000) or depth > 16 (formats.rs:102-121). The `?` turns that into a command failure after the project is already written. The confined walker in the workdir branch has no entry or depth cap at all. Its DFS stack also keeps an open directory handle for every pending sibling, so a wide tree can exhaust file descriptors. Either way the reported `bytes_written` includes `.git` and other files that are not project files.
- **Trigger / Impact:** The unpacked format is meant to be "Git-friendly", and the writer explicitly avoids disturbing `.git`. A user keeps `study.curvebook.d/` as its own git repository with a few hundred commits (more than 10,000 loose objects and directories under `.git/objects`). `curvebook-cli convert study.curvebook study.curvebook.d --json` writes the project, then exits non-zero with "directory ... exceeds maximum entry limit (10000)" and no success payload. The same happens to a batch manifest `exports[]` entry and to `curvebook-cli <cmd> --out x.curvebook.d` (`cmd_commands.rs:723`). Scripts treat a completed save as failed, and may retry or abort the pipeline.
- **Suggested Fix:** Report the size of the entries the writer produced (sum of `build_archive_entries` byte lengths, or have `save_project_unpacked_dir*` return it) instead of re-walking the directory. If a walk is kept, make it best-effort: skip `.git`, never fail the export on it, and give `ConfinedDir::dir_size_bytes` the same entry and depth caps as the ambient walker.

### CB-1117 — `batch` "shared wall-clock deadline" is checked only between steps, and its mandatory full `recalculate_all` re-runs every analysis with no cancellation
- **Severity:** `P2`
- **Location:** `apps/curvebook-cli/src/cmd_run_batch/mod.rs:42-43,101-134,265-267` (`RunBudget`, `run_batch`), `crates/engine/src/lib.rs:1391-1404` (`Session::recalculate_all`)
- **Evidence:** `DEFAULT_BATCH_DEADLINE` is documented as a "shared wall-clock deadline across inputs, commands, recalculation, and exports". However, `RunBudget::cancelled` is set only inside `check()` (l.126-127), which runs between steps. No watchdog flips the flag when the deadline passes, so the token passed to `execute_with_caller(..., &budget.cancelled)` (exec.rs:107,138) never fires mid-command. After the commands finish, `run_batch` unconditionally calls `session.recalculate_all()?` (l.266). That calls `dag::recalculate_project_sanitized_with_report`, which deep-clones the document and recalculates every result sheet (`recalculate_project_scoped(..., None, None, None, true)`, dag.rs:155-166), dirty or not, and takes no cancel token. Every analysis the commands already computed is therefore computed again. The deadline is checked again only after this full pass (l.267).
- **Trigger / Impact:** A batch manifest whose base `project` holds a few hundred nonlinear fits (one per well of a 384-well plate) and runs one `table.importCsv` input plus a `fit.run`. The commands already fit the data. `recalculate_all` then refits every well again, with no way to stop it, and can run far past the 600 s budget. The only way out is to kill the process, and the run has done twice the necessary work. The documented deadline and the cooperative-cancellation rule (pitfall #12) do not hold for the most expensive step.
- **Suggested Fix:** Start a watchdog (a thread or deadline-aware token) that sets `budget.cancelled` when the deadline passes. Replace `recalculate_all()` with a cancellable dirty-only recalculation, for example `recalculate_dirty_with_report` over sheets still `Dirty`, threading `budget.cancelled` through, and record any failures in the report.

### CB-1118 — `batch` manifests with a `template` drop the template's load warnings and skip `normalize_loaded_document`, diverging from `project.instantiateTemplate` and the desktop open path
- **Severity:** `P2`
- **Location:** `apps/curvebook-cli/src/cmd_run_batch/exec.rs:59-63` (`open_manifest_base_session`)
- **Evidence:** The template branch calls `instantiate_template_bytes(&bytes, None)`, which discards the warnings (`archive/mod.rs:189-191`: `.map(|(doc, _)| doc)`), and returns `Vec::new()`. It never runs `normalize_loaded_document`. The sibling `project` branch in the same function goes through `load_project_with_policy`, which appends `normalize_loaded_document` output (formats.rs:438-441). The engine command `project.instantiateTemplate` (cmd/project.rs:943-944) and the desktop template open (`apps/curvebook/src/desktop_host/file_ops.rs:188-197`) both use `instantiate_template_bytes_with_warnings` and then `normalize_loaded_document`, and surface both sets of warnings.
- **Trigger / Impact:** A `batch` manifest with `"template": "assay.cbtemplate"`, where the template is a legacy one carrying a `MultipleRowTTests` analysis with `Dunnett` multiplicity (or stale `control_column`/`selected_pairs`). The desktop and `project.instantiateTemplate` normalize it to Holm–Šidák and warn. The CLI batch keeps the unsupported spec, so `recalculate_all` either fails the whole batch (`ensure_no_failed_result_sheets`) or reports results computed from a spec the other surfaces rewrite. In both cases archive migration warnings (cleared dangling selection IDs and the like) are never shown. This is the pitfall #10 rule (propagate load warnings on every open path), and the same input behaves differently on different surfaces.
- **Suggested Fix:** Use `instantiate_template_bytes_with_warnings`, run `curvebook_engine::normalize_loaded_document` on the result, and return both warning lists. Alternatively, execute `project.instantiateTemplate` on a fresh session so one code path owns template instantiation.

### CB-1119 — Engine keeps its own parallel copy of `PATH_PARAM_KEYS` after the "one shared path-key guard" consolidation
- **Severity:** `P3`
- **Location:** `crates/engine/src/path_policy.rs:143-179` (`PATH_PARAM_KEYS`, `ENGINE_PATH_PARAM_KEYS`)
- **Evidence:** CB-1068 (#365) removed the CLI/MCP extra-key lists so `curvebook_platform::path_guard::PATH_PARAM_KEYS` (path_guard.rs:21-55) is the single source. The engine still defines and exports its own hand-maintained 33-key list (path_policy.rs:143, re-exported at engine lib.rs:25) that drives `enforce_open_map_paths` (l.273) and `sanitize_param_value` (l.1176). It currently holds the same set in a different order; nothing ties the two together. `crates/ui-egui/src/control_io/host_routing.rs:215` `EXTRA_PATH_PARAM_KEYS` is likewise now a strict subset of the platform list (dead lookups).
- **Trigger / Impact:** A future path key added to the platform list (the one the CLI/MCP tests pin) is not sanitized by the engine's open-map / nested-value paths (`RunAnalysisParams::extra`, `link_spec`), silently re-opening the containment drift CB-1068 closed.
- **Suggested Fix:** Make engine `PATH_PARAM_KEYS` a `pub use curvebook_platform::PATH_PARAM_KEYS` (engine already depends on platform) and delete the ui-egui extra list.

### CB-1120 — `table.recodeLevels` still uses a private tokenizer that disagrees with the new canonical `categorical_token` on `-0.0`
- **Severity:** `P3`
- **Location:** `crates/engine/src/cmd/table/multivariate.rs:186-193` (`exec_recode_levels`)
- **Evidence:** #367 made `CellValue::categorical_token` (cell.rs:43) the "single source of truth" and switched `VariableColumn::recode_levels` (archetypes.rs:1519) to it, which normalises `-0.0` to `"0"`. `exec_recode_levels` builds `observed_levels_before` with its own match (`CellValue::Number(v) if v.is_finite() => Some(v.to_string())`), which yields `"-0"` for `-0.0`. That list is what `rewrite_formula_recoded_level_literals` (transform formula/parser.rs:938) uses to decide which level literals to rewrite.
- **Trigger / Impact:** MV column with a cell `-0` (typed or imported) and a calculated variable / `SelectAndTransform` filter `Group == "0"`; run `table.recodeLevels {"0":"ctrl"}`. The cell is recoded to `ctrl` (canonical token `"0"`) but `observed_levels_before` holds `"-0"`, so the `"0"` literal is not renamed to `ctrl`. Verification narrowed the impact: Number-vs-Text comparisons already evaluate to Missing (`eval.rs:1398-1415`), so this only bites when the column has no `+0` cell, leaving a stale literal in the formula.
- **Suggested Fix:** Build `observed_levels_before` from `cell.value.categorical_token()` (into_owned) so cells and formula literals use one tokenizer.

### CB-1121 — Any damaged archive whose EOCD carries a ZIP64 sentinel is now reported as "unsupported ZIP64, upgrade CurveBook" instead of corrupt data
- **Severity:** `P3`
- **Location:** `crates/format/src/zip.rs:1087-1091,1135-1139` (`open_raw_archive_with_comment_fallback`, `open_raw_file_archive_with_comment_fallback`); `crates/engine/src/error.rs:252-257`
- **Evidence:** The zip reader supports ZIP64 (module doc l.4-5; `validate_zip64_eocd_reader` l.1019). Before #364 a failed parse of a ZIP64-sentinel archive stayed `FormatError::InvalidZip` (only the reason text was relabelled), which the engine maps to `ErrorCode::CorruptData` with a "restore from a backup" remediation. #364 now converts *every* `InvalidZip` from such an archive (truncated ZIP64 EOCD, central directory past the ZIP64 EOCD, multi-disk, bad CD entry) into `FormatError::UnsupportedZip64`. The engine maps that to `ErrorCode::UnsupportedFormat` with "Upgrade CurveBook or re-save the archive in standard ZIP format." (error.rs:252-257). The typed variant was introduced only to replace the `reason.contains("ZIP64")` overwrite-guard heuristic, but it also changed the user-facing classification on the open path. Regression of CB-933 (#364).
- **Trigger / Impact:** Open a large `.curvebook` (>= 65,535 entries or ZIP64 offsets) whose central directory is damaged, e.g. by a partial copy that kept the EOCD tail. The user and MCP/CLI clients get `UnsupportedFormat` and are told to upgrade, which cannot help, instead of `CorruptData` with backup/checkpoint guidance. Automation that branches on `CorruptData` to offer recovery skips these files.
- **Suggested Fix:** Keep damaged ZIP64 archives as `InvalidZip` (CorruptData) on open, and return `UnsupportedZip64` only for genuinely unsupported ZIP64 features (e.g. multi-disk). Or have `ensure_existing_archive_not_newer_bytes` refuse ZIP64-sentinel `InvalidZip` through a separate predicate and leave the open-path classification unchanged.

### CB-1122 — ZIP64 corruption test loosened to accept either `InvalidZip` or `UnsupportedZip64` for every case, masking the CORE-05 misclassification
- **Severity:** `P3`
- **Location:** `crates/format/tests/format_suite/codec_xml_zip.rs:790,797,803,807,813` (`zip64_reading_supports_all_sentinel_combinations_and_validates_limits_before_...`)
- **Evidence:** #364 changed all five assertions from `Err(FormatError::InvalidZip { .. })` to `Err(FormatError::InvalidZip { .. } | FormatError::UnsupportedZip64 { .. })`, while the inline comments still say "-> InvalidZip". The cases fail at different layers. `forged_cd_size` and `multi_disk` fail inside `open_raw_archive_with_comment_fallback` (zip.rs:1087-1091) and so now come back as `UnsupportedZip64`. `missing_extra` and `trunc_extra` fail later in `parse_central_directory` and stay `InvalidZip`. `inconsistent_eocd` has no EOCD sentinel (`use_eocd_sentinels: false`), so `has_zip64_eocd_sentinel` (zip.rs:922) is false and it stays `InvalidZip`. The disjunction no longer pins which variant each input yields. That is the exact user-facing classification CORE-05 shows changed (`CorruptData` vs `UnsupportedFormat`). This loosens an existing assertion to pass a gate, against AGENTS.md "Never weaken or skip tests". Regression of CB-933 (#364).
- **Trigger / Impact:** Any future change that turns a genuinely corrupt non-sentinel archive (e.g. `missing_extra`) into `UnsupportedZip64`, or the reverse, passes this test. The forged-size and multi-disk cases are already reclassified without any test noticing.
- **Suggested Fix:** Assert the exact expected variant per case. Use `InvalidZip` for the corrupt cases and `UnsupportedZip64` only for the genuinely unsupported multi-disk case, once CORE-05 is resolved. Update the comments to match.

### CB-1123 — CB-932 "bounded JSON" regression test accepts any error and passes on the pre-fix unbounded code
- **Severity:** `P3`
- **Location:** `crates/format/tests/format_suite/schema_and_migrations.rs:1966-1982` (`virtual_workspace_enforces_bounded_json_windows_paths_and_newer_schema_overwrite_guard`)
- **Evidence:** The test writes `document.json` as 5,000 nested `[`/`]` and fixes `document_crc32` to match. It then asserts only `folder.open_unpacked_snapshot().is_err()`. That input is a top-level JSON array, not an object. Any parser rejects it before any depth or size budget matters. The new path fails at `serde_json::from_slice::<DocumentSchemaPeek>` (streaming.rs:1712) with a type error or serde's built-in 128-level recursion limit. The pre-#364 implementation also called plain `serde_json::from_slice` on manifest/document and failed the same way. So the assertion holds with or without the CB-932 bounded-JSON change, and it does not check the error variant (e.g. `FormatError::ResourceLimit`/`ZipBomb` from the bounded parser vs `Json`).
- **Trigger / Impact:** If `open_unpacked_snapshot` regressed to an unbounded DOM parse of a large but shallow `document.json` (the CB-932 concern), this test would still pass. The claimed guard does not exist.
- **Suggested Fix:** Use a JSON object that is valid at the top level and exceeds the bounded parser's own budget (e.g. an oversized string or array inside `"data_sheets"` past `MAX_JSON_*`). Assert the specific budget error variant, not just `is_err()`.

### CB-1124 — `platform_suite` 0o775-ancestor case branches on `target_os = "macos"` instead of the group predicate the code actually uses
- **Severity:** `P3`
- **Location:** `crates/platform/tests/platform_suite.rs:483-490` (`private_secret_dir_and_file_harden_intermediate_ancestors_and_confined_staging`)
- **Evidence:** #377 made the expected outcome for a user-owned 0o775 ancestor depend on `cfg!(target_os = "macos")`. Production code allows group write only when `is_unix_single_user_private_group(uid, gid)` holds (`private_fs.rs:749-758`, which reads `/etc/passwd` and `/etc/group`). It does not branch on the OS. The sibling unit test in `private_fs.rs` (tests, 1b) does branch on that real predicate. The integration test still hard-codes "every non-macOS Unix uses user-private groups".
- **Trigger / Impact:** Run `platform_suite` on a Linux host whose primary group is shared. Examples: openSUSE's default `users` group (USERGROUPS_ENAB no), or an LDAP/NSS account whose group is not in `/etc/group`, which makes the predicate return false. Production correctly refuses with `InvalidPath`, but the `else` branch's `expect("0775 user-owned existing ancestor must succeed")` panics. This is the same "Linux assumption in tests" class #377 set out to remove, only inverted. The macOS branch also stops checking the allowed path on any macOS account that does have a private group.
- **Suggested Fix:** Decide the expectation from the gid's actual group membership. Expose a `#[doc(hidden)]` test helper wrapping `is_unix_single_user_private_group`, or derive it the same way from `/etc/group`. Or set the ancestor's gid explicitly to a known-shared group before asserting refusal.

### CB-1125 — Oversized JSON-RPC batch reply discards the replies of items already executed and silently skips the rest
- **Severity:** `P3` (adjusted from `P2` in verification)
- **Location:** `crates/mcp/src/protocol/mod.rs:340-363,372-378` (`dispatch_batch_typed`)
- **Evidence:** Each batch element is dispatched (and may mutate the session) before its reply is streamed into the `BoundedVecWriter`. When a reply pushes the buffer past `max_response_bytes`, lines 356-363 `return` a single `JsonRpcResponse::err(Value::Null, ERR_INTERNAL_ERROR, "batch response exceeds ...")`: the already-executed elements' replies are dropped, the remaining elements are never dispatched, and the reply is a lone error object with a null id instead of the batch array JSON-RPC 2.0 requires. The post-loop check at 372-378 does the same after every element has run.
- **Trigger / Impact:** Batch `[tools/call command_run sheet.create ..., tools/call doc_inspect detail=full]` on a large project: the sheet is created, the inspect reply overflows 16 MiB, and the client receives one null-id internal error with no way to tell which requests ran. A client that retries the "failed" batch creates the sheet twice; requests after the overflowing element are never run and never answered, so per-id waiters hang.
- **Suggested Fix:** Keep the deliberate stop-early (pinned by `protocol/tests.rs:939` `dispatch_batch_with_max_response_bytes_rejects_oversized_batch_and_stops_early`, which only checks the skip). On overflow, though, emit a batch array that keeps the replies already serialized, replaces the oversized reply with a small per-id `ResourceLimit` error, and adds a per-id "not executed" error for each skipped element. Reserve budget for those small errors. Extend that test so it asserts that a mutating element *before* the overflow is still reported.

### CB-1126 — Overflowing stdio queue drops batch arrays and late-id requests with no reply at all
- **Severity:** `P3`
- **Location:** `crates/mcp/src/protocol/queue.rs:99-116,131-141` (`BoundedFrameQueue::try_push_payload`, `try_push_recoverable_error`)
- **Evidence:** When the frame queue is full, the payload is dropped and a busy error is queued only if `sniff_payload_id` finds a non-null id and fewer than `MAX_QUEUED_FRAMES` overload errors are pending. `extract_jsonrpc_id_prefix` (`framing.rs:350-381`) returns `Null` for any top-level array (JSON-RPC batch) and for objects whose `"id"` key sits after the first 16 KiB. Those requests, and any request arriving once 64 overload errors are pending, are discarded with no response. The constant cap ignores the configured `max_queued_frames`.
- **Trigger / Impact:** A client pipelines JSON-RPC batch arrays while a long `fit.run` holds the dispatcher and the 64-frame queue is full. Every overflowing batch disappears with no reply, so the client's per-id waiters for those requests hang until its own timeout, instead of getting the `-32000 server busy` the bounded-queue design promises.
- **Suggested Fix:** For unsniffable payloads, queue a single null-id `ERR_SERVER_BUSY` error (as for parse errors), or sniff the ids of batch elements within the prefix. When the overload-error queue is saturated, coalesce into one null-id busy error rather than dropping silently.

### CB-1127 — Resource URIs embed raw sheet ids, so ids containing `?`, `&` or `%` advertised by `resources/list` cannot be read back (or resolve to another sheet)
- **Severity:** `P3`
- **Location:** `crates/mcp/src/resources.rs:174,183,192,199,208,215,228,235` (`list_resources`), `:303-376` (`split_resource_query`)
- **Evidence:** `SheetId::validate` (`crates/doc/src/ids.rs:32-46`) forbids only whitespace, control characters, `:`, `{{` and `}}`, so `?`, `&`, `#`, `=` and `%` are legal in sheet ids. `list_resources` formats `sheet://{id}` / `result://{id}` / `graph://{id}` with no percent-encoding. `split_resource_query` splits at the first `?` and parses the rest as `key=value` pairs, with no percent-decoding of either the id or the values.
- **Trigger / Impact:** After `sheet.createData {"sheet_id":"dose?resp"}`, `resources/list` advertises `sheet://dose?resp`, and reading that exact URI fails with `invalid query parameter 'resp'`. With sheets `x` and `x?detail=full`, reading the second URI silently returns sheet `x`. Clients cannot fetch resources the server itself listed. The same applies to live attach (`protocol/live_resources.rs`) and to `tab_id` values.
- **Suggested Fix:** Percent-encode ids (RFC 3986 path-segment set) when building resource URIs, and percent-decode the id and query values in `split_resource_query`. Alternatively, reject `?#&%` in `SheetId::validate_hook_safe_bounded` for newly created ids.

### CB-1128 — `doc_inspect` overview ignores `max_scalars` in `variables.result_scalars`, and its unbounded `ok_json` result falls through to the generic transport overflow error
- **Severity:** `P3`
- **Location:** `crates/mcp/src/tools/inspect.rs:727-746,770` (`collect_variables_and_hooks`), `:257-258,698-700` (`handle_doc_inspect`, `summarize_result_sheet_view`)
- **Evidence:** `max_scalars` is documented as the per-ResultSheet scalar cap (`catalog.rs:53`) and is applied in `summarize_result_sheet_view` (line 685). In non-compact detail, `collect_variables_and_hooks` still copies every scalar of every result sheet into `variables.result_scalars`, with no cap and no truncation flag, so the overview carries each sheet's scalars twice: up to `max_scalars` under `analyses[]`, and all of them under `variables`. `cell_details` (line 699) is also emitted uncapped. The overview is encoded with `ToolCallResult::ok_json`, which applies no byte bound (unlike the `ok_json_bounded` + `ResourceLimit` path used by `command_run`) and duplicates the payload into both `structuredContent` and `content[0].text`. Oversize is therefore caught only by `write_response_with_limit`'s generic fallback, which carries no remediation.
- **Trigger / Impact:** In a project with a few hundred nonlinear-fit result sheets (for example a 384-well plate fit per well), the recommended first call `doc_inspect {}` (or `{max_scalars: 1}`) exceeds 8 MiB raw / 16 MiB wire. The agent gets a transport-level oversized-response error instead of the sheet list it needs for discovery. Lowering `max_scalars` does not help, and nothing points to `detail: "compact"` or `sections`.
- **Suggested Fix:** Apply `max_scalars` (or an aggregate cap with `result_scalars_truncated`) in `collect_variables_and_hooks`, cap `cell_details` in the summary, and encode doc_inspect results with `ok_json_bounded`, returning a `ResourceLimit` error whose remediation suggests `detail: "compact"` or `sections`.

### CB-1129 — Explicit `--format curvebook.d` (or `dir`/`unpacked`) writes `manifest.json`/`document.json` into any existing directory, bypassing the arbitrary-directory refusal
- **Severity:** `P3`
- **Location:** `apps/curvebook-cli/src/cmd_convert.rs:161-164,412-432` (`run_convert_or_export`, `export_from_document_with_policy`)
- **Evidence:** Path-based detection refuses to treat a plain directory as an unpacked target (`detect_export_format_from_path` l.332-334, `detect_export_format_from_path_with_policy` l.347-349; pinned by the test `r2_s12_02_unpacked_path_rejects_dot_and_arbitrary_dirs`). When `--format` is given, `parsed.format` is used as-is (l.161-164), and none of these checks run. The unconstrained branch then calls `UnpackedProjectDirAdapter::export_path` -> `save_project_unpacked_dir` (registry.rs:474-476), which creates or opens the directory. Its preflight tolerates an existing foreign `manifest.json`/`document.json` (`ensure_existing_unpacked_not_newer_inner(root, true)`, which passes `allow_corrupt_json`; tx.rs:37,59-86) and atomically replaces them.
- **Trigger / Impact:** `curvebook-cli convert in.curvebook . --format dir`, or `... ~/webapp --format unpacked` (a directory that already holds an unrelated `manifest.json`, which is common in PWA and browser-extension projects). The user's `manifest.json`, and any `document.json`, are silently replaced, and `sheets/`/`assets/` are added to the working directory. The guard that the suffix rule was meant to enforce is bypassed.
- **Suggested Fix:** When the format is `CurveBookDir`, require that the output path either has the `.curvebook.d` suffix or already passes `is_unpacked_project_dir`. Otherwise return a usage error, mirroring the detection path.

### CB-1130 — CLI flattens typed `EngineError`s into `CliError::Runtime(String)` and re-derives the JSON error code from the message prefix, so `--json` reports wrong codes and retryability
- **Severity:** `P3`
- **Location:** `apps/curvebook-cli/src/error.rs:141-155` (`CliError::to_json_envelope`), `apps/curvebook-cli/src/cmd_convert.rs:269-278,357-358` (`load_validated_ttf_font`, `dir_size_bytes`, `map_project_load_error`)
- **Evidence:** For `Runtime(msg)`, `to_json_envelope` guesses the code: it emits `io_error`/`retryable: true` if `msg` starts with `"I/O error:"`, `"failed to read "`, `"failed to write "` or `"failed to create "`, and `internal_error`/`retryable: false` otherwise. Several call sites throw away a typed `EngineError` code to build such strings. `dir_size_bytes` maps every error, including `ErrorCode::ResourceLimit` ("exceeds maximum entry limit"), to `CliError::Runtime(err.message())`, which then reports `internal_error`. `load_validated_ttf_font` maps every non-ResourceLimit/non-Io code (an invalid or non-TrueType font is `BadInput`) to `Runtime(message)`, also reported as `internal_error`. `map_project_load_error` rewrites `BadInput` "invalid file ..." (the input is a directory, FIFO or other non-regular file; formats.rs:289) to `Runtime("failed to read ...")`, which reports `io_error` with `retryable: true`.
- **Trigger / Impact:** `curvebook-cli convert some_dir.curvebook out.svg --json` (a directory named like an archive) returns `{"code":"io_error","retryable":true}`, so automation retries an input that can never succeed. `convert x.curvebook out.pdf --ttf-font notes.txt --json` returns `internal_error`, which looks like a CurveBook bug, not `bad_input`. A CORE-18 size-walk failure surfaces as `internal_error` instead of `resource_limit`, with no remediation. This breaks the "structured results / typed errors" architecture rule for exactly the `--json` consumers it exists for.
- **Suggested Fix:** At these sites, keep the `EngineError`: return `CliError::Engine(err)`, or `CliError::from(err)` with path context added to the message, instead of `Runtime(String)`. Drop the prefix heuristic in `to_json_envelope` once no caller depends on it (`Runtime` stays `internal_error`).

### CB-1131 — `cleanroom` now hard-fails every real `.tar.gz` release archive in `dist/` (1 MiB inflate cap) while still not walking tar members
- **Severity:** `P2`
- **Location:** `xtask/src/cleanroom.rs:172-185` (`scan_non_zip_bytes`), `xtask/src/scan_util.rs:13,119-128` (`MAX_INFLATE_BYTES`, `inflate_gzip_bounded`)
- **Evidence:** #365 changed the gzip branch to `lp.ends_with(".svgz") || lp.ends_with(".tar.gz") || lp.ends_with(".tgz") || bytes.starts_with(&[0x1F, 0x8B])`, so `.tar.gz`/`.tgz` are now inflated with `inflate_gzip_bounded`, whose output cap is `MAX_INFLATE_BYTES = 1_048_576` (sized for `.svgz` assets). Any tarball whose uncompressed tar stream exceeds 1 MiB takes the `else` arm and records `push_hit(.., "corrupt or oversized gzip/.svgz asset")`. `cargo xtask cleanroom` (`run` -> `run_repo_and_dist_gate`, `scan_util.rs:484-488`) scans `<root>/dist` recursively whenever it exists, and `packaging/env.sh:62` defaults `DIST="$ROOT/dist/release"`, where `packaging/linux/package.sh:166-168` (and `packaging/freebsd/package.sh`) write `curvebook-<version>-linux-<arch>.tar.gz` containing the multi-MB desktop binary. When the stream fits under 1 MiB, the inflated tar is only fed to `scan_text_bytes` as one text blob, so a member that is itself a ZIP/`.curvebook`/`.pzfx`/nested gzip is never opened by `walk_bytes` (the compressed-member blind spot CB-1092 described stays open for tar members). Regression of CB-1092 (#365).
- **Trigger / Impact:** Build a Linux package locally (`./packaging/linux/package.sh`), then run `cargo xtask cleanroom` (the pre-tag command in `docs/release/desktop-smoke-qa.md` section 3): the gate now fails with `dist/release/curvebook-<v>-linux-x86_64.tar.gz:1: matched corrupt or oversized gzip/.svgz asset` on a clean artifact (before #365 it passed). Contributors must delete `dist/` to get a green gate, which trains people to ignore the hit. Conversely a small tarball containing a zipped vendor fixture still passes.
- **Suggested Fix:** Give tarballs their own bounded walker (stream `GzDecoder` through a ustar header parser with a total-bytes budget and hand each member to `dist_walker::walk_bytes` at `depth + 1`), or skip top-level release tarballs in the cleanroom dist scan since `release-scan` already unpacks and scans them; keep the 1 MiB cap for `.svgz` only.

### CB-1132 — Raster backend silently stops drawing dashed polylines after 65,536 per-vertex dash pieces, truncating dense dashed series in PNG/TIFF/JPEG and on-canvas
- **Severity:** `P2`
- **Location:** `crates/render/src/rasterizer/vello_backend.rs:25,1437-1503` (`MAX_DASH_SEGMENTS`, `build_clipped_dashed_polyline`)
- **Evidence:** Straight dashed polylines are dashed by hand. `dash_segments` is incremented once per `take` chunk (line 1491), and a chunk ends at every pattern boundary *and* at every polyline vertex (`take = (vis_len - u).min(pat_rem)`). When the counter reaches `MAX_DASH_SEGMENTS = 65_536` the function returns what it has (`flush_dash_pts(..); return out;` at 1484-1487; the subpath loop also `break`s at 1439/1448). No error, `ExportFallbackEvent` or log is produced, and the SVG (`svg/src/writer/path.rs:122-130`) and PDF (`pdf/src/writer/stream.rs:267-275`) back ends emit the whole line with a native dash array, so the formats disagree. The cap exists to bound work, but it is counted over in-clip pieces, so it is reached by ordinary dense data rather than only by hostile input.
- **Trigger / Impact:** An XY graph with a dashed or dotted connecting line through about 70,000 in-view points (or a dotted line long enough to need more than 65,536 dots inside the canvas): PNG/TIFF/JPEG export and the canvas preview draw only the first ~65k pieces, and the rest of the series is missing with no warning, while the SVG/PDF export of the same graph is complete. The figure is visibly wrong and the user is not told.
- **Suggested Fix:** Count only emitted dash "on" runs (not per-vertex chunks) toward the budget, and when the budget is hit fall back to `vello_cpu`'s native `Stroke::with_dashes` for the rest of the path (it is already used for curved dashed paths at lines 1022-1026) or return a typed `RenderError`/fallback event instead of truncating silently.

### CB-1133 — `layers` and `telemetry` source walkers skip every directory named `dist`/`corpus`/`target` at any depth, so `crates/math/src/dist/` is never scanned
- **Severity:** `P2`
- **Location:** `xtask/src/layers/mod.rs:114` (`walk_rs_fail_closed`), `xtask/src/scan_util.rs:30-32` (`skip_workspace_dir`, used by `xtask/src/telemetry.rs:82,267`)
- **Evidence:** `walk_rs_fail_closed` does `if matches!(fname, "target" | "dist" | "corpus") || fname.starts_with('.') { continue; }` on the bare file name of *every* directory it descends into, not only top-level build/output dirs; `skip_workspace_dir` applies the same bare-name test and is the skip predicate of `check_rust_network_primitives` (`telemetry.rs:267`, walking `crates/`, `apps/`, `tools/`). The tracked shipped module `crates/math/src/dist/` (`core.rs`, `dunnett.rs`, `lilliefors.rs`, `mod.rs`, `noncentral.rs`, `studentized_range.rs`, `survival_power.rs`) is therefore absent from `WorkspaceRsCache.files`, so `check_source_hygiene_cached` (raw-process), `check_lint_policy_cached` (`allow(clippy::string_slice)` / `allow(clippy::indexing_slicing)` escapes), `check_integration_test_binaries_cached` (banned `rNN_*`/`audit_*`/`wave*` src modules) and the zero-egress network-primitive scan never see those files. Nothing reports the omission.
- **Trigger / Impact:** Adding `#![allow(clippy::indexing_slicing)]`, `std::process::Command::new(..)`, `std::net::TcpStream::connect(..)` or a `mod r33_tmp;` to any file under `crates/math/src/dist/` (or any future `*/src/**/dist|corpus|target/` module) passes `cargo xtask layers` and `cargo xtask telemetry` silently — the MUST-level zero-egress and lint-policy gates fail open for the distribution kernels.
- **Suggested Fix:** Apply the `target`/`dist`/`corpus` skip only to the workspace-root children (compare `rel`, e.g. `matches!(rel.as_str(), "target" | "dist" | "corpus")`), or skip only `target` dirs that contain a `CACHEDIR.TAG`; add a fixture under `crates/x/src/dist/` to the `layers` test.

### CB-1134 — `#[cfg(test)]` masking runs to end of file when a masked `const`/`static`/`let` contains `<` or `<<`, hiding later production code from every prod-only gate
- **Severity:** `P2`
- **Location:** `xtask/src/rust_lex.rs:477-506` (`find_item_end`), used by `mask_cfg_test_items` / `strip_non_prod_rust_both` / `strip_cfg_test_items` / `for_each_cfg_test_item`
- **Evidence:** `find_item_end` counts every top-level `<` as a generic opener (`b'<' if brace == 0 && paren == 0 && bracket == 0 && !saw_brace => angle += 1`, line 491) and only treats `;` as the item end when `flat` (angle == 0, line 503). For `SemiTerminated` items (`const`/`static`/`use`/`type`, line 456) and `NonItem` statements (`let`), the initializer is an expression, so a shift or comparison (`1 << 20`, `a < b`) leaves `angle` at 1 or 2. After that, `angle` can only drop on a top-level `>` not preceded by `-`, and every later generic (`Vec<u8>`, `Result<(), E>`) opens as many `<` as it closes, so `angle` never returns to 0; braces never set `saw_brace` for `SemiTerminated`, so the loop falls through to `bytes.len()` (line 508). `for_each_cfg_test_item` then sets `i = item_end` and `mask_cfg_test_items` blanks everything from the attribute to EOF.
- **Trigger / Impact:** A source file containing `#[cfg(test)]\nconst BIG: usize = 1 << 20;` (or `#[cfg(test)] static N: u32 = 1 << 4;`, or a `#[cfg(test)] let small = n < 3;` statement) followed by production code: every item after it disappears from `prod_code` / `no_comments_code`. The `layers` raw-process / lint-policy scans, the `telemetry` network-primitive and egress scans (`telemetry.rs:8`), `design-tokens` (`design_tokens.rs:93`) and `stats` (`stats.rs:123`) all treat the rest of the file as test code, so a `std::process::Command::new` or `TcpStream::connect` added below that const passes the MUST-level gates silently. No instance exists at HEAD; the existing CB-506 test only covers a `const` with a braced struct initializer.
- **Suggested Fix:** Track `angle` only in the item header: for `SemiTerminated`/`NonItem` kinds stop angle counting once a top-level `=` is seen (or ignore `<<`/`<` followed by whitespace/digit), and fall back to the first flat `;` rather than EOF; add `#[cfg(test)] const X: u32 = 1 << 4;` followed by a prod fn to `cb506_and_cb544_cfg_test_item_bounds_and_depth_cap`.

### CB-1135 — Invalid `embedded_truetype_font` makes `*_with_typography` PDF entrypoints silently discard the caller's typography
- **Severity:** `P3`
- **Location:** `crates/pdf/src/writer/mod.rs:179-194,213-226` (`embedded_font_typography_override`, `render_pdf_page_refs_with_limits_and_options_typography`)
- **Evidence:** The CB-954 fix routes every `render_pdf*_with_typography` entrypoint through `embedded_font_typography_override`. When `options.embedded_truetype_font` is `Some` but not a parsable SFNT (`is_truetype_sfnt` false or `with_custom_ttf` errs), the helper returns `Ok(Some(ExportTypography::from_export_faces(&[])))` (line 193), and line 222-223 then renders with that empty typography instead of the caller-supplied `typography`. Before #368 these entrypoints used the caller's typography; the "empty faces" fallback was only meant for the typography-less `render_pdf`/`render_pdf_pages` path. No error, warning or `ExportFallbackEvent` is produced for the rejected font, and a valid custom font likewise replaces caller settings such as `without_fallbacks()` with `with_custom_ttf`'s defaults. Regression of CB-954 (#368).
- **Trigger / Impact:** Call `render_pdf_with_typography(scene, &PdfExportOptions { embedded_truetype_font: Some(b"not-a-font".to_vec()), .. }, &bundled_typo, Some(&mut events))`: the PDF is emitted with Core-14 Helvetica rather than the caller's bundled faces, so glyph advances no longer match the typography the scene was laid out with (labels can overrun) and the caller is not told. No in-tree production caller sets the option today, so impact is limited to the public library API.
- **Suggested Fix:** On an unparsable embedded font in the `*_with_typography` path, fall back to the caller's `typography` (or return a typed `PdfError::InvalidScene`/warning) instead of an empty typography; keep the empty-faces fallback only for the default-typography entrypoints.

### CB-1136 — `FrameCache` keys omit `RenderOptions` and the viewport affine's rotation/anisotropy, so hits can return the wrong frame (and the cache has no callers)
- **Severity:** `P3`
- **Location:** `crates/render/src/cache.rs:172-221` (`FrameCache::get_or_render`, `FrameCache::get_or_render_viewport`, `FrameCacheKey::with_viewport`)
- **Evidence:** `get_or_render` takes `options: RenderOptions` and passes it to `render_scene_with_options` (line 184), but the key built at line 180 is `FrameCacheKey::new(scene_fingerprint, target, preview_filter)`; `RenderOptions::transparent_bg` (`rasterizer/mod.rs:414`) is not part of the key. `get_or_render_viewport` reduces the 6-coefficient `view_affine` to `sqrt(|det|)` plus the translation (lines 208-213) while `render_scene_viewport` renders with the full matrix (`vello_backend.rs:101-102`), so `[2,0,0,0.5,tx,ty]`, `[1,0,0,1,tx,ty]`, a 90-degree rotation `[0,1,-1,0,tx,ty]` and a flip `[-1,0,0,-1,tx,ty]` all map to the same key. `grep` finds no caller of `FrameCache`/`get_or_render*` outside `cache.rs` (only the `lib.rs:17` re-export), so the module is shipped, tested public API with no consumer.
- **Trigger / Impact:** `cache.get_or_render(&s, fp, t, RenderOptions { transparent_bg: true }, Normal)` followed by the same call with `transparent_bg: false` returns the transparent frame (opaque export/preview gets an alpha background); a rotated or flipped viewport render returns the cached unrotated frame. Latent today because nothing calls the cache, but any future adopter inherits wrong-frame hits.
- **Suggested Fix:** Add `transparent_bg` (or a hash of `RenderOptions`) to `FrameCacheKey`, and key viewport frames on all four quantized linear coefficients rather than `sqrt(det)`; alternatively delete the unused cache (anti-bloat rule) until a consumer exists.

### CB-1137 — `apply_axis_break_resize` trades length share with the wrong neighbour segment on axes with three or more segments
- **Severity:** `P3`
- **Location:** `crates/tools/src/canvas.rs:875-901,903-929` (`adjust_axis_segment_share`, `hit_test_axis_breaks`)
- **Evidence:** `hit_test_axis_breaks` reports the break between segment `idx` and `idx + 1` as `AxisBreak { segment_index: idx + 1 }` (lines 911, 916, 922). `apply_axis_break_resize` passes that index to `adjust_axis_segment_share`, which picks `neighbor_idx = segment_index + 1` whenever it exists and only falls back to `segment_index - 1` for the last segment (line 879). For a break between segments 0 and 1 on a three-segment axis, `segment_index = 1` so the share is traded between segments 1 and 2: the dragged break stays put and the *other* break moves. Only the two-segment case (where the fallback `segment_index - 1` happens to be the correct pair) is tested (`canvas.rs:1711`, `broken_y_graph_spec` has two segments).
- **Trigger / Impact:** Y axis with segments `[0-10, 20-50, 100-500]`; hit the lower break (`AxisBreak { kind: Y, segment_index: 1 }`) and call `apply_axis_break_resize(&sheet, AxisKind::Y, 1, 0.5, None)`: segment 2's share changes instead of segment 0's, so the emitted `graph.setAxes` moves the upper break. `grep` finds no caller outside `crates/tools` today, so the defect is latent until the break-drag tool is wired into the canvas.
- **Suggested Fix:** Define the hit target as the break index and always adjust the pair `(break_idx - 1, break_idx)` (that is, `neighbor_idx = segment_index - 1` for `segment_index >= 1`), and add a three-segment test.

### CB-1138 — `xtask brands` GIF/JPEG metadata walkers stop silently at the first unrecognised block, so later comment/APP metadata is never scanned
- **Severity:** `P3`
- **Location:** `xtask/src/brands.rs:436-493,513-552,856` (`check_gif_metadata_checked`, `check_jpeg_metadata`, `try_scan_doc_binary_metadata`)
- **Evidence:** For files detected as GIF/JPEG, `try_scan_doc_binary_metadata` returns `Ok(true)` ("handled"), so `scan_repo_checked` (`:143`) and the dist walker skip the generic text/ASCII-run scan and rely entirely on the format walker. `check_gif_metadata_checked` ends the block loop with `_ => break` on any introducer other than `0x21`/`0x2C`/`0x3B` and with `break` on a truncated image descriptor or missing label (`:448-472`), then returns `Ok(out)`: no error and no hits for anything after that point. `check_jpeg_metadata` likewise `break`s at the first SOS/EOI marker (`:527-529`), so COM/APPn segments placed between progressive scans or after EOI are never inspected. This contradicts the fail-closed policy the sibling walkers follow (`check_png_metadata_checked`, `check_webp_metadata`, ICO/ICNS and ISOBMFF all return `Err("cannot scan ...: truncated ...")` on malformed structure) and is the same fail-open pattern CB-1090 recorded for PDF, but in different functions.
- **Trigger / Impact:** A tracked or packaged `*.gif` whose bytes are `GIF89a` + header + one stray `0x00` byte + a comment extension `21 FE ... "<vendor product name>" 00 3B`: the walker reads `0x00` as an unknown introducer, breaks, and `cargo xtask brands` reports 0 hits. Likewise a JPEG with a `FF FE` COM segment after the first `FF DA` scan. The vendor name ships inside the asset while the clean-room brand gate passes. The trigger needs a malformed or unusual file, so the impact is a gate gap, not a common miss.
- **Suggested Fix:** Return `Err("cannot scan {source}: unrecognised GIF block 0x..")` instead of `break` for unknown introducers and truncated descriptors, and for JPEG either keep walking marker segments after SOS (skipping entropy-coded data to the next non-RST marker) or also run `scan_binary_ascii_runs` over the bytes after the first SOS.

### CB-1139 — Zero-bundled-fonts gate misses Apple `true`-tagged TrueType fonts (and fonts with a non-canonical table directory) committed under a non-font extension
- **Severity:** `P3`
- **Location:** `xtask/src/assets.rs:48` (`has_font_magic`), used at `:447` (repo files), `:359` (repo ZIP entries) and `:542` (dist artifacts)
- **Evidence:** Content sniffing recognises only `OTTO`, `ttcf`, `wOFF`, `wOF2`, and `00 01 00 00` headers, and for the last it also requires `numTables` in `4..=64` and exact `searchRange`/`entrySelector`/`rangeShift` values. The SFNT version tag `true` (Apple TrueType, which `curvebook-engine` itself accepts as a valid TrueType face at `crates/engine/src/services/export.rs:893`) and `typ1` are not recognised, and real-world fonts with off-spec binary-search header fields fail the exact-equality check. When the extension is not in `FONT_EXT` (for example `.bin`, `.dat`, or an extensionless file), `is_font_file` is false too, so `verify_repo_provenance` (`:458`), `scan_repo_zip_for_fonts` (`:366`) and the dist `scan_dist_leaf_bytes` (`:609`) all let the font through.
- **Trigger / Impact:** Commit `assets/ui/glyphs.dat` (or ship it inside a release ZIP) whose first bytes are `74 72 75 65` (`true`) followed by a normal table directory: `cargo xtask assets` reports success although the AGENTS.md MUST rule says no font binary may be committed or bundled. The same applies to a `00 01 00 00` font whose `searchRange` was written incorrectly by its build tool.
- **Suggested Fix:** Accept `b"true"` and `b"typ1"` as SFNT magics, and for all four SFNT tags validate the header structurally (sane `numTables`, table records in bounds, presence of `head`/`cmap`/`glyf`|`CFF `) instead of requiring the exact binary-search fields.

### CB-1140 — `cargo xtask contributors` rewrites `contributors.json` from a shallow clone's truncated history, dropping contributor credits
- **Severity:** `P3`
- **Location:** `xtask/src/contributors.rs:45-84` (`run`)
- **Evidence:** `run` refuses to overwrite only when the root is not a git work tree, HEAD is unresolvable, or the HEAD date is empty (`:45-78`). It never checks `git rev-parse --is-shallow-repository` (no `shallow` reference anywhere in the file). In a shallow clone `git log --format=...` (`:65`) returns only the fetched commits, so `summarize_log` counts a fraction of the history and `write_atomic` (`:84`) replaces the roster with it: contributors whose commits are outside the shallow window vanish and `commits` drops. The release `credits` job is only correct because its checkout sets `fetch-depth: 0` (`.github/workflows/release.yml:149-151`); nothing in the tool enforces that precondition.
- **Trigger / Impact:** `git clone --depth 1 ... && cargo xtask contributors` (or a future edit dropping `fetch-depth: 0` from the `credits` job) writes a `contributors.json` listing only the last commit's author/co-authors with `"commits": 1`, and the release artifact or a follow-up commit then omits contributor credits, which AGENTS.md section 1 makes a MUST ("Never delete or omit contributor credits").
- **Suggested Fix:** Before reading the log, run `git rev-parse --is-shallow-repository` and refuse with "refusing to overwrite contributors.json from a shallow clone (fetch full history)" when it prints `true`; optionally also refuse when the new total commit count is lower than the existing file's `commits`.

### CB-1141 — Published MCP server card hand-copies the server's capability object instead of reading it from `curvebook-mcp`
- **Severity:** `P3`
- **Location:** `xtask/src/docs_site/llms.rs:358-372` (`build_mcp_server_card_json`) vs `crates/mcp/src/protocol/mod.rs:569-593` (`server_capabilities_json`)
- **Evidence:** The card pulls tools, prompts, resource templates, protocol versions and instructions live from `curvebook_mcp` (`:315-345`, `:356-357`, `:373`), but the `capabilities` block (`tools.listChanged`, `resources.subscribe/listChanged`, `prompts.listChanged`, `completions`, `logging`, the `EXT_TASKS` extension with `cancel`/`requests.tools.call`) is a literal copy of the private `server_capabilities_json()` that `initialize`/`server/discover` actually return. The two copies match today, but nothing ties them together: the test (`llms.rs:446-489`) checks name, protocol version, transport and non-empty arrays, not capabilities, and `docs-site --check` regenerates the card from the same literal.
- **Trigger / Impact:** A change to the real capability set (for example enabling `resources.subscribe`, flipping `prompts.listChanged` when prompts become dynamic, or dropping task cancellation) leaves `https://curvebook.org/.well-known/mcp/server-card.json` advertising the old contract with every gate green, so MCP clients that pre-configure from the card are misinformed. Same drift class as pitfall #3 (generated surface not derived from its source).
- **Suggested Fix:** Make `server_capabilities_json` `pub` (or expose a `curvebook_mcp::server_capabilities()` accessor) and embed its value in the card instead of the literal.

### CB-1142 — Docs-site silently publishes a placeholder page when a `MANUAL_GUIDES` Markdown source is missing, and the readability gate skips it
- **Severity:** `P3`
- **Location:** `xtask/src/docs_site/sitemap.rs:826-848,940-983` (`assemble_site`, `render_fallback_page`), `xtask/src/docs_site/verify.rs:903-909` (`check_guide_readability`)
- **Evidence:** For each `PageSource::Markdown { repo_path }`, `assemble_site` renders the file only `if is_regular_file(&full)`; otherwise it calls `render_fallback_page(&item.rel_path)` (`:847`). Except for four automation pages that return `Err("required Markdown source missing ...")` (`:963-965`), the fallback emits a generic stub ("This reference topic mirrors typed metadata from the CurveBook registry generators below", plus at most one registry link) and returns `Ok`. `glossary.html` falls back to the hard-coded `GLOSSARY_SEED_TERMS`, and `collect_glossary_az_entries` does the same. `check_guide_readability` likewise `continue`s on a missing guide (`verify.rs:907-909`). The link resolver still maps other guides' links to the missing page through `known` (`:755`), so no broken-link error is raised either. All guide sources exist at HEAD, so this is latent.
- **Trigger / Impact:** Rename or delete a guide source such as `docs/reference/fitting.md` (or move it without updating `MANUAL_GUIDES.repo_path`): `cargo xtask docs-site --check` and the pages build pass, and `manual/latest/fitting.html` ships as a stub with the whole curve-fitting guide gone and no error. The gate fails open on exactly the drift it should catch.
- **Suggested Fix:** Treat a missing `repo_path` as an error for every `MANUAL_GUIDES` entry (as the automation pages already do) and delete the generic fallback branch and `GLOSSARY_SEED_TERMS` stub. If a guide is intentionally generated, give it `PageSource::PreRendered` instead.

### CB-1143 — `raw-ambient-fs` gate (pitfall #23) misses the method forms `Path::canonicalize()` and `File::options()`
- **Severity:** `P3`
- **Location:** `xtask/src/layers/hygiene.rs:13,21,76-79` (`RAW_AMBIENT_FS_PATTERNS`, `RAW_AMBIENT_FS_PREFILTER`, `check_source_hygiene_cached`)
- **Evidence:** The rule that pitfall #23 says "forbids new `std::fs::OpenOptions` and `std::fs::canonicalize` calls" in `crates/{ui-egui,engine,mcp,format}/src/` and `apps/*/src/` matches only the path spellings `std::fs::OpenOptions fs::OpenOptions std::fs::canonicalize fs::canonicalize` (`:13`) plus `use` imports of those paths (`:78`, with no module-alias list). `std::path::Path::canonicalize` / `PathBuf::canonicalize` (which call `fs::canonicalize`) are written `p.canonicalize()`, and `std::fs::File::options()` returns an `OpenOptions` builder. Neither contains a banned path token, so both pass. The UI-only `ui-raw-io` rule lists `File::options` (`:16`), but the ambient-fs rule used for engine/mcp/format/apps does not. Only test code uses these forms today (`crates/engine/src/lib.rs:1477`, a baselined file), so the gap is latent.
- **Trigger / Impact:** Adding `let real = user_path.canonicalize()?;` followed by `std::fs::File::options().write(true).open(&real)` to `crates/mcp/src/formats/mod.rs` reintroduces the check-then-open symlink TOCTOU that pitfall #23 describes, and `cargo xtask layers` passes. The test `raw_ambient_fs_flags_open_options_and_canonicalize_outside_platform_and_tests` covers only the path forms.
- **Suggested Fix:** Add `File::options` to `RAW_AMBIENT_FS_PATTERNS` and flag `.canonicalize(` method calls in the blanked production source (prefilter already includes `canonicalize`). Add both forms to the hygiene test.

### CB-1144 — `cargo xtask licenses` only checks `deny.toml`/`about.toml` allowlist parity, never that the allowlist is copyleft-free or that `cargo deny` exceptions are absent
- **Severity:** `P3`
- **Location:** `xtask/src/licenses.rs:111-123` (`check_allowlist_parity`), `xtask/src/licenses.rs:53-80` (`run`)
- **Evidence:** `check_allowlist_parity` fails only when `deny_allow.is_empty() || deny_allow != about_accepted`; the identifiers themselves are never checked against the MUST policy in `docs/licences.md:24` ("All copyleft licences are strictly banned … `GPL-*`, `AGPL-*`, `LGPL-*`"). The subsequent `cargo deny check licenses` then enforces whatever the (edited) allowlist says, and `[[licenses.exceptions]]` / `[[licenses.clarify]]` entries in `deny.toml` are not inspected at all. The module's own test even round-trips `'GPL-3.0-only'` through the parser as a normal allow entry.
- **Trigger / Impact:** A PR that adds `"LGPL-2.1-or-later"` (or `"MPL-2.0"`) to both `deny.toml` `[licenses] allow` and `about.toml` `accepted`, or a single `[[licenses.exceptions]] allow = ["GPL-3.0-only"], crate = "x"`, passes `cargo xtask licenses` and `ci policy`; the zero-copyleft MUST rule is then enforced only by human review.
- **Suggested Fix:** After the parity check, reject any allow/accepted identifier (and any `licenses.exceptions[*].allow` entry) whose SPDX id starts with `GPL`/`AGPL`/`LGPL` (reuse the prefix test already in `xtask/src/assets.rs:152`), with an actionable error.

### CB-1145 — `find_html_raw_close_tag_start` indexes past the end when a `<script>`/`<style>`/`<title>`/`<textarea>` open tag sits within a few bytes of EOF, panicking `brands`, `pages-site` and `docs-site` instead of returning their typed error
- **Severity:** `P3`
- **Location:** `xtask/src/scan_util.rs:655-663` (`find_html_raw_close_tag_start`), reached from `walk_html_events` (line 839) via `skip_html_raw_or_rcdata_element`
- **Evidence:** The candidate range is `(body_start..=b.len().saturating_sub(2 + t.len()))`. When the remaining body is shorter than `2 + tag.len()` bytes, `saturating_sub` yields `0`, so the inclusive range still yields `i = 0`, and the closure indexes `b[i]`, `b[i + 1]` and `b[i + 2..i + 2 + t.len()]` unchecked (xtask allows `clippy::indexing_slicing`, `xtask/src/lib.rs:11`). `walk_html_events` calls it with `rest = html.get(off..)` right after a raw-text open tag, so `rest` can be empty or a 1–7 byte fragment.
- **Trigger / Impact:** A tracked or `dist/` `.html` file whose content ends in `<script>` (rest = `""` → `b[0]` out of bounds), `<style><` or `<script></` panics `cargo xtask brands` (Lenient mode, `brands.rs:1912`), and the same input panics `pages-site`/`docs-site seo` (`walk_html_open_tags`, Strict) instead of producing the intended `unclosed <script> element` error. The gate still fails (closed), but with a panic backtrace that names neither the file nor the problem, and the Lenient path cannot fall back to treating the tail as raw text as designed.
- **Suggested Fix:** Return `None` early when `b.len() < body_start + 2 + t.len()` (or use `b.get(..)` for all three accesses); add `"<script>"` and `"<style></"` cases to the scan_util HTML tests.

### CB-1146 — `committed_schema_files_match_expected_set` hard-codes the persisted-schema file list as a test literal, so registering a new schema breaks `xtask` tests after `cargo xtask schemas` regenerates correctly
- **Severity:** `P3`
- **Location:** `xtask/src/schemas.rs:91-110` (`committed_schema_files_match_expected_set`)
- **Evidence:** The test builds `expected_files` from six string literals (`archive-manifest`, `batch-v1`, `document`, `journal-record`, `plate-map`, `preferences`) and calls `check_no_unexpected_schema_files` against the committed `docs/schemas/`. The source of truth is `curvebook_format::schemas::all_persisted_schemas()` (used by `run`, line 31), which `cargo xtask schemas --check` already compares file-by-file. This is the pattern pitfall #15 bans ("Never copy hashes, tool versions, or file lists as test literals").
- **Trigger / Impact:** A PR that adds a persisted format to `all_persisted_schemas()` and runs `cargo xtask schemas` (as pitfall #3 requires) gets a green `schemas --check` but a red `xtask` unit test reporting "unexpected schema file", which does not say which list to update. Conversely, the test gives no extra protection beyond the gate.
- **Suggested Fix:** Delete the test, or derive `expected_files` from `all_persisted_schemas()` under the `docs-site` feature; keep the repository-file check in `cargo xtask schemas --check` only.

### CB-1147 — Pitfall #6 evidence gate accepts any non-negative word after `manual:` as a "recorded" walkthrough, while the parenthesised form requires a date
- **Severity:** `P3`
- **Location:** `xtask/src/status/ui_evidence.rs:336-363` (`has_recorded_manual_run`), used by `validate_human_evidence` (line 286)
- **Evidence:** For the colon markers (`manual:`, `manual qa:`, `computer-use:` …) the function only takes the first word after the marker and rejects it if it is one of `none|no|todo|n/a|pending|tbd|planned|missing|needed|untested`; any other word (`ok`, `yes`, `done`, `verified`, `pass`) counts as a recorded run. The parenthesised markers (`manual (`, `computer-use (` …) instead require the bracket body to contain `202` (a year). So `manual (done)` is rejected but `manual: done` is accepted, and neither form needs a platform, date or link to a recording. When `has_recorded_manual_run` is true, `validate_human_evidence` returns no violation even with zero test identifiers.
- **Trigger / Impact:** Adding `- [x] Batch export dialog — manual: ok` to `docs/evidence/user-interface.md` (or `manual: yes` in a `docs/gui-workflows.md` §6.2 Human path cell) passes `cargo xtask status`, although pitfall #6 requires every `[x]` claim to cite a passing human-path test or a recorded human/computer-use walkthrough. The gate's own test treats `manual: 2026-11-16 macOS` as the accepted shape, so the date is the intended evidence but is not enforced.
- **Suggested Fix:** Apply the same "contains a `20YY-MM-DD` date" requirement to the colon form as to the parenthesised form (reuse one helper for both), and add `manual: ok` as a rejected case in `ui_evidence_section62_telemetry_and_static_wf_rules`.

### CB-1148 — Zero-egress check 2 only recognises `std`/`core::net`/`web_sys` names, so outbound sockets through crates already in `Cargo.lock` (e.g. `rustix::net`) pass both telemetry checks
- **Severity:** `P3`
- **Location:** `xtask/src/telemetry.rs:18-19` (`ALWAYS_BANNED_NET_PATTERNS`, `LOOPBACK_SCOPED_NET_PATTERNS`), `xtask/src/telemetry.rs:299` (`ALWAYS_BANNED_IMPORTS`), `xtask/src/telemetry.rs:247` (`is_banned_crate_name`)
- **Evidence:** Check 1 bans only HTTP/telemetry crate names (`reqwest ureq hyper … sentry opentelemetry …`); socket-level crates are allowed. Check 2 then looks for the identifiers `TcpStream`, `TcpListener`, `std::net`, `UdpSocket`, `ToSocketAddrs`, `core::net`, `Unix*` and `web_sys::*` leaves. A function-style socket API that never names those types is invisible: `rustix` (already in `Cargo.lock` at 0.38.44 and 1.1.6 as a transitive dependency) exposes `rustix::net::{socket, connect_v4, SocketAddrV4, Ipv4Addr}` behind its `net` feature, and `SocketAddrV4`/`Ipv4Addr` imported from `rustix::net` match none of the patterns (`std::net` is matched as a path, not the bare `Ipv4Addr`/`SocketAddrV4` leaves).
- **Trigger / Impact:** Adding `rustix = { version = "1", features = ["net"] }` to a crate manifest and, in its `src/`, `use rustix::net::{socket, connect_v4, AddressFamily, SocketType, SocketAddrV4, Ipv4Addr};` followed by `connect_v4(&socket(AddressFamily::INET, SocketType::STREAM, None)?, &SocketAddrV4::new(Ipv4Addr::new(203, 0, 113, 7), 443))` opens a non-loopback TCP connection, yet `cargo xtask telemetry` reports 0 violations (the numeric-IP checks only run inside `ALLOWED_LOOPBACK_NET_FILES`). The MUST rule "non-test TCP sockets are loopback-only" then depends on review alone for this path.
- **Suggested Fix:** Add `rustix::net`, `socket2`, `nix::sys::socket` (and the `net` feature of `rustix`) to the banned import/feature lists of checks 1–2, or invert check 2 to flag any `*::net::` path / `connect*(`/`bind*(` call outside `ALLOWED_LOOPBACK_NET_FILES`.

### CB-1149 — Workflow secret/write-job guard matches `allow_signing`/`refs/heads/main` as substrings (so negated guards pass) and is only applied to `release.yml`
- **Severity:** `P3`
- **Location:** `xtask/src/workflow_security.rs:148-189` (`check_release_workflow_authority`)
- **Evidence:** The function returns early unless `rel == ".github/workflows/release.yml"`. For jobs with write permissions or non-`GITHUB_TOKEN` secrets it requires `environment: release` and an "approved-ref" `if:` guard, but the guard test is `expr.contains("allow_signing") || expr.contains("allow_publish") || expr.contains("refs/heads/main")` (lines 168-171), with no check of the comparison operator or negation. `release.yml` itself already uses the inverted form at step level (`if: needs.git-sources.outputs.allow_signing != 'true'`, lines 362-398), so the pattern is one copy-paste away from job level. Other secret-using workflows are not checked at all: `.github/workflows/search-deploy.yml:163-171` exposes `secrets.CLOUDFLARE_API_TOKEN` and relies on `environment: search-worker`, which no gate enforces.
- **Trigger / Impact:** (1) A release job with `environment: release` and `if: needs.git-sources.outputs.allow_signing != 'true'` (or `if: github.ref != 'refs/heads/main'`) passes `cargo xtask telemetry` while running the signing/publishing job exactly on unapproved refs. (2) Deleting `environment: search-worker` from the Cloudflare deploy job (turning the token into a plain repository-secret reference) passes every gate, removing the environment's branch/reviewer protection from the production search deploy token.
- **Suggested Fix:** Parse the guard as `<expr> == 'true'` / `github.ref == 'refs/heads/main'` (reject `!=` and leading `!`), and apply the secret/write → required-environment rule to every workflow via a small `(workflow, job) → environment` table that includes `search-deploy.yml` → `search-worker` and `pages.yml` `deploy`.

### CB-1150 — `xtask version` / `check_citation_cff` hand-roll Gregorian leap-year validation for `date-released`
- **Severity:** `P3`
- **Location:** `xtask/src/version.rs:83-100` (`is_iso_date_yyyy_mm_dd`)
- **Evidence:** `is_iso_date_yyyy_mm_dd` validates `CITATION.cff` `date-released` with its own month-length table and `(year % 4 && !year % 100) || year % 400` leap rule. AGENTS.md §1 (MUST) says "Never add `chrono` or hand-roll calendar/leap-year math" and the workspace already standardises on the `time` crate. CB-985 covers the engine's copy in `crates/engine/src/cmd/project.rs`; this xtask copy is a separate instance not listed there.
- **Trigger / Impact:** No wrong answer today for 4-digit years; the impact is a MUST-rule violation in a gate that `cargo xtask ci policy` runs, plus a second calendar implementation that must be kept consistent with the engine one.
- **Suggested Fix:** Share one date-validation helper with the CB-985 remediation instead of a second hand-rolled calendar (the `time` crate is not currently in `Cargo.lock`, so adding it needs a licence and dependency review).

### CB-1151 — PowerPoint/Word export modal no longer reaches the native Save dialog; desktop "Export" writes no file
- **Severity:** `P1`
- **Location:** `crates/ui-egui/src/egui_shell/app_modals/export_office.rs:129,137` (`render_office_export_modal`); `crates/ui-egui/src/egui_shell/dialog_actions.rs:269-276` (`commit_active_dialog_action`)
- **Evidence:** The CB-1057 fix replaced `intents.push_engine(export_command_id, commit_params)` + `CloseAllModals` with `intents.push(UiIntent::DialogButtonAction { action: "ok" })`. The desktop shell only routes exports to the OS Save picker when it sees a `UiIntent::EngineCommand`/`Exec` whose id satisfies `is_desktop_host_routed_command` and has no `path` (`apps/curvebook/src/gui_window/intent_dispatch.rs:193-221`; `export.pptx`/`export.docx` are in `NATIVE_EXPORT_SPECS`, `desktop_host/file_ops.rs:576-594`). A `DialogButtonAction` falls through to `remaining_intents` and is executed in-app by `commit_single_intent(app, ToolCommandIntent::new("export.pptx", commit_params(doc)))`. `ExportPptxState::commit_params` / `ExportDocxState::commit_params` (`dialogs_canvas/layout_export.rs:571-580,673+`) carry no `path`, so the engine (`cmd/export.rs:693,718`) defaults `return_bytes = true`, writes nothing, and returns base64 in the payload; `commit_single_intent(..., close=true)` then closes the modal. The figure-export modal deliberately kept `push_engine` for exactly this reason (comment at `app_modals/export_figure.rs:218-220`). The workflow test was rewritten to read the in-app `DialogButtonAction` payload (`human_wf_import_export.rs:2457,2475`, new `dialog_ok_export_payload`), so it now asserts the broken path instead of the host-routed one. Regression of CB-1057 (#370).
- **Trigger / Impact:** Desktop app: File > Export > PowerPoint (or Word), choose options, click Export (or press Enter). No Save dialog appears, the modal closes, and no `.pptx`/`.docx` is written; the generated bytes are discarded. Silent loss of a user-facing export feature on every desktop platform.
- **Suggested Fix:** Restore host routing: on click/Enter push `intents.push_engine("export.pptx"|"export.docx", state.commit_params(doc))` built at click time (which still fixes the stale-snapshot half of CB-1057) followed by `CloseAllModals` (deferred by the desktop until the picker completes), or teach `commit_remaining_ui_intents` to translate a `DialogButtonAction("ok")` on `ExportPptx`/`ExportDocx` into a host command. Add a desktop-host test asserting the modal button triggers the native picker.

### CB-1152 — Grid display, copy and find show stale stored X slots instead of the generated sequence once a generated X cell has been excluded
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/data_grid/shortcuts.rs:41-53` (`effective_x_or_time_cell`); `crates/ui-egui/src/egui_shell/data_grid/multi_archetype/body.rs:244-256` (`render_single_multi_x_cell`); `crates/ui-egui/src/egui_shell/sheet_find_bar.rs:468-482`
- **Evidence:** All three UI paths return the stored `x_or_time_cell(row, subcol)` whenever a slot exists and only fall back to `generated_sequence_value` when the slot is absent. For `GeneratedSequence` tables the slots are normally width 0, but `DataSheet::set_x_or_time_excluded` (`crates/doc/src/links.rs:821-850`) materialises width-1 slots for every row holding `materialized_x_cell_at(r)` (a frozen copy of the then-current generated number). From then on the engine ignores the stored value (`XyTable::x_value_at` / `raw_x_value_at`, `crates/doc/src/archetypes.rs:409-418,433-437`, only read the slot's `excluded` flag), but the UI shows the stored value. `table.insertRows` then grows with `Cell::empty()` slots (`engine/src/cmd/table/structure.rs:85-90`) and `shift_rows_down` rotates `x_cells` (`archetypes.rs:2054-2055`), so the stored numbers drift away from their row index. The CB-1034 helper `effective_x_or_time_cell` copied this "stored slot wins" precedence instead of reusing the doc crate's canonical `materialized_x_cell_at`, adding a fourth copy of the sequence formula (doc x2, transform, UI).
- **Trigger / Impact:** XY table with generated X (start 0, step 10), 4 rows. Exclude the X cell of row 1 (materialises slots 0,10,20,30). Insert one row at row 0. Grid shows X = blank, 0, 10*, 20, 30 and Cmd+C copies `\t0\t10*...`; Find "40" finds nothing; while every analysis/graph uses X = 0, 10, 20, 30, 40 (and the exclusion mark is now on the wrong displayed value). Appended rows likewise display and copy as blank X, i.e. the CB-1034 empty-copy symptom returns for any generated table that ever had an X exclusion. The user sees X values that differ from the ones analysed.
- **Suggested Fix:** For `GeneratedSequence` mode, ignore the stored value in all three paths and use `XyTable::materialized_x_cell_at(row)` (value from the generator, `excluded` from the slot); delete `generated_sequence_value`. Add a grid/copy test that excludes a generated X cell, inserts a row, and checks displayed/copied X against `raw_x_value_at`.

### CB-1153 — Fit "Initial values" cache ignores the analysed data selection and survives Cancel, so a new fit session shows (and steps from) the previous session's auto guesses
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/fit_modal/constrain_initial.rs:261-274` (`render_fit_initial_tab`); `crates/ui-egui/src/egui_shell/fit_modal/mod.rs:228-245` (`reset_session_drafts`)
- **Evidence:** The CB-1046 memo is "fresh" when `mutation_seq`, `result_sheet_id` and `nl` match, but `extract_fit_data_points(doc, spec, nl)` (`fit_modal/helpers.rs:75-84`) also reads `spec.source_sheet_id` and `spec.selected_data_sets`, which are not in the key. Every pending-create fit uses the same draft id `pending-analysis` (`dialog_actions.rs:476` + `dialogs_canvas/mod.rs:988-989`), the Analyze dialog's sheet / data-set choice is UI-only (no `mutation_seq` bump), and `reset_session_drafts` (run on Cancel and on close) clears `dose_response_x_scale_cache` but not `initial_guess_cache`. So the cache from one session is accepted by the next session on different data. Regression of CB-1046 (#369).
- **Trigger / Impact:** XY sheet with data sets A (top ~100) and B (top ~5). Analyze > Nonlinear fit with only A selected > Initial tab shows "Auto (100)". Cancel. Analyze again with only B selected (same default equation) > Initial tab still shows "Auto (100)" and the B-specific guesses are never computed (same for switching the source sheet in the Analyze dialog). The Step buttons commit `initial_override = stale_auto ± 0.5` (`constrain_initial.rs:323-328`), so a stale guess derived from other data can be committed and can steer the fit to a different local optimum. "Has data" vs "Model default" labelling is also stale.
- **Suggested Fix:** Add `spec.source_sheet_id` and `spec.selected_data_sets` to `InitialGuessCache`'s key (or key on the whole `AnalysisSpec` data selection), and clear `initial_guess_cache` in `reset_session_drafts`. Add a test that runs two pending-create sessions on different data sets and checks the auto guesses differ.

### CB-1154 — Buffered info-notes edits are only flushed by the string `execute_command` path; control-protocol, typed and session-direct commands run (and save) without the typed notes
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/lib.rs:1361-1363` (`execute_command_with_journal`); missing in `execute_control_command` (`lib.rs:1531`), `execute_typed_with_journal` (`lib.rs:1393`), `execute_session_ui_cmd` / `execute_session_typed_cmd` (`lib.rs:710,718`) and their `_with_journal` twins (`lib.rs:1888,1900`); `crates/ui-egui/src/interaction.rs:634,1039-1066`
- **Evidence:** The CB-1004 fix stopped committing `info.setNotes` per keystroke: `sync_info_notes_text_field` now only sets `pending_info_notes_commit`, and the text lives in `text_field_buffers` until `flush_pending_info_notes` runs. The flush is called in exactly two places: the top of `dispatch_ui_event_inner` with `keep_if_focused = true` (so it is a no-op while the notes widget keeps focus) and `execute_command_with_journal` (the string `execute_command` path). Every other engine entry point on `UiApp` goes straight to `record_session_cmd_on` without flushing, in particular `execute_control_command`, which `control_io/dispatch.rs:244,727` uses for every non-`ui.*` control-protocol command, and `execute_typed[_with_journal]`. Before the change the document already held the text after each keystroke, so these paths saw it. Regression of CB-1004 (#370).
- **Trigger / Impact:** Control/agent session (the path `ui.event.dispatch` exists for): click `info.notes`, type "Lot 42 thawed 2x", then send `project.save` (or `edit.undo`, `project.exportPzfx`, a `doc.inspect`/`sheet://` read) over the control protocol. Focus is still on the notes widget, so nothing flushes; the save writes the old notes (silent data loss of typed text in the saved file), and `edit.undo` undoes the previous real edit while the buffered text is committed later on top of the undone state. The crash-recovery journal likewise never sees the notes until blur.
- **Suggested Fix:** Call `interaction::flush_pending_info_notes(self, false)` (skipping `info.setNotes`) in `record_session_cmd_on`'s callers via one shared pre-execute hook, i.e. in every `UiApp` execute entry point including `execute_control_command` and the typed/session variants, or flush inside `record_session_cmd_on` itself. Add a control-protocol test: type into notes, `project.save` with focus kept, reopen and assert the notes.

### CB-1155 — New inline-search `UnifiedQueryCache` ignores shortcut bindings, so rebinding a shortcut leaves stale shortcut text in search results; it also duplicates the palette's existing cache
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/search_engine.rs:219-266` (`UnifiedQueryCache::query`); `crates/ui-egui/src/egui_shell/top_chrome/right_group.rs:190,304,344`; parallel copy `crates/ui-egui/src/egui_shell/command_palette.rs:95-136` (`cached_query_unified`)
- **Evidence:** The CB-1005 cache key is `(query, max_rows, mutation_seq, active sheet, locale, recents)`. `query_unified` -> `index_commands` -> `filter_palette_commands` (`command_palette.rs:173-188`) resolves each row's `shortcut` from `app.shortcuts` and `app.canvas_dialogs.command_palette.shortcut_overrides` (`dialogs_canvas/command_palette.rs:182-192`), neither of which is in the key. Applying Preferences replaces `app.shortcuts` (`intents/executors/modals.rs:570-571`) without bumping `mutation_seq`, and `TopChromeEguiState.query_cache` persists after the dropdown closes. The new cache is also a second, near-identical copy of the palette's pre-existing `PaletteQueryCacheKey` cache (same key fields minus `max_rows`) rather than a shared helper, so the omission exists in both.
- **Trigger / Impact:** Type `undo` in the toolbar search (row shows Cmd+Z), Esc; Preferences > Keyboard shortcuts, rebind Undo, Save; click the search field again (query `undo` still in the box, no document edit in between): the dropdown still advertises the old shortcut until some document mutation or query edit. Same for Cmd+K. Misleading UI only.
- **Suggested Fix:** Add a shortcut-registry revision (or hash of `app.shortcuts` + overrides) to the key, or clear both caches in the `ClosePreferences { save: true }` executor; make the palette reuse `UnifiedQueryCache` instead of its private copy.

### CB-1156 — Multivariate bubble-scatter label repulsion passes every plotted point as an obstacle, making label layout O(48 × 256 × N)
- **Severity:** `P1`
- **Location:** `crates/chart/src/multivariate_layout/multivariate.rs:224-287` (`emit_bubble_markers_and_labels`), `crates/chart/src/multivariate_layout/multivariate.rs:1209-1230` (`render_repelled_bubble_labels`), `crates/chart/src/scales/label_layout.rs:54-205` (`place_repelled_labels`)
- **Evidence:** `emit_bubble_markers_and_labels` pushes the center of every rendered bubble into `point_obstacles` (line 251; `Vec::with_capacity(mapped_points.len())`) and passes the whole vector to `place_repelled_labels` whenever any row has a label (`label_column` set, `UnifiedV1` profile). `place_repelled_labels` caps the active labels at `MAX_REPELLED_LABELS = 256` but never caps obstacles. Phase 1 loops `active labels × 8 candidates × obstacles` (lines 119-136). Phase 2 runs up to `max_iters = 48` passes, and each pass loops `active labels × obstacles` (lines 178-196). Phase 2 stops early only when no two *labels* overlap, which rarely happens once 256 labels share a dense plot. The volcano caller of the same function caps obstacles at `VOLCANO_MAX_OBSTACLE_HITS = 128` (`volcano_ba.rs:41,606-626`), with the comment "so layout stays < 1 ms at 50k points". The bubble caller has no such cap. Each label's text is also measured once (`measure_text_pt_with_typography`, line 1220) for all N labels, not only the 256 active ones. This runs inside `compile_graph`, so it is paid on every recompile, export and preview.
- **Trigger / Impact:** The trigger is a Multiple-Variables bubble scatter of 50,000 rows with a label column (for example gene or sample IDs). Phase 2 alone does about 48 × 256 × 50,000 ≈ 6×10^8 rectangle-overlap tests, and phase 1 adds about 256 × 8 × 50,000 ≈ 10^8. That is several seconds of CPU per compile. At 10^5 rows it exceeds 10 s, and every edit that recompiles the graph freezes for that long.
- **Suggested Fix:** Bound the obstacle set the same way volcano does. Pass only the anchors of the active labels, or the K points nearest to them (for example 128). Alternatively, bucket obstacles in a uniform grid (cell ≈ label size) and test only the neighbouring cells. Measure text only for the labels that are actually placed.

### CB-1157 — Every plotted point eagerly allocates and formats hover metadata (`PlottedPointMeta`) on every compile, including headless exports that never hover
- **Severity:** `P2`
- **Location:** `crates/chart/src/xy/series.rs:1245-1258` (`push_xy_point_meta`), `crates/chart/src/scene.rs:392-399` (`PlottedPointMeta`); same pattern in `multivariate_layout/multivariate.rs:263-269`, `column_grouped/items.rs:99,1396`, `multivariate_layout/diagnostics/volcano_ba.rs:355,412`, `scatter_common.rs:93`; re-cloned per point in `multivariate_layout/layout_sheet.rs:765-771`
- **Evidence:** For every marker, and for every summary point of a line-only series (`series.rs:970-973`), `push_xy_point_meta` pushes a `PlottedPointMeta`. It clones `data.sheet_id` (a `String`-backed `SheetId`) and `data.label` (a `String`), and builds `value_summary` with `format!("X={}, Y={}", format_point_value(vx), format_point_value(vy))`. `format_point_value` → `curvebook_text::format_axis_tick` allocates its own `String` per value. That is about 5 heap allocations plus two locale-aware float formats per point. The only consumers are pointer hover and brushing (`ChartScene::hit_test_point`, `ui-egui canvas_view/graph_overlays.rs:154-157`, `trailing_studio/drill_back.rs`) and the bounded overplotting advisory, which reads only `center_pt`/`radius_pt`. Even so, the metadata is built unconditionally on every `compile_graph`, including SVG/PDF/PNG export, MCP `render_preview`, and the linked-axis member compiles in `resolve_linked_graph_for_compile` that keep only the resolved domains. `compile_layout` then deep-clones every point's strings again when it embeds each panel (`layout_sheet.rs:765-771`).
- **Trigger / Impact:** The trigger is an XY scatter of 10^6 points (or 10^5 points × 10 series). Each compile does about 5×10^6 small allocations and 2×10^6 float-to-string conversions, roughly 0.3–1 s of CPU, and keeps about 120–150 MB of hover strings alive in the scene. A layout that embeds the graph pays that again. The work is O(N) per compile and is repeated on every recompile triggered by an edit.
- **Suggested Fix:** Store only `center_pt`, `radius_pt`, a compact `(series_index, row, col, subcol)` and the raw `(x, y)` values in `PlottedPointMeta`. Resolve `sheet_id`/`series_label` through a per-series table on `ChartScene`, and format `value_summary` lazily in the hover/drill-back UI for the single hit point. Optionally add a `CompileOptions` flag to skip hover metadata for export-only compiles.

### CB-1158 — Raster backend never culls primitives outside the target, so zoomed viewport renders and pan strips still flatten, stroke and glyph-outline the whole scene
- **Severity:** `P2`
- **Location:** `crates/render/src/rasterizer/vello_backend.rs:166-213` (`render_scene_with_affine` primitive loop), `:949-1028` (`draw_path`), `:1030-1082` (`draw_text`)
- **Evidence:** The loop over `scene.primitives` drops a primitive only when its *clip rectangle* (usually the whole plot rect) misses the target (`effective_clip.is_empty()`). The geometry itself is never bounds-tested against `effective_clip`. Every off-target path is still mapped command by command into a `BezPath` (`fill_bezpath_px_into`) and handed to `vello_cpu` `fill_path`/`stroke_path`, which expands strokes and flattens curves before its tile-level culling. Likewise, `draw_text` runs `split_rich_text_lines` and `outline_rich_text_rotated_with_typography` (per-glyph font lookup and outline building) for every text primitive whose clip intersects the target, wherever the text actually lies. `render_scene_viewport` is the canvas path. It runs for every zoom level (400%–3200% renders only the visible viewport) and, in `ui-egui canvas_view/async_raster.rs:376-390`, once per exposed pan strip on top of full-viewport renders. Each of those calls re-traverses and re-strokes the entire scene, even when the strip is a few pixels wide.
- **Trigger / Impact:** The trigger is a scatter of 10^5 square/triangle/open-circle markers (the opaque filled+stroked-circle batch does not apply to these), or a 10^6-point connecting line, viewed at 800% zoom. About 99% of the geometry is off-screen, yet each render still builds and strokes all 10^5 marker paths or all 10^6 line segments. A single pan triggers up to two strip renders of the same full cost, so each pan or zoom step costs the full O(scene) raster time (hundreds of ms) instead of being proportional to the visible content.
- **Suggested Fix:** Compute a cheap axis-aligned bound per `Path` (control-point hull plus half the stroke width plus the miter margin) and per `Text` (anchor ± `font_size × line count × max advance`, or the cached `text_primitive_bounds_pt`). Skip the primitive when the transformed bound misses `effective_clip`. For long polylines, clip the point run to the expanded clip rect before building the `BezPath`, reusing the analytic clipping already used for dashed polylines.

### CB-1159 — Dense XY series are emitted vertex-for-vertex and marker-for-marker with no pixel-level decimation, so 10^5–10^6-point graphs become slow and then hit the 500k-primitive/2M-command caps
- **Severity:** `P2`
- **Location:** `crates/chart/src/xy/series.rs:1705-1773` (`build_clipped_xy_cell_paths`), `:943-949` (connecting-line emission), `:1260-1290` (`emit_xy_markers`); caps at `crates/render/src/rasterizer/mod.rs:41` (`MAX_RASTER_PRIMITIVES = 500_000`), `crates/svg/src/writer/mod.rs:31-34,597`, `crates/pdf/src/writer/mod.rs:69-75,249`
- **Evidence:** `build_clipped_xy_cell_paths` walks `run.windows(2)` and appends one `LineTo` per data segment (`append_clipped_segment`), whatever the plot width. A 10^6-row series becomes one `Path2D` with about 10^6 `PathCmd`s (56 bytes each, about 56 MB). The same pass also builds `data_runs: Vec<Vec<(f64,f64)>>` and `summary_markers` (40 bytes per point) copies. `emit_xy_markers` emits one `ScenePrimitive::Path` with its own heap `Vec<PathCmd>` per point (6 commands for a circle; 2 primitives for semi-filled markers). `grep` finds no decimation, LTTB or min/max bucketing anywhere in `crates/chart`. Every backend then pays O(N): raster strokes all segments, SVG formats every coordinate pair, and PDF writes about 320 raw bytes per marker. The hard budgets then turn dense graphs into outright failures. More than 500k markers (250k semi-filled) makes `render_scene_viewport` return `Err`, so the canvas shows nothing (`async_raster.rs` `.ok()?`), and SVG/PDF export fail with `ResourceLimit`. A line of more than 2M points exceeds `MAX_SVG_PATH_COMMANDS`/`MAX_PDF_TOTAL_PATH_COMMANDS`. PDF scatter exports already fail at about 200k markers because 200k × ~320 B exceeds `MAX_PDF_RAW_STREAM_BYTES` (64 MiB).
- **Trigger / Impact:** For a 10^6-row time-series line at a 500 px plot width, about 2,000 min/max vertices would render pixel-identically, yet the scene carries 10^6 vertices. Every compile, raster, and export therefore costs O(10^6), with about 100 MB scene allocations, and the SVG is about 17 MB. A 600k-point scatter cannot be previewed or exported at all.
- **Suggested Fix:** In `build_clipped_xy_cell_paths`, after projection to points, apply min/max-per-pixel-column decimation (keep first, last, min-y and max-y per 0.5 px X bucket) for `PointToPoint`/`Staircase` runs whose vertex count exceeds about 4× the plot width in points. This is exact at the target resolution for both vector and raster output. For markers, drop exact pixel-duplicates at 0.25 pt quantization in `emit_xy_markers` (the raster circle batch already does this at `vello_backend.rs:727-735`, but only after building every path), or warn and switch to a density/raster layer above a threshold instead of failing at the primitive cap.

### CB-1160 — PDF writer re-emits a save/clip/colour/line-style/restore preamble around every path, roughly doubling content-stream size and viewer clip work for marker-dense figures
- **Severity:** `P3`
- **Location:** `crates/pdf/src/writer/stream.rs:179-227` (`StreamCtx::emit_path`), `:253-280` (`emit_stroke_style`)
- **Evidence:** For every `ScenePrimitive::Path`, `emit_path` writes `q`, a fresh clip `x y w h re W n` (whenever the primitive carries `clip`, which every XY marker, error bar and line does: `Some(scene.plot_rect_pt)`), the `/GSa…` alpha state, fill colour, stroke colour, `w J j` and the dash array, then the path, the paint operator and `Q`. No state is carried between consecutive primitives, even when they share the same clip rectangle and paint, as all markers of one series do. A filled+stroked circle marker therefore costs about 120 bytes of preamble plus about 200 bytes of geometry. It also makes the viewer intersect a new clip path for every marker.
- **Trigger / Impact:** The trigger is a scatter of 150k markers. That is about 48 MB of raw content stream, about 18 MB of it redundant preamble, and it runs up against `MAX_PDF_RAW_STREAM_BYTES` (64 MiB), so PDF export fails at about 200k markers instead of about 320k. The exported PDF also renders slowly in Acrobat/Preview because each marker sets up its own clip. Writing and deflating the redundant bytes adds proportionally to export time.
- **Suggested Fix:** Track the current clip/colour/line-width/cap/join/dash/alpha state in `StreamCtx`. Open one `q … re W n` group per run of consecutive primitives with the same clip (closing it with `Q` only when the clip changes), and emit colour and stroke operators only when they differ from the current state.

### CB-1161 — XY `BarWithReplicates` replicate overlay linearly scans all bar summaries for every replicate dot (O(R × N))
- **Severity:** `P3`
- **Location:** `crates/chart/src/xy/series.rs:1060-1079` (`render_xy_bars`, `x_ax_pt` closure)
- **Evidence:** When `replicate_overlay` is set, the overlay loop runs once per replicate in `data.replicates`, which is one entry per active Y subcell. Each iteration calls `x_ax_pt`, and `x_ax_pt` does `summary_markers.iter().find(|m| (m.2 - rx).abs() <= 1e-12)` to recover the bar's mapped X. `summary_markers` holds one entry per visible row, in row order, and `data.replicates` is also row-ordered, so a forward cursor or a direct `row → x_pt` index would do the same work in O(1). Separately, `bar_w_pt` collects and sorts all summary X coordinates (`O(N log N)`) on every compile, which is fine. This runs on every compile of the graph.
- **Trigger / Impact:** The trigger is an XY table of 20,000 rows × 3 replicates shown as bars with a replicate overlay. That is 60,000 × 20,000 / 2 ≈ 6×10^8 float comparisons, about 0.5–1 s per compile, and it grows quadratically with row count. With 2,000 rows it is about 6×10^6 comparisons, which goes unnoticed.
- **Suggested Fix:** Build a `HashMap<usize /*row*/, f64 /*x_pt*/>`, or walk `summary_markers` with a monotone cursor alongside `data.replicates` (both are row-sorted), keyed by row instead of an exact-float X comparison.

### CB-1162 — Colour-vision preview filter runs 6 `powf` calls per pixel on every canvas raster, with no LUT or repeated-colour shortcut
- **Severity:** `P3`
- **Location:** `crates/render/src/rasterizer/mod.rs:384-392` (`apply_canvas_preview_filter`), `crates/palette/src/cvd.rs:112-125` (`simulate_cvd`), `crates/palette/src/space.rs:420-430` (`srgb_channel_to_linear`, `linear_channel_to_srgb`)
- **Evidence:** When a Deuteranopia, Protanopia, Tritanopia or Grayscale preview is active, `render_scene_viewport` (`vello_backend.rs:105-107`) calls `apply_canvas_preview_filter` on the whole viewport image. For every pixel, `simulate_cvd` runs `to_linear()` (3 × `powf(2.4)`), recomputes `simulation_matrix` (table lookup or lerp), and `to_rgba8()` (3 × `powf(1/2.4)`). The pixel count is fixed per frame and most pixels are a handful of colours (paper white, axis black, a few series colours), so nearly all of this transcendental work is repeated. The filter runs on every canvas render while the mode is on: zoom, edit, resize, and the full-viewport renders between pan strips.
- **Trigger / Impact:** On a 2560×1600 viewport (4.1 M pixels) with the deuteranopia preview on, each render does about 25 M `powf` calls, roughly 0.3–0.5 s of extra latency on the raster worker for every zoom or edit step. Without the filter the same render costs only the vello pass.
- **Suggested Fix:** Hoist `simulation_matrix` out of the pixel loop. Use a 256-entry `u8 → linear f32` LUT and a 4096-entry `linear → u8` LUT (or a small `last_in → last_out` memo, which catches the long runs of identical pixels) instead of `powf` per channel. Alternatively, filter the scene's paint colours once (O(primitives)) before rasterizing, since the filter is a per-colour map (this differs only at anti-aliased edges).

### CB-1163 — `compile_layout` deep-copies every primitive, raster buffer and hover string of each panel scene instead of moving them
- **Severity:** `P3`
- **Location:** `crates/chart/src/multivariate_layout/layout_sheet.rs:715-772` (`emit_placed_panel`), `:811-868` (`transform_primitive`)
- **Evidence:** Each `LiveGraph` panel's `ChartScene` is compiled into `compiled_graphs` (`compile_or_fetch_layout_graph`, lines 293-327), and then `emit_placed_panel` borrows it. For every sub-primitive, `transform_primitive` allocates a new `Vec<PathCmd>`, clones `RichText`, and clones `SceneRasterImage::rgba` byte for byte (line 854). Every `PlottedPointMeta` is re-cloned with its three heap strings (lines 765-771). The sub-scenes are dropped when `compile_layout` returns. The copy is only needed when the same graph appears in more than one panel, which is the case `graph_cache` exists for, yet it is paid for every panel. Layouts are compiled for every layout canvas refresh and every layout export.
- **Trigger / Impact:** The trigger is a 6-panel layout of 50k-point scatters, or panels whose graphs embed multi-megapixel images. Each compile allocates the panel scenes twice (about 300k extra marker `Vec`s, 300k hover-string triples, plus a full copy of every embedded image), roughly doubling compile time and peak memory for layouts.
- **Suggested Fix:** Count the panel uses of each `cache_idx`. For the last (usually only) use, `std::mem::take` the sub-scene and transform its primitives and points in place (`translate`/scale the existing `Vec`s and `Path2D`s, as `Path2D::translate_in_place` already does). Clone only for earlier uses of a shared entry, and share raster pixels through `Arc<[u8]>` so they are never duplicated.

### CB-1164 — Multivariate scatter maps categorical X/colour levels with a per-row `String` allocation plus a linear `position` scan over all levels
- **Severity:** `P3`
- **Location:** `crates/chart/src/multivariate_layout/multivariate.rs:156-158` (`extract_bubble_data`), `:505-516` (`extract_row_color`), `:110-128` (`cell_token_cow`, `cell_token`)
- **Evidence:** For each row, a categorical X axis does `cell_token(x_col, row)` (`Cow::into_owned`, so it allocates even for borrowed text, and numeric cells go through `format!("{v}")`) and then `x_levels.iter().position(|l| l == &tok)`. A categorical colour channel repeats the same allocate-and-linear-scan against `cat_levels` in `extract_row_color`. The level lists come from `column_categorical_levels` and have one entry per distinct value. Cost is O(N × L) string comparisons plus N allocations per compile. The same `position` scan pattern appears in sibling helpers that use these lists.
- **Trigger / Impact:** The trigger is a 10^5-row table with a categorical X column of 2,000 distinct IDs (for example per-subject or per-well). That is about 10^8 string comparisons (≈ 0.3–0.5 s) plus 2×10^5 allocations on every compile. With the usual ≤ 20 levels the cost is negligible.
- **Suggested Fix:** Build a `HashMap<&str, usize>` from the level list once per compile and look tokens up with `cell_token_cow` (borrowed, so no allocation for text cells). Format numeric tokens into a reused scratch `String`.

### CB-1165 — Every mutating command (except the narrow `table.setCell` fast path) deep-clones the whole `ProjectDocument` and then re-validates the whole document
- **Severity:** `P1`
- **Location:** `crates/engine/src/lib.rs:1287-1289` (`execute_mutating_typed_with_hook`, `let before = self.record_undo.then(|| self.doc.clone())`), `crates/engine/src/lib.rs:1344` (`curvebook_format::validate_project_document_with_flags(&self.doc, ..)`), `crates/format/src/archive/validation.rs:94-145` (`validate_project_document_inner`)
- **Evidence:** `Session::execute*` -> `execute_typed_checked_with_hook` -> `execute_mutating_typed_with_hook` runs for every command whose spec has `MUTATES_DOCUMENT`. It only skips `checkpoints`/`image_assets`; every `DataSheet` (all `Vec<Vec<Cell>>` columns, ~40 B per `Cell` plus a heap `String` per text cell), every `ResultSheet` (tabs, `analyzable_data`, fitted curves, bootstrap distributions), every graph and layout is deep-copied into the undo snapshot before the handler runs. After the handler returns `mutated`, `validate_project_document_with_flags` walks the whole document again, several times: `validate_structural_limits` (`total_allocated_cells`, result-tab cell count, `total_cell_text_bytes` over every data/result cell), `first_non_finite_float` (every numeric cell in every sheet), per-sheet `ds.validate()`/`validate_finite_metadata`/`validate_exclusion_notes`, `res.validate()`, `graph.validate()`, and `detect_dependency_cycles` (rebuilds the sheet index + adjacency). The only O(1) path is `prepare_fast_set_cell_typed` (`cmd/table/cells.rs:159-190`), and it bails to the general path when *any* result sheet depends on the edited table, *any* graph anywhere has point overrides, or *any* result sheet is `Dirty` — i.e. in the normal "table -> analysis -> graph" workflow. Graph styling, axis edits, renames, notes, exclusions, column titles, layout moves etc. never touch data yet pay the full data-proportional clone + scan.
- **Trigger / Impact:** A project with a 10^6-cell table (MAX_ROWS = 10^6; MAX_PROJECT_CELLS = 5·10^7) plus a few analyses: each graph-colour change, each single-cell commit in an analysed table, each rename = ~40 MB+ deep clone (millions of allocations for text cells) + 3–5 full linear scans. Roughly 50–200 ms per command at 10^6 cells and seconds at 10^7 cells, on the UI thread for GUI-issued commands; slider/spinner-driven graph edits and paste-heavy sessions stutter. The 25 M-cell undo budget also means up to 25 full copies of a 1 M-cell document are retained (~1 GB).
- **Suggested Fix:** Make the undo snapshot structurally shared: store sheets as `Arc<DataSheet>`/`Arc<ResultSheet>` (or column vectors as `Arc<[Cell]>`) so `doc.clone()` is O(sheets) and mutation uses `Arc::make_mut` (copy only the touched sheet). Scope post-command validation to the sheets the command touched (spec effects already classify graph/layout/table commands; the handler already knows its target `SheetId`), keeping the full validation for open/import/merge. Extend the fast path to "sheet has dependents" by doing the in-place delta and then a dirty-closure recalc seeded with that sheet.

### CB-1166 — MultipleVariables table commands evaluate every calculated-variable formula twice (three times for `table.sortRows` by a calculated column)
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/table/structure.rs:496` (`exec_insert_rows`), `:792` (`exec_duplicate_column`), `:1249,1315` (`exec_sort_rows`), `crates/engine/src/cmd/table/multivariate.rs:588` (`table.setCalculatedVariable`), `:668` (`table.unlinkCalculatedVariable`); second evaluation at `crates/engine/src/dag/recalc.rs:272` (`evaluate_data_sheet_node`)
- **Evidence:** Each handler runs inside `mutate_doc_data_sheet_and_recalc` (`cmd/table/cells.rs:259-271`) and calls `evaluate_data_sheet_calculated_variables_cancellable(ds, ..)` on the edited sheet inside the closure. The helper then calls `recalculate_dirty_with_links_and_warnings(doc, &[id], ..)` with that same sheet as the dirty seed. Because the sheet has calculated variables, `has_fallible_dirty_ds` is true, so `run_pass(doc, true)` -> `evaluate_data_sheet_node` -> `evaluate_data_sheet_calculated_variables_with_budget` re-plans and re-evaluates every calculated column over every row again (`transform/src/formula/dag.rs:185-`, no dirty-column tracking), producing identical values. `exec_sort_rows` additionally clones the whole sheet into `probe` and evaluates all formulas on it first (`:1247-1249`) when sorting by a calculated column.
- **Trigger / Impact:** MV table with 10^5–10^6 rows and a few calculated variables (e.g. log-transform, ratio): every insert-row, duplicate-column, sort, set/unlink formula does 2× (sort by calc column 3× + a full sheet clone) the formula work, i.e. 2–3 × rows × formulas expression evaluations (hundreds of ms at 10^6 rows). The same recalc path also re-evaluates all formulas over all rows on every general-path `table.setCell` into such a sheet (the fast path refuses sheets with calculated variables), so single-cell typing in a large MV sheet is O(rows × formulas) per commit.
- **Suggested Fix:** Drop the in-closure evaluation and rely on the recalc pass (it already evaluates the seeded sheet), or have the closure report "already evaluated" so `evaluate_data_sheet_node` skips formula evaluation for that seed. For the sort probe, evaluate only the sort column's formula dependencies. Longer term, track which source columns changed and re-evaluate only dependent calculated columns.

### CB-1167 — Analysis commands deep-clone the whole document a second time for recalc rollback that `Session` already provides
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/analysis/mod.rs:258` (`exec_analyze_run`), `:407` (`recalculate_and_summarize_result`, used by `analysis.add`/`analysis.run`/`stats.run`/`fit.run`/`transform.run`/`analysis.updateParams`/`retargetData`), `:548` (`run_existing_or_project_analysis`); clone at `crates/engine/src/dag/recalc.rs:121-129` (`recalculate_project_scoped`)
- **Evidence:** These call `dag::recalculate_project_with_report_cancellable` / `recalculate_dirty_with_report_cancellable`, which pass `caller_handles_rollback = false` with `cancelled = Some(..)`. In `recalculate_project_scoped`, that combination stages `let mut working = doc.clone()` whenever an in-scope data sheet has links/calculated variables (`has_fallible_dirty_ds`) or two or more result sheets are in scope (`multi_result_cancellable`). Every engine command, however, already runs inside `Session::execute_mutating_typed_with_hook`, which took its own full `before` snapshot and restores it on any `Err` (including `Cancelled`). The table/info/import paths correctly use `recalculate_dirty_with_links_and_warnings(.., caller_handles_rollback = true)`; the analysis group does not.
- **Trigger / Impact:** `analysis.run` with no `sheet_id` / `analyze.run` (always ≥2 results in scope in a real project), or `analysis.updateParams` on a fit that feeds a downstream transform/normalize/residuals result: one extra full `ProjectDocument` deep copy per command on top of the undo snapshot — e.g. +40 MB copy / tens of ms at 10^6 cells, doubled peak memory.
- **Suggested Fix:** Route the three analysis call sites through the `caller_handles_rollback = true` variants (`recalculate_project_with_links_report(doc, None, Some(cancelled), true)` / `recalculate_dirty_with_links_report(.., true)`), as `cmd/project/mod.rs:91,108` already do. The same pattern also occurs in `services/formats.rs:633` (`finalize_promoted_imported_analyses`, `caller_handles_rollback = false`), reached from `table.importPrism` inside `Session` (`cmd/table/import/interchange.rs:151`), adding another full-document copy to every `.prism` import with promoted analyses; when called from a command path it should pass `true` too.

### CB-1168 — Atomic groups and atomic batches take a throw-away full undo snapshot (and full validation) for every inner step
- **Severity:** `P2`
- **Location:** `crates/engine/src/services/batch.rs:362-412` (`execute_batch_atomic_with_progress_and_budget`), `crates/engine/src/lib.rs:903-915` (`execute_atomic_group`), `crates/engine/src/lib.rs:867-897` (`collapse_atomic_group`)
- **Evidence:** Both entry points first `self.clone()` the whole `Session` (full `ProjectDocument`, including checkpoints and image assets) as the rollback baseline. Each inner `execute_with_caller` then goes through `execute_mutating_typed_with_hook`, which deep-clones the document again into an undo entry and runs full-document validation (see the first finding). On success `collapse_atomic_group` discards every one of those intermediate undo entries (`self.undo_stack = baseline.undo_stack`) and pushes a single entry built from the baseline document; on failure the whole session is replaced by the baseline. So N−1 of the N per-step snapshots are pure waste. `collapse_atomic_group` also runs `docs_equal_ignoring_selection`, a full structural comparison of both documents. The `Session::record_undo` flag (`lib.rs:132,613`) that would suppress the per-step snapshot exists but is only used by `new_without_undo`.
- **Trigger / Impact:** Hot GUI paths go through these: find/replace "Replace all" (`ui-egui/.../find_replace.rs:244`), cut/clear across sheets (`clipboard.rs:127`), multi-step dialog commits (`dialog_actions.rs`), power wizard, plus MCP `command_batch` and control-protocol batches. A 20-step MCP batch on a 10^6-cell project = 21 full deep copies + 20 full validations + 1 full compare (~1–4 s), where 1 copy suffices. (The UI wrapper `UiApp::execute_atomic_group`, `ui-egui/src/lib.rs:642-648`, additionally clones the baseline session a second time just to pass it by value to `collapse_atomic_group`.)
- **Suggested Fix:** Inside the group/batch, set `record_undo = false` for the inner steps (restore it afterwards) and rely on the baseline for rollback — but keep a per-step rollback path: since `restore_before` only restores the doc when a snapshot exists, make the batch/group treat any inner `Err` as a full rollback to the baseline (which both already do) and document that `execute_atomic_group` closures must propagate errors. Let `collapse_atomic_group` take `&mut Session`/`&Session` for the baseline fields it needs so the UI does not have to clone twice, and compare `mutation_epoch` before falling back to the full document comparison.

### CB-1169 — Every journaled Undo/Redo serialises and compresses the entire project into a recovery checkpoint
- **Severity:** `P1`
- **Location:** `crates/engine/src/lib.rs:352-356` (`command_requires_wal_checkpoint`), `:361-384` (`record_outcome_to_journal`), `:448-452` (`checkpoint_journal` -> `curvebook_format::save_project_bytes`); `edit.undo`/`edit.redo`/`project.createCheckpoint`/`table.excludeCellsWithReason` carry `Effects::REQUIRES_WAL_CHECKPOINT` (`cmd/command.rs:482,536,550,882`)
- **Evidence:** The desktop host runs every engine command through `DesktopHost::execute_journaled_with` -> `UiApp::execute_command_with_journal` -> `Session::execute_and_record` (`apps/curvebook/src/desktop_host/session.rs:549-585`, `ui-egui/src/lib.rs:1324-1340`). `record_outcome_to_journal` routes any mutating command whose spec has `REQUIRES_WAL_CHECKPOINT | READS_FILESYSTEM` to `checkpoint_journal`, which calls `save_project_bytes(&self.doc)` — full JSON serialisation of every sheet, ZIP/deflate packing — and then `journal.checkpoint` publishes it atomically (temp file + fsync + rename) and truncates the WAL. It runs synchronously inside the `after_commit` hook of the command, i.e. on the GUI thread before the frame continues. Undo/redo themselves are O(1) pointer swaps (`UndoEntry::swap_into_document`), so the checkpoint dominates their cost entirely. `table.excludeCellsWithReason` (the "exclude with note" action) pays the same full save per click.
- **Trigger / Impact:** Desktop session with a 10^6-cell project (tens of MB of JSON before compression): each Cmd+Z / Cmd+Shift+Z press costs a full save — roughly 0.5–3 s of serialisation + deflate + fsync — so stepping back five edits freezes the UI for several seconds, and holding Cmd+Z (key-repeat) queues full saves. The same applies to each "exclude with reason" click.
- **Suggested Fix:** Journal undo/redo as deterministic WAL records instead of snapshots, e.g. record `{"command_id":"edit.undo","target_mutation_epoch":N}` and let replay re-run the original commands up to the restored epoch, or record the restored state as a delta against the last checkpoint. At minimum, coalesce: mark the journal "needs checkpoint" and write the snapshot from a background thread / idle timer (debounced), keeping the existing atomic publish. For `table.excludeCellsWithReason`, pass the timestamp explicitly in the journaled params (the reason it needs a snapshot is a wall-clock default) so it becomes replayable.

### CB-1170 — Recalc re-imports every linked region of a sheet with one full-sheet clone per region, even when only an unrelated cell or a single upstream changed
- **Severity:** `P2`
- **Location:** `crates/engine/src/dag/links.rs:683-731` (`refresh_data_sheet_links`, `let mut target = ds.clone()`), `:493-680` (`refresh_single_region`, `let mut staged = target.clone()` at `:599`, `info_snapshot ... .cloned()` at `:596`), reached from `crates/engine/src/dag/recalc.rs:260` (`evaluate_data_sheet_node`)
- **Evidence:** `evaluate_data_sheet_node` runs for every in-scope unfrozen data sheet that has any `linked_regions`. `refresh_data_sheet_links` first deep-clones the whole target sheet (to read `working` immutably), then loops over *all* regions; for each live internal/result/external region `refresh_single_region` deep-clones the (already cloned) target again into `staged`, clones the paired `InfoSheet`, clears the region and re-runs the full `apply_import_link_pipeline` from the source, then replaces `target` with `staged`. Nothing checks whether the region's upstream sheet is actually in the dirty closure, so (a) a commit to any non-linked cell of a sheet that contains links (the sheet is its own dirty seed) re-imports every region, and (b) an edit in one of K upstream sheets re-imports all K regions.
- **Trigger / Impact:** A summary/collation table of 10^5 rows that pulls 10 linked regions from 10 source tables (or extracted result tabs): one cell edit in any source, or a manual note typed into the summary table, costs 11 full-sheet clones (~10^6 cells copied each for a 10-column × 10^5-row sheet) plus 10 full import-pipeline passes — hundreds of ms to seconds per keystroke-commit.
- **Suggested Fix:** Swap the target out with `std::mem::take` (self-links are rejected by `check_explicit_self_cycles`, so `working` never needs to read the target) instead of cloning it; stage per region only the region's footprint (or clone once per sheet, not per region, and roll back from the whole-sheet copy on error); and pass the dirty closure into `refresh_data_sheet_links` so regions whose upstream sheet is not dirty (and not stale) are skipped.

### CB-1171 — Point-override bookkeeping rescans every column bottom-up twice per cell edit once any graph has a per-point style override
- **Severity:** `P3`
- **Location:** `crates/engine/src/cmd/graph/point_overrides.rs:220-249` (`active_series_row_len`, `snapshot_active_series_lengths`), `:251-` (`prune_shortened_series_overrides`); callers `cmd/table/cells.rs:265,269` (`mutate_doc_data_sheet_and_recalc`, used by `setCell`/`setCells`/`setXCells`/`clearCells`/`paste`), `dag/recalc.rs:258,281` (again per refreshed data sheet)
- **Evidence:** As soon as any graph in the project has a `point_override` (from `graph.formatSelectedPoints`), `prepare_fast_set_cell_typed` refuses the O(1) path (`cells.rs:160`) and every table edit snapshots, for every column of the edited sheet, the index of the last non-empty row by scanning backwards from `row_count` through `ds.archetype.data_cell(..)` (plus an X-row check per row), then recomputes the same after the edit. Columns shorter than the longest column are scanned over the full empty tail. `evaluate_data_sheet_node` repeats the before/after scan for each recalculated linked/calculated sheet. None of this is gated on the edited sheet actually being plotted by a graph with overrides.
- **Trigger / Impact:** One point recoloured on any graph, then editing a Column/Grouped table with 100 groups where one group has 10^5 rows and the others ~100: ≈ 2 × 99 × 10^5 ≈ 2·10^7 cell lookups per committed cell (tens of ms), on top of the general-path costs.
- **Suggested Fix:** Only snapshot when some graph with non-empty `point_overrides` sources this sheet (series `source_sheet_id` / `primary_source_sheet_id`); restrict the scan to the columns those overrides reference and to the edited coordinate range (an edit can only shorten a column whose last non-empty row it touched).

### CB-1172 — `table.sortRows` natural text comparator heap-allocates two `String`s per digit run on every comparison
- **Severity:** `P3`
- **Location:** `crates/engine/src/cmd/table/structure.rs:1109-1150` (`take_ascii_digits`, `natural_case_insensitive_cmp_str`), used by `compute_sort_permutation` (`:1179-1211`) via `compare_sort_keys`
- **Evidence:** `slice_perm.sort_by(..)` calls `compare_sort_keys` O(n log n) times; for `SortKey::Text` pairs, `natural_case_insensitive_cmp_str` builds a fresh `String` for each digit run on both sides (`take_ascii_digits`) before comparing, and walks `chars()` with per-char `to_ascii_lowercase`. Keys are not pre-normalised, so the same tokenisation is redone ~2·log2(n) times per row.
- **Trigger / Impact:** Sorting a 10^5–10^6-row table by row titles or a label column such as `"Mouse 12"`, `"Well A10"`: ~2–4·10^7 small allocations per sort (≈0.1–1 s), on the UI thread.
- **Suggested Fix:** Compare digit runs as `&str` slices (track byte offsets instead of collecting into `String`), or precompute a normalised key per row once (`Vec<(chunks…)>` / lowercase + zero-stripped digit runs) and sort by that with `sort_by_cached_key`-style preprocessing.

### CB-1173 — Command handlers deep-clone whole data sheets or every result/graph sheet just to sidestep borrow conflicts
- **Severity:** `P3`
- **Location:** `crates/engine/src/cmd/graph/helpers.rs:159-200` (`resolve_graph_create_source_sheet` returns an owned `DataSheet` clone) used by `cmd/graph/runners/mod.rs:73` (`graph.create`) and `cmd/analysis/mod.rs:377` (`transform.run` with `create_graph`); `crates/engine/src/cmd/table/cells.rs:802` (`run_paste_common`, `appended_ds = ... ds.clone()` for `AppendColumns`); `crates/engine/src/cmd/sheet/clone_family.rs:508` (`doc.result_sheets.clone()`) and `:639` (`doc.graph_sheets.clone()`) for `sheet.duplicateFamily`/`sheet.clonePipeline`
- **Evidence:** `graph.create` only needs the source sheet's kind, column titles and shape to build a default `GraphSpec`, but receives a full deep copy of the backing `DataSheet` (or a result's `analyzable_data`). An `AppendColumns` paste clones the entire edited sheet only to call `GraphSpec::default_for_data_sheet(&updated_ds)` while iterating `doc.graph_sheets`. Family duplication clones *all* result sheets in the project (tabs, fitted curves, bootstrap distributions, `analyzable_data`) and all graph sheets, then iterates the copies to find the few downstream of the duplicated table. All of these run inside `Session::execute`, which has already taken a full-document undo snapshot.
- **Trigger / Impact:** 10^6-cell source table: every "New graph" / "one graph per data set" / transform-with-graph and every append-columns paste copies ~40 MB extra; duplicating one small family in a project with dozens of large fits/transforms copies every result sheet (often the largest objects in the document).
- **Suggested Fix:** Return `&DataSheet` (or a small struct of the needed metadata) from `resolve_graph_create_source_sheet`; compute the default series for the appended columns before taking `&mut` on `doc.graph_sheets` (or collect the needed `SeriesSpec`s first); in `clone_family`, collect only the IDs/indices of downstream result/graph sheets and clone those individually.

### CB-1174 — Sheet find rescans and re-formats every cell of the sheet synchronously on every query keystroke and every document mutation
- **Severity:** `P1`
- **Location:** `crates/ui-egui/src/egui_shell/sheet_find_bar.rs:420-504` (`find_matches_in_data_sheet_bounded`), `:521-548` (`find_matches_in_data_sheet_cached_bounded`), `:563-635` (`find_matches_in_result_sheet_bounded`); caller `crates/ui-egui/src/egui_shell/center_stage/mod.rs:507-579` (`sync_sheet_find_before_stage`, called every frame at `:405`)
- **Evidence:** `sync_sheet_find_before_stage` runs every frame while the find bar is open and calls the single-entry thread-local cache keyed by `(mutation_seq, sheet_id, query, match_case, match_entire_cell, decimal_sep)`. Any change to `query` (every keystroke in the find `TextEdit`, no debounce) or any `mutation_seq` bump (every cell edit while the bar is open) misses the cache and runs the full scan on the UI thread. The scan iterates `0..row_count × cols × subcols`; for every non-text cell it formats the number into a locale string (`format_cell_into_with_decimals`) and, for case-insensitive search (the default), lowercases it char-by-char into `lower_buf`. `MAX_FIND_MATCHES` (10,000) only bounds the *output*: a query with few/no matches (the common case while typing, e.g. "1.23x") still visits every cell. The result-sheet variant additionally allocates a fresh `String` per cell (`format_result_cell_display_text`) and inserts every match into a per-tab `seen` `HashSet` that cannot contain duplicates (row/col indices are unique by construction).
- **Trigger / Impact:** 1,000,000-row × 3-column XY sheet (3–4M cells): ~3–4M f64→string formats + lowercase passes ≈ 0.5–1.5 s of UI-thread stall per typed character; typing "12.5" stalls 4 times. Editing a cell with the find bar open re-stalls once per edit.
- **Suggested Fix:** Debounce query changes (~150 ms) and run the scan off the UI thread or incrementally with a per-frame cell budget (cooperative, resumable cursor), keeping the last result visible meanwhile; short-circuit the numeric-format path when the needle cannot match a number (e.g. contains letters other than `e`/`E`/`NaN`/`Inf`); reuse one `String` buffer for result cells and drop the redundant `seen` set.

### CB-1175 — Find highlight overlay (up to 10,000 matches) is rebuilt into fresh HashSets/BTreeSets and then cloned every frame while the find bar is open
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/center_stage/mod.rs:541-542,570-571` (`sync_sheet_find_before_stage`), `crates/ui-egui/src/egui_shell/sheet_find_bar.rs:204-250` (`DataSheetFindOverlay::from_matches`, `to_grid_highlight`), `:262-316` (`ResultSheetFindOverlay::from_matches`, `to_results_highlight`)
- **Evidence:** Even on a cache hit, every frame `sync_sheet_find_before_stage` calls `DataSheetFindOverlay::from_matches(&found.matches, ..)`, which inserts every cached match into three new `HashSet`s, then `to_grid_highlight()` deep-clones all three sets into `views.column_grid.active_find_matches` (the overlay itself is then dropped). For result sheets, `ResultSheetFindOverlay::from_matches` builds a `HashSet` of all matches and `to_results_highlight` re-filters it into three `BTreeSet`s. The cache key also allocates (`query.to_owned()`, `sheet_id.clone()`) every frame. Nothing depends on frame state except `active_match_index`.
- **Trigger / Impact:** Searching "1" in any sizeable numeric sheet saturates the 10,000-match cap; each repaint (hover, cursor blink in the find field, scrolling) then performs ~20,000 hash inserts + ~10,000-element clones (~40k for results, incl. BTree inserts) ≈ 0.5–2 ms/frame of pure churn, plus multi-hundred-KB allocations per frame.
- **Suggested Fix:** Cache the built `DataGridFindHighlight`/`ResultsFindHighlight` (e.g. `Arc`) alongside the `BoundedFindMatches` keyed by the same cache key plus `active_tab_idx`, and only patch `active_*` when `active_match_index` changes; store the highlight in grid state as `Arc<..>` instead of cloning the sets.

### CB-1176 — Power Studio runs the full `solve_power` (core solve + 41-point curve + 16-cell sensitivity matrix) twice per edit, once inside the egui frame
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/power_studio/mod.rs:34-39` (`edit_power_state`), `crates/ui-egui/src/egui_shell/intents/executors/modals.rs:462-466` (`UiIntent::UpdatePowerWizardState`), `crates/ui-egui/src/power_wizard.rs:623-647` (`recalculate`), `crates/stats/src/power/sheet.rs:345-403` (`solve_power`)
- **Evidence:** Every Power Studio control (sidebar alpha/power scrub chips, arrow-key steps, effect/means steppers, segmented choices — ~30 call sites in `power_studio/{sidebar,stages,inputs,results}.rs`) calls `edit_power_state`, which deep-clones the whole `PowerWizardState` (including the previous `result` with its curve, sensitivity table and notes), calls `next.recalculate()` *inside the render pass*, and pushes `UpdatePowerWizardState(next)`. The intent executor then assigns that already-solved state and calls `recalculate()` again, discarding the first result. `solve_power` is not cheap: the core solve, `compute_power_curve(.., 41)` (41 power evaluations), an optional centre-point evaluation, and `compute_sensitivity_table_best_effort` (each of the 16 alpha×power cells is a full sample-size/MDE root-find over noncentral t/F/chi-square or log-rank power functions), plus `compute_design_analysis`.
- **Trigger / Impact:** Holding an arrow key on the Alpha / Target Power chip (each key-repeat commits) or stepping ANOVA group means: each step does ~2× (≈60 power evaluations + 17 root-finds), several to tens of ms per solve for noncentral-F / Welch / log-rank families, i.e. visibly laggy stepping; the first copy runs inside the frame and blocks rendering.
- **Suggested Fix:** Do not call `recalculate()` in `edit_power_state` (push the mutated-but-unsolved state) and solve once in the executor — or keep the in-frame solve and skip the executor's `recalculate()` when `result`/`validation_error` already correspond to the request (compare `to_request()` with a cached request key). Move `result` out of the clone (e.g. `Arc<PowerAnalysisResult>`).

### CB-1177 — Import wizard puts the entire delimited source (up to 64 MiB) in a live multiline `TextEdit`, clones it into inspect metadata every frame, and clones the whole `ImportState` + text again on every edit
- **Severity:** `P1`
- **Location:** `crates/ui-egui/src/egui_shell/import_wizard/wizard_stages/source.rs:194-220` (source stage), `crates/ui-egui/src/egui_shell/import_wizard/mod.rs:411-419` (`sync_drafts_from_app`), `:316-324,401-403` (`render_import_or_convert_modal` `Cow` → `to_mut()` → `UpdateImportWizard(Box)`); limit `crates/format/src/csv/mod.rs:28` (`MAX_CSV_FILE_BYTES = 64 MiB`)
- **Evidence:** On open, `sync_drafts_from_app` copies `app.grid.import.raw_text` (the whole decoded CSV/TSV file or clipboard payload) into `state.wizard.raw_source_draft`. Every frame the Source stage then (1) renders `multiline_text_edit(&mut state.raw_source_draft)` over the full text — egui hashes the entire text for its galley cache each frame and re-lays out the whole text (all lines, not just the 5 visible rows) on any change — and (2) passes `Some(state.raw_source_draft.clone())` to `record_modal`, which deep-copies the full text into a `serde_json::Value::String` in `FrameInspectMeta` unconditionally (no `record_inspect_meta`/visibility gate). On each keystroke in that editor, `wiz.to_mut()` clones the borrowed `app.grid.import` (including `raw_text` and `raw_bytes_cache`), then `raw_text = raw_source_draft.clone()` copies the text again, and the boxed state replaces `app.grid.import` via `UpdateImportWizard`; any other wizard control that sets `dirty` (delimiter pill, header rows, etc.) also takes the `to_mut()` full-clone path.
- **Trigger / Impact:** Opening a 20 MB CSV in the Paste/Import wizard: ~20 MB memcpy + allocation per frame just for the inspect value, plus a ~20 MB hash per frame for the galley cache (≈10–30 ms/frame idle cost while on the Source step); each typed character re-lays out ~20 MB of text (hundreds of ms to seconds) and performs ~3 × 20 MB copies. At the 64 MiB cap the wizard becomes effectively unusable.
- **Suggested Fix:** Do not bind the full source to an editable `TextEdit` above a size threshold (e.g. show a read-only, line-virtualised `show_rows` view of the first N KB with a "source too large to edit inline" note); record only a length/hash or bounded prefix as the inspect `value`; store `raw_text`/`raw_bytes_cache` as `Arc<str>`/`Arc<[u8]>` so `Cow::to_mut()` and `UpdateImportWizard` are cheap.

### CB-1178 — Find & Replace "Find Previous" scans and string-allocates every cell of the sheet and collects all matches just to pick one
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/app_modals/unsaved_find.rs:306-394` (`push_find_previous_on_active_sheet`), called from the render pass at `:521` (button) and `:595` (`Shift+Enter`)
- **Evidence:** Each Find Previous runs synchronously inside the modal render: for every row × X-subcolumn and every row × column × subcolumn it builds an owned `String` per non-empty cell (`format!("{v}")` for numbers or `s.clone()` for text) and, in the default case-insensitive mode, a second one via `to_ascii_lowercase()`, then pushes every match into an unbounded `Vec<((usize,bool,usize,usize), MatchTarget)>`, and finally `rev().find`s the single match before the cursor. There is no early exit, no `MAX_FIND_MATCHES` bound, and no reuse of the cached find results in `sheet_find_bar.rs`.
- **Trigger / Impact:** On a 500,000-row × 4-column sheet, each Shift+Enter performs ~2M numeric formats and ~4M heap allocations (≈0.5–1 s UI stall); holding Shift+Enter to walk back through matches repeats the full scan per press. A query like "1" on a numeric sheet also materialises hundreds of thousands of match tuples.
- **Suggested Fix:** Scan backwards from the current position (wrapping once) and return at the first match; compare into reusable buffers (`write!` into a cleared `String`, in-place lowercase) instead of allocating per cell; or share the bounded, cached matcher from `sheet_find_bar.rs`.

### CB-1179 — Results view re-scans the source sheet's excluded cells and every result row every frame (uncached O(rows) work for imported / non-accounting results)
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/results_view/header_links.rs:52-87` (`resolve_result_excluded_counts`, per frame from `render_result_links_and_tab_bar` `:372`) → `crates/doc/src/result/scope.rs:160-211` (`resolve_result_excluded_cell_count`, `count_excluded_cells_scoped`); `crates/ui-egui/src/egui_shell/results_view/table_paint.rs:760` (`render_result_tab_table` `num_cols`)
- **Evidence:** Only the *whole-sheet* excluded count is memoised (`ExcludedCellCountCache` keyed by `mutation_seq`). The *scoped* count calls `resolve_result_excluded_cell_count` every frame; that short-circuits only when the result is computed, `UpToDate` **and** carries `observation_accounting`. Imported results (`.pzfx`/`.prism` interop — `is_computed_up_to_date()` is always false for imported provenance), stale/failed results, and analysis kinds that do not populate `ObservationAccounting` fall through to `analyzed_column_indices` + `count_excluded_cells_scoped`, which walks every row of every analysed column (and the X column for XY analyses) each frame. Separately, `render_result_tab_table` computes `num_cols = max(headers.len(), tab.rows.iter().map(Vec::len).max())`, an O(result rows) walk per frame, even though row virtualisation, visible-row lists and column layout are all cached by `mutation_seq`.
- **Trigger / Impact:** Viewing an imported result whose source is a 200,000-row × 6-column table: ~1.2M `Cell` visits (strided through `Vec<Vec<Cell>>`) on every repaint (~1–4 ms/frame); a residuals/interpolation tab with 10^5–10^6 rows adds another O(rows) pass per frame. Not a freeze, but constant per-frame CPU while hovering/scrolling.
- **Suggested Fix:** Memoise the scoped count in `ExcludedCellCountCache` keyed by `(mutation_seq, result_id)` alongside the whole-sheet count, and cache `num_cols` in the existing `CachedResultVisibleRows`/`CachedResultTableLayout` entry (both already keyed by `mutation_seq` and `row_count`).

### CB-1180 — Fit dialog still recompiles the committed custom-DSL model every frame (incomplete `CB-1046` remediation)
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/fit_modal/helpers.rs:187-197` (`resolve_parameter_names`), called every frame from `fit_modal/mod.rs:320` (`render_fit_modal`), plus `fit_modal/output.rs:339` (summary-graph section) and `helpers.rs:393` (`sync_summary_parameter_for_fit`); `fit_modal/compare.rs:133-134` (`resolve_model_from_spec(nl)` → `CompiledDslModel::compile`)
- **Evidence:** `CB-1046` introduced `cached_dsl_compile` (keyed by source text) for the *draft* equation, but `resolve_parameter_names` still calls `CompiledDslModel::compile("custom", dsl)` directly on `nl.custom_dsl` and is invoked unconditionally at the top of `render_fit_modal` (to feed `compute_fit_alerts`) and again on the Output tab when "create summary graph" is on; the Compare tab calls `resolve_model_from_spec`, which also compiles the DSL (boxing a fresh model) just to read the first parameter name. None of these go through the memo.
- **Trigger / Impact:** With a custom (multi-line, ODE or implicit) equation applied, the open fit dialog tokenises, parses and links the DSL 1–3× per repaint (hover, caret blink, scroll), i.e. continuous per-frame CPU proportional to equation size while the modal is open.
- **Suggested Fix:** Route `resolve_parameter_names` and the Compare-tab first-parameter lookup through `cached_dsl_compile(&state.dsl_compile_cache, dsl)` (it already returns `param_names`), passing the state where needed.

### CB-1181 — Import-wizard `.xlsx` preview re-imports every selected worksheet in full (no row cap) inside the frame on every preview-cache miss, including keystrokes in drafts that do not affect the parse
- **Severity:** `P1`
- **Location:** `crates/ui-egui/src/egui_shell/import_wizard/wizard_stages/preview.rs:140-204` (`build_wizard_preview_cache_key`, `prepare_wizard_import_preview_cached`), `:219-262` (`prepare_wizard_import_data`, XLSX branch); `crates/ui-egui/src/import_state/preview_eval.rs:22-67` (`build_xlsx_preview_options`, `preview_xlsx_grid_and_titles`); callers `wizard_stages/steps.rs:23,318,488` (every frame on stages 2–4)
- **Evidence:** For `ImportOriginKind::XlsxWorkbook`, a preview-cache miss calls `wiz.preview_xlsx_grid_and_titles()`, which runs `import_xlsx_bytes_with_options(&raw_bytes_cache, ..)` with `XlsxImportOptions` that set no row/cell limit and include *all selected sheets*, building a full `ProjectDocument`, then copies the whole first sheet into a `Vec<Vec<Cell>>` via `extract_xlsx_preview_grid_from_sheet` (and transposes it if requested). The `preview_cap = true` flag is ignored on this branch: the full grid is returned and cached. The cache key includes UI drafts that are applied only *after* the parse (`missing_tokens_draft`, `filter_predicate_draft`, `plate_values_per_row_draft`, `plate_rows_per_dataset_draft`, `extract_info_metadata`, `unstack_value_column`, `block_reshape`) plus `mutation_seq`, so typing one character into "Missing value tokens" or the row-filter predicate re-decompresses and re-parses the workbook synchronously on the UI thread. (Delimited sources are correctly bounded by `MAX_PREVIEW_PARSE_ROWS`/`MAX_PREVIEW_PARSE_BYTES`.)
- **Trigger / Impact:** A 30 MB workbook with three 150,000-row sheets selected: each cache miss decompresses and parses all three sheets (≈1–4 s) and holds a full-size cell grid in the egui temp cache; typing "NA, -" into the missing-tokens field freezes the dialog once per keystroke. Workbooks up to `MAX_ARCHIVE_FILE_BYTES` (128 MiB) are accepted.
- **Suggested Fix:** Split the cache into two levels: (1) the parsed XLSX preview grid keyed only by parse-relevant inputs (source fingerprint, selected sheets, header/skip rows, cell range, split/row-match, transpose, fill-merged), built with a preview row cap (e.g. `MAX_PREVIEW_PARSE_ROWS`) and only for the active preview sheet; (2) the cheap post-processing (missing tokens, predicates, unstack, plate reshape) keyed by the drafts. Move the full parse off the UI thread or behind a debounce.

### CB-1182 — Discontiguous grid selection rebuilds four `HashSet`s from up to 4,096 coords twice per frame
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/data_grid/shared/mod.rs:57-122` (`SelectionFastLookup::new_with_preview`); constructed per frame at `data_grid/multi_archetype/body.rs:135` (body) and `data_grid/multi_archetype/mod.rs:162` (headers/gutter)
- **Evidence:** When the sheet has a Cmd/Ctrl+click discontiguous selection with more than 8 coords, every construction iterates all `selected_coords` (capped at `MAX_MATERIALIZED_SELECTION_COORDS = 4,096`) and inserts into four fresh `HashSet`s (`set`, `rows`, `cols`, `col_subcols`). The grid builds this lookup twice per frame (once inside the body `show_viewport` closure, once for headers/gutter), even though the selection only changes on input; `selected_coords` is already sorted on the Cmd+click path (`toggle_cmd_selection` collects from a `BTreeSet`), so sorting once in `set_selected_coords_for_sheet` too would let a binary search answer `contains` without any per-frame allocation.
- **Trigger / Impact:** Cmd+click several full rows on a wide sheet (≥4,096 materialised coords): ~32k hash inserts plus four table allocations/frees per frame (~0.5–1 ms/frame) during every hover/scroll repaint of the grid.
- **Suggested Fix:** Build the lookup once per frame and pass it to both body and headers, or cache it on `GridViewState` keyed by a selection revision; for `contains` keep `selected_coords` sorted at mutation time and use `binary_search` and precompute sorted row/col vectors only when the selection changes.

### CB-1183 — Row-major `Vec<Vec<Cell>>` cell storage with no structural sharing makes every document snapshot O(rows × columns) heap allocations
- **Severity:** `P1`
- **Location:** `crates/doc/src/archetypes/common.rs:56` (`DataSetColumn::cells: Vec<Vec<Cell>>`), `crates/doc/src/archetypes/xy.rs:113` (`XyTable::x_cells`), `crates/doc/src/archetypes/nested.rs:24`, `crates/doc/src/project.rs:169-177` (`ProjectDocument` owns `Vec<DataSheet>` / `Vec<ResultSheet>` by value), `crates/doc/src/cell.rs:74` (`Cell` = 24-byte `CellValue` + `bool` = 32 bytes)
- **Evidence:** Each data-set column stores one heap-allocated `Vec<Cell>` per row (`cells[row][subcol]`), so a single-subcolumn numeric value costs a 24-byte inner `Vec` header + a separate 32-byte heap block + allocator overhead (~56-72 B) instead of 8 B for an `f64`. `ProjectDocument` holds all sheets by value with no `Arc`/copy-on-write layer, so `ProjectDocument::clone()` deep-copies every inner row `Vec`. That clone is on hot engine paths: `Session::execute_typed` takes `self.doc.clone()` for every recorded (non-fast-path) command (`crates/engine/src/lib.rs:1289`) and stores it whole as an `UndoPayload::Snapshot` (`crates/engine/src/undo.rs:104-130`); `recalculate` clones the whole document into `working` on cancellable/fallible passes (`crates/engine/src/dag/recalc.rs:130`, `crates/engine/src/dag.rs:170`). `allocated_cell_slots` (`archetypes/mod.rs:225`) also has to walk every row `Vec` just to count cells, and it is called by `total_allocated_cells()` on paste/insert/resize commands and by every `UndoEntry` creation (`undo.rs:238`).
- **Trigger / Impact:** A 10^6-row × 10-data-set Column table (within `MAX_ROWS`/`MAX_PROJECT_CELLS`) holds 10^7 inner `Vec`s (~600-700 MB resident vs ~80-160 MB for flat storage). Every structural command (rename column, insert rows, analysis add) clones it: ~10^7 malloc+memcpy (~0.5-1 s and +700 MB per undo entry), and the undo stack then retains several such snapshots. Counting cells for budgets is O(rows) per call instead of O(1).
- **Suggested Fix:** Store each data-set column as one flat `Vec<Cell>` (`row * subcols + subcol`) or per-subcolumn `Vec<Cell>` columns, and wrap per-sheet payloads (`DataSheet.archetype`, `ResultSheet`) in `Arc` with `Arc::make_mut` on mutation so document snapshots share untouched sheets. Cache `allocated_cell_slots` as `rows * subcols * cols` from dimensions. (This is the data-model side of the engine-area finding on per-command `ProjectDocument` deep clones: removing those clones at the call sites and making the clones cheap are complementary fixes. MCP `snapshot_for_async_task` (`crates/mcp/src/tools/mod.rs:507-509`) is another per-request full `Session` clone that benefits.)

### CB-1184 — macOS atomic overwrite spawns 2 + 2×xattrs + ACL-count subprocesses per write, including the periodic recovery-lease renewal on the UI tick
- **Severity:** `P2`
- **Location:** `crates/platform/src/fs/atomic.rs:207-209,243-327` (`write_atomic_guarded_with_hook`, `preserve_macos_metadata_best_effort`)
- **Evidence:** Whenever the target already exists (`had_existing`), every atomic write on macOS runs `/usr/bin/xattr -- <src>` (list), then for each attribute `/usr/bin/xattr -px` + `/usr/bin/xattr -wx` (2 spawns per attr), then `/bin/ls -led` plus one `/bin/chmod +a` per ACL entry. Each spawn goes through `ProcessCommand::run` (`process.rs:228`) with stdout/stderr reader threads and a 5 ms exit-poll loop (`EXIT_POLL_INTERVAL`, `process.rs:46,915`). This happens before the rename on hot, app-private files: the recovery lock lease is rewritten via `write_non_symlink_atomic` -> `write_atomic` (`crates/format/src/recovery/backend_dir.rs:222-226,626`) from `maybe_renew_journal_lease_periodically`, called from `handle_animation_tick` (`apps/curvebook/src/desktop_host/runtime_events.rs:1472-1476`) and after commands (`session.rs:713,785,819`) every <=30 s; journal snapshots (`backend_dir.rs:347,660`), journal compaction (`:771`), and unconstrained desktop project saves (`crates/engine/src/path_policy.rs:884`, `format/src/archive/io.rs:374`) all hit it too. (The `ConfinedDir` twin in `confined_fs.rs` used by `--workdir` and unpacked saves does not do this.)
- **Trigger / Impact:** On macOS, a lease renewal or snapshot over an existing file costs at least 2 process spawns (~5-15 ms each, plus fsyncs) on the thread driving the desktop host, i.e. a periodic 10-50 ms hitch every 30 s (lease TTL 5 min / 4, capped at `RECOVERY_LEASE_MAX_RENEW_INTERVAL_MS`) whenever animation ticks or commands drive renewal; a downloaded/Finder-tagged `.curvebook` with 3-4 xattrs costs ~8-10 spawns (~50-150 ms) per save.
- **Suggested Fix:** Add an opt-out on `AtomicWriteGuard` (e.g. `preserve_os_metadata: bool`, default off) and enable it only for user-visible document saves/exports; never for app-private lock/journal/snapshot files. For the user-file case, list xattrs/ACLs once with a single `ls -le@d` spawn (or a safe `xattr` crate) and skip all copying when the list is empty.

### CB-1185 — `LinkedDataRegion::owns_coord` is a linear `Vec::contains` over sparse `owned_cells`, called up to 5x per visible grid cell per frame
- **Severity:** `P1`
- **Location:** `crates/doc/src/links.rs:297-308` (`LinkedDataRegion::owns_coord`), `:313-322` (`overlaps_cell_box`); callers `crates/ui-egui/src/grid_view/navigation/input.rs:265-267` (`linked_region_for_cell_subcol`), `crates/ui-egui/src/egui_shell/data_grid/multi_archetype/body.rs:433,509`, `crates/ui-egui/src/egui_shell/data_grid/shared/formatting.rs:369-377` (`paint_linked_perimeter_edges`)
- **Evidence:** `place_grid` records `owned_cells = Some(written_coords)` (every written cell, unsorted Vec) whenever any pasted/linked source row is shorter than the widest row (`crates/transform/src/import.rs:1126-1127`), which is common for real CSV/clipboard data (a short last line or trailing blanks). For such regions `owns_coord` does `coords.contains(&coord)`, an O(|owned|) scan. The grid body calls `linked_region_for_cell_subcol` for **every** visible cell each frame whenever the sheet has any link (`body.rs:433`, `has_links`), and cells *outside* the region scan the whole list before missing. For every cell inside the region, `paint_linked_perimeter_edges` then calls `owns_coord` four more times (top/bottom/left/right neighbours). A `HashSet` helper (`owned_cells_set` / `owns_coord_with_set`) exists but only engine paths use it; the doc API's default method stays linear and the UI uses it.
- **Trigger / Impact:** Link or paste-link a ragged 20,000-row × 5-column CSV (100k owned coords). With ~1,000 visible cells, each frame does ~1,000 × (1 + 4) × 50-100k comparisons = 10^8 operations, about 100 ms+ per frame. A 10^6-cell ragged link gives seconds per frame, and the grid is effectively frozen while that sheet is visible (scrolling, hovering and typing all repaint).
- **Suggested Fix:** Keep `owned_cells` sorted (`CellCoord: Ord`) at construction/migration and implement `owns_coord` as `binary_search` (or store a compact per-row `(row -> col/subcol span)` footprint); have `overlaps_cell_box` use `partition_point` on the sorted rows. The UI then benefits without call-site changes. Optionally precompute a per-frame `HashSet` per region in the grid draw context.

### CB-1186 — Guarded atomic save hashes the existing target twice and the new bytes once with a scalar SHA-256 (3 full passes per save)
- **Severity:** `P2`
- **Location:** `crates/platform/src/fs/atomic.rs:197-203,219-225,237` (`write_atomic_guarded_with_hook`), `crates/platform/src/fs/mod.rs:116-157` (`FileFingerprint::capture`, `fingerprint_open_file`), `crates/platform/src/sha256.rs:78-115` (`compress_block`); confined twin `crates/platform/src/confined_fs.rs:343,1069`
- **Evidence:** When `guard.expected_fingerprint` is set (every native project save, via `path_policy.rs:527,884`), the function calls `FileFingerprint::capture(&resolved_target)` once before staging and again under the write lock before rename. Each call streams the **entire** existing file through SHA-256 in 64 KiB reads. It then computes `sha256_bytes(bytes)` over the new payload for the returned fingerprint. `matches_on_disk` compares only `len` + `sha256`, so there is no cheap metadata short-circuit. The hasher is a hand-written portable scalar FIPS 180-4 loop (`compress_block`) with per-word bounds-checked `get` calls and no SHA-NI/ARMv8 acceleration, which typically runs at about 200-400 MB/s. CB-966 lists "a 4th read for `FileFingerprint`" as one read, but this path actually does two full reads and hashes, plus a third hash over the new bytes.
- **Trigger / Impact:** Saving a 150 MB `.curvebook` (large tables plus embedded images) over its previous version spends ~3 × 150 MB / ~300 MB/s ≈ 1.5 s in SHA-256 alone, on top of the archive serialisation and the CB-966 re-reads. Ctrl+S on the desktop blocks for that long, and the hidden recovery checkpoint (CB-1080) repeats it.
- **Suggested Fix:** Drop the pre-staging full capture, or make it a metadata-only (`len`, `modified`, `identity`) fast-fail, and keep the single authoritative hash under the lock. Compute the new-bytes digest while writing the staged file (one pass, already in memory). Replace the scalar hasher with a permissively licensed accelerated implementation (e.g. `sha2` with CPU-feature dispatch), or at least remove the bounds-checked `get` calls from the compression rounds.

### CB-1187 — MCP `open_file` deep-clones the freshly opened project instead of moving it out of the scratch session
- **Severity:** `P3`
- **Location:** `crates/mcp/src/formats/open.rs:146-148` (`apply_native_project_open_headless`)
- **Evidence:** After `scratch.execute_with_caller("project.open", ...)`, the code builds the new session with `Session::from_document(scratch.document().clone())` and then immediately `drop(scratch)`. `Session::into_document(self)` exists (`crates/engine/src/lib.rs:621`), so the full `ProjectDocument`, including every per-row cell `Vec`, result tabs, image assets and checkpoints, is deep-copied once for nothing. While it runs, two full copies (plus the scratch session's undo snapshot) are live at the same time.
- **Trigger / Impact:** `open_file` on a 200 MB / 10^7-cell project adds a ~10^7-allocation deep clone (~0.5-1 s) and doubles peak RSS during open. Every agent workflow that opens a project starts with this call.
- **Suggested Fix:** Capture `file_path`/`file_fingerprint` first, then `let doc = scratch.into_document();` and `Session::from_document(doc)`.

### CB-1188 — Live-attached MCP sends a full desktop `doc.inspect` after every mutating tool call (including each `ui_type_text` / `ui_press_key` / pointer gesture) just to hash sheet ids and titles
- **Severity:** `P3`
- **Location:** `crates/mcp/src/protocol/mod.rs:787-801,889-911` (`tool_may_change_sheet_inventory`, `handle_tools_call`), `crates/mcp/src/tools/mod.rs:822-` (`update_live_inventory_hash`); desktop handler `crates/ui-egui/src/control_io/dispatch.rs:777-880` (`handle_doc_inspect`) -> `crates/engine/src/services/inspect.rs:365-470,508-527`
- **Evidence:** In live-attach mode, after every successful tool call that *may* change the inventory (all `ui_*` input tools return `true`, as do all mutating `command_run`/`command_batch` calls), the server sends a synchronous `doc.inspect {}` over the control socket. The desktop then builds the whole project summary on its UI thread: `allocated_cell_slots()` per data sheet (O(rows), because of the per-row `Vec` layout), `upstream_dependencies()` per data/result/graph/layout sheet (each O(S) with nested `paired_info_sheet_id` walks, O(S^2) overall), and cloned info-sheet constants. It serialises this to JSON, sends it back, and the MCP server parses it into a `Value` only to FNV-hash `(id, title)` pairs.
- **Trigger / Impact:** An agent typing a 20-keystroke value via `ui_type_text`/`ui_press_key` calls, or a scripted run of hundreds of `command_run` edits, doubles the control round trips. On a 300-sheet project with 10^6-row tables, each extra inspect costs ~10-50 ms of desktop UI-thread time and wire serialisation per call.
- **Suggested Fix:** Add a cheap control op (or `doc.inspect {"inventory_only": true}`) that returns only `(section, id, title)` or the precomputed inventory hash, or piggy-back an inventory hash or revision counter on every control reply. Skip the probe entirely for `ui_*` tools whose result reports no document mutation.

### CB-1189 — Every `curvebook_platform::sync` lock/unlock, contended or not, serialises on one process-global `Mutex<LockGraph>`, so concurrent `RwLock` readers cannot proceed in parallel
- **Severity:** `P3`
- **Location:** `crates/platform/src/sync/graph.rs:308-313` (`with_graph`), `:321-342` (`try_acquire`), `:400-423` (`try_fast_acquire`), `:316-319` (`release_hold`); `crates/platform/src/sync/mod.rs:324-329` (`SyncCore::release_hold`)
- **Evidence:** The uncontended fast path of `Mutex::lock`, `RwLock::read`/`write` and every `try_*` takes the single static `std::sync::Mutex<LockGraph>`. Inside it, it runs `check_self_reentry` (HashMap lookup plus a holder scan), performs the raw `try_lock`, and `add_hold` (HashMap entry, Vec scan/push, `Arc` clone of the thread label). Every guard drop takes the same global mutex again for `remove_hold`. `std::thread::current()` is called on both sides. So two global-mutex round trips plus hashing are added to every lock operation, and all shared readers of every `RwLock` in the process are funnelled through one exclusive critical section. That defeats `RwLock` read concurrency and makes unrelated locks contend with each other.
- **Trigger / Impact:** Cost is small today because the locks guard coarse objects, but any per-glyph/per-item use multiplies it. `text_bridge`'s `DynamicGlyphCache::get` and `font_book`'s `GlyphFaceCache::get` take a platform `Mutex` per non-ASCII glyph lookup during layout (`crates/ui-egui/src/text_bridge.rs:176-182`, `crates/ui-egui/src/font_book.rs:23-29`), and the async raster worker and UI thread share `RwLock`s. Expect roughly 100-200 ns of extra serialised work per lock op and cross-thread cache-line ping-pong on the global mutex whenever background workers and the UI thread lock concurrently.
- **Suggested Fix:** Keep deadlock bookkeeping off the fast path: try the raw lock first and only register holders/wait edges in the global graph when the lock is contended (or keep per-thread held-lock stacks in a `thread_local!` and publish to the global graph only when a thread starts waiting). Alternatively shard the graph per lock and take the global graph only for cycle detection.

### CB-1190 — `DataSheet::exclusion_note` / `plate_well_origin` do linear scans over vectors documented as sorted, and the grid calls them per visible excluded cell each frame
- **Severity:** `P3`
- **Location:** `crates/doc/src/links.rs:756-760` (`exclusion_note`), `:768-771` (`plate_well_origin`); per-frame caller `crates/ui-egui/src/egui_shell/data_grid/shared/formatting.rs:448` (`paint_exclusion_corner_marker`)
- **Evidence:** `exclusion_notes` and `plate_well_origins` are documented and maintained as sorted by `coord` (`links.rs:396-401`, sorted in `set_excluded_with_reason`, `prune_stale_plate_well_origins`, `place_grid`, `plate.rs:684`). Both lookups still use `iter().find(...)`. `paint_exclusion_corner_marker` runs for every visible excluded cell on every repaint and calls `exclusion_note` to choose the marker colour.
- **Trigger / Impact:** A plate-reader sheet with ~1,000 reason-tagged exclusions (ROUT outliers across a 1536-well plate) and a viewport of ~1,000 visible cells, many of them excluded, costs ~10^6 coordinate comparisons per frame, about 1 ms of avoidable UI-thread work, more on dense exclusion views.
- **Suggested Fix:** Use `binary_search_by_key(&coord, |n| n.coord)` in both accessors, since the sortedness invariant is already maintained, and debug-assert sortedness in `validate`.

### CB-1191 — Every save, autosave checkpoint, undo and redo fully re-parses and re-validates all named checkpoint snapshots
- **Severity:** `P1`
- **Location:** `crates/format/src/archive/io.rs:1020-1022` (`build_archive_entries` -> `validate_project_document`), `crates/format/src/archive/validation.rs:21-23,145-147,171-202` (`validate_project_document`, `validate_checkpoints_strict`)
- **Evidence:** `build_archive_entries` (used by `save_project_bytes`/`save_template_bytes`) calls `validate_project_document(doc)`, which is `validate_project_document_inner(doc, true, true)`. With `validate_checkpoint_entries == true`, `validate_checkpoints_strict` runs `decode_and_validate_document_inner(cp.snapshot_json.as_bytes(), …, ValidationMode::Strict)` for every `NamedCheckpoint`. Each `snapshot_json` is a full canonical `ProjectDocument` JSON (`crates/doc/src/project.rs:61`), so every save fully parses, migrates and validates up to 64 whole-document snapshots (total capped only at `MAX_ARCHIVE_FILE_BYTES` = 128 MiB). These snapshots are immutable after `project.createCheckpoint` validates them, and the crate already exports `validate_project_document_skip_checkpoints*` for this case, but the save path does not use it. `save_project_bytes` is called on every explicit save, on every recovery-journal checkpoint (`crates/engine/src/lib.rs:449` `checkpoint_journal`, `apps/curvebook/src/desktop_host/session.rs:69-77`), and synchronously for every `edit.undo`/`edit.redo`/`project.createCheckpoint`/`table.excludeCellsWithReason`. These four commands carry `REQUIRES_WAL_CHECKPOINT` (`crates/engine/src/cmd/command.rs:490,545,559,890`), so `record_outcome_to_journal` routes them to `checkpoint_journal`.
- **Trigger / Impact:** The trigger is a project with 10 checkpoints of a 10 MB document, i.e. 100 MB of `snapshot_json`. Each Cmd+Z, Cmd+S or journal checkpoint then re-deserializes and validates about 100 MB of JSON before writing anything. That is roughly 1–3 s of blocking work per undo/redo on the UI thread, on top of the archive serialization itself. Cost is O(total checkpoint bytes) per save/undo, even though the checkpoints never change.
- **Suggested Fix:** In `build_archive_entries`, validate with `validate_project_document_with_flags(doc, false, …)`. Checkpoints should be validated once, when they are created or loaded, not on every save. Optionally keep a cheap structural check (count, total bytes, unique ids) that does not parse `snapshot_json`.

### CB-1192 — Default CSV/TSV import deep-clones the entire parsed field grid twice before building the sheet
- **Severity:** `P2`
- **Location:** `crates/format/src/csv/import.rs:203,240-249,320-322` (`import_csv_sheets_with_filter`)
- **Evidence:** `parse_delimited_records_with_quotes_and_limits` returns `records: Vec<Vec<ParsedCsvField>>`, with one heap `String` per field. With no `col_window` (the default), `windowed_records = after_start.to_vec()` deep-clones every row and every field `String`. With no `row_match`, `decimated = raw_data_rows.iter().step_by(step).cloned().collect()` deep-clones them all again, even when `step == 1`. `records`, `windowed_records` and `decimated` all stay alive until `build_datasheet_from_parsed_csv` returns, and that function only needs `&[Vec<ParsedCsvField>]`. The `split_by_column` and `row_match` branches also call `raw_data_rows.to_vec()`. Each of these clones runs on top of the clone already made by `windowed_records`.
- **Trigger / Impact:** The trigger is importing a 64 MiB CSV near `MAX_IMPORT_CELLS` (10M fields). That is about 20M extra `String` allocations and memcpys. Peak memory triples to about 3 × (10M × (24 B header + ~16 B heap)), roughly 1.2 GB instead of about 400 MB. This adds seconds of allocator time to every plain import, every live-linked re-import (`table.pasteLink` refresh) and every refresh of the import preview.
- **Suggested Fix:** Keep borrowed slices. Use `&records[r_start..=end]` directly when there is no column window, and only materialize a windowed copy when `col_window` is set. Pass `step` through to `build_datasheet_from_parsed_csv` (or use an index-mapping `TabularGridSource`) instead of cloning for decimation. For `split`/`row_match`, move rows out of an owned `records` (`into_iter`) instead of `to_vec()`.

### CB-1193 — Saves and recovery checkpoints write pretty-printed `document.json` into the deflated ZIP; above about 500k cells the 64 MiB pretty pass is thrown away and redone compact
- **Severity:** `P2`
- **Location:** `crates/format/src/archive/io.rs:568-593` (`serialize_archive_document_json`), `crates/format/src/archive/io.rs:1036-1056` (`build_archive_entries`), `crates/format/src/zip/writer.rs:79-123,166-174` (`BorrowedZipWriter::finish`, `prepare_entry_payload`)
- **Evidence:** `build_archive_entries` sets `pretty_budget` to `MAX_ZIP_ENTRY_BYTES` (64 MiB) and always tries `serde_json::to_writer_pretty` first. Its comment justifies this as "clean Git diffs", but the bytes then go into a deflated ZIP (`save_archive_bytes`), and the recovery journal snapshot is never diffed. Pretty `Cell` output at sheet nesting depth (`{"value": {"Number": x}, "excluded": false}` plus about 16–20 spaces of indent per line) costs roughly 110–140 B per cell, against about 35 B compact. The only early-out is `min_pretty_bytes = cells × 40 <= pretty_budget`, which lets about 500k–1.6M-cell projects attempt the pretty pass. Those projects overflow 64 MiB, so `BoundedVecWriter` (growing from `Vec::new()` by repeated doubling) is thrown away and the whole document is serialized again compact. Every entry (pretty `document.json` plus the full `sheets/*.csv` mirror of every data sheet) is then deflated serially at `Compression::default()` (level 6, `rust_backend` miniz_oxide) in `prepare_entry_payload`, and the output `Vec` grows without a capacity hint. This path runs for explicit saves and for every recovery-journal checkpoint, including every undo/redo (see the checkpoint finding above).
- **Trigger / Impact:** The trigger is a project with 800k cells across sheets. Each save or undo serializes about 64 MiB of pretty JSON (discarded) plus about 28 MiB compact, about 92 MiB of serialization instead of 28. Below the cut-over (for example 400k cells), `document.json` is about 50 MiB pretty instead of about 14 MiB, and level-6 deflate at about 40–80 MB/s spends roughly 0.6–1.2 s compressing whitespace on every save, autosave checkpoint and undo.
- **Suggested Fix:** Emit compact JSON for the zipped `.curvebook`/`.cbtemplate` and for journal snapshots, and keep pretty JSON only for the unpacked `.curvebook.d/` workspace, where diffs matter. Then the pretty-then-compact retry disappears. Optionally use `Compression::fast()` for recovery-journal snapshots and pre-size the output buffer.

### CB-1194 — `.xlsx` sheet listing and every import/preview call eagerly inflate every part of the workbook, including unselected worksheets and media
- **Severity:** `P2`
- **Location:** `crates/format/src/xlsx/mod.rs:272-283` (`list_xlsx_sheets`), `crates/format/src/xlsx/mod.rs:317` (`import_xlsx_bytes_with_options`), `crates/format/src/zip/index.rs:40-55` (`ZipArchive::from_bytes_with_options`)
- **Evidence:** Both entry points build `ZipArchive::from_bytes_with_limits(bytes, ZipLimits::default())`. That constructor CRC-verifies and decompresses every non-directory entry into a `BTreeMap<String, Vec<u8>>`: all `xl/worksheets/*.xml`, `xl/media/*`, pivot caches, `xl/printerSettings`, drawings and so on, up to the 128 MiB `MAX_ZIP_UNCOMPRESSED_BYTES` budget. `list_xlsx_sheets` is documented as working "without materializing cell grids" but needs only `workbook.xml` and its rels. `import_xlsx_bytes_with_options` then reads only the selected sheets plus `sharedStrings`/`styles`. A lazy `ZipIndex` with on-demand `read_entry` already exists in `crates/format/src/zip/index.rs:298+`. Callers multiply the cost: `ImportState::load_xlsx_bytes` (`crates/ui-egui/src/import_state/source_load.rs:152-158`) calls `list_xlsx_sheets` and then a full `import_xlsx_bytes_with_options`. The import-preview evaluators (`preview_eval.rs:60,249,541`, `preview_infer.rs:254`) re-run `import_xlsx_bytes_with_options` on the cached raw bytes for each preview refresh, and with it the full inflate of every part.
- **Trigger / Impact:** The trigger is a 40 MB workbook with 12 worksheets (about 120 MB of XML) and embedded images, from which the user previews one sheet with a `cell_range`. Opening the dialog inflates about 120 MB twice, and every option change in the preview inflates about 120 MB again plus re-parses shared strings. That is about 0.5–1 s of wasted inflate and memory traffic per preview refresh, and about 240 MB of transient allocations. The cost is O(total workbook size) instead of O(selected sheet).
- **Suggested Fix:** Switch `list_xlsx_sheets` and `import_xlsx_bytes_with_options` to `ZipIndex::from_bytes_strict_budget` with lazy `read_entry` for `workbook.xml`, rels, `sharedStrings.xml`, `styles.xml` and only the selected worksheet paths. Keep the case-insensitive fallback lookup by scanning the central-directory names rather than the decoded map.

### CB-1195 — Schema-version peeks inflate and parse all of `document.json` to read one integer (on every guarded save, and twice per open)
- **Severity:** `P2`
- **Location:** `crates/format/src/archive/io.rs:406-445` (`ensure_existing_archive_not_newer_bytes`), `crates/format/src/archive/streaming.rs:1708-1722` (`parse_and_migrate_document_with_mode`), `crates/format/src/archive/streaming.rs:35-39` (`DocumentSchemaPeek`)
- **Evidence:** (1) Save guard: `ensure_existing_archive_not_newer_bytes` visits both `manifest.json` and `document.json` via `ZipArchive::visit_named_entries_streaming`. The writer emits entries sorted, so `document.json` comes first. For each entry it runs `serde_json::from_reader::<_, DocumentSchemaPeek>(BufReader::new(reader))`. `DocumentSchemaPeek` has a single field, so serde inflates and skip-parses the entire previous `document.json` (up to `MAX_ARCHIVE_ENTRY_BYTES`) through a `BufReader`/`Read` deserializer, the slow path, about 3–5× slower than `from_slice`. The manifest, which this archive writer always stamps with `schema_version`, is enough. The function runs on every overwrite save (`save_archive_file`, `virtual_workspace.rs:134`, `engine/src/path_policy.rs:402,516,536,945`), and CB-966 multiplies it 2–3× per save. (2) Open: `parse_and_migrate_document_with_mode` first runs `serde_json::from_slice::<DocumentSchemaPeek>(doc_bytes)` over the whole document, ignoring everything except `schema_version`. Then it parses the same bytes again with `parse_current_document`. `open_from_source` then re-validates every data/result sheet in `validate_project_document_with_mode` (Normalize loop, then `validate_project_document_inner` again, including a second `first_non_finite_float` scan). The streamed parse has already validated them (`streaming.rs:825-828`), so every cell is validated about three times. The same peek, parse and validate chain also runs per checkpoint `snapshot_json` during open.
- **Trigger / Impact:** The trigger is overwriting a 60 MB-`document.json` project. Each guard call inflates 60 MB and reader-parses it (about 0.3–0.6 s), so 2–3 calls per Cmd+S add about 1 s before the new archive is even written. On open, the redundant full skip-parse adds about 20–30% to JSON decode time, and the triple validation adds O(3 × cells) more passes.
- **Suggested Fix:** In `ensure_existing_archive_not_newer_bytes`, peek `manifest.json` first and only fall back to `document.json` when the manifest is missing or unparsable. Read `schema_version` with a bounded prefix scan, or from the manifest already parsed in `open_from_source` (the writer serializes it as the first key), instead of a full `DocumentSchemaPeek` pass. Drop the `Normalize` re-validation of sheets that `CurrentDocumentSeed` already validated.

### CB-1196 — Immutable image assets are SHA-256-rehashed, header-decoded and (for TIFF) re-deflated at level 6 on every save and recovery checkpoint
- **Severity:** `P2`
- **Location:** `crates/format/src/archive/validation.rs:126-134` (`validate_project_document_inner`, `validate_image_assets == true`), `crates/format/src/image_asset.rs:140-170` (`validate_image_asset_parts`), `crates/format/src/archive/io.rs:858-871` (`collect_non_doc_entries`, `crc32fast::hash(&asset.bytes)`), `crates/format/src/zip/writer.rs:155-174` (`is_precompressed_asset_name`, `prepare_entry_payload`)
- **Evidence:** `build_archive_entries` calls `validate_project_document(doc)` with `validate_image_assets = true`. For every `ProjectImageAsset`, that recomputes `content_addressed_asset_id(bytes)`, a SHA-256 of the whole payload, and builds an image decoder to re-read the header. `collect_non_doc_entries` then recomputes `crc32fast::hash` of every asset. `prepare_entry_payload` skips deflate only for `png|jpg|jpeg|webp|gif`. `.tif` assets, which are often uncompressed scientific/microscopy images, go through `DeflateEncoder::new(Vec::new(), Compression::default())` on every save, and the result is kept only if it is smaller. Assets are content-addressed and immutable once inserted (their id is their SHA-256), and the engine already skips asset re-validation per command (`validate_project_document_skip_checkpoints_and_image_assets`). This all runs on the `save_project_bytes` path, i.e. explicit saves plus every recovery-journal checkpoint, including each undo/redo.
- **Trigger / Impact:** The trigger is a layout project with 4 × 32 MiB TIFF assets (the per-asset `MAX_IMAGE_ASSET_BYTES`, up to 128 MiB per project). Each save or undo hashes 128 MiB with SHA-256 (about 0.2–0.4 s) and deflates 128 MiB at level 6 (about 1.5–3 s with the `rust_backend` miniz_oxide). The work is identical every time, and none of it was triggered by the edit.
- **Suggested Fix:** Validate image assets when they are inserted or loaded, and save with `validate_image_assets = false`, as the engine already does. Cache each asset's CRC-32 (and optionally its compressed payload) on the asset or in a side map keyed by `asset_id`. Store TIFF with `STORE`, or with `Compression::fast()`, rather than default deflate.

### CB-1197 — Recovery-journal I/O runs synchronously on the UI thread: about 1 full-device flush per edit and about 6 per checkpoint
- **Severity:** `P2`
- **Location:** `crates/format/src/recovery/backend_dir.rs:716-762` (`DirectoryJournalBackend::append_journal_line`), `crates/format/src/recovery/backend_dir.rs:332-370,664-670` (`write_snapshot_with_seq_impl`, `write_snapshot_with_seq_outcome`), `crates/format/src/recovery/mod.rs:719-772` (`publish_snapshot_and_optional_marker`, `checkpoint`), `crates/format/src/recovery/backend_dir.rs:770-779` (`clear_journal`)
- **Evidence:** For each command, `CrashRecoveryJournal::record_command` calls `append_journal_line`. That does an `lstat`, opens the journal afresh, `fstat`s it, seeks to `len-1`, reads one byte to check for a trailing newline, seeks to the end, writes, and calls `file.sync_data()`. On macOS, Rust's `sync_data`/`sync_all` issue `fcntl(F_FULLFSYNC)`, a full drive-cache flush that typically takes about 5–20 ms. Each `checkpoint` performs: `write_non_symlink_atomic(pending meta)` (a `curvebook_platform::fs::write_atomic`: temp file + fsync + rename + dir sync), `write_non_symlink_atomic(snapshot)` (the same again, for the whole archive), `rename` + `sync_dir`, a re-read and CRC of the meta files (`read_snapshot_covered_seq_for` recomputes `crc32fast::hash` over the whole snapshot just written), and `clear_journal` (`remove_file` + `sync_dir`). That is about 6 durable flushes plus two full platform atomic-write pipelines. Both paths are reached synchronously from the egui frame: `gui_window/intent_dispatch.rs:80` -> `execute_and_journal_engine` -> `Session::execute_with_caller_and_record` -> `record_outcome_to_journal`. Every UI-level mutation also goes through `record_ui_mutation_checkpoint` -> `checkpoint_recovery_journal` (`apps/curvebook/src/desktop_host/session.rs:776-795`).
- **Trigger / Impact:** The trigger is typing values down a column, one `table.setCell` per Enter. Each commit blocks the frame on an `F_FULLFSYNC` (about 5–20 ms of hitch), which is visible as stutter during fast data entry. Each undo/redo, `excludeCellsWithReason` or UI mutation adds about 6 flushes (about 30–120 ms) on top of the full-archive serialization above. The last record's re-open, `fstat`, seek and 1-byte read add several syscalls per edit.
- **Suggested Fix:** Keep the journal file descriptor open in append mode and track the tail state in memory instead of re-reading the last byte. Group-commit WAL syncs (flush on a short timer or on idle, or with `sync_data` without `F_FULLFSYNC` via `fsync` on macOS, matching the documented crash-consistency level). Move snapshot checkpoints to a background worker that receives the serialized bytes. Reuse the CRC computed when the meta was built instead of re-hashing the snapshot in `read_snapshot_covered_seq_for`.

### CB-1198 — `validate_archive_save_limits` at the end of every `.xlsx`/`.pzfx`/`.prism` import (including each `.xlsx` preview refresh) re-serializes the whole document and, above about 400k cells, exports every CSV and test-deflates the archive
- **Severity:** `P2`
- **Location:** `crates/format/src/archive/io.rs:913-948` (`validate_archive_save_limits`), `crates/format/src/archive/io.rs:673-749` (`datasheet_csv_header_and_grid_upper_bound`, `MAX_PER_CELL_NON_TEXT_CSV_BYTES = 330`), `crates/format/src/archive/io.rs:950-985` (`validate_large_archive_save_limits`); callers `crates/format/src/xlsx/mod.rs:416`, `crates/format/src/pzfx/import.rs:158`, `crates/format/src/prism/import.rs:90`
- **Evidence:** Every successful import first runs a full `serde_json::to_writer` of `ArchiveDocumentRef` into a `BoundedByteCounter`, which is a complete JSON serialization of every cell. It then tries a "sound fast path" whose CSV term charges 330 bytes per cell (the worst-case `f64` `Display` length) on top of `3 × doc_compact_bytes`. So any import over about 128 MiB / 330 B ≈ 400k cells misses the fast path and falls into `validate_large_archive_save_limits`. That runs `collect_non_doc_entries` (a full `export_datasheet_to_csv` of every sheet, allocating every CSV string) and, when the uncompressed total exceeds 128 MiB, `measure_compressed_archive_bytes` at `Compression::fast()`: a second full JSON serialization piped through deflate, plus deflate of every CSV. If that lands within 1 MiB of the cap, the same measurement runs again at level 6. `import_xlsx_bytes_with_options` ends with this check unconditionally, and the UI import preview calls it repeatedly (`ui-egui/src/import_state/preview_eval.rs:60,249,541`, `source_load.rs:157`, `preview_infer.rs:254`). The preview discards the document and never saves it.
- **Trigger / Impact:** The trigger is previewing or importing a 2M-cell worksheet. The check alone costs about 1 JSON serialization (about 70 MB) plus a CSV export (about 20–40 MB of `String`), and above 128 MiB uncompressed a second serialization with deflate of about 150 MB. That is about 1–3 s of extra CPU per import and per preview option change, on top of the import itself. The 330 B/cell bound overestimates real CSV size by about 30× for typical numeric data, which forces the slow path far below the real limit.
- **Suggested Fix:** Skip the check for preview-only imports (add an option flag). Replace the 330 B/cell worst case with an exact CSV byte count computed by a counting `fmt::Write` sink, which needs no `String` allocation and is cheap compared with the export. Reuse the `doc_compact_bytes` measurement instead of re-serializing for the compressed estimate.

### CB-1199 — Recovery snapshots (and every save) regenerate, CRC and deflate a full `sheets/*.csv` mirror that loading never reads
- **Severity:** `P3`
- **Location:** `crates/format/src/archive/io.rs:874-887` (`collect_non_doc_entries`: `export_datasheet_to_csv` + `crc32fast::hash` per data sheet), `crates/format/src/archive/io.rs:286-301` (`open_from_source`: CSV entries read and CRC-checked, then dropped), `crates/engine/src/lib.rs:448-451` / `apps/curvebook/src/desktop_host/session.rs:69-77` (journal snapshots built with `save_project_bytes`)
- **Evidence:** Every `build_archive_entries` call formats every data cell a second time as CSV (`Display` for each `f64`, quoting and neutralization), hashes it, and later deflates it at level 6 in `BorrowedZipWriter::finish`. On open, `open_from_source` takes all cell data from `document.json`. For each manifest sheet with a `crc32`, which this writer always sets, it still `read_entry`s the CSV, inflating it into a fresh `Vec` (`zip/parse.rs:462-466` starts at a 1 MiB capacity and grows by doubling), CRC-checks it, and drops it. The mirror is useful for external tools reading a user's `.curvebook`. But the same pipeline produces the crash-recovery `snapshot.curvebook` on every journal checkpoint (undo/redo, UI mutations, saves), and only CurveBook ever reads that file back.
- **Trigger / Impact:** The trigger is a project with 1M numeric cells, for a CSV mirror of about 10–20 MB. Each undo/redo checkpoint and each save spends about 0.1–0.3 s formatting and deflating the CSV mirror, about 25–40% of non-JSON archive work, and each open or recovery inflates it again for nothing.
- **Suggested Fix:** Add an archive-build mode for journal snapshots that omits the CSV mirror (manifest `csv_path: None`) and uses compact JSON with fast compression. On open, verify CSV CRCs with the streaming `verify_unread_entries_streaming` path, which does not allocate, instead of `read_entry` into a `Vec`. Pre-size inflate buffers from the validated `cd.uncompressed_size`.

### CB-1200 — `.xlsx` worksheet parse allocates about 3 attribute `String`s per cell and round-trips every cell through a `HashMap` before densifying
- **Severity:** `P3`
- **Location:** `crates/format/src/xlsx/worksheet.rs:477-528` (`begin_cell`), `crates/format/src/xlsx/worksheet.rs:690-698` (`find_attr`), `crates/format/src/xlsx/mod.rs:232-268` (`ParsedWorksheet::insert_sparse_cell`), `crates/format/src/xlsx/mod.rs:862-871` (`build_datasheets_from_worksheet` dense loop), `crates/format/src/xlsx/mod.rs:1122-1124` (`XlsxGridSource::cell_at` clones)
- **Evidence:** For every `<c>` element, `begin_cell` calls `find_attr` three times (`r`, `t`, `s`). Each call re-scans the attribute list and returns an owned `String` (`decode_xml_entities` -> `raw.to_owned()` when there is no `&`). The `r` string is then kept as `coord_label` only for error messages. Each cell's value is then inserted into `ws.cells: HashMap<(usize, usize), Cell>`, and `build_datasheets_from_worksheet` probes `ws.cells.remove(&(r, c))` for every grid slot (`rows × cols`, including empty ones) to build `Vec<Vec<Cell>>`. Afterwards `assemble_tabular_datasheet` -> `XlsxGridSource::cell_at` `clone()`s each `Cell` again (deep copy for text cells) into the `DataSheet`, while `data_rows` stays alive.
- **Trigger / Impact:** The trigger is importing a 1M-row × 5-column worksheet (5M cells). That means about 15M short-lived `String` allocations for attributes, 5M `HashMap` inserts plus 5M removes with SipHash, and a full second copy of the grid at assembly. Roughly 1–2 s of avoidable CPU and about 2× peak grid memory, repeated for every `.xlsx` preview refresh (see the eager-inflate finding above).
- **Suggested Fix:** Read the `r`/`t`/`s` attributes in a single pass over `start.attributes()` as borrowed `Cow<[u8]>`, parsing the cell ref and style index without allocating, and build `coord_label` lazily on error. Since worksheet rows are emitted in order, push cells straight into a row-major `Vec<Vec<Cell>>` (or a `Vec` keyed by row with an `FxHash`), and move cells into the sheet instead of cloning (`TabularGridSource::take_cell`).

### CB-1201 — Failed scene compiles are never cached, so an over-budget layout (or invalid graph) is fully recompiled on every frame
- **Severity:** `P1`
- **Location:** `crates/ui-egui/src/egui_shell/canvas_view/async_raster.rs:697-712` (`resolve_cached_scene_entry`)
- **Evidence:** On a cache miss the function calls `prune_stale_sheet_caches` and then `app.session().render_sheet_scene(sheet_id).ok().map(Arc::new)?`. When compilation returns `Err`, the `?` returns `None` before anything is inserted into `CompiledSceneLruCache`, so the next frame misses again and recompiles from scratch. `render_sheet_scene` -> `cmd::helpers::compile_sheet_scene` -> `curvebook_chart::compile_layout` has no engine-side cache. `compile_layout_scene_with_typography` compiles every panel's sub-scene and only then rejects it with `ChartError::ResourceLimit` in `check_layout_primitive_budget` / the plotted-point check (`crates/chart/src/multivariate_layout/layout_sheet.rs:25,278,730`, `MAX_LAYOUT_PRIMITIVES = 500_000`). The hot path is `render_canvas_view_for_sheet` (`canvas_view.rs:413`), which runs every frame the layout is on screen. The Portfolio Gallery card (`render_gallery_scene_thumbnail` -> `resolve_cached_scene`, `async_raster.rs:1006`) and `collect_layout_snap_plot_origins` (`layout_hud.rs:49`) hit the same path.
- **Trigger / Impact:** Take a layout of 6 scatter panels with about 100k points each (more than 500k primitives). Opening it, or scrolling the gallery card into view, compiles every panel (600k primitives plus text layout) on the UI thread on every repaint. Each mouse move over the canvas, hover tooltip or animation frame therefore costs hundreds of ms to seconds, and the UI is effectively frozen while the cursor moves. A graph with invalid canvas dimensions (`ChartError::InvalidSpec`) also recompiles every frame, but cheaply.
- **Suggested Fix:** Cache failures too. Store `Result<Arc<ChartScene>, Arc<str>>`, or a `failed` marker keyed by `(sheet_id, mutation_seq)`, in `CompiledSceneLruCache` so a failed compile is retried only after the next mutation. Consider also a cheap primitive-count preflight in `compile_layout` before compiling the sub-scenes.

### CB-1202 — Every document mutation synchronously recompiles every visible graph/layout scene on the UI thread (global `mutation_seq` key)
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/canvas_view/async_raster.rs:697-712` (`resolve_cached_scene_entry`), `:998-1040` (`render_gallery_scene_thumbnail`)
- **Evidence:** The compiled-scene LRU and the gallery-thumbnail LRU are both validated against `app.mutation_seq()`. That is one global counter, bumped by `record_session_cmd_on` on any `outcome.mutated` (`crates/ui-egui/src/lib.rs:625-627`) and also by UI-only transitions such as `open_import_project_mode_dialog`, `open_export_all_tables_conflict_dialog`, `open_pzfx_export_confirm_dialog` and import-warning recording (`lib.rs:961,983,1058,1065,1074,1083`). After any bump, the next frame calls `session.render_sheet_scene` synchronously inside the egui frame for the main canvas, the split canvas, and every on-screen gallery thumbnail. Each call is a full `compile_graph`/`compile_layout` from the document (only rasterization is offloaded to `cb-canvas-raster`). It is followed by `PlottedPointSpatialIndex::build` over all plotted points, and every gallery thumbnail is then re-rasterized and its texture re-uploaded because its key includes the same seq.
- **Trigger / Impact:** Graph A (100k-point XY) is shown in the split stage while the user edits cells in an unrelated table B, or renames a sheet, or edits an Info note. Every committed edit recompiles graph A (tens to hundreds of ms of synchronous UI-thread work, plus O(n) index build) even though A's inputs did not change. With the Portfolio Gallery open, a single rename recompiles and re-rasterizes all of the roughly 12-20 visible graph cards in one frame (O(Σ points) work), so editing feels laggy on large projects.
- **Suggested Fix:** Key scene caches on a per-sheet content revision. Examples: a hash/revision of the graph spec plus the revisions of its source data and result sheets, or a dependency-aware `sheet_revision(sheet_id)` exposed by `Session`. Stop bumping `mutation_seq` for dialog-only transitions (or use a separate UI counter). If a dependency key is not feasible yet, move `render_sheet_scene` onto the raster worker and keep showing the previous scene/texture until the new one arrives.

### CB-1203 — Gallery thumbnails never reuse their previous texture after a mutation, so every visible card re-tessellates its full scene as egui vector shapes on every repaint until the worker catches up
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/canvas_view/async_raster.rs:1023-1116` (`render_gallery_scene_thumbnail`), `:1118-1170` (`paint_chart_scene_vector_preview`, `paint_polyline`)
- **Evidence:** `cached = GalleryThumbLruCache::get_and_touch(sheet_id, seq, w, h, filter)` returns `None` whenever `mutation_seq` differs, and every `Some` result `return`s early. So the "keep showing the previous texture while the worker renders" branch at the end (`if let Some(ref prev) = cached && !prev.failed { painter.image(prev.tex_id, ..) }`) is unreachable. The old `TextureHandle` is still stored in `entries`, but the code never consults it. After any mutation, every on-screen card whose job is `InFlight` falls through to `paint_chart_scene_vector_preview`. That function walks every `ScenePrimitive::Path`, allocates a `Vec<Pos2>` per path, and adds one or two egui shapes per path (`pts.to_vec()` again inside `paint_polyline`). egui then tessellates all of them that frame. The single `cb-canvas-raster` worker renders thumbnails one at a time and calls `request_repaint()` after each one, so with N pending cards there are N repaints, each re-tessellating every still-pending scene. The main canvas has the same fallback (`async_raster.rs:880`) whenever `last_sheet_id` differs, for example each time the user switches to another heavy graph.
- **Trigger / Impact:** Gallery shows 12 graph cards of about 50k-point scatters. Any mutation (including a rename from the gallery itself) leads to about 12 repaints. Each repaint emits up to 12 × 50k polygons/polylines (about 1.2M shapes in the first frame), tens to hundreds of ms of tessellation per frame, plus the synchronous scene recompiles from the previous finding. The gallery visibly stutters after each edit. Switching between heavy graphs in the main canvas does the same for one 50k-100k-shape scene per frame until the raster lands.
- **Suggested Fix:** On a key miss, look up the entry by `sheet_id` alone and paint its existing texture (stale) while the new job is in flight. Only use the vector preview when no texture has ever been rendered. Cap the vector preview to scenes below a primitive budget (for example reuse `SYNC_FAST_PATH_MAX_PRIMITIVES`) and otherwise paint a placeholder.

### CB-1204 — Change Graph Type live preview clones every cached mesh and stroke polyline on every frame
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/graph_modals/change_graph_type.rs:447-486` (`paint_cached_preview_scene`), `:727-767` (`build_cached_preview_polys`)
- **Evidence:** `AUD-10-54` memoized the compiled preview scene and the ear-clipped meshes (`mesh_cache`). The paint step still runs per frame from `render_live_dataset_preview` (`:506-516`) while the modal is open. For every cached primitive it does `mesh.clone()`, rewrites every vertex by `offset`, and pushes a new `Shape::mesh`. For every stroke it collects a fresh translated `Vec<Pos2>` and pushes a `Shape::line`/`closed_line`, which egui must re-tessellate (stroke feathering) every frame. The cache stores meshes in paper-local coordinates, so this per-frame copy is unavoidable as written. The preview contains every marker of the real graph (`build_cached_preview_polys` iterates all `scene.primitives`), so the per-frame cost scales with the data.
- **Trigger / Impact:** Open "Change Graph Type" on a 50k-point scatter (filled + stroked markers): about 100k heap allocations, about 50k mesh copies and about 50k stroke tessellations on each repaint. Hovering the option cards or moving the mouse inside the modal repaints continuously at tens of ms per frame, which makes the modal sluggish exactly when the user is comparing types.
- **Suggested Fix:** Rasterize the preview scene once per `(option, paper size)` with `curvebook_render::render_scene` into a cached `TextureHandle` and blit it, as the gallery thumbnails do. Alternatively, build one combined absolute-coordinate `Mesh` (fills plus pre-tessellated strokes) keyed by the paper rect, wrap it in `Arc`, and add it as a single `Shape::mesh` with an `Arc` clone. Also cap the preview to a downsampled point budget.

### CB-1205 — Graph canvas HUD rescans every scene primitive / plotted point several times per frame (colorbar detection, auto-sized equation bounds, brush highlight, drill-back lookup)
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/canvas_view/graph_overlays.rs:99-121,494` (`render_graph_hud_overlays`, `render_live_tex_equations`), `canvas_view/spatial_hover.rs:403-440` (`detect_colorbar_region`), `canvas_view/embedded_objects.rs:36-64,347-349` (`graph_annotation_embedded_bounds`), `trailing_studio/drill_back.rs:84-87`
- **Evidence:** All of these run every frame a graph is on the canvas, and none is keyed to the cached `CachedCompiledScene`:
  1. `detect_colorbar_region(scene, ..)` runs unconditionally (not only when the pointer is over the paper). It walks all `scene.primitives` and calls `extract_axis_aligned_rect` on each fill-only path; for heatmaps it then scans text primitives and calls `rich.plain_text()`.
  2. For each `GraphAnnotation::ModelEquation` with auto (zero) bounds, `chart::equation_box::resolve_model_equation_hit_bounds` reverse-scans all primitives and then forward-scans with `position`. It is called once from `graph_annotation_embedded_bounds` in the annotation loop and again from `render_live_tex_equations`, so at least 2 full scans per equation per frame.
  3. When `app.brushed_points` is non-empty (up to `MAX_MATERIALIZED_SELECTION_COORDS = 4096` from a grid selection), a `HashSet<&SourceCellId>` is rebuilt and probed for every plotted point.
  4. The Drill-Back studio runs `points.iter().find(..)` with `SheetId` string comparisons over a full per-point copy of `plotted_points` (`DrillBackPointEntry` clones 3 strings per point on every mutation).
- **Trigger / Impact:** A fitted 100k-point XY graph with 2 auto-sized equation boxes, a column of grid cells brushed, and the Drill-Back panel open costs about 6-8 linear passes over 10^5 primitives/points plus thousands of hash inserts per frame. That is several ms of avoidable work on every hover/mouse-move repaint, and it grows linearly with data size.
- **Suggested Fix:** Compute these once per compiled scene and store them on `CachedCompiledScene` next to `point_index`: colorbar region, resolved equation hit bounds per annotation index, and a `SourceCellId -> point index` map. Rebuild the brushed `HashSet` only when `brushed_points` changes (or look brushed cells up through the map). Have Drill-Back reuse the scene's `Arc<ChartScene>` plus that map instead of copying all plotted points.

### CB-1206 — Each delivered canvas raster is copied 2-3 times as full frames (worker kept-frame clone, pan-shift buffer, UI-thread `ColorImage` conversion)
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/canvas_view/async_raster.rs:420-432` (`render_viewport_with_pan_reuse`, `rgba: img.rgba.clone()`), `:327-355` (`shift_rgba_pixels`), `:719-726,737-760` (`raster_to_color_image`, `commit_rendered_slot`)
- **Evidence:** For every viewport raster, the worker stores a full `img.rgba.clone()` as `KeptViewportFrame` for pan reuse, up to `MAX_KEPT_FRAME_BYTES = 64 MiB`, so a whole-frame memcpy on every render. On a pan hit it also allocates a fresh zero-filled frame in `shift_rgba_pixels` and copies the overlap. The UI thread then calls `raster_to_color_image`, which converts the `Vec<u8>` into a new `Vec<Color32>` (`ColorImage::from_rgba_premultiplied`/`unmultiplied`, with per-pixel premultiply math for transparent-background figures) inside the egui frame, before `TextureHandle::set` uploads the whole texture. Pan/zoom produce a new `RasterRequestKey` per step (`quantize_view_affine_bits`), so continuous gestures pay this cost for every raster delivered.
- **Trigger / Impact:** Retina canvas of about 3600×2400 device px (about 35 MB RGBA) while panning or pinch-zooming a figure: per delivered frame, about 35 MB clone plus 35 MB zero-fill plus copy on the worker, and a 35 MB conversion on the UI thread (several ms of UI-thread time per raster on top of the GPU upload). This adds latency and memory bandwidth during the gestures the reprojection path was built to keep smooth.
- **Suggested Fix:** Keep the kept frame by moving ownership instead of cloning: return an `Arc<[u8]>`/`Arc<RasterImage>` shared between the kept slot and the result, or keep the last frame on the worker and send the UI only a view. Build the `egui::ColorImage` on the worker thread so the UI thread only calls `set`. In `shift_rgba_pixels`, reuse the previous buffer in place (`copy_within`) instead of allocating a new zeroed frame.

### CB-1207 — Compiled-scene LRU is bounded only by entry count (32), so browsing heavy graphs can pin gigabytes of `ChartScene`s and spatial indexes
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/canvas_view/async_raster.rs:634-686` (`MAX_COMPILED_SCENE_CACHE`, `CompiledSceneLruCache::insert`)
- **Evidence:** `CompiledSceneLruCache` keeps up to `MAX_COMPILED_SCENE_CACHE = 32` `CachedCompiledScene` entries (`Arc<ChartScene>` plus `PlottedPointSpatialIndex`), regardless of their size. Every graph or layout shown on the canvas, in a gallery thumbnail, in the bottom banner or in the drill-back panel inserts its scene. A 100k-marker scene holds about 100k `ScenePrimitive::Path` values, each with its own `Vec<PathCmd>` (circle markers use about 6 commands), plus 100k `PlottedPoint` records with several owned `String`s (`SheetId`, `series_label`, `value_summary`) and the sorted index. That is tens of MB per scene. Layout scenes duplicate all their panels' primitives on top of the per-graph entries.
- **Trigger / Impact:** In a project with 30 graphs of about 100k points each, scrolling the Portfolio Gallery once fills all 32 slots. Resident memory then grows by roughly 1-2 GB of retained scenes, which stay alive until evicted (deleting sheets prunes them only on the next cache miss). On 8-16 GB laptops this causes swapping and allocator churn that slows every subsequent frame and command.
- **Suggested Fix:** Bound the cache by an approximate byte budget (primitive count + plotted-point count × per-item estimate), for example 256-512 MB, in addition to the entry count. Prefer evicting gallery-only scenes, or don't cache full scenes for gallery thumbnails (keep only the texture and the `has_warnings` flag once the thumbnail raster is done).

### CB-1208 — Menu/shortcut UI commands and dialog openers deep-clone the whole `Session` before running, even for pure-UI actions
- **Severity:** `P2`
- **Location:** `apps/curvebook/src/desktop_host/runtime_events.rs:1117-1146` (`DesktopHostRuntime::handle_menu_action`, `UiCommand` / `UiDialogOpener` arms), `apps/curvebook/src/desktop_host/session.rs:685-705` (`with_rollback_checkpoint`), `crates/ui-egui/src/lib.rs:561-568` (`UiApp::snapshot_for_rollback`)
- **Evidence:** Every keyboard shortcut and native/in-window menu item is dispatched through `CurveBookNativeApp::execute_menu_command` -> `runtime.dispatch(MenuAction)` -> `handle_menu_action`. When `resolve_desktop_command_route` returns `UiCommand` (e.g. `ui.split.toggle`, `ui.theme.set`, `ui.locale.set`, `ui.workspace.preset`, `ui.inspector.open`, `ui.print.open`, `ui.canvas.applyPreset`, `ui.workspace.reset`) or `UiDialogOpener` (command palette, checkpoints, import preview, welcome open), both arms wrap the call in `win.with_rollback_checkpoint(...)`. Whenever a recovery journal is attached (the default for every GUI window, `main.rs:290-338`), that helper unconditionally runs `self.app.snapshot_for_rollback()` *before* `run`, which clones `Session` (the full `ProjectDocument`: every `DataSheet` column vector, every `ResultSheet` table/curve, graph/layout sheets, image assets) plus the whole `UiShellState`. The snapshot is dropped unused in the success path; the deep clone is paid even when the action only opens a dialog or toggles a pane and never touches `Session` (the `UiApp` already has a lightweight `snapshot_ui_shell` for exactly this case, used by `run_direct_live_ui_action`/`commit_single_replayable_with_journal`). This rollback wrapper was added as the fix for `CB-1079`; the fix captures the heavy snapshot unconditionally.
- **Trigger / Impact:** Project with one 10^6-row x 4-column table plus its results: each shortcut or menu click that opens the command palette or print dialog, cycles theme/locale, toggles the split or opens the inspector deep-copies tens of MB (O(cells + result cells)) on the UI thread, ~20-100 ms per keypress; holding a repeating shortcut repeats it per key-repeat event.
- **Suggested Fix:** In `with_rollback_checkpoint`, capture only `snapshot_ui_shell()` up front and take the full `Session` snapshot lazily, or classify the route: `UiDialogOpener` and `UiCommand`s whose `HeadlessReach`/effects say "UI only" should use `run_direct_live_ui_action`-style handling with `snapshot_ui_shell`. Alternatively make `Session::clone` cheap (Arc-wrapped sheets / copy-on-write) so rollback snapshots are O(sheets) not O(cells).

### CB-1209 — Non-`Exec` GUI intents fall off the incremental WAL path: a deep `Session` clone on every commit, plus a full `.curvebook` re-serialisation + fsync whenever they mutate
- **Severity:** `P2`
- **Location:** `apps/curvebook/src/desktop_host/session.rs:707-748` (`DesktopWindowSession::commit_ui_intent_batch`), `apps/curvebook/src/desktop_host/session.rs:776-810` (`record_ui_mutation_checkpoint`), `apps/curvebook/src/desktop_host/session.rs:69-85,674-683` (`checkpoint_session_into_journal`, `checkpoint_recovery_journal`); intent classification in `crates/ui-egui/src/egui_shell/intents/mod.rs:830-850,931-962` (`is_single_replayable_engine_batch`, `UiIntent::may_mutate_session`)
- **Evidence:** `commit_ui_intent_batch` uses the cheap incremental WAL path only when the batch holds exactly one `Exec`/`EngineCommand`. Every other intent that `may_mutate_session()` goes through `with_rollback_checkpoint` instead. That covers `HistoryBack`/`HistoryForward` (status-footer arrows), `JumpToDataColumn`, `CommitFormulaBar`, `ExecuteFindReplace`, `ApplyManageVarOrder`/`ApplyManageVarRecodes`, `RequestDeleteSheet`, `PasteXCellText`, `CommitImportDataPreview`, `CommitPowerWizard`, `UiCommand` and `EngineCommandGroup`. Two costs follow. (1) Every such commit deep-clones `Session` via `snapshot_for_rollback`, even pure navigation: `HistoryBack` lowers to `sheet.select`, which is `CommandOutcome::read_only` and never needs rollback. (2) When `mutation_seq`/undo depth changes, `record_ui_mutation_checkpoint` calls `checkpoint_recovery_journal()` -> `curvebook_format::save_project_bytes(doc)` (validate the whole document, pretty-printed `document.json` plus per-table entries, ZIP + CRC) -> `journal.checkpoint` (atomic write, `sync_all`, journal truncate). Most of these intents lower to one or two deterministic engine commands (`table.setCalculatedVariable`, `table.setCells`, `sheet.delete`, `table.setXCells`, ...), which would cost one WAL line if submitted as `EngineCommand`s.
- **Trigger / Impact:** On a 50 MB project (one 10^6-row table): each Back/Forward click or palette column jump deep-copies the document (~20-100 ms). Each formula-bar Apply, Find & Replace, variable reorder/recode, sheet delete or X-cell paste additionally serialises and fsyncs ~50 MB on the UI thread (~0.3-1 s freeze per action).
- **Suggested Fix:** Have `HistoryBack/Forward` and `JumpToDataColumn` lower to a plain `EngineCommand { "sheet.select" }` intent, or mark them in `may_mutate_session` as "UI state only". Extend `commit_single_replayable_with_journal` (or a new `commit_replayable_sequence_with_journal`) to accept intents that resolve to one or more WAL-eligible engine commands and append those commands as WAL records, keeping full checkpoints for genuinely non-replayable effects. In `with_rollback_checkpoint`, take the cheap `snapshot_ui_shell()` and capture the `Session` lazily (see the previous finding).

### CB-1210 — Opening a project synchronously re-serialises the freshly loaded document into a full recovery snapshot (+fsync) before the first frame
- **Severity:** `P2`
- **Location:** `apps/curvebook/src/main.rs:468-546` (`open_startup_session_with_recovery`), `apps/curvebook/src/desktop_host/recovery.rs:304-345` (`open_fresh_journal_for_seeded_session` -> `session.checkpoint_journal`), `apps/curvebook/src/desktop_host/runtime_events.rs:280-290` (new-window open), `apps/curvebook/src/desktop_host/runtime_events.rs:1040-1064` (open into existing window -> `win.checkpoint_recovery_journal()`)
- **Evidence:** Every open path first loads the file (`classify_and_load_path`: read archive, decompress, parse JSON, validate, `normalize_loaded_document`), and then immediately calls `Session::checkpoint_journal` / `checkpoint_recovery_journal`, i.e. `save_project_bytes(doc)` (validate again, pretty-printed `document.json` + per-table entries, ZIP + CRC32) and `journal.checkpoint` (atomic temp write, `sync_all`, rename, truncate `ops.journal`). For a clean `.curvebook` open this snapshot is byte-for-byte reconstructible from the file that was just read (`clean_archive: true`, the lease already records `document_path`). On startup this runs before `run_native_desktop_with_control` creates the window, and for Finder/drag-drop/`Cmd+O` it runs on the egui thread inside the frame. Each successful save also re-serialises the document a second time for the journal (`finish_desktop_command_bookkeeping` -> `checkpoint_recovery_journal`), even though the engine has just produced the identical archive bytes (the residual half of `CB-1080`).
- **Trigger / Impact:** Opening an 80 MB `.curvebook` (several 10^6-row tables): the load is followed by a second full serialisation + 80 MB fsync'd write, so open latency is roughly 1.6-2x the parse cost (about +0.5-1.5 s on SSD, more on network or home-directory-synced volumes), and the app icon bounces with no window during startup. The same happens on every save (2x serialisation).
- **Suggested Fix:** For clean opens of native archives, seed the journal with a "base = file at path + `FileFingerprint`" record instead of a snapshot (recovery re-opens the base file when the fingerprint matches and replays the WAL), or defer the first checkpoint until the first non-WAL mutation. On save, hand the bytes `project.save` already produced to `journal.checkpoint` rather than calling `save_project_bytes` again. Off-thread the remaining snapshots (serialise from an `Arc`/cloned document on a worker).

### CB-1211 — Unbounded per-window `Vec<String>` logs (`chrome_dispatched_actions`, `dirty_commands`) grow for the whole session and are deep-cloned on hot paths
- **Severity:** `P3`
- **Location:** `apps/curvebook/src/desktop_host/runtime_events.rs:1080` (`handle_menu_action` push), `apps/curvebook/src/desktop_host/session.rs:525-536` (`chrome_state` clones `chrome_dispatched_actions`), `apps/curvebook/src/gui_window.rs:230-236,453-470` (macOS menu sync on every `mutation_seq` change), `apps/curvebook/src/desktop_host/session.rs:94,596,691,723,798` (`dirty_commands` push/clone)
- **Evidence:** Every menu item or shortcut (`Cmd+Z`, `Cmd+C`, `Cmd+V`, `Cmd+S`, palette, zoom...) appends an owned `String` to `chrome_dispatched_actions`, which is never truncated or cleared. On macOS `step_logic` rebuilds `win.chrome_state()` whenever `MacMenuFingerprint` changes, and the fingerprint includes `mutation_seq`, so after **every** document edit the host clones the full action history (plus rebuilding all localized menu sections). Likewise `dirty_commands` gets one `String` per mutating command until the next save, and `with_rollback_checkpoint` (`:691`) and `apply_control_journal_steps` (`:94`) clone the whole vector on every commit/control frame.
- **Trigger / Impact:** Long unsaved session (hours of editing, thousands of shortcut uses and cell edits): each edit clones O(actions) + O(edits-since-save) heap strings and the memory grows without bound. A few hundred microseconds to a few ms per edit after ~10^4 actions. Minor, but monotonic.
- **Suggested Fix:** Cap `chrome_dispatched_actions` to a small ring buffer (it only serves inspection/tests) or move it behind a test/inspect flag. Replace `dirty_commands: Vec<String>` with a counter plus the last label (only `is_empty()` and display are consumed), and drop the defensive clone in `with_rollback_checkpoint` (store the length and `truncate` on rollback).

### CB-1212 — Closing a window or quitting re-serialises and fsyncs the full project into the recovery directory, even when the document is saved and unmodified
- **Severity:** `P3`
- **Location:** `apps/curvebook/src/desktop_host/runtime_events.rs:679-717` (`handle_window_close_requested`), `apps/curvebook/src/desktop_host/session.rs:847-856` (`close_journal_cleanly`), `crates/engine/src/lib.rs:455-460` (`Session::close_journal_cleanly`), `crates/format/src/recovery/mod.rs:815-822` (`CrashRecoveryJournal::close_cleanly`)
- **Evidence:** Every window close (`Cmd+W`, quit via `close_all_force`/`close_clean_windows_force`, and after the unsaved prompt) removes the window and calls `close_journal_cleanly`. That always runs `save_project_bytes(&self.doc)` and `publish_snapshot_and_optional_marker` (temp write + `sync_all` + rename) before clearing the WAL and releasing the lease. The snapshot does serve "restore last workspace" (`open_or_isolate_recovery_dir` loads it on the next blank launch / window). But when the session is clean and backed by a file (`file_path` set, `!is_dirty()`), the snapshot is a byte-equivalent copy of that file, and the journal was already checkpointed at the last save. Isolated `instance-<pid>-s<seq>-win-<n>` directories created under lease contention are never reused or deleted, so each one keeps its full final snapshot on disk indefinitely, and `scan_recovery_root` reads each of them at every launch and in the concurrent-open check.
- **Trigger / Impact:** Quitting with three windows holding saved 30 MB projects serialises and fsyncs about 90 MB on the UI thread during shutdown, adding roughly 1-2 s to quit. The orphaned isolated directories grow disk usage and the per-launch scan over time.
- **Suggested Fix:** On a clean, file-backed close, record a "restore from `document_path` + `FileFingerprint`" marker instead of a snapshot, or skip the snapshot when the last checkpoint already covers the current `mutation_seq`. Track "checkpoint is current" on `DesktopWindowSession` so close/quit is O(1) when nothing changed since the last save or checkpoint. Delete `instance-*` directories after a clean close.

### CB-1213 — CLI `run` / `batch` / `commands` sessions record undo history: every mutating step deep-clones the whole document, and up to 25 M cell slots of undo snapshots are kept that a one-shot CLI run never uses
- **Severity:** `P2`
- **Location:** `apps/curvebook-cli/src/cmd_run_batch/exec.rs:59-74` (`open_manifest_base_session`), `apps/curvebook-cli/src/cmd_run_batch/mod.rs:225` (`run_script`: `Session::new()`), `apps/curvebook-cli/src/cmd_commands.rs:135-142` (`run_direct_command_with_cancel`), `apps/curvebook-cli/src/cmd_run_batch/exec.rs:121-131` (`load_manifest_inputs`), `:134-176` (`execute_commands_with_budget`); engine side `crates/engine/src/lib.rs:1287-1289,842-854` (undo snapshot + `push_undo_entry`), `crates/engine/src/undo.rs:46,51`
- **Evidence:** Every CLI session is built with `Session::new()` / `Session::from_document(..)`, which set `record_undo: true`; the engine's `Session::new_without_undo` is `pub(crate)` and only used by `examples.rs`. For every mutating command outside the single-cell fast path (`table.importCsv` of each manifest input, `analysis.add`, `fit.run`, `graph.create`, `table.setCells`, ...), the engine runs `let before = self.record_undo.then(|| self.doc.clone())`, a deep copy of all data, result and graph sheets, and pushes it onto the undo stack. The stack is trimmed only at `MAX_UNDO_ENTRIES = 64` or `MAX_UNDO_CELL_BUDGET = 25_000_000` cell slots. A CLI run never undoes, so both the O(document) clone per step and the retained snapshots are pure overhead. Separately, the batch still runs a full `recalculate_all_with_report_cancellable` after the commands (`mod.rs:267`), recomputing results the per-command DAG recalculation already produced. `CB-1117` asked for a dirty-only recalculation; only the cancellation half of that fix landed, so that remediation is incomplete.
- **Trigger / Impact:** `curvebook-cli batch` on a manifest that imports a 10^6-row x 4-column CSV and then adds 20 analyses/graphs: about 20 deep clones of a 4 M-cell document (seconds of `memcpy`/allocation), with peak RSS growing by hundreds of MB (25 M retained cell slots, roughly 0.6-1 GB at 24-40 B per `CellValue`) before eviction. The same applies to `curvebook-cli run` scripts and to `commands` with `--save`.
- **Suggested Fix:** Expose a public `Session::without_undo()` / `set_record_undo(false)` (or `SessionOptions { record_undo }`) and use it for all CLI one-shot sessions (`run`, `batch`, `commands`, `convert`; `bench perf` should pick explicitly to match what it measures). For the recalculation, finish `CB-1117` by recalculating only sheets that are still dirty.

### CB-1214 — `curvebook-cli export/convert --sheet <one figure>` recalculates every dirty analysis in the project, not just the exported sheet's dependencies
- **Severity:** `P2`
- **Location:** `apps/curvebook-cli/src/cmd_convert.rs:168-191` (`run_convert_or_export`)
- **Evidence:** For any figure, report or tabular export format (everything except `.curvebook`/`.cbtemplate`/`.pzfx`/external archive), `run_convert_or_export` collects **all** `ResultStatus::Dirty` result sheets (`dirty_ids`) and passes them to `dag::recalculate_dirty_with_report(&mut loaded.doc, &dirty_ids)`. That call recalculates the full dirty transitive closure of every seed. The export then renders a single sheet (`parsed.sheet`, or the auto-picked one), so recalculation is never scoped to the export target's upstream closure. There is no cancellation token or deadline either (the batch watchdog from `CB-1117` does not apply to `convert`/`export`).
- **Trigger / Impact:** Imported `.pzfx`/`.prism` projects and projects saved with pending results carry many `Dirty` result sheets, e.g. a 384-well plate project with one nonlinear fit per well. `curvebook-cli export plate.pzfx fig.png --sheet graph-7` refits all 384 wells (tens of seconds to minutes) to draw one graph that depends on one or two of them, and the process cannot be stopped short of killing it.
- **Suggested Fix:** Resolve the export target first, compute its upstream dependency closure (the DAG already knows edges), and pass only the dirty sheets in that closure as seeds. For whole-project report exports (PDF/DOCX/PPTX of all sheets) keep the full set, and in both cases thread a cancellation token with a wall-clock budget as `batch` does.

### CB-1215 — Interactive desktop frames always build the AccessKit tree and the full `FrameInspectMeta` side table, even with no screen reader or control client attached
- **Severity:** `P3`
- **Location:** `apps/curvebook/src/gui_window.rs:531-552` (`step_ui_only` passes `&mut self.frame.inspect_meta` to `render_egui_shell_frame_with_host` every pass), `crates/ui-egui/src/egui_shell/inspect_bridge/shell_frame.rs:139,144` (`ctx.enable_accesskit()`, `meta.begin_pass`), `crates/ui-egui/src/egui_shell/frame_meta.rs:11-27` (`FrameInspectNodeMeta`)
- **Evidence:** The native host renders every frame through the inspection bridge. That bridge calls `ctx.enable_accesskit()` unconditionally on each pass, which forces egui to build AccessKit nodes for every widget and emit a full `TreeUpdate` every frame. eframe/egui-winit would otherwise enable this only after a platform activation request, i.e. when an assistive technology is running. It also clears and refills `FrameInspectMeta`: more than 180 call sites across the shell push a `FrameInspectNodeMeta` per widget, each holding several owned `String`s (`widget_id`, `role`, `label`, `full_label`, `disabled_reason`, `command_id`) and an optional `serde_json::Value`. On the native host this table is only read by live control (`--control`) and by `clear_stale_non_grid_textbox_focus`.
- **Trigger / Impact:** Any interactive frame (scrolling a large grid, dragging a splitter, typing) on a busy window with a few hundred widgets: hundreds of small heap allocations plus AccessKit node construction per frame. Estimated at about 0.3-2 ms per frame, which is a noticeable share of a 16 ms budget on slower machines. It is wasted when no AT or control client is present.
- **Suggested Fix:** In the native host, skip `enable_accesskit()` and let egui-winit's activation handshake decide. After confirming nothing inside `ui-egui` reads the side table within the same frame, record `FrameInspectMeta` only when live control is attached (`self.live.live_control.is_some()`) or an inspect request is pending; for the focus check, keep a minimal path that stores only the focused widget's id. Where entries are recorded, borrow `&'static str` ids and roles instead of allocating `String`s.

### CB-1216 — `UiApp::execute_atomic_group` deep-clones the whole `Session` twice (three times under a batch tracker) per grouped edit
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/lib.rs:642-671` (`UiApp::execute_atomic_group`)
- **Evidence:** The wrapper takes `let baseline_session = self.session.clone()` (full `ProjectDocument` deep clone: `DataSheet`/`ResultSheet`/`GraphSheet` vectors are plain `Vec`s, no `Arc` sharing; only `UndoEntry` is `Arc`), then on success calls `self.session.collapse_atomic_group(baseline_session.clone())`, a second full deep clone made only because `baseline_session` is kept alive for `capture_fallback_baseline_before(&baseline_session, true)` (which clones it a third time when a `batch_undo_log` tracker is active). `collapse_atomic_group` (`crates/engine/src/lib.rs:867`) then runs `docs_equal_ignoring_selection`, a field-by-field `PartialEq` over every sheet until the first difference. The wrapper is on hot interactive paths: grid paste (`import_state/commit/paste.rs`, 8 sites), `Cmd+E` exclusion toggle (`interaction/keyboard.rs:198`), X-column paste (`grid_view/navigation/input.rs:174,451`), find/replace-all (`intents/executors/find_replace.rs:244`), clipboard cut (`intents/executors/clipboard.rs:127`), and every multi-step dialog commit in `egui_shell/dialog_actions.rs` (5 sites).
- **Trigger / Impact:** Project with 20 sheets totalling ~10^6 cells (≈50–100 MB of `Cell`/`String` data). Each `Cmd+E` or small paste performs 2 full deep clones (≈100–200 MB of allocation + copy, tens to hundreds of ms) in addition to the engine's own per-inner-command undo snapshots; with an MCP/control `command.batch` tracker active, a 3rd clone. Cost is O(document size) per keystroke-scale edit, independent of edit size.
- **Suggested Fix:** Move `baseline_session` into `collapse_atomic_group` on the success path and capture the tracker fallback before the call only when `self.batch_undo_log.is_some()` (take the fallback from the original clone instead of cloning again), e.g. `if let Some(t) = tracker { t.capture_fallback_baseline_before(&baseline, true) }` first, then `collapse_atomic_group(baseline)`. Longer term, make the engine's atomic-group baseline an `Arc`-shared/copy-on-write snapshot so the group costs one snapshot, not two-three.

### CB-1217 — Every non-allowlisted control request deep-clones the whole `Session` and `UiShellState`, and atomic batches stack 2–3 more full clones
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/control_io/dispatch.rs:88` (`dispatch_request_with_hook`), `:479` (`try_execute_pure_engine_atomic_batch`), `:650-657` (`handle_command_batch`); `crates/ui-egui/src/control_io/host_routing/classify.rs:200` (`is_read_only_control_method`); `crates/ui-egui/src/lib.rs:561` (`snapshot_for_rollback`)
- **Evidence:** The desktop control path (`apps/curvebook/src/desktop_host/session.rs:264` -> `serve_control_stream_with_quit_and_hook` -> `dispatch_request_with_hook`) calls `app.snapshot_for_rollback()` before every request whose method is not in a 7-entry allowlist (`ping`, `command.list`, `doc.inspect`, `render.svg`, `render.preview`, `ui.state`, `state.snapshot`). The snapshot is `session.clone()` (full `ProjectDocument` deep copy) plus `self.shell.clone()` (all UI shell state, including retained import buffers, see `CB-1023`). It is taken unconditionally: `with_control_journal_hook` installs the hook whether or not a recovery journal exists, and the snapshot is only used if the post-request hook fails. So read-only traffic pays the clone too: `command.run`/`engine.execute` of read-only engine commands, `doc.export` (issued N+1 times per live `doc_inspect`, `CB-1069`), `ui.invoke_menu`, and UI dialog openers. For `command.batch` with `atomic: true` the clones stack: the outer snapshot, then `baseline_for_frame_overflow = app.session.clone()` (`:479`), then `Session::execute_batch_atomic` clones again internally (`crates/engine/src/services/batch.rs:362`, `let baseline = self.clone()`). The mixed-UI path instead adds `rollback.baseline_session = Some(app.session.clone())` + `snapshot_ui_shell()` (`:653,656`) plus a `BatchUndoTracker::capture_fallback_baseline_before` clone on the first mutating step (`lib.rs:395`).
- **Trigger / Impact:** MCP agent attached to a desktop window with a 10^6-cell project (≈50–100 MB in memory) issuing a stream of `command.run`/`doc.export` reads: each request deep-clones ~100 MB (tens to hundreds of ms of allocation and copy on the UI thread), so a 20-call inspection loop spends seconds just snapshotting. An atomic 5-step `command.batch` performs 3 full document clones plus a UI-shell clone before doing any work.
- **Suggested Fix:** Decide snapshot need per request: skip `snapshot_for_rollback` when the method or `command_id` is read-only (reuse `host_routing::is_command_read_only(cmd_id, params)`, which already classifies engine effects), and take it lazily only when a recovery journal is attached (pass `journal.is_some()` into the hook context). In the atomic batch paths reuse one baseline: pass the outer snapshot's `Session` down (or `mem::take` it) instead of cloning `baseline_for_frame_overflow` and `baseline_session` again.

### CB-1218 — 24 more full `ProjectDocument` deep clones on GUI-reachable UI-command handlers (dialog openers, text-style toolbar, quick analyze) not covered by `CB-1003`
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/control_io/host_routing/command_routes.rs:459` (`open_host_dialog`); `crates/ui-egui/src/control_io/ui_commands/sheet_dialogs.rs:243,347` (`open_sheet_dialog_spec` and its export-figure closure), `:367,417,443,470,537,773,788,815,841` (`dispatch_ui_format_points_open`, `dispatch_ui_edit_params_open`, `dispatch_ui_apply_style_from_open`, `dispatch_ui_apply_pipeline_open`, `dispatch_ui_embedded_object_format_open`, `dispatch_ui_sheet_rename_open`, `dispatch_ui_decimal_format_open`, `dispatch_ui_recode_levels_open`, `dispatch_ui_insert_col_or_rows_open`); `control_io/ui_commands/text_and_analyze.rs:72,422,438,502` (`dispatch_ui_result_inspect_diagnostics`, `dispatch_ui_text_style` x2, `dispatch_ui_analyze_quick`); `control_io/ui_commands/table_and_graph.rs:99,155,289,387,417,478,522,548` (`dispatch_ui_open_formula_bar`, `dispatch_ui_append_cluster_column`, `dispatch_ui_table_clear`, `dispatch_ui_info_remove_constant`, `dispatch_ui_compact_letter_display`, `dispatch_ui_layout_order`, `dispatch_ui_graph_go_to_source_data`, `dispatch_ui_graph_link_constant_open`)
- **Evidence:** Each handler starts with `let doc = app.document().clone();` and then only reads a few fields (resolve a target sheet id, look up one graph/layout/result sheet, copy one annotation list) before mutating a disjoint `app.canvas_dialogs`/`app.grid`/`app.nav` field or calling `app.execute_command`. These are not control-only: GUI menu, ribbon and context-menu clicks reach them through `UiIntent` -> `intents/executors.rs:197` `dispatch_ui_command_as_ui`, and `dialog_actions.rs:1045`. `CB-1003` lists the same anti-pattern at 29 sites in `lib.rs`, `interaction.rs`, `intents/*`, `inspect_bridge/input.rs`, but none of these 24 sites in `control_io/`. In `dispatch_ui_text_style` (Bold/Italic/Size/Color on a graph text box or layout callout) the clone exists only to read `gs.spec.annotations`/`ls.spec.items`, which are then cloned again on their own.
- **Trigger / Impact:** 10^6-cell project (≈50–100 MB). Every dialog open from the menu or ribbon (Rename, Decimal Format, Insert Rows, Format Points, Edit Parameters, Export Figure, Analyze...) and every text-toolbar click (Bold, Italic, Larger) deep-copies the entire workbook before doing O(1) work: tens to hundreds of ms of latency per click, with transient peak memory doubling.
- **Suggested Fix:** Same as `CB-1003`: resolve what is needed from `let doc = app.session.document();` into owned small values (`SheetId`, the single `GraphSpec.annotations` vec, a bool) inside a scope, then mutate the disjoint field. For `open_sheet_dialog_spec`/`open_host_dialog`, change the `DialogOpenAction` callback signature to take split borrows (`&ProjectDocument`, `&mut CanvasDialogState`, ...) rather than `&mut UiApp` + a cloned doc.

### CB-1219 — Top chrome rebuilds the full ribbon spec tree and the whole curated menu bar (with tooltips, JSON params and string copies) every frame
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/top_chrome/tier2_ribbon.rs:508` -> `tier2_groups.rs:209` (`collect_captioned_groups`), `:126-205` (`cmd_opt`, `ui_act_params`, `eng_act`); `crates/ui-egui/src/egui_shell/top_chrome/menu_parity.rs:253` (`render_tier1_menu_bar` -> `collect_in_window_menu_sections` -> `menus::curated_menu_bar`), `:196-222` (`convert_curated_nodes_for_window`); `crates/ui-egui/src/menus/tooltips.rs:153-200` (`command_tooltip`)
- **Evidence:** `render_captioned_toolbar` runs every frame and calls `collect_captioned_groups`, which builds 144 `BandItemSpec`/`DropdownOptionSpec` entries from scratch. Each one calls `ui_command_enabled`, `command_tooltip` (registry lookup, `shortcuts.active_combo(..).to_owned()`, `has_effective_pending_edit(doc)`, `i18n::command_label`, and for UI commands a linear `UI_COMMANDS.iter().find`), `format_command_tooltip` (a `format!`ed string), a `json!({...})` params `Value`, plus owned `widget_id`/`label`/`command_id` strings. The whole groups are then `.clone()`d into the anchor and icon-only layouts (`new_split.clone()`, `open_btn.clone()`, ...) and re-measured (`measure_captioned_group`). When in-window menus are shown (Windows/Linux always; macOS when `in_window_menus`), `render_tier1_menu_bar` also rebuilds `curated_menu_bar(app)` every frame: about 126 `command_tooltip`s, each converted into an `InWindowMenuItemParity` with 4 owned strings and then cloned again (`flat.push(entry.clone())`). None of this is keyed on `mutation_seq`, active sheet, locale or modal state, all of which change rarely.
- **Trigger / Impact:** Every repaint (pointer move over widgets, scrolling the grid, dragging a canvas object, typing, animations) costs roughly 270 tooltip builds and ~3–5k small heap allocations before any widget is drawn, about 0.2–0.5 ms per frame. That is a meaningful slice of a 16 ms budget during continuous interaction, and worse in debug builds.
- **Suggested Fix:** Cache the built `Vec<CaptionedGroupDef>` and `Vec<InWindowMenuSectionParity>` in `TopChromeEguiState`, keyed by `(mutation_seq, active_sheet_id, locale, shortcut registry revision, modal_enabled, has_pending_edit, text/layout selection state, undo/redo depth)`, and rebuild only when the key changes. Alternatively, compute tooltip text lazily on hover (`on_hover_text_at_pointer` closure) instead of eagerly for every item.

### CB-1220 — Pure-UI intent batches (drag-select, text-field keystrokes, panel resize) run a full `sync_views()` rebuild, recomputing navigator, gallery and a 50k-cell selection-stats pass that only `ui.inspect` reads
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/intents/mod.rs:745-771` (`PendingUiIntents::commit_all_if_settled`), `crates/ui-egui/src/lib.rs:1801-1817` (`UiApp::sync_views`), `crates/ui-egui/src/workspace_nav/mod.rs:901-925` (`sync_from_document`), `crates/ui-egui/src/workspace_nav/tree_builder.rs:332-389` (`compute_sheet_disambiguation`), `crates/ui-egui/src/lib.rs:1530-1539` (`sync_brush_from_grid_selection`)
- **Evidence:** The desktop host commits non-mutating intent batches with `intents.commit_all_if_settled(&mut self.app, false)` (`apps/curvebook/src/desktop_host/session.rs` `commit_ui_intent_batch`), and `commit_all_if_settled` ends with an unconditional `app.sync_views()` plus `sync_history_with_document`, even when every intent was UI-only and `mutation_seq` did not move. `sync_views` rebuilds the whole navigator: `all_upstream_dependencies` map, transitive BFS, `compute_sheet_disambiguation` (a `format!` subtitle per sheet, each calling `lookup_doc_sheet_title`, which is up to 5 linear `Vec` scans, so O(S²)), `order_entries_by_nesting`, folder build, family pane, and `sync_gallery`, which rebuilds every `PortfolioCard` with `format!`ed subtitles. It then calls `grid.refresh_selection_stats`, which recomputes `SelectionQuickStats` (moments plus an in-place median over up to `MAX_QUICK_STATS_CELLS_FOR_CLONE_PASS = 50_000` cells). That `app.grid.quick_stats` value is read only by `inspect_bridge/snapshot.rs:705`; the visible footer uses its own memoized `compute_cached_quick_stats`. Intents that hit this path every frame or keystroke include `ExtendGridSelection` from drag-select (`data_grid/shared/drag_selection.rs:292-302`, up to ~20 Hz on large spans, ungated on small spans), whose executor also materializes up to 4,096 `SourceCellId`s, each with a cloned `SheetId` `String`, in `sync_brush_from_grid_selection`. Others are `SetTextFieldBuffer` on every keystroke in any `FormCtx` text field (`form_ctx.rs:461`), `SyncLeadingWidth`/`SyncTrailingWidth` during splitter drags, and `SetNavigatorSearch`.
- **Trigger / Impact:** Project with 200–500 sheets, drag-selecting a 200×200 block or typing in a modal field: each step pays an O(S²) navigator/gallery rebuild (hundreds of string allocations) plus a 40k-value moments+median pass plus about 4k `String` clones, a few ms per frame. That is visible as drag/typing lag in large projects, and the work is thrown away because nothing in the document changed.
- **Suggested Fix:** In `commit_all_if_settled`, call `sync_views()` only if any intent may have mutated the session (`mutation_seq` changed or `may_mutate_session()`); otherwise run only the targeted refreshes the intents need. Make `refresh_selection_stats` lazy (compute on `ui.inspect`) or reuse the footer's `QuickStatsCache`. Give `compute_sheet_disambiguation` a `SheetIndex` (as `build_gallery_cards_with` already does) to drop the O(S²) title lookups. Store brushed points as ranges (or share one `Arc<SheetId>`) instead of per-cell `SheetId` clones.

### CB-1221 — Stats-modal enablement predicates materialise whole source columns and one `Vec` per subject row every frame (`r1_paired_or_matched_allowed`, `is_reml_mixed_effects_active`, `survival_group_count`)
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/modal_predicates.rs:584-630` (`r1_paired_or_matched_allowed`), `:126-145` (`table_has_incomplete_rm_blocks`), `:148-174` (`is_reml_mixed_effects_active`), `:424-455` (`survival_group_count`)
- **Evidence:** `r1_paired_or_matched_allowed` builds `counts` by calling `col.active_column_values(c)` for every data set: a full `Vec<f64>` copy of each column, `.len()` taken and the vector dropped. It then calls `col.complete_paired_rows(&all_cols)`, which returns `Vec<Vec<f64>>`, one heap-allocated row vector per complete subject row, only to read `.len()`. In `PairedRepeatedMeasures` mode it also rescans every row × column. `table_has_incomplete_rm_blocks` (reached from `is_reml_mixed_effects_active`) likewise runs `complete_paired_rows_with_report`, which materialises every block just to read `skipped_incomplete_rows`. `survival_group_count` allocates an owned `String` (`to_owned()` or `format!("{v}")`) for every cell of the grouping column into a `BTreeSet`. All of these are called from egui render code every frame while the parameters modal is open: `stats_modals/stat_params.rs:220,999,1105` (`is_reml_mixed_effects_active`, up to 3x per frame across the RM, multiplicity and factorial tabs) and `:1083`, `stats_modals/two_group.rs:120` and `stats_modals/factorial_mv.rs:31` (`r1_paired_or_matched_allowed`), plus `stats_modals/model_formula.rs:480` (`survival_group_count`). None of them is cached. `CB-1010` fixed only the eager call inside `evaluate_edit_params_widget`; these render-path calls were not covered.
- **Trigger / Impact:** One-way/two-group/factorial parameters dialog open on a Column table with 10^5 rows × 4 columns: each frame copies ~3 MB of column values and performs ~10^5 small `Vec` allocations per predicate call (several calls per frame), roughly 5–20 ms per frame. The modal stutters on hover and typing even though the document is unchanged. A Cox/KM formula dialog on a 10^5-row Multiple Variables table allocates 10^5 strings per frame.
- **Suggested Fix:** Make the predicates count-only: count active values per column and complete/incomplete rows with a single non-allocating pass (add `count_complete_paired_rows`/`has_incomplete_rows` helpers next to `complete_paired_rows_with_report` in `curvebook-doc`), and count distinct levels with a borrowed `HashSet<&str>`/`f64::to_bits` key. Then memoise the resulting `ControlEnablement` per `(mutation_seq, source_sheet_id, selected_data_sets)` in the stats-modal state so render code reads a cached value.

### CB-1222 — Manage Variables modal recounts missing cells for every variable column every frame
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/manage_vars_modal.rs:507-543` (variable list in `render_manage_vars_modal`'s list pane)
- **Evidence:** The list pane loops over all `mv.variables` (not virtualised; every row is laid out each pass) and for each one evaluates `var.cells.iter().filter(|c| c.is_empty() || c.excluded).count()`, a full scan of that column's cells. It also allocates three strings per row (`to_ascii_lowercase` of the title when searching, a `format!` label, and a `format!` widget id). The rest of the modal already memoises expensive derived data by `(sheet_id, mutation_seq, col)` (`cached_ordered_levels`, `RecodePreviewCacheEntry`), but the missing counts are recomputed every frame although they only change on a document mutation.
- **Trigger / Impact:** Multiple Variables table with 10^5 rows × 60 variables: 6×10^6 cell checks plus ~180 string allocations per frame while the modal is open, a few ms per repaint, so hover, typing in the search box, and the cursor blink cause continuous CPU load and lag.
- **Suggested Fix:** Cache `Vec<usize>` missing counts in `ManageVarsModalEguiState` keyed by `(sheet_id, mutation_seq)` (same pattern as `ordered_levels_cache`). Optionally render the list with `ScrollArea::show_rows` so only visible rows are laid out.

### CB-1223 — Row-subsetting transforms (Prune, Select/Extract, Random sample) deep-clone the entire source sheet, then clone the kept rows (and selected columns) a second time
- **Severity:** `P2`
- **Location:** `crates/transform/src/ops/prune.rs:37,592-620` (`execute_prune`, `retain_rows`), `crates/transform/src/ops/select.rs:220,974-990` (`prepare_select_input`, `retain_col_vec`, `retain_columns`), `crates/transform/src/randomize.rs:315-320` (`random_sample_rows_with_population`); same column-side pattern in `crates/transform/src/ops/normalize_baseline.rs:149,176-186` (`execute_remove_baseline_with_options`: full `source.clone()` then `retain_sheet_columns_in_place` re-clones the kept columns when `retain_unselected_columns == false`)
- **Evidence:** `execute_prune` does `let mut out = source.clone()` (every `Vec<Vec<Cell>>` row/subcolumn vector, every text `String`, all notes/origins), then `try_retain_rows` → `retain_rows` rebuilds each column with `indices.iter().filter_map(|&r| ds.cells.get(r).cloned()).collect()` — cloning the kept rows a *second* time out of the throw-away full copy, which is then dropped. `prepare_select_input` does the same (`let mut working = source.clone()` then `try_retain_rows`), and `execute_select_and_rearrange` then calls `retain_columns` → `retain_col_vec` (`items.get(c).cloned()`), deep-cloning every kept column a third time. `random_sample_rows_with_population` clones the whole source to keep `sample_size` rows. None of the full copies is needed: the kept indices are computed from `source` (`select_*_indices`, `keep_mask` from `apply_select_rule(source, ..)`, `sample_row_indices_with_population(source, ..)`), so the output can be built directly from `source` (or the intermediate copy can `std::mem::take` rows instead of `.cloned()`). Hot path: `execute_analysis_transform_cancellable` (`crates/transform/src/ops/mod.rs:249,276,360`) runs these on every upstream recalc (`crates/engine/src/dag/recalc.rs:505`) and on every Monte Carlo iteration (`crates/engine/src/monte_carlo/mod.rs:693,711`); `preview_select_and_rearrange` → `prepare_select_input` also runs synchronously in the Extract modal on every filter/derived-formula keystroke (preview cache miss, `crates/ui-egui/src/egui_shell/transform_modals/extract.rs:721-763`).
- **Trigger / Impact:** Prune every 100th row of a 10^6-row × 10-dataset XY table with triplicates: ~10^7 per-row `Vec` allocations + 3×10^7 `Cell` copies (~0.5–1 s and ~1 GB transient) only to keep 10^4 rows; random-sampling 100 rows from 10^6 pays the same full copy. Extract with a predicate on a 10^5-row MV sheet clones the sheet 2–3× per recalc and per modal keystroke.
- **Suggested Fix:** Build the output from `source` using the computed index list (clone only kept rows/columns; copy shell metadata separately), or have `retain_rows`/`retain_col_vec` move out of the already-owned working copy (`std::mem::take` per kept row/column) instead of `.cloned()`. For `preview_select_and_rearrange`, compute the keep mask on `source` and pass row indices to `preview_mv_pivot` without materialising a filtered sheet.

### CB-1224 — Archetype conversion and MV pivots record a `BTreeMap<CellCoord, CellCoord>` entry for every moved cell, used only to remap the (usually empty) exclusion-note / plate-origin lists
- **Severity:** `P3`
- **Location:** `crates/transform/src/archetype_convert.rs:124,172-174` (`ConversionAcc::coord_map`, `map_coord`, 15 call sites), `crates/transform/src/mv_pivot.rs:1108-1127,1357-1404,1718+` (`coord_map` in the XY / Column / Grouped pivot builders), consumers `crates/transform/src/archetype_convert.rs:393,417` (`assemble_datasheet`) and `crates/transform/src/sheet_helpers.rs:203` (`remap_via_coord_map`)
- **Evidence:** Every copied/unpacked cell does `coord_map.insert(src, dst)` (one B-tree node slot, `O(log N)` compare chain on a 3-field key). The only readers look up `source.exclusion_notes` and `source.plate_well_origins` coords (`acc.coord_map.get(&note.coord)`), and `merge_mv_pivot_into_built` re-inserts the whole pivot map into the accumulator map one entry at a time. When a sheet has zero notes/origins (the common case) the map is built and dropped unused; even with a handful of notes, `O(cells)` inserts are spent to answer `O(notes)` lookups. Reached from `table.convert` (`crates/engine/src/cmd/table/convert/mod.rs:106,133`, including `preview_datasheet_conversion`) and from Extract & Rearrange on every recalc (`crates/transform/src/ops/select.rs:111-133` via `execute_analysis_transform_cancellable`).
- **Trigger / Impact:** Converting or pivoting a 10^6-cell MV/XY table: ~10^6 B-tree inserts (~0.2–0.4 s, ~40–60 MB transient), doubled for MV→Grouped/Column conversions that merge the pivot map into `ConversionAcc`.
- **Suggested Fix:** Build the set of "interesting" source coords (`exclusion_notes` ∪ `plate_well_origins`) up front and record a mapping only when `src` is in that set (skip entirely when both lists are empty); have `merge_mv_pivot_into_built` move the map (`acc.coord_map.append(&mut out.coord_map)` or swap when `acc` is empty) instead of re-inserting entry by entry.

### CB-1225 — Import `filter_pattern` allocates two `String`s (display + lowercase copy) for every non-empty cell of the imported grid on every (re-)import
- **Severity:** `P3`
- **Location:** `crates/transform/src/import.rs:719-731` (`apply_filter_pattern`), `crates/transform/src/import.rs:822-831` (`cell_display_trimmed`)
- **Evidence:** For each cell, `cell_display_trimmed(cell)` allocates (`s.trim().to_owned()` for text, `format!("{norm}")` for numbers) and then `.to_ascii_lowercase()` allocates a second `String`, just to run `contains(&needle)`. Text cells can be matched in place with an ASCII-case-insensitive substring search on `s.trim()`; numbers can be formatted into one reused buffer. `apply_stage2_filter` calls this on every pipeline run, and linked regions are re-run on recalc (`apply_import_link_pipeline` from `crates/engine/src/dag/links.rs` / recalc; frequency itself is `CB-1170`).
- **Trigger / Impact:** A live-linked 10^5-row × 10-column CSV with a filter pattern: ~2×10^6 small heap allocations (~50–100 ms) per re-import, multiplied by every recalc that re-imports the region.
- **Suggested Fix:** Lower-case `needle` once and compare with an allocation-free ASCII case-insensitive `contains` over `s.trim()` for text cells; for numeric cells `write!` into a single reused `String` (cleared per cell) before matching.

### CB-1226 — Math transform with asymmetric-CI policy inverts the Student-*t* CDF once per parametric cell row, uncached, although `N` (hence `df`) repeats on almost every row
- **Severity:** `P3`
- **Location:** `crates/transform/src/ops/math.rs:922` (`convert_parametric_row_to_asymmetric_ci`), called per row from `crates/transform/src/ops/math.rs:735-738,759-771,791-803` (`transform_xy_x_axis`, `transform_datasets_with_ci`, …)
- **Evidence:** Every Mean/SD/N (or Mean/SEM/N, Mean/CV/N) row calls `dist::student_t_two_sided_isf(self.ci_alpha, n - 1.0)`, which runs `reg_beta_inv_pair` (log-space root solve, several `reg_beta` continued-fraction evaluations plus `ln_beta`) — a few to tens of µs per call. `ci_alpha` is fixed for the whole transform and `n` is typically identical on every row (e.g. all triplicates), so the result is a per-`df` constant. The sibling row-statistics path already caches exactly this (`RowStatsScratch::t_crit`, `crates/transform/src/ops/row_stats.rs:70-72`, `HashMap<u64, Option<f64>>` keyed by `df.to_bits()`), giving bit-identical values. Reached on every recalc of a Math-transform result through `execute_analysis_transform_cancellable` (`crates/engine/src/dag/recalc.rs:505`) and per Monte Carlo iteration.
- **Trigger / Impact:** Log-transforming a 10^5-row XY Mean/SD/N table with 10 datasets under `AsymmetricEndpoints`: ~10^6 inverse-*t* solves (each a log-space incomplete-beta root solve, ~µs each, i.e. seconds per recalc) where ~1 distinct `df` needs solving.
- **Suggested Fix:** Add a `t_cache: HashMap<u64, Option<f64>>` (or a single last-`df` memo) to the math-transform state and reuse it as `RowStatsScratch::t_crit` does.

### CB-1227 — LOWESS inverse interpolation re-evaluates the same 200–2,000-point bracketing grid (each point an `O(q)` local regression) for every unknown-Y row
- **Severity:** `P2`
- **Location:** `crates/transform/src/spline.rs:212-258` (`FittedCurveModel::solve_inverse`, `Lowess` arm), called per row from `crates/transform/src/spline.rs:1036-1037` (`append_interpolated_unknown_rows`)
- **Evidence:** For each `(blank X, Y)` unknown row, `solve_inverse` scans `ys`/`fitted_y` for `y_scale` (`O(n)`), then evaluates `self.eval(x)` on a fixed grid of `n_steps = clamp(4n, 200, 2000)` points between `x_lo` and `x_hi` before Brent-refining sign changes. The grid abscissae and `self.eval(x)` values depend only on the model and `[x_lo, x_hi]` (identical for every unknown of the series), yet are recomputed for every `y_target`. For `n <= 200` or `n·q <= LOWESS_EXACT_WORK_LIMIT` (500,000), each `eval` is an exact tricube local fit: `lowess_window_bounds` + two Neumaier passes over `q` points (`eval_lowess_sorted_at`, `spline.rs:1857`). Runs on every recalc of a Fit Spline/LOWESS result with "interpolate unknowns" (`execute_spline_lowess_cancellable` via `execute_analysis_transform_cancellable`, `crates/engine/src/dag/recalc.rs:505`), with no cancellation polling inside the per-unknown loop.
- **Trigger / Impact:** LOWESS calibration with n = 500 observations (q ≈ 335, exact path) and 1,000 unknown samples: 1,000 × 2,000 × ~335-point fits ≈ 7×10^8 weighted-term evaluations (~10–20 s) per recalc, versus one 2,000-point grid (~10–20 ms) plus per-unknown sign scans and Brent refinements.
- **Suggested Fix:** Precompute the grid `(x_k, eval(x_k))` (and the model part of `y_scale`) once per series/model and pass it to a `solve_inverse_with_grid` used by `append_interpolated_unknown_rows`; the per-unknown work becomes an `O(n_steps)` sign scan over `f_k - y_target` plus Brent only on bracketing segments (bit-identical roots). Add a `check_cancelled` poll per unknown.

### CB-1228 — Math / Normalize / Remove-baseline transforms emit one formatted warning `String` per out-of-domain cell, unbounded, cloned into result-tab footnotes that the results view lays out in full every frame
- **Severity:** `P2`
- **Location:** `crates/transform/src/ops/math.rs:1024-1036` (`transform_single_cell`), `crates/transform/src/ops/math.rs:486-494` (`execute_math_transform_with_options*`: `build_summary_tab(.., state.warnings.clone())`), `crates/transform/src/ops/normalize_baseline.rs:83-90,200-208,334,435-455,927-955`, `crates/transform/src/ops/mod.rs:713-715` (`format_cell_warning`), consumer `crates/ui-egui/src/egui_shell/results_view.rs:673-699`
- **Evidence:** Every finite input cell outside the transform domain (e.g. `log10(0)`, `ln(-x)`, `1/0`, a blank baseline row) pushes `format!("row {} of \"{col}\": value {v} outside transform domain")` (19 sites in `math.rs`, 8 in `normalize_baseline.rs`) with no cap or aggregation. The whole vector is cloned into the summary tab's `footnotes` (`build_summary_tab(.., warnings.clone())`) and also returned in `TransformOutput.warnings`; `into_result_sheet` stores the tab in the `ResultSheet`, so the strings are persisted, deep-cloned by every document snapshot/undo entry, and re-generated on every recalc (`execute_analysis_transform_cancellable` from `crates/engine/src/dag/recalc.rs:505`) and Monte Carlo iteration. The results view then iterates *all* footnotes each frame, `text.to_owned()` + `LayoutJob` + galley-cache hash + `allocate_space` per footnote (no virtualisation), so the transform's unbounded output becomes per-frame `O(#warnings)` work.
- **Trigger / Impact:** Log-transforming a 10^5-row × 10-column table of baseline-subtracted signals where ~30% of values are ≤ 0: ~3×10^5 warning strings (~20–30 MB) per recalc, duplicated in footnotes, and a results view that spends ~0.3 s+ per frame laying out footnotes (UI effectively frozen while the result is open).
- **Suggested Fix:** Aggregate per (column, reason): count occurrences and keep the first K (e.g. 5) row numbers, emitting one summary line per column/reason (e.g. "Y1: 31,204 values ≤ 0 outside log domain (rows 3, 9, 14, …) — blanked"); cap total footnotes. The UI side should additionally virtualise or collapse long footnote lists.

### CB-1229 — Math transform `UserExpression` (and XY simulation `expr:` equations) run the full column evaluator once per cell, up to 3× more per row for error propagation
- **Severity:** `P3`
- **Location:** `crates/transform/src/ops/math.rs:318-334` (`eval_user_expr`), `crates/transform/src/ops/math.rs:165-176,193-232` (`CompiledOp::eval` / `CompiledOp::derivative` `UserExpr` arms); same pattern in `crates/transform/src/simulate.rs:201-212` (`CompiledEquation::eval`, `Custom`)
- **Evidence:** For each cell, `eval_user_expr` allocates a bindings `Vec`, builds a `ScalarEnv`, and calls `eval_scalar_expr` → `eval_column_expr` with `row_count = 1`: fresh `FormulaEvalBudget`, `estimate_formula_row_ops` AST walk, `EvalRuntime` (`HashMap`), `steps`/`stack` `Vec`s, an output `Vec<FormulaValue>`, plus linear case-insensitive `resolve_scalar` scans for every identifier. `CompiledOp::derivative` (central difference for error propagation / asymmetric CI) re-runs this 2–3 more times per parametric row. The expression is already parsed once (`UserExpr(parse_formula(s)?)`), so only the per-cell interpreter setup is wasted; the evaluator itself is vectorised (`eval_column_expr` over a context exposing `y`/`val`/`v`/`x` columns) and would produce identical values for expressions without `rnd`/`gauss` calls. Reached on every recalc of a Math-transform result (`execute_analysis_transform_cancellable`, `crates/engine/src/dag/recalc.rs:505`) and per Monte Carlo iteration.
- **Trigger / Impact:** `sqrt(y) * 2 + x` on a 10^5-row × 10-dataset XY table with Mean/SD/N: ~10^6 per-cell evaluator setups (+2–3×10^6 for derivatives), on the order of 0.5–2 s per recalc versus tens of ms vectorised.
- **Suggested Fix:** When the expression contains no RNG builtins, evaluate it column-at-a-time with a small `FormulaContext` that exposes the cell values (and `v ± h` columns for the derivative) as columns, then map results back; otherwise keep the per-cell path. At minimum hoist the bindings `Vec`/`ScalarEnv` out of the loop and reuse one `EvalRuntime`.

### CB-1230 — Remove-baseline materialises a full `rows`-length `Vec<Option<f64>>` per selected column even when the baseline is a single constant or shared by all columns
- **Severity:** `P3`
- **Location:** `crates/transform/src/ops/normalize_baseline.rs:551-575` (`compute_baselines`: `ColumnsRowWise`, `ColumnsMean`, `Constant`)
- **Evidence:** `ColumnsRowWise` computes one per-row baseline vector (allocating a fresh `Vec::new()` per row for `vals`), then returns `vec![row_bases; selected.len()]`, deep-copying the identical `row_count`-length vector once per selected column. `ColumnsMean` and `Constant` return `vec![vec![Some(grand); row_count]; selected.len()]` — `selected × rows` copies of one scalar. The consumer (`apply_baseline_to_column`, `normalize_baseline.rs:163-170`) only reads `base_rows[r]`, so a shared slice or a constant would give identical results. Reached on every recalc of a Remove-baseline result via `execute_analysis_transform_cancellable` (`crates/engine/src/dag/recalc.rs:505`).
- **Trigger / Impact:** 10^6 rows × 20 selected columns: 20 × 16 MB = ~320 MB of `Option<f64>` allocated and filled per recalc (plus 10^6 small `Vec` allocations for the row-wise case) where 16 MB (or 16 bytes) suffices.
- **Suggested Fix:** Return a small enum (`Shared(Vec<Option<f64>>)`, `PerColumn(Vec<Vec<Option<f64>>>)`, `Constant(Option<f64>)`) or `Rc<[Option<f64>]>` per column, and reuse one scratch `Vec` (`vals.clear()`) across rows as the `PairedEveryOtherColumn` branch already does.

### CB-1231 — (Pass 1, found during the performance pass) `gauss()` / `rnd()` in per-cell Math-transform user expressions and simulation `expr:` equations return the same draw for every cell
- **Severity:** `P2`
- **Location:** `crates/transform/src/ops/math.rs:318-334` (`eval_user_expr`), `crates/transform/src/simulate.rs:203-215` (`Custom` arm of `eval`), `crates/transform/src/formula/eval.rs:60-63` (`eval_scalar_expr`), `crates/transform/src/formula/builtins.rs:41-45,507,544` (`next_rng_seed`, `eval_gauss_call`, `eval_rnd_call`)
- **Evidence:** Both call sites evaluate the expression once per cell via `eval_scalar_expr` -> `eval_column_expr` with a one-row context. Each call builds a fresh `EvalRuntime` whose `rng_counter` starts at `0` (`eval.rs:230`), so `next_rng_seed(base_seed, &mut rt.rng_counter)` returns `base_seed` (`DEFAULT_FORMULA_RNG_SEED` unless a seed argument is given) on every cell, and the generator then draws row `0` only. Column formulas (`eval_column_expr` over the whole column) are unaffected because one runtime draws `n` values from one stream.
- **Trigger / Impact:** Transform > Math with user expression `y + gauss(0, 1)` on a 100-row column adds the identical offset to every row instead of independent noise; a simulation equation `expr: 2*x + rnd()` likewise adds one constant. The output looks plausible (a shifted copy) but is not the requested random perturbation, so simulated/perturbed data used downstream is silently wrong.
- **Suggested Fix:** Evaluate these expressions column-wise once per column (which also removes the per-cell evaluator setup cost noted above), or thread one persistent `EvalRuntime`/row index through the per-cell loop so the RNG stream advances per row. Add a test asserting that `y + gauss(0,1)` over 100 rows yields non-constant differences.

### CB-1232 — Unknown X interpolation re-evaluates the same delta-method `(y, g^T C g)` at every scan-grid X eight times per unknown
- **Severity:** `P2`
- **Location:** `crates/fit/src/solver/curves.rs:587-660` (`interpolate_x_from_y`: `eval_mean_se`, `mean_lo_fn`/`mean_hi_fn`/`pred_lo_fn`/`pred_hi_fn`), `crates/fit/src/solver/curves.rs:428-460` (`band_crossing_interval`), `crates/fit/src/solver/curves.rs:754-873` (`build_scan_grid`, `find_nearest_root`)
- **Evidence:** For every unknown Y (and, via `inverse_targets`, once for each replicate row mean *plus* once per individual replicate), `interpolate_x_from_y` builds four closures that each call `eval_mean_se(x)` = `model.eval` + `delta_grad_at_x` (allocates `g` and `grad_buf`; when `model.grad` is unsupported — every custom DSL model — also `theta.to_vec()`, `work_params` and `2·k` extra model evaluations) + `quadratic_form` (dense `O(k²)` Neumaier sum). `band_crossing_interval` is called twice (mean CI, prediction PI; the PI branch is active for `WeightingScheme::None`, the default) and each call runs `find_nearest_root` four times (lo/hi band × left/right side). Every `find_nearest_root` rebuilds the same ~400-point `build_scan_grid(lo, hi, Some(x_hat))` and evaluates its closure at every grid point. The left-side scans for `mean_lo`, `mean_hi`, `pred_lo`, `pred_hi` all use the identical grid `[band_lo, x_hat]` (same for the right side), so the expensive `(y, quad)` pair is computed 4× at each grid X (8 scans × ~400 points ≈ 3,200 `eval_mean_se` calls per unknown, plus Brent iterations), where ~800 distinct X values suffice. Called from `solver/assembly.rs:533-535` for every dataset when `interpolate_unknowns` is on (standard-curve / ELISA workflow), on every recalc of the analysis.
- **Trigger / Impact:** A 96-well plate standard curve with 80 unknown rows × triplicates → 320 inversions × ~3,200 delta-method evaluations ≈ 1M `eval_mean_se` calls. With a 4PL built-in model (~0.3 µs each incl. allocations) ≈ 0.3 s; with a custom DSL equation (no analytic grad → 9 VM evaluations per call) ≈ 2–3 s per recalc, and it repeats for each comparison refit (see the comparison finding below). Roughly 75% of this is redundant.
- **Suggested Fix:** Evaluate `eval_mean_se` once per X: build the left and right scan grids once per unknown, tabulate `(y, quad)` on each grid, and run the four sign-change scans against the cached table (only the Brent refinements between bracketing grid points need fresh evaluations; memoise those too since the lo/hi band roots often share brackets). Results are bit-identical because the same X values and the same arithmetic are used. Also hoist `delta_grad_at_x`'s `g`/`grad_buf`/`work`/`work_params` buffers out of the closure.

### CB-1233 — Delta-method `quadratic_form` walks the full `k_free × k_free` covariance for every curve/unknown point of a global fit although `g` is zero outside the dataset's own and shared slots
- **Severity:** `P2`
- **Location:** `crates/fit/src/solver/curves.rs:337-346` (`quadratic_form`), callers `crates/fit/src/solver/curves.rs:143` (`build_curve_overlay`), `:592` and `:701` (`interpolate_x_from_y` / `interpolate_y_from_x`)
- **Evidence:** `build_curve_overlay` is called once per dataset (`solver/assembly.rs:488-503`) and evaluates `quadratic_form(cov_u, &g)` at each of `curve_overlay_segments = 256` grid points whenever bands are on. `g` has length `k_free` of the *whole* global layout, but only the slots bound to this dataset plus shared slots are non-zero (`build_curve_overlay` only fills `ParamBinding::Free(slot)` for `ctx.ds_local_idx`; `delta_grad_at_x_into` `continue`s on other datasets' slots). `quadratic_form` nevertheless iterates all `k²` pairs with a bounds-checked `mat_get` and a Neumaier add each. Total cost per fit is `D × 256 × k²` with `k ≈ D·p_local + p_shared`, i.e. cubic in the number of datasets; the same dense form multiplies the per-evaluation cost of the unknown-interpolation scans above. `cov_unscaled` is guaranteed finite (`inference.rs:55-122` returns `None` on any non-finite entry), so skipping zero entries of `g` is bit-identical (adding exact `±0.0` terms to a Neumaier sum is a no-op).
- **Trigger / Impact:** Global 4PL fit over a 48-curve plate with shared Top/Bottom (k ≈ 98) and confidence bands: 48 × 256 × 9,604 ≈ 118M compensated adds per recalc (~0.4–0.6 s) for the overlays alone; with unknown interpolation on the same fit each of the ~3,200 evaluations per unknown also pays ~9.6k adds (~30 ms per unknown, seconds for a plate of unknowns). Single-dataset fits (k ≤ 5) are unaffected.
- **Suggested Fix:** Collect the non-zero indices of `g` once per call (or once per dataset: the active slot set is fixed per dataset) and evaluate `Σ_{i,j∈active} g_i C_ij g_j` over that subset, keeping the same row-major summation order so the result is bit-identical.

### CB-1234 — "Compare" refits (shared-vs-separate, global-vs-separate, parameter = value, alternative equation) run the full post-fit pipeline whose outputs are discarded
- **Severity:** `P2`
- **Location:** `crates/fit/src/solver/comparison.rs:673-786` (`compare_models_question_cancellable`: `null_config` / `alt_config` = `config.clone()`), consumer `crates/fit/src/result/aux_tabs.rs:207+` (`append_comparison_tab`), called from `crates/fit/src/result/nonlinear.rs:285-299`
- **Evidence:** Every comparison question refits one or two models with a clone of the primary `SolverConfig`, so each refit runs `finalize_fit_uncertainty` with profile-likelihood CIs (`compute_profile_ci = nl_spec.profile_likelihood_ci`: ≈ 2 × k × (up to 24 stepping + 48 Brent + 3 verification) reduced LM solves), Hougaard skewness (`compute_hougaard` is hard-wired `true` in `result/nonlinear.rs:112`), 256-point curve overlays with delta-method bands per dataset, unknown X/Y interpolation (the expensive scans of the first finding), and the normality / homoscedasticity tests. The comparison only consumes `status`, `fit_method`, `n_obs`, `df`, `weighted_ss`/likelihood criteria, `rout`, and — only when `prefer_well_defined_fit` is set — `identifiability`, parameter `Unstable`/`Ambiguous` notes and the flag-rule diagnostics (`is_fit_well_defined`, `evaluate_fit_flags`); `append_comparison_tab` reads only `df` from the two fits and no other crate reads `model_a_fit`/`model_b_fit`. Bands, overlays, unknowns and Hougaard are never read, and profile CIs only matter through `assess_for_mode` when an identifiability mode is active. The sibling paths already do this right: `horizontal_null_solver_config` (`comparison.rs:1008-1039`) and the contrast `joint_cfg` (`contrasts.rs:363-373`) switch all of these off.
- **Trigger / Impact:** A standard-curve analysis with "Compare: one curve for all data sets vs separate curves", profile CIs and unknown interpolation enabled runs the primary fit plus two refits that each repeat the profile-CI tracing (dozens to hundreds of reduced LM solves) and all unknown inversions — roughly tripling recalc time for results that are thrown away. For a 4-dataset 4PL fit with 300 unknowns this is several seconds of extra work per recalc.
- **Suggested Fix:** Derive the comparison configs from a helper like `horizontal_null_solver_config`: set `compute_hougaard`, `compute_bands`, `compute_prediction_bands`, `interpolate_unknowns`, `compute_homoscedasticity` to `false` and `curve_overlay_segments = 0`; keep `compute_profile_ci` only when an identifiability mode is active (profile CIs feed `assess_for_mode`), and keep normality/runs/lack-of-fit only when `prefer_well_defined_fit` with flag rules that read them. The comparison statistics are unchanged (they depend only on the LM solution, which these flags do not influence). Optionally reuse `primary_fit` when `null_config`/`alt_config` compares equal to `config`.

### CB-1235 — "Compare with horizontal line" re-runs the complete primary fit (profile CIs, bands, unknown interpolation, Hougaard) synchronously on the UI thread just to read its SS/df
- **Severity:** `P2`
- **Location:** `crates/fit/src/result/nonlinear.rs:138-152` (`compare_nonlinear_analysis_vs_horizontal_line`), `crates/fit/src/solver/comparison.rs:1203-1360` (`compare_vs_horizontal_line`); caller chain `crates/ui-egui/src/egui_shell/results_view/header_links.rs:595-612` (`trigger_horizontal_line_comparison`) → `crates/engine/src/services/fit_diagnostics.rs:22-53` (`compare_result_vs_horizontal_line`)
- **Evidence:** Clicking the results-header "compare with horizontal line" link calls the engine service directly from the egui frame handler (cached only by `(sheet_id, mutation_seq)`). The service calls `prepare_nonlinear_fit` and then `fit_nonlinear(..., &prepared.config)` — the same full config used for the result sheet, so it repeats LM + multi-start rescue, profile-likelihood CI tracing (if enabled), Hougaard (always on), 256-point band overlays per dataset, and every unknown X/Y interpolation — and only afterwards fits the cheap horizontal null model (whose own config, `horizontal_null_solver_config`, correctly disables all extras). `compare_vs_horizontal_line` reads only `datasets[*].{residuals, y_hat, label, data_set_index, ambiguous, points}`, `weighted_ss`, `df`, `k_free`, `n_obs`, `aic_c`, `fit_method`, `rout`, `covariance.ambiguous` and `identifiability` from the primary fit; none of the bands, unknowns or Hougaard values, and profile CIs only matter via `identifiability` when an identifiability mode is active. The fit runs with `cancelled = None` and blocks the frame.
- **Trigger / Impact:** On a global/shared 4PL fit with profile CIs (tens to hundreds of reduced LM solves) or a standard curve with a few hundred unknowns, the click freezes the UI for the full primary-fit time (typically 0.2–3 s; longer for custom DSL/ODE models), every time the document has changed since the last click.
- **Suggested Fix:** Build the primary refit config with the extras disabled (as `horizontal_null_solver_config` does for the null model), keeping profile CIs only when an identifiability mode is active; the comparison inputs (LM solution, SS, df, AICc, identifiability) are unchanged. Better still, read the stored per-dataset residual/SS scalars from the existing `ResultSheet` when it is `UpToDate`, and move the call off the frame (background job with the existing cancellation flag).

### CB-1236 — Curve-contrast profile CIs re-optimise every curve's parameters over every observation, although without shared parameters only the two contrasted curves are coupled
- **Severity:** `P2`
- **Location:** `crates/fit/src/solver/contrasts.rs:1223-1247` (`solve_contrast_profile_subproblem`: `reduced_indices = (0..k).filter(|&i| i != slot_b && ...)`), `:1170-1221` (`build_reparameterized_jacobian`, `run_contrast_reduced_lm`), `:917-974` (`compute_contrast_profile_ci`), driven from `:439-506` (per contrasted parameter × per pair)
- **Evidence:** Each contrast pair `(a, b)` traces two profile endpoints plus a profile p-value — roughly 2 × (≤ 24 stepping + ≤ 48 Brent + verification) + 1 reduced LM solves — and every solve runs `run_reduced_trust_region_lm` over **all** `N` observations of all `G` curves with **all** `k − 1` free slots active (`G·p − 1` for separate curves). Every LM iteration therefore builds an `N × (k−1)` Jacobian (`compute_jacobian_subset_ordered` + an element-wise copy into `j_sub`), equilibrates it and runs a column-pivoted QR (`LmSubproblemFactor::new`), i.e. `O(N·k²)` per iteration. When the joint layout has no shared slots (`has_shared_nuisance == false` — always the case for the automatic contrasts of "one curve vs separate curves", whose `contrast_cfg` turns every `SharedGlobal` rule into `Local`), the least-squares objective is block-separable: `SS(θ) = Σ_d SS_d(θ_d)`, the constraint `θ_b − θ_a = δ` touches only curves `a` and `b`, and all other blocks stay at their `theta_hat` optimum. The other `G − 2` curves' columns and observations add only cost.
- **Trigger / Impact:** 6 dose-response curves × 4 parameters (k = 24, N = 6 × 24 = 144), all-pairs contrasts on 3 parameters (45 contrasts) with profile CIs: ≈ 45 × ~60 reduced solves × ~5 iterations × QR(144 × 23²) ≈ 1.7·10⁹ flops plus Jacobians, i.e. seconds per recalc. Restricting to the two coupled curves (2p − 1 = 7 columns, 48 rows) makes each QR ~30× cheaper and the Jacobian ~3× cheaper; the gap grows as `G²`.
- **Suggested Fix:** When `!layout.free_slots.iter().any(|s| s.is_shared)` (and no relational constraints, which already fall back to Wald), build the contrast subproblem on the sub-layout/observations of curves `a` and `b` only (filter `obs` by `ds_local_idx ∈ {a, b}`, `reduced_indices` restricted to those curves' slots) and add the constant `Σ_{d∉{a,b}} SS_d(theta_hat)` to the objective. The profile objective is mathematically identical (exact block decomposition); numerically it differs only below the reduced-LM tolerances (the full solve currently re-polishes the untouched blocks by ~ftol), so the existing D1 contrast oracles should be re-run to confirm. (Related: the contrast `joint_fit` at `contrasts.rs:377` likewise solves the separable all-`Local` problem as one dense `N × G·p` LM; it is not bit-identical to independent fits because it pools σ, so it is left out of scope here.)

### CB-1237 — Multi-start "rescue" (second LM + 400-eval Nelder–Mead + third LM, optionally +600-eval NM + fourth LM) runs after every *converged* fit whose residual RMS exceeds ~3% of the uncentred RMS of Y, i.e. on ordinary noisy data
- **Severity:** `P2` (behaviour-adjacent: see note)
- **Location:** `crates/fit/src/solver/lm.rs:1500-1544` (`solve_with_warm_start_with_domain`), threshold helper `crates/fit/src/solver/inference.rs:31-37` (`obs_y_ss`); `use_simplex_warm_start` is hard-wired `true` (`result/nonlinear.rs:120`, `solver/results.rs:111`)
- **Evidence:** After the primary `run_trust_region_lm_with_options(.., 100.0)` the retry block fires when `best.status != Converged || best.weighted_ss > 1e-3 * obs_y_ss(obs)`. `obs_y_ss` is the *uncentred* weighted `Σ w·y²`, so the second clause is just "residual RMS > 3.2 % of RMS(Y)", which ordinary biological noise exceeds regardless of how well the fit converged (a 0–100 % dose-response with SD 5 has ratio ≈ 0.0075 > 1e-3). It then runs a full second LM from the same start, a 400-evaluation Nelder–Mead (each evaluation a full `eval_residuals_with_domain_ordered` pass plus `th.to_vec()`), a third LM from the NM point, and — when the ratio also exceeds 1e-2 (RMS > 10 %, common for binding/count data) — a 600-evaluation NM from the start plus a fourth LM. `solve_with_warm_start` is the solver for least squares, ROUT/robust seeds (`fit_cauchy_irls_ordered:623`, `fit_predicted_y_irls:795`), every comparison/contrast refit and every independent dataset of a multi-column fit.
- **Trigger / Impact:** A converged 4PL fit on typical data pays ~3–5× its primary-solve cost (≈ 2 extra LM runs + 400–1,000 residual passes); for a 200-column independent fit with a DSL model that is seconds per recalc. The rescue rarely changes the answer for a converged fit: alternatives are adopted only if their SS is lower.
- **Suggested Fix:** Gate the SS clause on goodness-of-fit relative to the *centred* total SS (or on a stationarity/projected-gradient test that already exists in `stalled_lm_status`) rather than uncentred `Σ y²`, or skip the rescue when the primary run is `Converged` with `max_g_cos <= gtol`. **Note:** this is not bit-for-bit neutral — an alternative that lands on the same minimum with an SS lower by ~1 ulp is currently adopted, and on genuinely multimodal surfaces the rescue can find a better optimum — so the gate must be agreed with the numerical/D1 owners and re-validated against the NIST StRD oracles before changing it.

### CB-1238 — ODE trajectory cache looks up every evaluated time point with two linear scans of up to 4,096 cached points, making each residual pass of an ODE fit O(N²) in cache bookkeeping
- **Severity:** `P3`
- **Location:** `crates/fit/src/dsl/ode.rs:105-114` (`TrajectorySide::lookup_point`, `record_point`), `:165-190` (`lookup_cached_ode_point`), callers `crates/fit/src/dsl/model.rs:686-713` (`eval_ode_single_budgeted`)
- **Evidence:** For every observation, `eval_ode_single_budgeted` first calls `lookup_cached_ode_point` (finds the trajectory, then `cached_points.iter().find_map(..)`), and on a miss calls `take_cached_ode_trajectory` followed by a second `side.lookup_point(t_end.to_bits())` — both linear over `cached_points`, which grows by one `record_point` per evaluated observation up to `MAX_CACHED_ODE_KNOTS = 4096`. Every residual pass and every finite-difference Jacobian column of an ODE fit uses a fresh parameter vector (new trajectory), so a pass over N sweep-ordered observations performs ≈ N² comparisons that never hit. The frontier itself is already searched with `partition_point`.
- **Trigger / Impact:** First-order ODE fit to a 2,000–4,000-point kinetic trace: 4–16M wasted comparisons per pass (≈ 2–10 ms), comparable to a sizeable fraction of the RK45 work; multiplied by `2k` passes per FD Jacobian, every LM iteration and every profile-CI subproblem.
- **Suggested Fix:** Keep `cached_points` sorted by `dist` (observations are evaluated in sweep order, so appends are almost always at the end) and use `binary_search`/`partition_point`, or store them in a small `HashMap<u64, f64>`; skip the second `lookup_point` when the first lookup already missed for the same trajectory. Cached values are unchanged, so results are identical.

### CB-1239 — CMH multiple-variables extraction de-duplicates strata with `Vec<String>::contains` per row and per level (O(N·S + S²))
- **Severity:** `P2`
- **Location:** `crates/stats/src/categorical/cmh.rs:540-549` (`extract_cmh_mv_strata`), `crates/stats/src/categorical/cmh.rs:463-476` (`order_active_levels`)
- **Evidence:** For every retained row, `extract_cmh_mv_strata` runs `exp_seen.contains(&e)`, `out_seen.contains(&o)` and `str_seen.contains(&s)` — linear `String` comparisons over every level seen so far. The stratum list grows to S distinct strata, so the row loop is O(N·S). `order_active_levels` then loops over `col.ordered_levels()` (S entries) doing `active_first_seen.contains` and `ordered.contains` (both O(S)), then loops `active_first_seen` again with `ordered.contains` — O(S²) string compares. Reached on every recalc of a `CochranMantelHaenszel` analysis on a `MultipleVariablesTable` (`crates/stats/src/lib.rs:242` → `run_cmh_analysis` → `extract_cmh_mv_strata`). Note the later aggregation already uses a `BTreeMap` (`cells_by_stratum`), so only the de-dup/order bookkeeping is quadratic.
- **Trigger / Impact:** Matched-set / per-centre CMH on long-format data is the canonical many-strata case: 1:1 matched case-control with N = 2×10^4 rows → S = 10^4 strata gives ~10^8 (row loop) + ~2×10^8 (ordering) string compares, ~1 s per recalc; N = 10^5, S = 5×10^4 → ~25× that (tens of seconds) for an analysis whose arithmetic is O(S).
- **Suggested Fix:** Track seen levels with a `HashSet<String>` (or `HashMap<String, usize>` first-seen index) alongside the ordered `Vec`, and in `order_active_levels` build a `HashSet` of `active_first_seen` plus a `HashSet` for `ordered`. Output order and contents are unchanged.

### CB-1240 — Exact binomial median CI scans every rank from 1 to ~n/2, one incomplete-beta continued fraction per rank (O(n·√n) per column)
- **Severity:** `P2`
- **Location:** `crates/stats/src/column/moments.rs:89-110` (`exact_binomial_median_ci`, loop `for r in 1..half_n`), `crates/stats/src/column/moments.rs:80-86` (`binomial_half_cdf`)
- **Evidence:** The order-statistic CI walks `r = 1, 2, …` and evaluates `binomial_half_cdf(r, n)` = `reg_beta(0.5, n - r, r + 1)` for each rank until coverage drops below the target. Coverage stays above 95% until `r ≈ n/2 − 0.98·√n`, so the loop makes ~n/2 calls, each a Lentz continued fraction (`crates/math/src/special/inc_beta.rs:reg_beta_xy`) whose iteration count grows with `√min(a,b)` as `r` approaches the centre, plus a Stirling/deviance prefactor. Coverage `1 − 2·P(Bin(n,½) ≤ r)` is monotone decreasing in `r`, so the scan is pure waste. Hot callers: every Column-statistics recalc (`run_descriptive_analysis` → `summarize_column_with_options:451`, unconditionally per column), the paired sign test (`two_group/nonparametric.rs:750`), and chart compiles that draw median ± 95% CI error bars (`crates/chart/src/xy/mod.rs:598`, `crates/chart/src/multivariate_layout/diagnostics/estimation_plot/shared.rs:249`) — once per group on each compile. (The function also re-sorts `values` although `summarize_column_with_options` and the chart callers already hold a sorted copy.)
- **Trigger / Impact:** Column statistics on a 10^6-row column: ~5×10^5 `reg_beta` calls × a few hundred CF iterations ≈ 10^8 iterations, on the order of 1 s per column (10 columns ≈ 10 s) before any other statistic; 10^5 rows ≈ tens of ms per column per recalc, repeated per group in every median-CI graph compile.
- **Suggested Fix:** Bisect the monotone coverage over `r ∈ [0, half_n)` (O(log n) `reg_beta` calls), or jump to the normal-approximation start `r0 = ⌊n/2 − z·√n/2⌋ − margin`, verify `cov(r0) ≥ target`, and step linearly from there (falling back to the current scan if the check fails). Both return the same `best_r`. Add an `_sorted` variant so callers that already sorted can skip the extra `sorted_finite`.

### CB-1241 — Clustering k-sweep rebuilds the full n×n distance matrix (and distinct-row scans) for every k although the caller already holds it
- **Severity:** `P3`
- **Location:** `crates/stats/src/multivariate/sheet/mod.rs:237,266-274,277-281` (Clustering branch k-sweep), `crates/stats/src/multivariate/kmeans_consensus.rs:412-426` (`kmeans_with_algorithm`), `crates/stats/src/multivariate/kmeans_consensus.rs:403-407` (`kmeans_with_centers`), `crates/stats/src/multivariate/clustering.rs:535-556` (`kmeans_pp_from_dist`)
- **Evidence:** The Clustering analysis computes `dist_mat = pairwise_distance_matrix(&rows, dist_metric)` once (line 237), then — on the default non-consensus path (`consensus_optimal_k` defaults to `false`, `kmeans_algorithm` defaults to `Lloyd`) — calls `kmeans_with_algorithm(&rows, k_try, …)` for each `k_try in 2..=k_max`. That function ignores the existing matrix and calls `pairwise_distance_matrix(rows, distance)` again (Lloyd / non-Euclidean branch), or for Euclidean Hartigan–Wong/MacQueen goes through `kmeans_with_centers`, which again builds a Euclidean matrix just for the silhouette. In every case the rebuilt matrix is identical to the outer `dist_mat`. `kmeans_pp_from_dist` additionally reruns `count_distinct_rows` + the O(n²) `count_distinct_by_dist` per k, which the caller already computed as `n_distinct`. A separately requested `k_means_k` outside the sweep repeats it once more. (The consensus path already shares one matrix via `kmeans_multistart_core(..., Some(&dist_mat))`.)
- **Trigger / Impact:** n = 2,000 rows (the `MAX_CLUSTERING_N` cap), d = 10–20 variables: each rebuild is 2×10^6 pair distances plus 2,000 heap rows (~32 MB); the default sweep (k = 2..6) does 5 redundant rebuilds, `k_sweep_max = 50` does 49 — roughly 0.1–1.5 s and 0.15–1.5 GB of allocation churn per recalc.
- **Suggested Fix:** Add a `kmeans_with_algorithm_from_dist(rows, k, distance, algorithm, seed, &dist_mat, n_distinct)` (or pass `Option<&[Vec<f64>]>` like `kmeans_multistart_core`) and use it from the sweep and the `k_means_k` fallback; results are bit-identical because the same matrix is used.

### CB-1242 — Multi-variance-component REML (RM ANOVA with ≥2 within-subject factors) does dense O(n³) compensated Cholesky/inverse/matmul on n×n matrices every iteration, although V is block-diagonal by subject
- **Severity:** `P1`
- **Location:** `crates/stats/src/anova/reml/multi_vc.rs:23-43` (`cluster_ids_to_g_matrix`), `:111-162` (`multi_vc_eval_state`), `:48-108` (`multi_vc_eval_ll_only`), `:216-231` (`expected_info_submatrix`), `:446-455` (25 EM warm-up evals), `:457-489` (≤80 AI steps + line search), `:547-563` (post-fit `pg_mats` / `q_mats`); dense kernels `crates/math/src/linalg/cholesky.rs` (`cholesky`, `Cholesky::inverse`) and `crates/math/src/linalg/matrix.rs:282` (`matmul`, which calls the double-Neumaier `sum::dot` per entry)
- **Evidence:** Factorial RM ANOVA fitted by REML with two or more within-subject factors (`anova/sheet/factorial/reml.rs:109-128`) builds one dense n×n 0/1 indicator matrix `G_k = Z_k Z_k'` per stratum (Subject, Subject×A, Subject×B, …) plus a dense identity for the residual, then for every evaluation forms dense `V`, factors it (n³/3), forms the full inverse by n triangular solves (≈n³), and computes `P = V⁻¹ − V⁻¹XΦX'V⁻¹`. `expected_info_submatrix` and the post-fit Fisher block run `p_mat.matmul(&gs[k])` — a full n³ compensated matmul per component, including `P · I` for the residual. All kernels use compensated (`NeumaierSum` + FMA error) accumulation, so each multiply–add costs several ns. Every stratum id is built from the subject id (`make_ids(&bet_axes)` plus within axes), so all `G_k` and hence `V` are block-diagonal by subject (blocks of b = #within cells, e.g. 6–24). Because compensated sums of exact-zero products leave the accumulator unchanged, a block/sparsity-aware Cholesky, inverse, `G_k`·vector and `P·G_k` give the same values as the dense code; the dense code spends almost all its time multiplying structural zeros.
- **Trigger / Impact:** 50 subjects × 3×4 within cells = 600 obs: ~1.3 n³ ≈ 3×10^8 compensated MACs per evaluation (~1 s), × 25 EM + ~10 AI/line-search evaluations + 4 post-fit n³ matmuls → roughly 40–60 s per recalc. 100 subjects × 12 cells (n = 1,200) → 8× that (several minutes). No cancellation hook in this path. Memory: n_vc + 4 dense n×n matrices (~11 MB each at n = 1,200, up to 800 MB each at the n = 10^4 `MAX_MATRIX_ELEMENTS` cap).
- **Suggested Fix:** Keep the algorithm and the global accumulation order, but skip structural zeros: (1) skip `P·I` (it equals `P` exactly) and replace `g.matvec`/`p_mat.matmul(g)`/`trace_product(·, G_k)` with cluster-membership loops over the non-zero pattern of `G_k` (bit-identical, since adding `0·x` to a Neumaier accumulator is a no-op); (2) factor and invert `V` per subject block, keeping the global `pivot_tol`/`sym_tol` and summing `ln L_ii` in original index order, which yields the same `L` and `V⁻¹` entries (no fill-in across disconnected blocks). This cuts per-iteration cost from O(n³) to O(n·b² + n²·p). Re-run the existing REML D1 oracles unchanged to confirm.

### CB-1243 — Hommel adjustment is O(m²) (two nested scans per step), so a Hommel-adjusted multiple-t-test or P-value stack over 10^4–10^5 rows takes seconds to minutes
- **Severity:** `P2`
- **Location:** `crates/stats/src/multiplicity.rs:510-564` (`hommel_adjust_finite`)
- **Evidence:** For each `j = 2..=m` the loop recomputes `d_j = min_{k=2..j} j·p_(m−j+k)/k` from scratch (O(j)) and then raises every `sorted_adj[r]` for `r < m − j` (O(m − j)), giving ~m²/2 + m²/2 iterations. Reached from `adjust_p_values`/`try_adjust_p_values` for `MultiplicityProcedure::Hommel` in the multiple-row t-test analysis (`two_group/multiple_row.rs:multiple_row_t_tests`, one P per data row) and the P-value stack (`pvalue_stack.rs:159`), where m is the number of rows/tests (genes, wells, features).
- **Trigger / Impact:** m = 2×10^4 rows → ~4×10^8 inner iterations (~0.5–1 s per recalc); m = 10^5 → ~10^10 (tens of seconds), against O(m log m) for every other procedure in the same dispatcher. Holm/Hochberg/BH on the same data finish in milliseconds.
- **Suggested Fix:** Use the linear-time Hommel algorithm of Meijer, Krebs & Goeman (2019, *Biometrical Journal* 61(3), "Hommel's procedure in linear time"): after the existing sort, find the Simes minimisers with a lower convex hull and compute each adjusted value as the same `j·p/k` products and running max/min, so the output equals the current values. Keep the existing O(m²) code as a test oracle and assert equality on random and tied inputs (plus the existing R `p.adjust` oracle).

### CB-1244 — Multiple-row t-tests run the full single-comparison test per row, including two noncentral-t CI root-finds, an F test and a Levene ANOVA, then discard everything except mean/diff/t/df/P
- **Severity:** `P1`
- **Location:** `crates/stats/src/two_group/sheet/bland_altman.rs:812-895` (`run_single_row_comparison`, called per row from `run_multiple_row_t_tests_analysis:147-160`); `crates/stats/src/two_group/parametric.rs:413-447` (`unpaired_t_test_with_alternative`), `:483-535` (`welch_t_test_with_alternative`), `:136-175` (`compute_unpaired_effect_sizes_f`), paired path `:669-692` (`hedges_g_with_ci`); the same pattern in `crates/stats/src/two_group/multiple_row.rs:66-78` (`multiple_row_t_tests`)
- **Evidence:** For each data row the analysis calls `unpaired_t_test`/`welch_t_test`/`paired_t_test`/`lognormal_*` with the analysis confidence level. Each of these computes the t CI (`t_ci_for_alternative` → Student-t quantile inversion), `f_test_variances`, `levene_variance_test` (a median-centred one-way ANOVA with an F tail), and `compute_unpaired_effect_sizes`, which runs `noncentral_t_ci` twice (Cohen's d/Hedges' g and Glass's Δ). Each `noncentral_t_ci` is two `solve_nct_delta` bracket-plus-Brent searches (`crates/math/src/dist/noncentral.rs:809-852`), each needing tens of noncentral-t CDF evaluations, each a Poisson-weighted series of incomplete-beta terms. `SingleRowOutcome` keeps only `mean_a/mean_b/difference/t_statistic/df/p_value` (plus the ratio CI in lognormal mode). Everything else is discarded.
- **Trigger / Impact:** A grouped table of 10^4 rows (genes/proteins/wells, 3 vs 3 replicates — the volcano-plot use case this analysis exists for): ~4 NCT root-finds ≈ 100+ NCT CDF evaluations per row, roughly milliseconds per row, so tens of seconds per recalc, and minutes at 10^5 rows, for P-values that cost microseconds. Every edit to the table re-runs the whole loop.
- **Suggested Fix:** Add a lean `*_core` per test that returns `{means, diff, se, t, df, p}` (and the log-ratio CI only in lognormal/ratio mode), sharing the arithmetic with the full functions, and call it from both multiple-row paths. The reported numbers are identical because they come from the same expressions. Keep any error that the full path raises for rows the lean path would accept (e.g. a `levene_variance_test` `Err`) so the set of skipped rows does not change; check each such `?` and mirror only the ones that can fire.

### CB-1245 — Column statistics with Harrell–Davis quantiles + bootstrap CI run three separate bootstraps that redraw and re-sort the same resamples
- **Severity:** `P2`
- **Location:** `crates/stats/src/column/sheet.rs:518-526` (`run_descriptive_analysis`, `QuantileEstimator::HarrellDavis` arm), `crates/stats/src/bootstrap.rs:1154-1178` (`bootstrap_one_sample_harrell_davis_quantile`), `crates/stats/src/bootstrap.rs:539-607` (`bootstrap_ci_one_sample_core`)
- **Evidence:** For each column the HD branch calls `bootstrap_one_sample_harrell_davis_quantile` three times (p = 0.5, 0.25, 0.75) with the same `boot_spec`, and so the same `DeterministicRng::from_seed(spec.seed)`. Each call draws the same B resamples of size n, sorts each one (`buf.sort_by(f64::total_cmp)`), and takes one HD dot product. The three calls therefore do the same B·n RNG draws and B sorts three times, differing only in the weight vector of the final dot product. Each call also recomputes the O(n log n) jackknife sort and a fresh `harrell_davis_weights` vector; the p = 0.5 vector was already built by `summarize_column_with_options`.
- **Trigger / Impact:** Bootstrap budget allows B·n up to 10^8 (`MAX_BOOTSTRAP_RESAMPLE_WORK`), e.g. n = 20,000, B = 5,000: one bootstrap ≈ 5,000 sorts of 20k values (~1.4×10^9 comparisons, several seconds), done 3× per column, so ~2/3 of the time is duplicated work on every recalc.
- **Suggested Fix:** Add a multi-quantile variant that takes `&[p]`, precomputes one weight vector per p, sorts each resample once, and pushes one replicate per p into per-p replicate vectors. Then finalize each CI exactly as now (same seed, same resample order, same per-p dropped/`last_err` handling). Outputs are bit-identical. Optionally pass the already-sorted column and the p = 0.5 weights from the summary.

### CB-1246 — Harrell–Davis weight vectors evaluate an incomplete-beta continued fraction at all n order statistics, although all but O(√n) of them are exactly 0 or 1
- **Severity:** `P3`
- **Location:** `crates/math/src/quantile.rs:127-159` (`harrell_davis_weights`), driven from `crates/stats/src/column/moments.rs:434-439,525` (`summarize_column_with_options`, `compute_custom_percentiles`), `crates/stats/src/bootstrap.rs:1116,1164`, `crates/stats/src/two_group/shift_function.rs:152-153`
- **Evidence:** `harrell_davis_weights(n, p)` calls `reg_beta(i/n, (n+1)p, (n+1)(1−p))` for every `i in 1..n`. Beta((n+1)p, (n+1)(1−p)) concentrates within a few `√(p(1−p)/n)` of p, so for large n the computed CDF is exactly `0.0` (exp underflow, clamped) below a window and exactly `1.0` (`-expm1(-large)`) above it. Every call outside that window still pays the `ln_beta_kernel` prefactor plus a continued fraction with huge a, b. The computed CDF is monotone in `x`, so once `next_cdf == 1.0` all remaining weights are `0.0`, and all weights before the first non-zero CDF are `0.0`.
- **Trigger / Impact:** Column statistics with the Harrell–Davis estimator on a 10^6-row column: 3–5 weight vectors (Q1/median/Q3 plus custom percentiles) × 10^6 `reg_beta` calls each, about seconds per column; only ~4% (|x − p| ≲ 0.02 at n = 10^6) contribute. The same applies to the bootstrap HD path (weights + jackknife weights per quantile) and the shift function (9 deciles × 2 groups).
- **Suggested Fix:** In `harrell_davis_weights`, break out of the loop once `next_cdf == 1.0` (the rest of `weights` is already `0.0`), and find the first index with a non-zero CDF by bisection before the forward loop (leaving `prev_cdf = 0.0`). Results are bit-identical; cost drops from O(n) to O(√n + log n) `reg_beta` calls.

### CB-1247 — Default Column statistics emits a per-observation Q–Q tab built from duplicated sorts and `norm_ppf` passes, with two `String` allocations per row
- **Severity:** `P2`
- **Location:** `crates/stats/src/column/sheet.rs:583-593` (QQ emission gated on `run_normality_battery`, which defaults to `true` in `crates/doc/src/analysis/biostats.rs:257`), `crates/stats/src/column/sheet.rs:827-866` (`build_normal_qq_tab`), `:868-911` (`build_lognormal_qq_tab`), `crates/stats/src/column/moments.rs:993-1012` (`qq_expected_quantiles`); related re-sorts in `moments.rs:95` (`exact_binomial_median_ci`), `:286` (trimmed mean), `:889` (`lilliefors_ks`), `crates/math/src/normality.rs:340` (`anderson_darling`), each also run on `ln(values)` by `normality_battery`
- **Evidence:** With default settings every Column-statistics recalc builds `build_normal_qq_tab`, which calls `qq_expected_quantiles(vals, false)` and `qq_expected_quantiles(vals, true)`. Each call allocates a transformed copy, sorts it, and evaluates `norm_ppf` at the same Blom positions `(i + 0.625)/(n + 0.25)` for all n values. With `emit_qq_tabs` the lognormal tab calls `qq_expected_quantiles(vals, true)` a third time. Every row then does `format!("{label} #{}", idx + 1)` and `label.clone()` into a text cell, so 2 heap strings per observation per tab. The default path also sorts each column about 7 more times (summary, median CI, Lilliefors, Anderson–Darling, then Lilliefors and A–D again on `ln(values)`; trimmed mean if visible).
- **Trigger / Impact:** One 10^6-value column: 2–3 extra O(n log n) sorts, 2–3×10^6 `norm_ppf` calls (identical z_i for the normal and lognormal series), and a 10^6-row result tab with ~2×10^6 small `String`s (~150–250 MB of result cells) that then lives in the `ResultSheet` (and is deep-cloned by every subsequent mutating command, see CB-1165). This is roughly 1 s of avoidable CPU per column per recalc before the tab is even rendered.
- **Suggested Fix:** Compute the Blom z_i once per n and the sorted column once, then derive both the normal pairs (`mean + sd·z_i`, `x_(i)`) and the lognormal pairs (sorting `ln x` is unnecessary because `ln` is monotone, so `ln x_(i)` is already ordered). Share them between the two tabs (bit-identical values). Pass the summary's sorted slice into `exact_binomial_median_ci`/trimmed mean/Lilliefors/A–D `_sorted` variants. Row-label strings could be built lazily or shared (`Arc<str>`) if `ResultCell` permits. Whether to cap or downsample per-observation Q–Q rows is a separate product decision (it changes output).

### CB-1248 — Kaplan–Meier comparisons rebuild and re-sort the pooled event records once per statistic and per pair; the hazard ratio repeats the identical log-rank sweep
- **Severity:** `P3`
- **Location:** `crates/stats/src/survival/km.rs:659-727` (`weighted_log_rank_stats`), `:428-435` (`compare_survival_curves`), `:554-559` (`two_cohort_hazard_ratio`), `:614-656` (`mh_strata_sums`); callers `crates/stats/src/survival/sheet/km_sheet.rs:644-662` (overall tests) and `:936-942` (`append_survival_pairwise_rows`)
- **Evidence:** Every call to `weighted_log_rank_stats` and `mh_strata_sums` concatenates the cohorts into a fresh `Vec<(f64, usize, SurvivalStatus)>`, sorts it by time, and sweeps the distinct times. The KM sheet calls it for log-rank, again for Gehan–Breslow–Wilcoxon (the same records, only the weight differs), again for the trend test, and for two groups again inside `two_cohort_hazard_ratio`, which recomputes the exact `LogRank` stats `compare_survival_curves` just produced and then sorts once more in `mh_strata_sums`. In the pairwise table each (i, j) pair does `compare_survival_curves` + `two_cohort_hazard_ratio`, i.e. 3 sorts of the pair union and 2 identical log-rank sweeps. The sweep also allocates two `vec![0; k]` per distinct time.
- **Trigger / Impact:** k = 6 cohorts of 10^5 subjects with pairwise comparisons: ~5 full sorts of 6×10^5 records plus 15 pairs × 3 sorts of 2×10^5 records (~60 sorts total) where ~6 per-cohort sorts and linear merges would do; about 1–3 s per recalc at this size.
- **Suggested Fix:** Sort each cohort once (already done for the KM curve) and merge per pair/overall. Compute log-rank and Gehan weights plus the Mantel–Haenszel sums in one sweep over the merged distinct times, and pass the pair's log-rank `(obs, exp, cov)` into the hazard-ratio routine instead of recomputing it. Integer per-time counts and the summation order over increasing time are unchanged, so results are identical. Hoist the `d_g`/`c_g` buffers out of the loop.

### CB-1249 — Passing–Bablok fully sorts up to ~4.2 M pairwise slopes (uncancellable) to read four order statistics
- **Severity:** `P3`
- **Location:** `crates/stats/src/regression/passing_bablok.rs:238-266` (`passing_bablok_regression_cancellable`)
- **Evidence:** After building `slopes` (up to `PASSING_BABLOK_MAX_PAIRS` = 4,194,304 values at n = 2,896), the routine calls `slopes.sort_by(f64::total_cmp)`, then only uses `k_offset` (count of slopes `< −1`), the shifted median (one or two order statistics), and the two CI order statistics `m1`, `m2`. The cancel flag is polled during pair generation, but the O(N log N) sort (~22 comparison passes over 4 M values) runs without a cancellation check.
- **Trigger / Impact:** Method-comparison data near the n cap: roughly 0.3–0.5 s of sort per recalc that cannot be cancelled, versus ~4 linear selections.
- **Suggested Fix:** Compute `k_offset` with a linear count, then obtain the needed ranks with `select_nth_unstable_by(f64::total_cmp)` on successively narrowed sub-slices (sort the ≤4 required indices and partition left-to-right). Order statistics under `total_cmp` are unique values, so results are bit-identical. Check the cancel flag between selections.

### CB-1250 — Spearman correlation matrix re-ranks both columns for every one of the p(p−1)/2 pairs, even when no values are missing
- **Severity:** `P2`
- **Location:** `crates/stats/src/multivariate/correlation.rs:332-379` (`correlation_matrix_with_method_cancellable`), `:156-167` (`spearman_correlation` → two `rank_with_ties` calls); entry `crates/stats/src/multivariate/sheet/mod.rs:68`
- **Evidence:** For each pair (i, j) the matrix builds the pairwise-complete `xs`/`ys` copies and calls `spearman_correlation`, which runs `rank_with_ties` (allocate `(usize, f64)` pairs + O(N log N) sort) on both. Column i is therefore ranked p − 1 times. With pairwise deletion that is needed only when the pair's complete-case set differs from a column's own finite set. In the common no-missing-data case (or whenever `xs.len()` equals a column's finite count), the input slice and hence the mid-ranks are identical every time.
- **Trigger / Impact:** Spearman matrix over p = 50 columns × N = 10^5 rows: 1,225 pairs × 2 sorts of 10^5 elements ≈ 2,450 sorts (~15–20 s) where 50 would do; p = 20 gives ~3 s. The Pearson work per pair is only O(N).
- **Suggested Fix:** Precompute, per column, its finite count and `rank_with_ties` of its finite values. In the pair loop, when `xs.len()` equals both columns' finite counts (no pair-specific deletion), reuse the cached rank vectors and call the Spearman core with precomputed ranks (`pearson_r` + `spearman_two_sided_p`). Otherwise fall back to the current per-pair ranking. Results are bit-identical because the ranked slices are identical. Optionally reuse one `xs`/`ys` buffer pair across iterations.

### CB-1251 — (Pass 2, found during the performance pass) Post-hoc `CriticalValueMemo::max_isf` caches by `(r, c, df)` without `alpha`, so a memo shared across two alpha levels would return the first level's critical value
- **Severity:** `P3`
- **Location:** `crates/stats/src/anova/posthoc/families.rs:380-388` (`CriticalValueMemo::max_isf`)
- **Evidence:** The cache key is `(r, c, df.to_bits())`; `alpha` is passed to `range_cache.max_isf(alpha, r, c, df)` on a miss but is not part of the key. Today every caller (`families.rs:143,316,620`) passes the analysis's single `ci_alpha` and each memo is created per family/analysis (`factorial_families.rs:337,417,585,693,727`, `families.rs:227,433`), so no current path mixes alpha levels within one memo.
- **Trigger / Impact:** Latent: any future caller that reuses one memo for, e.g., a significance-threshold critical value and a CI critical value (or two CI levels) silently gets the wrong studentized-range quantile, producing wrong simultaneous CIs. The linear `iter().find` lookup is also O(entries) per query.
- **Suggested Fix:** Add `alpha.to_bits()` to the key (and use a `HashMap` keyed on the 4-tuple); add a unit test that queries two alphas through one memo.
